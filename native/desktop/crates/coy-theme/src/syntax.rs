//! A small CSS tokenizer for one declaration value (CSS Syntax 3, §4): the component values the colour and `calc()`
//! readers walk. Comments are dropped, a run of whitespace is one token, and `(…)` and functions nest.

/// One component value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cv {
    Whitespace,
    Ident(String),
    /// A function, its name ASCII-lowercased, with its arguments.
    Function(String, Vec<Cv>),
    Hash(String),
    String(String),
    Number(f64),
    Percentage(f64),
    /// A number with a unit, the unit ASCII-lowercased.
    Dimension(f64, String),
    Comma,
    Delim(char),
    /// A `(…)`, `[…]` or `{…}` block: its opening bracket and contents.
    Block(char, Vec<Cv>),
}

/// The component values of `text`.
pub(crate) fn parse(text: &str) -> Vec<Cv> {
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    let (values, _) = values_until(&chars, &mut at, None);
    values
}

/// `cvs` without leading and trailing whitespace.
pub(crate) fn trim(cvs: &[Cv]) -> &[Cv] {
    let start = cvs.iter().position(|cv| *cv != Cv::Whitespace).unwrap_or(cvs.len());
    let end = cvs.iter().rposition(|cv| *cv != Cv::Whitespace).map_or(start, |at| at + 1);
    &cvs[start..end]
}

/// `cvs` split at its commas, each part trimmed.
pub(crate) fn split_commas(cvs: &[Cv]) -> Vec<&[Cv]> {
    cvs.split(|cv| *cv == Cv::Comma).map(trim).collect()
}

/// Values up to `close` (or the end, which closes every open block), and whether `close` was found.
fn values_until(chars: &[char], at: &mut usize, close: Option<char>) -> (Vec<Cv>, bool) {
    let mut out = Vec::new();
    while *at < chars.len() {
        let c = chars[*at];
        if Some(c) == close {
            *at += 1;
            return (out, true);
        }
        if c == '/' && chars.get(*at + 1) == Some(&'*') {
            *at += 2;
            while *at < chars.len() && !(chars[*at] == '*' && chars.get(*at + 1) == Some(&'/')) {
                *at += 1;
            }
            *at = (*at + 2).min(chars.len());
            continue;
        }
        if is_whitespace(c) {
            while *at < chars.len() && is_whitespace(chars[*at]) {
                *at += 1;
            }
            if out.last() != Some(&Cv::Whitespace) {
                out.push(Cv::Whitespace);
            }
            continue;
        }
        if c == '"' || c == '\'' {
            out.push(Cv::String(string(chars, at)));
            continue;
        }
        if starts_number(chars, *at) {
            out.push(numeric(chars, at));
            continue;
        }
        if starts_ident(chars, *at) {
            let name = ident(chars, at);
            if chars.get(*at) == Some(&'(') {
                *at += 1;
                let (args, _) = values_until(chars, at, Some(')'));
                out.push(Cv::Function(name.to_ascii_lowercase(), args));
            } else {
                out.push(Cv::Ident(name));
            }
            continue;
        }
        *at += 1;
        match c {
            '#' if *at < chars.len() && is_name(chars[*at]) => {
                let mut name = String::new();
                while *at < chars.len() && is_name(chars[*at]) {
                    name.push(chars[*at]);
                    *at += 1;
                }
                out.push(Cv::Hash(name));
            }
            '(' | '[' | '{' => {
                let closing = match c {
                    '(' => ')',
                    '[' => ']',
                    _ => '}',
                };
                let (inner, _) = values_until(chars, at, Some(closing));
                out.push(Cv::Block(c, inner));
            }
            ',' => out.push(Cv::Comma),
            _ => out.push(Cv::Delim(c)),
        }
    }
    (out, false)
}

fn is_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || !c.is_ascii()
}

fn is_name(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '-'
}

fn starts_ident(chars: &[char], at: usize) -> bool {
    match chars.get(at) {
        Some('-') => matches!(chars.get(at + 1), Some(&c) if is_name_start(c) || c == '-' || c == '\\'),
        Some('\\') => chars.get(at + 1).is_some_and(|&c| c != '\n'),
        Some(&c) => is_name_start(c),
        None => false,
    }
}

fn starts_number(chars: &[char], at: usize) -> bool {
    let digit = |offset: usize| chars.get(at + offset).is_some_and(char::is_ascii_digit);
    match chars.get(at) {
        Some('+' | '-') => digit(1) || (chars.get(at + 1) == Some(&'.') && digit(2)),
        Some('.') => digit(1),
        Some(c) => c.is_ascii_digit(),
        None => false,
    }
}

fn ident(chars: &[char], at: &mut usize) -> String {
    let mut out = String::new();
    while *at < chars.len() {
        let c = chars[*at];
        if c == '\\' && chars.get(*at + 1).is_some_and(|&next| next != '\n') {
            out.push(chars[*at + 1]);
            *at += 2;
        } else if is_name(c) {
            out.push(c);
            *at += 1;
        } else {
            break;
        }
    }
    out
}

fn numeric(chars: &[char], at: &mut usize) -> Cv {
    let start = *at;
    if matches!(chars[*at], '+' | '-') {
        *at += 1;
    }
    let digits = |at: &mut usize| {
        while *at < chars.len() && chars[*at].is_ascii_digit() {
            *at += 1;
        }
    };
    digits(at);
    if chars.get(*at) == Some(&'.') && chars.get(*at + 1).is_some_and(char::is_ascii_digit) {
        *at += 1;
        digits(at);
    }
    if matches!(chars.get(*at), Some('e' | 'E')) {
        let sign = usize::from(matches!(chars.get(*at + 1), Some('+' | '-')));
        if chars.get(*at + 1 + sign).is_some_and(char::is_ascii_digit) {
            *at += 1 + sign;
            digits(at);
        }
    }
    let number: String = chars[start..*at].iter().collect();
    let value = number.parse::<f64>().unwrap_or(f64::NAN);
    if chars.get(*at) == Some(&'%') {
        *at += 1;
        Cv::Percentage(value)
    } else if starts_ident(chars, *at) {
        Cv::Dimension(value, ident(chars, at).to_ascii_lowercase())
    } else {
        Cv::Number(value)
    }
}

fn string(chars: &[char], at: &mut usize) -> String {
    let quote = chars[*at];
    *at += 1;
    let mut out = String::new();
    while *at < chars.len() {
        let c = chars[*at];
        *at += 1;
        if c == quote || c == '\n' {
            break;
        }
        if c == '\\' {
            if let Some(&next) = chars.get(*at) {
                *at += 1;
                if next != '\n' {
                    out.push(next);
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbers_units_and_functions() {
        assert_eq!(
            parse("calc(12px * -1.5e1) 50% .5"),
            vec![
                Cv::Function("calc".into(), vec![Cv::Dimension(12.0, "px".into()), Cv::Whitespace, Cv::Delim('*'), Cv::Whitespace, Cv::Number(-15.0)]),
                Cv::Whitespace,
                Cv::Percentage(50.0),
                Cv::Whitespace,
                Cv::Number(0.5),
            ]
        );
    }

    #[test]
    fn tells_idents_from_signs() {
        assert_eq!(parse("-apple-system")[0], Cv::Ident("-apple-system".into()));
        assert_eq!(parse("--mx-text")[0], Cv::Ident("--mx-text".into()));
        assert_eq!(parse("a - b")[2], Cv::Delim('-'));
        assert_eq!(parse("RGB(1 2 3)")[0], Cv::Function("rgb".into(), vec![Cv::Number(1.0), Cv::Whitespace, Cv::Number(2.0), Cv::Whitespace, Cv::Number(3.0)]));
    }

    #[test]
    fn drops_comments_and_reads_strings() {
        assert_eq!(parse("a/**/b \"x\\\"y\""), vec![Cv::Ident("a".into()), Cv::Ident("b".into()), Cv::Whitespace, Cv::String("x\"y".into())]);
        assert_eq!(parse("#FfF"), vec![Cv::Hash("FfF".into())]);
    }
}
