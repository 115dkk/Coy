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
        kept: true,
        rewritten: false,
        front: None,
        attempted: false,
        unkept: false,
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
    assert_eq!(broken(&sent(), &with(json!({}))), None, "one provider goes by two names");
    assert_eq!(broken(&sent(), &with(json!({ "model": "other" }))), Some(GoneWhy::Model));
    assert_eq!(broken(&sent(), &with(json!({ "provider": "openai", "model": "gpt" }))), Some(GoneWhy::Provider));
    assert_eq!(broken(&sent(), &with(json!({ "pendingRoute": { "provider": "anthropic", "model": "next" } }))), Some(GoneWhy::Model));
    assert_eq!(broken(&sent(), &with(json!({ "account": "acct-b" }))), Some(GoneWhy::Account));
    assert_eq!(broken(&sent(), &with(json!({ "account": "acct-a" }))), None);
    assert_eq!(broken(&Sent { rewritten: true, ..sent() }, &with(json!({}))), Some(GoneWhy::Rewritten));
}

#[test]
fn the_journal_retires_the_old_entry_but_not_the_next_step() {
    let header = header(json!({"contextRewrittenAt": 2_000, "lastProviderSendAt":1_000}));
    for at in [1_000, 2_000] {
        assert_eq!(broken(&Sent { at, ..sent() }, &header), Some(GoneWhy::Rewritten));
    }
    assert_eq!(broken(&Sent { at: 2_001, ..sent() }, &header), None);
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
        context_tokens: Some(200_000),
    };
    let ahead = Return { settings: PromptCache { before: Before::Compact, when_gone: WhenGone::Leave, ..PromptCache::default() }, ..chosen };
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
        ("an earlier choice never triggers a later compaction", ahead, Gone::Leave),
        ("back before the end", Return { state: State::Live, ..ahead }, Gone::Leave),
        ("its summary, with Auto-compact switched off since", Return { auto_compact: false, ..ahead }, Gone::Leave),
    ];
    for (what, back, expected) in table {
        assert_eq!(before(&back), expected, "{what}");
    }
}

#[test]
fn an_older_client_reads_a_held_entry_as_switched_off() {
    #[derive(serde::Deserialize)]
    struct OlderStatus {
        state: CacheState,
        keep: OlderKeep,
    }
    #[derive(serde::Deserialize)]
    struct OlderKeep {
        stopped: CacheKeepStopped,
        done: u32,
        most: u32,
    }
    let live = Status { state: State::Live, expires_at: Some(5), ttl_ms: Some(4), touched_at: Some(1), proof: Proof::Usage };
    let keep = CacheKeep {
        edits: None,
        can_stop: None,
        action: CacheKeepAction::Refresh,
        acts_at: None,
        done: 2,
        most: 19,
        stopped: Some(CacheKeepStopped::Off),
        held: Some(true),
    };
    let value = json!(CacheStatus { keep: Some(keep), ..wire(&live) });
    assert_eq!(value["keep"], json!({"action":"refresh", "stopped":"off", "held":true, "done":2, "most":19}));
    let old: OlderStatus = serde_json::from_value(value).unwrap();
    assert_eq!((old.state, old.keep.stopped, old.keep.done, old.keep.most), (CacheState::Live, CacheKeepStopped::Off, 2, 19));
}

impl CacheKeeper {
    pub(crate) async fn check_hold(&self, id: &ThreadId, header: &Header) {
        assert!(self.cache_keep(id, &self::header(json!({"visibility":"agent-only"})), Some(false)).await.is_none());
        assert!(!self.rests(id));
        let status = self.cache_keep(id, header, Some(false)).await.unwrap();
        assert_eq!(json!(status)["keep"], json!({"action":"refresh", "stopped":"off", "held":true, "done":1, "most":19}));
        for keep in [false, true] {
            self.parts
                .config
                .update_agent(move |agent| {
                    agent.insert("promptCache".into(), json!({"keep":keep,"before":"summary"}));
                    agent.insert("compaction".into(), json!({"auto":true}));
                    Ok(())
                })
                .await
                .unwrap();
            self.parts.warmer.note_keep_changed();
            assert_eq!(self.parts.warmer.rearm_after_restart().await, 0);
            assert!(self.parts.warmer.chain_state(id.as_str()).is_none());
            assert_eq!(self.idle_action(id, header), None);
            let shown = self.shown(id, header).keep.unwrap();
            assert_eq!(shown.stopped, Some(CacheKeepStopped::Off));
            assert_eq!(shown.held, keep.then_some(true));
            let resumes = if keep { CacheKeepAction::Summary } else { CacheKeepAction::Refresh };
            assert_eq!(shown.action, resumes, "it names what is taken up again, and nothing where it is off for all");
        }
        let choose = async |before: &'static str| {
            let settings = json!({"before":before, "whenStopped":"compact"});
            self.parts.config.update_agent(|agent| Ok(drop(agent.insert("promptCache".into(), settings)))).await.unwrap();
        };
        choose("compact").await;
        assert_eq!(self.idle_action(id, header), None, "the choice belongs to the refresh");
        choose("refresh").await;
        let last = self.shown(id, header).keep.unwrap();
        assert_eq!((last.held, last.can_stop, last.action, last.stopped), (Some(true), Some(true), CacheKeepAction::Summary, Some(CacheKeepStopped::Off)));
        assert!(last.acts_at.is_some());
        let stopped = self.cache_keep(id, header, Some(false)).await.unwrap().keep.unwrap();
        assert_eq!((stopped.held, stopped.acts_at, stopped.can_stop), (Some(true), None, None));
        assert_eq!((stopped.action, stopped.edits), (CacheKeepAction::Refresh, None));
        choose("compact").await;
        let resumed = self.cache_keep(id, header, Some(true)).await.unwrap().keep.unwrap();
        assert_eq!((resumed.held, resumed.action), (Some(false), CacheKeepAction::Summary));
        assert!(self.idle_action(id, header).is_some());
        assert!(self.parts.warmer.chain_state(id.as_str()).is_some());
    }
}
