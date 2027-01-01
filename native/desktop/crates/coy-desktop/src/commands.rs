//! The commands a person may type in the composer instead of a prompt (slash-commands.ts): those of Mixdog's whose screens Coy
//! has. A line that begins with `/` and one word is a command, known or not: a mistyped one must not reach the model as text.
//! A path is not one, for it has a second `/` or stands before more than a word.

use std::ops::Range;

use crate::import_talks::FROM_OTHER_APPS;
use crate::settings::Category;

/// What a command does; each but [`Command::Clear`] has its button as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Compact,
    /// Empties what the model has before it. The conversation stays readable. Typed only: no button and no other list has it.
    Clear,
    NewTask,
    /// Where the new task works.
    Project,
    Model,
    Effort,
    Daybreak,
    /// The switch for ultracode.
    Ultracode,
    /// How full the context is.
    Context,
    /// The archived sessions.
    Archived,
    /// The dialog that brings conversations over from other apps.
    ImportTalks,
    /// What the session is to work towards until it is reached.
    Goal,
    /// The chat beside the conversation.
    SideChat,
    /// The tasks that begin by themselves.
    Automations,
    Settings,
    /// A page of the settings.
    Page(Category),
    /// The list of the hooks, which stands on the page of the skills and plugins.
    Hooks,
    /// The part of the settings about speaking into the message field. Agents lead there.
    Dictation,
}

pub struct Entry {
    pub command: Command,
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub about: &'static str,
}

const fn page(category: Category, name: &'static str, aliases: &'static [&'static str], about: &'static str) -> Entry {
    Entry { command: Command::Page(category), name, aliases, about }
}

/// The first match is the one marked, so what cannot be taken back is not at the top.
pub const ALL: [Entry; 29] = [
    Entry { command: Command::NewTask, name: "new", aliases: &[], about: "Start a fresh chat" },
    Entry { command: Command::Project, name: "project", aliases: &["projects"], about: "Select project" },
    Entry { command: Command::Model, name: "model", aliases: &[], about: "Switch model for subsequent turns" },
    Entry { command: Command::Effort, name: "effort", aliases: &[], about: "Set reasoning effort for the current model" },
    Entry { command: Command::Daybreak, name: "daybreak", aliases: &[], about: "Broader access for defensive cybersecurity work" },
    Entry { command: Command::Ultracode, name: "ultracode", aliases: &[], about: "Turn ultracode on or off" },
    Entry { command: Command::Goal, name: "goal", aliases: &[], about: "Set a goal that the agent works towards until it is reached" },
    Entry { command: Command::SideChat, name: "btw", aliases: &["side"], about: "Ask a quick side question without interrupting the current work" },
    Entry { command: Command::Automations, name: "automations", aliases: &["schedule"], about: "Automations" },
    Entry { command: Command::Compact, name: "compact", aliases: &[], about: "Compact older conversation context" },
    Entry { command: Command::Clear, name: "clear", aliases: &[], about: "Clear the context" },
    Entry { command: Command::Context, name: "context", aliases: &[], about: "Context usage" },
    Entry { command: Command::Archived, name: "archived", aliases: &["archive"], about: "Archived sessions" },
    Entry { command: Command::ImportTalks, name: "import", aliases: &[], about: FROM_OTHER_APPS },
    Entry { command: Command::Settings, name: "settings", aliases: &["setting", "config"], about: "Open settings" },
    page(Category::Usage, "usage", &[], "Show token usage and subscription quota"),
    page(Category::Providers, "providers", &[], "Manage auth, API keys, OAuth, and local endpoints"),
    page(Category::LocalModels, "local-models", &["local"], "Local models"),
    page(Category::Instructions, "instructions", &[], "Instructions"),
    page(Category::Memory, "memory", &["memories"], "Memory"),
    page(Category::AutoMode, "automode", &["auto-mode"], "Auto mode"),
    page(Category::CommandRules, "permissions", &["allow", "deny"], "Command permissions"),
    page(Category::Phone, "phone", &[], "Connect a phone, or remove one"),
    page(Category::Mcp, "mcp", &[], "Manage MCP servers and tools"),
    page(Category::Agents, "agents", &[], "Sub-agents"),
    page(Category::Extensions, "skills", &["plugins"], "Skills and plugins"),
    Entry { command: Command::Hooks, name: "hooks", aliases: &[], about: "Hooks" },
    page(Category::Notifications, "notifications", &[], "Notifications"),
    page(Category::Appearance, "theme", &["appearance", "fonts"], "Change the app color theme"),
];

/// The word after the `/`, when the text is a command as far as it goes: `Some("")` for a lone `/`.
fn word(text: &str) -> Option<&str> {
    let word = text.trim().strip_prefix('/')?;
    word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_').then_some(word)
}

/// What was written behind `/goal`, when the text is that: the goal itself.
pub fn goal(text: &str) -> Option<&str> {
    let words = text.trim().strip_prefix("/goal").filter(|words| words.starts_with(char::is_whitespace))?.trim();
    (!words.is_empty()).then_some(words)
}

/// What was written behind `/btw`, when the text is that: a question for the chat beside the conversation, or nothing. It never goes to the
/// agent, whatever else stands in the field.
pub fn beside(text: &str) -> Option<&str> {
    let text = text.trim();
    let (word, question) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let word = word.strip_prefix('/')?;
    let entry = ALL.iter().find(|entry| entry.command == Command::SideChat)?;
    entry.aliases.iter().chain([&entry.name]).any(|name| name.eq_ignore_ascii_case(word)).then_some(question.trim())
}

/// The word while it is typed: a space after it ends it, and the list with it.
///
/// A command of a plugin has the plugin's name before its own, as in `/demo:db:migrate`. The core reads it, so it is a prompt here.
pub fn being_typed(text: &str) -> Option<&str> {
    let word = text.trim().strip_prefix('/')?;
    let named = word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'));
    (named && !text.ends_with(char::is_whitespace)).then_some(word)
}

/// Where a command stands in the text that is one, in bytes: what goes behind it is no part of it.
pub fn named(text: &str) -> Option<Range<usize>> {
    let is_command = matches!(parse(text), Some(Ok(_))) || goal(text).is_some() || beside(text).is_some();
    let begins = text.len() - text.trim_start().len();
    is_command.then(|| begins..text[begins..].find(char::is_whitespace).map_or(text.len(), |at| begins + at))
}

/// The commands that a word may become, for the list above the field: by the start of a name or of another name for it.
pub fn matching(word: &str) -> Vec<&'static Entry> {
    let typed = word.to_ascii_lowercase();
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

    use super::{ALL, Command, being_typed, beside, goal, matching, named, parse};
    use crate::settings::Category;

    #[test]
    fn a_line_of_one_word_after_a_slash_is_a_command() {
        assert_eq!(parse("/compact"), Some(Ok(Command::Compact)));
        assert_eq!(parse(" /Clear \n"), Some(Ok(Command::Clear)));
        assert_eq!(parse("/config"), Some(Ok(Command::Settings)));
        assert_eq!(parse("/usage"), Some(Ok(Command::Page(Category::Usage))));
        assert_eq!(parse("/compcat"), Some(Err("compcat".to_owned())), "a mistyped one does not go to the model");
        for prompt in [
            "/",
            "compact",
            "/home/user/main.rs",
            "/etc is full",
            "/demo:db:migrate",
            "/demo:db:migrate main",
            "/compact 는 무엇을 하나요?",
            "a /compact",
            "/압축",
        ] {
            assert_eq!(parse(prompt), None, "{prompt}");
        }
    }

    #[test]
    fn a_command_is_marked_without_what_goes_behind_it() {
        for (text, marked) in [("/compact", "/compact"), (" /Clear \n", "/Clear"), ("/goal 테스트가 모두 통과", "/goal"), ("/btw\nwhy?", "/btw")] {
            assert_eq!(named(text).map(|range| &text[range]), Some(marked), "{text}");
        }
        for text in ["/compcat", "/", "/etc is full", "/demo:db:migrate", "compact", ""] {
            assert_eq!(named(text), None, "{text}");
        }
    }

    #[test]
    fn a_goal_may_be_written_behind_its_command() {
        assert_eq!(goal("/goal all tests pass\nand the page loads "), Some("all tests pass\nand the page loads"));
        assert_eq!([goal("/goal"), goal("/goal "), goal("/goals of ours"), goal("the /goal is")], [None; 4]);
        assert_eq!(parse("/goal"), Some(Ok(Command::Goal)));
    }

    #[test]
    fn a_side_question_may_be_written_behind_its_command() {
        assert_eq!(beside("/btw why this file?\nand not that "), Some("why this file?\nand not that"));
        assert_eq!([beside("/btw"), beside(" /BTW "), beside("/side")], [Some(""); 3]);
        assert_eq!([beside("/btwx why"), beside("btw why"), beside("so /btw why"), beside("/ btw"), beside("/btw/a")], [None; 5]);
        assert_eq!(parse("/btw"), Some(Ok(Command::SideChat)));
    }

    #[test]
    fn the_list_follows_what_is_typed() {
        let names = |text: &str| being_typed(text).map(matching).unwrap_or_default().iter().map(|entry| entry.name).collect::<Vec<_>>();
        assert_eq!(names("/"), ALL.map(|entry| entry.name));
        assert_eq!(names("/c"), ["compact", "clear", "context", "settings"], "config is another name");
        assert_eq!(names("/mo"), ["model"]);
        assert_eq!(names("/Arch"), ["archived"]);
        for none in ["", "/x", "/model ", "/home/", "text"] {
            assert!(names(none).is_empty(), "{none}");
        }
    }

    #[test]
    fn no_two_commands_share_a_name() {
        let names: Vec<_> = ALL.iter().flat_map(|entry| entry.aliases.iter().copied().chain([entry.name])).collect();
        assert_eq!(names.iter().collect::<std::collections::HashSet<_>>().len(), names.len());
    }

    #[test]
    fn the_list_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in ALL.iter().map(|entry| entry.about).chain([
            "Unknown command: /{{name}}",
            "Start the task with a message before running this command.",
            "Daybreak is not available for this model and account.",
            "Ultracode is not available in this session.",
            "Send a message first, then try /btw.",
            "The side chat is not available in this session.",
            "The side chat takes no files. Remove them, then send the question again.",
            "The project is set when a task starts. Start a new task to work in another one.",
        ]) {
            assert_ne!(ko.t(text), text);
        }
    }
}
