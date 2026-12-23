//! A text between the disk and the editor. The editor has lines that end with `\n`, and the disk keeps the ends that it has. When the file
//! changes on the disk, [`Step`] is the one replacement that brings the editor there, and says where every line went, so that whoever
//! reads stays where they are.

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

use crate::workbench::long::{self, Cut};

/// How long two texts are compared line by line. What is not found by then counts as replaced.
const PATIENCE: Duration = Duration::from_millis(300);

/// How the lines of a file end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    Lf,
    CrLf,
    Mixed,
}

/// What a file says.
#[derive(Clone, Debug)]
pub struct Paper {
    /// To the letter as on the disk: the core compares it before it writes.
    pub raw: Arc<str>,
    /// As the editor has it.
    pub text: Arc<str>,
    pub ends: Ends,
    /// Where that leaves something out, because a line is too long to be drawn. Such a text is only looked at, and never written.
    pub cuts: Arc<[Cut]>,
}

impl Paper {
    /// With all that there is.
    pub fn new(raw: Arc<str>) -> Paper {
        let returns = raw.matches("\r\n").count();
        if returns == 0 {
            return Paper { text: raw.clone(), raw, ends: Ends::Lf, cuts: Arc::default() };
        }
        let ends = if raw.matches('\n').count() == returns { Ends::CrLf } else { Ends::Mixed };
        Paper { text: raw.replace("\r\n", "\n").into(), raw, ends, cuts: Arc::default() }
    }

    /// One that has no line end yet gets these with its first.
    pub fn ending(self, ends: Ends) -> Paper {
        if ends == Ends::Mixed || self.raw.contains('\n') { self } else { Paper { ends, ..self } }
    }

    /// What the disk says once `text` is written.
    pub fn saying(&self, text: Arc<str>) -> Paper {
        Paper { text: text.clone(), ..Paper::new(self.to_disk(&text).into()) }.ending(self.ends)
    }

    /// As it can be drawn.
    pub fn drawn(self) -> Paper {
        match long::cut(&self.text) {
            Some((text, cuts)) => Paper { text: text.into(), cuts: cuts.into(), ..self },
            None => self,
        }
    }

    pub fn is_cut(&self) -> bool {
        !self.cuts.is_empty()
    }

    /// Again with all that there is, for whoever writes over it or compares with it.
    pub fn whole(&self) -> Paper {
        if self.is_cut() { Paper::new(self.raw.clone()).ending(self.ends) } else { self.clone() }
    }

    /// What some parts of the text in the editor stand for.
    pub fn meant(&self, parts: impl IntoIterator<Item = Range<usize>>) -> Vec<String> {
        let whole = self.whole().text;
        parts.into_iter().filter_map(|part| whole.get(long::meant(&self.cuts, part)).map(str::to_owned)).collect()
    }

    /// What the disk is to say when the editor says `text`. A line that was not touched keeps its end; a new one gets that of most others.
    pub fn to_disk(&self, text: &str) -> String {
        match self.ends {
            Ends::Lf => text.to_owned(),
            Ends::CrLf => text.replace('\n', "\r\n"),
            Ends::Mixed => self.to_mixed(text),
        }
    }

    /// What the disk says when a file that was removed is saved again: it is made first, empty, and whether the text arrives in it is another
    /// matter. A new line ends as most of the lines did.
    pub fn emptied(&self) -> Paper {
        let ends = match self.ends {
            Ends::Mixed if self.mostly_crlf() => Ends::CrLf,
            Ends::Mixed => Ends::Lf,
            ends => ends,
        };
        Paper { raw: "".into(), text: "".into(), ends, cuts: Arc::default() }
    }

    fn mostly_crlf(&self) -> bool {
        self.raw.matches("\r\n").count() * 2 > self.raw.split_inclusive('\n').count()
    }

    fn to_mixed(&self, text: &str) -> String {
        let returns: Vec<bool> = self.raw.split_inclusive('\n').map(|line| line.ends_with("\r\n")).collect();
        let most = self.mostly_crlf();
        let (old, new) = (lines(&self.text), lines(text));
        let mut ends = vec![most; new.len()];
        for op in ops(&old, &new) {
            // The lines of a replaced part are taken for one another as far as they go.
            let (was, is) = (op.old_range(), op.new_range());
            was.zip(is).for_each(|(was, is)| ends[is] = returns[was]);
        }
        let mut raw = String::with_capacity(text.len() + new.len());
        for (line, crlf) in new.iter().zip(ends) {
            match line.strip_suffix('\n').filter(|_| crlf) {
                Some(line) => raw.extend([line, "\r\n"]),
                None => raw.push_str(line),
            }
        }
        raw
    }
}

fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

fn ops(old: &[&str], new: &[&str]) -> Vec<DiffOp> {
    capture_diff_slices_deadline(Algorithm::Myers, old, new, Some(Instant::now() + PATIENCE))
}

/// How one text becomes another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// What is replaced, in bytes of the old text.
    pub range: Range<usize>,
    pub with: String,
    /// The lines that changed: which they were, and which stand there now.
    hunks: Vec<(Range<usize>, Range<usize>)>,
}

impl Step {
    pub fn between(old: &str, new: &str) -> Step {
        let same = |(one, other): &(u8, u8)| one == other;
        let mut start = old.bytes().zip(new.bytes()).take_while(same).count();
        while !old.is_char_boundary(start) {
            start -= 1;
        }
        let mut rest = old[start..].bytes().rev().zip(new[start..].bytes().rev()).take_while(same).count();
        while !old.is_char_boundary(old.len() - rest) {
            rest -= 1;
        }
        let (range, with) = (start..old.len() - rest, &new[start..new.len() - rest]);
        // The lines are compared from the first that is touched to the last, whole.
        let first = old[..start].rfind('\n').map_or(0, |at| at + 1);
        let tail = old[range.end..].find('\n').map_or(rest, |at| at + 1);
        let (was, is) = (lines(&old[first..range.end + tail]), lines(&new[first..new.len() - rest + tail]));
        let above = old[..first].matches('\n').count();
        let below = |lines: Range<usize>| above + lines.start..above + lines.end;
        let (mut at, mut hunks) = ((0, 0), Vec::new());
        for op in ops(&was, &is) {
            // Where an operation says that it is can be wrong once it was moved over lines that are the same, so its lengths are added up.
            let next = (at.0 + op.old_range().len(), at.1 + op.new_range().len());
            // Nobody stands in a text that is empty, so nobody has to move.
            if !old.is_empty() && !matches!(op, DiffOp::Equal { .. }) {
                hunks.push((below(at.0..next.0), below(at.1..next.1)));
            }
            at = next;
        }
        Step { range, with: with.to_owned(), hunks }
    }

    /// Where a line of the old text stands now. One that is gone gives the place to what stands there instead.
    pub fn line(&self, line: usize) -> usize {
        let mut shift = 0;
        for (was, is) in &self.hunks {
            if line < was.start {
                break;
            }
            if line < was.end {
                return is.start + (line - was.start).min(is.len().saturating_sub(1));
            }
            shift = is.end as isize - was.end as isize;
        }
        line.saturating_add_signed(shift)
    }
}

/// The new text says something else than what was known, or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The disk says what it said.
    Same,
    /// It says what the editor says, or what was sent to it: that is what is known from now on.
    Ours,
    /// The editor goes along.
    Follow,
    /// The person has changed something meanwhile, and only they can say which one holds.
    Clash,
}

/// What to do when the disk says `now`. `was` is what it said before, `mine` whether the editor says the one or the other, and `sent` what
/// was written without an answer that it arrived.
pub fn heard(now: &str, was: &str, mine: Mine, sent: Option<&str>) -> Heard {
    match mine {
        _ if now == was => Heard::Same,
        Mine::AsNow => Heard::Ours,
        _ if sent == Some(now) => Heard::Ours,
        Mine::AsBefore => Heard::Follow,
        Mine::Own => Heard::Clash,
    }
}

/// What the editor says beside what the disk says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mine {
    AsBefore,
    AsNow,
    Own,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn applied(old: &str, new: &str) -> Step {
        let step = Step::between(old, new);
        let mut text = old.to_owned();
        text.replace_range(step.range.clone(), &step.with);
        assert_eq!(text, new);
        step
    }

    #[test]
    fn a_text_that_nobody_touched_goes_back_to_the_letter() {
        for raw in ["", "a", "a\nb\n", "a\r\nb\r\n", "a\r\nb", "a\r\nb\nc\r\n", "a\rb\n", "a\r\r\nb\r\n", "\r\n", "가\r\n나\n"] {
            let paper = Paper::new(raw.into());
            assert_eq!(paper.to_disk(&paper.text), raw, "{raw:?}");
            assert!(!paper.text.contains("\r\n") || raw.contains("\r\r\n"), "{raw:?}");
        }
    }

    #[test]
    fn a_file_without_lines_gets_the_ends_of_the_project_and_one_with_lines_keeps_its_own() {
        let new = Paper::new("".into()).ending(Ends::CrLf);
        let once = new.saying("a".into());
        assert_eq!((&*once.raw, &*once.saying("a\nb\n".into()).raw), ("a", "a\r\nb\r\n"), "also after it was saved with one line");
        assert_eq!(&*new.emptied().saying("a\nb".into()).raw, "a\r\nb");
        let own = |raw: &str, ends| Paper::new(raw.into()).ending(ends).saying(format!("{}c\n", raw.replace("\r\n", "\n")).into()).raw;
        assert_eq!([&*own("a\nb\n", Ends::CrLf), &*own("a\r\nb\r\n", Ends::Lf)], ["a\nb\nc\n", "a\r\nb\r\nc\r\n"]);
    }

    #[test]
    fn a_text_with_a_long_line_is_copied_whole_and_known_by_what_the_disk_says() {
        let long = "값,".repeat(20_000);
        let raw = format!("a\r\n{long}\r\nb\r\n");
        let paper = Paper::new(raw.as_str().into()).drawn();
        assert!(paper.is_cut() && paper.text.len() < raw.len() && *paper.raw == *raw);
        assert_eq!(paper.meant(std::iter::once(0..paper.text.len())), [raw.replace("\r\n", "\n")]);
        assert_eq!(paper.meant([0..1, paper.text.len() - 2..paper.text.len()]), ["a", "b\n"]);
        assert_eq!((paper.whole().is_cut(), paper.whole().to_disk(&paper.whole().text)), (false, raw));
        assert!(!Paper::new("a\nb".into()).drawn().is_cut());
        assert_eq!(heard(&paper.raw, &paper.raw, Mine::AsBefore, None), Heard::Same);
    }

    #[test]
    fn line_ends_stay_as_they_were() {
        assert_eq!(Paper::new("a\nb\n".into()).to_disk("a\nx\nb\n"), "a\nx\nb\n");
        assert_eq!(Paper::new("a\r\nb\r\n".into()).to_disk("a\nx\nb\n"), "a\r\nx\r\nb\r\n");
        // Two of three end with both: so does a new line, and `b` keeps its own.
        let mixed = Paper::new("a\r\nb\nc\r\n".into());
        assert_eq!(mixed.ends, Ends::Mixed);
        assert_eq!(mixed.to_disk("new\na\nb\nc\n"), "new\r\na\r\nb\nc\r\n");
        assert_eq!(mixed.to_disk("a\nB\nc\n"), "a\r\nB\nc\r\n", "a line that was changed keeps its end");
        assert_eq!(mixed.to_disk("c\n"), "c\r\n");
    }

    #[test]
    fn a_change_is_one_replacement_and_says_where_each_line_went() {
        let old = "one\ntwo\nthree\nfour\nfive\nsix\n";
        let step = applied(old, "zero\none\ntwo\nthree\nFOUR\nfive\nseven\nsix\n");
        assert_eq!([0, 1, 2, 3, 4, 5].map(|line| step.line(line)), [1, 2, 3, 4, 5, 7]);
        // Two lines go: the reader stands at what follows them.
        let step = applied(old, "one\nfour\nfive\nsix\n");
        assert_eq!([0, 1, 2, 3, 5].map(|line| step.line(line)), [0, 1, 1, 1, 3]);
        let step = applied(old, "");
        assert_eq!(step.line(4), 0);
        assert_eq!(applied("", "a\nb\n").line(0), 0);
        assert_eq!(applied(old, old), Step { range: old.len()..old.len(), with: String::new(), hunks: Vec::new() });
    }

    #[test]
    fn a_replacement_never_cuts_a_character() {
        // `가` and `각` begin with the same byte, `나` and `가` end with different ones.
        let step = applied("x가y", "x각y");
        assert_eq!((step.range, step.with.as_str()), (1..4, "각"));
        applied("가나다", "가다");
        applied("é", "è");
        applied("aéa", "aèa");
        applied("aaa", "aa");
    }

    #[test]
    fn a_large_text_that_is_all_new_is_compared_only_for_a_while() {
        let text = |seed: usize| (0..60_000).map(|line| format!("{} {}\n", (line * seed) % 7919, line % seed)).collect::<String>();
        let began = Instant::now();
        applied(&text(3), &text(17));
        assert!(began.elapsed() < Duration::from_secs(6), "{:?}", began.elapsed());
    }

    /// The file was removed, "Save again" made an empty one, and the disk was full before the text was in it.
    #[test]
    fn a_file_that_was_made_anew_and_stayed_empty_does_not_empty_the_editor() {
        let paper = Paper::new("one\r\ntwo\r\n".into());
        let made = paper.emptied();
        let mine = if *made.text == *paper.text { Mine::AsBefore } else { Mine::Own };
        assert_eq!(heard("", &made.raw, mine, None), Heard::Same);
        assert_eq!(made.to_disk(&paper.text), *paper.raw, "the lines end as they did when it is tried again");
        assert_eq!([Paper::new("a\r\nb\nc\r\n".into()).emptied().ends, Paper::new("a\r\nb\nc\n".into()).emptied().ends], [Ends::CrLf, Ends::Lf]);
    }

    #[test]
    fn the_disk_leads_while_nothing_is_unsaved() {
        assert_eq!(heard("a", "a", Mine::AsBefore, None), Heard::Same);
        assert_eq!(heard("a", "a", Mine::Own, None), Heard::Same, "what is unsaved stays unsaved");
        assert_eq!(heard("b", "a", Mine::AsBefore, None), Heard::Follow);
        assert_eq!(heard("b", "a", Mine::Own, None), Heard::Clash);
        assert_eq!(heard("b", "a", Mine::AsNow, None), Heard::Ours, "the agent wrote the same");
        // The connection was lost after the text was sent, and the person wrote on.
        assert_eq!(heard("b", "a", Mine::Own, Some("b")), Heard::Ours);
        assert_eq!(heard("c", "a", Mine::Own, Some("b")), Heard::Clash);
    }
}
