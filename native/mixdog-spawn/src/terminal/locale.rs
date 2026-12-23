//! The character set of a tab's shell. A core that a desktop starts often has no locale at all, and then a shell writes Hangul as
//! escapes and cannot take it as input.

const VARIABLES: [&str; 3] = ["LC_ALL", "LC_CTYPE", "LANG"];

/// What the shell's environment gets, as names to set and names to take out. Only the character set is chosen, never the language, the
/// order of a sort or the form of a number; and nothing at all when the person has chosen a locale.
pub(super) fn character_set(os: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<((&'static str, &'static str), Option<&'static str>)> {
    let chosen = |name: &str| env(name).filter(|value| !value.is_empty());
    if VARIABLES.iter().any(|name| chosen(name).is_some_and(|value| !matches!(value.as_str(), "C" | "POSIX"))) {
        return None;
    }
    let utf8 = match os {
        "linux" => "C.UTF-8",
        // It has no C.UTF-8 before version 15.
        "macos" => "en_US.UTF-8",
        _ => return None,
    };
    // `LC_ALL=C` would win over it, and says nothing that is not so without it.
    Some((("LC_CTYPE", utf8), chosen("LC_ALL").map(|_| "LC_ALL")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shell_gets_a_character_set_only_when_nobody_chose_a_locale() {
        let with =
            |os: &str, set: &[(&str, &str)]| character_set(os, &|name| set.iter().rfind(|(known, _)| *known == name).map(|(_, value)| (*value).to_owned()));
        assert_eq!(with("linux", &[]), Some((("LC_CTYPE", "C.UTF-8"), None)));
        assert_eq!(with("macos", &[("LANG", ""), ("LC_CTYPE", "POSIX")]), Some((("LC_CTYPE", "en_US.UTF-8"), None)));
        assert_eq!(with("linux", &[("LC_ALL", "C"), ("LANG", "C")]), Some((("LC_CTYPE", "C.UTF-8"), Some("LC_ALL"))));
        for name in VARIABLES {
            assert_eq!(with("linux", &[(name, "ko_KR.UTF-8")]), None);
            assert_eq!(with("linux", &[("LANG", "C"), (name, "ko_KR.eucKR")]), None, "chosen, whatever it is");
        }
        assert_eq!(with("windows", &[]), None);
    }
}
