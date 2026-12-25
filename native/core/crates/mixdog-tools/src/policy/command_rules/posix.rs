//! The line as `bash` and `sh` read it.

use std::cell::Cell;

use mixdog_protocol::command_rules::CommandDoubt;

use super::parse::Command;
use super::parse::Draft;
use super::parse::Input;
use super::parse::MAX_DEPTH;
use super::parse::Spelling;
use super::parse::Word;

/// Words that begin or go on with a loop, a choice or a function where a command could begin. The commands between them are read; the
/// line as a whole is none that the allowed list answers for.
const KEYWORDS: [&str; 15] = ["if", "then", "elif", "else", "fi", "do", "done", "while", "until", "for", "select", "case", "esac", "function", "coproc"];

struct Heredoc {
    delimiter: String,
    strip_tabs: bool,
    /// Its text is taken as it is; otherwise the commands within it run.
    quoted: bool,
    /// Its command among the finished ones, once that is finished.
    command: Option<usize>,
}

struct Reader<'a> {
    src: &'a [char],
    at: usize,
    depth: usize,
    numbers: &'a Cell<usize>,
    /// The nesting went too deep: what follows is read on the level it stands on.
    flat: bool,
}

pub(super) fn parse(text: &str, numbers: &Cell<usize>) -> Vec<Command> {
    parse_at(text, numbers, 0)
}

fn parse_at(text: &str, numbers: &Cell<usize>, depth: usize) -> Vec<Command> {
    let src: Vec<char> = text.chars().collect();
    let mut reader = Reader { src: &src, at: 0, depth, numbers, flat: false };
    reader.list(None).0
}

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t')
}

fn ends_word(c: char) -> bool {
    is_blank(c) || matches!(c, '\n' | ';' | '&' | '|' | '<' | '>' | '(' | ')')
}

/// `NAME=`, `NAME+=` or `NAME[…]=` at the beginning of a word.
fn assigns(bare: &str) -> bool {
    let Some((name, _)) = bare.split_once('=') else { return false };
    let name = name.strip_suffix('+').unwrap_or(name);
    let name = name.split_once('[').map_or(name, |(name, rest)| if rest.ends_with(']') { name } else { "" });
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `${…}` does no more than give a value: no other command, no assignment and no arithmetic in it.
fn only_gives_a_value(inside: &str) -> bool {
    let inside = inside.strip_prefix(['#', '!']).filter(|rest| !rest.is_empty()).unwrap_or(inside);
    let end = inside.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(inside.len());
    let rest = if end > 0 { &inside[end..] } else { inside.strip_prefix(['@', '*', '#', '?', '$', '!', '-']).unwrap_or("=") };
    let changes_the_value = [":-", ":+", ":?", "-", "+", "#", "%", "/", "^", ","];
    matches!(rest, "" | "[@]" | "[*]") || changes_the_value.iter().any(|begins| rest.starts_with(begins))
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.src.get(self.at).copied()
    }

    fn ahead(&self, by: usize) -> Option<char> {
        self.src.get(self.at + by).copied()
    }

    fn take(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        self.at += usize::from(found);
        found
    }

    /// A backslash at the end of a line joins the next one to it.
    fn skip_blanks(&mut self) {
        loop {
            match self.peek() {
                Some(c) if is_blank(c) => self.at += 1,
                Some('\\') if self.ahead(1) == Some('\n') => self.at += 2,
                Some('\r') if matches!(self.ahead(1), None | Some('\n')) => self.at += 1,
                _ => return,
            }
        }
    }

    /// The commands up to `close`, or to the end of the text; the second value is whether `close` was there.
    fn list(&mut self, close: Option<char>) -> (Vec<Command>, bool) {
        let mut out: Vec<Command> = Vec::new();
        let mut cur = Draft::default();
        let mut heredocs: Vec<Heredoc> = Vec::new();
        // A loop, a choice or a function is open: words like `then` are its own, and `)` ends a pattern of `case`.
        let mut construct = false;
        let mut cases = 0usize;
        let closed = loop {
            self.skip_blanks();
            if std::mem::take(&mut self.flat) {
                self.end(&mut cur, &mut out, &mut heredocs);
            }
            let start = self.at;
            let Some(c) = self.peek() else { break false };
            match c {
                '#' => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                '\n' => {
                    self.at += 1;
                    // An untouched one may still know what is piped into it, from the line before.
                    if !cur.is_untouched() {
                        self.end(&mut cur, &mut out, &mut heredocs);
                    }
                    self.bodies(&mut heredocs, &mut out);
                }
                ';' => {
                    self.at += 1;
                    self.end(&mut cur, &mut out, &mut heredocs);
                }
                '&' if self.ahead(1) == Some('>') => self.redirect(&mut cur, &mut heredocs),
                '&' | '|' => {
                    self.at += 1;
                    let (pipe, joins) = match (c, self.peek()) {
                        ('&', Some('&')) | ('|', Some('|')) => (false, true),
                        ('|', Some('&')) => (true, true),
                        ('|', _) => (true, false),
                        _ => (false, false),
                    };
                    self.at += usize::from(joins);
                    let from = self.end(&mut cur, &mut out, &mut heredocs).or_else(|| out.last().map(|command| command.number));
                    if pipe && let Some(from) = from {
                        cur.input = Input::From(from);
                    }
                    if c == '|' || joins {
                        self.expect_command(&mut cur);
                    }
                }
                '(' if cur.words.is_empty() && self.ahead(1) == Some('(') => {
                    cur.doubt(CommandDoubt::Construct);
                    self.at += 2;
                    self.arithmetic(&mut cur);
                    cur.touch(start, self.at);
                }
                '(' if cur.words.is_empty() => {
                    self.at += 1;
                    self.group(')', &mut cur, &mut out, &mut heredocs);
                }
                '(' => {
                    // `name()` begins a function. Anything else is no line of this shell.
                    self.at += 1;
                    self.skip_blanks();
                    if self.take(')') && cur.words.len() == 1 {
                        cur.no_program = true;
                    }
                    cur.touch(start, self.at);
                    cur.doubt(CommandDoubt::Construct);
                    construct = true;
                    self.end(&mut cur, &mut out, &mut heredocs);
                }
                ')' if close == Some(')') && cases == 0 => {
                    self.at += 1;
                    break true;
                }
                ')' => {
                    self.at += 1;
                    cur.no_program |= construct;
                    if !construct {
                        cur.doubt(CommandDoubt::Unfinished);
                        cur.touch(start, self.at);
                    }
                    self.end(&mut cur, &mut out, &mut heredocs);
                }
                '<' | '>' if self.ahead(1) != Some('(') => self.redirect(&mut cur, &mut heredocs),
                '0'..='9' if self.names_a_stream() => {
                    while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        self.at += 1;
                    }
                    self.redirect(&mut cur, &mut heredocs);
                }
                _ => {
                    let mut spelling = Spelling::default();
                    self.word(&mut spelling, &mut cur);
                    let first = cur.words.is_empty() && !cur.no_program;
                    let plain = spelling.text == spelling.bare && !spelling.open;
                    let text = (plain && (first || spelling.text == "{")).then_some(spelling.text.as_str());
                    match text {
                        Some("}") if close == Some('}') => break true,
                        // They group commands, and `!` turns the outcome round. None of them changes what runs.
                        Some("{" | "}" | "!") if cur.is_untouched() => {}
                        // The body of `function name {`.
                        Some("{") if cur.no_program => {
                            self.end(&mut cur, &mut out, &mut heredocs);
                        }
                        Some("[[") => {
                            cur.touch(start, self.at);
                            self.condition(&mut cur);
                            cur.words.insert(0, Word { text: "[[".into(), literal: true, bare: true });
                        }
                        Some(word) if cur.is_untouched() && KEYWORDS.contains(&word) => {
                            let head = matches!(word, "for" | "select" | "case" | "function");
                            cases = if word == "case" { cases + 1 } else { cases.saturating_sub(usize::from(word == "esac")) };
                            if head || !construct {
                                cur.touch(start, self.at);
                                cur.doubt(CommandDoubt::Construct);
                                cur.no_program = true;
                            }
                            construct = true;
                            if !head {
                                self.end(&mut cur, &mut out, &mut heredocs);
                            }
                        }
                        _ if first && assigns(&spelling.bare) => {
                            cur.doubt(CommandDoubt::Variables);
                            if self.peek() == Some('(') {
                                self.at += 1;
                                self.array(&mut cur);
                            }
                            cur.touch(start, self.at);
                        }
                        _ => {
                            cur.words.push(spelling.into_word());
                            cur.touch(start, self.at);
                        }
                    }
                }
            }
        };
        self.end(&mut cur, &mut out, &mut heredocs);
        for heredoc in heredocs {
            if let Some(command) = heredoc.command {
                out[command].doubt.get_or_insert(CommandDoubt::Unfinished);
            }
        }
        (out, closed)
    }

    /// Ends the command being read. Returns its number.
    fn end(&self, cur: &mut Draft, out: &mut Vec<Command>, heredocs: &mut [Heredoc]) -> Option<usize> {
        let place = out.len();
        let number = std::mem::take(cur).finish(self.src, self.numbers, out);
        for heredoc in heredocs.iter_mut().filter(|heredoc| heredoc.command.is_none()) {
            heredoc.command = number.map(|_| place);
        }
        number
    }

    /// After `&&`, `||` and `|` a command has to come, on a later line at the latest.
    fn expect_command(&mut self, cur: &mut Draft) {
        let before = self.at;
        loop {
            self.skip_blanks();
            match self.peek() {
                Some('\n') => self.at += 1,
                Some('#') => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                Some(';' | '&' | '|' | ')') | None => {
                    cur.touch(before.saturating_sub(2), before);
                    return cur.doubt(CommandDoubt::Unfinished);
                }
                // A here-document's text begins on the next line, so the lines are left to the reader of commands.
                Some(_) => break,
            }
        }
        if self.src[before..self.at].contains(&'\n') {
            self.at = before;
        }
    }

    /// The commands in brackets run as if they stood in the line.
    fn group(&mut self, close: char, cur: &mut Draft, out: &mut Vec<Command>, heredocs: &mut [Heredoc]) {
        let start = self.at - 1;
        self.nested(close, cur);
        if cur.doubt.is_some() {
            cur.touch(start, self.at);
        }
        self.end(cur, out, heredocs);
    }

    fn nested(&mut self, close: char, cur: &mut Draft) {
        if self.depth == MAX_DEPTH {
            self.flat = true;
            return cur.doubt(CommandDoubt::Unfinished);
        }
        self.depth += 1;
        let (commands, closed) = self.list(Some(close));
        self.depth -= 1;
        cur.nested.extend(commands);
        if !closed {
            cur.doubt(CommandDoubt::Unfinished);
        }
    }

    fn names_a_stream(&self) -> bool {
        let rest = &self.src[self.at..];
        rest.iter().find(|c| !c.is_ascii_digit()).is_some_and(|c| matches!(c, '<' | '>'))
    }

    /// One word, up to a blank or an operator.
    fn word(&mut self, to: &mut Spelling, cur: &mut Draft) {
        while let Some(c) = self.peek() {
            match c {
                '<' | '>' if self.ahead(1) == Some('(') => {
                    self.at += 2;
                    to.open = true;
                    self.nested(')', cur);
                }
                c if ends_word(c) => return,
                '\\' => {
                    self.at += 1;
                    match self.peek() {
                        Some('\n') => self.at += 1,
                        Some(c) => {
                            to.quoted(c);
                            self.at += 1;
                        }
                        None => cur.doubt(CommandDoubt::Unfinished),
                    }
                }
                '\'' => {
                    self.at += 1;
                    self.quote(to, cur);
                }
                '"' => {
                    self.at += 1;
                    self.double_quote(to, cur);
                }
                '$' => self.dollar(to, cur, false),
                '`' => self.backticks(to, cur, false),
                '\r' if matches!(self.ahead(1), None | Some('\n')) => self.at += 1,
                c => {
                    // The shell hands a control character on, and nobody sees it in the line.
                    to.open |= c.is_control();
                    to.plain(c);
                    self.at += 1;
                }
            }
            if self.flat {
                return;
            }
        }
    }

    fn quote(&mut self, to: &mut Spelling, cur: &mut Draft) {
        while let Some(c) = self.peek() {
            self.at += 1;
            if c == '\'' {
                return;
            }
            to.quoted(c);
        }
        cur.doubt(CommandDoubt::Unfinished);
    }

    fn double_quote(&mut self, to: &mut Spelling, cur: &mut Draft) {
        while let Some(c) = self.peek() {
            match c {
                '"' => {
                    self.at += 1;
                    return;
                }
                '\\' => {
                    self.at += 1;
                    match self.peek() {
                        Some('\n') => {}
                        Some(c @ ('"' | '\\' | '$' | '`')) => to.quoted(c),
                        Some(c) => {
                            to.quoted('\\');
                            to.quoted(c);
                        }
                        None => break,
                    }
                    self.at += 1;
                }
                '$' => self.dollar(to, cur, true),
                '`' => self.backticks(to, cur, true),
                c => {
                    to.quoted(c);
                    self.at += 1;
                }
            }
            if self.flat {
                return;
            }
        }
        cur.doubt(CommandDoubt::Unfinished);
    }

    /// What `$` begins: a variable, a value in braces, another command, arithmetic, or a quote with escapes in it.
    fn dollar(&mut self, to: &mut Spelling, cur: &mut Draft, quoted: bool) {
        let start = self.at;
        self.at += 1;
        match self.peek() {
            Some('\'') if !quoted => {
                self.at += 1;
                return self.escapes(to, cur);
            }
            Some('"') if !quoted => {
                self.at += 1;
                return self.double_quote(to, cur);
            }
            Some('(') if self.ahead(1) == Some('(') => {
                self.at += 2;
                cur.doubt(CommandDoubt::Construct);
                self.arithmetic(cur);
            }
            Some('(') => {
                self.at += 1;
                self.nested(')', cur);
            }
            Some('{') => {
                self.at += 1;
                self.value(cur, quoted);
            }
            Some('[') => {
                self.at += 1;
                cur.doubt(CommandDoubt::Construct);
                self.until(']', cur, quoted);
            }
            Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                    self.at += 1;
                }
            }
            Some(c) if c.is_ascii_digit() || "@*#?$!-".contains(c) => self.at += 1,
            _ => return if quoted { to.quoted('$') } else { to.plain('$') },
        }
        to.open = true;
        to.any = true;
        for &c in &self.src[start..self.at.min(self.src.len())] {
            to.text.push(c);
            to.bare.push(super::parse::QUOTED);
        }
    }

    /// `$'…'`. An escape that is not known here leaves the word open.
    fn escapes(&mut self, to: &mut Spelling, cur: &mut Draft) {
        while let Some(c) = self.peek() {
            self.at += 1;
            match c {
                '\'' => return,
                '\\' => {
                    let Some(kind) = self.peek() else { break };
                    self.at += 1;
                    let coded = |digits: usize, radix: u32, from: usize| {
                        let code: String = self.src[from.min(self.src.len())..].iter().take(digits).take_while(|c| c.is_digit(radix)).collect();
                        (code.len(), u32::from_str_radix(&code, radix).ok().and_then(char::from_u32))
                    };
                    let (taken, read) = match kind {
                        'n' => (0, Some('\n')),
                        't' => (0, Some('\t')),
                        'r' => (0, Some('\r')),
                        '\\' | '\'' | '"' | '?' => (0, Some(kind)),
                        'x' => coded(2, 16, self.at),
                        'u' => coded(4, 16, self.at),
                        'U' => coded(8, 16, self.at),
                        '0'..='7' => {
                            let (taken, read) = coded(3, 8, self.at - 1);
                            (taken.saturating_sub(1), read)
                        }
                        _ => (0, None),
                    };
                    self.at += taken;
                    match read {
                        Some(c) => to.quoted(c),
                        None => to.open = true,
                    }
                }
                c => to.quoted(c),
            }
        }
        cur.doubt(CommandDoubt::Unfinished);
    }

    /// `${…}`, after the brace. The commands within it run.
    fn value(&mut self, cur: &mut Draft, quoted: bool) {
        if matches!(self.peek(), Some(' ' | '\t' | '\n' | '|')) {
            cur.doubt(CommandDoubt::Construct);
            self.take('|');
            return self.nested('}', cur);
        }
        let start = self.at;
        self.until('}', cur, quoted);
        let inside: String = self.src[start..self.at.saturating_sub(1).max(start)].iter().collect();
        if !only_gives_a_value(&inside) {
            cur.doubt(CommandDoubt::Construct);
        }
    }

    /// Passes over text up to `close` and reads the commands within it. Within double quotes a single one is a quote only for some of
    /// the forms, so nobody relies on it there.
    fn until(&mut self, close: char, cur: &mut Draft, quoted: bool) {
        let mut ignored = Spelling::default();
        while let Some(c) = self.peek() {
            match c {
                c if c == close => {
                    self.at += 1;
                    return;
                }
                '\\' => self.at += 2,
                '\'' if quoted => {
                    self.at += 1;
                    cur.doubt(CommandDoubt::Construct);
                }
                '\'' => {
                    self.at += 1;
                    self.quote(&mut ignored, cur);
                }
                '"' => {
                    self.at += 1;
                    self.double_quote(&mut ignored, cur);
                }
                '$' => self.dollar(&mut ignored, cur, quoted),
                '`' => self.backticks(&mut ignored, cur, quoted),
                _ => self.at += 1,
            }
            if self.flat {
                return;
            }
        }
        self.at = self.at.min(self.src.len());
        cur.doubt(CommandDoubt::Unfinished);
    }

    /// `((…))`, after its opening. Two brackets that do not close together are two of a command's.
    fn arithmetic(&mut self, cur: &mut Draft) {
        let start = self.at;
        let mut open = 2usize;
        while self.at < self.src.len() && !self.flat {
            match self.src[self.at] {
                ')' => {
                    self.at += 1;
                    open -= 1;
                    match open {
                        0 => return,
                        1 if self.peek() != Some(')') => break,
                        _ => {}
                    }
                }
                '(' => {
                    self.at += 1;
                    open += 1;
                }
                _ => {
                    let next = self.src[self.at..].iter().position(|c| matches!(c, '(' | ')')).map_or(self.src.len(), |by| self.at + by);
                    self.scan(next, cur);
                }
            }
        }
        if !self.flat {
            self.at = start - 1;
            self.nested(')', cur);
        }
    }

    /// Reads the commands within plain text up to `end`: a here-document's, or a part of arithmetic.
    fn scan(&mut self, end: usize, cur: &mut Draft) {
        let mut ignored = Spelling::default();
        while self.at < end && !self.flat {
            match self.src[self.at] {
                '\\' => self.at += 2,
                '$' => self.dollar(&mut ignored, cur, true),
                '`' => self.backticks(&mut ignored, cur, false),
                _ => self.at += 1,
            }
        }
        self.at = self.at.min(self.src.len());
    }

    fn backticks(&mut self, to: &mut Spelling, cur: &mut Draft, quoted: bool) {
        self.at += 1;
        let mut inside = String::new();
        let mut closed = false;
        while let Some(c) = self.peek() {
            self.at += 1;
            match c {
                '`' => {
                    closed = true;
                    break;
                }
                '\\' if matches!(self.peek(), Some('`' | '\\' | '$')) || (quoted && self.peek() == Some('"')) => {
                    inside.extend(self.peek());
                    self.at += 1;
                }
                c => inside.push(c),
            }
        }
        to.open = true;
        to.any = true;
        to.quoted('`');
        if !closed {
            cur.doubt(CommandDoubt::Unfinished);
        }
        if self.depth < MAX_DEPTH {
            cur.nested.extend(parse_at(&inside, self.numbers, self.depth + 1));
        } else {
            cur.doubt(CommandDoubt::Unfinished);
        }
    }

    /// `NAME=(…)`, after the bracket: its words are values.
    fn array(&mut self, cur: &mut Draft) {
        let mut ignored = Spelling::default();
        loop {
            self.skip_blanks();
            match self.peek() {
                Some(')') => {
                    self.at += 1;
                    return;
                }
                None => return cur.doubt(CommandDoubt::Unfinished),
                Some(c) if ends_word(c) && !matches!(c, '<' | '>') => self.at += 1,
                Some(_) => {
                    let before = self.at;
                    self.word(&mut ignored, cur);
                    self.at = self.at.max(before + 1);
                    if self.flat {
                        return;
                    }
                }
            }
        }
    }

    /// `[[ … ]]`, after its opening: `&&`, `<` and brackets are its own there.
    fn condition(&mut self, cur: &mut Draft) {
        cur.doubt(CommandDoubt::Construct);
        while let Some(c) = self.peek() {
            let start = self.at;
            if c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')') || (matches!(c, '<' | '>') && self.ahead(1) != Some('(')) {
                self.at += 1;
                continue;
            }
            let mut spelling = Spelling::default();
            self.word(&mut spelling, cur);
            cur.touch(start, self.at);
            if spelling.bare == "]]" || self.flat {
                return;
            }
            cur.words.push(spelling.into_word());
        }
        cur.doubt(CommandDoubt::Unfinished);
    }

    /// A redirection, at its operator. The digits before it are passed.
    fn redirect(&mut self, cur: &mut Draft, heredocs: &mut Vec<Heredoc>) {
        let start = self.at;
        let both = self.take('&');
        let out = self.peek() == Some('>');
        self.at += 1;
        let mut copies = false;
        let mut writes = out || both;
        if out {
            if !self.take('>') && !self.take('|') {
                copies = self.take('&');
            }
        } else if self.take('<') {
            if self.take('<') {
                self.skip_blanks();
                let text = self.target(cur);
                cur.input = Input::Text(text.text);
                return cur.touch(start, self.at);
            }
            return self.heredoc(start, cur, heredocs);
        } else if self.take('>') {
            writes = true;
        } else {
            copies = self.take('&');
        }
        self.skip_blanks();
        let target = self.target(cur);
        cur.touch(start, self.at);
        let stream = copies && target.literal && target.text.trim_end_matches('-').chars().all(|c| c.is_ascii_digit());
        let harmless = target.literal && matches!(target.text.as_str(), "/dev/null" | "/dev/stdout" | "/dev/stderr");
        if !stream && !harmless && (writes || target.text.starts_with("/dev/tcp/") || target.text.starts_with("/dev/udp/")) {
            cur.doubt(CommandDoubt::Output);
        }
        if !writes && cur.input == Input::Unsaid {
            cur.input = Input::File;
        }
    }

    fn target(&mut self, cur: &mut Draft) -> Word {
        let mut spelling = Spelling::default();
        let before = self.at;
        self.word(&mut spelling, cur);
        if self.at == before {
            cur.doubt(CommandDoubt::Unfinished);
        }
        spelling.into_word()
    }

    fn heredoc(&mut self, start: usize, cur: &mut Draft, heredocs: &mut Vec<Heredoc>) {
        let strip_tabs = self.take('-');
        self.skip_blanks();
        let before = self.at;
        let mut spelling = Spelling::default();
        self.word(&mut spelling, cur);
        cur.touch(start, self.at);
        if self.at == before {
            return cur.doubt(CommandDoubt::Unfinished);
        }
        // The word after `<<` is taken as it is written: `$X` there is no variable.
        heredocs.push(Heredoc { quoted: spelling.text != spelling.bare, delimiter: spelling.text, strip_tabs, command: None });
    }

    /// The texts of the here-documents that a line opened, from the next line on.
    fn bodies(&mut self, heredocs: &mut Vec<Heredoc>, out: &mut Vec<Command>) {
        for heredoc in std::mem::take(heredocs) {
            let start = self.at;
            let mut body = String::new();
            let mut ended = false;
            let mut text_end = start;
            // Without quotes round the delimiter a backslash joins two lines, and the joined line can be the last.
            let mut joined = String::new();
            while self.at < self.src.len() {
                let line_end = self.src[self.at..].iter().position(|c| *c == '\n').map_or(self.src.len(), |by| self.at + by);
                let line: String = self.src[self.at..line_end].iter().collect();
                self.at = (line_end + 1).min(self.src.len());
                let line = if heredoc.strip_tabs { line.trim_start_matches('\t') } else { &line };
                let line = line.strip_suffix('\r').unwrap_or(line);
                let goes_on = !heredoc.quoted && line.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1;
                joined.push_str(if goes_on { &line[..line.len() - 1] } else { line });
                if goes_on {
                    continue;
                }
                if joined == heredoc.delimiter {
                    ended = true;
                    break;
                }
                text_end = line_end;
                body.push_str(&joined);
                body.push('\n');
                joined.clear();
            }
            let after = self.at;
            let mut within = Draft::default();
            if !heredoc.quoted {
                self.at = start;
                self.scan(text_end, &mut within);
                self.flat = false;
                self.at = after;
            }
            if !ended {
                within.doubt(CommandDoubt::Unfinished);
            }
            if let Some(command) = heredoc.command.and_then(|place| out.get_mut(place)) {
                command.input = Input::Text(body);
                command.doubt = command.doubt.or(within.doubt);
                within.doubt = None;
            }
            within.finish(self.src, self.numbers, out);
        }
    }
}
