//! The Markdown in a message while it is typed: what is bold, in italics, struck through or code, and where its signs stand. The phone has
//! the same rule in Kotlin (`TypedMarks.kt`), and `tests/typed_marks.json` holds both to it.
//!
//! It is stricter than Markdown, for a message to an agent is full of signs that mean something else: `src/*.rs`, `__init__.py`, `**kwargs`,
//! `2*3*4`. A sign that is hidden by mistake is worse than one that stays. So an underscore is never one, and a star or tilde begins
//! something only where a word begins. A word in Korean may go on right behind it, as its particles do.

use std::ops::Range;

/// A longer text is one that was pasted, and is shown as it is.
const LONGEST: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Bold,
    Italic,
    Struck,
    Code,
    /// Its signs stay in sight: the line begins with them.
    Heading,
    /// Lines of code between two fences, which stay in sight.
    Block,
}

/// What stands between two signs, all in bytes. A heading has no second sign, nor has a block that nobody has closed yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub kind: MarkKind,
    pub open: Range<usize>,
    pub close: Range<usize>,
}

impl Mark {
    pub fn inside(&self) -> Range<usize> {
        self.open.end..self.close.start
    }

    /// Whether its signs are in sight while this is selected: the cursor, or an end of a selection, is in it or beside it.
    pub fn shows_signs(&self, selected: Option<&Range<usize>>) -> bool {
        let folds = matches!(self.kind, MarkKind::Bold | MarkKind::Italic | MarkKind::Struck | MarkKind::Code);
        !folds || selected.is_some_and(|selected| selected.start <= self.close.end && self.open.start <= selected.end)
    }
}

/// The marks of a text, in the order in which they begin.
pub fn typed_marks(text: &str) -> Vec<Mark> {
    let mut marks = Vec::new();
    if text.len() > LONGEST || !text.contains(['*', '~', '`', '#']) {
        return marks;
    }
    let mut fence: Option<(Range<usize>, char, usize)> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let written = at..at + line.trim_end_matches(['\n', '\r']).len();
        at += line.len();
        let line = &text[written.clone()];
        match (&fence, fence_of(line)) {
            (None, Some((sign, length))) => fence = Some((written, sign, length)),
            (Some((open, sign, length)), Some((other, longer))) if other == *sign && longer >= *length && line.trim().chars().all(|c| c == other) => {
                marks.push(Mark { kind: MarkKind::Block, open: open.clone(), close: written });
                fence = None;
            }
            (Some(_), _) => {}
            (None, None) => {
                let signs = line.bytes().take_while(|b| *b == b'#').count();
                if (1..=6).contains(&signs) && line[signs..].starts_with(' ') && !line[signs..].trim().is_empty() {
                    marks.push(Mark { kind: MarkKind::Heading, open: written.start..written.start + signs, close: written.end..written.end });
                }
                in_line(line, written.start, &mut marks);
            }
        }
    }
    if let Some((open, ..)) = fence {
        marks.push(Mark { kind: MarkKind::Block, open, close: text.len()..text.len() });
    }
    marks.sort_by_key(|mark| (mark.open.start, std::cmp::Reverse(mark.close.end)));
    marks
}

/// The sign of a fence and how many of it the line begins with.
fn fence_of(line: &str) -> Option<(char, usize)> {
    let begins = line.trim_start_matches(' ');
    let sign = begins.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let length = begins.chars().take_while(|c| *c == sign).count();
    (line.len() - begins.len() <= 3 && length >= 3 && !begins[length..].contains('`')).then_some((sign, length))
}

/// Some of one sign that stand together. `from` and `left` tell of those that nothing has taken yet.
struct Run {
    sign: u8,
    from: usize,
    left: usize,
    opens: bool,
    closes: bool,
}

fn in_line(line: &str, begins: usize, marks: &mut Vec<Mark>) {
    let bytes = line.as_bytes();
    let run_at = |at: usize| bytes[at..].iter().take_while(|b| **b == bytes[at]).count();
    let mut runs: Vec<Run> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' if bytes.get(at + 1).is_some_and(u8::is_ascii_punctuation) => at += 2,
            b'`' => {
                let length = run_at(at);
                let mut end = at + length;
                let closing = loop {
                    let Some(next) = line[end..].find('`').map(|found| end + found) else { break None };
                    end = next + run_at(next);
                    if end - next == length {
                        break Some(next);
                    }
                };
                if let Some(next) = closing.filter(|next| !line[at + length..*next].trim().is_empty()) {
                    marks.push(Mark { kind: MarkKind::Code, open: begins + at..begins + at + length, close: begins + next..begins + next + length });
                    at = next;
                }
                at += length;
            }
            sign @ (b'*' | b'~') => {
                let length = run_at(at);
                let (before, after) = (line[..at].chars().next_back(), line[at + length..].chars().next());
                if sign == b'*' || length == 2 {
                    runs.push(Run { sign, from: at, left: length, opens: may_open(before, after), closes: may_close(before, after) });
                }
                at += length;
            }
            _ => at += 1,
        }
    }
    pair(&mut runs, begins, marks);
}

/// Something begins there, and no word in Latin letters goes on.
fn may_open(before: Option<char>, after: Option<char>) -> bool {
    let ahead = before.is_none_or(|c| c.is_whitespace() || !c.is_ascii() || "([{\"'*~".contains(c));
    ahead && after.is_some_and(|c| !c.is_whitespace() && (c.is_ascii_alphanumeric() || !c.is_ascii() || "([{\"'`$@*~".contains(c)))
}

/// Something ends there, and no word in Latin letters goes on.
fn may_close(before: Option<char>, after: Option<char>) -> bool {
    before.is_some_and(|c| !c.is_whitespace()) && after.is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_')
}

/// Finds the partner of each run that closes, the nearest first, as CommonMark does.
fn pair(runs: &mut Vec<Run>, begins: usize, marks: &mut Vec<Mark>) {
    let mut closer = 0;
    while closer < runs.len() {
        if !runs[closer].closes || runs[closer].left == 0 {
            closer += 1;
            continue;
        }
        let fits = |run: &Run| run.opens && run.left > 0 && run.sign == runs[closer].sign && (run.left >= 2) == (runs[closer].left >= 2);
        let Some(opener) = runs[..closer].iter().rposition(fits) else {
            closer += 1;
            continue;
        };
        let taken = if runs[opener].left >= 2 && runs[closer].left >= 2 { 2 } else { 1 };
        let kind = match (runs[closer].sign, taken) {
            (b'~', _) => MarkKind::Struck,
            (_, 2) => MarkKind::Bold,
            _ => MarkKind::Italic,
        };
        // The signs next to the words are those that go first.
        runs[opener].left -= taken;
        let open = begins + runs[opener].from + runs[opener].left;
        let close = begins + runs[closer].from;
        runs[closer].from += taken;
        runs[closer].left -= taken;
        marks.push(Mark { kind, open: open..open + taken, close: close..close + taken });
        // What stands between them has no partner outside.
        runs.drain(opener + 1..closer);
        closer = opener + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kind, the first sign, the words and the second sign.
    type Told = (String, String, String, String);

    fn told(text: &str) -> Vec<Told> {
        let part = |range: Range<usize>| text[range].to_owned();
        typed_marks(text).into_iter().map(|mark| (format!("{:?}", mark.kind), part(mark.open.clone()), part(mark.inside()), part(mark.close))).collect()
    }

    #[test]
    fn the_cases_that_the_phone_has_too() {
        let cases: Vec<(String, Vec<Told>)> = serde_json::from_str(include_str!("../tests/typed_marks.json")).unwrap();
        for (text, marks) in cases {
            assert_eq!(told(&text), marks, "{text}");
        }
    }

    #[test]
    fn the_signs_are_in_sight_while_the_cursor_is_beside_them() {
        let text = "a **b** c";
        let mark = &typed_marks(text)[0];
        let shown: Vec<_> = (0..=text.len()).filter(|at| mark.shows_signs(Some(&(*at..*at)))).collect();
        assert_eq!(shown, [2, 3, 4, 5, 6, 7]);
        assert!(mark.shows_signs(Some(&(0..9))) && !mark.shows_signs(Some(&(8..9))) && !mark.shows_signs(None));
        assert!(typed_marks("# a")[0].shows_signs(None));
    }

    #[test]
    fn a_long_text_is_left_as_it_is() {
        assert_eq!(typed_marks(&"**a** ".repeat(4000)), []);
    }
}
