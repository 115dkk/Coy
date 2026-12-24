use serde_json::json;

use super::*;

fn header(value: Value) -> Header {
    value.as_object().cloned().expect("a header")
}

fn sent() -> Sent {
    Sent { at: 1_000, provider: "anthropic".into(), model: "claude".into(), account: "acct-a".into(), kept: true, rewritten: false, context_tokens: 30_000 }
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
    assert_eq!(broken(&sent(), &with(json!({}))), None, "one provider goes by two names");
    assert_eq!(broken(&sent(), &with(json!({ "model": "other" }))), Some(GoneWhy::Model));
    assert_eq!(broken(&sent(), &with(json!({ "provider": "openai", "model": "gpt" }))), Some(GoneWhy::Provider));
    assert_eq!(broken(&sent(), &with(json!({ "pendingRoute": { "provider": "anthropic", "model": "next" } }))), Some(GoneWhy::Model));
    assert_eq!(broken(&sent(), &with(json!({ "account": "acct-b" }))), Some(GoneWhy::Account));
    assert_eq!(broken(&sent(), &with(json!({ "account": "acct-a" }))), None);
    assert_eq!(broken(&Sent { rewritten: true, ..sent() }, &with(json!({}))), Some(GoneWhy::Rewritten));
}

/// What somebody put back counts for the next message, however late, and no longer once that one was answered.
#[test]
fn a_context_put_back_counts_until_the_next_request() {
    let put_back = |at: i64, sent_at: i64| header(json!({ "contextPutBackAt": at, "lastProviderSendAt": sent_at }));
    assert!(put_back_since(Some(&sent()), &put_back(2_000, 1_000)));
    assert!(put_back_since(None, &put_back(2_000, 1_000)), "the record of the send is dropped after two days, the header stays");
    assert!(!put_back_since(Some(&sent()), &put_back(2_000, 3_000)));
    assert!(!put_back_since(Some(&Sent { at: 3_000, ..sent() }), &put_back(2_000, 1_000)));
    assert!(!put_back_since(Some(&sent()), &header(json!({}))));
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

/// Before the next turn a history is replaced only for whoever chose that, with Auto-compact on, an entry that is gone and a
/// context worth it. Everything else leaves the conversation whole, the defaults among it.
#[test]
fn a_returning_conversation_is_summarised_only_for_whoever_chose_it() {
    use mixdog_ai::cache_keep::WhenGone;
    let expired = State::Gone(GoneWhy::Expired);
    let chosen = Return {
        settings: PromptCache { when_gone: WhenGone::Summarise, ..PromptCache::default() },
        auto_compact: true,
        state: expired,
        rested: true,
        held: false,
        context_tokens: Some(200_000),
    };
    let ahead = Return { settings: PromptCache { before: Before::Summary, when_gone: WhenGone::Leave, ..PromptCache::default() }, held: true, ..chosen };
    let with = |when_gone| PromptCache { when_gone, ..PromptCache::default() };
    let table = [
        ("chosen, and the entry expired", chosen, Gone::Summarise),
        ("chosen, and the model is another", Return { state: State::Gone(GoneWhy::Model), ..chosen }, Gone::Summarise),
        ("nothing stored: the defaults", Return { settings: PromptCache::default(), ..chosen }, Gone::Leave),
        ("the head edits, which it cannot yet", Return { settings: with(WhenGone::HeadEdits), ..chosen }, Gone::Leave),
        ("left as it is", Return { settings: with(WhenGone::Leave), ..chosen }, Gone::Leave),
        ("Auto-compact off", Return { auto_compact: false, ..chosen }, Gone::Leave),
        ("the entry lives", Return { state: State::Live, ..chosen }, Gone::Leave),
        ("somebody just shaped the context", Return { state: State::Gone(GoneWhy::Rewritten), ..chosen }, Gone::Leave),
        ("nothing was sent", Return { state: State::None, ..chosen }, Gone::Leave),
        ("a small context", Return { context_tokens: Some(19_999), ..chosen }, Gone::Leave),
        ("no lifetime named, back at once", Return { state: State::Unknown, rested: false, ..chosen }, Gone::Leave),
        ("no lifetime named, back after the idle window", Return { state: State::Unknown, ..chosen }, Gone::Summarise),
        ("a summary written before the end", ahead, Gone::Summarise),
        ("back before the end", Return { state: State::Live, ..ahead }, Gone::Leave),
        ("its summary, with Auto-compact switched off since", Return { auto_compact: false, ..ahead }, Gone::Leave),
        ("no summary was written in time", Return { held: false, ..ahead }, Gone::Leave),
    ];
    for (what, back, expected) in table {
        assert_eq!(before(&back), expected, "{what}");
    }
}
