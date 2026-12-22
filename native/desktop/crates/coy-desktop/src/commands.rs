//! The commands a person may type in the composer instead of a prompt (slash-commands.ts): those of Mixdog's whose screens Coy
//! has. A line that begins with `/` and one word is a command, known or not: a mistyped one must not reach the model as text.
//! A path is not one, for it has a second `/` or stands before more than a word.

/// What a command does; each has its button as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Compact,
    NewTask,
    Model,
    Effort,
    Daybreak,
    Settings,
}

pub struct Entry {
    pub command: Command,
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub about: &'static str,
}

/// The first match is the one marked, so what cannot be taken back is not at the top.
pub const ALL: [Entry; 6] = [
    Entry { command: Command::NewTask, name: "new", aliases: &["clear"], about: "Start a fresh chat" },
    Entry { command: Command::Model, name: "model", aliases: &[], about: "Switch model for subsequent turns" },
    Entry { command: Command::Effort, name: "effort", aliases: &[], about: "Set reasoning effort for the current model" },
    Entry { command: Command::Daybreak, name: "daybreak", aliases: &[], about: "Broader access for defensive cybersecurity work" },
    Entry { command: Command::Compact, name: "compact", aliases: &[], about: "Compact older conversation context" },
    Entry { command: Command::Settings, name: "settings", aliases: &["setting", "config"], about: "Open settings" },
];

/// The word after the `/`, when the text is a command as far as it goes: `Some("")` for a lone `/`.
fn word(text: &str) -> Option<&str> {
    let word = text.trim().strip_prefix('/')?;
    word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_').then_some(word)
}

/// The commands the text may become, for the list above the field: by the start of a name or of another name for it.
pub fn matching(text: &str) -> Vec<&'static Entry> {
    // A space after the word ends it, and the list with it.
    let Some(typed) = word(text).filter(|_| !text.ends_with(char::is_whitespace)) else { return Vec::new() };
    let typed = typed.to_ascii_lowercase();
    ALL.iter().filter(|entry| entry.name.starts_with(&typed) || entry.aliases.iter().any(|alias| alias.starts_with(&typed))).collect()
}

/// The command that the text is. `Err` has a word that names none; `None` is a prompt.
pub fn parse(text: &str) -> Option<Result<Command, String>> {
    let typed = word(text).filter(|word| !word.is_empty())?.to_ascii_lowercase();
    let known = ALL.iter().find(|entry| entry.name == typed || entry.aliases.contains(&typed.as_str()));
    Some(known.map(|entry| entry.command).ok_or(typed))
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    use super::{ALL, Command, matching, parse};

    #[test]
    fn a_line_of_one_word_after_a_slash_is_a_command() {
        assert_eq!(parse("/compact"), Some(Ok(Command::Compact)));
        assert_eq!(parse(" /Clear \n"), Some(Ok(Command::NewTask)));
        assert_eq!(parse("/config"), Some(Ok(Command::Settings)));
        assert_eq!(parse("/compcat"), Some(Err("compcat".to_owned())), "a mistyped one does not go to the model");
        for prompt in ["/", "compact", "/home/user/main.rs", "/etc is full", "/compact 는 무엇을 하나요?", "a /compact", "/압축"] {
            assert_eq!(parse(prompt), None, "{prompt}");
        }
    }

    #[test]
    fn the_list_follows_what_is_typed() {
        let names = |text: &str| matching(text).iter().map(|entry| entry.name).collect::<Vec<_>>();
        assert_eq!(names("/"), ALL.map(|entry| entry.name));
        assert_eq!(names("/c"), ["new", "compact", "settings"], "clear and config are other names");
        assert_eq!(names("/mo"), ["model"]);
        for none in ["", "/x", "/model ", "/home/", "text"] {
            assert!(names(none).is_empty(), "{none}");
        }
    }

    #[test]
    fn the_list_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in ALL.iter().map(|entry| entry.about).chain([
            "Unknown command: /{{name}}",
            "Start the task with a message before running this command.",
            "Daybreak is not available for this model and account.",
        ]) {
            assert_ne!(ko.t(text), text);
        }
    }
}
