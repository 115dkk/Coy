use super::words;
use serde_json::Value;
/// The profile the first step edits (`config/getProfile`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Profile {
    pub title: String,
    pub experience_level: String,
    pub language: String,
    /// `(id, label)`; the labels are catalog keys (`System (locale)`, `English`, …).
    pub languages: Vec<(String, String)>,
    pub levels: Vec<(String, String)>,
}

pub fn choices(list: &Value) -> Vec<(String, String)> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let id = entry["id"].as_str().or_else(|| entry["value"].as_str())?.to_owned();
            let label = entry["label"].as_str().or_else(|| entry["name"].as_str()).unwrap_or(&id).to_owned();
            Some((id, label))
        })
        .collect()
}

impl Profile {
    pub fn from_value(value: &Value) -> Profile {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        let mut levels = choices(&value["experienceLevels"]);
        if levels.is_empty() {
            // Mixdog's fallback when the core sent no list.
            levels = [("beginner", words::BEGINNER), ("vibe-coder", words::VIBE_CODER), ("junior", words::JUNIOR), ("expert", words::EXPERT)]
                .into_iter()
                .map(|(id, label)| (id.to_owned(), label.to_owned()))
                .collect();
        }
        let mut languages = choices(&value["languages"]);
        if languages.is_empty() {
            languages = vec![("system".to_owned(), words::SYSTEM.to_owned())];
        }
        let language = Some(text("language")).filter(|language| !language.is_empty()).unwrap_or_else(|| "system".to_owned());
        Profile { title: text("title"), experience_level: text("experienceLevel"), language, languages, levels }
    }
}

pub const EXPERIENCE: &str = words::DEVELOPMENT_EXPERIENCE;
pub const EXPERIENCE_HELP: &str = words::HOW_MUCH_DEVELOPMENT_EXPERIENCE_DO_YOU_HAVE;

/// What each of the core's levels changes in an answer (`EXPERIENCE_PROMPTS` in `rules_lead.rs`), by its id.
pub const LEVELS: [(&str, &str); 4] = [
    ("beginner", words::EXPLAINS_THE_TERMS_AND_BASICS_THAT_AN),
    ("vibe-coder", words::SAYS_FIRST_WHAT_THE_RESULT_DOES_AND),
    ("junior", words::TAKES_THE_BASICS_AS_KNOWN_AND_POINTS),
    ("expert", words::USES_TECHNICAL_TERMS_AND_DOES_NOT_EXPLAIN),
];
/// The answer of who does not want to say it, and what comes of it.
pub const NOBODYS_BUSINESS: (&str, &str) = (words::NONE_OF_YOUR_BUSINESS, words::NOTHING_ABOUT_IT_GOES_INTO_THE_PROMPT);

pub const COMPACTION: [(&str, &str, &str); 2] = [
    ("auto", words::AUTO_COMPACT, words::COMPACT_AUTOMATICALLY_AS_THE_ACTIVE_CONTEXT_REACHES),
    ("onModelChange", words::AUTO_COMPACT_ON_MODEL_CHANGE, words::COMPACTS_BEFORE_SWITCHING_MODELS_IF_USAGE_REMAINS),
];
