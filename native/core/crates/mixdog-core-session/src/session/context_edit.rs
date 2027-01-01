//! The head's edit of its own context as the session keeps it (ADR 0026, decisions 5 to 8). Only the model context changes: the
//! history rows stay as they are, so the transcript is the person's as before and every original is found by the name of its
//! row. The edit lands as a compaction does (the provider's continuation, the pressure figures and the cache book start anew),
//! with the row the person reads of it in the same unit, and it is undone the same way.

pub mod parts;

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use mixdog_agent::compact::pressure::{invalidate_context_usage_snapshot, invalidate_provider_context_baseline};
use mixdog_ai::cache_tail::Books;
use mixdog_app_protocol::v2::thread::{ThreadContextEditUndoParams, ThreadContextEditUndoResponse};
use mixdog_core_api::call::{CoreRequest, Reply};
use mixdog_core_api::error::CoreError;
use mixdog_core_api::ids::{ConnectionId, ItemId, Method, ThreadId};
use mixdog_core_api::service::{Admit, DomainService};
use mixdog_core_base::support::{decode, failed, on_lane_wait, wrong_method};
use mixdog_protocol::item::{ContextEditState, ThreadItem};
use mixdog_store::schema::blob::Slot;
use mixdog_store::schema::record::{Form, Header, HeaderChange, ItemRecord};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::SessionLanes;
use super::actor::Inbox;
use super::seams::ThreadStore;

const DOMAIN: &str = "context-edit";
const UNDO: &str = "thread/contextEdit/undo";
/// How often an undoing is made anew because the context changed under it.
const UNDO_LOOKS: usize = 4;
/// The kind of the display row an edit shows.
pub const ROW: &str = "contextEdit";

/// The header field that says when somebody put an edit back: the message after it goes out whole, however long ago the cache ended.
pub const PUT_BACK_AT: &str = "contextPutBackAt";

/// Whether `body` is the row of an edit: its titles and notes quote commands and results, so every text of it is stored without the
/// conversation's secrets.
pub(super) fn is_row(body: &Slot<Value>) -> bool {
    matches!(body, Slot::Inline(row) if row.get("kind").and_then(Value::as_str) == Some(ROW))
}

/// The rows the model context restarts at, and the row the person reads of it.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextChange {
    pub replacement: Vec<(ItemId, Value)>,
    /// A display row of kind [`ROW`] with its `id`.
    pub row: Value,
    /// The row is new; else it is on record and changes.
    pub first: bool,
    /// What the gauge shows of `replacement`; `None` while nobody has read it.
    pub reading: Option<Reading>,
}

/// A replacement as the gauge will show it, until the provider counts it ([`crate::session::turn_ops::ManualCompaction::read_replacement`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// What the provider counted of one estimated token, for `contextEstimateRatio`. Without one the last is kept.
    pub ratio: Option<Value>,
    pub tokens: Option<u64>,
}

/// `row` in the gauge's own figures: `before`, which it showed until now, and `after`. What each part takes is stated in the same ones.
/// The first can be the count of a provider and the second an estimate: where that would be growth, the row's own two stay.
pub(super) fn restate(row: &mut Value, before: u64, after: u64) {
    let rough = |key: &str| row.get(key).and_then(Value::as_u64);
    let (Some(from), Some(to)) = (rough("tokensBefore"), rough("tokensAfter")) else { return };
    if from <= to || before <= after {
        return;
    }
    row["tokensBefore"] = json!(before);
    row["tokensAfter"] = json!(after);
    let share = (before - after) as f64 / (from - to) as f64;
    for part in row.get_mut("entries").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(tokens) = part.get("tokens").and_then(Value::as_u64) {
            part["tokens"] = json!((tokens as f64 * share).round() as u64);
        }
    }
}

/// What a rewritten context changes in the header beside the rows: figures measured on the old one count no longer, thinking
/// that was signed under it is taken out before the next request, and the cache book starts a new generation.
pub fn header_change(header: &Header, books: &Books, thread: &ThreadId, now: i64) -> HeaderChange {
    rewrite_header(header, books.rebuilt(thread.as_str(), header.get("cacheTailBook"), now))
}

pub(super) fn rewrite_header(header: &Header, book: Value) -> HeaderChange {
    let mut change = forgotten_figures(header);
    change.set.insert("cacheTailBook".into(), book);
    // The next request's prefix is another one on purpose.
    change.set.insert("pendingCacheBreakIntent".into(), json!(mixdog_agent::prefix_guard::TRANSCRIPT_REBUILD));
    change
}

/// The header of a rewritten context for a reading of it before it is saved. `ratio`: [`Reading::ratio`].
pub fn header_for_reading(header: &Header, ratio: Option<&Value>) -> Header {
    let mut read = header.clone();
    let change = forgotten_figures(header);
    read.extend(change.set);
    change.unset.iter().for_each(|key| drop(read.shift_remove(key)));
    read.insert("contextEstimate".into(), Value::Null);
    read.insert("lastContextTokens".into(), json!(0));
    if let Some(ratio) = ratio {
        read.insert(mixdog_agent::compact::pressure::REWRITE_RATIO.into(), ratio.clone());
    }
    read
}

/// What was measured on the context before it was rewritten counts no longer, and the thinking signed under it goes with the next turn.
fn forgotten_figures(header: &Header) -> HeaderChange {
    let mut change = HeaderChange::default();
    for patch in [invalidate_provider_context_baseline(), invalidate_context_usage_snapshot()] {
        change.set.extend(patch.set);
        change.unset.extend(patch.unset);
    }
    change.unset.retain(|key| header.contains_key(key));
    change.set.insert("thinkingRebindPending".into(), Value::Bool(true));
    change
}

/// What undoing an edit makes of `context`: its rows with every part the edit took out put back from `originals`, and how many
/// parts came back. Without a name, every edit's.
pub fn undone(context: &[(ItemId, Value)], edit: Option<&str>, originals: &HashMap<String, Value>) -> (Vec<(ItemId, Value)>, usize) {
    let mut back = 0;
    let rows = context
        .iter()
        .map(|(iid, row)| {
            let mut row = row.clone();
            for (name, _) in parts::taken_out(&row).into_iter().filter(|(_, by)| edit.is_none_or(|edit| by == edit)) {
                let (of, _) = parts::named(&name);
                back += usize::from(originals.get(of).is_some_and(|original| parts::put_back(&mut row, original, &name)));
            }
            (iid.clone(), row)
        })
        .collect();
    (rows, back)
}

fn closed() -> CoreError {
    CoreError::Internal { incident_id: "context-edit-closed".into() }
}

fn body_of(record: &ItemRecord) -> Option<&Value> {
    match &record.body {
        Slot::Inline(body) => Some(body),
        Slot::Blob(_) => None,
    }
}

/// The messages of `history` by the id of their row.
pub fn originals(history: &[ItemRecord]) -> HashMap<String, Value> {
    history.iter().filter(|record| record.form == Form::Message).filter_map(|record| Some((record.iid.as_str().to_owned(), body_of(record)?.clone()))).collect()
}

async fn history_of(store: &Arc<dyn ThreadStore>, lanes: SessionLanes, thread: &ThreadId) -> Result<Vec<ItemRecord>, CoreError> {
    store.unheld(thread).await;
    let (store, id) = (store.clone(), thread.clone());
    let (_, rows) = on_lane_wait(lanes.io, &CancellationToken::new(), move |lane| store.history_rows(lane, &id)).await??;
    Ok(rows)
}

/// The context `rows` of `thread` whole again, for whoever has nothing but these rows: a copy of the conversation, whose history
/// is made of them, and the file a hook reads. What stands only in the session's own history would be lost to both.
pub(super) async fn whole(
    store: &Arc<dyn ThreadStore>,
    lanes: SessionLanes,
    thread: &ThreadId,
    rows: Vec<(ItemId, Value)>,
) -> Result<Vec<(ItemId, Value)>, CoreError> {
    if rows.iter().all(|(_, row)| parts::taken_out(row).is_empty()) {
        return Ok(rows);
    }
    Ok(undone(&rows, None, &originals(&history_of(store, lanes, thread).await?)).0)
}

/// The stored context of `thread` whole again, for whoever asks what the conversation may still need: a file that only a part taken
/// out names is needed as soon as the part is put back.
pub(super) async fn read_whole(store: &Arc<dyn ThreadStore>, lanes: &SessionLanes, thread: &ThreadId) -> Result<Vec<(ItemId, Value)>, CoreError> {
    whole(store, *lanes, thread, super::run::read_context(store, lanes, thread).await?).await
}

impl super::SessionDirectory {
    /// The whole stored history of `thread`, what compactions took out of the context among it.
    pub async fn history_records(&self, thread: &ThreadId) -> Result<Vec<ItemRecord>, CoreError> {
        history_of(&self.deps().store, self.deps().lanes, thread).await
    }

    /// The original of the part `name` of `thread`'s context, as the head reads it again.
    pub async fn original_part(&self, thread: &ThreadId, name: &str) -> Result<Option<String>, CoreError> {
        let (iid, part) = parts::named(name);
        let history = self.history_records(thread).await?;
        Ok(history.iter().filter(|record| record.iid.as_str() == iid).find_map(|record| parts::text_of(body_of(record)?, &part)))
    }

    /// Puts back what the edit `item` of `thread` took out, as far as it is still in the context.
    pub async fn undo_context_edit(&self, thread: &ThreadId, item: &ItemId) -> Result<ThreadContextEditUndoResponse, CoreError> {
        // Whoever changes the context in between (another client puts another edit back) has this one look again.
        for _ in 0..UNDO_LOOKS {
            if let Some(answer) = self.undo_as_it_stands(thread, item).await? {
                return Ok(answer);
            }
        }
        Err(failed(DOMAIN, "the conversation is at work: undo the edit once its turn has ended"))
    }

    /// `None`: a turn runs, or the context changed while this was made of it, and nothing is written.
    async fn undo_as_it_stands(&self, thread: &ThreadId, item: &ItemId) -> Result<Option<ThreadContextEditUndoResponse>, CoreError> {
        // The context is read from the disk: what the session took just now (another edit put back) has to be there. A write that
        // fails leaves it unwritten, and the commit refuses.
        let (tx, landed) = tokio::sync::oneshot::channel();
        self.actor_of(thread).await?.send(Inbox::WritesLanded { tx }).await.map_err(|_| closed())?;
        let _ = landed.await;
        // Read before the history: who undoes the same edit meanwhile is found in the row's state, never taken for a compaction.
        let context = self.model_context(thread).read().await?;
        let history = self.history_records(thread).await?;
        let shown = history.iter().rev().filter(|record| record.form == Form::Display && record.iid.as_str() == item.as_str()).find_map(body_of);
        let Some(shown) = shown.filter(|row| row.get("kind").and_then(Value::as_str) == Some(ROW)) else {
            return Err(failed(DOMAIN, format!("this conversation has no edit {}", item.as_str())));
        };
        if shown.get("state").and_then(Value::as_str) == Some("undone") {
            return Ok(Some(ThreadContextEditUndoResponse { undone: true, restored: 0 }));
        }
        let (replacement, restored) = undone(&context, Some(item.as_str()), &originals(&history));
        if restored == 0 {
            // A compaction came after it: the parts are in no context any more, and nothing is there to put back.
            return Ok(Some(ThreadContextEditUndoResponse { undone: false, restored: 0 }));
        }
        let mut row = shown.clone();
        row["state"] = json!("undone");
        let committed = self.commit_context_change(thread, context, ContextChange { replacement, row, first: false, reading: None }, false).await?;
        Ok(committed.then_some(ThreadContextEditUndoResponse { undone: true, restored: restored as u64 }))
    }

    async fn actor_of(&self, thread: &ThreadId) -> Result<tokio::sync::mpsc::Sender<Inbox>, CoreError> {
        Ok(self.open_handle(thread, &mixdog_core_api::call::CallContext::internal(DOMAIN)).await?.inbox.clone())
    }

    /// Commits `change`, made of the context `snapshot`. `false`: a turn runs, or the context is another one by now, and nothing
    /// of it is written.
    pub async fn commit_context_change(
        &self,
        thread: &ThreadId,
        snapshot: Vec<(ItemId, Value)>,
        change: ContextChange,
        at_rest: bool,
    ) -> Result<bool, CoreError> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.actor_of(thread).await?.send(Inbox::CommitContextChange { snapshot, change, at_rest, tx }).await.map_err(|_| closed())?;
        rx.await.map_err(|_| closed())?
    }
}

impl super::SessionHandle {
    /// The conversation went back to an earlier message. An edit that somebody put back after that message is in the stored context
    /// again, since its undoing left with the turns behind it: what the person put back stays put back.
    pub(super) async fn keep_put_back(&self) {
        let view = self.cell.view.load_full();
        let undone = view.items.iter().filter_map(|item| match item.as_ref() {
            ThreadItem::ContextEdit { id, state: ContextEditState::Undone, .. } => Some(id.clone()),
            _ => None,
        });
        for edit in undone {
            let Some(directory) = self.directory.upgrade() else { return };
            if let Err(error) = super::SessionDirectory::over(directory).undo_context_edit(&self.id, &edit).await {
                tracing::warn!(thread = self.id.as_str(), "the edit {} that was put back is in the context again: {error:?}", edit.as_str());
            }
        }
    }
}

/// Changes to the model context between turns.
pub struct ContextEditService(pub Arc<super::SessionDirectory>);

#[async_trait]
impl DomainService for ContextEditService {
    fn methods(&self) -> &'static [&'static str] {
        &[UNDO, "thread/contextClear"]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        match req.method.as_str() {
            "thread/contextClear" => {
                use mixdog_core_api::ThreadHandle;
                let params: mixdog_app_protocol::v2::thread::ThreadContextClearParams = decode(&req)?;
                self.0.open_handle(&params.thread_id, &req.ctx).await?.request(req).await
            }
            UNDO => {
                let params: ThreadContextEditUndoParams = decode(&req)?;
                let answer = self.0.undo_context_edit(&params.thread_id, &params.item_id).await?;
                Ok(Reply::Value(serde_json::to_value(answer).map_err(|error| failed(DOMAIN, error.to_string()))?))
            }
            other => Err(wrong_method(DOMAIN, other)),
        }
    }

    fn notify(&self, _: Method, _: Value, _: ConnectionId) -> Admit {
        Admit::Accepted
    }
}
