//! Names of files, and notes to them, that another computer thought of.

/// The longest name [`clean_file_name`] gives, in bytes of UTF-8. File systems take 255, which leaves room for the number of
/// [`other_name`] and for what a program adds while it writes.
pub const MAX_NAME_BYTES: usize = 200;

/// The longest note [`clean_note`] gives, in characters.
pub const MAX_NOTE_CHARS: usize = 500;

/// The longest ending that is kept as one, with its dot.
const MAX_ENDING_BYTES: usize = 16;

/// `name` as a name any system can hold: the last part of a path of either system, without what would break a line, turn the
/// direction of the text (`gpj.exe` shown as `exe.jpg`) or not show at all, with `_` for the characters Windows refuses. The receiving side
/// applies it, whatever the sending side says.
pub fn clean_file_name(name: &str) -> String {
    let last = name.split(['/', '\\']).rfind(|part| !trim_end(part).is_empty()).unwrap_or_default();
    let clean: String = last.chars().filter(|character| !is_hidden(*character)).map(|character| if is_refused(character) { '_' } else { character }).collect();
    let mut clean = trim_end(&clean).to_owned();
    if clean.is_empty() {
        return "file".to_owned();
    }
    if is_device(&clean) || is_of_a_partial(&clean) {
        clean.insert(0, '_');
    }
    if clean.len() > MAX_NAME_BYTES {
        let (stem, ending) = split_ending(&clean);
        let stem = &stem[..stem.floor_char_boundary(MAX_NAME_BYTES - ending.len())];
        clean = trim_end(&format!("{stem}{ending}")).to_owned();
    }
    clean
}

/// `note` as one line of what can be seen, and no more than [`MAX_NOTE_CHARS`] of it. `None` when nothing is left.
pub fn clean_note(note: &str) -> Option<String> {
    // Where a line ends two words do.
    let line = |character: char| if matches!(character, '\t' | '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}') { ' ' } else { character };
    let seen: String = note.replace("\r\n", "\n").chars().map(line).filter(|character| !is_hidden(*character)).collect();
    let cut: String = seen.trim().chars().take(MAX_NOTE_CHARS).collect();
    Some(cut.trim_end().to_owned()).filter(|note| !note.is_empty())
}

/// The `nth` name to try when `name` is taken: `report.pdf`, 2 gives `report (2).pdf`. The first is `name` itself.
pub fn other_name(name: &str, nth: u32) -> String {
    if nth < 2 {
        return name.to_owned();
    }
    let (stem, ending) = split_ending(name);
    format!("{stem} ({nth}){ending}")
}

/// Windows drops them from the end of a name without a word, and the file would have another name than the one shown.
fn trim_end(name: &str) -> &str {
    name.trim_end_matches(|character: char| character == '.' || character.is_whitespace())
}

fn is_refused(character: char) -> bool {
    matches!(character, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
}

/// Control characters, the ends of a line and a paragraph, and what shows as nothing: marks and brackets that change the direction of
/// text, characters without a width, fillers. The selectors that choose the look of the character before them stay, for emoji need them.
fn is_hidden(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180e}'
                | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e007f}'
        )
}

/// Whether `name` is one of those a store gives what it holds in part, `.coy-<id>.part` and `.coy-<id>.json`. A whole file of that
/// name would be taken for something that was left, and thrown away.
fn is_of_a_partial(name: &str) -> bool {
    let (prefix, id) = (name.get(..5), name.get(5..37));
    prefix.is_some_and(|prefix| prefix.eq_ignore_ascii_case(".coy-")) && id.is_some_and(|id| id.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Whether Windows takes `name` for a device, whatever its ending and its case.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let numbered = || {
        let digit = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))?;
        Some(matches!(digit, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
    };
    matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered() == Some(true)
}

/// The name and its ending, dot included: `a.tar.gz` ends in `.tar.gz`, while `.bashrc` and `v1.2 notes` have no ending.
fn split_ending(name: &str) -> (&str, &str) {
    let ending_at = |name: &str| {
        let at = name.rfind('.').filter(|at| *at > 0)?;
        let ending = &name[at + 1..];
        (!ending.is_empty() && ending.len() < MAX_ENDING_BYTES && ending.chars().all(char::is_alphanumeric)).then_some(at)
    };
    let Some(at) = ending_at(name) else { return (name, "") };
    let packed = ending_at(&name[..at]).filter(|inner| name[*inner..at].eq_ignore_ascii_case(".tar"));
    name.split_at(packed.unwrap_or(at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_any_system_can_hold() {
        for (given, clean) in [
            ("report.pdf", "report.pdf"),
            ("내 영상 🦀.mp4", "내 영상 🦀.mp4"),
            (".gitignore", ".gitignore"),
            // Paths of either system, also ones that lead out.
            ("/etc/passwd", "passwd"),
            ("../../.ssh/authorized_keys", "authorized_keys"),
            (r"C:\Users\me\a.txt", "a.txt"),
            (r"..\..\a/b\c.txt", "c.txt"),
            ("folder/", "folder"),
            ("folder/..", "folder"),
            ("C:a.txt", "C_a.txt"),
            ("a.txt:hidden", "a.txt_hidden"),
            // What a system refuses, or shows as something else.
            ("a<b>c\"d|e?f*g", "a_b_c_d_e_f_g"),
            ("a\0b\nc\td\u{7f}\u{85}e\u{2028}f", "abcdef"),
            ("invoice\u{202e}fdp.exe", "invoicefdp.exe"),
            ("\u{2066}\u{200f}a\u{61c}.txt", "a.txt"),
            ("re\u{200b}port\u{feff}.p\u{200d}df\u{2060}", "report.pdf"),
            ("\u{3164}\u{ad}a\u{e0041}b\u{180e}", "ab"),
            ("\u{2764}\u{fe0f}.jpg", "\u{2764}\u{fe0f}.jpg"),
            // What only shows once they are gone.
            ("C\u{200b}ON", "_CON"),
            (".co\u{200b}y-0123456789abcdef0123456789abcdef.part", "_.coy-0123456789abcdef0123456789abcdef.part"),
            ("a/.\u{200b}.", "file"),
            ("name.\u{200b}", "name"),
            ("name. . .", "name"),
            ("name.txt \u{a0}", "name.txt"),
            // Devices of Windows.
            ("CON", "_CON"),
            ("nul.txt", "_nul.txt"),
            ("Com1.tar.gz", "_Com1.tar.gz"),
            ("lpt³", "_lpt³"),
            ("aux .c", "_aux .c"),
            ("conout$", "_conout$"),
            ("COM0", "COM0"),
            ("COM10", "COM10"),
            ("console.log", "console.log"),
            // Partial files of ours.
            (".coy-0123456789abcdef0123456789abcdef.part", "_.coy-0123456789abcdef0123456789abcdef.part"),
            (".COY-0123456789ABCDEF0123456789abcdef", "_.COY-0123456789ABCDEF0123456789abcdef"),
            (".coy-0123456789abcdef0123456789abcde", ".coy-0123456789abcdef0123456789abcde"),
            (".coy-theme.json", ".coy-theme.json"),
            // Nothing left.
            ("", "file"),
            ("...", "file"),
            ("../..", "file"),
            (" \u{202e}\n", "file"),
            ("\u{200b}\u{3164}", "file"),
            ("/", "file"),
        ] {
            assert_eq!(clean_file_name(given), clean, "{given:?}");
            assert_eq!(clean_file_name(clean), clean, "cleaning twice changes {clean:?}");
        }
    }

    #[test]
    fn a_note_is_one_line_that_can_be_seen() {
        for (given, clean) in [
            ("the build", Some("the build")),
            ("  빌드\r\n두 번째\t줄 ", Some("빌드 두 번째 줄")),
            ("a\0b\u{202e}c\u{200b}d\u{1b}[31m", Some("abcd[31m")),
            ("", None),
            (" \n\u{200b}\u{3164}", None),
        ] {
            assert_eq!(clean_note(given).as_deref(), clean, "{given:?}");
        }
        assert_eq!(clean_note(&"\u{200b}가".repeat(MAX_NOTE_CHARS + 1)), Some("가".repeat(MAX_NOTE_CHARS)));
        // The cut would leave a space at the end.
        assert_eq!(clean_note(&format!("{} b", "a".repeat(MAX_NOTE_CHARS - 1))), Some("a".repeat(MAX_NOTE_CHARS - 1)));
    }

    #[test]
    fn a_long_name_keeps_its_ending() {
        let cut = clean_file_name(&format!("{}.tar.gz", "가".repeat(100)));
        assert_eq!(cut, format!("{}.tar.gz", "가".repeat((MAX_NAME_BYTES - 7) / 3)));
        assert_eq!(clean_file_name(&"a".repeat(500)), "a".repeat(MAX_NAME_BYTES));
        // The cut would leave a space at the end.
        assert_eq!(clean_file_name(&format!("{} b", "a".repeat(MAX_NAME_BYTES - 1))), "a".repeat(MAX_NAME_BYTES - 1));
        // Too long to be an ending.
        assert_eq!(clean_file_name(&format!("a.{}", "b".repeat(500))), format!("a.{}", "b".repeat(MAX_NAME_BYTES - 2)));
        for length in MAX_NAME_BYTES - 8..MAX_NAME_BYTES + 8 {
            let clean = clean_file_name(&format!("{}🦀.mp4", "a".repeat(length)));
            assert!(clean.len() <= MAX_NAME_BYTES && clean.ends_with(".mp4"), "{length}");
            assert_eq!(clean_file_name(&clean), clean);
        }
    }

    #[test]
    fn another_name_has_a_number_before_the_ending() {
        for (name, nth, other) in [
            ("report.pdf", 1, "report.pdf"),
            ("report.pdf", 2, "report (2).pdf"),
            ("a.tar.gz", 2, "a (2).tar.gz"),
            ("a.TAR.xz", 10, "a (10).TAR.xz"),
            ("report.final.pdf", 3, "report.final (3).pdf"),
            ("Makefile", 2, "Makefile (2)"),
            (".bashrc", 2, ".bashrc (2)"),
            (".tar.gz", 2, ".tar (2).gz"),
            ("v1.2 notes", 2, "v1.2 notes (2)"),
        ] {
            assert_eq!(other_name(name, nth), other);
        }
        let longest = other_name(&clean_file_name(&"a".repeat(500)), u32::MAX);
        assert!(longest.len() <= 255 && clean_file_name(&other_name("a.b", 2)) == "a (2).b");
    }
}
