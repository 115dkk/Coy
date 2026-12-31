//! What a new conversation would begin with (`thread/startingContext`): how many tokens go with every request before anything is said, and
//! what they are made of, so that a person can make it smaller first.

use serde_json::Value as Json;

/// From this part of the window on, what a conversation begins with is a lot.
const A_LOT: i64 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Base,
    Model,
    Files,
    Project,
    Agents,
    Skills,
    Memory,
    Tools,
    Mcp,
}

impl Kind {
    pub const ALL: [Kind; 9] = [Kind::Base, Kind::Model, Kind::Files, Kind::Project, Kind::Agents, Kind::Skills, Kind::Memory, Kind::Tools, Kind::Mcp];

    fn read(key: &str) -> Option<Self> {
        Some(match key {
            "base" => Kind::Base,
            "model" => Kind::Model,
            "files" => Kind::Files,
            "project" => Kind::Project,
            "agents" => Kind::Agents,
            "skills" => Kind::Skills,
            "memory" => Kind::Memory,
            "tools" => Kind::Tools,
            "mcp" => Kind::Mcp,
            _ => return None,
        })
    }

    /// Its key in the catalogs.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Base => crate::settings::words::GLOBAL_INSTRUCTIONS,
            Kind::Model => crate::settings::words::MODEL_INSTRUCTIONS,
            Kind::Files => "Instruction files",
            Kind::Project => "Project instructions",
            Kind::Agents => "Agents",
            Kind::Skills => "Skills",
            Kind::Memory => "Memory",
            Kind::Tools => "Built-in tools",
            Kind::Mcp => "MCP servers",
        }
    }

    /// Whether what it is made of is somebody's own choice, and so is worth a line each.
    fn is_listed(self) -> bool {
        matches!(self, Kind::Files | Kind::Mcp)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// A server's name, or the path of a file.
    pub name: String,
    pub tokens: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub kind: Kind,
    pub tokens: i64,
    /// The largest first; only of what has a line each.
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartContext {
    pub tokens: i64,
    /// So many can be used, where that is known.
    pub window: Option<i64>,
    pub parts: Vec<Part>,
    /// Servers whose tools are not known yet.
    pub waiting: Vec<String>,
}

fn tokens(value: &Json) -> Option<i64> {
    value["tokens"].as_i64().filter(|tokens| *tokens > 0)
}

impl StartContext {
    pub fn read(answer: &Json) -> Option<Self> {
        let list = |value: &Json| value.as_array().cloned().unwrap_or_default();
        let parts = list(&answer["parts"]).into_iter().filter_map(|part| {
            let kind = Kind::read(part["key"].as_str()?)?;
            let items = list(&part["items"])
                .into_iter()
                .filter(|_| kind.is_listed())
                .filter_map(|item| Some(Item { name: item["name"].as_str()?.to_owned(), tokens: tokens(&item)? }));
            Some(Part { kind, tokens: tokens(&part)?, items: items.collect() })
        });
        Some(StartContext {
            tokens: tokens(answer)?,
            window: answer["window"].as_i64().filter(|window| *window > 0),
            parts: parts.collect(),
            waiting: list(&answer["waiting"]).iter().filter_map(|name| name.as_str().map(str::to_owned)).collect(),
        })
    }

    /// Of a hundred, rounded; anything is at least one.
    pub fn percent(&self) -> Option<i64> {
        self.window.map(|window| ((self.tokens * 100 + window / 2) / window).clamp(1, 100))
    }

    pub fn is_a_lot(&self) -> bool {
        self.window.is_some_and(|window| self.tokens >= window / A_LOT)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_parts_are_read_and_only_files_and_servers_have_lines() {
        let answer = json!({ "tokens": 12_000, "window": 200_000, "waiting": ["linear"], "parts": [
            { "key": "base", "tokens": 5_000 },
            { "key": "model", "tokens": 1_000, "items": [{ "name": "korean.md", "tokens": 1_000 }] },
            { "key": "files", "tokens": 2_000, "items": [{ "name": "/w/AGENTS.md", "tokens": 1_500 }, { "name": "/h/AGENTS.md", "tokens": 500 }] },
            { "key": "later", "tokens": 3 },
            { "key": "mcp", "tokens": 4_000, "items": [{ "name": "github", "plugin": "acme", "tokens": 4_000 }] },
        ] });
        let start = StartContext::read(&answer).expect("an answer");
        let parts: Vec<_> = start.parts.iter().map(|part| (part.kind, part.tokens, part.items.len())).collect();
        assert_eq!(parts, [(Kind::Base, 5_000, 0), (Kind::Model, 1_000, 0), (Kind::Files, 2_000, 2), (Kind::Mcp, 4_000, 1)]);
        assert_eq!((start.percent(), start.is_a_lot(), start.waiting), (Some(6), false, vec!["linear".to_owned()]));
        assert_eq!(StartContext::read(&json!({ "tokens": 0, "parts": [] })), None, "nothing is known");
    }

    #[test]
    fn a_quarter_of_the_window_is_a_lot() {
        let start = |tokens: i64, window: Option<i64>| StartContext { tokens, window, parts: Vec::new(), waiting: Vec::new() };
        assert!(start(50_000, Some(200_000)).is_a_lot());
        assert!(!start(49_999, Some(200_000)).is_a_lot());
        assert_eq!((start(50_000, None).is_a_lot(), start(50_000, None).percent()), (false, None));
        assert_eq!((start(10, Some(1_000_000)).percent(), start(300, Some(200)).percent()), (Some(1), Some(100)));
    }
}
