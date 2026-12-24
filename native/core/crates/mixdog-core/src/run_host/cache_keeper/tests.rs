use serde_json::json;

use super::*;

fn header(value: Value) -> Header {
    value.as_object().cloned().expect("a header")
}

fn sent() -> Sent {
    Sent {
        at: 1_000,
        provider: "anthropic".into(),
        model: "claude".into(),
        account: "acct-a".into(),
        tools: digest(&Vec::<()>::new()),
        instructions: String::new(),
        kept: true,
        rewritten: false,
        context_tokens: 30_000,
    }
}

#[test]
fn only_a_heads_or_a_chats_conversation_is_kept() {
    assert!(is_kept(&header(json!({ "sourceType": "lead" }))));
    for other in [
        json!({ "owner": "agent" }),
        json!({ "visibility": "agent-only" }),
        json!({ "sessionMode": "agent" }),
        json!({ "toolProfile": "headless" }),
        json!({ "toolProfile": "heartbeat" }),
    ] {
        assert!(!is_kept(&header(other.clone())), "{other}");
    }
}

/// The next request is compared with the last one: the route a pick is held for counts, a return to the entry's route finds it
/// again, and a rewritten history has none.
#[test]
fn what_parts_the_next_request_from_the_entry_is_named() {
    let own = json!({ "provider": "anthropic-api", "model": "claude" });
    let with = |extra: Value| {
        let mut own = own.as_object().cloned().unwrap();
        own.extend(extra.as_object().cloned().unwrap());
        own
    };
    assert_eq!(broken(&sent(), &with(json!({})), None), None, "one provider goes by two names");
    assert_eq!(broken(&sent(), &with(json!({ "model": "other" })), None), Some(GoneWhy::Model));
    assert_eq!(broken(&sent(), &with(json!({ "provider": "openai", "model": "gpt" })), None), Some(GoneWhy::Provider));
    assert_eq!(broken(&sent(), &with(json!({ "pendingRoute": { "provider": "anthropic", "model": "next" } })), None), Some(GoneWhy::Model));
    assert_eq!(broken(&sent(), &with(json!({ "account": "acct-b" })), None), Some(GoneWhy::Account));
    assert_eq!(broken(&sent(), &with(json!({ "account": "acct-a" })), None), None);
    assert_eq!(broken(&Sent { rewritten: true, ..sent() }, &with(json!({})), None), Some(GoneWhy::Rewritten));
}

#[test]
fn a_record_of_what_was_sent_reads_as_it_was_written() {
    let rewritten = Sent { rewritten: true, ..sent() };
    assert_eq!(Sent::of(&rewritten.json()), Some(rewritten));
    assert_eq!(Sent::of(&json!({ "provider": "x" })), None, "a record without its time says nothing");
}

/// Clients and the head are told a time only where there is one, and an entry that is gone for another reason than its age has
/// no moment it ended at.
#[test]
fn the_status_on_the_wire_says_only_what_is_known() {
    let live = Status { state: State::Live, expires_at: Some(5), ttl_ms: Some(4), touched_at: Some(1), proof: Proof::Usage };
    assert_eq!(json!(wire(&live)), json!({ "state": "live", "expiresAt": 5, "ttlMs": 4, "touchedAt": 1, "proof": "usage" }));
    let moved = Status { state: State::Gone(GoneWhy::Model), proof: Proof::Declared, ..live };
    assert_eq!(json!(wire(&moved)), json!({ "state": "gone", "ttlMs": 4, "touchedAt": 1, "proof": "declared", "goneWhy": "model" }));
    let unknown = Status { state: State::Unknown, expires_at: None, ttl_ms: None, ..moved };
    assert_eq!(json!(wire(&unknown)), json!({ "state": "unknown", "touchedAt": 1, "proof": "declared" }));
}
