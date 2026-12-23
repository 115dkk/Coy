//! What to ask of `projectFs/searchText` and how to keep one's place in the answer when files are folded or the answer changes.

use std::collections::HashSet;
use std::ops::Range;

use serde::Deserialize;
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

/// How many results the core is asked for at most.
pub const MOST: usize = 2_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    pub query: String,
    pub regex: bool,
    pub match_case: bool,
    pub whole_word: bool,
    pub include: String,
    pub exclude: String,
}

impl Asked {
    /// Blanks alone are something in a pattern and in a text.
    pub fn is_empty(&self) -> bool {
        self.query.is_empty()
    }

    /// The core compares letters as they stand. Ask for both spellings of a plain text but never rewrite a person's pattern.
    pub fn pattern(&self) -> (String, bool) {
        if self.regex {
            return (self.query.clone(), true);
        }
        let composed: String = self.query.nfc().collect();
        let apart: String = self.query.nfd().collect();
        if composed == apart { (self.query.clone(), false) } else { (format!("(?:{}|{})", escape_literal(&composed), escape_literal(&apart)), true) }
    }

    pub fn options(&self) -> Value {
        let (query, regex) = self.pattern();
        json!({
            "query": query, "regex": regex, "matchCase": self.match_case, "wholeWord": self.whole_word,
            "include": self.include, "exclude": self.exclude, "maxResults": MOST,
        })
    }
}

/// What an answer is good for when it comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Late {
    /// It is shown, also for another question than the one that is typed by now: that one follows soon.
    Holds,
    /// Something else was asked meanwhile, or the files were written, and the person waits for what holds now.
    Again,
    /// Nothing is looked for any more.
    Void,
}

/// `again`: whether another search was held back until this answer. `spent`: whether what was found has been replaced since, which this
/// answer may not know yet.
pub fn late(answered: &Asked, now: &Asked, again: bool, spent: bool) -> Late {
    match () {
        () if now.is_empty() => Late::Void,
        () if again && (spent || answered != now) => Late::Again,
        () => Late::Holds,
    }
}

/// The beginning of a text, in one line.
pub fn short(text: &str, most: usize) -> String {
    let visible = |c: char| if c.is_control() { ' ' } else { c };
    let mut short: String = text.chars().take(most).map(visible).collect();
    if text.chars().nth(most).is_some() {
        short.push('…');
    }
    short
}

/// The same characters as in the core's `textsearch::escape_literal`, for both the request and the replacement.
pub(super) fn escape_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if ".*+?^${}()|[]\\".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub line: usize,
    pub column: usize,
    pub end_column: usize,
    pub preview: String,
    #[serde(rename = "matchText")]
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct FileHits {
    #[serde(rename = "relPath")]
    pub path: String,
    #[serde(rename = "matches")]
    pub hits: Vec<Hit>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Outcome {
    pub files: Vec<FileHits>,
    #[serde(rename = "matchCount")]
    pub count: usize,
    #[serde(rename = "limitHit")]
    pub stopped: bool,
}

/// A line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    File(usize),
    Hit { file: usize, hit: usize },
}

pub fn rows(files: &[FileHits], folded: &HashSet<String>) -> Vec<Row> {
    let mut rows = Vec::new();
    for (file, entry) in files.iter().enumerate() {
        rows.push(Row::File(file));
        if !folded.contains(&entry.path) {
            rows.extend((0..entry.hits.len()).map(|hit| Row::Hit { file, hit }));
        }
    }
    rows
}

/// What a row is about, to find it again in another answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub path: String,
    pub at: Option<(usize, usize)>,
}

pub fn place(files: &[FileHits], row: Row) -> Option<Place> {
    let (file, at) = match row {
        Row::File(file) => (file, None),
        Row::Hit { file, hit } => {
            let hit = files.get(file)?.hits.get(hit)?;
            (file, Some((hit.line, hit.column)))
        }
    };
    Some(Place { path: files.get(file)?.path.clone(), at })
}

/// When a hit goes away, carry on with the next one in the file, or go back to the last one left.
pub fn row_of(files: &[FileHits], rows: &[Row], place: &Place) -> Option<usize> {
    let file = files.iter().position(|file| file.path == place.path)?;
    let mut heading = None;
    let mut previous = None;
    for (index, &row) in rows.iter().enumerate() {
        match row {
            Row::File(at) if at == file => {
                if place.at.is_none() {
                    return Some(index);
                }
                heading = Some(index);
            }
            Row::Hit { file: at, hit } if at == file => {
                let (Some(wanted), Some(hit)) = (place.at, files[file].hits.get(hit)) else { continue };
                if (hit.line, hit.column) >= wanted {
                    return Some(index);
                }
                previous = Some(index);
            }
            _ => {}
        }
    }
    previous.or(heading)
}

/// A line as the list shows it, with the bytes to mark in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    pub text: String,
    pub found: Range<usize>,
}

/// The core counts UTF-16 units from one, and may have stopped copying the line before the hit.
fn before_hit(hit: &Hit) -> Option<&str> {
    let mut units = hit.column.checked_sub(1)?;
    let mut rest = hit.preview.chars();
    while units > 0 {
        units = units.checked_sub(rest.next()?.len_utf16())?;
    }
    rest.as_str().starts_with(&hit.text).then(|| &hit.preview[..hit.preview.len() - rest.as_str().len()])
}

/// Leave room for the hit, even on an indented line or a line too long for the core to send.
pub fn cut(hit: &Hit, ahead: usize) -> Cut {
    const AFTER: usize = 200;
    let visible = |c: char| if c.is_control() { ' ' } else { c };
    let Some(before) = before_hit(hit) else {
        let mut text = String::from("…");
        let start = text.len();
        text.extend(hit.text.chars().take(AFTER).map(visible));
        let found = start..text.len();
        text.push('…');
        return Cut { text, found };
    };
    let rest = &hit.preview[before.len()..];
    let trimmed = before.trim_start();
    let before = if trimmed.is_empty() && rest.starts_with(char::is_whitespace) { before } else { trimmed };
    let mut text = String::new();
    let leading = match before.char_indices().nth_back(ahead) {
        Some((at, c)) => {
            text.push('…');
            &before[at + c.len_utf8()..]
        }
        None => before,
    };
    text.extend(leading.chars().map(visible));
    let start = text.len();
    let mut end = start;
    for (at, c) in rest.char_indices().take(AFTER) {
        text.push(visible(c));
        if at < hit.text.len() {
            end = text.len();
        }
    }
    Cut { text, found: start..end }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(line: usize, column: usize, preview: &str, text: &str) -> Hit {
        Hit { line, column, end_column: column + text.encode_utf16().count(), preview: preview.into(), text: text.into() }
    }

    #[test]
    fn an_answer_to_a_question_that_was_taken_back_is_not_shown() {
        let [a, b, none] = ["a", "b", ""].map(|query| Asked { query: query.into(), ..Asked::default() });
        assert_eq!(late(&a, &a, false, false), Late::Holds);
        assert_eq!(late(&a, &none, false, false), Late::Void, "asked for a, emptied, answer to a");
        assert_eq!(late(&a, &b, true, false), Late::Again, "asked for a, asked for b, answer to a");
        assert_eq!(late(&a, &a, true, false), Late::Holds, "typed back to what was asked");
        assert_eq!(late(&a, &b, false, false), Late::Holds, "b is still being typed");
    }

    #[test]
    fn an_answer_from_before_a_replacement_does_not_offer_it_once_more() {
        let a = Asked { query: "a".into(), ..Asked::default() };
        assert_eq!(late(&a, &a, true, true), Late::Again, "asked, replaced, answer from before");
        assert_eq!(late(&a, &a, false, true), Late::Holds, "the answer from after");
    }

    #[test]
    fn a_question_says_the_beginning_of_a_long_text() {
        assert_eq!(short("한글", 2), "한글");
        assert_eq!(short("한글\tab", 3), "한글 …");
        assert_eq!(short("", 2), "");
    }

    #[test]
    fn a_literal_asks_for_both_spellings_with_punctuation_escaped() {
        let mut asked = Asked::default();
        assert!(asked.is_empty());
        for query in ["  ", "a.*[b]"] {
            asked.query = query.into();
            assert!(!asked.is_empty());
            assert_eq!(asked.pattern(), (query.to_owned(), false));
        }
        assert_eq!(escape_literal(r".*+?^${}()|[]\-/"), r"\.\*\+\?\^\$\{\}\(\)\|\[\]\\-/");
        for query in ["설정.é", "설정.e\u{301}"] {
            asked.query = query.into();
            assert_eq!(asked.pattern(), ("(?:설정\\.é|설정\\.e\u{301})".into(), true));
        }
        asked.regex = true;
        assert_eq!(asked.pattern(), (asked.query.clone(), true));
    }

    #[test]
    fn the_question_and_answer_use_the_names_on_the_wire() {
        let asked = Asked { query: "가".into(), match_case: true, whole_word: true, include: "*.rs".into(), exclude: "out/**".into(), regex: false };
        assert_eq!(
            asked.options(),
            json!({
                "query": "(?:가|가)", "regex": true, "matchCase": true, "wholeWord": true, "include": "*.rs", "exclude": "out/**", "maxResults": 2000
            })
        );
        let answer: Outcome = serde_json::from_value(json!({
            "files": [{"relPath": "a.rs", "matches": [{"line": 4, "column": 2, "endColumn": 3, "preview": " 가", "matchText": "가"}]}],
            "matchCount": 1, "limitHit": true
        }))
        .unwrap();
        assert_eq!(answer, Outcome { files: vec![FileHits { path: "a.rs".into(), hits: vec![hit(4, 2, " 가", "가")] }], count: 1, stopped: true });
        assert_eq!(Outcome::default().files, []);
    }

    #[test]
    fn a_place_follows_its_file_and_then_the_next_hit_or_the_last_one_left() {
        let mut files = [FileHits { path: "a".into(), hits: vec![hit(2, 1, "a", "a"), hit(2, 3, "a a", "a")] }, FileHits { path: "b".into(), hits: vec![] }];
        let first = Row::Hit { file: 0, hit: 0 };
        let second = Row::Hit { file: 0, hit: 1 };
        assert_eq!(rows(&files, &HashSet::new()), [Row::File(0), first, second, Row::File(1)]);
        assert_eq!(place(&files, Row::File(2)), None);
        assert_eq!(place(&files, Row::Hit { file: 0, hit: 2 }), None);
        let mut wanted = place(&files, second).unwrap();
        files.reverse();
        let open = rows(&files, &HashSet::new());
        for (at, row) in [(Some((2, 3)), 3), (Some((2, 2)), 3), (Some((3, 1)), 3), (Some((1, 5)), 2), (None, 1)] {
            wanted.at = at;
            assert_eq!(row_of(&files, &open, &wanted), Some(row));
        }
        wanted.at = Some((2, 1));
        let folded = rows(&files, &HashSet::from(["a".into()]));
        assert_eq!(folded, [Row::File(0), Row::File(1)]);
        assert_eq!(row_of(&files, &folded, &wanted), Some(1));
        assert_eq!(row_of(&files, &[], &wanted), None);
        assert_eq!(row_of(&files[..1], &open, &wanted), None);
    }

    #[test]
    fn the_cut_counts_characters_but_marks_bytes_after_an_astral_character_and_controls() {
        let line = "  a\u{1f600}\t한\u{85}글 끝";
        let hit = hit(1, 7, line, "한\u{85}글");
        let shown = cut(&hit, 2);
        assert_eq!(shown.text, "…\u{1f600} 한 글 끝");
        assert_eq!(&shown.text[shown.found], "한 글");
        assert_eq!(cut(&hit, usize::MAX).text, "a\u{1f600} 한 글 끝");
        assert_eq!(cut(&hit, 0).text, "…한 글 끝");
    }

    #[test]
    fn indentation_is_kept_when_it_holds_a_hit() {
        assert_eq!(cut(&hit(1, 3, "   a", " "), 10), Cut { text: "   a".into(), found: 2..3 });
        assert_eq!(cut(&hit(1, 1, "\t a", ""), 10), Cut { text: "  a".into(), found: 0..0 });
        assert_eq!(cut(&hit(1, 3, "  a", "a"), 10), Cut { text: "a".into(), found: 0..1 });
    }

    #[test]
    fn a_hit_past_the_preview_stands_alone_and_a_long_visible_one_fits_the_cut() {
        let preview = "가".repeat(1000);
        for column in [1000, 1001, 1050] {
            assert_eq!(cut(&hit(1, column, &preview, "가\t"), 5), Cut { text: "…가 …".into(), found: 3..7 });
        }
        let shown = cut(&hit(1, 2, &preview, &"가".repeat(300)), 4);
        assert_eq!(shown.text.chars().count(), 201);
        assert_eq!(shown.found, 3..603);
        let beyond = cut(&hit(1, 2000, &preview, &"가".repeat(300)), 4);
        assert_eq!(beyond.text.chars().count(), 202);
        assert_eq!(beyond.found, 3..603);
        assert_eq!(cut(&hit(1, 2, "\u{1f600}", ""), 8).found, 3..3);
    }
}
