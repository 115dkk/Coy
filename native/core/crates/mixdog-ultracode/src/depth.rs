//! How deep a source nests, told before a parser recurses into it.
//!
//! Boa's parser and compiler recurse on the native stack with no bound of their own, and running out of stack ends the whole
//! process, not the run. The threads that parse have a large stack ([`STACK`]), and this pass refuses what would still not fit.

/// Address space, not memory: a thread only takes the pages it touches.
pub(crate) const STACK: usize = 256 << 20;

/// `work` on a thread with [`STACK`]. The caller waits for it; `None` when the thread did not start or `work` panicked.
pub(crate) fn on_a_large_stack<T: Send>(work: impl FnOnce() -> T + Send) -> Option<T> {
    std::thread::scope(|scope| std::thread::Builder::new().name("ultracode-read".to_owned()).stack_size(STACK).spawn_scoped(scope, work).ok()?.join().ok())
}

/// Measured on Boa 0.22 (2026-12-22, a development build, whose frames are the largest): a level of brackets takes up to 175 KB
/// of stack, an operator that takes an operand on its right up to 20 KB.
const BRACKETS: usize = 400;
const OPERATORS: usize = 8_000;

/// Words that take a statement or an expression after them, so that a row of them nests.
const NESTING_WORDS: [&[u8]; 14] =
    [b"if", b"else", b"for", b"while", b"do", b"new", b"typeof", b"void", b"delete", b"await", b"yield", b"async", b"extends", b"in"];

/// The line on which `source` first nests too deep.
///
/// It is no parser: it counts brackets, and the operators since the last separator at each level of them, which is as deep as they
/// can nest. Texts, comments and regular expressions are passed over, those last by the same guess an editor makes.
pub(crate) fn too_deep(source: &str) -> Option<u32> {
    let mut scan = Scan { bytes: source.as_bytes(), at: 0, line: 1 };
    let mut open = vec![Level::default()];
    // The operators of all open levels.
    let mut operators = 0;
    // Whether an operand came last, so that a `/` divides.
    let mut operand = false;
    while let Some(byte) = scan.next() {
        let mut nests = false;
        match byte {
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            b'/' if scan.peek() == Some(b'/') => scan.skip_line(),
            b'/' if scan.peek() == Some(b'*') => scan.skip_comment(),
            b'/' if !operand => {
                scan.skip_until(b'/');
                operand = true;
            }
            b'\'' | b'"' => {
                scan.skip_until(byte);
                operand = true;
            }
            b'(' | b'[' | b'{' => {
                open.push(Level::default());
                operand = false;
            }
            b'`' => {
                if scan.skip_template() {
                    open.push(Level { operators: 0, template: true });
                }
                operand = true;
            }
            b')' | b']' | b'}' => {
                if open.len() > 1 {
                    let level = open.pop().unwrap_or_default();
                    operators -= level.operators;
                    if level.template && scan.skip_template() {
                        open.push(level.emptied());
                    }
                }
                // `f()()()` and `a[0][0]` nest to the left.
                nests = true;
                operand = byte != b'}';
            }
            b';' | b',' => {
                operators -= open.last_mut().map_or(0, Level::empty);
                operand = false;
            }
            byte if byte.is_ascii_punctuation() && !matches!(byte, b'_' | b'$' | b'#' | b'@' | b'\\') => {
                nests = true;
                operand = false;
            }
            _ => {
                let word = scan.word();
                if matches!(word, b"const" | b"let") {
                    // Only a statement of its own starts with these, whether or not the one before ended with a semicolon.
                    operators -= open.last_mut().map_or(0, Level::empty);
                }
                nests = NESTING_WORDS.contains(&word);
                operand = !nests && !matches!(word, b"return" | b"case" | b"throw" | b"of" | b"instanceof");
            }
        }
        if nests && let Some(level) = open.last_mut() {
            level.operators += 1;
            operators += 1;
        }
        if open.len() > BRACKETS || operators > OPERATORS {
            return Some(scan.line);
        }
    }
    None
}

/// What is known of one open bracket.
#[derive(Default)]
struct Level {
    /// Operators since its last separator.
    operators: usize,
    /// It is the `${` of a template, whose text goes on after it.
    template: bool,
}

impl Level {
    fn empty(&mut self) -> usize {
        std::mem::take(&mut self.operators)
    }

    fn emptied(self) -> Level {
        Level { operators: 0, ..self }
    }
}

struct Scan<'a> {
    bytes: &'a [u8],
    at: usize,
    line: u32,
}

impl<'a> Scan<'a> {
    fn next(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.at += 1;
        self.line += u32::from(byte == b'\n');
        Some(byte)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    /// The word whose first byte was just read. Bytes beyond ASCII belong to words.
    fn word(&mut self) -> &'a [u8] {
        let start = self.at - 1;
        while self.peek().is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || !byte.is_ascii()) {
            self.at += 1;
        }
        &self.bytes[start..self.at]
    }

    fn skip_line(&mut self) {
        while self.peek().is_some_and(|byte| byte != b'\n') {
            self.at += 1;
        }
    }

    fn skip_comment(&mut self) {
        self.next();
        while let Some(byte) = self.next() {
            if byte == b'*' && self.peek() == Some(b'/') {
                self.next();
                return;
            }
        }
    }

    /// Past the end of a string or a regular expression, which is on the same line. Without one there it was neither.
    fn skip_until(&mut self, end: u8) {
        let start = self.at;
        let mut class = false;
        while let Some(byte) = self.peek().filter(|byte| *byte != b'\n') {
            self.at += 1;
            match byte {
                b'\\' => self.at += usize::from(self.peek().is_some_and(|byte| byte != b'\n')),
                b'[' if end == b'/' => class = true,
                b']' => class = false,
                byte if byte == end && !class => return,
                _ => {}
            }
        }
        self.at = start;
    }

    /// Past the text of a template; `true` when it stopped after a `${`.
    fn skip_template(&mut self) -> bool {
        while let Some(byte) = self.next() {
            match byte {
                b'\\' => {
                    self.next();
                }
                b'`' => return false,
                b'$' if self.peek() == Some(b'{') => {
                    self.next();
                    return true;
                }
                _ => {}
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ordinary_script_is_not_deep() {
        let line = "const answer = await agent(`Read ${file}: is it (a) done, or (b) not? Say so.`, { label: 'read', schema: { type: 'object' } })\n";
        assert_eq!(too_deep(&line.repeat(1_400)), None, "without a semicolon anywhere");
        assert_eq!(too_deep(&"x = f(a) || g(b) / 2 + h[c]; if (x) { y.z = -x }\n".repeat(3_000)), None);
    }

    #[test]
    fn what_a_text_or_a_comment_holds_does_not_count() {
        let page = "| - [ ] a ((( | ---- | {x: [ | if new do ... it's \\` and \"so |\n".repeat(1_000);
        for text in [format!("log(`{page}`)"), format!("/* {page} */"), format!("// {}", page.replace('\n', "\n// ")), format!("log(`${{a}}{page}${{b}}`)")] {
            assert_eq!(too_deep(&text), None);
            assert_eq!(too_deep(&format!("{text}\n{}", "(".repeat(500))), Some(text.matches('\n').count() as u32 + 2), "what comes after counts");
        }
        assert_eq!(too_deep(&"x.replace(/[`'\"/([{]/g, '('); a = b / c / d;\n".repeat(3_000)), None);
        assert_eq!(too_deep(&format!("x = /`/;{}", "(".repeat(500))), Some(1), "a quote in a regular expression opens no text");
    }

    #[test]
    fn rows_that_nest_are_deep_whatever_they_are_made_of() {
        for row in [
            "(",
            "[",
            "{a:",
            "`${",
            "!",
            "- ",
            "a=>",
            "a=",
            "a?a:",
            "if(a)",
            "if(a){}else ",
            "typeof ",
            "new ",
            "await ",
            "f()()",
            ".a",
            "+1",
            "do ",
            "`${'(' + ",
            "/a/ * ",
        ] {
            let source = format!("ok;\n{}", row.repeat(20_000));
            assert_eq!(too_deep(&source), Some(2), "{row}");
        }
    }

    #[test]
    fn closing_brackets_that_were_never_opened_are_left_to_the_parser() {
        assert_eq!(too_deep(&")".repeat(5_000)), None);
    }
}
