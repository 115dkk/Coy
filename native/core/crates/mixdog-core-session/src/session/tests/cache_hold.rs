use mixdog_core_api::DomainService as _;
use mixdog_protocol::Origin;

use super::*;
use crate::session::thread_settings::{ARCHIVE, SET_CACHE_KEEP, UNARCHIVE};
use crate::session::thread_settings_rig;
use crate::session::thread_state::SessionThreads;
use crate::session::turn_warm::TurnWarmth;

#[derive(Default)]
struct Notes {
    typed: Mutex<Vec<ThreadId>>,
    archives: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl TurnWarmth for Notes {
    fn begin(&self, _: &ThreadId, _: &Value, _: Option<&Value>) -> Box<dyn Send> {
        Box::new(())
    }
    fn person_typed(&self, id: &ThreadId) {
        lock(&self.typed).push(id.clone());
    }
    async fn archive_changed(&self, id: &str) {
        lock(&self.archives).push(id.to_owned());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn renewal_from_a_phone_or_desktop_and_the_next_persons_message() {
    let rig = Rig::new();
    rig.set_script(echo());
    let notes = Arc::new(Notes::default());
    let mut parts = rig.deps_parts(rig.store.clone());
    parts.warm = notes.clone();
    let directory = Arc::new(SessionDirectory::new(Arc::new(parts)));
    let hosted = thread_settings_rig::hosted(&directory, Arc::new(SessionThreads::new(directory.clone())));
    let built = thread_settings_rig::build(directory.clone(), hosted.workspaces.clone(), hosted.worktrees.clone(), Vec::new(), "/tasks".into()).await;
    let handle = start_thread(&directory).await;
    let call = async |method: &'static str, origin, n: u64, keep: Option<bool>| {
        let op = format!("0190f3c2-7a31-7c00-8000-{n:012}");
        let mut params = json!({ "threadId": handle.id, "opId": op });
        if let Some(keep) = keep {
            params["keep"] = json!(keep);
        }
        let ctx = CallContext::connection(ConnectionId(1), origin, CancellationToken::new());
        built.settings.call(CoreRequest { ctx, ..request(method, params, &op) }).await
    };
    *lock(&rig.compaction.cache) = Some(|_| serde_json::from_value(json!({"state":"live","proof":"usage","expiresAt":100})).unwrap());
    for (origin, n, keep) in [(Origin::Relay, 1, false), (Origin::Local, 2, true), (Origin::Ssh, 3, false)] {
        let Reply::Value(status) = call(SET_CACHE_KEEP, origin, n, Some(keep)).await.unwrap() else { panic!("expected status") };
        assert_eq!(status["expiresAt"], 100);
        assert_eq!(lock(&rig.compaction.renewals).last(), Some(&(handle.id.clone(), Some(keep))));
    }
    call(ARCHIVE, Origin::Local, 4, None).await.unwrap();
    call(UNARCHIVE, Origin::Local, 5, None).await.unwrap();
    assert_eq!(*lock(&notes.archives), [handle.id.as_str(), handle.id.as_str()]);
    *lock(&rig.compaction.cache) = None;
    assert!(matches!(call(SET_CACHE_KEEP, Origin::Relay, 6, Some(true)).await, Err(CoreError::DomainError { .. })));
    for (op, ctx, kickoff) in [("op-7", CallContext::internal("routine"), false), ("op-8", connection(), true)] {
        let params = json!({ "threadId":handle.id, "opId":op, "input":{"prompt":"hello", "options":{"kickoff":kickoff,"clientSubmissionId":op}} });
        handle.request(CoreRequest { ctx, ..request("turn/start", params, op) }).await.unwrap();
        eventually_on!(&[&handle.cell.stepped], || idle(&handle).then_some(())).await;
    }
    assert!(lock(&notes.typed).is_empty());
    turn(&handle, "again", "op-9").await;
    assert_eq!(*lock(&notes.typed), [handle.id.clone()]);
}

/// While a turn runs its cache is only ever refreshed. What is due after it is told once nobody works any more, by what a reader sees then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_host_hears_of_the_end_of_a_turn_when_the_conversation_is_idle() {
    let rig = Rig::new();
    rig.set_script(echo());
    let directory = Arc::new(SessionDirectory::new(rig.deps()));
    let handle = start_thread(&directory).await;
    let (seen, told) = tokio::sync::mpsc::unbounded_channel();
    let (weak, id) = (Arc::downgrade(&directory), handle.id.clone());
    *lock(&rig.compaction.settled) = Some(Arc::new(move || {
        if let Some(directory) = weak.upgrade() {
            use mixdog_services::bots::delivery::env::HomeThreads as _;
            let _ = seen.send(crate::session::home_threads::DirectoryHomeThreads::new(directory).turn_in_flight(id.as_str()));
        }
    }));
    turn(&handle, "hello", "op-1").await;
    eventually_on!(&[&handle.cell.stepped], || settled_idle(&handle).then_some(())).await;
    let mut told = told;
    let heard: Vec<bool> = std::iter::from_fn(|| told.try_recv().ok()).collect();
    assert_eq!(heard.last(), Some(&false), "{heard:?}");
}
