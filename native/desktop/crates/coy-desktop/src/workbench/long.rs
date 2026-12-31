//! Lines that are too long to be drawn. The Kit's editor shapes the whole of a line again after each edit, and its viewer of a diff the whole of
//! each that is in view: with a file that a tool has put into one line the window stands still for seconds (0.65 s for 278 KB, 7.9 s for
//! 3.4 MB in an optimised build). So of such a line the beginning is shown, and a mark that says how much is not. A file that has one is
//! only looked at, and what is copied from it is always the whole text.

use std::ops::Range;

/// A file with a longer line is not edited, and the line is cut. It counts as JavaScript and the Kit do, in units of UTF-16.
const LONG: usize = 20_000;
/// So much of it is shown, and no more than the second of all such lines together: the editor wraps every line of the file before it shows the
/// first, and of text that has Hangul and Latin letters in it a million units take it more than two seconds. But so much of each.
const SHOWN: usize = 10_000;
const TOGETHER: usize = 300_000;
const LEAST: usize = 500;

/// Whether a line is longer than this.
fn is_over(line: &str, units: usize) -> bool {
    // No text has more of these units than it has bytes.
    line.len() > units && line.encode_utf16().nth(units).is_some()
}

/// Whether a line is too long to be edited.
pub fn is_long(line: &str) -> bool {
    is_over(line, LONG)
}

/// What stands for a line that is longer than `most`, and the byte from which on it leaves something out.
pub fn shown(line: &str, most: usize) -> Option<(String, usize)> {
    if !is_over(line, most) {
        return None;
    }
    let mut units = 0;
    let end = line.char_indices().find(|(_, c)| {
        units += c.len_utf16();
        units > most
    });
    let end = end.map_or(line.len(), |(at, _)| at);
    Some((format!("{} \u{2026} (+{})", &line[..end], grouped(line[end..].chars().count())), end))
}

/// A number with a space between its thousands, as it is read in every language.
pub fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let parts: Vec<_> = digits.as_bytes().rchunks(3).rev().map(|part| std::str::from_utf8(part).unwrap_or_default()).collect();
    parts.join("\u{202f}")
}

/// A place where something is left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    /// The mark, in bytes of the text that is shown.
    mark: Range<usize>,
    /// What it stands for, in bytes of the whole text.
    left: Range<usize>,
}

/// The text with every long line cut, and where; `None` when none is.
pub fn cut(whole: &str) -> Option<(String, Vec<Cut>)> {
    let count = whole.split('\n').filter(|line| is_long(line)).count();
    let most = TOGETHER.checked_div(count)?.clamp(LEAST, SHOWN);
    let (mut text, mut cuts, mut at) = (String::new(), Vec::new(), 0);
    for line in whole.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        match is_long(body).then(|| shown(body, most)).flatten() {
            Some((shown, end)) => {
                cuts.push(Cut { mark: text.len() + end..text.len() + shown.len(), left: at + end..at + body.len() });
                text.push_str(&shown);
                text.push_str(&line[body.len()..]);
            }
            None => text.push_str(line),
        }
        at += line.len();
    }
    Some((text, cuts))
}

/// The part of the whole text that a part of the shown one stands for. Of a mark there is no part: it is all that it leaves out.
pub fn meant(cuts: &[Cut], part: Range<usize>) -> Range<usize> {
    let place = |at: usize, is_end: bool| {
        // The last mark that begins before it.
        let before = cuts.partition_point(|cut| cut.mark.start < at).checked_sub(1).map(|cut| &cuts[cut]);
        match before {
            None => at,
            Some(cut) if at < cut.mark.end => {
                if is_end {
                    cut.left.end
                } else {
                    cut.left.start
                }
            }
            Some(cut) => cut.left.end + (at - cut.mark.end),
        }
    };
    place(part.start, false)..place(part.end, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_line_over_the_limit_is_cut() {
        assert!(!is_long(&"a".repeat(LONG)) && is_long(&"a".repeat(LONG + 1)));
        assert!(!is_long(&"가".repeat(LONG)), "three bytes each, and one unit");
        assert!(is_long(&"\u{1f600}".repeat(LONG / 2 + 1)), "two units each");
        let (text, end) = shown(&"가".repeat(LONG + 1), SHOWN).unwrap();
        assert_eq!((end, &text[end..]), (3 * SHOWN, " \u{2026} (+10\u{202f}001)"));
        // It ends before a character that would go over it.
        let (_, end) = shown(&format!("a{}", "\u{1f600}".repeat(LONG)), SHOWN).unwrap();
        assert_eq!(end, 1 + 4 * (SHOWN / 2 - 1));
        assert_eq!([grouped(0), grouped(999), grouped(1_234_567)], ["0", "999", "1\u{202f}234\u{202f}567"]);
    }

    #[test]
    fn many_long_lines_share_what_can_be_shown_at_once() {
        let of = |count: usize| cut(&format!("{}\n", "a".repeat(LONG + 1)).repeat(count)).unwrap().0;
        assert!(of(30).len() > 30 * SHOWN && of(300).len() < TOGETHER + 300 * 20);
        assert_eq!(of(300).lines().count(), 300);
        assert_eq!(cut(&format!("{}\n", "a".repeat(LONG)).repeat(3)), None, "none of them is too long");
    }

    #[test]
    fn what_is_chosen_stands_for_the_whole_text() {
        let long = "가나".repeat(LONG);
        let whole = format!("one\n{long}\ntwo\n{long}");
        let (text, cuts) = cut(&whole).unwrap();
        assert_eq!((text.lines().count(), cuts.len()), (4, 2));
        assert!(text.len() < 70_000);
        let of = |part: Range<usize>| &whole[meant(&cuts, part)];
        assert_eq!(of(0..text.len()), whole);
        assert_eq!((of(0..3), of(4..10)), ("one", "가나"));
        let second = text.find("two").unwrap();
        assert_eq!(of(second..second + 3), "two");
        assert_eq!(of(4..second), format!("{long}\n"));
        // From the middle of a mark on, and up to it.
        let mark = text.find('\u{2026}').unwrap();
        assert_eq!(of(mark..second), &whole[4 + 3 * SHOWN..whole.find("two").unwrap()]);
        assert_eq!(of(4..mark - 1), &long[..3 * SHOWN], "what stands before the mark, and no more");
        assert_eq!(cut("a\nb"), None);
    }
}
