//! The core searches by line but replaces in the file as one text: `"[^"]*"` can cross a line, `^foo` misses later lines, and new matches get replaced too.
//! Instead, make the new text from just the hits shown, and give the core both it and the text it must still find there.

use mixdog_js::{Caps, JsRegex};

use super::results::{Asked, Hit, escape_literal};

/// How one answer's results are replaced.
pub struct Rule {
    pattern: JsRegex,
    word: Option<JsRegex>,
    replacement: String,
    groups: usize,
    expand: bool,
}

/// One of the results is no longer where it was. Nothing in this file should be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved;

impl Rule {
    /// `None` when the pattern does not compile here.
    pub fn new(asked: &Asked, replacement: &str) -> Option<Rule> {
        let (query, regex) = asked.pattern();
        let source = if regex { query } else { escape_literal(&query) };
        let pattern = JsRegex::new(&source, if asked.match_case { "u" } else { "iu" }).ok()?;
        // The core counts letters and numbers, not every alphabetic character and not just ASCII as in JavaScript's `\w`.
        let word = if asked.whole_word { Some(JsRegex::new(r"[\p{L}\p{N}_]", "u").ok()?) } else { None };
        Some(Rule { pattern, word, replacement: replacement.into(), groups: groups(&source), expand: asked.regex })
    }

    /// Why what was typed is no pattern, in the words of the engine: `Unterminated group`.
    pub fn fault(asked: &Asked) -> Option<String> {
        let message = JsRegex::new(&asked.query, "u").err().filter(|_| asked.regex)?;
        Some(message.rsplit_once(": ").map_or(message.as_str(), |(_, fault)| fault).to_owned())
    }

    /// A preview cannot tell how a pattern ends, or what `$'` means, if the core may have cut the line.
    pub fn instead_of(&self, hit: &Hit) -> Option<String> {
        // A character of two units may have been left out at the thousandth unit. There is no separate flag for a cut.
        if hit.preview.encode_utf16().count() >= 999 || hit.line == 0 {
            return None;
        }
        let mut out = String::new();
        self.on_line(&hit.preview, &[hit], |caps| self.write(&mut out, &hit.preview, caps)).ok()?;
        Some(out)
    }

    /// Read the whole line from its beginning, even for a single hit: an earlier match can rule out a later one.
    fn on_line(&self, line: &str, hits: &[&Hit], mut accept: impl FnMut(&Caps<'_>)) -> Result<(), Moved> {
        let mut hits = hits.iter().copied();
        let (mut cursor, mut column) = (0, 1);
        let mut hit = hits.next().ok_or(Moved)?;
        for caps in self.pattern.captures_iter(line) {
            let range = caps.range();
            let before = line.get(cursor..range.start).ok_or(Moved)?;
            let found = line.get(range.clone()).ok_or(Moved)?;
            column += before.encode_utf16().count();
            let end_column = column + found.encode_utf16().count();
            if column > hit.column {
                return Err(Moved);
            }
            if column == hit.column {
                if end_column != hit.end_column || found != hit.text || !self.accepts(line, range.start, range.end) {
                    return Err(Moved);
                }
                accept(&caps);
                let Some(next) = hits.next() else { return Ok(()) };
                hit = next;
            }
            cursor = range.end;
            column = end_column;
        }
        Err(Moved)
    }

    fn accepts(&self, line: &str, start: usize, end: usize) -> bool {
        let Some(word) = &self.word else { return true };
        let is_word = |c: char| word.is_match(c.encode_utf8(&mut [0; 4]));
        !line[..start].chars().next_back().is_some_and(is_word) && !line[end..].chars().next().is_some_and(is_word)
    }

    /// A plain query may travel as a pattern of two spellings. Its replacement is still literal.
    fn write(&self, out: &mut String, line: &str, caps: &Caps<'_>) {
        if !self.expand {
            out.push_str(&self.replacement);
            return;
        }
        let range = caps.range();
        let mut rest = self.replacement.as_str();
        while let Some((plain, after)) = rest.split_once('$') {
            out.push_str(plain);
            let (value, taken) = match after.as_bytes().first() {
                Some(b'$') => ("$", 1),
                Some(b'&') => (&line[range.clone()], 1),
                Some(b'`') => (&line[..range.start], 1),
                Some(b'\'') => (&line[range.end..], 1),
                Some(b'0'..=b'9') => {
                    // The core leaves an unknown two-digit group intact rather than trying just the first digit.
                    let digits = after.bytes().take(2).take_while(u8::is_ascii_digit).count();
                    let group = after[..digits].parse::<usize>().unwrap_or(0);
                    if (1..=self.groups).contains(&group) { (caps.get(group).unwrap_or(""), digits) } else { ("$", 0) }
                }
                _ => ("$", 0),
            };
            out.push_str(value);
            rest = &after[taken..];
        }
        out.push_str(rest);
    }
}

/// Never ask the engine for a group it does not have. Only named captures among the `(?` forms have a number.
fn groups(source: &str) -> usize {
    let mut count = 0;
    let mut class = false;
    let mut chars = source.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => class = true,
            ']' => class = false,
            '(' if !class => {
                let rest = chars.as_str();
                if !rest.starts_with('?') || rest.strip_prefix("?<").is_some_and(|name| !name.starts_with(['=', '!'])) {
                    count += 1;
                }
            }
            _ => {}
        }
    }
    count
}

/// Replace just these hits, all from the same reading of the file. A changed or missing one rules out the whole edit.
pub fn replaced(text: &str, hits: &[Hit], rule: &Rule) -> Result<String, Moved> {
    let mut ordered: Vec<_> = hits.iter().collect();
    ordered.sort_unstable_by_key(|hit| (hit.line, hit.column));
    let mut left = ordered.as_slice();
    let mut out = String::with_capacity(text.len());
    let (mut offset, mut copied) = (0, 0);
    for (index, raw) in text.split('\n').enumerate() {
        let Some(next) = left.first() else { break };
        let number = index + 1;
        if next.line == number {
            let count = left.iter().take_while(|hit| hit.line == number).count();
            let (here, rest) = left.split_at(count);
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            rule.on_line(line, here, |caps| {
                let range = caps.range();
                out.push_str(&text[copied..offset + range.start]);
                rule.write(&mut out, line, caps);
                copied = offset + range.end;
            })?;
            left = rest;
        }
        offset += raw.len() + 1;
    }
    if !left.is_empty() {
        return Err(Moved);
    }
    out.push_str(&text[copied..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_normalization::UnicodeNormalization;

    fn hit(line: usize, column: usize, preview: &str, text: &str) -> Hit {
        Hit { line, column, end_column: column + text.encode_utf16().count(), preview: preview.into(), text: text.into() }
    }

    fn pattern(query: &str, replacement: &str) -> Rule {
        Rule::new(&Asked { query: query.into(), regex: true, ..Asked::default() }, replacement).unwrap()
    }

    #[test]
    fn a_quote_at_the_end_of_a_line_cannot_reach_into_the_next_one() {
        let rule = pattern(r#""[^"]*""#, "x");
        let text = "say \"one\" and \"\nsay \"two\"\n";
        let hits = [hit(1, 5, "say \"one\" and \"", "\"one\""), hit(2, 5, "say \"two\"", "\"two\"")];
        assert_eq!(replaced(text, &hits, &rule).as_deref(), Ok("say x and \"\nsay x\n"));
    }

    #[test]
    fn each_line_has_its_own_beginning_and_keeps_its_own_ending() {
        let rule = pattern("^foo", "bar");
        let hits = [hit(3, 1, "foo", "foo"), hit(1, 1, "foo", "foo"), hit(2, 1, "foo", "foo")];
        assert_eq!(replaced("foo\r\nfoo\nfoo", &hits, &rule).as_deref(), Ok("bar\r\nbar\nbar"));
        let ends = [hit(1, 2, "a", ""), hit(2, 1, "", ""), hit(3, 1, "", "")];
        assert_eq!(replaced("a\r\n\n", &ends, &pattern("$", "!")).as_deref(), Ok("a!\r\n!\n!"));
        assert_eq!(replaced("", &ends[1..], &rule), Err(Moved));
    }

    #[test]
    fn an_empty_match_inserts_without_losing_characters() {
        let hits = [hit(1, 2, "ab", ""), hit(1, 1, "ab", "")];
        assert_eq!(replaced("ab", &hits, &pattern("(?=.)", "_")).as_deref(), Ok("_a_b"));
        assert_eq!(replaced("", &[hit(1, 1, "", "")], &pattern("^", "start")).as_deref(), Ok("start"));
        assert_eq!(replaced("ab", &[], &pattern("^", "_")).as_deref(), Ok("ab"));
    }

    #[test]
    fn only_the_hits_shown_are_replaced_in_their_original_columns() {
        let line = "\u{1f600}key=1 key=2 key=3";
        let hits = [hit(1, 15, line, "key=3"), hit(1, 3, line, "key=1")];
        let rule = pattern(r"key=(\d)", "$1[$&]$$");
        assert_eq!(rule.instead_of(&hits[0]).as_deref(), Some("3[key=3]$"));
        assert_eq!(replaced(line, &hits, &rule).as_deref(), Ok("\u{1f600}1[key=1]$ key=2 3[key=3]$"));
        assert_eq!(replaced("key=1\nkey=2\n", &[hit(1, 1, "key=1", "key=1")], &rule).as_deref(), Ok("1[key=1]$\nkey=2\n"));
    }

    #[test]
    fn the_input_of_a_replacement_is_the_original_line() {
        let rule = pattern("[ab]", "($`:$')");
        let hits = [hit(2, 1, "ab", "a"), hit(2, 2, "ab", "b")];
        assert_eq!(rule.instead_of(&hits[1]).as_deref(), Some("(a:)"));
        assert_eq!(replaced("first\nab\r\nlast", &hits, &rule).as_deref(), Ok("first\n(:b)(a:)\r\nlast"));
    }

    #[test]
    fn absent_groups_stay_literal_but_an_unmatched_group_is_empty() {
        assert_eq!(groups(r"\((?:[\](])(?=a)(?!b)(?<=c)(?<!d)(?<letter>x)(a)\\(b)"), 3);
        let rule = pattern(r"(?<letter>a)(b)?", "$01:$1:$2:$0:$00:$3:$10:$99:$x:$");
        assert_eq!(rule.instead_of(&hit(1, 1, "a", "a")).as_deref(), Some("a:a::$0:$00:$3:$10:$99:$x:$"));
        let rule = pattern("(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)", "$10$1");
        assert_eq!(rule.instead_of(&hit(1, 1, "abcdefghij", "abcdefghij")).as_deref(), Some("ja"));
    }

    #[test]
    fn dollars_in_a_literal_are_literal_even_when_it_has_two_spellings() {
        for query in ["a.*", "설정."] {
            let other: String = query.nfd().collect();
            let line = format!("{query} {other}");
            let rule = Rule::new(&Asked { query: query.into(), ..Asked::default() }, "$1$$$&").unwrap();
            let hits = [hit(1, 1, &line, query), hit(1, 2 + query.encode_utf16().count(), &line, &other)];
            assert_eq!(rule.instead_of(&hits[1]).as_deref(), Some("$1$$$&"));
            assert_eq!(replaced(&line, &hits, &rule).as_deref(), Ok("$1$$$& $1$$$&"));
        }
    }

    #[test]
    fn the_letters_numbers_and_underscores_on_both_sides_count_for_whole_words() {
        let mut asked = Asked { query: "foo".into(), whole_word: true, ..Asked::default() };
        let rule = Rule::new(&asked, "x").unwrap();
        let shown = hit(1, 2, " Foo!", "Foo");
        assert_eq!(rule.instead_of(&shown).as_deref(), Some("x"));
        for line in ["aFoo!", "한Foo!", " Foo_", " FooⅣ", "_Foo ", " Foo0"] {
            assert_eq!(replaced(line, std::slice::from_ref(&shown), &rule), Err(Moved), "{line}");
        }
        assert_eq!(replaced("!Foo\u{301}", std::slice::from_ref(&shown), &rule).as_deref(), Ok("!x\u{301}"));
        asked.match_case = true;
        assert_eq!(Rule::new(&asked, "x").unwrap().instead_of(&shown), None);
    }

    #[test]
    fn one_changed_result_rules_out_the_whole_edit() {
        let hits = [hit(1, 1, "aa", "aa"), hit(2, 2, " aa", "aa")];
        let rule = pattern("aa", "b");
        for text in ["aa\n AA", "aa\naa", "aa\naaa", "aa\n ab", "aa", "aa\n  aa"] {
            assert_eq!(replaced(text, &hits, &rule), Err(Moved), "{text}");
        }
        assert_eq!(replaced("aa", &[hits[0].clone(), hits[0].clone()], &rule), Err(Moved));
        assert_eq!(rule.instead_of(&hit(1, 1, "Aa", "aa")), None);
        assert!(Rule::new(&Asked { query: "(".into(), regex: true, ..Asked::default() }, "").is_none());
    }

    #[test]
    fn a_line_too_long_to_preview_can_still_be_edited() {
        let rule = pattern("z", "<$'>");
        let line = format!("{}zabc", "a".repeat(1010));
        let shown = hit(1, 1011, &line[..1000], "z");
        assert_eq!(rule.instead_of(&shown), None);
        assert_eq!(replaced(&line, &[shown], &rule), Ok(format!("{}<abc>abc", "a".repeat(1010))));
        for length in [999, 1000] {
            assert_eq!(rule.instead_of(&hit(1, 1, &"z".repeat(length), "z")), None);
        }
    }

    #[test]
    fn two_thousand_hits_can_share_a_long_line() {
        let piece = format!("{}x", " ".repeat(499));
        let hits: Vec<_> = (1..=2000).rev().map(|n| hit(1, n * 500, "", "x")).collect();
        assert_eq!(replaced(&piece.repeat(2000), &hits, &pattern("x", "")), Ok(" ".repeat(998_000)));
    }
}
