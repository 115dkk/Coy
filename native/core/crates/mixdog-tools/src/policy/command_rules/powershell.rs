//! The line as PowerShell reads it: commands, what they join, and the script blocks and brackets within them. An expression runs no
//! command by its first word, but it can do anything a program can, so the allowed list never answers for one.

use std::cell::Cell;

use mixdog_protocol::command_rules::CommandDoubt;

use super::parse::Command;
use super::parse::Draft;
use super::parse::Input;
use super::parse::MAX_DEPTH;
use super::parse::QUOTED;
use super::parse::Spelling;
use super::parse::Word;

/// Words of the language where a command could begin. `foreach` behind a `|` is `ForEach-Object`.
const KEYWORDS: [&str; 18] = [
    "if", "elseif", "else", "switch", "while", "for", "foreach", "do", "until", "try", "catch", "finally", "trap", "param", "begin", "process", "end", "return",
];
/// The ones whose rest belongs to them and names no command.
const HEADS: [&str; 11] = ["function", "filter", "workflow", "class", "enum", "using", "data", "exit", "throw", "break", "continue"];

struct Reader<'a> {
    src: &'a [char],
    at: usize,
    depth: usize,
    numbers: &'a Cell<usize>,
    /// The nesting went too deep: what follows is read on the level it stands on.
    flat: bool,
    /// The commands read now stand in the body of a loop, a condition or a function, which is told already.
    in_construct: bool,
}

pub(super) fn parse(text: &str, numbers: &Cell<usize>) -> Vec<Command> {
    let src: Vec<char> = text.chars().collect();
    let mut reader = Reader { src: &src, at: 0, depth: 0, numbers, flat: false, in_construct: false };
    reader.list(None).0
}

fn is_newline(c: char) -> bool {
    matches!(c, '\n' | '\r')
}

fn is_blank(c: char) -> bool {
    c.is_whitespace() && !is_newline(c)
}

/// PowerShell takes the curly quotes of a word processor for its own.
fn is_single_quote(c: char) -> bool {
    matches!(c, '\'' | '\u{2018}'..='\u{201b}')
}

fn is_double_quote(c: char) -> bool {
    matches!(c, '"' | '\u{201c}'..='\u{201e}')
}

/// And its long dashes for a hyphen.
fn is_long_dash(c: char) -> bool {
    matches!(c, '\u{2013}'..='\u{2015}')
}

fn ends_word(c: char) -> bool {
    c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '{' | '}' | '<' | '>')
}

/// A first word that is a value: `5`, `1..9`, `-not`, `!`.
fn is_expression(bare: &str) -> bool {
    let number = bare.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    bare.starts_with(['!', '-', '+', ',']) || (number.is_empty() && bare.starts_with(|c: char| c.is_ascii_digit()))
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

    /// A backtick at the end of a line joins the next one to it.
    fn skip_blanks(&mut self) {
        loop {
            match self.peek() {
                Some(c) if is_blank(c) => self.at += 1,
                Some('`') if self.ahead(1) == Some('\n') => self.at += 2,
                Some('`') if self.ahead(1) == Some('\r') => self.at += if self.ahead(2) == Some('\n') { 3 } else { 2 },
                _ => return,
            }
        }
    }

    /// The commands up to `close`, or to the end of the text; the second value is whether `close` was there.
    fn list(&mut self, close: Option<char>) -> (Vec<Command>, bool) {
        let mut out: Vec<Command> = Vec::new();
        let mut cur = Draft::default();
        let mut construct = std::mem::take(&mut self.in_construct);
        // `&` or `.` stood before the next word: whatever it is, it names what runs.
        let mut called = false;
        // The bracket behind `if` and its like holds its condition.
        let mut condition = false;
        let mut heredocs: Vec<String> = Vec::new();
        let closed = loop {
            self.skip_blanks();
            if std::mem::take(&mut self.flat) {
                self.end(&mut cur, &mut called, &mut out);
            }
            let start = self.at;
            let Some(c) = self.peek() else { break false };
            match c {
                '#' => {
                    while self.peek().is_some_and(|c| !is_newline(c)) {
                        self.at += 1;
                    }
                }
                '<' if self.ahead(1) == Some('#') => {
                    let end = (self.at + 2..self.src.len().saturating_sub(1)).find(|&at| self.src[at] == '#' && self.src[at + 1] == '>');
                    self.at = end.map_or(self.src.len(), |at| at + 2);
                    if end.is_none() {
                        cur.touch(start, self.at);
                        cur.doubt(CommandDoubt::Unfinished);
                    }
                }
                ';' | '\n' | '\r' => {
                    self.at += 1;
                    // An untouched one may still know what is piped into it, from the line before.
                    if !cur.is_untouched() {
                        self.end(&mut cur, &mut called, &mut out);
                    }
                    if c != ';' {
                        self.pass_over(std::mem::take(&mut heredocs));
                    }
                }
                '&' if self.ahead(1) != Some('&') && cur.is_untouched() => {
                    self.at += 1;
                    called = true;
                    cur.touch(start, self.at);
                }
                '&' | '|' => {
                    self.at += 1;
                    let joins = self.take(c);
                    let value = cur.value.take().map(Input::Text);
                    let number = self.end(&mut cur, &mut called, &mut out);
                    if c == '|' && !joins {
                        let from = || number.or_else(|| out.last().map(|command| command.number)).map(Input::From);
                        cur.input = value.or_else(from).unwrap_or_default();
                    }
                    if c == '|' || joins {
                        self.expect_command(&mut cur);
                    }
                }
                c if Some(c) == close => {
                    self.at += 1;
                    break true;
                }
                ')' | '}' => {
                    self.at += 1;
                    cur.touch(start, self.at);
                    cur.doubt(CommandDoubt::Unfinished);
                    self.end(&mut cur, &mut called, &mut out);
                }
                '(' if condition => {
                    self.at += 1;
                    condition = false;
                    self.told(')', &mut cur);
                    self.end(&mut cur, &mut called, &mut out);
                }
                '{' if cur.is_untouched() || called || cur.no_program => {
                    if !cur.is_untouched() || !construct {
                        cur.touch(start, self.at + 1);
                        cur.doubt(CommandDoubt::Construct);
                    }
                    self.at += 1;
                    condition = false;
                    self.told('}', &mut cur);
                    self.end(&mut cur, &mut called, &mut out);
                }
                '<' => {
                    self.at += 1;
                    if self.take('<') {
                        heredocs.extend(self.heredoc());
                    }
                    cur.touch(start, self.at);
                    cur.doubt(CommandDoubt::Construct);
                }
                '>' => self.redirect(&mut cur),
                '1'..='6' | '*' if self.ahead(1) == Some('>') => {
                    self.at += 1;
                    self.redirect(&mut cur);
                }
                _ => {
                    condition = false;
                    let first = cur.words.is_empty() && !cur.no_program;
                    let value = first && !called && (matches!(c, '(' | '$' | '[' | '@') || is_single_quote(c) || is_double_quote(c));
                    if first && c == '.' && self.ahead(1).is_none_or(char::is_whitespace) {
                        self.at += 1;
                        called = true;
                        cur.touch(start, self.at);
                        continue;
                    }
                    let mut spelling = Spelling::default();
                    self.word(&mut spelling, &mut cur);
                    self.at = self.at.max(start + 1);
                    cur.touch(start, self.at);
                    let plain = !spelling.open && spelling.text == spelling.bare;
                    let keyword = spelling.text.to_ascii_lowercase();
                    let piped = cur.input != Input::Unsaid;
                    if plain && matches!(keyword.as_str(), "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "??=") && (cur.no_program || cur.words.len() == 1) {
                        cur.no_program = true;
                        // The value that is set may be a command's.
                        cur.doubt = Some(CommandDoubt::Variables);
                        self.end(&mut cur, &mut called, &mut out);
                    } else if plain && first && !called && !piped && HEADS.contains(&keyword.as_str()) {
                        cur.no_program = true;
                        cur.doubt(CommandDoubt::Construct);
                        construct = true;
                    } else if plain && first && !called && !piped && KEYWORDS.contains(&keyword.as_str()) {
                        cur.no_program = true;
                        if !construct {
                            cur.doubt(CommandDoubt::Construct);
                        }
                        construct = true;
                        condition = !matches!(keyword.as_str(), "return" | "else" | "do" | "try" | "finally");
                        self.end(&mut cur, &mut called, &mut out);
                    } else if plain && spelling.text == "--%" {
                        self.verbatim(&mut cur);
                    } else if value && !spelling.open && !matches!(c, '(' | '$' | '[') {
                        cur.no_program = true;
                        cur.value = Some(spelling.text);
                    } else {
                        if value || cur.value.take().is_some() || (first && !called && plain && is_expression(&spelling.bare)) {
                            cur.no_program = true;
                            cur.doubt(CommandDoubt::Construct);
                        }
                        cur.words.push(spelling.into_word());
                    }
                }
            }
        };
        self.end(&mut cur, &mut called, &mut out);
        (out, closed)
    }

    /// The last line of a here-document, behind its `<<`. PowerShell has none, but the shell tool turns what a model writes in the way
    /// of `bash` into a text of PowerShell's, and a script of Python is no list of commands.
    fn heredoc(&mut self) -> Option<String> {
        self.take('-');
        self.skip_blanks();
        let quote = self.peek().filter(|c| matches!(c, '\'' | '"'));
        self.at += usize::from(quote.is_some());
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            self.at += 1;
        }
        let name: String = self.src[start..self.at].iter().collect();
        let closed = quote.is_none_or(|quote| self.take(quote));
        (closed && !name.is_empty()).then_some(name)
    }

    fn pass_over(&mut self, heredocs: Vec<String>) {
        for last in heredocs {
            while self.at < self.src.len() {
                let end = self.src[self.at..].iter().position(|c| *c == '\n').map_or(self.src.len(), |by| self.at + by);
                let line: String = self.src[self.at..end].iter().collect();
                self.at = (end + 1).min(self.src.len());
                if line.trim_end_matches('\r') == last {
                    break;
                }
            }
        }
    }

    /// Ends the command being read. Returns its number.
    fn end(&self, cur: &mut Draft, called: &mut bool, out: &mut Vec<Command>) -> Option<usize> {
        *called = false;
        std::mem::take(cur).finish(self.src, self.numbers, out)
    }

    /// After `&&`, `||` and `|` a command has to come, on a later line at the latest.
    fn expect_command(&mut self, cur: &mut Draft) {
        let before = self.at;
        loop {
            self.skip_blanks();
            match self.peek() {
                Some(c) if is_newline(c) => self.at += 1,
                Some('#') => {
                    while self.peek().is_some_and(|c| !is_newline(c)) {
                        self.at += 1;
                    }
                }
                Some(';' | '|' | ')' | '}') | None => {
                    cur.touch(before.saturating_sub(2), before);
                    return cur.doubt(CommandDoubt::Unfinished);
                }
                Some(_) => return,
            }
        }
    }

    fn nested(&mut self, close: char, cur: &mut Draft) -> Vec<Command> {
        if self.depth == MAX_DEPTH {
            self.flat = true;
            cur.doubt(CommandDoubt::Unfinished);
            return Vec::new();
        }
        self.depth += 1;
        let (commands, closed) = self.list(Some(close));
        self.depth -= 1;
        self.in_construct = false;
        if !closed {
            cur.doubt(CommandDoubt::Unfinished);
        }
        commands
    }

    /// The commands of a body or a condition. Its expressions are not told one by one: what they stand in is unreadable already.
    fn told(&mut self, close: char, cur: &mut Draft) {
        self.in_construct = true;
        let commands = self.nested(close, cur);
        cur.nested.extend(commands.into_iter().filter(|command| !command.words.is_empty()));
    }

    /// `$(…)` and `(…)`: every command in them runs, and an expression among them is one more thing that nobody knows.
    fn group(&mut self, cur: &mut Draft) {
        let commands = self.nested(')', cur);
        cur.nested.extend(commands);
    }

    /// One word, up to a blank or an operator. A bracket or a block at its beginning is a word.
    fn word(&mut self, to: &mut Spelling, cur: &mut Draft) {
        let start = self.at;
        let quoted_first = self.peek().is_some_and(|c| is_single_quote(c) || is_double_quote(c));
        while let Some(c) = self.peek() {
            let first = self.at == start;
            match c {
                '(' if first => {
                    self.at += 1;
                    self.group(cur);
                    self.opened(start, to);
                }
                '{' if first => {
                    self.at += 1;
                    cur.doubt(CommandDoubt::Construct);
                    self.told('}', cur);
                    return self.opened(start, to);
                }
                '@' if first => match self.ahead(1) {
                    Some('(') => {
                        self.at += 2;
                        self.group(cur);
                        self.opened(start, to);
                    }
                    Some('{') => {
                        self.at += 2;
                        cur.doubt(CommandDoubt::Construct);
                        self.told('}', cur);
                        return self.opened(start, to);
                    }
                    Some(quote) if is_single_quote(quote) || is_double_quote(quote) => return self.here_string(is_double_quote(quote), to, cur),
                    _ => {
                        self.at += 1;
                        to.plain('@');
                        to.open = true;
                    }
                },
                // `$x.Run()` calls what the value has, wherever it stands.
                '(' => return cur.doubt(CommandDoubt::Construct),
                c if ends_word(c) => return,
                '`' => {
                    self.at += 1;
                    self.escape(to, cur);
                }
                '$' => self.dollar(to, cur),
                c if is_single_quote(c) => {
                    self.at += 1;
                    self.quote(to, cur);
                }
                c if is_double_quote(c) => {
                    self.at += 1;
                    self.double_quote(to, cur);
                }
                c => {
                    self.at += 1;
                    to.open |= c.is_control() || is_long_dash(c);
                    to.plain(if is_long_dash(c) { '-' } else { c });
                }
            }
            if self.flat {
                return;
            }
            // A word that begins with a quote ends with it: what follows is another word, and it is not clear which.
            if quoted_first && first && self.peek().is_some_and(|c| !ends_word(c)) {
                to.open = true;
            }
        }
    }

    /// Marks the word as one that its text does not tell.
    fn opened(&self, start: usize, to: &mut Spelling) {
        to.open = true;
        for &c in &self.src[start..self.at.min(self.src.len())] {
            to.quoted(c);
        }
    }

    fn escape(&mut self, to: &mut Spelling, cur: &mut Draft) {
        let Some(c) = self.peek() else { return cur.doubt(CommandDoubt::Unfinished) };
        self.at += 1;
        match c {
            'n' => to.quoted('\n'),
            't' => to.quoted('\t'),
            'r' => to.quoted('\r'),
            '0' | 'a' | 'b' | 'e' | 'f' | 'u' | 'v' => {
                to.quoted(QUOTED);
                to.open = true;
            }
            c => to.quoted(c),
        }
    }

    fn quote(&mut self, to: &mut Spelling, cur: &mut Draft) {
        while let Some(c) = self.peek() {
            self.at += 1;
            if is_single_quote(c) {
                if !self.peek().is_some_and(is_single_quote) {
                    return;
                }
                self.at += 1;
            }
            to.quoted(c);
        }
        cur.doubt(CommandDoubt::Unfinished);
    }

    fn double_quote(&mut self, to: &mut Spelling, cur: &mut Draft) {
        while let Some(c) = self.peek() {
            match c {
                '`' => {
                    self.at += 1;
                    self.escape(to, cur);
                }
                '$' => self.dollar(to, cur),
                c if is_double_quote(c) => {
                    self.at += 1;
                    if !self.peek().is_some_and(is_double_quote) {
                        return;
                    }
                    self.at += 1;
                    to.quoted(c);
                }
                c => {
                    self.at += 1;
                    to.quoted(c);
                }
            }
            if self.flat {
                return;
            }
        }
        cur.doubt(CommandDoubt::Unfinished);
    }

    fn dollar(&mut self, to: &mut Spelling, cur: &mut Draft) {
        let start = self.at;
        self.at += 1;
        match self.peek() {
            Some('(') => {
                self.at += 1;
                self.group(cur);
            }
            Some('{') => {
                while self.peek().is_some_and(|c| c != '}') {
                    self.at += 1;
                }
                if !self.take('}') {
                    cur.doubt(CommandDoubt::Unfinished);
                }
            }
            Some(c) if c.is_alphanumeric() || c == '_' => {
                while self.peek().is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | ':')) {
                    self.at += 1;
                }
            }
            Some('$' | '?' | '^') => self.at += 1,
            _ => return to.quoted('$'),
        }
        self.opened(start, to);
    }

    /// `@'` or `@"` with its text on the lines behind it, up to a line that begins with the quote and `@`.
    fn here_string(&mut self, expands: bool, to: &mut Spelling, cur: &mut Draft) {
        self.at += 2;
        while self.peek().is_some_and(is_blank) {
            self.at += 1;
        }
        let is_quote = if expands { is_double_quote } else { is_single_quote };
        if !self.peek().is_some_and(is_newline) {
            return cur.doubt(CommandDoubt::Unfinished);
        }
        let ends = |at: usize| is_newline(self.src[at - 1]) && is_quote(self.src[at]) && self.src.get(at + 1) == Some(&'@');
        let Some(end) = (self.at + 1..self.src.len()).find(|&at| ends(at)) else {
            self.at = self.src.len();
            return cur.doubt(CommandDoubt::Unfinished);
        };
        self.at += if self.peek() == Some('\r') && self.ahead(1) == Some('\n') { 2 } else { 1 };
        while self.at + 1 < end && !self.flat {
            match self.src[self.at] {
                '$' if expands => self.dollar(to, cur),
                '`' if expands => {
                    self.at += 1;
                    self.escape(to, cur);
                }
                c => {
                    self.at += 1;
                    to.quoted(c);
                }
            }
        }
        self.at = end + 2;
    }

    /// Behind `--%` the line is the program's own up to its end.
    fn verbatim(&mut self, cur: &mut Draft) {
        let start = self.at;
        while self.peek().is_some_and(|c| !is_newline(c) && c != '|') {
            self.at += 1;
        }
        let rest: String = self.src[start..self.at].iter().collect();
        cur.words.extend(rest.split_whitespace().map(|word| Word::literal(word.trim_matches('"'))));
        cur.touch(start, self.at);
        cur.doubt(CommandDoubt::Construct);
    }

    /// A redirection, at its `>`. The number before it is passed.
    fn redirect(&mut self, cur: &mut Draft) {
        let start = self.at;
        self.at += 1;
        self.take('>');
        if self.peek() == Some('&') && self.ahead(1).is_some_and(|c| c.is_ascii_digit()) {
            self.at += 2;
            return cur.touch(start, self.at);
        }
        self.skip_blanks();
        let mut spelling = Spelling::default();
        let before = self.at;
        self.word(&mut spelling, cur);
        cur.touch(start, self.at);
        if self.at == before {
            cur.doubt(CommandDoubt::Unfinished);
        } else if !spelling.text.eq_ignore_ascii_case("$null") && spelling.text != "/dev/null" {
            // The shell tool makes `$null` of `/dev/null`.
            cur.doubt(CommandDoubt::Output);
        }
    }
}
