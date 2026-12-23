//! What is pasted.

use crate::Mode;

/// What stands before and behind a paste for a program that asked for it. Until it has read the second, everything is pasted to it.
pub const BEGINS: &[u8] = b"\x1b[200~";
pub const ENDS: &[u8] = b"\x1b[201~";

/// The bytes that a paste sends. A program that asked for it gets the text between marks, and the text cannot end them itself.
pub fn bytes(text: &str, mode: Mode) -> Vec<u8> {
    let bracketed = mode.contains(Mode::BRACKETED_PASTE);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                out.push('\r');
            }
            '\n' => out.push('\r'),
            // The second begins a sequence too, in one character.
            '\x1b' | '\x03' | '\u{80}'..='\u{9f}' => (),
            _ if bracketed || c == '\t' || !c.is_control() => out.push(c),
            _ => (),
        }
    }
    if bracketed { [BEGINS, out.as_bytes(), ENDS].concat() } else { out.into_bytes() }
}

/// Whether a shell would run lines of this before the person has seen them: it has several, and the program takes no marks. One line with
/// a line end behind it is not several.
pub fn runs_lines(text: &str, mode: Mode) -> bool {
    if mode.contains(Mode::BRACKETED_PASTE) {
        return false;
    }
    let body = text.strip_suffix("\r\n").or_else(|| text.strip_suffix(['\r', '\n'])).unwrap_or(text);
    body.contains(['\r', '\n'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_cannot_close_the_paste() {
        let text = "a\r\nb\rc\n\t\x03\x1b[201~\x07\u{9b}한";
        assert_eq!(bytes(text, Mode::NONE), "a\rb\rc\r\t[201~한".as_bytes());
        assert_eq!(bytes(text, Mode::BRACKETED_PASTE), "\x1b[200~a\rb\rc\r\t[201~\x07한\x1b[201~".as_bytes());
        assert!(!runs_lines("a\r\n", Mode::NONE));
        assert!(runs_lines("a\rb", Mode::NONE));
        assert!(runs_lines("a\n\n", Mode::NONE));
        assert!(!runs_lines(text, Mode::BRACKETED_PASTE));
    }
}
