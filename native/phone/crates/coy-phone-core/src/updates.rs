//! What has changed, in the order the app has to take it in, as edits of the lists it shows.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use coy_presentation::cache::{CacheStatus, PromptCacheSettings};
use coy_presentation::mirror::{Batch, Mirror, RowOp, coalesce, edits};
use coy_presentation::{Activity, ChangeReceiver, Older, Queued, Route, Row, Steps, Stillness, WayOn};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::connection::Inner;
use crate::usage::now;
use crate::{Context, LinkState, Plan, Request, Session, SideInfo, SideItem, WaysOn};
use coy_presentation::{Progress, RunState};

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
    Hooks {
        target: crate::HookTarget,
        view: Box<crate::HookView>,
    },
    /// Only the changed exchanges cross the language boundary. The first update of a watch starts from an empty list.
    SideChat {
        session: String,
        reset: bool,
        edits: Vec<Edit<SideItem>>,
        info: Box<SideInfo>,
    },
    /// This belongs back in its own field even if the person has left the conversation.
    SideRefused {
        session: String,
        refused: coy_presentation::side_chat::Refused,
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
    pub goal: Option<crate::Goal>,
    pub undo: Option<crate::Undo>,
    pub title: String,
    /// A turn runs, or a compaction without one.
    pub working: bool,
    /// What the running turn is doing, for a line that says so.
    pub activity: Option<Activity>,
    /// The messages that wait for the running turn.
    pub queued: Vec<Queued>,
    /// The model that the next turn runs on.
    pub route: Option<Route>,
    /// `None` before the first reply.
    pub context: Option<Context>,
    /// As the core last said it, even after the time it names.
    pub cache: Option<CacheStatus>,
    pub cache_settings: Option<PromptCacheSettings>,
    /// What is left at the provider of the route.
    pub plan: Option<Plan>,
    /// None when the session cannot have ultracode.
    pub ultracode: Option<bool>,
    /// The stored record is damaged, and the conversation takes no message.
    pub damage: Option<Damage>,
    pub runs: Vec<Run>,
    /// `None` where the agent has set itself no steps.
    pub steps: Option<StepsNow>,
    /// How the turn that it ends with can go on, where a limit or an error has stopped it.
    pub ways_on: Option<WaysOn>,
    /// When the core goes on by itself with a turn that a limit has stopped (epoch ms).
    pub goes_on_at: Option<i64>,
    /// What there is before the first row.
    pub older: Older,
}

/// What is damaged in the stored record of a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Damage {
    /// The core can cut it off there. Otherwise the conversation can only be read, copied and deleted.
    pub repairable: bool,
    /// When the last message before the damage was written (epoch ms), where it is known.
    pub kept_until: Option<i64>,
}

/// The steps that the agent of a conversation has set itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepsNow {
    pub steps: Steps,
    /// Some are left and nobody has been at them for a while: it is to be said that the work has stopped.
    pub is_still: bool,
}

/// One line above the message field, for as long as the run goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub id: String,
    pub name: String,
    pub state: RunState,
    pub phase: Option<String>,
    pub done: u32,
    pub failed: u32,
    pub all: u32,
    /// When the run began (epoch ms).
    pub since: i64,
}

impl Run {
    pub(crate) fn of(run: &coy_presentation::Run) -> Self {
        let progress = Progress::of_run(run);
        let phase =
            run.phases.iter().find(|phase| Progress::of_phase(phase).working > 0).or_else(|| run.phases.iter().rev().find(|phase| !phase.agents.is_empty()));
        Self {
            id: run.id.clone(),
            name: run.name.clone(),
            state: run.state,
            phase: phase.map(|p| p.title.clone()).filter(|t| !t.trim().is_empty()),
            done: progress.done,
            failed: progress.failed,
            all: progress.all,
            since: run.started_at,
        }
    }
}

/// An open conversation as the app was last told of it.
#[derive(Default)]
struct Told {
    opening: u64,
    mirror: Mirror,
    state: Option<ConversationState>,
    side: Option<(Vec<SideItem>, SideInfo)>,
    still: Stillness,
    /// When the limit starts anew that it waits for a press to go on after: then it offers something else.
    resets: Option<Instant>,
}

/// A little after the limit has started anew, for clocks that are not alike.
const AFTER: Duration = Duration::from_millis(500);

/// When a limit starts anew that one of the ways on names.
fn resets(state: &ConversationState) -> Option<Instant> {
    let ways = state.ways_on.iter().flat_map(|on| &on.ways);
    let at = ways.filter_map(|way| if let WayOn::WhenReset(at) = way { Some(*at) } else { None }).min()?;
    Some(Instant::now() + Duration::from_millis(u64::try_from(at - now()).unwrap_or_default()) + AFTER)
}

/// The one reader of what changes. A slow one loses nothing: what happened meanwhile comes as fewer, larger updates.
pub struct Updates {
    inner: Arc<Inner>,
    changes: ChangeReceiver,
    link: watch::Receiver<LinkState>,
    computer_update: watch::Receiver<Option<crate::ComputerUpdate>>,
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
        let computer_update = inner.computer_update.subscribe();
        // The first look tells how things stand, whether they have changed or not.
        inner.touched.notify_one();
        Self {
            inner,
            changes,
            link,
            computer_update,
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
            let due = self.next_look();
            let batch = tokio::select! {
                Some(first) = self.changes.recv() => {
                    let mut queued = vec![first];
                    while let Some(more) = self.changes.try_recv() {
                        queued.push(more);
                    }
                    coalesce(queued)
                }
                _ = self.link.changed() => Batch { lanes: true, ..Batch::default() },
                _ = self.computer_update.changed() => {
                    self.look_at_link();
                    continue;
                }
                () = self.inner.hook_changed.notified() => {
                    self.ready.extend(self.inner.take_hooks());
                    continue;
                }
                () = self.inner.side_changed.notified() => {
                    self.look_at_side_chats(None);
                    self.look_at_link();
                    continue;
                }
                () = self.inner.touched.notified() => Batch { lanes: true, approvals: true, ..Batch::default() },
                // Nothing comes from the core when nobody is at the steps, nor when a limit starts anew.
                () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => Batch { lanes: true, ..Batch::default() },
            };
            self.look(&batch);
        }
    }

    /// When there is something else to be said of a conversation although nothing changes: its work is to be said to have stopped, or the limit
    /// that it has run into starts anew.
    fn next_look(&self) -> Option<Instant> {
        let now = Instant::now().into_std();
        self.conversations.values().flat_map(|told| told.still.due(now).map(Instant::from_std).into_iter().chain(told.resets)).min()
    }

    /// The name of a provider as the person knows it, for a row that is about one.
    pub fn provider_name(&self, id: &str) -> Option<String> {
        self.inner.provider_name(id)
    }

    fn look(&mut self, batch: &Batch) {
        self.look_at_conversations(batch);
        let all = batch.everything || batch.lanes;
        if all || !batch.side_chats.is_empty() {
            self.look_at_side_chats((!all).then_some(batch));
        }
        if batch.lanes || batch.approvals || batch.everything {
            self.look_at_lists();
        }
        self.look_at_link();
    }

    fn look_at_link(&mut self) {
        let link = self.inner.reported_link(&self.link.borrow_and_update());
        // The last send may still be handing its words back. Its completion wakes this reader even on a closed link.
        if matches!(link, LinkState::Closed(_)) && !self.inner.side_settled() {
            return;
        }
        if self.link_told.as_ref() != Some(&link) {
            self.link_told = Some(link.clone());
            self.ready.push_back(Update::Link(link));
        }
    }

    fn look_at_side_chats(&mut self, batch: Option<&Batch>) {
        for (session, told) in &mut self.conversations {
            if batch.is_some_and(|batch| !batch.side_chats.contains(session)) {
                continue;
            }
            let Some((fresh, items, info)) = self.inner.side(session) else {
                told.side = None;
                continue;
            };
            let before = told.side.as_ref().filter(|_| !fresh);
            let edits = edits_of(before.map_or(&[], |(items, _)| items.as_slice()), &items, |a, b| a.exchange.id == b.exchange.id);
            if !edits.is_empty() || before.is_none_or(|(_, old)| old != &info) {
                self.ready.push_back(Update::SideChat { session: session.clone(), reset: before.is_none(), edits, info: Box::new(info.clone()) });
                told.side = Some((items, info));
            }
        }
        for (session, refused) in self.inner.take_side_refused() {
            self.ready.push_back(Update::SideRefused { session, refused });
        }
    }

    fn look_at_lists(&mut self) {
        let (sessions, requests) = self.inner.lists();
        let edits = edits_of(&self.sessions, &sessions.items, |a, b| a.id == b.id);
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
            // The end of a turn may come before or after the word that nothing goes on any more.
            let structure = batch.delta(&session).is_some_and(|delta| delta.structure);
            let ops = match batch.delta(&session) {
                _ if fresh => told.mirror.reorder(model.rows(&session)),
                Some(mut delta) => {
                    // Desktop cards carry a copy of the run, and of how far each file is that was sent to a phone. Here these belong to the strip
                    // and to the list of files.
                    if !delta.structure {
                        delta.updated.retain(|id| {
                            let Some(next) = model.row(&session, id).filter(|row| (batch.runs && row.run().is_some()) || row.sent().is_some()) else {
                                return true;
                            };
                            let Some(previous) = told.mirror.rows().iter().find(|row| row.id() == id) else { return true };
                            let mut shown = (*next).clone();
                            if let Row::ToolCall { card, .. } = &mut shown {
                                if batch.runs {
                                    card.run = previous.run().cloned().map(Box::new);
                                }
                                if let Some(sent) = previous.sent() {
                                    card.sent = Some(Box::new(sent.clone()));
                                }
                            }
                            &shown != previous.as_ref()
                        });
                    }
                    told.mirror.apply(model, &session, &delta)
                }
                None => Vec::new(),
            };
            let mut state = (fresh || structure || batch.lanes || batch.runs || batch.everything).then(|| self.inner.state_of(&session)).flatten();
            if let Some(state) = &mut state {
                let now = Instant::now().into_std();
                told.still.follow(state.steps.as_ref().map(|now| now.steps.pace), now);
                if let Some(steps) = &mut state.steps {
                    steps.is_still = told.still.is_still(now);
                }
                told.resets = resets(state);
            }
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

/// The edits that turn `before` into `next`. `same`: two entries are the same one, whatever they say.
pub(crate) fn edits_of<T: Clone + PartialEq>(before: &[T], next: &[T], same: impl Fn(&T, &T) -> bool) -> Vec<Edit<T>> {
    with_items(edits(before, next, same, PartialEq::eq), next)
}

/// The edits with what they bring in, which stands in `list` as they leave it.
fn with_items<T: Clone>(ops: Vec<RowOp>, list: &[T]) -> Vec<Edit<T>> {
    let edit = |op| match op {
        RowOp::Splice { at, remove, insert } => Edit::Splice { at, remove, insert: list[at..at + insert].to_vec() },
        RowOp::Update(at) => Edit::Replace { at, item: list[at].clone() },
    };
    ops.into_iter().map(edit).collect()
}
