//! What has changed, in the order the app has to take it in, as edits of the lists it shows.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use coy_presentation::mirror::{Batch, Mirror, RowOp, coalesce, edits};
use coy_presentation::{Activity, ChangeReceiver, ContextUse, Queued, Route, Row};
use tokio::sync::watch;

use crate::connection::Inner;
use crate::{LinkState, Request, Session};

/// One edit of a list, to be made in the order they come.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit<T> {
    /// `remove` entries at `at` go, and `insert` comes in their place.
    Splice { at: usize, remove: usize, insert: Vec<T> },
    /// The entry at `at` says something else now.
    Replace { at: usize, item: T },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Link(LinkState),
    /// The list of sessions. `more` and `known` are those of [`crate::Sessions`].
    Sessions {
        edits: Vec<Edit<Session>>,
        more: bool,
        known: bool,
    },
    /// All that waits for the person now, in all sessions, the oldest first. It stays as it is while the connection is made again.
    Requests(Vec<Request>),
    /// An open conversation: its rows, and what stands around them when that has changed.
    Conversation {
        session: String,
        edits: Vec<Edit<Arc<Row>>>,
        state: Option<Box<ConversationState>>,
    },
    /// The conversation is not open any more, and nobody closed it here: the session was deleted or archived.
    ConversationEnded {
        session: String,
    },
    /// A message that was sent here comes back, for another device stopped its turn before anything came of it. It is in the
    /// conversation no more and belongs back into the field.
    GivenBack {
        session: String,
        text: String,
    },
}

/// What stands around the rows of an open conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversationState {
    pub title: String,
    pub working: bool,
    /// What the running turn is doing, for a line that says so.
    pub activity: Option<Activity>,
    /// The messages that wait for the running turn.
    pub queued: Vec<Queued>,
    /// The model that the next turn runs on.
    pub route: Option<Route>,
    pub context: Option<ContextUse>,
}

/// An open conversation as the app was last told of it.
#[derive(Default)]
struct Told {
    opening: u64,
    mirror: Mirror,
    state: Option<ConversationState>,
}

/// The one reader of what changes. A slow one loses nothing: what happened meanwhile comes as fewer, larger updates.
pub struct Updates {
    inner: Arc<Inner>,
    changes: ChangeReceiver,
    link: watch::Receiver<LinkState>,
    link_told: Option<LinkState>,
    sessions: Vec<Session>,
    sessions_told: Option<(bool, bool)>,
    requests: Vec<Request>,
    conversations: HashMap<String, Told>,
    ready: VecDeque<Update>,
}

impl Updates {
    pub(crate) fn new(inner: Arc<Inner>, changes: ChangeReceiver) -> Self {
        let link = inner.link.subscribe();
        // The first look tells how things stand, whether they have changed or not.
        inner.touched.notify_one();
        Self {
            inner,
            changes,
            link,
            link_told: None,
            sessions: Vec::new(),
            sessions_told: None,
            requests: Vec::new(),
            conversations: HashMap::new(),
            ready: VecDeque::new(),
        }
    }

    /// The next update; `None` once the connection is closed and that was told. Dropping the future loses nothing.
    pub async fn next(&mut self) -> Option<Update> {
        loop {
            if let Some(update) = self.ready.pop_front() {
                return Some(update);
            }
            if matches!(self.link_told, Some(LinkState::Closed(_))) {
                return None;
            }
            let batch = tokio::select! {
                Some(first) = self.changes.recv() => {
                    let mut queued = vec![first];
                    while let Some(more) = self.changes.try_recv() {
                        queued.push(more);
                    }
                    coalesce(queued)
                }
                _ = self.link.changed() => Batch::default(),
                () = self.inner.touched.notified() => Batch { lanes: true, approvals: true, ..Batch::default() },
            };
            self.look(&batch);
        }
    }

    fn look(&mut self, batch: &Batch) {
        self.look_at_conversations(batch);
        if batch.lanes || batch.approvals || batch.everything {
            self.look_at_lists();
        }
        let link = self.link.borrow_and_update().clone();
        if self.link_told.as_ref() != Some(&link) {
            self.link_told = Some(link.clone());
            self.ready.push_back(Update::Link(link));
        }
    }

    fn look_at_lists(&mut self) {
        let (sessions, requests) = self.inner.lists();
        let edits = edits(&self.sessions, &sessions.items, |a, b| a.id == b.id, PartialEq::eq);
        let edits = with_items(edits, &sessions.items);
        self.sessions = sessions.items;
        let around = (sessions.more, sessions.known);
        if !edits.is_empty() || self.sessions_told != Some(around) {
            self.sessions_told = Some(around);
            self.ready.push_back(Update::Sessions { edits, more: around.0, known: around.1 });
        }
        if requests != self.requests {
            self.requests.clone_from(&requests);
            self.ready.push_back(Update::Requests(requests));
        }
    }

    fn look_at_conversations(&mut self, batch: &Batch) {
        let (open, ended) = self.inner.conversations();
        for session in ended {
            self.conversations.remove(&session);
            self.ready.push_back(Update::ConversationEnded { session });
        }
        self.conversations.retain(|session, told| open.iter().any(|(open, opening)| open == session && *opening == told.opening));
        let model = &self.inner.model;
        for (session, opening) in open {
            let fresh = !self.conversations.contains_key(&session);
            let told = self.conversations.entry(session.clone()).or_insert_with(|| Told { opening, ..Told::default() });
            let ops = match batch.delta(&session) {
                _ if fresh => told.mirror.reorder(model.rows(&session)),
                Some(delta) => told.mirror.apply(model, &session, &delta),
                None => Vec::new(),
            };
            let state = (fresh || batch.lanes || batch.everything).then(|| self.inner.state_of(&session)).flatten();
            let state = state.filter(|state| told.state.as_ref() != Some(state));
            if state.is_some() {
                told.state.clone_from(&state);
            }
            if !ops.is_empty() || state.is_some() {
                let edits = with_items(ops, told.mirror.rows());
                self.ready.push_back(Update::Conversation { session: session.clone(), edits, state: state.map(Box::new) });
            }
            for text in self.inner.given_back(&session) {
                self.ready.push_back(Update::GivenBack { session: session.clone(), text });
            }
        }
    }
}

/// The edits with what they bring in, which stands in `list` as they leave it.
fn with_items<T: Clone>(ops: Vec<RowOp>, list: &[T]) -> Vec<Edit<T>> {
    let edit = |op| match op {
        RowOp::Splice { at, remove, insert } => Edit::Splice { at, remove, insert: list[at..at + insert].to_vec() },
        RowOp::Update(at) => Edit::Replace { at, item: list[at].clone() },
    };
    ops.into_iter().map(edit).collect()
}
