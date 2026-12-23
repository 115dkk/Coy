//! Finding words whatever their case and normal form, with the places to mark in the text as it was written.

use std::ops::Range;

use unicode_normalization::char::{canonical_combining_class, is_combining_mark};
use unicode_normalization::{IsNormalized, UnicodeNormalization, is_nfc_quick};

/// What is looked for, folded once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needle {
    letters: Vec<char>,
    /// How much of the beginning still matches after a false start, so that a long run of the same letter is read only once.
    prefixes: Vec<usize>,
}

impl Needle {
    /// `None` when there is nothing to look for. White space at the ends counts otherwise.
    pub fn new(text: &str) -> Option<Needle> {
        if text.trim().is_empty() {
            return None;
        }
        let letters: Vec<_> = text.nfc().flat_map(char::to_lowercase).collect();
        let mut prefixes = vec![0; letters.len()];
        for at in 1..letters.len() {
            prefixes[at] = advance(&letters, &prefixes, prefixes[at - 1], letters[at]);
        }
        Some(Needle { letters, prefixes })
    }

    /// Where it stands in `text`, in order and not overlapping, in bytes of `text`.
    pub fn find_in(&self, text: &str) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        self.search(text, false, |range| {
            found.push(range);
            false
        });
        found
    }

    pub fn is_in(&self, text: &str) -> bool {
        self.search(text, false, |_| true)
    }

    /// Only the last needle's worth of letters can still begin a match. Keep their original offsets, but none inside a cluster.
    fn search(&self, text: &str, overlap: bool, mut stop: impl FnMut(Range<usize>) -> bool) -> bool {
        let length = self.letters.len();
        let mut starts = vec![None; length];
        let (mut oldest, mut matched) = (0, 0);
        let mut letter = |c, start, end| {
            starts[oldest] = start;
            oldest += 1;
            if oldest == length {
                oldest = 0;
            }
            matched = advance(&self.letters, &self.prefixes, matched, c);
            if matched == length {
                matched = self.prefixes[length - 1];
                if let (Some(start), Some(end)) = (starts[oldest], end) {
                    if stop(start..end) {
                        return true;
                    }
                    if !overlap {
                        matched = 0;
                    }
                }
            }
            false
        };

        let mut chars = text.char_indices().peekable();
        while let Some((start, first)) = chars.next() {
            let mut end = start + first.len_utf8();
            while let Some((at, c)) = chars.next_if(|&(_, c)| continues(c)) {
                end = at + c.len_utf8();
            }
            // Most clusters are already one composed letter and stay one letter when folded.
            if end - start == first.len_utf8()
                && let Some(c) = single(first)
            {
                if letter(c, Some(start), Some(end)) {
                    return true;
                }
                continue;
            }
            let mut from = Some(start);
            let mut folded = text[start..end].nfc().flat_map(char::to_lowercase).peekable();
            while let Some(c) = folded.next() {
                if letter(c, from.take(), folded.peek().is_none().then_some(end)) {
                    return true;
                }
            }
        }
        false
    }
}

fn advance(letters: &[char], prefixes: &[usize], mut matched: usize, c: char) -> usize {
    while matched > 0 && letters[matched] != c {
        matched = prefixes[matched - 1];
    }
    matched + usize::from(letters[matched] == c)
}

fn single(c: char) -> Option<char> {
    if simple(c) {
        return Some(c.to_ascii_lowercase());
    }
    if is_nfc_quick(std::iter::once(c)) != IsNormalized::Yes {
        return None;
    }
    let mut lower = c.to_lowercase();
    let first = lower.next()?;
    lower.next().is_none().then_some(first)
}

fn simple(c: char) -> bool {
    c.is_ascii() || ('가'..='힣').contains(&c)
}

/// A vowel or final can finish a Hangul syllable even though it is not a combining mark.
fn continues(c: char) -> bool {
    !simple(c) && (('\u{1160}'..='\u{11ff}').contains(&c) || is_combining_mark(c) || canonical_combining_class(c) != 0)
}

/// One needle for each word of what was typed, without repeats.
pub fn words(typed: &str) -> Vec<Needle> {
    let mut needles = Vec::new();
    for needle in typed.split_whitespace().filter_map(Needle::new) {
        if !needles.contains(&needle) {
            needles.push(needle);
        }
    }
    needles
}

pub fn has_all(text: &str, needles: &[Needle]) -> bool {
    needles.iter().all(|needle| needle.is_in(text))
}

/// What touches or overlaps gets a single mark, even for two occurrences of the same word.
pub fn marks(text: &str, needles: &[Needle]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    for needle in needles {
        needle.search(text, true, |range| {
            ranges.push(range);
            false
        });
    }
    ranges.sort_unstable_by_key(|range| range.start);
    let mut joined: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(last) = joined.last_mut().filter(|last| last.end >= range.start) {
            last.end = last.end.max(range.end);
        } else {
            joined.push(range);
        }
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts<'a>(text: &'a str, query: &str) -> Vec<&'a str> {
        let needle = Needle::new(query).unwrap();
        let found = needle.find_in(text);
        assert_eq!(needle.is_in(text), !found.is_empty());
        found.into_iter().map(|range| &text[range]).collect()
    }

    #[test]
    fn white_space_counts_unless_there_is_nothing_else() {
        assert_eq!(Needle::new(""), None);
        assert_eq!(Needle::new(" \t\u{3000}"), None);
        assert_eq!(parts("it IT it", " it "), [" IT "]);
        assert!(parts("", "x").is_empty());
    }

    #[test]
    fn both_spellings_find_the_bytes_of_each_original() {
        for word in ["설정", "é", "Café 설정"] {
            let other: String = word.nfd().collect();
            let text = format!("앞{word} {other}뒤");
            for query in [word, &other] {
                assert_eq!(parts(&text, query), [word, &other]);
            }
        }
        assert_eq!(parts("Ée\u{301}e", "é"), ["É", "e\u{301}"]);
    }

    #[test]
    fn a_syllable_is_not_the_beginning_of_another_one() {
        let text = "각 각 각 가 가";
        for query in ["가", "가"] {
            assert_eq!(parts(text, query), ["가", "가"]);
        }
        assert_eq!(parts(text, "각"), ["각", "각", "각"]);
        assert!(parts(text, "ᆨ").is_empty());
    }

    #[test]
    fn neither_end_can_split_a_cluster_or_a_letter_that_folds_to_two() {
        assert_eq!(parts("İ i\u{307} I", "i"), ["I"]);
        assert_eq!(parts("İ i\u{307} I", "İ"), ["İ", "i\u{307}"]);
        assert_eq!(parts("İxİX", "i\u{307}x"), ["İx", "İX"]);
        assert!(parts("İx", "\u{307}x").is_empty());
        assert!(parts("x\u{301}x\u{fe0f}", "x").is_empty());
        assert_eq!(parts("KKK", "k"), ["K", "K", "K"]);
    }

    #[test]
    fn a_false_start_does_not_hide_a_match_but_a_match_does_not_repeat_its_end() {
        assert_eq!(Needle::new("aaab").unwrap().find_in("aaaaabaaab"), [2..6, 6..10]);
        assert_eq!(Needle::new("aa").unwrap().find_in("aaaaa"), [0..2, 2..4]);
        assert_eq!(marks("banana ana", &words("ana")), [1..6, 7..10]);
    }

    #[test]
    fn each_word_is_needed_once_and_touching_marks_are_one() {
        let needles = words(" é\tOne\nE\u{301}  ONE ");
        assert_eq!(needles, words("É one"));
        assert!(has_all("oneÉ", &needles));
        assert!(!has_all("one", &needles));
        assert!(has_all("", &words("")));
        assert_eq!(marks("oneÉ x one", &needles), [0..5, 8..11]);
        assert_eq!(marks("abcd ab", &words("bc ab d")), [0..4, 5..7]);
    }

    #[test]
    #[ignore = "times a full scan of two long texts"]
    fn finding_a_word_at_the_end_of_five_megabytes_takes_one_pass() {
        for (piece, word) in [("Some text ", "End"), ("한글 문장 ", "설정")] {
            let mut text = piece.repeat(5_000_000 / piece.len());
            let start = text.len();
            text.push_str(word);
            let needle = Needle::new(word).unwrap();
            let now = std::time::Instant::now();
            let found = needle.find_in(&text);
            println!("{piece:?}, {} bytes: {:?}", text.len(), now.elapsed());
            assert_eq!(found.as_slice(), std::slice::from_ref(&(start..text.len())));
        }
    }
}
