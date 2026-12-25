//! The text behind `cmd /c`, as far as the forbidden list has to see into it. The allowed list answers for plain commands only.

use std::cell::Cell;

use mixdog_protocol::command_rules::CommandDoubt;

use super::parse::Command;
use super::parse::Draft;
use super::parse::Spelling;
use super::parse::Word;

pub(super) fn parse(text: &str, numbers: &Cell<usize>) -> Vec<Command> {
    let src: Vec<char> = text.chars().collect();
    let mut out: Vec<Command> = Vec::new();
    let mut cur = Draft::default();
    let mut end = |cur: &mut Draft| {
        let mut draft = std::mem::take(cur);
        while let from @ 1.. = behind_head(&draft.words) {
            draft.doubt(CommandDoubt::Construct);
            draft.words.drain(..from);
        }
        draft.finish(&src, numbers, &mut out);
    };
    let mut at = 0;
    while let Some(&c) = src.get(at) {
        let start = at;
        match c {
            '\n' | '&' | '|' => {
                at += 1;
                end(&mut cur);
            }
            '(' | ')' => {
                at += 1;
                cur.touch(start, at);
                cur.doubt(CommandDoubt::Construct);
                end(&mut cur);
            }
            c if c.is_whitespace() => at += 1,
            c if c.is_ascii_digit() && matches!(src.get(at + 1), Some('<' | '>')) => at += 1,
            '<' | '>' => {
                at += src[at..].iter().take_while(|next| **next == c).count();
                let copies = src.get(at) == Some(&'&');
                at += usize::from(copies);
                at += src[at..].iter().take_while(|c| c.is_whitespace() && **c != '\n').count();
                let target = word(&src, &mut at, &mut cur);
                cur.touch(start, at);
                if c == '>' && !copies && !target.text.eq_ignore_ascii_case("nul") {
                    cur.doubt(CommandDoubt::Output);
                }
            }
            _ => {
                let mut word = word(&src, &mut at, &mut cur);
                if cur.words.is_empty()
                    && let Some(rest) = word.text.strip_prefix('@')
                {
                    word.text = rest.to_owned();
                }
                cur.touch(start, at);
                if !word.text.is_empty() {
                    cur.words.push(word);
                }
            }
        }
    }
    end(&mut cur);
    out
}

/// How many words `if`, `for` and `else` take before the command they run.
fn behind_head(words: &[Word]) -> usize {
    let lower: Vec<String> = words.iter().take(8).map(|word| word.text.to_ascii_lowercase()).collect();
    let is = |at: usize, names: &[&str]| lower.get(at).is_some_and(|word| names.contains(&word.as_str()));
    let count = match lower.first().map(String::as_str) {
        Some("do" | "else") => 1,
        // Its command stands behind the brackets of `in ( … )`, after `do`.
        Some("for") => words.len(),
        Some("if") => {
            let mut at = 1;
            while is(at, &["/i", "not"]) {
                at += 1;
            }
            if is(at, &["exist", "defined", "errorlevel", "cmdextversion"]) {
                at + 2
            } else if is(at + 1, &["==", "equ", "neq", "lss", "leq", "gtr", "geq"]) {
                at + 3
            } else {
                at + 1
            }
        }
        _ => 0,
    };
    count.min(words.len())
}

fn word(src: &[char], at: &mut usize, cur: &mut Draft) -> Word {
    let mut spelling = Spelling::default();
    let mut quoted = false;
    while let Some(&c) = src.get(*at) {
        match c {
            '"' => quoted = !quoted,
            c if quoted => spelling.quoted(c),
            c if c.is_whitespace() || matches!(c, '&' | '|' | '<' | '>' | '(' | ')') => break,
            '^' => {
                *at += 1;
                spelling.open = true;
                if let Some(&c) = src.get(*at) {
                    spelling.quoted(c);
                }
            }
            c => spelling.plain(c),
        }
        // The value of a variable is put in before the line is read, with every `&` in it.
        if matches!(c, '%' | '!') {
            spelling.open = true;
            cur.doubt(CommandDoubt::Hidden);
        }
        spelling.open |= c.is_control();
        *at += 1;
    }
    *at = (*at).min(src.len());
    if quoted {
        cur.doubt(CommandDoubt::Unfinished);
    }
    spelling.into_word()
}
