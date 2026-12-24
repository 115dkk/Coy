//! A rewritten model context lands ([`super::super::context_edit`]): the head's edit inside its turn, and its undoing between
//! turns.

use super::super::context_edit::{ContextChange, PUT_BACK_AT, header_change};
use super::super::turn_ops::SideEnd;
use super::*;
use mixdog_core_api::ids::ItemId;

/// The context as it stands when a change made between turns is committed.
pub(in crate::session) struct ChangeRows {
    snapshot: Vec<(ItemId, Value)>,
    change: ContextChange,
    /// The turns begun and the records that moved the context when it was read: one accepted since is in none of its rows.
    seen: (u64, u64),
    rows: Result<Vec<(ItemId, Value)>, CoreError>,
    tx: oneshot::Sender<Result<bool, CoreError>>,
}

impl SessionActor {
    /// The context restarts at the change's rows and the person's row says so, in one unit: a save that fails leaves neither.
    /// `durable` runs once all of it is on disk.
    pub(super) fn accept_context_change(&mut self, turn: Option<&TurnId>, change: ContextChange, durable: Effect) {
        let ContextChange { replacement, row, first } = change;
        let id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
        self.transcript_rewritten = true;
        // Debounced usage lands before the reset of the figures it would restore.
        self.save_usage();
        self.deps.side.forget(&self.id, SideEnd::Transcript);
        self.outbox.begin_unit(false);
        for reset in [self.provider_state_change(None), self.agent_session_reset()].into_iter().flatten() {
            self.accept_record(reset, Class::Normal, Display::None, Vec::new(), Vec::new());
        }
        let context = Record::Compacted(CompactedRecord {
            cid: super::id(&new_id()),
            summary_iid: None,
            op: None,
            at: Some(self.deps.clock.now_ms()),
            dropped_count: Some(0),
            dropped: None,
            silent: Some(true),
            replacement: Slot::Inline(replacement.into_iter().map(|(iid, body)| ReplacementEntry { iid: iid.as_str().to_owned(), body }).collect()),
        });
        self.accept_record(context, Class::Normal, Display::None, Vec::new(), Vec::new());
        let now = self.deps.clock.now_ms();
        let mut header = header_change(&self.projected.header, &self.deps.cache_tail, &self.id, now);
        if !first {
            header.set.insert(PUT_BACK_AT.into(), Value::from(now));
        }
        self.accept_record(Record::Meta(MetaRecord { op: None, change: Slot::Inline(header) }), Class::Normal, Display::None, Vec::new(), Vec::new());
        self.accept_edit_row(turn, &id, row, first, vec![durable]);
        self.outbox.end_unit();
    }

    /// The row of an edit: stored, or changed where it stands.
    pub(super) fn accept_edit_row(&mut self, turn: Option<&TurnId>, id: &str, row: Value, first: bool, effects: Vec<Effect>) {
        let Some((record, shown)) = Self::display_record(turn, id, row) else { return };
        if first {
            self.accept_record(Record::Item(record), Class::Normal, Display::Items(shown), Vec::new(), effects);
            return;
        }
        let updated = |item: &ThreadItem| {
            let params = ItemNotificationParams {
                thread_id: self.id.clone(),
                turn_id: turn.cloned().unwrap_or_else(|| TurnId::from("")),
                item: item.clone(),
                room_view: None,
                texts: Vec::new(),
            };
            Note::new("item/completed", &params)
        };
        let notes = shown.iter().filter_map(|shown| if let Shown::Item(item) = shown { Some(updated(item)) } else { None }).collect();
        let shown = shown.into_iter().map(|shown| if let Shown::Item(item) = shown { Shown::Update(item) } else { shown }).collect();
        let amend = Record::Amend(AmendRecord { iid: record.iid, op: None, refs: record.refs, body: record.body });
        self.accept_record(amend, Class::Normal, Display::Items(shown), notes, effects);
    }

    /// A change made between turns: refused while one runs, else the context is read again, to be the one it was made of, word
    /// for word: another client's change leaves every row where it was.
    pub(super) fn commit_context_change(&mut self, snapshot: Vec<(ItemId, Value)>, change: ContextChange, tx: oneshot::Sender<Result<bool, CoreError>>) {
        // What is not written yet is in none of the rows read below.
        let unwritten = self.outbox.last_id().is_some_and(|through| self.outbox.unwritten_through(through));
        if unwritten || self.compaction_blocked() || self.compacting() {
            return drop(tx.send(Ok(false)));
        }
        let context = ModelContext {
            store: self.deps.store.clone(),
            sensitive: self.deps.sensitive.clone(),
            lanes: self.deps.lanes,
            thread: self.id.clone(),
            input: ItemId::from(String::new()),
        };
        let (jobs, seen) = (self.jobs_tx.clone(), (self.runs_begun, self.context_moves));
        tokio::spawn(async move {
            let rows = context.read().await;
            let _ = jobs.send(JobDone::ContextChangeRows(Box::new(ChangeRows { snapshot, change, seen, rows, tx })));
        });
    }

    pub(super) fn context_change_rows(&mut self, done: ChangeRows) {
        let ChangeRows { snapshot, change, seen, rows, tx } = done;
        let rows = match rows {
            Ok(rows) => rows,
            Err(error) => return drop(tx.send(Err(error))),
        };
        if rows != snapshot || self.compaction_blocked() || self.compacting() || (self.runs_begun, self.context_moves) != seen {
            return drop(tx.send(Ok(false)));
        }
        let (ack, durable) = oneshot::channel();
        self.accept_context_change(None, change, Effect::MarkAck(ack));
        let pass = self.next_status_pass();
        let (gauge, thread, jobs) = (self.deps.context_status.clone(), self.id.clone(), self.jobs_tx.clone());
        tokio::spawn(async move {
            if !matches!(durable.await, Ok(Ok(()))) {
                return drop(tx.send(Err(CoreError::Internal { incident_id: "context-edit-commit".into() })));
            }
            let status = gauge.context_status(Some(thread), None).await.unwrap_or(Value::Null);
            let _ = jobs.send(JobDone::ContextStatus(pass, status));
            let _ = tx.send(Ok(true));
        });
    }
}
