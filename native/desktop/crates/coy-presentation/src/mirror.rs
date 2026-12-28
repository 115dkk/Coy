//! From change sets to the edits of a list (ADR 0017, decisions 3 and 4).
//!
//! One foreground task receives the model's change sets. Each wakeup drains what is queued and [`coalesce`]s it into a
//! [`Batch`]; a transcript view then brings its [`Mirror`] up to date and gets back the [`RowOp`]s for its list. A
//! streamed delta names only its row, so only that row's view changes. Inserts, removals and resets re-read the
//! thread's order from the model (rows are shared by reference, nothing is cloned) and splice the list; when the
//! channel fell behind, its reset change set makes the same re-read, so a slow reader still lands on the model's
//! current state.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::{ChangeSet, PresentationModel, Row};

/// What one thread needs after a batch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadDelta {
    /// Rows came or went, or the order is void (a snapshot or an overflow): re-read the order.
    pub structure: bool,
    /// Rows whose content changed in place.
    pub updated: BTreeSet<String>,
}

/// Everything queued at one wakeup, merged.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    pub threads: BTreeMap<String, ThreadDelta>,
    /// A change set for every thread (the channel overflowed across more threads than it holds).
    pub everything: bool,
    pub lanes: bool,
    pub approvals: bool,
    /// How a run of ultracode stands.
    pub runs: bool,
    /// The threads whose side chat has changed.
    pub side_chats: BTreeSet<String>,
}

impl Batch {
    /// What `thread` must do: its own delta, or a full re-read when every thread changed.
    pub fn delta(&self, thread: &str) -> Option<ThreadDelta> {
        if self.everything {
            return Some(ThreadDelta { structure: true, updated: BTreeSet::new() });
        }
        self.threads.get(thread).cloned()
    }
}

pub fn coalesce(changes: impl IntoIterator<Item = ChangeSet>) -> Batch {
    let mut batch = Batch::default();
    for change in changes {
        batch.lanes |= change.lanes_changed;
        batch.approvals |= change.approvals_changed;
        batch.runs |= change.runs_changed;
        let Some(thread) = change.thread_id else {
            batch.everything = true;
            continue;
        };
        let structure = change.reset || !change.inserted.is_empty() || !change.removed.is_empty();
        if change.side_chat_changed {
            batch.side_chats.insert(thread.clone());
            // An answer beside the conversation comes in many pieces, and none of them has the conversation drawn anew.
            if !structure && change.updated.is_empty() {
                continue;
            }
        }
        let delta = batch.threads.entry(thread).or_default();
        delta.structure |= structure;
        delta.updated.extend(change.updated);
    }
    batch
}

/// One edit of a list of rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowOp {
    /// Replace `remove` rows at `at` with `insert` new ones (the mirror's rows `at..at + insert`).
    Splice { at: usize, remove: usize, insert: usize },
    /// The row at this index changed in place.
    Update(usize),
}

/// The edits that turn the list `old` into `next`: one splice of the part that differs, plus updates for the kept entries that
/// changed. `same` says whether two entries are the same one, `unchanged` whether it also says the same.
pub fn edits<T>(old: &[T], next: &[T], same: impl Fn(&T, &T) -> bool, unchanged: impl Fn(&T, &T) -> bool) -> Vec<RowOp> {
    let prefix = old.iter().zip(next).take_while(|(a, b)| same(a, b)).count();
    let room = old.len().min(next.len()) - prefix;
    let suffix = old.iter().rev().zip(next.iter().rev()).take(room).take_while(|(a, b)| same(a, b)).count();
    let mut ops = Vec::new();
    let remove = old.len() - prefix - suffix;
    let insert = next.len() - prefix - suffix;
    if remove > 0 || insert > 0 {
        ops.push(RowOp::Splice { at: prefix, remove, insert });
    }
    let kept = (0..prefix).map(|i| (i, i)).chain((0..suffix).map(|k| (old.len() - suffix + k, next.len() - suffix + k)));
    for (before, after) in kept {
        if !unchanged(&old[before], &next[after]) {
            ops.push(RowOp::Update(after));
        }
    }
    ops
}

/// A thread's rows in the order the view shows them, as the model shares them.
#[derive(Default)]
pub struct Mirror {
    rows: Vec<Arc<Row>>,
    index: HashMap<String, usize>,
}

impl Mirror {
    pub fn rows(&self) -> &[Arc<Row>] {
        &self.rows
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn ids(&self) -> Vec<&str> {
        self.rows.iter().map(|row| row.id()).collect()
    }

    /// Brings the mirror to the model's state for `thread` and says what changed.
    pub fn apply(&mut self, model: &PresentationModel, thread: &str, delta: &ThreadDelta) -> Vec<RowOp> {
        if !delta.structure {
            let mut ops = Vec::new();
            for id in &delta.updated {
                let Some(&at) = self.index.get(id) else {
                    // A row this mirror has not seen: the order moved under it, so re-read it.
                    return self.reorder(model.rows(thread));
                };
                match model.row(thread, id) {
                    Some(row) if !Arc::ptr_eq(&row, &self.rows[at]) => {
                        self.rows[at] = row;
                        ops.push(RowOp::Update(at));
                    }
                    Some(_) => {}
                    None => return self.reorder(model.rows(thread)),
                }
            }
            ops.sort_by_key(|op| match op {
                RowOp::Update(at) => *at,
                RowOp::Splice { at, .. } => *at,
            });
            return ops;
        }
        self.reorder(model.rows(thread))
    }

    /// Replaces the rows with `next` as the [`edits`] that make them of the old ones.
    pub fn reorder(&mut self, next: Vec<Arc<Row>>) -> Vec<RowOp> {
        let ops = edits(&self.rows, &next, |a, b| a.id() == b.id(), Arc::ptr_eq);
        self.index = next.iter().enumerate().map(|(at, row)| (row.id().to_owned(), at)).collect();
        self.rows = next;
        ops
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use mixdog_app_server_client::{
        ConnectOptions, Json, Target, connect,
        engine::Client,
        mock::{MockConn, MockNetwork},
    };
    use serde_json::json;
    use tokio::time::timeout;

    use super::*;
    use crate::{ChangeReceiver, NullReducer};

    const WAIT: Duration = Duration::from_secs(5);

    fn options() -> Json {
        serde_json::from_str(include_str!("../../../../../packages/protocol-client/conformance/options.json")).unwrap()
    }

    fn summary() -> Json {
        json!({"id":"t", "title":"Title","preview":"", "updatedAt":1,"messageCount":0,"cwd":"/w","classification":{},"projectPath":null})
    }

    async fn next(conn: &MockConn) -> Json {
        serde_json::from_str(&timeout(WAIT, conn.next_sent()).await.expect("outgoing frame")).unwrap()
    }

    async fn reply(conn: &MockConn, method: &str, result: Json) {
        let call = next(conn).await;
        assert_eq!(call["method"], method);
        conn.server_send(&json!({"id":call["id"],"result":result}));
    }

    struct Peer {
        conn: MockConn,
        _client: Arc<Client>,
        model: Arc<PresentationModel>,
        changes: ChangeReceiver,
        mirror: Mirror,
        seq: u64,
    }

    impl Peer {
        async fn open() -> Peer {
            let net = Arc::new(MockNetwork::default());
            let mut opts = ConnectOptions::new(Target { id: "local".into() }, net.clone(), serde_json::from_value(options()["clientInfo"].clone()).unwrap());
            opts.thread_reducer = Some(Arc::new(NullReducer));
            let connecting = tokio::spawn(connect(opts));
            let conn = timeout(WAIT, net.accept()).await.unwrap();
            let mut result = options()["initializeResult"].clone();
            result["serverInstanceId"] = json!("core");
            reply(&conn, "initialize", result).await;
            assert_eq!(next(&conn).await["method"], "initialized");
            let client = Arc::new(connecting.await.unwrap().unwrap());
            let (model, changes) = PresentationModel::new();
            model.attach_client(client.clone());
            let subscription = json!({"id":"s", "mode":"snapshot", "epoch":"e", "startSeq":1});
            reply(&conn, "app/subscribe", json!({"subscription":subscription})).await;
            reply(&conn, "thread/list", json!({"data":[]})).await;
            let (opened, _) = tokio::join!(model.open("t"), reply(&conn, "thread/resume", json!({"thread":summary(),"subscription":subscription})));
            opened.unwrap();
            Peer { conn, _client: client, model, changes, mirror: Mirror::default(), seq: 0 }
        }

        fn send(&mut self, method: &str, params: Json) {
            self.seq += 1;
            self.conn.server_send(&json!({"method":method, "feed":{"id":"t","epoch":"e","seq":self.seq}, "params":params}));
        }

        /// What the foreground task does at one wakeup: wait for a change, drain the queue, apply the batch.
        async fn wake(&mut self) -> (Batch, Vec<RowOp>) {
            let first = timeout(WAIT, self.changes.recv()).await.expect("a change").unwrap();
            let mut queued = vec![first];
            while let Some(more) = self.changes.try_recv() {
                queued.push(more);
            }
            let batch = coalesce(queued);
            let ops = batch.delta("t").map(|delta| self.mirror.apply(&self.model, "t", &delta)).unwrap_or_default();
            (batch, ops)
        }

        fn in_step(&self) -> bool {
            let model = self.model.rows("t");
            model.len() == self.mirror.len() && model.iter().zip(self.mirror.rows()).all(|(a, b)| Arc::ptr_eq(a, b))
        }
    }

    fn agent(id: &str, text: &str) -> Json {
        json!({"type":"agentMessage", "id":id, "text":text})
    }

    #[tokio::test]
    async fn deltas_touch_one_row_and_structure_splices() {
        let mut peer = Peer::open().await;
        let (batch, _) = peer.wake().await;
        assert!(batch.lanes, "opening the thread changed its lane");
        let user = json!({"type":"userMessage","id":"u","displayText":"hi","content":[],"countsForPromptHistory":true});
        peer.send("thread/snapshot", json!({"thread":summary(),"items":[user, agent("a", "he")]}));
        let (_, ops) = peer.wake().await;
        assert_eq!(ops, [RowOp::Splice { at: 0, remove: 0, insert: 2 }]);
        assert!(peer.in_step());
        let user_row = peer.mirror.rows()[0].clone();

        peer.send("item/agentMessage/delta", json!({"itemId":"a","delta":"llo"}));
        let (_, ops) = peer.wake().await;
        assert_eq!(ops, [RowOp::Update(1)], "a delta updates only its own row");
        assert!(Arc::ptr_eq(&user_row, &peer.mirror.rows()[0]));
        assert!(matches!(peer.mirror.rows()[1].as_ref(), Row::AgentMessage { text, .. } if text == "hello"));

        peer.send("item/started", json!({"item":{"type":"toolCall","id":"c","name":"bash","input":{"command":"ls"},"run":{}}}));
        let (_, ops) = peer.wake().await;
        assert_eq!(ops, [RowOp::Splice { at: 2, remove: 0, insert: 1 }]);
        assert_eq!(peer.mirror.ids(), ["u", "a", "c"]);

        peer.send("thread/historyReset", json!({"fromItemId":"u"}));
        let (_, ops) = peer.wake().await;
        assert_eq!(ops, [RowOp::Splice { at: 1, remove: 2, insert: 0 }]);
        assert!(peer.in_step());
    }

    #[tokio::test]
    async fn a_step_of_a_run_draws_only_the_card_of_the_run() {
        let mut peer = Peer::open().await;
        peer.wake().await;
        let meta = json!({"code":"ultracode", "missing":[], "runId":"ultra_1"});
        let call = json!({"type":"toolCall", "id":"c", "name":"ultracode", "input":{"action":"run"}, "meta":{"status":"completed"}, "run":{"toolMeta":meta, "result":"Started"}});
        peer.send("thread/snapshot", json!({"thread":summary(),"items":[agent("a", "one"), call, agent("b", "two")]}));
        peer.wake().await;
        let run = |running: u32| {
            json!({"threadId":"t", "run":{
                "id":"ultra_1", "name":"review", "description":"", "state":"running", "startedAt":1, "phases":[], "outputTokens":0, "log":[],
                "agents":{"queued":0, "running":running, "done":0, "failed":0, "kept":0},
            }})
        };
        peer.send("ultracode/run/updated", run(1));
        let (batch, ops) = peer.wake().await;
        assert!(batch.runs && batch.lanes, "the session works from now on");
        assert_eq!(ops, [RowOp::Update(1)]);
        peer.send("ultracode/run/updated", run(2));
        let (batch, ops) = peer.wake().await;
        assert!(batch.runs && !batch.lanes, "nothing else of the window goes by a step");
        assert_eq!(ops, [RowOp::Update(1)]);
    }

    #[tokio::test]
    async fn a_reader_that_fell_behind_lands_on_the_current_state() {
        let mut peer = Peer::open().await;
        peer.wake().await;
        peer.send("thread/snapshot", json!({"thread":summary(),"items":[agent("a", "")]}));
        peer.wake().await;
        // The reader sleeps through more change sets than the channel holds.
        for _ in 0..150 {
            peer.send("item/agentMessage/delta", json!({"itemId":"a","delta":"x"}));
        }
        peer.send("item/completed", json!({"item":agent("b", "tail")}));
        tokio::time::sleep(Duration::from_millis(300)).await;
        let (batch, ops) = peer.wake().await;
        assert!(batch.threads["t"].structure, "the overflow came as one reset");
        assert_eq!(ops.first(), Some(&RowOp::Splice { at: 1, remove: 0, insert: 1 }));
        assert!(peer.in_step());
        assert!(matches!(peer.mirror.rows()[0].as_ref(), Row::AgentMessage { text, .. } if text.len() == 150));
        assert!(peer.changes.try_recv().is_none());
    }

    #[test]
    fn batches_merge_per_thread() {
        let thread = |id: &str| ChangeSet { thread_id: Some(id.into()), ..ChangeSet::default() };
        let batch = coalesce([
            ChangeSet { updated: vec!["a".into()], ..thread("t") },
            ChangeSet { updated: vec!["a".into(), "b".into()], ..thread("t") },
            ChangeSet { inserted: vec!["c".into()], approvals_changed: true, ..thread("u") },
        ]);
        assert_eq!(batch.threads["t"], ThreadDelta { structure: false, updated: ["a".to_owned(), "b".to_owned()].into() });
        assert!(batch.threads["u"].structure && batch.approvals && !batch.lanes && !batch.everything);
        let all = coalesce([ChangeSet { reset: true, lanes_changed: true, ..ChangeSet::default() }]);
        assert!(all.everything && all.lanes);
        assert_eq!(all.delta("x"), Some(ThreadDelta { structure: true, updated: BTreeSet::new() }));
    }
}
