//! Typed desktop state over the client's ordered feeds (ADR 0017).
//!
//! Use `NullReducer` in the connection options. Keep the client alive, call `attach_client` on its Tokio runtime,
//! then `open` the threads of interest. A foreground reader can await `ChangeReceiver::recv` on any executor.

pub mod asking;
pub mod cache;
mod changes;
pub mod compaction;
pub mod computer_update;
mod context_edit;
mod diff;
pub mod file_links;
mod goal;
pub mod hooks;
mod jobs;
pub mod limits;
pub mod listing;
pub mod mirror;
pub mod models;
pub mod prompt;
pub mod reading;
pub mod rewind;
mod rows;
pub mod search;
pub mod sender;
mod sent_files;
mod session_call;
mod sessions;
pub mod settings;
pub mod side_chat;
mod size;
pub use size::size;
pub mod skill_names;
pub mod start_context;
mod step_list;
pub mod steps;
pub mod turns;
pub mod typed_marks;
mod ultracode;
mod ways_on;

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak},
};

use indexmap::IndexMap;
use mixdog_app_protocol::v2::cache::CacheStatus;
use mixdog_app_protocol::v2::files::{FileNews, FilesListResponse};
use mixdog_app_protocol::v2::reach::ReachState;
use mixdog_app_protocol::v2::shell_prompt::ShellPromptReplyResponse;
use mixdog_app_protocol::v2::side_chat::SideChatUpdatedNotification;
use mixdog_app_protocol::v2::thread::{PendingUndoState, ThreadDamage, ThreadListResponse};
use mixdog_app_protocol::v2::ultracode::UltracodeListResponse;
use mixdog_app_server_client::{
    ClientError, ClientEvent, ConnectionStatus, FeedStamp, Json, ProtocolClient, ProtocolClientExt, ReplyAddress, RequestId, ResumeWindow, RpcNotification,
    ServerRequest, ServerRequestAnswer, StoreChange, ThreadId, ThreadObserver, ThreadReducer, engine::Client,
};
use mixdog_protocol::{SectionName, ThreadStatus, ThreadSummary, ToolApprovalDecision};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;

use asking::{CommandReply, ShellPrompt};
pub use changes::{ChangeReceiver, ChangeSet};
pub use context_edit::{ContextEdit, TakenOut};
pub use diff::{DiffFile, DiffScope};
pub use goal::{GoalState, SessionGoal};
pub use jobs::{Agent, Job, JobState};
use rows::Transcript;
pub use rows::{Failure, Notice, Older, Remedy, Row, RowMeta, SessionChange, Tone, ToolCard, ToolFile};
use sent_files::Deliveries;
pub use sent_files::{Door, FileAct, FileFailure, SentCard, SentFile, Standing, WaitsFor};
use sessions::Pending;
pub use sessions::{Activity, Approval, ApprovalKind, Choice, ContextUse, FromPage, HandOver, HandedBack, Lane, Question, Queued, Route};
pub use step_list::{AgentSteps, HowFar, Pace, STANDS_STILL, Step, StepCount, StepList, StepPhase, StepState, Steps, Stillness};
use ultracode::Runs;
pub use ultracode::{
    Progress, Run, RunAgent, RunAgentState, RunCard, RunFailure, RunFiles, RunPart, RunPhase, RunState, agent_failure, agent_rank, foremost, phase_rank,
    took_ms,
};
pub use ways_on::{Around, PASSING, Plan, Refused, Spent, Stop, StoppedBy, WayOn, last_stop, still_spent};

/// The most of an earlier part of a conversation that is read at once.
const OLDER_BYTES: u32 = 1024 * 1024;

/// The observer owns the rows; the client need only remember each feed's position.
pub struct NullReducer;

impl ThreadReducer for NullReducer {
    fn initial(&self, _: &Json) -> Json {
        Json::Null
    }
    fn apply(&self, _: &Json, _: &RpcNotification) -> Json {
        Json::Null
    }
}

#[derive(Default)]
struct State {
    threads: HashMap<String, Transcript>,
    lanes: IndexMap<String, Lane>,
    /// The lanes that went because the core has nothing in them to list, until somebody has asked.
    unlisted: HashSet<String>,
    routes: HashMap<String, Route>,
    activities: HashMap<String, Activity>,
    queues: HashMap<String, Vec<Queued>>,
    contexts: HashMap<String, ContextUse>,
    chosen_windows: HashMap<String, i64>,
    caches: HashMap<String, CacheStatus>,
    goals: HashMap<String, SessionGoal>,
    plans: HashMap<String, Plan>,
    step_lists: HashMap<String, Arc<StepList>>,
    /// The agents that work beside each thread's own.
    agents: HashMap<String, Arc<Vec<AgentSteps>>>,
    handed_back: HashMap<String, Vec<HandedBack>>,
    undos: HashMap<String, Arc<PendingUndoState>>,
    /// By the session that conducts them. A session need not be open for that: one of its agents may be.
    runs: HashMap<String, Runs>,
    /// The chats beside the threads, those of threads that are not open among them once somebody has asked for one.
    side_chats: HashMap<String, side_chat::Talk>,
    /// Whether ultracode is on, for the threads that can have it.
    ultracode_on: HashMap<String, bool>,
    /// The threads whose stored record is damaged.
    damages: HashMap<String, ThreadDamage>,
    /// The files on their way to the phones, whichever conversation sent them.
    deliveries: Deliveries,
    pending: Pending,
    /// The commands that wait for a person, whichever conversation they run in.
    asking: Vec<Arc<ShellPrompt>>,
}

impl State {
    /// The core tells that a conversation is in the list no more. One that the person has deleted or put away is not said to be empty, also
    /// when that was told first.
    fn left(&mut self, thread_id: &str, method: &str) {
        if method != "thread/unlisted" {
            self.unlisted.remove(thread_id);
        } else if self.lanes.contains_key(thread_id) {
            self.unlisted.insert(thread_id.into());
        }
    }

    /// Whether what the thread's turn does has changed.
    fn set_activity(&mut self, thread_id: &str, activity: Option<Activity>) -> bool {
        if self.activities.get(thread_id) == activity.as_ref() {
            return false;
        }
        match activity {
            Some(activity) => self.activities.insert(thread_id.into(), activity),
            None => self.activities.remove(thread_id),
        };
        true
    }

    /// Whether how full the thread's context is has changed.
    fn set_context(&mut self, thread_id: &str, context: Option<ContextUse>) -> bool {
        if self.contexts.get(thread_id) == context.as_ref() {
            return false;
        }
        match context {
            Some(context) => self.contexts.insert(thread_id.into(), context),
            None => self.contexts.remove(thread_id),
        };
        true
    }

    /// Whether the size that was chosen for the thread's context has changed.
    fn set_chosen_window(&mut self, thread_id: &str, tokens: Option<i64>) -> bool {
        let held = match tokens {
            Some(tokens) => self.chosen_windows.insert(thread_id.into(), tokens),
            None => self.chosen_windows.remove(thread_id),
        };
        held != tokens
    }

    /// Whether what is known of the thread's prompt cache has changed.
    fn set_cache(&mut self, thread_id: &str, cache: Option<CacheStatus>) -> bool {
        if self.caches.get(thread_id) == cache.as_ref() {
            return false;
        }
        match cache {
            Some(cache) => self.caches.insert(thread_id.into(), cache),
            None => self.caches.remove(thread_id),
        };
        true
    }

    /// Whether what the thread works towards, or how that stands, has changed.
    fn set_goal(&mut self, thread_id: &str, goal: Option<SessionGoal>) -> bool {
        if self.goals.get(thread_id) == goal.as_ref() {
            return false;
        }
        match goal {
            Some(goal) => self.goals.insert(thread_id.into(), goal),
            None => self.goals.remove(thread_id),
        };
        true
    }

    /// Whether the core plans to go on in the thread by itself, or at another time than it did.
    fn set_plan(&mut self, thread_id: &str, plan: Option<Plan>) -> bool {
        let held = match plan {
            Some(plan) => self.plans.insert(thread_id.into(), plan),
            None => self.plans.remove(thread_id),
        };
        held != plan
    }

    /// Whether the steps that the thread's agent has set itself, or how they stand, have changed.
    fn set_steps(&mut self, thread_id: &str, list: Option<StepList>) -> bool {
        if self.step_lists.get(thread_id).map(|held| held.as_ref()) == list.as_ref() {
            return false;
        }
        match list {
            Some(list) => self.step_lists.insert(thread_id.into(), Arc::new(list)),
            None => self.step_lists.remove(thread_id),
        };
        true
    }

    /// Whether other agents work beside the thread's own, or one of them has come further. The core tells of them with everything they do.
    fn set_agents(&mut self, thread_id: &str, agents: Vec<AgentSteps>) -> bool {
        if self.agents.get(thread_id).map_or(&[][..], |held| held) == agents {
            return false;
        }
        self.agents.insert(thread_id.into(), Arc::new(agents));
        true
    }

    /// An open thread as it stands now.
    fn lane(&self, lane: &Lane) -> Lane {
        let mut lane = lane.clone();
        // A run goes on after the turn that started it, and the session's status knows only turns.
        lane.working |= self.runs.get(&lane.thread_id).is_some_and(Runs::go_on);
        lane.awaiting_question |= self.asking.iter().any(|prompt| asking::is_asked_in(prompt, &lane.thread_id));
        self.pending.overlay(lane)
    }

    /// Whether the undo of a part of the thread's conversation has come, gone on or gone.
    fn set_undo(&mut self, thread_id: &str, value: &Json) -> bool {
        let undo = PendingUndoState::deserialize(value).ok();
        if self.undos.get(thread_id).map(|held| held.as_ref()) == undo.as_ref() {
            return false;
        }
        match undo {
            Some(undo) => self.undos.insert(thread_id.into(), Arc::new(undo)),
            None => self.undos.remove(thread_id),
        };
        true
    }

    /// Whether the thread's switch for ultracode has moved, or come or gone.
    fn set_ultracode(&mut self, thread_id: &str, on: Option<bool>) -> bool {
        let before = match on {
            Some(on) => self.ultracode_on.insert(thread_id.into(), on),
            None => self.ultracode_on.remove(thread_id),
        };
        before != on
    }

    /// Whether the thread's record has been found damaged, or is whole again.
    fn set_damage(&mut self, thread_id: &str, damage: Option<ThreadDamage>) -> bool {
        let before = match damage {
            Some(damage) => self.damages.insert(thread_id.into(), damage),
            None => self.damages.remove(thread_id),
        };
        before != damage
    }

    /// Whether what waits in the thread has changed.
    fn set_queue(&mut self, thread_id: &str, queue: Vec<Queued>) -> bool {
        if self.queues.get(thread_id).map_or(&[][..], Vec::as_slice) == queue {
            return false;
        }
        self.queues.insert(thread_id.into(), queue);
        true
    }

    /// Says that a thread's runs of ultracode have changed: `went_on` is whether one of them did before.
    fn runs_changed(&mut self, thread_id: &str, went_on: bool, change: &mut ChangeSet) {
        let Some(runs) = self.runs.get(thread_id) else { return };
        change.runs_changed = true;
        change.lanes_changed |= went_on != runs.go_on() && self.lanes.contains_key(thread_id);
        if let Some(thread) = self.threads.get_mut(thread_id) {
            change.updated.extend(thread.follow_runs(Some(runs)));
        }
    }

    /// Hands what is known of the files on their way to the cards that show them. A file that no card shows changes nothing.
    fn deliveries_changed(&mut self) -> Vec<ChangeSet> {
        let deliveries = &self.deliveries;
        let changes = self.threads.iter_mut().map(|(id, thread)| ChangeSet { updated: thread.follow_deliveries(deliveries), ..ChangeSet::thread(id) });
        changes.filter(|change| !change.updated.is_empty()).collect()
    }

    /// Whether the core gives prompts back. The thread holds the last hand-back alone, and for good: those before it are kept
    /// here until they are taken, and a snapshot repeats one that was.
    fn hand_back(&mut self, thread_id: &str, value: &Json) -> bool {
        let Ok(prompt) = HandedBack::deserialize(value) else { return false };
        self.handed_back.entry(thread_id.into()).or_default().push(prompt);
        true
    }
}

/// The client owns its observer, so its observer must not own the client. Never call the client under `state`:
/// folds take the client's lock first and then `state`.
pub struct PresentationModel {
    state: Mutex<State>,
    changes: changes::Changes,
    client: OnceLock<Weak<dyn ProtocolClient>>,
}

impl PresentationModel {
    pub fn new() -> (Arc<Self>, ChangeReceiver) {
        let (changes, receiver) = changes::channel();
        (Arc::new(Self { state: Mutex::default(), changes, client: OnceLock::new() }), receiver)
    }

    /// A fold that panicked leaves what it had folded, and the window goes on with that: the next snapshot puts it right.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn rows(&self, thread_id: &str) -> Vec<Arc<Row>> {
        self.state().threads.get(thread_id).map(|t| t.rows().values().cloned().collect()).unwrap_or_default()
    }

    pub fn row(&self, thread_id: &str, item_id: &str) -> Option<Arc<Row>> {
        self.state().threads.get(thread_id)?.rows().get(item_id).cloned()
    }

    pub fn lanes(&self) -> Vec<Lane> {
        let state = self.state();
        state.lanes.values().map(|lane| state.lane(lane)).collect()
    }

    pub fn approvals(&self) -> Vec<Approval> {
        self.state().pending.list()
    }

    /// The route of an open thread; a change of it comes as `lanes_changed`.
    /// The commands that wait for an answer, in the order they asked.
    pub fn asking(&self) -> Vec<Arc<ShellPrompt>> {
        self.state().asking.clone()
    }

    pub fn route(&self, thread_id: &str) -> Option<Route> {
        self.state().routes.get(thread_id).cloned()
    }

    /// What the running turn of an open thread is doing, `None` while none runs; a change of it comes as `lanes_changed`.
    pub fn activity(&self, thread_id: &str) -> Option<Activity> {
        self.state().activities.get(thread_id).cloned()
    }

    /// The prompts that wait for the running turn of an open thread; a change of them comes as `lanes_changed`.
    pub fn queued(&self, thread_id: &str) -> Vec<Queued> {
        self.state().queues.get(thread_id).cloned().unwrap_or_default()
    }

    /// The undo of a part of an open thread's conversation: one that goes on or needs the person, then what came of it, until the
    /// next turn starts. A change of it comes as `lanes_changed`.
    pub fn undo(&self, thread_id: &str) -> Option<Arc<PendingUndoState>> {
        self.state().undos.get(thread_id).cloned()
    }

    /// How full the context of an open thread is; a change of it comes as `lanes_changed`.
    pub fn context(&self, thread_id: &str) -> Option<ContextUse> {
        self.state().contexts.get(thread_id).copied()
    }

    /// The size of the context that an open thread goes on with, in tokens. The core's next turn takes it: until then the size that
    /// [`Self::context`] has may be another. A change of it comes as `lanes_changed`.
    pub fn chosen_window(&self, thread_id: &str) -> Option<i64> {
        self.state().chosen_windows.get(thread_id).copied()
    }

    /// Until when the provider holds the prompt cache of an open thread, as the core last said it: time passes without a word of it.
    /// `None` for an older core, and while nothing was sent. A change of it comes as `lanes_changed`.
    pub fn cache(&self, thread_id: &str) -> Option<CacheStatus> {
        self.state().caches.get(thread_id).cloned()
    }

    /// What an open thread works towards; a change of it comes as `lanes_changed`.
    pub fn goal(&self, thread_id: &str) -> Option<SessionGoal> {
        self.state().goals.get(thread_id).cloned()
    }

    /// When the core goes on by itself with the turn of an open thread that a limit has stopped; a change of it comes as `lanes_changed`. `None` where it
    /// plans nothing. Of a thread that is not open the core does not say it.
    pub fn plan(&self, thread_id: &str) -> Option<Plan> {
        self.state().plans.get(thread_id).copied()
    }

    /// The steps that the agent of an open thread has set itself, and how far it is with them; a change of it comes as `lanes_changed`. `None`
    /// where it has none.
    pub fn steps(&self, thread_id: &str) -> Option<Steps> {
        let state = self.state();
        let list = state.step_lists.get(thread_id)?;
        let lane = state.lanes.get(thread_id).map(|lane| state.lane(lane));
        let works = lane.as_ref().is_some_and(|lane| lane.working) || state.activities.contains_key(thread_id);
        let waits = lane.is_some_and(|lane| lane.awaiting_approval || lane.awaiting_question);
        Steps::of(list, &state.agents.get(thread_id).cloned().unwrap_or_default(), works, waits)
    }

    /// Whether ultracode is on in an open thread, `None` for one that cannot have it; a change of it comes as `lanes_changed`.
    pub fn ultracode(&self, thread_id: &str) -> Option<bool> {
        self.state().ultracode_on.get(thread_id).copied()
    }

    /// What is damaged in the stored record of an open thread, which takes no message then; a change of it comes as `lanes_changed`.
    pub fn damage(&self, thread_id: &str) -> Option<ThreadDamage> {
        self.state().damages.get(thread_id).copied()
    }

    /// The prompts that the core has given back in an open thread since this was last asked, whoever sent them; that there are
    /// some comes as `lanes_changed`.
    pub fn take_handed_back(&self, thread_id: &str) -> Vec<HandedBack> {
        self.state().handed_back.remove(thread_id).unwrap_or_default()
    }

    /// Whether a lane that is gone went because nothing is left in the conversation: its only prompt was given back. The core still has it,
    /// but lists it nowhere. It is said once.
    pub fn take_unlisted(&self, thread_id: &str) -> bool {
        self.state().unlisted.remove(thread_id)
    }

    /// The runs of ultracode that a thread conducts, oldest first; a change of them comes as `runs_changed`.
    pub fn runs(&self, thread_id: &str) -> Vec<Arc<Run>> {
        self.state().runs.get(thread_id).map(Runs::list).unwrap_or_default()
    }

    /// The run that an agent's session works for, and the thread that conducts it, when that thread's runs are known.
    pub fn run_of(&self, agent_session: &str) -> Option<(String, Arc<Run>)> {
        let state = self.state();
        state.runs.iter().find_map(|(thread, runs)| {
            let works = |run: &Arc<Run>| {
                run.phases.iter().flat_map(|phase| &phase.agents).any(|agent| agent.session_id.as_ref().is_some_and(|id| id.0 == agent_session))
            };
            Some((thread.clone(), runs.list().into_iter().find(works)?))
        })
    }

    /// Asks for the runs that a thread conducts. The feed tells only of what they do from now on, so this is to be asked when a
    /// thread is opened and whenever the link has come back.
    pub async fn list_runs(&self, thread_id: &str) -> Result<(), ClientError> {
        let client = self.client()?;
        let asked = self.state().runs.entry(thread_id.into()).or_default().ask();
        let answer: UltracodeListResponse = client.call_typed("ultracode/list", &json!({ "threadId": thread_id }), Default::default()).await?;
        let mut state = self.state();
        // The thread may have been closed meanwhile.
        let Some(runs) = state.runs.get_mut(thread_id) else { return Ok(()) };
        let went_on = runs.go_on();
        if runs.answer(asked, answer.runs) {
            let mut change = ChangeSet::thread(thread_id);
            state.runs_changed(thread_id, went_on, &mut change);
            self.changes.send(change);
        }
        Ok(())
    }

    /// Asks how the files stand that were sent to the phones, and whether the phones are there: once for all the cards. The core tells
    /// only of what changes from now on, so this is to be asked when the client is connected and whenever the link has come back.
    pub async fn list_files(&self) -> Result<(), ClientError> {
        let client = self.client()?;
        let (files, phones) = {
            let deliveries = &mut self.state().deliveries;
            (deliveries.transfers.ask(), deliveries.phones.ask())
        };
        let answer: Result<ReachState, _> = client.call_typed("reach/read", &json!({}), Default::default()).await;
        let answer = answer.map(|reach| self.delivered(|deliveries| deliveries.phones.answer(phones, reach)));
        let listed: FilesListResponse = client.call_typed("files/list", &json!({}), Default::default()).await?;
        self.delivered(|deliveries| deliveries.transfers.answer(files, listed.transfers));
        answer
    }

    /// Takes over what the core has said of the files and the phones. `news` answers whether it is any.
    fn delivered(&self, news: impl FnOnce(&mut Deliveries) -> bool) {
        let mut state = self.state();
        if news(&mut state.deliveries) {
            state.deliveries_changed().into_iter().for_each(|change| self.changes.send(change));
        }
    }

    fn client(&self) -> Result<Arc<dyn ProtocolClient>, ClientError> {
        self.client.get().and_then(Weak::upgrade).ok_or(ClientError::ClientClosed)
    }

    /// Install the observer and attach. Prefer this for the concrete client: `pending_replies` also provides
    /// the original socket addresses for requests received before attachment or during an event overrun.
    pub fn attach_client(self: &Arc<Self>, client: Arc<Client>) {
        client.set_thread_observer(Some(self.clone()));
        let concrete = Arc::downgrade(&client);
        self.start(client, Some(concrete));
    }

    /// Call once on the client's runtime, after installing the observer. Keep a strong client handle.
    /// A trait object lists held requests without their reply addresses. Those are read-only until redelivered.
    pub fn attach(self: &Arc<Self>, client: Arc<dyn ProtocolClient>) {
        self.start(client, None);
    }

    fn start(self: &Arc<Self>, client: Arc<dyn ProtocolClient>, concrete: Option<Weak<Client>>) {
        assert!(self.client.set(Arc::downgrade(&client)).is_ok(), "already attached");
        self.hear_commands(&*client);
        let mut events = client.events();
        self.sync_pending(&*client, concrete.as_ref());
        let model = Arc::downgrade(self);
        // The list may have many pages. Never hold up a prompt or a resolution while waiting on it.
        let mut listing = self.refresh_in_background(true);
        tokio::spawn(async move {
            loop {
                let event = events.recv().await;
                let Some(model) = model.upgrade() else { break };
                match event {
                    Ok(ClientEvent::ServerRequest(request, address)) => model.request(&request, Some(address)),
                    Ok(ClientEvent::ServerRequestResolved(params)) => model.resolve(&params.request_id),
                    Ok(ClientEvent::Notification(n)) => model.app_event(&n),
                    Ok(ClientEvent::Status(ConnectionStatus::Ready { .. })) | Err(RecvError::Lagged(_)) => {
                        let Ok(client) = model.client() else { break };
                        model.side_chats_may_have_moved();
                        model.sync_pending(&*client, concrete.as_ref());
                        listing.abort();
                        listing = model.refresh_in_background(false);
                    }
                    Ok(ClientEvent::SubscriptionLost { thread_id, .. }) if thread_id == mixdog_app_server_client::APP_FEED_ID => {
                        listing.abort();
                        listing = model.refresh_in_background(true);
                    }
                    Ok(ClientEvent::Status(ConnectionStatus::Reconnecting { .. })) => {
                        model.clear_pending();
                        model.set_asking(Vec::new());
                    }
                    Ok(ClientEvent::Status(ConnectionStatus::Closed { .. })) | Err(RecvError::Closed) => {
                        model.clear_pending();
                        model.set_asking(Vec::new());
                        break;
                    }
                    _ => {}
                }
            }
            listing.abort();
        });
    }

    /// Follows the section that holds the commands which wait. The store tells of it, and not the events.
    fn hear_commands(self: &Arc<Self>, client: &dyn ProtocolClient) {
        let mut stored = client.store().subscribe();
        let model = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                match stored.recv().await {
                    Ok(StoreChange::Section { section: SectionName::ShellPrompts, .. }) | Err(RecvError::Lagged(_)) => {}
                    Ok(_) => continue,
                    Err(RecvError::Closed) => break,
                }
                let Some(model) = model.upgrade() else { break };
                let Ok(client) = model.client() else { break };
                model.set_asking(asking::read(&*client.store()));
            }
        });
    }

    fn set_asking(&self, asking: Vec<Arc<ShellPrompt>>) {
        let mut state = self.state();
        if state.asking == asking {
            return;
        }
        let before = std::mem::replace(&mut state.asking, asking);
        let moved = before.iter().filter(|prompt| !state.asking.contains(prompt)).chain(state.asking.iter().filter(|prompt| !before.contains(prompt)));
        let threads: HashSet<&str> =
            moved.flat_map(|prompt| [Some(&prompt.thread_id), prompt.origin_thread_id.as_ref()]).flatten().map(ThreadId::as_str).collect();
        for id in threads {
            self.changes.send(ChangeSet { lanes_changed: state.lanes.contains_key(id), approvals_changed: true, ..ChangeSet::thread(id) });
        }
    }

    /// Tells a command what the person says. It counts when the outcome is `accepted`: otherwise the question had ended before, and the
    /// answer says how.
    pub async fn reply_to_command(&self, prompt_id: &str, reply: &CommandReply) -> Result<ShellPromptReplyResponse, ClientError> {
        asking::reply(&*self.client()?, prompt_id, reply).await
    }

    fn refresh_in_background(self: &Arc<Self>, subscribe: bool) -> tokio::task::JoinHandle<()> {
        let model = self.clone();
        tokio::spawn(async move {
            if subscribe && let Ok(client) = model.client() {
                let _ = client.subscribe_app().await;
            }
            let _ = model.refresh_lanes().await;
        })
    }

    fn sync_pending(&self, client: &dyn ProtocolClient, concrete: Option<&Weak<Client>>) {
        self.clear_pending();
        if let Some(client) = concrete.and_then(Weak::upgrade) {
            for (request, address) in client.pending_replies() {
                self.request(&request, Some(address));
            }
        } else {
            for request in client.pending_server_requests() {
                self.request(&request, None);
            }
        }
    }

    fn clear_pending(&self) {
        for a in self.approvals() {
            self.resolve(&a.id);
        }
    }

    fn request(&self, request: &ServerRequest, address: Option<ReplyAddress>) {
        let mut state = self.state();
        if let Some(mut change) = state.pending.insert(request, address) {
            change.lanes_changed = change.thread_id.as_deref().is_some_and(|id| state.lanes.contains_key(id));
            self.changes.send(change);
        }
    }

    fn resolve(&self, id: &RequestId) {
        let mut state = self.state();
        if let Some(mut change) = state.pending.remove(id) {
            change.lanes_changed = change.thread_id.as_deref().is_some_and(|id| state.lanes.contains_key(id));
            self.changes.send(change);
        }
    }

    /// A sent answer stays pending until the core resolves the request for every client.
    pub async fn answer(&self, approval_id: &RequestId, decision: ToolApprovalDecision) -> Result<(), ClientError> {
        let address = self.state().pending.address(approval_id).ok_or(ClientError::StaleAttachment)?;
        self.client()?.respond(address, ServerRequestAnswer::Result(json!(decision))).await
    }

    pub async fn open(&self, thread_id: &str) -> Result<(), ClientError> {
        let response = self.client()?.resume_thread(&ThreadId::from(thread_id), ResumeWindow::LastItems { last_items: 512 }).await?;
        let mut state = self.state();
        // The fold task can have already received the snapshot before this caller wakes up.
        if !state.lanes.contains_key(thread_id) {
            state.lanes.insert(thread_id.into(), response.thread.into());
            self.lane_changed(thread_id);
        }
        Ok(())
    }

    /// What the core has of an open conversation before the first row that is here.
    pub fn older(&self, thread_id: &str) -> Older {
        self.state().threads.get(thread_id).map(Transcript::older).unwrap_or_default()
    }

    /// Reads `rows` of those before the first one that is here, or fewer where they are large. Whoever asks again while that goes on gets
    /// nothing more.
    pub async fn read_older(&self, thread_id: &str, rows: u32) -> Result<(), ClientError> {
        let client = self.client()?;
        let asked = self.state().threads.get_mut(thread_id).and_then(Transcript::ask_older);
        let Some((cursor, beginning)) = asked else { return Ok(()) };
        self.rows_reset(thread_id);
        let mut params = json!({ "threadId": thread_id, "limit": rows, "byteBudget": OLDER_BYTES, "sortDirection": "desc" });
        if let Some(cursor) = cursor {
            params["cursor"] = cursor.into();
        }
        let mut page = client.call_raw("thread/items/list", params.clone(), Default::default()).await;
        // The item that it was asked from has gone from the record: the end of the record then says what stands before the rows here.
        if page.as_ref().is_err_and(|error| error.reason().as_deref() == Some("cursorInvalidated")) {
            params.as_object_mut().and_then(|params| params.remove("cursor"));
            page = client.call_raw("thread/items/list", params.clone(), Default::default()).await;
        }
        let mut state = self.state();
        let state = &mut *state;
        let Some(thread) = state.threads.get_mut(thread_id) else { return Ok(()) };
        let mut change = ChangeSet::thread(thread_id);
        match &page {
            Ok(page) => thread.put_before(page, beginning, state.runs.get(thread_id), &state.deliveries, &mut change),
            Err(_) => change.reset = thread.older_failed(beginning),
        }
        if change.reset {
            self.changes.send(change);
        }
        page.map(drop)
    }

    fn rows_reset(&self, thread_id: &str) {
        self.changes.send(ChangeSet { reset: true, ..ChangeSet::thread(thread_id) });
    }

    pub async fn close(&self, thread_id: &str) -> Result<(), ClientError> {
        self.client()?.unsubscribe_thread(&ThreadId::from(thread_id)).await
    }

    fn lane_changed(&self, id: &str) {
        self.changes.send(ChangeSet { lanes_changed: true, ..ChangeSet::thread(id) });
    }

    /// Refresh open lanes, never open every thread in the user's history: the list is read until each of them was in it. Newer
    /// feed messages win over a slow list.
    pub async fn refresh_lanes(&self) -> Result<(), ClientError> {
        let client = self.client()?;
        let before = self.state().lanes.clone();
        let mut missing: HashSet<&str> = before.keys().map(String::as_str).collect();
        let mut params = json!({});
        loop {
            let page: ThreadListResponse = client.call_typed("thread/list", &params, Default::default()).await?;
            for summary in page.data {
                let id = summary.id.as_str();
                if let Some(previous) = before.get(id) {
                    missing.remove(id);
                    self.update_summary(summary, Some(previous));
                }
            }
            if missing.is_empty() {
                return Ok(());
            }
            let Some(cursor) = page.next_cursor.filter(|c| !c.is_empty()) else { return Ok(()) };
            if params["cursor"] == cursor {
                return Err(ClientError::ProtocolViolation("repeated thread/list cursor".into()));
            }
            params["cursor"] = cursor.into();
        }
    }

    fn update_summary(&self, summary: ThreadSummary, previous: Option<&Lane>) {
        let mut state = self.state();
        let id = summary.id.as_str();
        let Some(lane) = state.lanes.get_mut(id) else { return };
        if previous.is_some_and(|old| old != lane) {
            return;
        }
        if summary.archived == Some(true) {
            drop(state);
            self.retire(id);
        } else {
            let next = Lane::from(summary);
            if *lane != next {
                *lane = next;
                self.lane_changed(&lane.thread_id);
            }
        }
    }

    // A removed lane must not reappear from a reconnect's restored snapshot.
    fn retire(&self, id: &str) {
        if !self.state().lanes.contains_key(id) {
            return;
        }
        self.dropped(id);
        if let Ok(client) = self.client() {
            let thread = ThreadId::from(id);
            tokio::spawn(async move {
                let _ = client.unsubscribe_thread(&thread).await;
            });
        }
    }

    fn app_event(&self, n: &RpcNotification) {
        let Some(p) = &n.params else { return };
        match n.method.as_str() {
            "thread/started" | "thread/summary/updated" => {
                if let Ok(summary) = ThreadSummary::deserialize(&p["thread"]) {
                    self.update_summary(summary, None);
                }
            }
            "thread/deleted" | "thread/archived" | "thread/unlisted" => {
                if let Some(id) = p["threadId"].as_str() {
                    // Before the lane goes: whoever hears of that can ask why.
                    self.state().left(id, &n.method);
                    self.retire(id);
                }
            }
            "files/changed" => {
                if let Ok(news) = FileNews::deserialize(p) {
                    self.delivered(|deliveries| deliveries.transfers.tell(news.transfer));
                }
            }
            "reach/updated" => {
                if let Ok(reach) = ReachState::deserialize(p) {
                    self.delivered(|deliveries| deliveries.phones.tell(reach));
                }
            }
            _ => {}
        }
    }
}

impl ThreadObserver for PresentationModel {
    fn snapshot(&self, thread_id: &str, _: &FeedStamp, params: &Json) {
        let mut state = self.state();
        let state = &mut *state;
        let mut change = ChangeSet::thread(thread_id);
        state.threads.entry(thread_id.into()).or_default().snapshot(params, state.runs.get(thread_id), &state.deliveries, &mut change);
        let route = Route::read(&params["state"]["route"]);
        if state.routes.get(thread_id) != route.as_ref() {
            change.lanes_changed = true;
            match route {
                Some(route) => state.routes.insert(thread_id.into(), route),
                None => state.routes.remove(thread_id),
            };
        }
        change.lanes_changed |= state.set_chosen_window(thread_id, sessions::read_chosen_window(&params["state"]["route"]));
        change.lanes_changed |= state.set_activity(thread_id, Activity::read(&params["state"]["runtime"]));
        change.lanes_changed |= state.set_queue(thread_id, Queued::read(&params["state"]["queued"]));
        change.lanes_changed |= state.set_context(thread_id, ContextUse::read(&params["state"]["context"]));
        change.lanes_changed |= state.set_cache(thread_id, sessions::read_cache(&params["state"]["context"]));
        change.lanes_changed |= state.set_goal(thread_id, SessionGoal::read(&params["state"]["goal"]));
        change.lanes_changed |= state.set_plan(thread_id, Plan::read(&params["state"]["quotaResume"]));
        change.lanes_changed |= state.set_steps(thread_id, StepList::read(&params["state"]["todo"]));
        change.lanes_changed |= state.set_agents(thread_id, AgentSteps::read(&params["state"]["agents"]));
        change.lanes_changed |= state.hand_back(thread_id, &params["state"]["promptRestore"]);
        change.lanes_changed |= state.set_undo(thread_id, &params["state"]["pendingUndo"]);
        change.lanes_changed |= state.set_ultracode(thread_id, params["state"]["ultracode"].as_bool());
        change.lanes_changed |= state.set_damage(thread_id, ThreadDamage::deserialize(&params["state"]["damage"]).ok());
        if let Ok(summary) = ThreadSummary::deserialize(&params["thread"]) {
            let lane = Lane::from(summary);
            change.lanes_changed |= state.lanes.get(thread_id) != Some(&lane);
            state.lanes.insert(thread_id.into(), lane);
        }
        self.changes.send(change);
    }

    fn notification(&self, thread_id: &str, _: &FeedStamp, notification: &RpcNotification) {
        let Some(p) = &notification.params else { return };
        let mut state = self.state();
        let state = &mut *state;
        let Some(thread) = state.threads.get_mut(thread_id) else { return };
        let mut change = ChangeSet::thread(thread_id);
        let method = notification.method.as_str();
        thread.apply(method, p, state.runs.get(thread_id), &state.deliveries, &mut change);
        if method == "ultracode/run/updated"
            && let Ok(run) = Run::deserialize(&p["run"])
        {
            let runs = state.runs.entry(thread_id.into()).or_default();
            let went_on = runs.go_on();
            if runs.tell(run) {
                state.runs_changed(thread_id, went_on, &mut change);
            }
        }
        if method == "sideChat/updated"
            && let Ok(news) = SideChatUpdatedNotification::deserialize(p)
        {
            change.side_chat_changed = state.side_chats.entry(thread_id.into()).or_default().tell(news.exchange);
        }
        if method == "thread/route/updated"
            && let Some(route) = Route::read(&p["value"])
            && state.routes.get(thread_id) != Some(&route)
        {
            state.routes.insert(thread_id.into(), route);
            change.lanes_changed = true;
        }
        if method == "thread/route/updated" {
            change.lanes_changed |= state.set_chosen_window(thread_id, sessions::read_chosen_window(&p["value"]));
        }
        if method == "thread/runtime/updated" {
            change.lanes_changed |= state.set_activity(thread_id, Activity::read(&p["value"]));
        }
        if method == "thread/context/updated" {
            change.lanes_changed |= state.set_context(thread_id, ContextUse::read(&p["value"]));
            change.lanes_changed |= state.set_cache(thread_id, sessions::read_cache(&p["value"]));
        }
        if method == "thread/queue/changed" {
            change.lanes_changed |= state.set_queue(thread_id, Queued::read(&p["queued"]));
        }
        if method == "thread/goal/updated" {
            change.lanes_changed |= state.set_goal(thread_id, SessionGoal::read(&p["value"]));
        }
        if method == "thread/goal/cleared" {
            change.lanes_changed |= state.set_goal(thread_id, None);
        }
        if method == "thread/quotaResume/updated" {
            change.lanes_changed |= state.set_plan(thread_id, Plan::read(&p["value"]));
        }
        if method == "thread/todo/updated" {
            change.lanes_changed |= state.set_steps(thread_id, StepList::read(&p["value"]));
        }
        if method == "thread/agents/updated" {
            change.lanes_changed |= state.set_agents(thread_id, AgentSteps::read(&p["value"]));
        }
        if method == "thread/promptRestore" {
            change.lanes_changed |= state.hand_back(thread_id, &p["value"]);
        }
        if method == "thread/pendingUndo/updated" {
            change.lanes_changed |= state.set_undo(thread_id, &p["value"]);
        }
        if method == "thread/ultracode/updated" {
            change.lanes_changed |= state.set_ultracode(thread_id, p["value"].as_bool());
        }
        if method == "thread/damage/updated" {
            change.lanes_changed |= state.set_damage(thread_id, ThreadDamage::deserialize(&p["value"]).ok());
        }
        if let Some(lane) = state.lanes.get_mut(thread_id) {
            match method {
                "thread/status/changed" => {
                    if let Ok(status) = ThreadStatus::deserialize(&p["status"]) {
                        let previous = lane.clone();
                        lane.set_status(status);
                        change.lanes_changed = previous != *lane;
                    }
                }
                "thread/name/updated" => {
                    if let Some(title) = p["title"].as_str()
                        && title != lane.title
                    {
                        lane.title = title.into();
                        change.lanes_changed = true;
                    }
                }
                _ => {}
            }
        }
        let rows_changed = !change.inserted.is_empty() || !change.updated.is_empty() || !change.removed.is_empty();
        if rows_changed || change.lanes_changed || change.runs_changed || change.side_chat_changed {
            self.changes.send(change);
        }
    }

    fn dropped(&self, thread_id: &str) {
        let mut state = self.state();
        let mut change = ChangeSet::thread(thread_id);
        change.lanes_changed = state.lanes.shift_remove(thread_id).is_some();
        state.routes.remove(thread_id);
        state.activities.remove(thread_id);
        state.queues.remove(thread_id);
        state.contexts.remove(thread_id);
        state.chosen_windows.remove(thread_id);
        state.caches.remove(thread_id);
        state.goals.remove(thread_id);
        state.plans.remove(thread_id);
        state.step_lists.remove(thread_id);
        state.agents.remove(thread_id);
        state.handed_back.remove(thread_id);
        state.undos.remove(thread_id);
        state.runs.remove(thread_id);
        state.ultracode_on.remove(thread_id);
        state.damages.remove(thread_id);
        change.side_chat_changed = state.side_chats.remove(thread_id).is_some();
        if let Some(thread) = state.threads.remove(thread_id) {
            change.removed.extend(thread.into_rows().into_keys());
        }
        if change.lanes_changed || change.side_chat_changed || !change.removed.is_empty() {
            self.changes.send(change);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_that_the_person_ends_is_not_said_to_be_empty() {
        let lane = Lane { thread_id: "t".into(), title: "t".into(), status: None, working: false, awaiting_approval: false, awaiting_question: false };
        let said = |methods: &[&str]| {
            let mut state = State::default();
            state.lanes.insert("t".into(), lane.clone());
            for method in methods {
                state.left("t", method);
            }
            state.unlisted.contains("t")
        };
        assert!(said(&["thread/unlisted"]));
        assert!(!said(&["thread/unlisted", "thread/deleted"]) && !said(&["thread/archived"]));
        let mut state = State::default();
        state.left("t", "thread/unlisted");
        assert!(state.unlisted.is_empty(), "nobody has it open, so nobody asks");
    }
}
