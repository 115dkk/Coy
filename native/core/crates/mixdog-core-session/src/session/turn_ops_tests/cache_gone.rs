//! A conversation whose prompt cache may be gone when its next turn begins (ADR 0026, decision 5): the host's answer takes the
//! place of the idle rule's clock, and clients hear of the cache with the route that has it.

use super::super::cache_gone::Gone;
use super::super::testing::{GoneAnswer, lock};
use super::*;
use mixdog_app_protocol::v2::cache::{CacheGoneWhy, CacheProof, CacheState, CacheStatus};
use mixdog_app_protocol::v2::thread::ThreadRoute;

fn answered(rig: &Rig, answer: Gone) -> std::sync::Arc<GoneAnswer> {
    let gone = std::sync::Arc::new(GoneAnswer { answer, asked: Default::default() });
    *lock(&rig.compaction.gone) = Some(gone.clone());
    gone
}

fn completed(rig: &Rig, handle: &SessionHandle) -> usize {
    rig.feeds.frames(handle.id.as_str()).iter().filter(|(_, method, _)| method == "turn/completed").count()
}

/// The idle rule is on and its window long gone; what happens is what the host says, at once or after hours.
#[tokio::test(start_paused = true)]
async fn the_hosts_answer_takes_the_idle_rules_place() {
    let summary = || vec!["compact auto_clear true".to_owned()];
    for (answer, auto, hours, expected) in [
        (Gone::Leave, true, 5, vec![]),
        (Gone::Summarise, true, 0, summary()),
        // Whatever the host says, nothing replaces the history while Auto-compact is off.
        (Gone::Summarise, false, 5, vec![]),
    ] {
        let rig = Rig::new();
        let directory = SessionDirectory::new(rig.deps());
        *lock(&rig.compaction.synced) = Some(json!({ "auto": auto }));
        *lock(&rig.compaction.route) =
            ThreadRoute { auto_clear: Some(json!({ "enabled": true, "idleMs": 3_600_000, "minContextPercent": 0 })), ..Default::default() };
        *lock(&rig.compaction.result) = Some(json!({ "changed": true }));
        let handle = start_thread(&directory).await;
        turn(&handle, "work", "op-1").await;
        eventually_on!(&[&handle.cell.stepped], || idle(&handle).then_some(())).await;
        let gone = answered(&rig, answer);
        rig.clock.0.fetch_add(hours * 3_600_000, std::sync::atomic::Ordering::SeqCst);
        turn(&handle, "back again", "op-2").await;
        eventually_on!(&[&handle.cell.stepped], || (completed(&rig, &handle) == 2).then_some(())).await;
        assert_eq!(gone.asked.load(std::sync::atomic::Ordering::SeqCst), 1);
        let summaries: Vec<String> = lock(&rig.compaction.calls).iter().filter(|call| call.starts_with("compact ")).cloned().collect();
        assert_eq!(summaries, expected, "{answer:?}, Auto-compact {auto}");
        directory.shutdown().await;
    }
}

#[tokio::test(start_paused = true)]
async fn another_model_tells_clients_what_became_of_the_cache() {
    let rig = Rig::new();
    let directory = SessionDirectory::new(rig.deps());
    *lock(&rig.compaction.cache) = Some(|header| {
        let moved = header.get("pendingRoute").is_some();
        CacheStatus {
            state: if moved { CacheState::Gone } else { CacheState::Live },
            expires_at: None,
            ttl_ms: None,
            touched_at: None,
            proof: CacheProof::Usage,
            gone_why: moved.then_some(CacheGoneWhy::Model),
            keep: None,
            refreshed: None,
            front: None,
        }
    });
    let handle = start_thread(&directory).await;
    turn(&handle, "work", "op-1").await;
    eventually_on!(&[&handle.cell.stepped], || idle(&handle).then_some(())).await;
    let set = json!({ "pendingRoute": { "provider": "new-provider", "model": "new-model" } });
    let patch = CoreRequest {
        method: Method("thread/header/patch"),
        params: json!({ "threadId": handle.id, "set": set }),
        op: None,
        ctx: CallContext::internal("test"),
    };
    handle.request(patch).await.expect("the header is patched");
    let told = || {
        let frames = rig.feeds.frames(handle.id.as_str());
        frames.iter().rev().find(|(_, method, _)| method == "thread/context/updated").map(|(_, _, params)| params.pointer("/value/cache/goneWhy").cloned())
    };
    eventually_on!(&[&handle.cell.stepped], || (told() == Some(Some(json!("model")))).then_some(())).await;
    directory.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn a_message_during_the_idle_fork_starts_with_the_whole_conversation() {
    let rig = Rig::new();
    rig.set_script(super::super::tests::echo());
    let directory = SessionDirectory::new(rig.deps());
    let handle = start_thread(&directory).await;
    let writing = Arc::new(tokio::sync::Notify::new());
    *lock(&rig.compaction.idle_hold) = Some(writing.clone());
    answered(&rig, Gone::Leave);
    idle_prep_route(&rig, json!({"enabled":true,"idleMs":3_600_000,"minContextPercent":0}), true);
    turn(&handle, "first message", "op-1").await;
    turn_settled(&handle).await;
    rig.clock.0.fetch_add(IDLE_PREP_LEAD.as_millis() as u64, std::sync::atomic::Ordering::SeqCst);
    tokio::time::advance(IDLE_PREP_LEAD).await;
    eventually_on!(&[&rig.compaction.idle_called], || lock(&rig.compaction.idle_preps).iter().any(|s| s.starts_with("asked ")).then_some(())).await;
    *lock(&rig.compaction.idle_at) = None;
    turn(&handle, "second message", "op-2").await;
    eventually_on!(&[&handle.cell.stepped], || (completed(&rig, &handle) == 2).then_some(())).await;
    writing.notify_waiters();
    idle_prep_settles().await;
    assert_eq!(idle_prepared(&rig), 0);
    let rows = directory.model_context(&handle.id).read().await.unwrap();
    let history = json!(rows).to_string();
    assert!(history.contains("first message") && history.contains("second message"), "{history}");
    directory.shutdown().await;
}
