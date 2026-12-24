//! What changed within a line. The viewer of the Kit finds that by itself, but the plate that it puts behind it leaves the inks of the code
//! too pale to be read (2.8 to 1), and its strength cannot be chosen. So its own marks are off, and these take their place in a colour on
//! which every ink can be read (`file/colors.rs`).

use std::ops::Range;

use gpui_kit::App;
use gpui_kit::component::diff::{DiffLinePosition, DiffSpanHighlight};
use similar::{ChangeTag, TextDiff};

use super::super::file::colors::WordMarks;
use super::patch::{Kind, Section, Side};
use super::sheet::position;

/// Lines that have less in common than this are marked as a whole and no more: to mark nearly every word says nothing.
const ALIKE: f32 = 0.5;
/// The words of a longer line are not compared.
const LONGEST: usize = 1_000;
/// So many lines around the reader get their marks. No window shows more.
const BEFORE: usize = 60;
const AFTER: usize = 260;

/// The changed words of a diff, in the order of its lines.
#[derive(Default)]
pub struct Words(Vec<Marked>);

struct Marked {
    /// The file, and the line of the new text that this one is shown at.
    at: (usize, usize),
    side: Side,
    position: DiffLinePosition,
    words: Vec<Range<usize>>,
}

impl Words {
    /// Compares each line that went with the one that came in its place. It is work for beside the window.
    pub fn of<'a>(files: impl IntoIterator<Item = (&'a str, &'a Section)>) -> Words {
        let mut marked = Vec::new();
        for (file, (name, section)) in files.into_iter().enumerate() {
            for hunk in &section.hunks {
                let (mut old, mut new) = (hunk.old, hunk.new);
                let mut rest = hunk.lines.as_slice();
                while let Some(first) = rest.first() {
                    if first.kind == Kind::Same {
                        (old, new, rest) = (old + 1, new + 1, &rest[1..]);
                        continue;
                    }
                    let (gone, after) = rest.split_at(rest.iter().take_while(|line| line.kind == Kind::Removed).count());
                    let (come, after) = after.split_at(after.iter().take_while(|line| line.kind == Kind::Added).count());
                    for (by, (was, is)) in gone.iter().zip(come).enumerate() {
                        let [was, is] = changed(&was.text, &is.text);
                        let sides = [(Side::Old, old + by, was), (Side::New, new + by, is)].into_iter().filter(|(.., words)| !words.is_empty());
                        marked.extend(sides.map(|(side, line, words)| Marked { at: (file, new + by), side, position: position(name, side, line), words }));
                    }
                    (old, new, rest) = (old + gone.len(), new + come.len(), after);
                }
            }
        }
        Words(marked)
    }

    /// The marks for a reader who looks at this file and line.
    pub fn around(&self, top: Option<(usize, usize)>, cx: &App) -> Vec<DiffSpanHighlight> {
        let marks = cx.global::<WordMarks>();
        let at = top.map_or(0, |top| self.0.partition_point(|marked| marked.at < top));
        let near = &self.0[at.saturating_sub(BEFORE)..(at + AFTER).min(self.0.len())];
        let mark = |marked: &Marked, word: &Range<usize>| {
            let ink = if marked.side == Side::Old { marks.gone } else { marks.come };
            DiffSpanHighlight::new(marked.position.clone(), word.clone()).with_background(ink)
        };
        near.iter().flat_map(|marked| marked.words.iter().map(move |word| mark(marked, word))).collect()
    }
}

/// What the one line has and the other has not, in each of them.
fn changed(was: &str, is: &str) -> [Vec<Range<usize>>; 2] {
    let mut found = [Vec::new(), Vec::new()];
    if was.len() > LONGEST || is.len() > LONGEST {
        return found;
    }
    let compared = TextDiff::from_unicode_words(was, is);
    if compared.ratio() < ALIKE {
        return found;
    }
    let (texts, mut at) = ([was, is], [0, 0]);
    for change in compared.iter_all_changes() {
        let length = change.value().len();
        let sides: &[usize] = match change.tag() {
            ChangeTag::Equal => &[0, 1],
            ChangeTag::Delete => &[0],
            ChangeTag::Insert => &[1],
        };
        for side in sides {
            let word = at[*side]..at[*side] + length;
            at[*side] = word.end;
            if change.tag() != ChangeTag::Equal {
                join(&mut found[*side], word, texts[*side]);
            }
        }
    }
    found
}

/// Adds a word. With nothing but spaces between them, two are one mark.
fn join(words: &mut Vec<Range<usize>>, word: Range<usize>, text: &str) {
    match words.last_mut().filter(|last| text[last.end..word.start].trim().is_empty()) {
        Some(last) => last.end = word.end,
        None => words.push(word),
    }
}

#[cfg(test)]
mod tests {
    use super::super::patch::sections;
    use super::*;

    fn words(was: &str, is: &str) -> [Vec<String>; 2] {
        let [gone, come] = changed(was, is);
        let of = |words: Vec<Range<usize>>, text: &str| words.into_iter().map(|word| text[word].to_owned()).collect();
        [of(gone, was), of(come, is)]
    }

    #[test]
    fn the_words_that_changed_are_found() {
        assert_eq!(words("let total = price * count;", "let total = cost * quantity;"), [vec!["price", "count"], vec!["cost", "quantity"]]);
        assert_eq!(words("설정을 읽는다", "설정을 다시 읽는다"), [vec![], vec!["다시 "]]);
        assert_eq!(words("a b c", "a x y c"), [vec!["b"], vec!["x y"]], "with a space between them they are one");
        assert_eq!(words("fn one() {}", "// something else altogether"), [vec![""; 0], vec![]], "these are two lines and not one that changed");
        assert_eq!(words(&"a ".repeat(LONGEST), "a"), [vec![""; 0], vec![]]);
    }

    #[test]
    fn each_line_is_compared_with_the_one_in_its_place() {
        let patch = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -10,4 +10,5 @@\n same\n-let one = 1;\n-let two = 2;\n+let one = 3;\n+let two = 4;\n+let more = 5;\n same\n";
        let sections = sections(patch);
        let words = Words::of(sections.iter().map(|section| ("a.rs", section)));
        let lines: Vec<_> = words.0.iter().map(|marked| (marked.side, marked.position.line(), marked.words.as_slice())).collect();
        let number = std::slice::from_ref(&(10..11));
        assert_eq!(lines, [(Side::Old, 11, number), (Side::New, 11, number), (Side::Old, 12, number), (Side::New, 12, number)]);
    }
}
