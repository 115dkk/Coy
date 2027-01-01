//! The head's edit of its own context (`context_edit`): what the model is sent changes, what the person sees and what is stored
//! does not, and it comes back whole.

use super::super::context_edit::{ContextChange, ROW, parts};
use super::*;
use mixdog_protocol::ContextEditState;

const RESULT: &str = "forty-eight kilobytes of output";

fn call() -> Value {
    json!({ "role": "assistant", "content": "I run it.", "toolCalls": [{ "id": "c1", "name": "shell", "arguments": { "command": "cargo test" } }] })
}

/// A turn that calls a tool and answers.
fn works() -> Script {
    Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            run.port.commit_item(visible_row("a1", "assistant", call())).await.expect("call");
            run.port.commit_item(visible_row("t1", "tool", json!({ "role": "tool", "toolCallId": "c1", "content": RESULT }))).await.expect("result");
            run.port.commit_item(visible_row("a2", "assistant", json!({ "role": "assistant", "content": "It passes." }))).await.expect("answer");
            RunOutcome::Completed(Default::default())
        })
    })
}

fn row(state: &str) -> Value {
    let entry = json!({ "id": "t1", "kind": "result", "title": "shell \"cargo test\"", "tokens": 12_000, "note": "all green" });
    json!({ "kind": ROW, "id": "edit-1", "state": state, "tokensBefore": 40_000, "tokensAfter": 28_000, "entries": [entry] })
}

/// A turn whose head takes the result and the call's input out before it answers.
fn tidies() -> Script {
    Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            let moves = run.port.context_moves().await.expect("its count");
            let mut replacement = run.context.read().await.expect("the context");
            // Who reads the turn's whole conversation back has the message it answers too.
            let whole = run.context.with_input().read().await.expect("the context");
            assert_eq!((whole.len(), &whole.last().expect("the message").0), (replacement.len() + 1, &run.input_item));
            for (iid, row) in &mut replacement {
                let part = match iid.as_str() {
                    "t1" => parts::Part::Result,
                    "a1" => parts::Part::Input("c1".into()),
                    _ => continue,
                };
                parts::take_out(row, iid.as_str(), &part, "[taken out by you]", "edit-1");
            }
            replacement.push((run.input_item.clone(), run.input_body.clone()));
            let deciding = ThreadItem::ContextEdit {
                id: ItemId::from("edit-1"),
                tokens_before: 40_000,
                tokens_after: 40_000,
                entries: Vec::new(),
                state: ContextEditState::Running,
                meta: Default::default(),
            };
            run.port.item_started(deciding).await.expect("shown");
            run.port.context_changed(ContextChange { replacement, row: row("done"), first: true, reading: None }, moves).await.expect("edited");
            run.port.commit_item(visible_row("a3", "assistant", json!({ "role": "assistant", "content": "Go on." }))).await.expect("answer");
            RunOutcome::Completed(Default::default())
        })
    })
}

struct Edited {
    rig: Rig,
    store: Arc<dyn super::super::ThreadStore>,
    directory: SessionDirectory,
    handle: Arc<SessionHandle>,
    /// The call's row as the person saw it before the edit.
    before: String,
    _data: tempfile::TempDir,
}

/// A conversation of two turns, edited at the start of the second.
async fn edited() -> Edited {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    let directory = SessionDirectory::new(rig.deps_on(store.clone()));
    let handle = start_thread(&directory).await;
    let mut before = String::new();
    for (prompt, op, script) in [("test it", "op-1", works()), ("and now", "op-2", tidies())] {
        rig.set_script(script);
        turn(&handle, prompt, op).await;
        eventually_on!(&[&handle.cell.stepped], || settled_idle(&handle).then_some(())).await;
        if op == "op-1" {
            before = tool_text(&directory, &handle.id).await;
        }
    }
    assert!(before.contains(RESULT) && before.contains("cargo test"), "{before}");
    Edited { rig, store, directory, handle, before, _data: data }
}

async fn context(directory: &SessionDirectory, id: &ThreadId) -> Vec<(String, Value)> {
    directory.model_context(id).read().await.expect("the context").into_iter().map(|(iid, row)| (iid.as_str().to_owned(), row)).collect()
}

fn row_in(context: &[(String, Value)], iid: &str) -> Value {
    context.iter().find(|(id, _)| id == iid).map(|(_, row)| row.clone()).unwrap_or_else(|| panic!("{iid} is in the context"))
}

fn shown_edit(handle: &SessionHandle) -> Option<ThreadItem> {
    let view = handle.cell.view.load_full();
    let mut edits = view.items.iter().filter(|item| matches!(item.as_ref(), ThreadItem::ContextEdit { .. }));
    let shown = edits.next().map(|item| item.as_ref().clone());
    assert!(edits.next().is_none(), "one row, whatever became of it");
    shown
}

/// The call and its result as the transcript has them: the row clients show, and what is stored of it.
async fn tool_text(directory: &SessionDirectory, id: &ThreadId) -> String {
    let shown = directory.history_items(id).await.expect("the transcript");
    let shown = shown.iter().find(|item| matches!(item, ThreadItem::ToolCall { .. })).map(|item| json!(item));
    let stored = directory.history_records(id).await.expect("the history");
    let stored = stored.iter().find(|record| record.role.as_ref().is_some_and(|role| role.as_str() == "tool")).map(|record| json!(record.body));
    json!([shown, stored]).to_string()
}

#[tokio::test(start_paused = true)]
async fn an_edit_uses_the_full_gauge_not_the_header_only_reading_or_the_pressure_estimate() {
    struct Gauge;
    #[async_trait::async_trait]
    impl super::super::thread_context::ContextStatusHost for Gauge {
        async fn context_status(&self, _: Option<ThreadId>, _: Option<Value>) -> Result<Value, CoreError> {
            Ok(json!({"usedTokens": 33_171, "currentEstimatedTokens": 51_635, "measurement": {"source": "pending"}}))
        }
        async fn header_status(&self, _: ThreadId) -> Result<Value, CoreError> {
            Ok(json!({"usedTokens": 900, "measurement": {"source": "pending"}}))
        }
    }
    let rig = Rig::new();
    let mut deps = rig.deps_parts(rig.store.clone());
    deps.context_status = Arc::new(Gauge);
    let directory = SessionDirectory::new(Arc::new(deps));
    let session = start_thread(&directory).await;
    rig.set_script(works());
    turn(&session, "test it", "start").await;
    eventually_on!(&[&session.cell.stepped], || settled_idle(&session).then_some(())).await;
    let estimate = |handle: &SessionHandle| json!(handle.cell.view.load_full().state.context)["contextEstimate"].clone();
    assert_eq!(estimate(&session), Value::Null);
    rig.set_script(tidies());
    turn(&session, "and now", "next").await;
    eventually_on!(&[&session.cell.stepped], || (settled_idle(&session) && estimate(&session) == json!({"tokens": 33_171})).then_some(())).await;
    // A restart that has no gauge yet still publishes what the full one read.
    let reopened = SessionDirectory::new(rig.deps());
    let again = reopened.open_handle(&session.id, &CallContext::internal("test")).await.expect("open");
    assert_eq!(estimate(&again), json!({"tokens": 33_171}));
}

/// The line counts the conversation by its letters until it can say what the gauge says.
#[test]
fn the_line_takes_the_gauges_figures_where_they_tell_of_a_smaller_context() {
    let sizes = |row: &Value| (row["tokensBefore"].as_u64(), row["tokensAfter"].as_u64(), row["entries"][0]["tokens"].as_u64());
    for (before, after, shown) in [
        (64_000, 21_000, (Some(64_000), Some(21_000), Some(43_000))),
        // A count of the provider beside an estimate that is larger, and a context that has become no smaller.
        (30_000, 35_000, (Some(40_000), Some(28_000), Some(12_000))),
        (30_000, 30_000, (Some(40_000), Some(28_000), Some(12_000))),
    ] {
        let mut row = row("done");
        super::super::context_edit::restate(&mut row, before, after);
        assert_eq!(sizes(&row), shown, "{before} {after}");
    }
}

fn words(error: CoreError) -> String {
    let CoreError::DomainError { message, .. } = error else { panic!("a plain error: {error:?}") };
    message.expect("a message").to_string()
}

async fn undo(handle: &SessionHandle, directory: &SessionDirectory) -> Result<Value, String> {
    directory.undo_context_edit(&handle.id, &ItemId::from("edit-1")).await.map(|answer| json!(answer)).map_err(words)
}

/// The model reads the lines that stand in, the person still reads everything and one row more, and the figures and the cache
/// book measured on the old context are gone; a process that starts later has the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edit_changes_what_the_model_is_sent_and_nothing_the_person_has() {
    let world = edited().await;
    let id = world.handle.id.clone();
    for (when, directory) in [("live", &world.directory), ("after a restart", &SessionDirectory::new(world.rig.deps_on(world.store.clone())))] {
        let handle = directory.open_handle(&id, &CallContext::internal("test")).await.expect("open");
        let rows = context(directory, &id).await;
        let order: Vec<&str> = rows.iter().map(|(iid, _)| iid.as_str()).collect();
        assert_eq!(
            (order.len(), &order[1..4], order[5]),
            (6, &["a1", "t1", "a2"][..], "a3"),
            "{when}: every row is where it was, the new message before its answer"
        );
        assert_eq!(row_in(&rows, "t1")["content"], "[taken out by you]", "{when}");
        assert_eq!(row_in(&rows, "t1")["toolCallId"], "c1", "{when}: the result still answers its call");
        assert_eq!(row_in(&rows, "a1")["toolCalls"][0]["arguments"], json!({ "archived": "[taken out by you]" }), "{when}");
        assert_eq!(tool_text(directory, &id).await, world.before, "{when}: the transcript shows what it showed");
        let Some(ThreadItem::ContextEdit { tokens_before, tokens_after, entries, state, .. }) = shown_edit(&handle) else { panic!("{when}: no row") };
        assert_eq!((tokens_before, tokens_after, state, entries.len()), (40_000, 28_000, ContextEditState::Done, 1), "{when}");
        assert_eq!(entries[0].note.as_deref(), Some("all green"));
        assert_eq!(json!(handle.cell.view.load_full().state.context)["contextEstimate"], json!({"tokens": 28_000}), "{when}");
        let archived = handle.cell.view.load_full().items.iter().filter(|item| super::super::view::meta(item).ext.contains_key("archived")).count();
        assert_eq!(archived, 0, "{when}: nothing left the conversation");
        assert_eq!(directory.original_part(&id, "t1").await.expect("read"), Some(RESULT.to_owned()), "{when}");
        assert_eq!(directory.original_part(&id, "a1/input/c1").await.expect("read"), Some(json!({ "command": "cargo test" }).to_string()), "{when}");
        assert_eq!(directory.original_part(&id, "nothing").await.expect("read"), None);
    }
    let header = world.handle.header_snapshot();
    assert_eq!(header.get("thinkingRebindPending"), Some(&json!(true)));
    assert_eq!(header["cacheTailBook"]["generation"], 1);
    assert!(world.rig.compaction.calls.lock().unwrap().iter().all(|call| !call.starts_with("compact")), "it is no compaction");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn undoing_an_edit_puts_everything_back() {
    let world = edited().await;
    let (id, directory) = (world.handle.id.clone(), &world.directory);
    assert_eq!(undo(&world.handle, directory).await, Ok(json!({ "undone": true, "restored": 2 })));
    let rows = context(directory, &id).await;
    assert_eq!((row_in(&rows, "t1")["content"].clone(), row_in(&rows, "a1")), (json!(RESULT), call()), "the rows are the ones before the edit");
    eventually_on!(&[&world.handle.cell.stepped], || {
        matches!(shown_edit(&world.handle), Some(ThreadItem::ContextEdit { state: ContextEditState::Undone, .. })).then_some(())
    })
    .await;
    assert_eq!(undo(&world.handle, directory).await, Ok(json!({ "undone": true, "restored": 0 })), "asked twice, it is undone");
    let reopened = SessionDirectory::new(world.rig.deps_on(world.store.clone()));
    let handle = reopened.open_handle(&id, &CallContext::internal("test")).await.expect("open");
    assert!(matches!(shown_edit(&handle), Some(ThreadItem::ContextEdit { state: ContextEditState::Undone, .. })));
    assert_eq!(row_in(&context(&reopened, &id).await, "t1")["content"], RESULT);
    let unknown = directory.undo_context_edit(&id, &ItemId::from("a2")).await.expect_err("an answer is no edit");
    assert!(words(unknown).contains("has no edit a2"));
}

/// A copy of the conversation is the whole one: its history is made of what it is given, and nothing may be lost to it. Going
/// back before the edit brings the whole context with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_and_a_rewind_have_the_whole_conversation() {
    let world = edited().await;
    let (id, directory) = (world.handle.id.clone(), &world.directory);
    let Reply::Value(heir) = world.handle.request(request("thread/fork", json!({ "threadId": id, "opId": "fork" }), "fork")).await.expect("fork") else {
        panic!("a value")
    };
    let heir = ThreadId::from(heir["thread"]["id"].as_str().expect("its id"));
    let copy = context(directory, &heir).await;
    let taken = copy.iter().find(|(_, row)| row["role"] == "tool").expect("the result");
    assert_eq!(taken.1, json!({ "role": "tool", "toolCallId": "c1", "content": RESULT }));
    assert!(tool_text(directory, &heir).await.contains(RESULT), "the copy shows it");
    assert_eq!(row_in(&context(directory, &id).await, "t1")["content"], "[taken out by you]", "the source is as it was");

    let second = world
        .handle
        .cell
        .view
        .load_full()
        .items
        .iter()
        .filter(|item| matches!(item.as_ref(), ThreadItem::UserMessage { .. }))
        .nth(1)
        .map(|item| item.id().clone());
    let rewind = request("thread/rewind", json!({ "threadId": id, "opId": "op-3", "itemId": second.expect("the second message") }), "op-3");
    world.handle.request(rewind).await.expect("rewind");
    let rows = context(directory, &id).await;
    assert_eq!((rows.len(), row_in(&rows, "t1")["content"].clone()), (4, json!(RESULT)), "before the edit nothing was taken out");
    assert!(undo(&world.handle, directory).await.is_err_and(|error| error.contains("has no edit")), "the edit left with its turn");
}

/// A compaction afterwards takes the place of the edited context; the edit has nothing left to put back, and the original is
/// still there to be read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compaction_after_an_edit_leaves_the_originals_readable() {
    let world = edited().await;
    let (id, directory) = (world.handle.id.clone(), &world.directory);
    let snapshot = context(directory, &id).await.into_iter().map(|(iid, _)| ItemId::from(iid)).collect();
    let summary = super::super::run::Compaction {
        replacement: vec![(ItemId::from("sum1"), json!({ "role": "user", "content": "[summary]" }))],
        at: 5,
        dropped_count: 6,
        dropped: None,
    };
    directory.commit_compaction(&id, snapshot, summary, None).await.expect("compacted");
    assert_eq!(undo(&world.handle, directory).await, Ok(json!({ "undone": false, "restored": 0 })));
    assert_eq!(context(directory, &id).await.len(), 1, "the summary stands");
    assert_eq!(directory.original_part(&id, "t1").await.expect("read"), Some(RESULT.to_owned()));
}

/// While the head tidies, a Stop ends that and nothing else: the message goes on. The next one is the turn's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_during_the_edit_does_not_stop_the_turn() {
    let rig = Rig::new();
    let (begun, seen) = tokio::sync::mpsc::unbounded_channel::<bool>();
    let seen = Arc::new(tokio::sync::Mutex::new(seen));
    rig.set_script(Arc::new(move |run| {
        let begun = begun.clone();
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            let stop = run.port.own_stop();
            begun.send(true).expect("heard");
            stop.token().cancelled().await;
            assert!(!run.port.is_cancelled(), "the turn goes on");
            drop(stop);
            run.port.context_edit_row(row("stopped")).await.expect("shown");
            begun.send(false).expect("heard");
            run.port.cancelled().await;
            RunOutcome::Completed(Default::default())
        })
    }));
    let directory = SessionDirectory::new(rig.deps());
    let handle = start_thread(&directory).await;
    turn(&handle, "go on", "op-1").await;
    for tidying in [true, false] {
        assert_eq!(seen.lock().await.recv().await, Some(tidying));
        let running = handle.cell.run.load_full().expect("a run").turn.clone();
        let stop = mixdog_core_api::thread::Stop { turn: Some(running), restore_prompt: None, submission_id: None, ctx: CallContext::internal("test") };
        let answer = handle.stop(stop).await.expect("the stop");
        assert_eq!((answer["aborted"] == true, answer["reason"] == "context-edit"), (!tidying, tidying), "{answer}");
    }
    eventually_on!(&[&handle.cell.stepped], || settled_idle(&handle).then_some(())).await;
    assert!(matches!(shown_edit(&handle), Some(ThreadItem::ContextEdit { state: ContextEditState::Stopped, .. })));
}
