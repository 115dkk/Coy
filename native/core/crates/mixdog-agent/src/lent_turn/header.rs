//! What a session's header holds while its turn is lent. The hop writes the picked model over the session's own, as every hop does, because the
//! tools, the prompt and the wire of a turn come from the header. Beside it stands what the header had before, value by value ([`KEY`]). The
//! way back needs nothing else: it restores what the hop changed and asks no provider, so it holds when a turn is stopped, when it fails, and
//! when the core died in the middle of it.

use std::borrow::Cow;

use mixdog_store::schema::record::{Header, HeaderChange};
use serde_json::{Value, json};

use crate::compact::pressure::{invalidate_context_usage_snapshot, invalidate_provider_context_baseline};

/// The header's key: `{ turn, at, back: { set, unset } }`.
pub const KEY: &str = "lentTurn";

/// How full the window is, as the model that ran last measured it. After the way back nobody has measured the session's own model.
const READINGS: [&str; 5] = ["lastInputTokens", "lastOutputTokens", "lastCachedReadTokens", "lastCacheWriteTokens", "lastContextTokens"];

/// Not restored: readings, which are taken anew; what the run itself keeps for the session's own model and saves when it ends; and what
/// belongs to the turn or the record.
const NOT_BACK: [&str; 9] = [
    "lastContextTokensUpdatedAt",
    "lastContextTokensStaleAfterCompact",
    "contextUsageSnapshot",
    "providerState",
    "lastProviderCacheObservation",
    "activeTurnCheckpoint",
    "updatedAt",
    "pendingRoute",
    KEY,
];

fn goes_back(key: &str) -> bool {
    !READINGS.contains(&key) && !NOT_BACK.contains(&key) && !key.starts_with("contextPressureBaseline")
}

/// Marks `change`, the hop of `header` onto the picked model, as a loan for `turn`: with it the header holds what it takes to undo the hop.
/// The wire of the new route is written after the hop, so its old value is kept whatever the hop says of it.
pub fn lend(header: &Header, change: &mut HeaderChange, turn: &str, at: i64) {
    // A loan inside a loan would have the picked model as the way back.
    if header.contains_key(KEY) {
        return;
    }
    let (mut set, mut unset) = (Header::new(), Vec::new());
    let changed = change.set.keys().chain(&change.unset).chain(change.patch.keys()).map(String::as_str);
    for key in changed.chain(["wireRoute"]).filter(|key| goes_back(key)) {
        match header.get(key) {
            Some(value) => drop(set.insert(key.to_owned(), value.clone())),
            None if unset.iter().any(|known| known == key) => {}
            None => unset.push(key.to_owned()),
        }
    }
    change.set.insert(KEY.to_owned(), json!({ "turn": turn, "at": at, "back": { "set": set, "unset": unset } }));
}

/// The change that ends a loan: the session is on its own model, with its own tools, prompt and wire. `None` for a session that has lent
/// nothing.
pub fn give_back(header: &Header, now: i64) -> Option<HeaderChange> {
    let loan = header.get(KEY)?;
    let mut change = HeaderChange::default();
    let back = &loan["back"];
    for (key, value) in back["set"].as_object().into_iter().flatten() {
        if header.get(key) != Some(value) {
            change.set.insert(key.clone(), value.clone());
        }
    }
    let gone = back["unset"].as_array().into_iter().flatten().filter_map(Value::as_str);
    change.unset.extend(gone.filter(|key| header.contains_key(*key)).map(str::to_owned));
    for key in READINGS {
        change.set.insert(key.to_owned(), json!(0));
    }
    for patch in [invalidate_context_usage_snapshot(), invalidate_provider_context_baseline()] {
        change.unset.extend(patch.unset);
        change.set.extend(patch.set);
    }
    change.set.insert("lastContextTokensUpdatedAt".to_owned(), json!(now));
    change.set.insert("updatedAt".to_owned(), json!(now));
    // The session's own model was last asked when the turn was lent: how long its cache holds counts from there.
    if header.contains_key("lastProviderSendAt")
        && let Some(at) = loan["at"].as_i64()
    {
        change.set.insert("lastProviderSendAt".to_owned(), json!(at));
    }
    // A thread that the provider keeps is the other model's.
    change.unset.push("providerState".to_owned());
    change.unset.push(KEY.to_owned());
    Some(change)
}

/// `header` as the session itself has it, for whoever takes something over from it while its turn is lent: an agent that it starts, a
/// conversation that is made from it, a look at its next turn.
pub fn own(header: &Header) -> Cow<'_, Header> {
    let now = header.get("updatedAt").and_then(Value::as_i64).unwrap_or_default();
    let Some(change) = give_back(header, now) else { return Cow::Borrowed(header) };
    let mut own = header.clone();
    for key in &change.unset {
        own.shift_remove(key);
    }
    own.extend(change.set);
    Cow::Owned(own)
}

/// [`own`] of a session that is read as a value.
pub fn own_value(session: &Value) -> Cow<'_, Value> {
    match session.as_object().map(own) {
        Some(Cow::Owned(own)) => Cow::Owned(Value::Object(own)),
        _ => Cow::Borrowed(session),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(value: Value) -> Header {
        value.as_object().unwrap().clone()
    }

    fn after(header: &Header, change: &HeaderChange) -> Header {
        let mut next = header.clone();
        next.retain(|key, _| !change.unset.contains(key));
        next.extend(change.set.clone());
        next
    }

    #[test]
    fn a_session_has_its_own_model_tools_and_prompt_back_after_a_lent_turn() {
        let own_header = obj(json!({
            "provider": "anthropic", "model": "claude-opus-5-1", "effort": "high", "promptBase": "for claude", "tools": ["read", "edit"],
            "wireRoute": { "wire": "messages" }, "transcriptEpoch": "e1", "routeFallbacks": [{ "provider": "openai", "model": "gpt" }],
            "lastContextTokens": 90_000, "lastProviderSendAt": 50, "title": "Mine"
        }));
        let mut hop = HeaderChange {
            set: obj(json!({
                "provider": "custom-1", "model": "fixture", "effort": null, "promptBase": "for the bridge", "tools": ["load_tool"], "wireRoute": null,
                "transcriptEpoch": "e2", "toolExposureMode": "bridge", "lastContextTokens": 0, "updatedAt": 100
            })),
            unset: vec!["providerState".into(), "account".into()],
            patch: Default::default(),
        };
        lend(&own_header, &mut hop, "turn-1", 100);
        let mut lent = after(&own_header, &hop);
        assert_eq!((&lent["model"], &lent[KEY]["turn"]), (&json!("fixture"), &json!("turn-1")));
        // What the turn does meanwhile: the wire of the picked model, its readings, a thread at its provider, and a title.
        lent.extend(obj(json!({
            "wireRoute": { "wire": "chat" }, "lastContextTokens": 48_000, "lastProviderSendAt": 900, "providerState": { "x": 1 }, "title": "New"
        })));
        let back = after(&lent, &give_back(&lent, 1_000).unwrap());
        for key in ["provider", "model", "effort", "promptBase", "tools", "wireRoute", "transcriptEpoch", "routeFallbacks"] {
            assert_eq!(back.get(key), own_header.get(key), "{key}");
        }
        for key in [KEY, "toolExposureMode", "providerState", "account"] {
            assert!(!back.contains_key(key), "{key}");
        }
        assert_eq!((&back["title"], &back["lastContextTokens"], &back["lastProviderSendAt"]), (&json!("New"), &json!(0), &json!(100)));
        assert_eq!(own(&lent)["model"], "claude-opus-5-1", "whoever reads it in between sees the session's own model");
        assert!(give_back(&back, 2_000).is_none() && matches!(own(&back), Cow::Borrowed(_)), "once");
    }

    #[test]
    fn a_loan_that_cannot_be_read_goes_and_changes_no_route() {
        let broken = obj(json!({ "provider": "p", "model": "m", (KEY): "?" }));
        let back = after(&broken, &give_back(&broken, 5).unwrap());
        assert_eq!((&back["provider"], back.contains_key(KEY)), (&json!("p"), false));
    }

    #[test]
    fn a_second_hop_does_not_take_the_place_of_the_way_back() {
        let mut lent = obj(json!({ "model": "own" }));
        let mut hop = HeaderChange { set: obj(json!({ "model": "picked" })), ..HeaderChange::default() };
        lend(&lent, &mut hop, "t", 1);
        lent = after(&lent, &hop);
        let mut again = HeaderChange { set: obj(json!({ "model": "third" })), ..HeaderChange::default() };
        lend(&lent, &mut again, "t", 2);
        lent = after(&lent, &again);
        assert_eq!(own(&lent)["model"], "own");
    }
}
