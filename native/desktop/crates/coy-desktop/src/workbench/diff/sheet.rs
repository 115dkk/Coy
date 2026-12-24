//! What the viewer of the Kit gets: each file as it takes it, the bands that stand over the hunks, and where the changes begin. It is made
//! beside the window, for a large diff takes longer than a frame.
//!
//! The Kit folds lines and counts them in its own words, which it does not have in every language of Coy. So it is given only what is to be
//! seen, and the rest is said in a band of ours, that opens the gap, and that has the buttons for the hunk below it.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::component::diff::{DiffAnnotation, DiffFile, DiffLinePosition, DiffSide};
use gpui_kit::{ElementId, SharedString};

use super::patch::{self, Band, Hunk, Kind, Line, Section, Side, Tail};
use super::source::{Reading, What};
use super::words::Words;
use crate::workbench::long::shown;

/// The gaps that the person opened, by the name of the file, and the texts to fill them with.
#[derive(Clone, Debug, Default)]
pub struct Opened {
    pub gaps: HashMap<String, BTreeSet<usize>>,
    pub texts: HashMap<String, Arc<str>>,
}

pub struct Sheet {
    pub files: Vec<DiffFile>,
    /// What each file shows, as it stands there. It has no hunks for one without lines.
    pub sections: Vec<Section>,
    /// The file of each band.
    pub bands: Vec<(usize, Band)>,
    /// The last lines of a text without a line feed after them, where the two texts differ in that.
    pub unended: Vec<(usize, Side, usize)>,
    /// The files and hunks that cannot be staged or taken back by themselves ([`Hunk::is_text`]).
    pub whole_only: HashSet<(usize, usize)>,
    /// Where a run of changed lines begins, over all files.
    pub changes: Vec<DiffLinePosition>,
    /// What hangs in the viewer in one column, and in two.
    pub hung: [Hung; 2],
    /// What changed within the lines.
    pub words: Words,
    /// The files with lines that are not shown whole.
    long: Vec<usize>,
    /// The files whose text is not the one that the patch was made of, so that their gaps stay closed.
    pub stale: Vec<String>,
}

/// What an annotation of the viewer stands for.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// The half of a band on the old side has the words, and that on the new side the buttons. In one column it has both.
    Band {
        file: usize,
        band: Band,
        half: Option<Side>,
    },
    Conflict {
        file: usize,
        conflict: usize,
        of: usize,
    },
    /// The text ends here without a line feed.
    Unended,
}

/// The annotations of the viewer, and what each is by the id that it gives back.
#[derive(Default)]
pub struct Hung {
    /// With the file and the line that each stands under, in the order of the diff.
    bands: Vec<((usize, usize), DiffAnnotation)>,
    /// What is not a band. There are few of them.
    others: Vec<DiffAnnotation>,
    pub notes: Arc<HashMap<ElementId, Note>>,
}

/// So much of a line is shown, in units of UTF-16. The viewer lays out the whole of each line in view, and there can be fifty.
const LONGEST: usize = 4_000;

/// So many bands come and go together.
const BLOCK: usize = 200;

impl Hung {
    /// Those for a reader who looks at this file and line. The viewer measures the line of each that is new to it, one after the other, which
    /// takes a second for ten thousand, so it gets the block that is looked at, and those before and after it. No window shows more.
    pub fn around(&self, top: Option<(usize, usize)>) -> Vec<DiffAnnotation> {
        let at = top.map_or(0, |top| self.bands.partition_point(|(place, _)| *place < top)) / BLOCK;
        let near = (at.saturating_sub(1) * BLOCK).min(self.bands.len())..((at + 2) * BLOCK).min(self.bands.len());
        self.bands[near].iter().map(|(_, band)| band).chain(&self.others).cloned().collect()
    }
}

impl Sheet {
    /// `acts` says that parts can be staged or taken back, so that a band has something in it also where nothing is hidden.
    pub fn of(reading: &Reading, opened: &Opened, acts: bool) -> Sheet {
        let mut sheet = Sheet {
            files: Vec::new(),
            sections: Vec::new(),
            bands: Vec::new(),
            unended: Vec::new(),
            whole_only: HashSet::new(),
            changes: Vec::new(),
            hung: Default::default(),
            words: Words::default(),
            long: Vec::new(),
            stale: Vec::new(),
        };
        for (at, change) in reading.changes.iter().enumerate() {
            let name = change.name.as_str();
            let (file, section) = match &change.what {
                What::Lines(section) => {
                    let lost = section.hunks.iter().enumerate().filter(|(_, hunk)| !hunk.is_text());
                    sheet.whole_only.extend(lost.map(|(hunk, _)| (at, hunk)));
                    let none = BTreeSet::new();
                    let gaps = opened.gaps.get(name).unwrap_or(&none);
                    let wide = opened.texts.get(name).map(|text| (text, patch::widened(section, text, gaps)));
                    // Without a text that fits, everything stays folded.
                    let (text, gaps, widened) = match wide {
                        Some((text, Some(widened))) => (Some(text), gaps, widened),
                        Some((_, None)) => {
                            sheet.stale.push(name.to_owned());
                            (None, &none, section.as_ref().clone())
                        }
                        None => (None, &none, section.as_ref().clone()),
                    };
                    // A new or a deleted file has one hunk, which is all of it.
                    if section.old_path.is_some() && section.new_path.is_some() {
                        let tail = match text {
                            Some(text) => Tail::Of(text.lines().count()),
                            None if change.whole => Tail::Nothing,
                            None => Tail::Unknown,
                        };
                        let bands = patch::bands(section, tail, gaps);
                        sheet.bands.extend(bands.into_iter().map(|band| (at, band)));
                    }
                    (parsed(&drawn(&widened).text()).unwrap_or_else(|| DiffFile::unchanged(name.to_owned(), &widened.text())), widened)
                }
                What::Conflict(text, _) => {
                    let section = plain(name, text);
                    (DiffFile::unchanged(name.to_owned(), &whole(&drawn(&section))), section)
                }
                What::Raw(text) => (DiffFile::unchanged(name.to_owned(), &whole(&drawn(&plain(name, text)))), plain(name, text)),
                _ => {
                    let section = patch::as_new(name, "");
                    (parsed(&section.head).unwrap_or_else(|| DiffFile::unchanged(name.to_owned(), "")), section)
                }
            };
            if matches!(change.what, What::Lines(_)) {
                sheet.unended.extend(unended(&section).map(|(side, line)| (at, side, line)));
            }
            sheet.changes.extend(match &change.what {
                What::Conflict(_, conflicts) => conflicts.iter().map(|conflict| position(name, Side::New, conflict.whole.start + 1)).collect(),
                _ => beginnings(name, &section),
            });
            sheet.files.push(file);
            sheet.sections.push(section);
        }
        let has_long = |section: &Section| patch::lines_of(section, None).iter().any(|line| is_cut(&line.text));
        sheet.long = (0..sheet.sections.len()).filter(|file| has_long(&sheet.sections[*file])).collect();
        sheet.hung = [false, true].map(|two| sheet.hang(reading, acts, two));
        sheet.words = Words::of(reading.changes.iter().map(|change| change.name.as_str()).zip(&sheet.sections));
        sheet
    }

    fn hang(&self, reading: &Reading, acts: bool, two: bool) -> Hung {
        let (mut bands, mut others, mut notes) = (Vec::new(), Vec::new(), HashMap::new());
        let mut hang = |id: ElementId, name: &str, under: Option<(Side, usize)>, note: Note| {
            let hung = match under {
                Some((side, line)) => DiffAnnotation::line(id.clone(), position(name, side, line)),
                None => DiffAnnotation::file(id.clone(), SharedString::from(name.to_owned())),
            };
            match &note {
                Note::Band { file, band, .. } => bands.push(((*file, band.under.map_or(0, |(_, line)| line)), hung)),
                _ => others.push(hung),
            }
            notes.insert(id, note);
        };
        let beside: Vec<HashMap<usize, usize>> = if two { self.sections.iter().map(beside).collect() } else { Vec::new() };
        let name = |file: usize| reading.changes.get(file).map_or("", |change| change.name.as_str());
        for (at, (file, band)) in self.bands.iter().enumerate() {
            if band.hidden.is_empty() && !acts {
                continue;
            }
            let old = band.under.filter(|(side, _)| *side == Side::New).and_then(|(_, line)| beside.get(*file)?.get(&line).copied());
            let half = |half| Note::Band { file: *file, band: band.clone(), half };
            hang(("band", at).into(), name(*file), band.under, half(old.map(|_| Side::New)));
            if let Some(old) = old {
                hang(("band-old", at).into(), name(*file), Some((Side::Old, old)), half(Some(Side::Old)));
            }
        }
        for (at, (file, side, line)) in self.unended.iter().enumerate() {
            hang(("unended", at).into(), name(*file), Some((*side, *line)), Note::Unended);
        }
        for (file, change) in reading.changes.iter().enumerate() {
            let What::Conflict(_, conflicts) = &change.what else { continue };
            for (at, conflict) in conflicts.iter().enumerate() {
                // Lines count from 1, so this is the one before the first mark.
                let under = (conflict.whole.start > 0).then_some((Side::New, conflict.whole.start));
                let id = ElementId::NamedInteger(format!("conflict-{file}").into(), at as u64);
                hang(id, &change.name, under, Note::Conflict { file, conflict: at, of: conflicts.len() });
            }
        }
        Hung { bands, others, notes: Arc::new(notes) }
    }

    /// The line that is to stand where the reader looks now, when this one takes the place of `before`; `None` for the beginning. `heads`
    /// says that each file has a head.
    pub fn place(&self, before: &Sheet, top: &DiffLinePosition, heads: bool) -> Option<DiffLinePosition> {
        let was = patch::shown(&before.sections);
        let at = was.iter().position(|line| line.path == top.path().as_ref() && line.side == side_of(top.side()) && line.line == top.line())?;
        if at == 0 {
            return None;
        }
        // The head of the file covers what the viewer calls the top, and a line that is gone to is put below it.
        let at = if heads { (at + 2).min(was.len() - 1) } else { at };
        let is = patch::shown(&self.sections);
        let now = is.get(patch::place_now(&was, &is, at)?)?;
        Some(position(now.path, now.side, now.line))
    }

    /// The file with these lines of `before`, when they are still there and say the same.
    pub fn still_has(&self, before: &Sheet, file: usize, from: (Side, usize), to: (Side, usize)) -> Option<usize> {
        let now = self.file(before.files.get(file)?.path())?;
        let quoted = |sheet: &Sheet, file: usize| patch::quoted(sheet.sections.get(file)?, "", from, to);
        (quoted(before, file)? == quoted(self, now)?).then_some(now)
    }

    /// What a text that was copied out of the viewer says in full; `None` when no line in it is cut. Two lines can look the same and differ in
    /// what is left out, as before and after a change in a file of one line. So it goes by the place that was selected (`chosen`: the file, and
    /// from where to where), and where nobody knows that and it matters, the text keeps its marks.
    pub fn whole(&self, copied: &str, chosen: Option<(usize, (Side, usize), (Side, usize))>) -> Option<String> {
        let body = copied.strip_suffix('\n').unwrap_or(copied);
        let lines: Vec<&str> = body.split('\n').map(patch::without_cr).collect();
        if self.long.is_empty() || !lines.iter().any(|line| line.ends_with(')')) {
            return None;
        }
        let whole = match chosen {
            Some((file, from, to)) => {
                let other = if from.0 == Side::Old { Side::New } else { Side::Old };
                let rows = patch::lines_of(self.sections.get(file)?, Some((from, to)));
                [Some(from.0), Some(other), None].into_iter().find_map(|side| in_full(&on(side, &rows), &lines).into_iter().next())
            }
            None => {
                let sections = self.long.iter().filter_map(|file| self.sections.get(*file)).map(|section| patch::lines_of(section, None));
                let all = sections.flat_map(|rows| [Some(Side::New), Some(Side::Old), None].map(|side| in_full(&on(side, &rows), &lines)));
                let mut all = all.flatten();
                all.next().filter(|first| all.all(|other| other == *first))
            }
        };
        whole.filter(|whole| whole != &lines).map(|whole| whole.join("\n") + &copied[body.len()..])
    }

    /// The place of a file by the name that the viewer has for it.
    pub fn file(&self, name: &str) -> Option<usize> {
        self.files.iter().position(|file| file.path() == name)
    }

    /// The file of a line, and its number in the new text. A line that is gone has that of the hunk which took it out.
    pub fn spot(&self, line: &DiffLinePosition) -> Option<(usize, usize)> {
        let file = self.file(line.path())?;
        if line.side() == DiffSide::Modified {
            return Some((file, line.line()));
        }
        let hunks = &self.sections.get(file)?.hunks;
        let hunk = hunks.partition_point(|hunk| hunk.old <= line.line()).checked_sub(1);
        Some((file, hunk.map_or(0, |at| hunks[at].new)))
    }

    /// The change to go to from the line that stands at the top, or from the one that was gone to last.
    pub fn next_change(&self, top: Option<&DiffLinePosition>, last: Option<usize>, forward: bool) -> Option<usize> {
        let count = self.changes.len();
        if count == 0 {
            return None;
        }
        if let Some(last) = last.filter(|last| *last < count) {
            return Some(if forward { (last + 1) % count } else { (last + count - 1) % count });
        }
        let place = |position: &DiffLinePosition| (self.file(position.path()), position.line());
        let top = top.map(place);
        // The line at the top stands under the head of its file, so one there does not count as seen.
        let before = self.changes.iter().take_while(|change| top.is_some_and(|top| place(change) < top)).count();
        Some(if forward { before % count } else { (before + count - 1) % count })
    }
}

/// The lines of the old text that stand beside the unchanged ones of the new, by the number of these.
fn beside(section: &Section) -> HashMap<usize, usize> {
    let mut found = HashMap::new();
    for hunk in &section.hunks {
        let (mut old, mut new) = (hunk.old, hunk.new);
        for line in &hunk.lines {
            if line.kind == Kind::Same {
                found.insert(new, old);
            }
            old += usize::from(line.kind != Kind::Added);
            new += usize::from(line.kind != Kind::Removed);
        }
    }
    found
}

pub fn side(side: Side) -> DiffSide {
    if side == Side::Old { DiffSide::Original } else { DiffSide::Modified }
}

pub fn side_of(side: DiffSide) -> Side {
    if side == DiffSide::Original { Side::Old } else { Side::New }
}

pub fn position(name: &str, of: Side, line: usize) -> DiffLinePosition {
    DiffLinePosition::new(SharedString::from(name.to_owned()), side(of), line)
}

fn parsed(patch: &str) -> Option<DiffFile> {
    match DiffFile::parse(patch) {
        Ok(files) => files.into_iter().next(),
        Err(error) => {
            log::warn!("a patch cannot be shown: {error}");
            None
        }
    }
}

/// What one side has of some lines, or both together.
fn on<'a>(side: Option<Side>, rows: &[&'a Line]) -> Vec<&'a Line> {
    let not = side.map(|side| if side == Side::Old { Kind::Added } else { Kind::Removed });
    rows.iter().copied().filter(|line| Some(line.kind) != not).collect()
}

/// What lines that were copied out of these say in full, at each place where they can have stood. The first may begin and the last may end
/// within its line.
fn in_full(rows: &[&Line], copied: &[&str]) -> Vec<Vec<String>> {
    let texts: Vec<&str> = rows.iter().map(|row| patch::without_cr(&row.text)).collect();
    let views: Vec<_> =
        texts.iter().map(|text| shown(text, LONGEST).map_or((Cow::Borrowed(*text), None), |(view, end)| (Cow::Owned(view), Some(end)))).collect();
    let last = copied.len() - 1;
    let fits = |start: usize| {
        copied.iter().zip(&views[start..]).enumerate().all(|(at, (line, (view, _)))| match (at == 0, at == last) {
            (true, true) => view.contains(line),
            (true, false) => view.ends_with(line),
            (false, true) => view.starts_with(line),
            (false, false) => view == line,
        })
    };
    let full = |start: usize| {
        let lines = copied.iter().enumerate().map(|(at, line)| {
            let (view, end) = &views[start + at];
            // With less than the whole mark it ends before what is left out.
            let from = end.and_then(|end| view.len().checked_sub(line.len()).filter(|from| *from <= end && view.ends_with(line)));
            from.map_or_else(|| (*line).to_owned(), |from| texts[start + at][from..].to_owned())
        });
        lines.collect::<Vec<_>>()
    };
    (0..(rows.len() + 1).saturating_sub(copied.len())).filter(|start| fits(*start)).map(full).collect()
}

fn is_cut(line: &str) -> bool {
    line.len() > LONGEST && shown(line, LONGEST).is_some()
}

/// A text without changes, in the form of a patch.
fn plain(name: &str, text: &str) -> Section {
    let mut section = patch::as_new(name, text);
    for hunk in &mut section.hunks {
        (hunk.old, hunk.old_count) = (hunk.new, hunk.new_count);
        hunk.lines.iter_mut().for_each(|line| line.kind = Kind::Same);
    }
    section
}

/// The new text of a section that has all of it.
fn whole(section: &Section) -> String {
    let lines = section.hunks.iter().flat_map(|hunk| &hunk.lines).filter(|line| line.kind != Kind::Removed);
    lines.flat_map(|line| [line.text.as_str(), if line.unended { "" } else { "\n" }]).collect()
}

/// The line without a line feed after it that is to be told of. When both texts end like that, nothing changed there.
fn unended(section: &Section) -> Option<(Side, usize)> {
    let last = section.hunks.last()?;
    let has = |kind: Kind| last.lines.iter().any(|line| line.unended && line.kind == kind);
    let side = match (has(Kind::Removed), has(Kind::Added)) {
        (true, false) => Side::Old,
        (false, true) => Side::New,
        _ => return None,
    };
    let (first, count) = if side == Side::Old { (last.old, last.old_count) } else { (last.new, last.new_count) };
    Some((side, (first + count).saturating_sub(1)))
}

/// As the viewer gets it: with no line longer than can be laid out at once, and with a line feed after the last, for it says in its own words
/// that there is none.
pub fn drawn(section: &Section) -> Section {
    let shorter = |line: &Line| {
        let text = shown(&line.text, LONGEST).map_or_else(|| line.text.clone(), |(text, _)| text);
        Line { text, unended: false, ..line.clone() }
    };
    let hunks = section.hunks.iter().map(|hunk| Hunk { lines: hunk.lines.iter().map(shorter).collect(), ..hunk.clone() });
    Section { hunks: hunks.collect(), ..section.clone() }
}

fn beginnings(name: &str, section: &Section) -> Vec<DiffLinePosition> {
    let mut found = Vec::new();
    for hunk in &section.hunks {
        // With no lines on a side, Git names the line before.
        let (mut old, mut new) = (hunk.old + usize::from(hunk.old_count == 0), hunk.new + usize::from(hunk.new_count == 0));
        let mut same = true;
        for line in &hunk.lines {
            if same && line.kind != Kind::Same {
                let removed = line.kind == Kind::Removed;
                found.push(position(name, if removed { Side::Old } else { Side::New }, if removed { old } else { new }));
            }
            same = line.kind == Kind::Same;
            old += usize::from(line.kind != Kind::Added);
            new += usize::from(line.kind != Kind::Removed);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::super::source::Change;
    use super::*;
    use crate::workbench::became::Became;

    const PATCH: &str = "diff --git a/a.rs b/a.rs\nindex 1..2 100644\n--- a/a.rs\n+++ b/a.rs\n@@ -2,3 +2,3 @@ fn one()\n l2\n-l3\n+L3\n l4\n@@ -8,3 +8,4 @@ fn two()\n l8\n+new\n l9\n l10\n";

    fn change(name: &str, what: What) -> Change {
        Change { name: name.into(), old_name: None, became: Became::Modified, counts: (0, 0), modes: None, what, whole: false, undone: false }
    }

    fn reading(changes: Vec<Change>) -> Reading {
        Reading { changes, ..Reading::default() }
    }

    fn lines() -> Reading {
        reading(vec![change("a.rs", What::Lines(Arc::new(patch::sections(PATCH).remove(0))))])
    }

    fn in_all(sheet: &Sheet) -> usize {
        sheet.sections.iter().flat_map(|section| &section.hunks).map(|hunk| hunk.lines.len()).sum()
    }

    #[test]
    fn in_two_columns_the_words_of_a_band_stand_beside_its_buttons() {
        let patch = "--- a/x\n+++ b/x\n@@ -2,3 +2,4 @@\n b\n+new\n c\n d\n@@ -20,2 +21,2 @@\n-t\n+T\n u\n";
        let read = reading(vec![change("x", What::Lines(Arc::new(patch::sections(patch).remove(0))))]);
        let sheet = Sheet::of(&read, &Opened::default(), true);
        let places = |two: bool| -> Vec<_> {
            let hung = &sheet.hung[usize::from(two)];
            hung.around(None).iter().map(|one| (one.position().map(|at| (at.side(), at.line())), hung.notes[one.id()].clone())).collect()
        };
        let half = |at: usize, half| Note::Band { file: 0, band: sheet.bands[at].1.clone(), half };
        assert_eq!(places(false), [(None, half(0, None)), (Some((DiffSide::Modified, 5)), half(1, None))]);
        // The line `d` is the fourth of the old text and the fifth of the new.
        let both = [(Some((DiffSide::Modified, 5)), half(1, Some(Side::New))), (Some((DiffSide::Original, 4)), half(1, Some(Side::Old)))];
        assert_eq!(places(true), [vec![(None, half(0, None))], both.to_vec()].concat());
    }

    #[test]
    fn a_long_diff_hangs_the_bands_near_the_reader() {
        let hunks: String = (0..1000).map(|at| format!("@@ -{0},2 +{0},2 @@\n-t\n+T\n u\n", at * 10 + 5)).collect();
        let read = reading(vec![change("x", What::Lines(Arc::new(patch::sections(&format!("--- a/x\n+++ b/x\n{hunks}")).remove(0))))]);
        let sheet = Sheet::of(&read, &Opened::default(), true);
        let near = |top| {
            let lines: Vec<_> = sheet.hung[0].around(top).iter().map(|one| one.position().map_or(0, |at| at.line())).collect();
            (lines.len(), lines.first().copied(), lines.last().copied())
        };
        assert_eq!(near(None), (400, Some(0), Some(3986)));
        assert_eq!(near(Some((0, 5000))), (600, Some(1996), Some(7986)));
        assert_eq!(near(Some((0, 9999))).2, Some(9986));
        assert_eq!(near(Some((7, 1))).2, Some(9986));
        assert_eq!((sheet.spot(&position("x", Side::New, 50)), sheet.spot(&position("y", Side::New, 1))), (Some((0, 50)), None));
    }

    #[test]
    fn a_line_that_is_gone_is_found_by_its_hunk() {
        let patch = "--- a/x\n+++ b/x\n@@ -1,900 +1,1 @@\n a\n@@ -950,2 +51,2 @@\n-t\n+T\n u\n";
        let sheet = Sheet::of(&reading(vec![change("x", What::Lines(Arc::new(patch::sections(patch).remove(0))))]), &Opened::default(), true);
        assert_eq!(sheet.spot(&position("x", Side::Old, 700)), Some((0, 1)));
        assert_eq!(sheet.spot(&position("x", Side::Old, 950)), Some((0, 51)));
    }

    #[test]
    fn the_place_goes_along_with_what_the_line_says() {
        let of = |text: &str| Sheet::of(&reading(vec![change("x", What::Lines(Arc::new(patch::as_new("x", text))))]), &Opened::default(), true);
        let (before, after) = (of("a\nb\nc\nd\ne\n"), of("0\n1\na\nb\nc\nd\ne\n"));
        assert_eq!(after.place(&before, &position("x", Side::New, 3), false), Some(position("x", Side::New, 5)));
        assert_eq!(after.place(&before, &position("x", Side::New, 1), false), None);
    }

    #[test]
    fn each_hunk_has_a_band_and_a_gap_can_be_opened() {
        let sheet = Sheet::of(&lines(), &Opened::default(), true);
        assert_eq!(sheet.bands.iter().map(|(_, band)| band.hidden.clone()).collect::<Vec<_>>(), [1..2, 5..8]);
        assert_eq!((sheet.files.len(), sheet.files[0].additions(), in_all(&sheet)), (1, 2, 8));
        let text: Arc<str> = "l1\nl2\nL3\nl4\nl5\nl6\nl7\nl8\nnew\nl9\nl10\nl11\n".into();
        let gaps = HashMap::from([("a.rs".to_owned(), BTreeSet::from([1]))]);
        let opened = Opened { gaps, texts: HashMap::from([("a.rs".to_owned(), text)]) };
        let sheet = Sheet::of(&lines(), &opened, true);
        assert_eq!((sheet.sections[0].hunks.len(), in_all(&sheet)), (1, 11));
        assert_eq!(sheet.bands.iter().map(|(_, band)| band.hidden.clone()).collect::<Vec<_>>(), [1..2, 5..5, 12..13]);
        assert_eq!(sheet.bands[1].1.under, Some((Side::New, 7)));
    }

    #[test]
    fn the_changes_are_gone_through_around_the_ends() {
        let sheet = Sheet::of(&lines(), &Opened::default(), true);
        assert_eq!(sheet.changes, [position("a.rs", Side::Old, 3), position("a.rs", Side::New, 9)]);
        assert_eq!((sheet.next_change(None, None, true), sheet.next_change(None, None, false)), (Some(0), Some(1)));
        assert_eq!((sheet.next_change(None, Some(0), true), sheet.next_change(None, Some(1), true)), (Some(1), Some(0)));
        let top = position("a.rs", Side::New, 8);
        assert_eq!((sheet.next_change(Some(&top), None, true), sheet.next_change(Some(&top), None, false)), (Some(1), Some(0)));
        assert_eq!(Sheet::of(&reading(Vec::new()), &Opened::default(), true).next_change(None, None, true), None);
    }

    #[test]
    fn a_file_without_lines_is_in_the_list_all_the_same() {
        let sheet = Sheet::of(&reading(vec![change("새 그림.png", What::Picture("".into())), change("b", What::TooLarge)]), &Opened::default(), true);
        assert_eq!(sheet.files.iter().map(|file| file.path().to_string()).collect::<Vec<_>>(), ["새 그림.png", "b"]);
        assert_eq!((sheet.file("b"), in_all(&sheet)), (Some(1), 0));
    }

    #[test]
    fn a_conflict_shows_the_file_as_it_is() {
        let text: Arc<str> = "a\n<<<<<<< HEAD\nb\n=======\nc\n>>>>>>> x\nd".into();
        let marks = super::super::conflict::conflicts(&text);
        let sheet = Sheet::of(&reading(vec![change("a", What::Conflict(text.clone(), marks))]), &Opened::default(), true);
        assert_eq!(whole(&sheet.sections[0]), &*text);
        assert!(sheet.unended.is_empty());
        assert_eq!(sheet.changes, [position("a", Side::New, 2)]);
        assert!(sheet.bands.is_empty());
    }

    #[test]
    fn a_missing_line_feed_is_told_of_where_it_came_or_went() {
        let told = |old: &str, new: &str| {
            let patch = format!("--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n a\n-b\n{old}+c\n{new}");
            let sheet = Sheet::of(&reading(vec![change("x", What::Lines(Arc::new(patch::sections(&patch).remove(0))))]), &Opened::default(), true);
            sheet.unended
        };
        let none = "\\ No newline at end of file\n";
        assert_eq!(told("", none), [(0, Side::New, 2)]);
        assert_eq!(told(none, ""), [(0, Side::Old, 2)]);
        assert_eq!((told(none, none), told("", "")), (Vec::new(), Vec::new()));
    }

    #[test]
    fn lines_that_were_selected_are_known_again() {
        let new = |name: &str, text: &str| change(name, What::Lines(Arc::new(patch::as_new(name, text))));
        let of = |changes| Sheet::of(&reading(changes), &Opened::default(), true);
        let before = of(vec![new("b", "one\ntwo\nthree\n")]);
        let (from, to) = ((Side::New, 1), (Side::New, 2));
        assert_eq!(of(vec![new("a", "x\n"), new("b", "one\ntwo\nmore\n")]).still_has(&before, 0, from, to), Some(1));
        assert_eq!(of(vec![new("b", "one\nTWO\nthree\n")]).still_has(&before, 0, from, to), None);
        assert_eq!(of(vec![new("a", "one\ntwo\n")]).still_has(&before, 0, from, to), None);
    }

    #[test]
    fn a_part_that_lost_bytes_is_known() {
        let patch = "--- a/x\n+++ b/x\n@@ -1 +1 @@\n-t\n+T\n@@ -9 +9 @@\n-\u{fffd}\n+u\n";
        let sheet = Sheet::of(&reading(vec![change("x", What::Lines(Arc::new(patch::sections(patch).remove(0))))]), &Opened::default(), true);
        assert_eq!(sheet.whole_only, HashSet::from([(0, 1)]));
    }

    #[test]
    fn a_very_long_line_is_cut_in_the_view_alone_and_copied_whole() {
        let long = "가".repeat(25_000);
        let section = patch::as_new("a", &format!("{long}\nb\n"));
        let sheet = Sheet::of(&reading(vec![change("a", What::Lines(Arc::new(section)))]), &Opened::default(), true);
        let shown = sheet.files[0].source_lines().next().unwrap().1.clone();
        assert!(shown.len() < 12_020 && shown.ends_with("… (+21\u{202f}000)"), "{}", &shown[shown.len() - 20..]);
        assert_eq!(sheet.sections[0].hunks[0].lines[0].text, long);
        let whole = |copied: &str| sheet.whole(copied, None);
        assert_eq!(whole(&format!("{shown}\nb\n")), Some(format!("{long}\nb\n")));
        assert_eq!(whole(&shown[9..]), Some(long[9..].to_owned()), "from the middle of the line on");
        assert_eq!((whole(&shown[..90]), whole("b"), whole("f(x)")), (None, None, None));
    }

    /// A tool has put a file into one line, and one letter far behind in it is another one now.
    #[test]
    fn of_two_long_lines_that_look_the_same_the_one_that_was_selected_is_copied() {
        let [old, new] = ["1", "2"].map(|value| format!("{}{value}{}", "a".repeat(20_000), "b".repeat(5_000)));
        let patch = format!("diff --git a/a.js b/a.js\n--- a/a.js\n+++ b/a.js\n@@ -1,3 +1,3 @@\n top\n-{old}\n+{new}\n end\n");
        let sheet = Sheet::of(&reading(vec![change("a.js", What::Lines(Arc::new(patch::sections(&patch).remove(0))))]), &Opened::default(), true);
        let view = shown(&old, LONGEST).unwrap().0;
        assert_eq!(view, shown(&new, LONGEST).unwrap().0, "nobody can tell them apart");
        let whole = |copied: &str, from, to| sheet.whole(copied, Some((0, from, to)));
        let ([was, is], both) = ([Side::Old, Side::New].map(|side| (side, 2)), format!("{view}\n{view}\n"));
        assert_eq!((whole(&view, is, is), whole(&view, was, was)), (Some(new.clone()), Some(old.clone())));
        assert_eq!(whole(&both, was, is), Some(format!("{old}\n{new}\n")));
        // Text that was marked is that of the side where it began, whatever lies between.
        let marked = format!("top\n{view}\nen");
        assert_eq!(whole(&marked, (Side::New, 1), (Side::New, 3)), Some(format!("top\n{new}\nen")));
        assert_eq!(whole(&marked, (Side::Old, 1), (Side::Old, 3)), Some(format!("top\n{old}\nen")));
        assert_eq!((sheet.whole(&view, None), sheet.whole(&both, None)), (None, Some(format!("{old}\n{new}\n"))), "it is not guessed");
    }
}
