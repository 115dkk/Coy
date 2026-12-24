//! `agent.promptCache` of the agent config: whether the cache of a resting conversation is kept, from which share of its
//! lifetime on, whether a summary is written instead, and what happens to a conversation whose entry is gone.
//!
//! A decision from before this setting counts (ADR 0026): an idle rule somebody switched off (`autoClear.enabled: false`)
//! leaves a conversation alone, and the switch of upstream's learned rule (`promptCacheWarming`) goes on with that rule. Both
//! only until something is stored here.

use serde_json::{Map, Value, json};

type Doc = Map<String, Value>;

pub const KEY: &str = "promptCache";
/// The share of the lifetime that is left when something is done, in percent.
pub const DEFAULT_SHARE: u8 = 10;
pub const SHARES: std::ops::RangeInclusive<u8> = 2..=20;

const FIELDS: [&str; 4] = ["keep", "share", "before", "whenGone"];

/// What is done when the share is reached.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Before {
    /// The last request again with one token of output: the entry lives on and nothing of the conversation changes.
    #[default]
    Refresh,
    /// A summary written while the entry is warm and held; it takes the history's place only when somebody comes back after
    /// the end.
    Summary,
}

/// What happens to a conversation whose entry is gone before its next turn begins.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WhenGone {
    /// The head takes out of its own context what it no longer needs.
    #[default]
    HeadEdits,
    Summarise,
    Leave,
}

impl Before {
    const NAMES: [(&str, Self); 2] = [("refresh", Self::Refresh), ("summary", Self::Summary)];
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
    pub when_gone: WhenGone,
}

impl Default for PromptCache {
    fn default() -> Self {
        Self { keep: true, share: DEFAULT_SHARE, before: Before::default(), when_gone: WhenGone::default() }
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
        let Some(stored) = Self::stored(agent) else {
            let idle_off = agent.get("autoClear").and_then(|rule| rule.get("enabled")) == Some(&Value::Bool(false));
            return Self { when_gone: if idle_off { WhenGone::Leave } else { default.when_gone }, ..default };
        };
        Self {
            keep: stored.get("keep").and_then(Value::as_bool).unwrap_or(default.keep),
            share: share_of(stored.get("share")).unwrap_or(default.share),
            before: named(&Before::NAMES, stored.get("before")).unwrap_or_default(),
            when_gone: named(&WhenGone::NAMES, stored.get("whenGone")).unwrap_or_default(),
        }
    }

    /// The settings as they apply: a summary needs Auto-compact, and without it the entry is refreshed.
    pub fn applied(self, auto_compact: bool) -> Self {
        Self { before: if auto_compact { self.before } else { Before::Refresh }, ..self }
    }

    /// Who decides about refreshes: this setting, unless `agent` has only the switch of upstream's rule on.
    pub fn rule(agent: &Doc) -> Rule {
        let learned = agent.get("promptCacheWarming") == Some(&Value::Bool(true));
        match (Self::stored(agent), Self::of(agent)) {
            (None, _) if learned => Rule::Learned,
            (_, settings) if settings.keep => Rule::Share(settings),
            _ if learned => Rule::Learned,
            _ => Rule::Off,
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
            next.before = named(&Before::NAMES, Some(before)).ok_or_else(|| format!("usage: before {}", listed(&Before::NAMES)))?;
        }
        if let Some(when_gone) = input.get("whenGone") {
            next.when_gone = named(&WhenGone::NAMES, Some(when_gone)).ok_or_else(|| format!("usage: whenGone {}", listed(&WhenGone::NAMES)))?;
        }
        Ok(next.to_value())
    }

    fn to_value(self) -> Value {
        json!({
            "keep": self.keep,
            "share": self.share,
            "before": name_of(&Before::NAMES, self.before),
            "whenGone": name_of(&WhenGone::NAMES, self.when_gone),
        })
    }

    /// The answer of a read and of a write: the settings, who decides about refreshes, and whether each choice does anything.
    /// A summary needs Auto-compact, so with it off neither choice of one does.
    pub fn view(agent: &Doc) -> Value {
        let settings = Self::of(agent);
        let auto = auto_compact(agent);
        let mut view = settings.to_value();
        view["rule"] = json!(match Self::rule(agent) {
            Rule::Share(_) => "share",
            Rule::Learned => "learned",
            Rule::Off => "off",
        });
        view["beforeApplies"] = json!(settings.before != Before::Summary || auto);
        view["whenGoneApplies"] = json!(match settings.when_gone {
            // The head cannot edit its context yet: the conversation is left as it is, never summarised in its place.
            WhenGone::HeadEdits => false,
            WhenGone::Summarise => auto,
            WhenGone::Leave => true,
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
    fn without_a_stored_setting_the_cache_is_kept_and_the_head_edits() {
        let settings = PromptCache::of(&agent(json!({})));
        assert_eq!(settings, PromptCache { keep: true, share: 10, before: Before::Refresh, when_gone: WhenGone::HeadEdits });
        assert_eq!(PromptCache::rule(&agent(json!({}))), Rule::Share(settings));
    }

    #[test]
    fn what_somebody_decided_before_counts_until_something_is_stored() {
        let idle_off = agent(json!({ "autoClear": { "enabled": false } }));
        assert_eq!(PromptCache::of(&idle_off).when_gone, WhenGone::Leave);
        assert_eq!(PromptCache::of(&agent(json!({ "autoClear": { "enabled": true } }))).when_gone, WhenGone::HeadEdits);
        let mut stored = idle_off.clone();
        stored.insert(KEY.into(), PromptCache::section(&idle_off, &json!({ "share": 5 })).expect("stored"));
        assert_eq!(PromptCache::of(&stored).when_gone, WhenGone::Leave, "the first write keeps what counted");
        stored.insert(KEY.into(), PromptCache::section(&stored, &json!({ "whenGone": "headEdits" })).expect("stored"));
        assert_eq!(PromptCache::of(&stored).when_gone, WhenGone::HeadEdits, "and a later decision wins");

        let learned = agent(json!({ "promptCacheWarming": true }));
        assert_eq!(PromptCache::rule(&learned), Rule::Learned, "only upstream's switch is on");
        let both = |keep: bool| agent(json!({ "promptCacheWarming": true, "promptCache": { "keep": keep } }));
        assert!(matches!(PromptCache::rule(&both(true)), Rule::Share(_)));
        assert_eq!(PromptCache::rule(&both(false)), Rule::Learned);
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
            json!({ "whenGone": "clear" }),
            json!({ "idleMs": 5 }),
            json!([]),
        ] {
            assert!(PromptCache::section(&none, &refused).is_err(), "{refused}");
        }
        let whole = PromptCache::section(&none, &json!({ "before": "summary" })).expect("taken");
        assert_eq!(whole, json!({ "keep": true, "share": 10, "before": "summary", "whenGone": "headEdits" }));
        assert_eq!(PromptCache::of(&agent(json!({ "promptCache": { "share": 90, "before": 3 } }))), PromptCache::default(), "a hand-edited file");
    }

    #[test]
    fn the_answer_says_when_a_choice_does_nothing() {
        let view = |compaction: Value, stored: Value| PromptCache::view(&agent(json!({ "compaction": compaction, "promptCache": stored })));
        let summaries = json!({ "before": "summary", "whenGone": "summarise" });
        let off = view(json!({ "auto": false }), summaries.clone());
        assert_eq!((&off["beforeApplies"], &off["whenGoneApplies"]), (&json!(false), &json!(false)));
        let on = view(json!({}), summaries);
        assert_eq!((&on["beforeApplies"], &on["whenGoneApplies"], &on["rule"]), (&json!(true), &json!(true), &json!("share")));
        let edits = view(json!({ "auto": false }), json!({}));
        assert_eq!((&edits["beforeApplies"], &edits["whenGoneApplies"]), (&json!(true), &json!(false)));
    }
}
