//! What an edit of the head's own context took out can be put back, whatever happened meanwhile: the files it names are kept,
//! two clients undo at once, somebody goes back behind the undoing.

use super::super::context_edit::{ContextChange, ROW, parts};
use super::super::testing::offload_store;
use super::*;
use mixdog_agent::offload::ArtifactStore;
use mixdog_protocol::ContextEditState;

fn edit_row(id: &str) -> Value {
    json!({ "kind": ROW, "id": id, "state": "done", "tokensBefore": 40_000, "tokensAfter": 28_000, "entries": [] })
}

/// What the tool answers.
type Output = Arc<std::sync::Mutex<String>>;

/// Each turn does what its prompt says: `run` calls a tool that answers `output`, `take <edit> <row> ...` takes the content of
/// those rows out, and anything else is answered.
fn does_as_told(output: Output) -> Script {
    Arc::new(move |run| {
        let output = super::super::testing::lock(&output).clone();
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            let mixdog_protocol::PromptContent::Text(prompt) = run.input.prompt.clone() else { panic!("a text") };
            let turn = run.turn.as_str().to_owned();
            if prompt == "run" {
                let call =
                    json!({ "role": "assistant", "content": "", "toolCalls": [{ "id": "c1", "name": "shell", "arguments": { "command": "cargo test" } }] });
                run.port.commit_item(visible_row("call", "assistant", call)).await.expect("call");
                run.port.commit_item(visible_row("t1", "tool", json!({ "role": "tool", "toolCallId": "c1", "content": output }))).await.expect("result");
            }
            if let Some(asked) = prompt.strip_prefix("take ") {
                let (edit, taken) = asked.split_once(' ').expect("an edit and its rows");
                let moves = run.port.context_moves().await.expect("its count");
                let mut replacement = run.context.read().await.expect("the context");
                for (iid, row) in replacement.iter_mut().filter(|(iid, _)| taken.split(' ').any(|taken| taken == iid.as_str())) {
                    let part = if parts::role(row) == "tool" { parts::Part::Result } else { parts::Part::Answer };
                    parts::take_out(row, iid.as_str(), &part, "[taken out by you]", edit);
                }
                replacement.push((run.input_item.clone(), run.input_body.clone()));
                run.port.context_changed(ContextChange { replacement, row: edit_row(edit), first: true, reading: None }, moves).await.expect("edited");
            }
            let answer = json!({ "role": "assistant", "content": format!("answer to {prompt}"), "providerReplay": { "version": 1, "provider": "x", "items": [{ "type": "text", "text": prompt }] } });
            run.port.commit_item(visible_row(&format!("answer-{turn}"), "assistant", answer)).await.expect("answer");
            RunOutcome::Completed(Default::default())
        })
    })
}

struct World {
    rig: Rig,
    store: Arc<super::super::StoreThreads>,
    directory: SessionDirectory,
    handle: Arc<SessionHandle>,
    output: Output,
    data: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        let data = tempfile::tempdir().expect("data dir");
        let store = thread_store_over(data.path()).await;
        let rig = Rig::new();
        let output = Output::new("one long output".to_owned().into());
        rig.set_script(does_as_told(output.clone()));
        let directory = SessionDirectory::new(rig.deps_on(store.clone()));
        let handle = start_thread(&directory).await;
        Self { rig, store, directory, handle, output, data }
    }

    async fn says(&self, prompt: &str) {
        turn(&self.handle, prompt, &uuid::Uuid::now_v7().to_string()).await;
        eventually_on!(&[&self.handle.cell.stepped], || settled_idle(&self.handle).then_some(())).await;
    }

    async fn context(&self) -> Vec<(ItemId, Value)> {
        self.directory.model_context(&self.handle.id).read().await.expect("the context")
    }

    async fn undo(&self, edit: &str) -> Value {
        json!(self.directory.undo_context_edit(&self.handle.id, &ItemId::from(edit.to_owned())).await.expect("undone"))
    }

    fn shown(&self) -> Vec<(String, ContextEditState)> {
        let view = self.handle.cell.view.load_full();
        let of = |item: &Arc<ThreadItem>| match item.as_ref() {
            ThreadItem::ContextEdit { id, state, .. } => Some((id.as_str().to_owned(), *state)),
            _ => None,
        };
        view.items.iter().filter_map(of).collect()
    }
}

fn left_out(rows: &[(ItemId, Value)]) -> usize {
    rows.iter().map(|(_, row)| parts::taken_out(row).len()).sum()
}

#[allow(clippy::disallowed_methods, reason = "the test reads whether the prune deleted the sidecar")]
fn exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}

/// A long result is stored in a file, and the context holds its beginning and the file's path. With the result taken out only
/// the history names that file: opening the conversation again must not delete it as a leftover.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_file_of_a_result_that_was_taken_out_stays() {
    let world = World::new().await;
    let id = world.handle.id.clone();
    let file = offload_store(world.data.path(), &id).persist("four megabytes of output").await.expect("persisted").path;
    *super::super::testing::lock(&world.output) = format!("the first lines, all of it is in {file}");
    world.says("run").await;
    world.says("a last exchange").await;
    world.says("take edit-1 t1").await;
    // Every such file is old at the prune's clock.
    *super::super::testing::lock(&world.rig.compaction.offloads) = Some((world.data.path().to_path_buf(), u64::MAX));
    let reopened = SessionDirectory::new(world.rig.deps_on(world.store.clone()));
    let handle = reopened.open_handle(&id, &CallContext::internal("test")).await.expect("open");
    eventually_on!(&[&handle.cell.stepped], || (!super::super::testing::lock(&world.rig.compaction.pruned).is_empty()).then_some(())).await;
    assert!(exists(&file), "the result can be put back, and it names this file");
}

/// Two clients put two edits back at the same moment: whatever is told as put back is in the context.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_edits_undone_at_once_are_both_undone() {
    let world = World::new().await;
    world.says("run").await;
    let answer = world.context().await.last().expect("the answer").0.clone();
    world.says("a last exchange").await;
    world.says("take edit-1 t1").await;
    world.says(&format!("take edit-2 {}", answer.as_str())).await;
    assert_eq!(left_out(&world.context().await), 2);
    let answers = tokio::join!(world.undo("edit-1"), world.undo("edit-2"));
    assert_eq!(answers, (json!({ "undone": true, "restored": 1 }), json!({ "undone": true, "restored": 1 })));
    assert_eq!(left_out(&world.context().await), 0, "nothing told as put back is missing");
}

/// Everything back is everything: also what the provider wants back word for word of an answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_undone_context_is_the_one_before() {
    let world = World::new().await;
    world.says("run").await;
    let answer = world.context().await.last().expect("the answer").0.clone();
    world.says("a last exchange").await;
    let before = world.context().await;
    world.says(&format!("take edit-1 t1 {}", answer.as_str())).await;
    world.says("one more").await;
    world.undo("edit-1").await;
    let after = world.context().await;
    assert_eq!(after[..before.len()], before[..]);
}

/// Somebody puts an edit back and then goes back to a message written before that: what the person put back stays, and what
/// the row says is what the context is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn going_back_behind_an_undoing_leaves_it_undone() {
    let world = World::new().await;
    world.says("run").await;
    world.says("a last exchange").await;
    world.says("take edit-1 t1").await;
    world.says("one more").await;
    world.undo("edit-1").await;
    let id = world.handle.id.clone();
    let view = world.handle.cell.view.load_full();
    let last = view.items.iter().rev().find(|item| matches!(item.as_ref(), ThreadItem::UserMessage { .. })).expect("a message").id().clone();
    let rewind = request("thread/rewind", json!({ "threadId": id, "opId": "back", "itemId": last }), "back");
    world.handle.request(rewind).await.expect("rewind");
    let shown = || world.shown().into_iter().map(|(_, state)| state).collect::<Vec<_>>();
    assert_eq!((left_out(&world.context().await), shown()), (0, vec![ContextEditState::Undone]));
    let reopened = SessionDirectory::new(world.rig.deps_on(world.store.clone()));
    let handle = reopened.open_handle(&id, &CallContext::internal("test")).await.expect("open");
    let stored = handle.cell.view.load_full();
    assert!(stored.items.iter().any(|item| matches!(item.as_ref(), ThreadItem::ContextEdit { state: ContextEditState::Undone, .. })));
}

/// Somebody searches the conversations: an answer is found by its own words, and never as the line that stands in its place.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_search_is_not_given_the_line_that_stands_in() {
    let world = World::new().await;
    world.says("run").await;
    let answer = world.context().await.last().expect("the answer").0.clone();
    let ingests = &world.rig.ingests;
    // The search reads the conversation a moment after a turn, and one that begins meanwhile is in what it reads.
    let ingested = async |turns: usize| eventually_on!(&[&ingests.1], || (super::super::testing::lock(&ingests.0).len() == turns).then_some(())).await;
    world.says("a last exchange").await;
    ingested(2).await;
    world.says(&format!("take edit-1 t1 {}", answer.as_str())).await;
    ingested(3).await;
    let (rows, held) = super::super::search_backfill::search_history(&world.store, &world.directory.deps().lanes, &world.handle.id, None).await.unwrap();
    assert!(!held);
    let answers: Vec<_> = rows.iter().filter(|row| row.message["role"] == "assistant").map(|row| row.message["content"].clone()).collect();
    assert_eq!(answers[1], "answer to run", "the search reads the original stored message");
    assert_eq!(answers[2], "answer to a last exchange");
    assert!(!answers.iter().any(|text| text == "[taken out by you]"));
}

/// A value somebody marked as secret stands in the command of a call, and the title and the note of an edit quote it: the stored
/// row holds it no more than the call does, also once the edit is put back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_secret_in_a_title_is_not_stored() {
    let data = tempfile::tempdir().expect("data dir");
    let threads = thread_store_over(data.path()).await;
    let rig = Rig::new();
    let deps = rig.deps_parts(threads.clone());
    assert!(threads.redact_with(deps.sensitive.clone()).is_ok());
    rig.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            let fill = json!({ "name": "browser", "arguments": { "action": "fill", "input": { "sensitive": true, "text": MARKED_CODE } } });
            run.context.remember_sensitive(&[fill]);
            let command = format!("login --code {MARKED_CODE}");
            let call = json!({ "role": "assistant", "content": "", "toolCalls": [{ "id": "c1", "name": "shell", "arguments": { "command": command } }] });
            run.port.commit_item(visible_row("call", "assistant", call)).await.expect("call");
            run.port.commit_item(visible_row("t1", "tool", json!({ "role": "tool", "toolCallId": "c1", "content": "welcome" }))).await.expect("result");
            let moves = run.port.context_moves().await.expect("its count");
            let mut replacement = run.context.with_input().read().await.expect("the context");
            let result = replacement.iter_mut().find(|(iid, _)| iid.as_str() == "t1").expect("the result");
            parts::take_out(&mut result.1, "t1", &parts::Part::Result, &format!("[taken out by you: shell \"{command}\"]"), "edit-1");
            let mut row = edit_row("edit-1");
            row["entries"] =
                json!([{ "id": "t1", "kind": "result", "title": format!("shell \"{command}\""), "tokens": 900, "note": format!("the code is {MARKED_CODE}") }]);
            run.port.context_changed(ContextChange { replacement, row, first: true, reading: None }, moves).await.expect("edited");
            RunOutcome::Completed(Default::default())
        })
    }));
    let directory = SessionDirectory::new(Arc::new(deps));
    let handle = start_thread(&directory).await;
    turn(&handle, "log in", "op-1").await;
    eventually_on!(&[&handle.cell.stepped], || settled_idle(&handle).then_some(())).await;
    for when in ["edited", "put back"] {
        threads.projected().await;
        let held = files_holding_marked_code(data.path());
        assert!(held.is_empty(), "{when}: files holding the value: {held:?}");
        directory.undo_context_edit(&handle.id, &ItemId::from("edit-1")).await.expect("undone");
    }
}

/// A compaction writes its summary and keeps the newest rows word for word, the lines that stand in among them. What of the edit is
/// still in the context is put back beside the summary; what the summary took the place of stays summed up, and can be read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_undo_after_a_compaction_puts_back_what_the_compaction_kept() {
    let world = World::new().await;
    let summary = |id: &str| (ItemId::from(id.to_owned()), json!({ "role": "user", "content": "[summary]", "meta": { "source": "compact-summary" } }));
    let compacted = async |id: &str, kept: Vec<(ItemId, Value)>| {
        let snapshot = world.context().await.into_iter().map(|(iid, _)| iid).collect();
        let replacement = std::iter::once(summary(id)).chain(kept).collect();
        let compaction = super::super::run::Compaction { replacement, at: 5, dropped_count: 0, dropped: None };
        world.directory.commit_compaction(&world.handle.id, snapshot, compaction, None).await.expect("compacted");
    };
    world.says("run").await;
    let answer = world.context().await.last().expect("the answer").0.clone();
    world.says("a last exchange").await;
    let before = world.context().await;
    world.says(&format!("take edit-1 t1 {}", answer.as_str())).await;
    // Every row is kept.
    let edited = world.context().await;
    compacted("sum-1", edited.clone()).await;
    assert_eq!(world.undo("edit-1").await, json!({ "undone": true, "restored": 2 }));
    let after = world.context().await;
    assert_eq!((&after[0], &after[1..=before.len()]), (&summary("sum-1"), &before[..]), "the summary, and every row as it was");

    // The next one keeps the answer and what follows it.
    world.says(&format!("take edit-2 t1 {}", answer.as_str())).await;
    let edited = world.context().await;
    let at = edited.iter().position(|(iid, _)| *iid == answer).expect("the answer");
    compacted("sum-2", edited[at..].to_vec()).await;
    assert_eq!(world.undo("edit-2").await, json!({ "undone": true, "restored": 1 }));
    let after = world.context().await;
    assert_eq!((left_out(&after), &after[1].1["content"]), (0, &json!("answer to run")));
    assert!(after.iter().all(|(iid, _)| iid.as_str() != "t1"), "what the summary stands for is not back beside it");
    assert_eq!(world.directory.original_part(&world.handle.id, "t1").await.expect("read"), Some("one long output".to_owned()));
}
