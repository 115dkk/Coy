//! With Auto-compact off (`compaction.auto: false`) nothing puts a summary in the place of a head's history unless somebody
//! asks for one (ADR 0026, decision 9): not an idle time, not a change of the model, not a question asked beside a cold
//! conversation, not the head itself, and not an heir the conversation does not fit into.

use super::super::testing::lock;
use super::*;
use mixdog_app_protocol::v2::thread::ThreadRoute;

const HOUR_MS: u64 = 3_600_000;

/// The settings of a person who switched Auto-compact off and never touched the idle rule, whose default is on.
fn auto_compact(rig: &Rig, auto: bool) {
    *lock(&rig.compaction.synced) = Some(json!({ "auto": auto, "onModelChange": true, "summaryMode": "smart" }));
    *lock(&rig.compaction.route) =
        ThreadRoute { auto_clear: Some(json!({ "enabled": true, "idleMs": HOUR_MS, "minContextPercent": 0 })), ..Default::default() };
    *lock(&rig.compaction.result) = Some(json!({ "changed": true }));
}

async fn settled(handle: &SessionHandle) {
    eventually_on!(&[&handle.cell.stepped], || idle(handle).then_some(())).await;
}

fn summaries(rig: &Rig) -> Vec<String> {
    lock(&rig.compaction.calls).iter().filter(|call| call.starts_with("compact ")).cloned().collect()
}

fn completed(rig: &Rig, handle: &SessionHandle) -> usize {
    rig.feeds.frames(handle.id.as_str()).iter().filter(|(_, method, _)| method == "turn/completed").count()
}

/// The defect: a head left alone for longer than the idle window had its history replaced before the next turn, although
/// Auto-compact was off. With it on the idle rule works as before.
#[tokio::test(start_paused = true)]
async fn coming_back_after_the_idle_window_keeps_the_history() {
    for (auto, expected) in [(false, vec![]), (true, vec!["compact auto_clear true".to_owned()])] {
        let rig = Rig::new();
        let directory = SessionDirectory::new(rig.deps());
        auto_compact(&rig, auto);
        let handle = start_thread(&directory).await;
        turn(&handle, "work", "op-1").await;
        settled(&handle).await;
        assert!(handle.header_snapshot().get("lastUsedAt").is_some(), "the turn stamped its use");
        rig.clock.0.fetch_add(2 * HOUR_MS, std::sync::atomic::Ordering::SeqCst);
        turn(&handle, "back again", "op-2").await;
        eventually_on!(&[&handle.cell.stepped], || (completed(&rig, &handle) == 2).then_some(())).await;
        assert_eq!(summaries(&rig), expected, "Auto-compact {auto}");
        directory.shutdown().await;
    }
}

async fn header_patch(handle: &SessionHandle, set: Value) {
    let params = json!({ "threadId": handle.id, "set": set });
    handle
        .request(CoreRequest { method: Method("thread/header/patch"), params, op: None, ctx: CallContext::internal("test") })
        .await
        .expect("the header is patched");
}

/// A model picked for the next turn compacts on the old route first (`compaction.onModelChange`, on by default): not with
/// Auto-compact off.
#[tokio::test(start_paused = true)]
async fn a_change_of_the_model_keeps_the_history() {
    use mixdog_core_ports::ports::route::PRE_SWITCH_COMPACTION;
    for (auto, expected) in [(false, vec![]), (true, vec!["compact manual false".to_owned()])] {
        let rig = Rig::new();
        let directory = SessionDirectory::new(rig.deps());
        auto_compact(&rig, auto);
        let handle = start_thread(&directory).await;
        turn(&handle, "work", "op-1").await;
        settled(&handle).await;
        let pick = json!({ "provider": "new-provider", "model": "new-model", (PRE_SWITCH_COMPACTION): true });
        header_patch(&handle, json!({ "provider": "old-provider", "model": "old-model", "pendingRoute": pick })).await;
        turn(&handle, "on the new model", "op-2").await;
        eventually_on!(&[&handle.cell.stepped], || (completed(&rig, &handle) == 2).then_some(())).await;
        assert_eq!(summaries(&rig), expected, "Auto-compact {auto}");
        directory.shutdown().await;
    }
}

/// A side question on a cold conversation has it compacted first, and the session tool lets the head compact its own: neither
/// is the person's own wish. The button and the command are.
#[tokio::test(start_paused = true)]
async fn only_the_person_compacts() {
    let rig = Rig::new();
    let directory = SessionDirectory::new(rig.deps());
    auto_compact(&rig, false);
    let handle = start_thread(&directory).await;
    turn(&handle, "work", "op-1").await;
    settled(&handle).await;

    let side = call(&handle, "thread/compact/start", json!({ "options": { "idleOnly": true } }), "k-1").await.expect("answered");
    assert_eq!(side, json!({ "changed": false, "reason": "Auto-compact is off" }));
    for (method, params, op) in [("thread/compact/schedule", json!({}), "k-2"), ("thread/compact/start", json!({ "options": { "afterTurn": true } }), "k-3")] {
        let refused = plain_error(call(&handle, method, params, op).await.expect_err("the head does not compact"));
        assert!(refused.contains("only the user compacts this conversation"), "{refused}");
    }
    turn(&handle, "more work", "op-2").await;
    eventually_on!(&[&handle.cell.stepped], || (completed(&rig, &handle) == 2).then_some(())).await;
    assert_eq!(summaries(&rig), Vec::<String>::new());

    let asked = call(&handle, "thread/compact/start", json!({}), "k-4").await.expect("answered");
    assert_eq!((asked, summaries(&rig)), (json!({ "changed": true }), vec!["compact manual false".to_owned()]));
    directory.shutdown().await;
}

/// The switch went off after the head had asked, while its turn still ran: the compaction is not made, now or by the next start.
#[tokio::test(start_paused = true)]
async fn what_the_head_asked_for_goes_with_the_switch() {
    let rig = Rig::new();
    let gate = held(&rig);
    let directory = SessionDirectory::new(rig.deps());
    auto_compact(&rig, true);
    let handle = start_thread(&directory).await;
    turn(&handle, "work", "op-1").await;
    eventually_on!(&[&handle.cell.stepped], || (!idle(&handle)).then_some(())).await;
    call(&handle, "thread/compact/schedule", json!({}), "k-1").await.expect("scheduled");
    let owed = || handle.cell.header.load().contains_key("compactionOwed");
    assert!(owed());
    auto_compact(&rig, false);
    gate.notify_one();
    eventually_on!(&[&handle.cell.stepped], || (completed(&rig, &handle) == 1 && !owed()).then_some(())).await;
    settled(&handle).await;
    assert_eq!(summaries(&rig), Vec::<String>::new());
    directory.shutdown().await;
}

/// The summary written before the cache ends is only of use to the idle rule, which does not run.
#[tokio::test(start_paused = true)]
async fn no_summary_is_written_ahead_for_an_idle_conversation() {
    let rig = Rig::new();
    let directory = SessionDirectory::new(rig.deps());
    auto_compact(&rig, false);
    let now = rig.clock.0.load(std::sync::atomic::Ordering::SeqCst) as f64;
    *lock(&rig.compaction.idle_at) = Some(now + IDLE_PREP_LEAD.as_millis() as f64);
    let handle = start_thread(&directory).await;
    turn(&handle, "work", "op-1").await;
    settled(&handle).await;
    tokio::time::advance(IDLE_PREP_LEAD * 2).await;
    idle_prep_settles().await;
    assert_eq!(idle_prepared(&rig), 0);
    directory.shutdown().await;
}

/// A conversation too large for the model a copy is made for is refused with what the person can do, never summarised
/// unasked; asked for a compacted copy, the copy is one.
#[tokio::test(start_paused = true)]
async fn a_copy_the_conversation_does_not_fit_into_is_refused_unless_it_was_asked_to_be_compact() {
    let rig = Rig::new();
    rig.set_script(super::super::tests::echo());
    let directory = SessionDirectory::new(rig.deps());
    auto_compact(&rig, false);
    let source = start_thread(&directory).await;
    turn(&source, "a long talk", "op-1").await;
    settled(&source).await;
    header_patch(&source, json!({ "provider": "openai", "model": "gpt-5" })).await;
    let rows = directory.model_context(&source.id).read().await.expect("the source's context").len();
    *lock(&rig.inherit.basis) = Some((200, 300, true));
    *lock(&rig.inherit.measured) = [(1, (200, 50, true))].into_iter().collect();
    *lock(&rig.inherit.budget) = Some(100);
    *lock(&rig.compaction.heir_rows) = Some(vec![json!({ "role": "user", "content": "summary" })]);

    let verdict = preflight(&directory, json!({ "threadId": source.id })).await;
    assert_eq!((&verdict["fits"], &verdict["willCompact"]), (&json!(false), &json!(false)), "{verdict}");

    let refused = plain_error(call(&source, "thread/fork", json!({}), "fork-1").await.expect_err("too large"));
    assert!(refused.contains("needs 300 tokens") && refused.contains("Auto-compact is off"), "{refused}");
    assert!(lock(&rig.compaction.heir_asked).is_empty(), "nothing was summarised");
    assert_eq!(directory.model_context(&source.id).read().await.expect("the source's context").len(), rows, "the source keeps it whole");

    let copy = call(&source, "thread/fork", json!({ "compact": true }), "fork-2").await.expect("a compacted copy");
    assert_eq!((&copy["compacted"], lock(&rig.compaction.heir_asked).as_slice()), (&json!(true), [(100, true)].as_slice()));

    auto_compact(&rig, true);
    assert_eq!(preflight(&directory, json!({ "threadId": source.id })).await["willCompact"], json!(true), "with it on the core fits the copy");
    directory.shutdown().await;
}
