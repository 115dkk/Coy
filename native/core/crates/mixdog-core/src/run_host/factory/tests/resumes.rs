use super::effort::user_texts;
use super::*;
use mixdog_core_session::session::SessionHandle;
use mixdog_core_session::session::lifecycle_hooks::{LifecycleHooks, PromptVerdict};
use mixdog_store::schema::record::Header;

/// Hooks that add `words` to each start, and note what they are asked about.
#[derive(Default)]
struct Starts {
    words: Vec<&'static str>,
    calls: Mutex<Vec<String>>,
    /// The next start is asked about and not answered.
    held: AtomicBool,
    asked: tokio::sync::Notify,
}

#[async_trait]
impl LifecycleHooks for Starts {
    async fn session_start(&self, _: &ThreadId, _: &Header, source: &str) -> Vec<String> {
        lock(&self.calls).push(format!("start {source}"));
        self.asked.notify_one();
        if self.held.swap(false, Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        self.words.iter().map(|words| (*words).to_owned()).collect()
    }
    async fn prompt_submit(&self, _: &ThreadId, _: &Header, prompt: &Value) -> PromptVerdict {
        lock(&self.calls).push(format!("prompt {}", prompt.as_str().unwrap_or_default()));
        PromptVerdict::default()
    }
}

impl Starts {
    fn adding(words: &[&'static str]) -> Arc<Self> {
        Arc::new(Self { words: words.to_vec(), ..Self::default() })
    }

    fn starts(&self) -> usize {
        lock(&self.calls).iter().filter(|call| call.starts_with("start ")).count()
    }
}

/// A process of the core over `rig`'s store.
fn process(rig: &Rig, provider: &Arc<Scripted>, workspace: &std::path::Path, hooks: &Arc<Starts>) -> SessionDirectory {
    process_of(rig, Arc::new(parts(provider, workspace)), hooks)
}

fn parts(provider: &Arc<Scripted>, workspace: &std::path::Path) -> Parts {
    Parts { provider: provider.clone(), workspace: workspace.to_path_buf(), more: Vec::new(), settle: None, effort: None }
}

fn process_of(rig: &Rig, parts: Arc<dyn RunParts>, hooks: &Arc<Starts>) -> SessionDirectory {
    let mut deps = rig.deps_parts(rig.store.clone());
    deps.lifecycle = hooks.clone();
    deps.runs = Arc::new(RunHostFactory::new(
        mixdog_services::task_reports::runtime_state::RuntimeLiveness::new(),
        mixdog_tools::web::NativeSearchUsageSinks::new(),
        parts,
    ));
    SessionDirectory::new(Arc::new(deps))
}

async fn started(directory: &SessionDirectory) -> ThreadId {
    let reply = directory.request(request("thread/start", json!({ "opId": "op-start", "kind": "task", "projectPath": "/ws" }), "op-start")).await;
    let Reply::Subscribe(subscribe) = reply.expect("thread/start") else { panic!("thread/start subscribes") };
    ThreadId::from(subscribe.result["thread"]["id"].as_str().expect("thread id"))
}

async fn reopened(directory: &SessionDirectory, id: &ThreadId) -> Arc<SessionHandle> {
    let handle = directory.open_handle(id, &CallContext::internal("test")).await.expect("the thread reopens");
    eventually_on_awaiting(|| "the reopen".to_owned(), &[handle.stepped()], || handle.recovered().then_some(())).await;
    handle
}

/// The turn of `input` from its start to its end, however it ends.
async fn turn(rig: &Rig, handle: &SessionHandle, op: &str, input: Value) {
    let before = ended_runs(rig, handle.id());
    handle.request(request("turn/start", json!({ "threadId": handle.id(), "opId": op, "input": input }), op)).await.expect("turn/start");
    let ended = || (ended_runs(rig, handle.id()) > before && !handle.turn_busy()).then_some(());
    eventually_on_awaiting(|| format!("the end of {op}"), &[handle.stepped()], ended).await;
}

fn times(request: &ModelRequest, words: &str) -> usize {
    user_texts(request).iter().map(|text| text.matches(words).count()).sum()
}

/// A conversation that an earlier process began: to open it asks no hook, its next prompt does, and the model reads what the hooks add that it
/// has not read before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_earlier_conversation_that_goes_on_starts_with_its_first_prompt() {
    let (rig, workspace) = (Rig::new(), tempfile::tempdir().unwrap());
    let hooks = Starts::adding(&["main is current"]);
    let directory = process(&rig, &scripted(&["one"]), workspace.path(), &hooks);
    let id = started(&directory).await;
    turn(&rig, &directory.handle(&id).expect("loaded"), "op-1", json!({ "prompt": "go" })).await;
    assert_eq!(*lock(&hooks.calls), ["start startup", "prompt go"]);
    drop(directory);

    let hooks = Starts::adding(&["main is current", "release is behind"]);
    let provider = scripted(&["two", "three"]);
    let directory = process(&rig, &provider, workspace.path(), &hooks);
    let handle = reopened(&directory, &id).await;
    assert!(lock(&hooks.calls).is_empty(), "nothing goes on yet");
    turn(&rig, &handle, "op-2", json!({ "prompt": "again" })).await;
    turn(&rig, &handle, "op-3", json!({ "prompt": "third" })).await;
    assert_eq!(*lock(&hooks.calls), ["start resume", "prompt again", "prompt third"]);
    let requests = lock(&provider.requests).clone();
    assert_eq!(times(&requests[0], "# Additional context\nrelease is behind\n\n# Task\nagain"), 1, "{:?}", user_texts(&requests[0]));
    assert_eq!(times(&requests[0], "main is current"), 1, "said at the startup already");
    assert_eq!(times(&requests[1], "release is behind"), 1, "it stays in the conversation");
}

/// A turn that leaves nothing in the conversation leaves the start to the next one: a turn stopped while the hooks are at it, and one
/// that fails and gives its prompt back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_is_owed_until_a_turn_keeps_what_the_hooks_added() {
    let (rig, workspace) = (Rig::new(), tempfile::tempdir().unwrap());
    let directory = process(&rig, &scripted(&["one"]), workspace.path(), &Arc::default());
    let id = started(&directory).await;
    turn(&rig, &directory.handle(&id).expect("loaded"), "op-1", json!({ "prompt": "go" })).await;
    drop(directory);

    let hooks = Starts::adding(&["release is behind"]);
    let provider = scripted(&["two", "three"]);
    let directory = process(&rig, &provider, workspace.path(), &hooks);
    let handle = reopened(&directory, &id).await;
    hooks.held.store(true, Ordering::SeqCst);
    handle.request(request("turn/start", json!({ "threadId": id, "opId": "op-2", "input": { "prompt": "again" } }), "op-2")).await.expect("turn/start");
    mixdog_core_session::session::testing::awaiting(|| "the hooks to be asked".to_owned(), hooks.asked.notified()).await;
    let ctx = CallContext::connection(ConnectionId(1), mixdog_protocol::Origin::Local, mixdog_rt::CancellationToken::new());
    handle.stop(mixdog_core_api::thread::Stop { turn: None, restore_prompt: None, submission_id: None, ctx }).await.expect("stop");
    eventually_on_awaiting(|| "the stopped turn's end".to_owned(), &[handle.stepped()], || (!handle.turn_busy()).then_some(())).await;
    assert!(lock(&provider.requests).is_empty());

    provider.fail_first.store(true, Ordering::SeqCst);
    turn(&rig, &handle, "op-3", json!({ "prompt": "again" })).await;
    assert!(lock(&provider.requests).is_empty(), "the provider refused it");
    turn(&rig, &handle, "op-4", json!({ "prompt": "again", "options": { "retryFailedTurn": true } })).await;
    assert_eq!(hooks.starts(), 3, "{:?}", lock(&hooks.calls));
    assert_eq!(times(&lock(&provider.requests)[0], "release is behind"), 1);
    turn(&rig, &handle, "op-5", json!({ "prompt": "third" })).await;
    assert_eq!(hooks.starts(), 3, "the answered turn kept it");
}

/// A conversation that is compacted in the turn it goes on with has started all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_within_the_first_turn_does_not_start_the_conversation_twice() {
    let (rig, workspace) = (Rig::new(), tempfile::tempdir().unwrap());
    let directory = process(&rig, &scripted(&["one"]), workspace.path(), &Arc::default());
    let id = started(&directory).await;
    turn(&rig, &directory.handle(&id).expect("loaded"), "op-1", json!({ "prompt": "go" })).await;
    drop(directory);

    let hooks = Starts::adding(&["release is behind"]);
    let provider = scripted(&["two", "three"]);
    let compacting = Compacting {
        inner: parts(&provider, workspace.path()),
        compactor: Arc::new(CompactsOnce::default()),
        settings: mixdog_agent::boundary::CompactSettings { auto: true, context_window: Some(1_000), token_calibration: 1.0, ..Default::default() },
    };
    let directory = process_of(&rig, Arc::new(compacting), &hooks);
    let handle = reopened(&directory, &id).await;
    turn(&rig, &handle, "op-2", json!({ "prompt": "again" })).await;
    turn(&rig, &handle, "op-3", json!({ "prompt": "third" })).await;
    let requests = lock(&provider.requests).clone();
    assert_eq!((times(&requests[0], "[summary]"), times(&requests[0], "release is behind")), (1, 1), "{:?}", user_texts(&requests[0]));
    assert_eq!(hooks.starts(), 1);
}

/// A turn that leaves nothing behind where it wrote the whole conversation anew, for thinking that an earlier prompt had signed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_stays_owed_past_a_failed_turn_that_rebound_the_conversation() {
    let (rig, workspace) = (Rig::new(), tempfile::tempdir().unwrap());
    let mut thought = vec![StreamEvent::ThinkingBlocks(json!([{ "type": "thinking", "thinking": "hm", "signature": "signed" }]))];
    thought.extend(answer_events("one"));
    let directory = process(&rig, &scripted_rounds(vec![thought]), workspace.path(), &Arc::default());
    let id = started(&directory).await;
    let handle = directory.handle(&id).expect("loaded");
    turn(&rig, &handle, "op-1", json!({ "prompt": "go" })).await;
    let owed = json!({ "threadId": id, "set": { "thinkingRebindPending": true }, "unset": [] });
    handle
        .request(CoreRequest { method: Method("thread/header/patch"), params: owed, op: None, ctx: CallContext::internal("test") })
        .await
        .expect("the owed rebind");
    drop(handle);
    drop(directory);

    let hooks = Starts::adding(&["release is behind"]);
    let provider = scripted(&["two"]);
    provider.fail_first.store(true, Ordering::SeqCst);
    let directory = process(&rig, &provider, workspace.path(), &hooks);
    let handle = reopened(&directory, &id).await;
    turn(&rig, &handle, "op-2", json!({ "prompt": "again" })).await;
    assert!(handle.live_header().header().get("thinkingRebindPending").is_none(), "the conversation was rebound");
    turn(&rig, &handle, "op-3", json!({ "prompt": "again", "options": { "retryFailedTurn": true } })).await;
    assert_eq!(hooks.starts(), 2);
    let sent = lock(&provider.requests)[0].clone();
    assert_eq!((times(&sent, "release is behind"), times(&sent, "again")), (1, 1), "{:?}", user_texts(&sent));
    assert!(!format!("{:?}", sent.messages).contains("signed"));
}

/// A failed message that is sent again as it is, in a process that did not see it fail, still brings what the hooks add.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_message_sent_again_after_a_restart_carries_the_start() {
    let (rig, workspace) = (Rig::new(), tempfile::tempdir().unwrap());
    let provider = scripted(&[]);
    provider.fail_first.store(true, Ordering::SeqCst);
    let directory = process(&rig, &provider, workspace.path(), &Arc::default());
    let id = started(&directory).await;
    let handle = directory.handle(&id).expect("loaded");
    turn(&rig, &handle, "op-1", json!({ "prompt": "go" })).await;
    let sent = handle.model_messages(None).await.expect("the messages").pop().expect("the failed message")["meta"]["transcript"].clone();
    drop(handle);
    drop(directory);

    let hooks = Starts::adding(&["release is behind"]);
    let provider = scripted(&["one"]);
    let directory = process(&rig, &provider, workspace.path(), &hooks);
    let handle = reopened(&directory, &id).await;
    let retry = json!({ "retryFailedTurn": true, "retryTurnId": sent["messageId"], "retryAttemptId": sent["completion"]["attemptId"] });
    turn(&rig, &handle, "op-2", json!({ "prompt": "go", "options": retry })).await;
    let requests = lock(&provider.requests).clone();
    assert_eq!(times(&requests[0], "# Additional context\nrelease is behind\n\n# Task\ngo"), 1, "{:?}", user_texts(&requests[0]));
}
