//! A rewritten model context lands ([`super::super::context_edit`]): the head's edit inside its turn, and its undoing between
//! turns.

use super::super::context_edit::{ContextChange, PUT_BACK_AT, Reading, header_change, restate};
use super::super::lifecycle_hooks::{SESSION_END_WAIT, session_start_rows, stands_before_the_first_turn};
use super::super::turn_ops::SideEnd;
use super::*;
use mixdog_core_api::ids::ItemId;

/// The context as it stands when a change made between turns is committed.
pub(in crate::session) struct ChangeRows {
    snapshot: Vec<(ItemId, Value)>,
    change: ContextChange,
    /// The turns begun and the records that moved the context when it was read: one accepted since is in none of its rows.
    seen: (u64, u64),
    at_rest: bool,
    rows: Result<Vec<(ItemId, Value)>, CoreError>,
    tx: oneshot::Sender<Result<bool, CoreError>>,
}

impl SessionActor {
    /// The context restarts at the change's rows and the person's row says so, in one unit: a save that fails leaves neither.
    /// `durable` runs once all of it is on disk.
    pub(super) fn accept_context_change(&mut self, turn: Option<&TurnId>, change: ContextChange, durable: Effect) {
        self.write_context_change(turn, change, durable, None);
        if turn.is_some() {
            self.read_rewritten_context();
        }
    }

    fn write_context_change(&mut self, turn: Option<&TurnId>, change: ContextChange, durable: Effect, clear: Option<(OpRef, Option<String>)>) {
        let ContextChange { replacement, mut row, first, reading } = change;
        let Reading { ratio, tokens } = reading.unwrap_or_default();
        // The row and the gauge say the same: what was shown until now, and what is shown from here on.
        if first && let (Some(before), Some(after)) = (self.on_the_gauge(), tokens) {
            restate(&mut row, before, after);
        }
        let id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
        self.transcript_rewritten |= clear.is_none();
        // Debounced usage lands before the reset of the figures it would restore.
        self.save_usage();
        if clear.is_none() {
            self.deps.side.forget(&self.id, SideEnd::Transcript);
        }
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
        let mut header = if let Some((_, goal)) = &clear {
            let book = self.deps.cache_tail.planned_rebuild(self.id.as_str(), self.projected.header.get("cacheTailBook"), now);
            let mut change = super::super::context_edit::rewrite_header(&self.projected.header, book);
            self.clear_header(&mut change, &id, now);
            if let Some(goal) = goal {
                change.set.insert("contextClearedGoal".into(), json!(goal));
            }
            if let Some(queued) = self.deps.quota.goals.entry(self.id.as_str()) {
                change.set.insert("contextClearedQuota".into(), json!(queued.generation));
            }
            change
        } else {
            header_change(&self.projected.header, &self.deps.cache_tail, &self.id, now)
        };
        // Where nobody could read the replacement, the row's own count serves until the gauge reads it once it is saved. A clear has none:
        // what is left then is the system prompt and the tools.
        let estimate = tokens.or_else(|| row.get(if first { "tokensAfter" } else { "tokensBefore" }).and_then(Value::as_u64));
        self.rewrite_estimate(&mut header, estimate);
        if let Some(ratio) = ratio {
            header.set.insert(mixdog_agent::compact::pressure::REWRITE_RATIO.into(), ratio);
        }
        self.status_applied = self.next_status_pass();
        if !first {
            header.set.insert(PUT_BACK_AT.into(), Value::from(now));
        }
        self.accept_record(
            Record::Meta(MetaRecord { op: clear.map(|(op, _)| op), change: Slot::Inline(header) }),
            Class::Normal,
            Display::None,
            Vec::new(),
            Vec::new(),
        );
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
    pub(super) fn commit_context_change(
        &mut self,
        snapshot: Vec<(ItemId, Value)>,
        mut change: ContextChange,
        at_rest: bool,
        tx: oneshot::Sender<Result<bool, CoreError>>,
    ) {
        // What is not written yet is in none of the rows read below.
        let unwritten = self.outbox.last_id().is_some_and(|through| self.outbox.unwritten_through(through));
        if tx.is_closed() || unwritten || self.compaction_blocked() || self.compacting() {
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
        let (compaction, thread) = (self.deps.compaction.clone(), self.id.clone());
        tokio::spawn(async move {
            let rows = context.read().await;
            if let Ok(rows) = &rows {
                change.reading = Some(compaction.read_replacement(&thread, rows, &change.replacement).await);
            }
            let _ = jobs.send(JobDone::ContextChangeRows(Box::new(ChangeRows { snapshot, change, seen, rows, at_rest, tx })));
        });
    }

    pub(super) fn context_change_rows(&mut self, done: ChangeRows) {
        let ChangeRows { snapshot, change, seen, rows, at_rest, tx } = done;
        let rows = match rows {
            Ok(rows) => rows,
            Err(error) => return drop(tx.send(Err(error))),
        };
        let interrupted = at_rest && self.idle_rewrite_interrupted();
        if interrupted || tx.is_closed() || rows != snapshot || self.compaction_blocked() || self.compacting() || (self.runs_begun, self.context_moves) != seen
        {
            return drop(tx.send(Ok(false)));
        }
        let (ack, durable) = oneshot::channel();
        let hold = at_rest.then(|| self.hold_rewrite());
        let host = self.deps.compaction.clone();
        self.accept_context_change(None, change, Effect::MarkAck(ack));
        let pass = self.next_status_pass();
        let (gauge, thread, jobs) = (self.deps.context_status.clone(), self.id.clone(), self.jobs_tx.clone());
        tokio::spawn(async move {
            let _hold = hold;
            if !matches!(durable.await, Ok(Ok(()))) {
                return drop(tx.send(Err(CoreError::Internal { incident_id: "context-edit-commit".into() })));
            }
            if at_rest {
                host.finish_idle_rewrite(&thread, false).await;
            }
            let status = gauge.context_status(Some(thread), None).await.unwrap_or(Value::Null);
            let _ = jobs.send(JobDone::ContextStatus(pass, status));
            let _ = tx.send(Ok(true));
        });
    }
}

pub(in crate::session) struct ClearRows {
    req: CoreRequest,
    tx: Waiter,
    seen: (u64, u64),
    hold: ClearHold,
    found: Result<Option<Cleared>, CoreError>,
}

/// What a clear takes out, and what a new conversation would have in its place.
struct Cleared {
    tokens: u64,
    ratio: Option<Value>,
    goal: Option<String>,
    /// What the `SessionStart` hooks add.
    start: Vec<Value>,
}

/// The hooks learn of a clear as of an end and a new start, as in Claude Code. What they add to a new conversation is added here too.
async fn started_anew(deps: &SessionDeps, thread: &ThreadId, header: Arc<Header>, cancel: &CancellationToken) -> Vec<Value> {
    let ended = {
        let (hooks, thread, header) = (deps.lifecycle.clone(), thread.clone(), header.clone());
        tokio::spawn(async move { hooks.session_end(&thread, &header, "clear").await })
    };
    let _ = mixdog_rt::time::timeout(SESSION_END_WAIT, ended).await;
    tokio::select! {
        context = deps.lifecycle.session_start(thread, &header, "clear") => session_start_rows(&context).unwrap_or_default(),
        () = cancel.cancelled() => Vec::new(),
    }
}

/// On the goal lane a command that ran during the hooks may already have replaced the old goal.
async fn retire_goal(deps: &SessionDeps, thread: &ThreadId, cleared: Option<&str>) -> Option<Goal> {
    let current = deps.goals.stored_goal(thread).await.ok().flatten()?;
    if cleared.is_none() || current.get("id").and_then(Value::as_str) != cleared {
        return Some(current);
    }
    if let Err(error) = deps.goals.goal_control(thread, json!({"action":"clear"})).await {
        tracing::warn!(%thread, "the cleared goal could not be retired: {error:?}");
    }
    None
}

fn busy() -> CoreError {
    coded("context-edit", "CONTEXT_BUSY", "The conversation is at work. Clear its context once the turn and the queue have finished.")
}

impl SessionActor {
    /// `held`: the clear itself holds back what is sent meanwhile. That waits for the new context, and refuses nothing.
    fn can_clear_context(&self, held: bool) -> Result<(), CoreError> {
        let header = &self.projected.header;
        if self.compaction_refused()
            || self.deleting
            || self.tombstoned
            || Self::header_terminal_for_wake(header)
            || self.deps.archive.resolve(self.id.as_str(), header.get("archivedAt")).archived()
        {
            return Err(mixdog_core_base::support::failed("context-edit", "The conversation is closed or archived."));
        }
        if self.compaction_blocked()
            || self.compactions > 0
            || self.compaction_held()
            || self.idle_clearing
            || self.turn_busy()
            || self.manual_compact_due
            || self.compact_scheduled
            || self.pending_retry.is_some()
            || self.reserved_successor().is_some()
            || self.clear_holds > usize::from(held)
            || self.move_held()
            || (!held && !self.projected.queue.is_empty())
        {
            return Err(busy());
        }
        Ok(())
    }

    pub(super) fn hold_rewrite(&mut self) -> ClearHold {
        self.clear_holds += 1;
        ClearHold::new(self.jobs_tx.clone())
    }

    pub(super) fn clear_context(&mut self, req: CoreRequest, tx: Waiter) {
        if let Err(error) = self.can_clear_context(false) {
            return self.fail_op(&req, tx, error);
        }
        // A message that is sent from here on belongs to the new context, however long the hooks take.
        let hold = self.hold_rewrite();
        let (ack, landed) = oneshot::channel();
        self.when_writes_landed(ack);
        let context = ModelContext {
            store: self.deps.store.clone(),
            sensitive: self.deps.sensitive.clone(),
            lanes: self.deps.lanes,
            thread: self.id.clone(),
            input: ItemId::from(String::new()),
        };
        let seen = (self.runs_begun, self.context_moves);
        let (jobs, deps, thread, header) = (self.jobs_tx.clone(), self.deps.clone(), self.id.clone(), self.projected.header.clone());
        tokio::spawn(async move {
            let found = async {
                if !matches!(landed.await, Ok(Ok(()))) {
                    return Err(mixdog_core_base::support::failed("context-edit", "The previous messages could not be saved."));
                }
                let rows = context.read().await?;
                if rows.iter().all(|(_, row)| stands_before_the_first_turn(row)) {
                    return Ok(None);
                }
                let (tokens, ratio) = deps.compaction.before_clear(&thread, &rows).await?;
                let goal = deps.goals.stored_goal(&thread).await.map_err(|error| super::super::goal_lane::failure(&error))?;
                let goal = goal.and_then(|goal| goal.get("id").and_then(Value::as_str).map(str::to_owned));
                let start = started_anew(&deps, &thread, header, &req.ctx.cancel).await;
                Ok(Some(Cleared { tokens, ratio, goal, start }))
            }
            .await;
            let _ = jobs.send(JobDone::ClearContextRows(Box::new(ClearRows { req, tx, seen, hold, found })));
        });
    }

    pub(super) fn clear_context_rows(&mut self, done: ClearRows) {
        use mixdog_app_protocol::v2::thread::ThreadContextClearResponse;
        let ClearRows { req, tx, seen, hold, found } = done;
        if let Err(error) = self.can_clear_context(true) {
            return self.fail_op(&req, tx, error);
        }
        if (self.runs_begun, self.context_moves) != seen {
            return self.fail_op(&req, tx, busy());
        }
        let mut found = match found {
            Ok(found) => found,
            Err(error) => return self.fail_op(&req, tx, error),
        };
        if let (Some(found), Some(shown)) = (&mut found, self.on_the_gauge()) {
            found.tokens = shown;
        }
        let answer = json!(ThreadContextClearResponse { cleared: found.is_some(), tokens_before: found.as_ref().map_or(0, |found| found.tokens) });
        let op = match self.op_ref(&req, Some(&answer)) {
            Ok(Some(op)) => op,
            Ok(None) => return self.fail_op(&req, tx, invalid("opId", "an operation id")),
            Err(error) => return self.fail_op(&req, tx, error),
        };
        let Some(Cleared { tokens, ratio, goal, start }) = found else {
            use mixdog_store::schema::record::{OpRecord, OpState};
            let record = Record::Op(OpRecord { op, state: OpState::Applied, at: self.deps.clock.now_ms(), detail: None });
            let reply = Effect::Reply { op: req.op, tx: Some(tx), value: answer };
            return self.accept_record(record, Class::Control, Display::None, Vec::new(), vec![reply]);
        };
        let row = json!({"kind":"contextCleared", "id":new_id(), "tokensBefore":tokens, "at":self.deps.clock.now_ms()});
        let replacement = start.into_iter().map(|row| (ItemId::from(new_id()), row)).collect();
        let change = ContextChange { replacement, row, first: true, reading: Some(Reading { ratio, tokens: None }) };
        let (ack, durable) = oneshot::channel();
        // The clear was the start the hooks were owed.
        self.start_owed = false;
        self.disarm_idle_prep();
        self.write_context_change(None, change, Effect::AfterPublish(ack), Some((op, goal.clone())));
        // The goal has its own store. Order its reset before any later goal command and keep turns behind the save.
        let (deps, thread) = (self.deps.clone(), self.id.clone());
        self.goal_call(Box::pin(async move {
            let result = async {
                durable.await.map_err(|_| CoreError::Internal { incident_id: "context-clear-commit".into() })??;
                if deps.cache_tail.loaded(thread.as_str()) {
                    deps.cache_tail.rebuilt(thread.as_str(), None, deps.clock.now_ms());
                }
                deps.side.forget(&thread, SideEnd::Transcript);
                deps.compaction.context_cleared(&thread);
                let current = retire_goal(&deps, &thread, goal.as_deref()).await;
                Ok((answer, current))
            }
            .await;
            JobDone::ContextCleared { op: req.op, tx, answer: result, hold }
        }));
    }

    /// The journal names the exact records to retire. A later goal or quota wait belongs to the new conversation.
    pub(super) fn recover_context_clear(&mut self) {
        let header = &self.projected.header;
        let quota = header.get("contextClearedQuota").and_then(Value::as_u64);
        let goal = header.get("contextClearedGoal").and_then(Value::as_str).map(str::to_owned);
        if quota.is_some() && quota == self.deps.quota.goals.entry_generation(self.id.as_str()) {
            self.supersede_quota_resume();
        }
        if let Some(goal) = goal {
            let (deps, thread) = (self.deps.clone(), self.id.clone());
            self.goal_call(Box::pin(async move { JobDone::GoalSeen(Some(retire_goal(&deps, &thread, Some(&goal)).await)) }));
        }
    }

    fn clear_header(&self, change: &mut HeaderChange, id: &str, now: i64) {
        let header = &self.projected.header;
        let env = self.deps.route_change.environment_reset(header);
        change.set.extend(env.set);
        change.unset.extend(env.unset);
        change.patch.extend(env.patch);
        for key in ["todo", super::super::skill_grants::USER_INVOKED_KEY, super::super::owner_opens::VISUAL_OPENS_KEY, PUT_BACK_AT] {
            if header.contains_key(key) {
                change.unset.push(key.into());
            }
        }
        super::super::session_title::context_cleared(header, change, id);
        let mut compaction = header.get("compaction").and_then(Value::as_object).cloned().unwrap_or_default();
        // The permission lifetime must change even for two clears in the same clock tick.
        let mark = compaction.get("lastClearAt").and_then(Value::as_i64).map_or(now, |old| now.max(old.saturating_add(1)));
        compaction.insert("lastStage".into(), json!("auto_clear"));
        compaction.insert("lastCheckedAt".into(), json!(now));
        compaction.insert("lastClearAt".into(), json!(mark));
        compaction.insert("lastClearCompactError".into(), Value::Null);
        change.set.insert("compaction".into(), Value::Object(compaction));
        change.set.insert("transcriptEpoch".into(), json!(id));
        change.set.insert("promptFoldPending".into(), json!(true));
        change.set.insert("compactionFoldPending".into(), json!(true));
        change.unset.retain(|key| !change.set.contains_key(key));
    }
}
