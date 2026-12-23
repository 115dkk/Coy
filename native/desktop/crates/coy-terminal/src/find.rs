//! Finding text in a terminal.

use regex::{Regex, RegexBuilder};

use crate::{Page, Point};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    /// `A` and `a` are two letters.
    pub case: bool,
    /// The text is a regular expression.
    pub pattern: bool,
}

/// Where a match stands, from its first cell to its last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub start: Point,
    pub end: Point,
}

/// What looks for a query. It can go to another thread.
#[derive(Clone, Debug)]
pub struct Finder {
    expression: Regex,
}

impl Finder {
    /// `None` for nothing to look for, and for a pattern that is not one (yet).
    pub fn new(query: &Query) -> Option<Finder> {
        if query.text.is_empty() {
            return None;
        }
        let pattern = if query.pattern { query.text.clone() } else { regex::escape(&query.text) };
        let expression = RegexBuilder::new(&pattern).case_insensitive(!query.case).size_limit(2 << 20).build().ok()?;
        Some(Finder { expression })
    }

    /// The matches in a page, from its top on. A match of no width is none.
    pub fn matches(&self, page: &Page) -> Vec<Match> {
        let mut matches = Vec::new();
        for line in &page.lines {
            for found in self.expression.find_iter(&line.text) {
                if !found.is_empty() {
                    let (start, end) = line.points(found.range());
                    matches.push(Match { start, end });
                }
            }
        }
        matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::sample;

    #[test]
    fn a_page_extends_to_both_ends_of_a_wrapped_line() {
        let mut screen = sample(5, 4);
        screen.feed("Abcd한글.Éabc\r\nend".as_bytes());
        let (page, next) = screen.page(1..2);
        assert_eq!(next, Some(3));
        assert_eq!(screen.page(3..5).1, None);
        let query = Query { text: "^abcd한글\\.éabc$".into(), pattern: true, case: false };
        let matches = Finder::new(&query).unwrap().matches(&page);
        assert_eq!(matches, [Match { start: screen.cell(0, 0), end: screen.cell(2, 3) }]);
        assert!(Finder::new(&Query { case: true, ..query }).unwrap().matches(&page).is_empty());
        let literal = |text: &str| Finder::new(&Query { text: text.into(), ..Query::default() }).unwrap().matches(&page);
        assert_eq!(literal("한"), [Match { start: screen.cell(1, 0), end: screen.cell(1, 1) }]);
        assert_eq!(literal("."), [Match { start: screen.cell(1, 4), end: screen.cell(1, 4) }]);
    }

    #[test]
    fn empty_and_invalid_patterns_never_match() {
        let mut screen = sample(8, 2);
        screen.feed("e\u{301}\r\nb".as_bytes());
        let (page, _) = screen.page(0..2);
        let make = |text: &str| Finder::new(&Query { text: text.to_owned(), case: false, pattern: true });
        for text in ["", "[", "a{99999999}"] {
            assert!(make(text).is_none());
        }
        for text in ["^", "$", "(?s)e.*b"] {
            assert!(make(text).unwrap().matches(&page).is_empty());
        }
        assert_eq!(make("\u{301}").unwrap().matches(&page), [Match { start: screen.cell(0, 0), end: screen.cell(0, 0) }]);
    }
}
