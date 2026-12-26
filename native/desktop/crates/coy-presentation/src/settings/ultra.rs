use super::scope::{Scope, listed};
use super::words;
use mixdog_protocol::ultracode::GUIDE;
use serde_json::{Value, json};
pub const SECTION: &str = "ultracode";

/// A switch of the section: its key, whether it is on when nothing is stored, its title and what it does.
pub const SWITCHES: [(&str, bool, &str, &str); 2] = [
    ("newTasks", false, words::NEW_TASKS_START_WITH_ULTRACODE, words::YOU_CAN_STILL_TURN_IT_ON_OR),
    ("word", true, words::TURN_ON_WITH_THE_WORD, words::A_MESSAGE_THAT_CONTAINS_ULTRACODE_OR_TURNS),
];

/// A bound of a run. The core takes the default for a value that is not from 1 to `most`.
pub struct Bound {
    pub key: &'static str,
    pub most: u64,
    pub default: u64,
    pub title: &'static str,
    pub help: &'static str,
}

pub const BOUNDS: [Bound; 2] = [
    Bound { key: "atOnce", most: 16, default: 8, title: words::AGENTS_AT_ONCE, help: words::HOW_MANY_WORK_AT_THE_SAME_TIME },
    Bound { key: "agents", most: 1_000, default: 1_000, title: words::AGENTS_PER_RUN, help: words::HOW_MANY_A_RUN_MAY_START_IN },
];

impl Bound {
    /// The number that holds, as the core reads the section.
    pub fn of(&self, section: &Value) -> u64 {
        section[self.key].as_u64().filter(|n| (1..=self.most).contains(n)).unwrap_or(self.default)
    }

    /// What was typed, as a number that the core takes.
    pub fn typed(&self, text: &str) -> Option<u64> {
        text.trim().parse::<u64>().ok().map(|n| n.clamp(1, self.most))
    }
}

pub fn is_on(section: &Value, (key, default, ..): &(&str, bool, &str, &str)) -> bool {
    section[*key].as_bool().unwrap_or(*default)
}

/// The person's own guide.
pub fn guide(section: &Value) -> Option<&str> {
    section["guide"].as_str().map(str::trim).filter(|text| !text.is_empty())
}

/// What `text` stands for in the section. Coy's own is none of the person's: a later version may word it better.
pub fn guide_value(text: &str) -> Value {
    Some(text.trim()).filter(|text| !text.is_empty() && *text != GUIDE.trim()).map_or(Value::Null, |text| json!(text))
}

/// A text of the person's for the model that writes the scripts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Directive {
    pub text: String,
    pub enabled: bool,
    pub scope: Scope,
    /// The core leaves it out, for something in it does not read. A hand wrote it.
    pub broken: bool,
    /// Models were chosen, and which ones cannot be told. Without them it would be for every model.
    pub unclear: bool,
}

/// The names in a choice of models. A hand may have written one of them without a list, or something else among them.
pub fn names(choice: &Value) -> Option<Vec<String>> {
    if let Some(text) = choice.as_str() {
        return listed(text);
    }
    let names = choice.as_array()?.iter().filter_map(Value::as_str).map(str::trim).filter(|name| !name.is_empty());
    // Unlike the list of an instruction for models, an empty one is for every model.
    Some(names.map(str::to_owned).collect::<Vec<_>>()).filter(|names| !names.is_empty())
}

impl Directive {
    pub fn read(entry: &Value) -> Directive {
        let text = entry["text"].as_str().unwrap_or_default().trim().to_owned();
        let switch = entry["enabled"].is_null() || entry["enabled"].is_boolean();
        let choices = [&entry["families"], &entry["models"]];
        let reads = |choice: &Value| choice.is_null() || choice.as_array().is_some_and(|names| names.iter().all(Value::is_string));
        Directive {
            // What cannot be read turns nothing on.
            enabled: entry["enabled"].is_null() || entry["enabled"] == true,
            scope: Scope { families: names(choices[0]), models: names(choices[1]), providers: None },
            broken: text.is_empty() || !switch || !choices.into_iter().all(reads),
            unclear: choices.into_iter().any(|choice| !reads(choice) && names(choice).is_none()),
            text,
        }
    }

    /// The person has yet to say which models it is for: `scope` is no more than what could be read.
    pub fn asks(&self, scope: &Scope) -> bool {
        self.unclear && *scope == self.scope
    }

    /// The entry with this in it, and with `id` when it has none. What else stands in it stays.
    pub fn write(&self, entry: Option<&Value>, id: &str) -> Value {
        let mut entry = entry.filter(|entry| entry.is_object()).cloned().unwrap_or_else(|| json!({}));
        if id_of(&entry).is_none() {
            entry["id"] = json!(id);
        }
        entry["text"] = json!(self.text);
        entry["enabled"] = json!(self.enabled);
        entry["families"] = json!(self.scope.families.clone().unwrap_or_default());
        entry["models"] = json!(self.scope.models.clone().unwrap_or_default());
        entry
    }
}

pub fn id_of(entry: &Value) -> Option<&str> {
    entry["id"].as_str().filter(|id| !id.is_empty())
}

/// Where an entry stands now. Another window may have changed it since: then its id tells, and one without is known by all that it says.
pub fn place_of(entry: &Value, entries: &[Value]) -> Option<usize> {
    let by_id = || entries.iter().position(|held| id_of(held).is_some() && id_of(held) == id_of(entry));
    entries.iter().position(|held| held == entry).or_else(by_id)
}

pub fn directives(section: &Value) -> &[Value] {
    section["directives"].as_array().map(Vec::as_slice).unwrap_or_default()
}
