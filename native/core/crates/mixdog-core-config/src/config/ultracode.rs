//! Top-level `ultracode` (ADR 0022): what new tasks start with, the bounds of a run, and the person's words for the head of a
//! session. Each value is read on its own, so one that does not read never takes the others with it.
use mixdog_protocol::ultracode::{CLAUDE_NOTE, GUIDE};
use serde_json::Value;

use super::model_family::model_family;
use super::prompt_layers::LayerKeys;

/// The section's top-level key.
pub const SECTION: &str = "ultracode";
/// The most a run may have at work at once, whatever the setting says.
pub const MOST_AT_ONCE: u64 = 16;
/// The same for its agents in all.
pub const MOST_AGENTS: u64 = 1_000;

#[derive(Debug, PartialEq, Eq)]
pub struct Ultracode {
    /// New tasks start with ultracode on.
    pub new_tasks: bool,
    /// The word in a message turns it on.
    pub word: bool,
    pub at_once: u64,
    pub agents: u64,
    /// The person's text in place of [`GUIDE`].
    guide: Option<String>,
    directives: Vec<Directive>,
}

/// A text of the person's for the head, and the models it is for.
#[derive(Debug, PartialEq, Eq)]
struct Directive {
    text: String,
    keys: LayerKeys,
}

impl Directive {
    /// `None` for an entry that does not read whole: a selector that is no list of names would send its text to every model.
    fn read(entry: &Value) -> Option<Directive> {
        let text = text(&entry["text"])?;
        let enabled = match &entry["enabled"] {
            Value::Null => true,
            other => other.as_bool()?,
        };
        Some(Directive { text, keys: LayerKeys { enabled, families: names(&entry["families"])?, models: names(&entry["models"])?, ..LayerKeys::default() } })
    }
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
}

/// The names of a selector: `Some(None)` for an empty list, which selects every model, where a prompt layer's matches none.
fn names(value: &Value) -> Option<Option<Vec<String>>> {
    let names = match value {
        Value::Null => Vec::new(),
        other => other.as_array()?.iter().map(|name| name.as_str().map(str::trim)).collect::<Option<Vec<_>>>()?,
    };
    let names: Vec<String> = names.into_iter().filter(|name| !name.is_empty()).map(str::to_owned).collect();
    Some((!names.is_empty()).then_some(names))
}

/// The names of it that a message can say, the Korean one among them.
const NAMES: [&str; 2] = ["ultracode", "울트라코드"];

/// Whether `message` has one of the [`NAMES`] as a word, in any case. A Korean particle behind it is not part of it, so `ultracode로`
/// and `울트라코드로` name it. In a code span, a path, the name of a file or an identifier it is not the word but a part of what the
/// message is about, and `ultracoded` is another word.
fn names_ultracode(message: &str) -> bool {
    let joins = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/' | '\\' | '@');
    // `ultracode.md` and `config.ultracode`, but not the end of a sentence.
    let before = |text: &str| text.ends_with(joins) || text.ends_with('.');
    let after = |text: &str| text.starts_with(joins) || text.strip_prefix('.').is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphanumeric()));
    let alone = |text: &str, name: &str| text.match_indices(name).any(|(at, _)| !before(&text[..at]) && !after(&text[at + name.len()..]));
    prose(&message.to_ascii_lowercase()).iter().any(|text| NAMES.iter().any(|name| alone(text, name)))
}

/// `text` without its code spans and code blocks: what stands between a row of backticks and the next row of as many.
fn prose(text: &str) -> Vec<&str> {
    let mut left = Vec::new();
    // From where on `text` is not in `left`, and where the next row is looked for.
    let (mut start, mut at) = (0, 0);
    while let Some(row) = text[at..].find('`').map(|found| at + found) {
        let ticks = text[row..].len() - text[row..].trim_start_matches('`').len();
        let inside = row + ticks;
        let mut end = None;
        let mut from = inside;
        while let Some(found) = text[from..].find('`').map(|found| from + found) {
            let length = text[found..].len() - text[found..].trim_start_matches('`').len();
            from = found + length;
            if length == ticks {
                end = Some(from);
                break;
            }
        }
        match end {
            Some(end) => {
                left.push(&text[start..row]);
                (start, at) = (end, end);
            }
            // A row that nothing closes is only backticks.
            None => at = inside,
        }
    }
    left.push(&text[start..]);
    left
}

impl Ultracode {
    /// The settings the value of the section holds.
    pub fn read(section: &Value) -> Ultracode {
        let within = |key: &str, most: u64, default: u64| section[key].as_u64().filter(|n| (1..=most).contains(n)).unwrap_or(default);
        Ultracode {
            new_tasks: section["newTasks"].as_bool().unwrap_or(false),
            word: section["word"].as_bool().unwrap_or(true),
            at_once: within("atOnce", MOST_AT_ONCE, 8),
            agents: within("agents", MOST_AGENTS, MOST_AGENTS),
            guide: text(&section["guide"]),
            directives: section["directives"].as_array().into_iter().flatten().filter_map(Directive::read).collect(),
        }
    }

    pub fn of(doc: &super::Doc) -> Ultracode {
        Ultracode::read(doc.get(SECTION).unwrap_or(&Value::Null))
    }

    /// The settings as they are now.
    pub fn now(config: &super::Config) -> Ultracode {
        Ultracode::read(&config.get(SECTION).unwrap_or_default())
    }

    /// Whether a message a person typed turns ultracode on.
    pub fn turned_on_by(&self, message: &str) -> bool {
        self.word && names_ultracode(message)
    }

    /// What the prompt of a head on this route says while ultracode is on. The guide goes to every model but Claude, which knows
    /// the technique, the person's own guide included.
    pub fn section(&self, provider: &str, model: &str) -> String {
        let claude = model_family(model) == Some("claude");
        let guide = if claude { CLAUDE_NOTE } else { self.guide.as_deref().unwrap_or(GUIDE) };
        let mut section = format!("# Ultracode\n{}", guide.trim());
        let directives: Vec<&str> = self.directives.iter().filter(|own| own.keys.apply(provider, model)).map(|own| own.text.as_str()).collect();
        if !directives.is_empty() {
            section.push_str("\n\n## Directives\n");
            section.push_str(&directives.join("\n\n"));
        }
        section
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_word_alone_turns_it_on_and_a_word_around_it_does_not() {
        let settings = Ultracode::read(&Value::Null);
        for message in [
            "ultracode",
            "Use UltraCode: check all",
            "이건 ultracode로 해줘",
            "울트라코드로 돌려줘",
            "이건 울트라코드.",
            "ultracoded, then ultracode.",
            "Check docs/ultracode.md with ultracode",
            "(ultracode) \"ultracode\", ultracode's way",
            "Rename `a` and `b`, with ultracode!",
            "one ` and ultracode",
            "ultracode.\nThen stop.",
        ] {
            assert!(settings.turned_on_by(message), "{message}");
        }
        for message in [
            "",
            "ultra code",
            "ultracoded",
            "my_ultracode",
            "ultracode2",
            "code",
            "open docs/ultracode.md and fix the typo",
            "ultracode.md has a typo",
            "rename mixdog-ultracode to x",
            "what does --ultracode do, and ultracode-worker?",
            "in C:\\ultracode and ultracode\\src and ultracode/src",
            "config.ultracode is not read",
            "@ultracode wrote it",
            "docs/울트라코드.md",
            "울트라코드_설정",
            "why does `ultracode` do that, and `coyd ultracode run`?",
            "```\nultracode run\n```\nfails",
            "``a ` ultracode``",
        ] {
            assert!(!settings.turned_on_by(message), "{message}");
        }
        assert!(!Ultracode::read(&json!({ "word": false })).turned_on_by("ultracode"));
    }

    #[test]
    fn a_missing_or_malformed_value_is_its_default_and_leaves_the_others() {
        let default = Ultracode::read(&Value::Null);
        assert_eq!((default.new_tasks, default.word, default.at_once, default.agents), (false, true, 8, 1_000));
        assert_eq!(default.guide, None);
        let odd = json!({ "newTasks": "yes", "word": 0, "atOnce": 17, "agents": 0, "guide": "  ", "directives": "none" });
        assert_eq!(Ultracode::read(&odd), default);
        let some = Ultracode::read(&json!({ "newTasks": true, "word": false, "atOnce": 16, "agents": -1, "guide": " Mine. " }));
        assert_eq!((some.new_tasks, some.word, some.at_once, some.agents, some.guide.as_deref()), (true, false, 16, 1_000, Some("Mine.")));
    }

    #[test]
    fn a_directive_goes_to_the_models_it_names_and_to_all_when_it_names_none() {
        let ultracode = Ultracode::read(&json!({ "guide": "Guide.", "directives": [
            { "id": "d1", "text": " For all. ", "enabled": true, "families": [], "models": [] },
            { "id": "d2", "text": "For GPT.", "enabled": true, "families": ["gpt"] },
            { "id": "d3", "text": "For one line.", "models": ["GPT-5*"] },
            { "id": "d4", "text": "Off.", "enabled": false },
            { "id": "d5", "text": "For Claude.", "families": ["claude"], "models": ["*opus*"] },
        ] }));
        assert_eq!(ultracode.section("openai", "gpt-5.1"), "# Ultracode\nGuide.\n\n## Directives\nFor all.\n\nFor GPT.\n\nFor one line.");
        assert_eq!(ultracode.section("openai", "gpt-4.1"), "# Ultracode\nGuide.\n\n## Directives\nFor all.\n\nFor GPT.");
        assert_eq!(ultracode.section("x", "openrouter/z-ai/glm-4.6"), "# Ultracode\nGuide.\n\n## Directives\nFor all.");
        let claude = ultracode.section("anthropic-oauth", "claude-opus-5-6");
        assert_eq!(claude, format!("# Ultracode\n{CLAUDE_NOTE}\n\n## Directives\nFor all.\n\nFor Claude."), "Claude gets no guide, the person's neither");
        assert!(ultracode.section("anthropic-oauth", "claude-sonnet-5-6").ends_with("For all."), "both selectors must match");
    }

    #[test]
    fn a_directive_that_does_not_read_is_skipped_alone() {
        let ultracode = Ultracode::read(&json!({ "directives": [
            7, { "text": " " }, { "text": 3 }, { "text": "a", "enabled": "no" }, { "text": "b", "families": "gpt" }, { "text": "c", "models": [1] },
            { "text": "kept" },
        ] }));
        assert_eq!(ultracode.section("p", "m"), format!("# Ultracode\n{}\n\n## Directives\nkept", GUIDE.trim()));
    }
}
