//! Names a peer gives itself.

/// The longest name of a phone or a host, in characters.
pub const MAX_NAME_CHARS: usize = 64;

/// A peer's own words made fit to be shown beside a question about trust: one line, at most [`MAX_NAME_CHARS`] characters,
/// without control characters and without the invisible ones that reorder or hide what stands around them. `None` when
/// nothing is left.
pub fn clean_name(text: &str) -> Option<String> {
    let mut clean = String::new();
    let mut kept = 0;
    for word in text.split(|character: char| character.is_whitespace() || character.is_control()) {
        let mut visible = word.chars().filter(|character| !is_invisible(*character)).peekable();
        if visible.peek().is_none() {
            continue;
        }
        // A space needs a character after it, so it is no last one.
        if kept > 0 && kept + 2 <= MAX_NAME_CHARS {
            clean.push(' ');
            kept += 1;
        } else if kept > 0 {
            break;
        }
        for character in visible.take(MAX_NAME_CHARS - kept) {
            clean.push(character);
            kept += 1;
        }
    }
    (!clean.is_empty()).then_some(clean)
}

/// The characters Unicode gives no picture of their own: marks of direction, joiners, fillers, selectors, tags. They change or
/// hide the text around them, and a name that has only them would look like no name.
fn is_invisible(character: char) -> bool {
    matches!(character,
        '\u{ad}' | '\u{34f}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{890}'..='\u{891}' | '\u{8e2}'
        | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}'
        | '\u{fff0}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}' | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_visible_line() {
        assert_eq!(clean_name("Galaxy Z Fold7").as_deref(), Some("Galaxy Z Fold7"));
        assert_eq!(clean_name("  내\u{a0}휴대폰\r\n\t2 ").as_deref(), Some("내 휴대폰 2"));
        assert_eq!(clean_name("Pixel\u{202e}9\u{2066}\u{200b}").as_deref(), Some("Pixel9"));
        assert_eq!(clean_name("a\0b\u{1b}[31mc\u{85}d").as_deref(), Some("a b [31mc d"));
        for nothing in ["", " \n", "\u{200b}\u{202e} \u{feff}", "\u{3164}"] {
            assert_eq!(clean_name(nothing), None);
        }
    }

    #[test]
    fn a_name_has_an_end() {
        assert_eq!(clean_name(&"가".repeat(500)).unwrap().chars().count(), MAX_NAME_CHARS);
        let words = clean_name(&"a ".repeat(500)).unwrap();
        assert!(words.chars().count() <= MAX_NAME_CHARS && !words.ends_with(' '));
        let edge = format!("{} b", "a".repeat(MAX_NAME_CHARS - 1));
        assert_eq!(clean_name(&edge).unwrap(), "a".repeat(MAX_NAME_CHARS - 1));
        let fits = format!("{} b", "a".repeat(MAX_NAME_CHARS - 2));
        assert_eq!(clean_name(&fits).unwrap(), fits);
    }
}
