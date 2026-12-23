//! The session's ultracode switch: what turns it, what a client hears of it, and what a new task starts with.

use mixdog_core_api::DomainService as _;
use mixdog_core_config::config::ultracode::Ultracode;
use mixdog_store::agent_mode::ultracode_on;

use super::*;
use crate::session::thread_settings::SET_ULTRACODE;
use crate::session::thread_settings_rig;
use crate::session::thread_state::SessionThreads;

fn directory_with(rig: &Rig, settings: Value) -> Arc<SessionDirectory> {
    let mut parts = rig.deps_parts(rig.store.clone());
    parts.ultracode = Arc::new(move || Ultracode::read(&settings));
    Arc::new(SessionDirectory::new(Arc::new(parts)))
}

fn on(handle: &SessionHandle) -> bool {
    ultracode_on(&*handle.cell.header.load_full())
}

fn told(rig: &Rig, handle: &SessionHandle) -> Vec<Value> {
    let frames = rig.feeds.frames(handle.id.as_str());
    frames.into_iter().filter(|(_, method, _)| method == "thread/ultracode/updated").map(|(_, _, params)| params["value"].clone()).collect()
}

/// `ctx` says `prompt`, and its turn ends.
async fn say(handle: &SessionHandle, prompt: &str, op: &'static str, options: Value, ctx: CallContext) {
    let params = json!({ "threadId": handle.id, "opId": op, "input": { "prompt": prompt, "options": options } });
    handle.request(CoreRequest { ctx, ..request("turn/start", params, op) }).await.expect("turn/start");
    eventually_on!(&[&handle.cell.stepped], || idle(handle).then_some(())).await;
}

/// The word in a message a person typed is there for that message's own turn, and is told once. A runtime's kickoff, a sender inside
/// the core, and a session that cannot have ultracode do not turn it on, and no later message turns it off.
#[tokio::test(start_paused = true)]
async fn the_word_a_person_types_turns_it_on_for_that_very_turn() {
    let rig = Rig::new();
    let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
    let runs = seen.clone();
    rig.set_script(Arc::new(move |run| {
        lock(&runs).push(ultracode_on(&run.header));
        Box::pin(async { RunOutcome::Completed(Default::default()) })
    }));
    let directory = directory_with(&rig, Value::Null);
    let handle = start_thread(&directory).await;
    say(&handle, "ultracode", "op-1", json!({ "clientSubmissionId": "s", "kickoff": true }), connection()).await;
    say(&handle, "ultracode", "op-2", json!({}), CallContext::internal("test")).await;
    say(&handle, "a plain question", "op-3", json!({}), connection()).await;
    assert!(!on(&handle) && told(&rig, &handle).is_empty());
    say(&handle, "Ultracode, please", "op-4", json!({}), connection()).await;
    say(&handle, "and now without it", "op-5", json!({}), connection()).await;
    assert_eq!(*lock(&seen), [false, false, false, true, true]);
    assert_eq!(told(&rig, &handle), [json!(true)]);

    let worker = json!({ "threadId": handle.id, "set": { "owner": "agent", "ultracode": false }, "unset": [] });
    handle.request(CoreRequest { method: Method("thread/header/patch"), params: worker, op: None, ctx: CallContext::internal("test") }).await.expect("patched");
    say(&handle, "ultracode", "op-6", json!({}), connection()).await;
    assert_eq!(handle.cell.header.load()["ultracode"], json!(false));
}

/// A message that waits behind a running turn turns the switch at once, so its own turn has it.
#[tokio::test(start_paused = true)]
async fn a_queued_message_with_the_word_turns_it_on_and_the_setting_can_forbid_the_word() {
    for (word, expected) in [(true, true), (false, false)] {
        let (rig, gate) = (Rig::new(), Arc::new(tokio::sync::Semaphore::new(0)));
        let held = gate.clone();
        rig.set_script(Arc::new(move |_| {
            let held = held.clone();
            Box::pin(async move {
                held.acquire().await.expect("the gate stays open").forget();
                RunOutcome::Completed(Default::default())
            })
        }));
        let directory = directory_with(&rig, json!({ "word": word }));
        let handle = start_thread(&directory).await;
        turn(&handle, "first", "op-1").await;
        assert_eq!(turn(&handle, "울트라코드로 다시", "op-2").await["kind"], "queued");
        eventually_on!(&[&handle.cell.stepped], || (on(&handle) == expected).then_some(())).await;
        gate.add_permits(2);
        eventually_on!(&[&handle.cell.stepped], || idle(&handle).then_some(())).await;
        assert_eq!(on(&handle), expected);
    }
}

/// `thread/setUltracode` moves the header, the snapshot and the feed; a session that cannot have it refuses, and shows no switch.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_turns_it_on_and_off_and_a_sub_agents_session_refuses() {
    let rig = Rig::new();
    let directory = directory_with(&rig, Value::Null);
    let hosted = thread_settings_rig::hosted(&directory, Arc::new(SessionThreads::new(directory.clone())));
    let built = thread_settings_rig::build(directory.clone(), hosted.workspaces.clone(), hosted.worktrees.clone(), Vec::new(), "/tasks".into()).await;
    let handle = start_thread(&directory).await;
    let set = async |on: bool, op: u64| {
        let op = format!("0190f3c2-7a31-7c00-8000-{op:012}");
        let params = json!({ "threadId": handle.id, "opId": op, "on": on });
        built.settings.call(CoreRequest { op: Some(OpId::from(op.as_str())), ..request(SET_ULTRACODE, params, "unused") }).await
    };
    let shown = || handle.cell.view.load_full().state.ultracode;
    assert_eq!(shown(), Some(false));
    set(true, 1).await.expect("on");
    set(true, 2).await.expect("on already");
    assert_eq!((on(&handle), shown()), (true, Some(true)));
    set(false, 3).await.expect("off");
    assert_eq!((on(&handle), shown()), (false, Some(false)));
    assert_eq!(told(&rig, &handle), [json!(true), json!(false)]);

    let worker = json!({ "threadId": handle.id, "set": { "owner": "agent" }, "unset": [] });
    handle.request(CoreRequest { method: Method("thread/header/patch"), params: worker, op: None, ctx: CallContext::internal("test") }).await.expect("patched");
    let refused = set(true, 4).await.err().expect("refused");
    assert!(refused.to_string().contains("Only a coding session has ultracode."), "{refused}");
    set(false, 5).await.expect("off is no news to it");
}

/// The draft decides for its task, then the setting, which a task nobody's client asked for does not take.
#[tokio::test(start_paused = true)]
async fn a_new_task_starts_as_its_draft_or_the_setting_says() {
    let started = async |new_tasks: bool, draft: Value, session: Value, ctx: CallContext| {
        let rig = Rig::new();
        rig.set_script(echo());
        let directory = directory_with(&rig, json!({ "newTasks": new_tasks }));
        let first = draft.get("first").cloned();
        let draft = if first.is_some() { json!({}) } else { draft };
        let mut params = json!({ "opId": "op-start", "kind": "task", "projectPath": "/ws", "draft": draft, "session": session });
        if let Some(prompt) = first {
            params["initialInput"] = json!({ "prompt": prompt });
        }
        let Ok(Reply::Subscribe(subscribe)) = directory.request(CoreRequest { ctx, ..request("thread/start", params, "op-start") }).await else {
            panic!("thread/start subscribes");
        };
        on(&directory.handle(&ThreadId::from(subscribe.result["thread"]["id"].as_str().expect("id"))).expect("loaded"))
    };
    let person = connection;
    assert!(!started(false, json!({}), json!({}), person()).await);
    assert!(started(true, json!({}), json!({}), person()).await);
    assert!(started(false, json!({ "ultracode": true }), json!({}), person()).await);
    assert!(!started(true, json!({ "ultracode": false }), json!({}), person()).await);
    assert!(!started(true, json!({}), json!({}), CallContext::internal("session-tool")).await);
    assert!(!started(true, json!({ "ultracode": true }), json!({ "toolProfile": "headless" }), person()).await);
    assert!(started(false, json!({ "first": "ultracode: review it all" }), json!({}), person()).await, "the word in a task's first message");
    assert!(!started(false, json!({ "first": "ultracode: review it all" }), json!({}), CallContext::internal("schedule")).await);
}
