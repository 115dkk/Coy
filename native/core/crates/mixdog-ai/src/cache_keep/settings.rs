//! `agent.promptCache` of the agent config: whether the cache of a resting conversation is kept, from which share of its
//! lifetime on, and what happens before the entry ends, once renewal stops and once the entry is gone.
//!
//! A decision from before this setting counts (ADR 0026): the switch of upstream's learned rule (`promptCacheWarming`) goes on with
//! that rule until something is stored here.

use serde_json::{Map, Value, json};

type Doc = Map<String, Value>;

pub const KEY: &str = "promptCache";
/// The share of the lifetime that is left when something is done, in percent.
pub const DEFAULT_SHARE: u8 = 10;
pub const SHARES: std::ops::RangeInclusive<u8> = 2..=20;

const FIELDS: [&str; 5] = ["keep", "share", "before", "whenStopped", "whenGone"];

/// What is done when the share is reached.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Before {
    /// The last request again with one token of output: the entry lives on and nothing of the conversation changes.
    #[default]
    Refresh,
    Compact,
    HeadEdits,
}

/// What is done before the entry ends when nothing refreshes it any more.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WhenStopped {
    #[default]
    Leave,
    Compact,
    HeadEdits,
}

/// What happens to a conversation whose entry is gone before its next turn begins.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WhenGone {
    /// The head takes out of its own context what it no longer needs.
    HeadEdits,
    Summarise,
    /// The default as long as the edit has not been tried with each provider in earnest (ADR 0026), and what a word of a newer Coy reads as.
    #[default]
    Leave,
}

impl Before {
    const NAMES: [(&str, Self); 3] = [("refresh", Self::Refresh), ("compact", Self::Compact), ("headEdits", Self::HeadEdits)];

    fn read(value: &Value) -> Option<Self> {
        match value.as_str()? {
            "summary" => Some(Self::Compact), // Older settings and clients.
            _ => named(&Self::NAMES, Some(value)),
        }
    }
}

impl WhenStopped {
    const NAMES: [(&str, Self); 3] = [("leave", Self::Leave), ("compact", Self::Compact), ("headEdits", Self::HeadEdits)];
}

impl WhenGone {
    const NAMES: [(&str, Self); 3] = [("headEdits", Self::HeadEdits), ("summarise", Self::Summarise), ("leave", Self::Leave)];
}

fn named<T: Copy>(names: &[(&str, T)], value: Option<&Value>) -> Option<T> {
    let text = value?.as_str()?;
    names.iter().find(|(name, _)| *name == text).map(|(_, value)| *value)
}

fn name_of<T: Copy + PartialEq>(names: &[(&'static str, T)], value: T) -> &'static str {
    names.iter().find(|(_, held)| *held == value).map_or("", |(name, _)| name)
}

fn listed<T>(names: &[(&str, T)]) -> String {
    names.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(" | ")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PromptCache {
    pub keep: bool,
    pub share: u8,
    pub before: Before,
    pub when_stopped: WhenStopped,
    pub when_gone: WhenGone,
}

impl Default for PromptCache {
    fn default() -> Self {
        Self { keep: true, share: DEFAULT_SHARE, before: Before::default(), when_stopped: WhenStopped::default(), when_gone: WhenGone::default() }
    }
}

/// Who decides when an entry is refreshed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    /// The share of the lifetime ([`super::choose`]).
    Share(PromptCache),
    /// Upstream's rule, which learns from past returns.
    Learned,
    Off,
}

fn share_of(value: Option<&Value>) -> Option<u8> {
    let share = value?.as_f64().filter(|n| n.fract() == 0.0)?;
    (f64::from(*SHARES.start())..=f64::from(*SHARES.end())).contains(&share).then_some(share as u8)
}

/// Whether Auto-compact is on in `agent` (`compaction.auto`, with the older `enabled`): it is unless somebody switched it off.
pub fn auto_compact(agent: &Doc) -> bool {
    let off = |key: &str| agent.get("compaction").and_then(|compaction| compaction.get(key)) == Some(&Value::Bool(false));
    !off("auto") && !off("enabled")
}

impl PromptCache {
    fn stored(agent: &Doc) -> Option<&Doc> {
        agent.get(KEY).and_then(Value::as_object)
    }

    /// The settings `agent` states. A field that holds nothing usable (a hand-edited file) reads as its default.
    pub fn of(agent: &Doc) -> Self {
        let default = Self::default();
        let Some(stored) = Self::stored(agent) else { return default };
        Self {
            keep: stored.get("keep").and_then(Value::as_bool).unwrap_or(default.keep),
            share: share_of(stored.get("share")).unwrap_or(default.share),
            before: stored.get("before").and_then(Before::read).unwrap_or_default(),
            when_stopped: named(&WhenStopped::NAMES, stored.get("whenStopped")).unwrap_or_default(),
            when_gone: named(&WhenGone::NAMES, stored.get("whenGone")).unwrap_or_default(),
        }
    }

    /// Without Auto-compact, refresh instead of compacting, or leave the conversation alone if renewal stopped.
    pub fn applied(mut self, auto_compact: bool) -> Self {
        if !auto_compact {
            if self.before == Before::Compact {
                self.before = Before::Refresh;
            }
            if self.when_stopped == WhenStopped::Compact {
                self.when_stopped = WhenStopped::Leave;
            }
        }
        self
    }

    /// Who decides about refreshes: this setting, unless `agent` has only the switch of upstream's rule on. Whoever switches this
    /// setting off has decided later, so that the older switch does not count either.
    pub fn rule(agent: &Doc) -> Rule {
        let settings = Self::of(agent);
        if Self::stored(agent).is_none() && agent.get("promptCacheWarming") == Some(&Value::Bool(true)) {
            Rule::Learned
        } else if settings.keep {
            Rule::Share(settings)
        } else {
            Rule::Off
        }
    }

    /// `input` over the settings `agent` states, as the section to store: whole, so that what was decided before stops
    /// counting. Refused as a whole when one field of it cannot be taken.
    pub fn section(agent: &Doc, input: &Value) -> Result<Value, String> {
        let input = input.as_object().ok_or("usage: promptCache is an object")?;
        if let Some(unknown) = input.keys().find(|key| !FIELDS.contains(&key.as_str())) {
            return Err(format!("promptCache has no field {unknown} (it has {})", FIELDS.join(", ")));
        }
        let mut next = Self::of(agent);
        if let Some(keep) = input.get("keep") {
            next.keep = keep.as_bool().ok_or("usage: keep true | false")?;
        }
        if let Some(share) = input.get("share") {
            next.share = share_of(Some(share)).ok_or_else(|| format!("usage: share is a whole number from {} to {}", SHARES.start(), SHARES.end()))?;
        }
        if let Some(before) = input.get("before") {
            next.before = Before::read(before).ok_or_else(|| format!("usage: before {}", listed(&Before::NAMES)))?;
        }
        if let Some(when_stopped) = input.get("whenStopped") {
            next.when_stopped = named(&WhenStopped::NAMES, Some(when_stopped)).ok_or_else(|| format!("usage: whenStopped {}", listed(&WhenStopped::NAMES)))?;
        }
        if let Some(when_gone) = input.get("whenGone") {
            next.when_gone = named(&WhenGone::NAMES, Some(when_gone)).ok_or_else(|| format!("usage: whenGone {}", listed(&WhenGone::NAMES)))?;
        }
        let mut section = next.to_value();
        // A choice from a newer version still belongs to the person. Only the old spelling of compact must change.
        if let Some(stored) = Self::stored(agent) {
            for key in ["before", "whenStopped", "whenGone"] {
                if !input.contains_key(key)
                    && let Some(word) = stored.get(key).and_then(Value::as_str)
                    && !(key == "before" && word == "summary")
                {
                    section[key] = json!(word);
                }
            }
        }
        Ok(section)
    }

    fn to_value(self) -> Value {
        json!({
            "keep": self.keep,
            "share": self.share,
            "before": name_of(&Before::NAMES, self.before),
            "whenStopped": name_of(&WhenStopped::NAMES, self.when_stopped),
            "whenGone": name_of(&WhenGone::NAMES, self.when_gone),
        })
    }

    /// The answer of a read and of a write: the settings, who decides about refreshes, and whether each choice does anything.
    pub fn view(agent: &Doc) -> Value {
        let settings = Self::of(agent);
        let auto = auto_compact(agent);
        let applied = settings.applied(auto);
        let mut view = settings.to_value();
        view["rule"] = json!(match Self::rule(agent) {
            Rule::Share(_) => "share",
            Rule::Learned => "learned",
            Rule::Off => "off",
        });
        view["beforeApplies"] = json!(settings.before == applied.before);
        // Only the refresh has a choice of its own for when it stops ([`super::choose::last_choice`]).
        view["whenStoppedApplies"] = json!(settings.keep && applied.before == Before::Refresh && settings.when_stopped == applied.when_stopped);
        view["whenGoneApplies"] = json!(match settings.when_gone {
            WhenGone::Summarise => auto,
            WhenGone::HeadEdits | WhenGone::Leave => true,
        });
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(value: Value) -> Doc {
        value.as_object().cloned().expect("an agent config")
    }

    #[test]
    fn without_a_stored_setting_the_cache_is_kept_and_a_conversation_stays_whole() {
        let settings = PromptCache::of(&agent(json!({})));
        assert_eq!(settings, PromptCache { keep: true, share: 10, before: Before::Refresh, when_stopped: WhenStopped::Leave, when_gone: WhenGone::Leave });
        assert_eq!(PromptCache::rule(&agent(json!({}))), Rule::Share(settings));
    }

    #[test]
    fn what_somebody_decided_before_counts_until_something_is_stored() {
        let mut stored = agent(json!({}));
        stored.insert(KEY.into(), PromptCache::section(&stored, &json!({ "whenGone": "headEdits" })).expect("stored"));
        stored.insert(KEY.into(), PromptCache::section(&stored, &json!({ "share": 5 })).expect("stored"));
        assert_eq!(PromptCache::of(&stored).when_gone, WhenGone::HeadEdits, "what was chosen stays when something else is changed");

        let learned = agent(json!({ "promptCacheWarming": true }));
        assert_eq!(PromptCache::rule(&learned), Rule::Learned, "only upstream's switch is on");
        let both = |keep: bool| agent(json!({ "promptCacheWarming": true, "promptCache": { "keep": keep } }));
        assert!(matches!(PromptCache::rule(&both(true)), Rule::Share(_)));
        assert_eq!(PromptCache::rule(&both(false)), Rule::Off, "the older switch does not keep it on");
        assert_eq!(PromptCache::rule(&agent(json!({ "promptCache": { "keep": false } }))), Rule::Off);
    }

    #[test]
    fn a_write_takes_a_share_from_two_to_twenty_and_refuses_what_it_does_not_know() {
        let none = agent(json!({}));
        for share in [2, 10, 20] {
            assert_eq!(PromptCache::section(&none, &json!({ "share": share })).expect("taken")["share"], json!(share));
        }
        for refused in [
            json!({ "share": 1 }),
            json!({ "share": 21 }),
            json!({ "share": 9.5 }),
            json!({ "share": "10" }),
            json!({ "keep": "yes" }),
            json!({ "before": "nothing" }),
            json!({ "whenStopped": "summary" }),
            json!({ "whenStopped": "refresh" }),
            json!({ "whenGone": "clear" }),
            json!({ "idleMs": 5 }),
            json!([]),
        ] {
            assert!(PromptCache::section(&none, &refused).is_err(), "{refused}");
        }
        let whole = PromptCache::section(&none, &json!({ "before": "summary" })).expect("taken");
        assert_eq!(whole, json!({ "keep": true, "share": 10, "before": "compact", "whenStopped": "leave", "whenGone": "leave" }));
        assert_eq!(PromptCache::of(&agent(json!({ "promptCache": { "share": 90, "before": 3 } }))), PromptCache::default(), "a hand-edited file");
    }

    #[test]
    fn a_stored_summary_reads_as_compact_and_the_next_change_writes_it_that_way() {
        let old = agent(json!({ "promptCache": { "before": "summary" } }));
        assert_eq!(PromptCache::of(&old).before, Before::Compact);
        assert_eq!(PromptCache::view(&old)["before"], "compact");
        let changed = PromptCache::section(&old, &json!({ "whenStopped": "headEdits" })).expect("stored");
        assert_eq!(changed["before"], "compact");
        let stored = agent(json!({ "promptCache": changed }));
        assert_eq!(PromptCache::of(&stored).when_stopped, WhenStopped::HeadEdits);
        assert_eq!(PromptCache::section(&stored, &json!({ "share": 8 })).expect("stored")["whenStopped"], "headEdits");
    }

    #[test]
    fn choices_from_a_newer_version_take_the_defaults_but_survive_other_changes() {
        let newer = agent(json!({ "promptCache": { "before": "later", "whenStopped": "ask", "whenGone": "askFirst" } }));
        assert_eq!(PromptCache::of(&newer), PromptCache::default());
        let changed = PromptCache::section(&newer, &json!({ "share": 8 })).expect("stored");
        assert_eq!(changed, json!({ "keep": true, "share": 8, "before": "later", "whenStopped": "ask", "whenGone": "askFirst" }));
        let chosen = PromptCache::section(&newer, &json!({ "before": "headEdits", "whenStopped": "compact" })).expect("stored");
        assert_eq!(chosen["before"], "headEdits");
        assert_eq!(chosen["whenStopped"], "compact");
    }

    #[test]
    fn only_compaction_needs_auto_compact() {
        let stored = agent(json!({
            "compaction": { "auto": false },
            "promptCache": { "before": "compact", "whenStopped": "compact", "whenGone": "summarise" }
        }));
        let settings = PromptCache::of(&stored);
        assert_eq!(settings.applied(true), settings);
        assert_eq!(settings.applied(false), PromptCache { before: Before::Refresh, when_stopped: WhenStopped::Leave, ..settings });
        let off = PromptCache::view(&stored);
        let on = PromptCache::view(&agent(json!({ "promptCache": stored[KEY] })));
        let tidy = agent(json!({
            "compaction": { "auto": false },
            "promptCache": { "before": "headEdits", "whenStopped": "headEdits", "whenGone": "headEdits" }
        }));
        let edits = PromptCache::of(&tidy);
        assert_eq!(edits.applied(false), edits);
        let view = PromptCache::view(&tidy);
        for key in ["beforeApplies", "whenGoneApplies"] {
            assert_eq!(off[key], false, "{key}");
            assert_eq!(on[key], true, "{key}");
            assert_eq!(view[key], true, "{key}");
        }
        let stopped = |before: &str, auto: bool| {
            let settings = json!({ "before": before, "whenStopped": "headEdits" });
            PromptCache::view(&agent(json!({ "compaction": { "auto": auto }, "promptCache": settings })))["whenStoppedApplies"] == true
        };
        assert_eq!(off["whenStoppedApplies"], false);
        assert!(stopped("refresh", true) && stopped("refresh", false));
        assert!(!stopped("compact", true) && !stopped("headEdits", true), "whoever does something else is not asked");
        assert!(stopped("compact", false), "it is refreshed instead");
    }
}
