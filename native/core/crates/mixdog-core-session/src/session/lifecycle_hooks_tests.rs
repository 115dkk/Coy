use std::sync::Arc;
use std::sync::Mutex;

use async_trait::async_trait;
use mixdog_core_api::ThreadHandle;
use mixdog_core_api::ids::ThreadId;
use mixdog_store::schema::blob::Slot;
use mixdog_store::schema::record::Header;
use mixdog_store::schema::record::Record;
use serde_json::Value;
use serde_json::json;

use super::SessionDirectory;
use super::lifecycle_hooks::LifecycleHooks;
use super::seams::RunOutcome;
use super::testing::Rig;
use super::testing::lock;
use super::tests::echo;
use super::tests::idle;
use super::tests::start_thread;
use super::tests::turn;
use crate::eventually_on;

/// The hooks fired, in order: `<event>:<thread>:<cwd>[:<detail>]`. `SessionStart` answers `context`.
#[derive(Default)]
struct Fired {
    calls: Mutex<Vec<String>>,
    context: Vec<String>,
    called: tokio::sync::Notify,
    /// A start that is no `startup` waits for it.
    slow: Option<Arc<tokio::sync::Notify>>,
}

impl Fired {
    fn note(&self, event: &str, thread: &ThreadId, header: &Header, detail: &str) {
        let cwd = header.get("cwd").and_then(Value::as_str).unwrap_or_default();
        lock(&self.calls).push(format!("{event}:{}:{cwd}{}{detail}", thread.as_str(), if detail.is_empty() { "" } else { ":" }));
        self.called.notify_waiters();
    }

    /// The calls of `event`, without the thread id.
    fn of(&self, event: &str, thread: &ThreadId) -> Vec<String> {
        let lead = format!("{event}:{}:", thread.as_str());
        lock(&self.calls).iter().filter_map(|call| call.strip_prefix(&lead).map(str::to_owned)).collect()
    }
}

#[async_trait]
impl LifecycleHooks for Fired {
    async fn session_start(&self, thread: &ThreadId, header: &Header, source: &str) -> Vec<String> {
        let startup = source == "startup";
        self.note("SessionStart", thread, header, if startup { "" } else { source });
        if let Some(slow) = self.slow.as_ref().filter(|_| !startup) {
            slow.notified().await;
        }
        self.context.clone()
    }
    async fn stop_failure(&self, thread: &ThreadId, header: &Header, error_type: &str) {
        self.note("StopFailure", thread, header, error_type);
    }
    async fn session_end(&self, thread: &ThreadId, header: &Header, reason: &str) {
        self.note("SessionEnd", thread, header, reason);
    }
    async fn cwd_changed(&self, thread: &ThreadId, header: &Header) {
        self.note("CwdChanged", thread, header, "");
    }
}

fn sessions(rig: &Rig, fired: &Arc<Fired>) -> SessionDirectory {
    let mut deps = rig.deps_parts(rig.store.clone());
    deps.lifecycle = fired.clone();
    SessionDirectory::new(Arc::new(deps))
}

/// The stored message rows of `id`: each body and whether it is displayed.
fn rows(rig: &Rig, id: &ThreadId) -> Vec<(Value, bool)> {
    rig.store
        .records(id)
        .into_iter()
        .filter_map(|(_, record)| match record {
            Record::Item(item) => match item.body {
                Slot::Inline(body) => Some((body, item.visible)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// `dispatchSessionStart`: a `thread/start` fires `SessionStart` once, for the created session in
/// its folder, and the context its handlers add is in the conversation before the first prompt, as
/// a reminder and its ack that are never displayed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_started_thread_fires_session_start_and_keeps_its_context_ahead_of_the_first_turn() {
    let rig = Rig::new();
    rig.set_script(echo());
    let fired = Arc::new(Fired { context: vec!["use the staging database".to_owned(), "be brief".to_owned()], ..Fired::default() });
    let directory = sessions(&rig, &fired);
    let handle = start_thread(&directory).await;
    assert_eq!(fired.of("SessionStart", &handle.id), ["/ws"]);
    let stored = rows(&rig, &handle.id);
    assert_eq!(
        stored,
        [
            (
                json!({ "role": "user", "content": "<system-reminder>\n# SessionStart Hook Context\nuse the staging database\n\nbe brief\n</system-reminder>" }),
                false
            ),
            (json!({ "role": "assistant", "content": mixdog_protocol::message_class::CONTEXT_ACK, "meta": { "source": "context-ack" } }), false),
        ]
    );
    turn(&handle, "hello", "op-1").await;
    eventually_on!(&[&handle.cell.stepped], || (idle(&handle) && rows(&rig, &handle.id).len() == 4).then_some(())).await;
    assert_eq!(rows(&rig, &handle.id)[..2], stored[..], "the context stays ahead of the first prompt");
    assert_eq!(fired.of("SessionStart", &handle.id).len(), 1, "a turn starts no session");
}

/// A cleared context begins as a new conversation does: the hooks learn of an end and of a start, and what they add is there before the
/// next prompt, also one that is sent while they are at it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cleared_context_begins_with_what_the_hooks_add() {
    let rig = Rig::new();
    rig.set_script(echo());
    let slow = Arc::new(tokio::sync::Notify::new());
    let fired = Arc::new(Fired { context: vec!["use the staging database".to_owned()], slow: Some(slow.clone()), ..Fired::default() });
    let directory = sessions(&rig, &fired);
    let handle = start_thread(&directory).await;
    let start = directory.model_context(&handle.id).read().await.expect("the context at the start");
    let clear = |op: &'static str| {
        let handle = handle.clone();
        async move {
            let req = super::tests::request("thread/contextClear", json!({ "threadId": handle.id, "opId": op }), op);
            let mixdog_core_api::Reply::Value(answer) = handle.request(req).await.expect("clear") else { panic!("a value") };
            answer["cleared"] == true
        }
    };
    assert!(!clear("nothing").await, "nobody has said anything yet");
    assert_eq!(fired.of("SessionStart", &handle.id), ["/ws"], "and the hooks learn of nothing");
    turn(&handle, "yesterday", "op-1").await;
    eventually_on!(&[&handle.cell.stepped], || super::tests::settled_idle(&handle).then_some(())).await;
    let clearing = tokio::spawn(clear("clear"));
    eventually_on!(&[&fired.called], || (fired.of("SessionStart", &handle.id).len() == 2).then_some(())).await;
    turn(&handle, "today", "op-2").await;
    slow.notify_one();
    assert!(clearing.await.expect("the clear"), "a message that comes meanwhile does not stop it");
    eventually_on!(&[&handle.cell.stepped], || (super::tests::settled_idle(&handle) && handle.cell.queue.load().is_empty()).then_some(())).await;
    assert_eq!(fired.of("SessionEnd", &handle.id), ["/ws:clear"]);
    assert_eq!(fired.of("SessionStart", &handle.id), ["/ws", "/ws:clear"]);
    let context = directory.model_context(&handle.id).read().await.expect("the new context");
    let bodies = |rows: &[(mixdog_core_api::ids::ItemId, Value)]| rows.iter().map(|(_, row)| row.clone()).collect::<Vec<_>>();
    assert_eq!(bodies(&context[..2]), bodies(&start), "as in a new conversation");
    assert_eq!(context[2].1["content"], "today", "the message is in the new context");
    assert_eq!(context.len(), 4);
}

#[test]
fn what_goes_on_has_a_history_and_is_no_agents() {
    let header = |value: Value| value.as_object().cloned().expect("a header");
    let agent = json!({ "owner": "agent", "inheritedFromSessionId": "sess_source" });
    for (loaded, value, goes_on) in [
        (false, json!({ "owner": "cli" }), false),
        (true, json!({ "owner": "cli" }), true),
        (false, json!({ "owner": "cli", "inheritedFromSessionId": "sess_source" }), true),
        (false, json!({ "owner": "cli", "importOrigin": { "key": "claude:f1" } }), true),
        (false, agent.clone(), false),
        (true, agent, false),
    ] {
        assert_eq!(super::lifecycle_hooks::goes_on(loaded, &header(value.clone())), goes_on, "loaded: {loaded}, {value}");
    }
}

/// The turns of a stored conversation are told that it goes on until one of them has carried what the hooks added, or a person clears it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_loaded_conversation_goes_on_until_a_turn_carried_it_or_a_clear() {
    let rig = Rig::new();
    let (told, carries) = (Arc::new(Mutex::new(Vec::new())), Arc::new(std::sync::atomic::AtomicBool::new(false)));
    rig.set_script({
        let (told, carries) = (told.clone(), carries.clone());
        Arc::new(move |run| {
            lock(&told).push(run.resumes);
            run.notice.carry(super::prompt_notice::Revisions { start: carries.load(std::sync::atomic::Ordering::SeqCst), ..Default::default() });
            echo()(run)
        })
    });
    let fired = Arc::new(Fired::default());
    let first = sessions(&rig, &fired);
    let id = start_thread(&first).await.id.clone();
    let say = async |handle: &super::SessionHandle, op: &str| {
        turn(handle, op, op).await;
        eventually_on!(&[&handle.cell.stepped], || super::tests::settled_idle(handle).then_some(())).await;
    };
    say(&first.handle(&id).expect("loaded"), "op-1").await;
    first.shutdown().await;

    let second = sessions(&rig, &fired);
    let handle = second.open_handle(&id, &mixdog_core_api::CallContext::internal("test")).await.expect("reopened");
    say(&handle, "op-2").await;
    carries.store(true, std::sync::atomic::Ordering::SeqCst);
    say(&handle, "op-3").await;
    say(&handle, "op-4").await;
    second.shutdown().await;
    assert_eq!(*lock(&told), [false, true, true, false]);

    let third = sessions(&rig, &fired);
    let handle = third.open_handle(&id, &mixdog_core_api::CallContext::internal("test")).await.expect("reopened");
    eventually_on!(&[&handle.cell.stepped], || super::tests::settled_idle(&handle).then_some(())).await;
    handle.request(super::tests::request("thread/contextClear", json!({ "threadId": id, "opId": "clear" }), "clear")).await.expect("clear");
    say(&handle, "op-5").await;
    assert_eq!(fired.of("SessionStart", &id), ["/ws", "/ws:clear"]);
    assert_eq!(lock(&told).last(), Some(&false), "the clear was the start");
}

/// `reportTurnError`: a failed turn fires `StopFailure` with its message's class, a stopped one
/// with `unknown`; a completed turn fires none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_that_does_not_complete_fires_stop_failure_with_its_class() {
    let rig = Rig::new();
    rig.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            let text = match &run.input.prompt {
                mixdog_protocol::PromptContent::Text(text) => text.clone(),
                mixdog_protocol::PromptContent::Parts(_) => String::new(),
            };
            match text.as_str() {
                "fine" => RunOutcome::Completed(Default::default()),
                "stop" => RunOutcome::Interrupted,
                message => RunOutcome::Failed(mixdog_protocol::TurnError { message: message.to_owned(), data: json!({}), provider_error: None }),
            }
        })
    }));
    let fired = Arc::new(Fired::default());
    let directory = sessions(&rig, &fired);
    let handle = start_thread(&directory).await;
    for (n, prompt) in ["fine", "HTTP 429 Too Many Requests", "stop", "the model context is unreadable"].into_iter().enumerate() {
        turn(&handle, prompt, &format!("op-{n}")).await;
        eventually_on!(&[&handle.cell.stepped], || idle(&handle).then_some(())).await;
    }
    eventually_on!(&[&fired.called], || (fired.of("StopFailure", &handle.id).len() == 3).then_some(())).await;
    assert_eq!(fired.of("StopFailure", &handle.id), ["/ws:rate_limit", "/ws:unknown", "/ws:unknown"]);
}

/// `dispatchSessionEnd`: an unloading runtime ends its session with `other`, before its memory
/// ingest; the core's shutdown ends every loaded one with `exit`.
#[tokio::test(start_paused = true)]
async fn a_closing_runtime_fires_session_end_with_nodes_reason() {
    let rig = Rig::new();
    rig.set_script(echo());
    let fired = Arc::new(Fired::default());
    let directory = sessions(&rig, &fired);
    let unloaded = start_thread(&directory).await;
    turn(&unloaded, "hello", "op-1").await;
    eventually_on!(&[&unloaded.cell.stepped], || idle(&unloaded).then_some(())).await;
    assert!(unloaded.cell.subscribing());
    unloaded.cell.subscribed(true);
    assert!(fired.of("SessionEnd", &unloaded.id).is_empty(), "a loaded session has not ended");
    super::tests::left_idle(&unloaded).await;
    eventually_on!(&[&*rig.closes.ended], || (lock(&rig.closes.seen).len() == 1).then_some(())).await;
    assert_eq!(fired.of("SessionEnd", &unloaded.id), ["/ws:other"], "fired before the ingest ended");

    let rig = Rig::new();
    rig.set_script(echo());
    let fired = Arc::new(Fired::default());
    let directory = sessions(&rig, &fired);
    let live = start_thread(&directory).await;
    turn(&live, "hello", "op-1").await;
    eventually_on!(&[&live.cell.stepped], || idle(&live).then_some(())).await;
    directory.shutdown().await;
    assert_eq!(fired.of("SessionEnd", &live.id), ["/ws:exit"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_goal_set_during_the_clear_hooks_belongs_to_the_new_context() {
    use mixdog_core_goal::goal::hooks::GoalViewHooks;
    let rig = Rig::new();
    rig.set_script(echo());
    let slow = Arc::new(tokio::sync::Notify::new());
    let fired = Arc::new(Fired { slow: Some(slow.clone()), ..Fired::default() });
    let directory = sessions(&rig, &fired);
    let handle = start_thread(&directory).await;
    turn(&handle, "yesterday", "first").await;
    eventually_on!(&[&handle.cell.stepped], || super::tests::settled_idle(&handle).then_some(())).await;
    let clearing = {
        let handle = handle.clone();
        tokio::spawn(async move {
            handle.request(super::tests::request("thread/contextClear", json!({"threadId":handle.id,"opId":"clear"}), "clear")).await.unwrap();
        })
    };
    eventually_on!(&[&fired.called], || (fired.of("SessionStart", &handle.id).len() == 2).then_some(())).await;
    let set = json!({"threadId":handle.id,"opId":"set","goal":"new objective"});
    handle.request(super::tests::request("thread/goal/set", set, "set")).await.unwrap();
    rig.goals.goal_control(&handle.id, json!({"action":"pause"})).await.unwrap();
    slow.notify_one();
    clearing.await.unwrap();
    let goal = rig.goals.stored_goal(&handle.id).await.unwrap().expect("new goal");
    assert_eq!(goal["objective"], "new objective");
    eventually_on!(&[&handle.cell.stepped], || { (handle.cell.view.load().state.goal.as_ref()?.get("id")? == &goal["id"]).then_some(()) }).await;
}
