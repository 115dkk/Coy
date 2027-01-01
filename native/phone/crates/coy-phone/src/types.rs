//! What is told and answered, as records and enums of UniFFI. Each stands for the type of `coy-phone-core` it is made from.

use std::sync::Arc;

use coy_phone_core as core;
use coy_phone_core::presentation::{self, reading::short_tokens};

use crate::rows::{Names, RowItem};
use crate::{SideEdit, SideInfo, SideTrouble};

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum PhoneUpdate {
    Link {
        state: LinkState,
    },
    /// `more`: the core has older sessions. `known`: the core has told its list, so that an empty one is empty.
    Sessions {
        edits: Vec<SessionEdit>,
        more: bool,
        known: bool,
    },
    /// All that waits for the person, in all sessions, the oldest first.
    Requests {
        requests: Vec<Request>,
    },
    /// `state` is there when it has changed.
    Conversation {
        session: String,
        edits: Vec<RowEdit>,
        state: Option<Box<ConversationState>>,
    },
    Hooks {
        target: crate::HookTarget,
        view: Box<crate::HookView>,
    },
    SideChat {
        session: String,
        reset: bool,
        edits: Vec<SideEdit>,
        info: Box<SideInfo>,
    },
    SideRefused {
        session: String,
        question: String,
        trouble: SideTrouble,
    },
    /// The session was deleted or archived, and its conversation is not followed any more.
    ConversationEnded {
        session: String,
    },
    /// A message that was sent here comes back into the field: another device stopped its turn before anything came of it.
    GivenBack {
        session: String,
        text: String,
    },
}

/// One edit of the list of sessions; the edits of an update are made in their order.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SessionEdit {
    /// `remove` entries at `at` go, and `insert` comes in their place.
    Splice { at: u32, remove: u32, insert: Vec<SessionItem> },
    /// The entry at `at` says something else now.
    Replace { at: u32, item: SessionItem },
}

/// One edit of the rows of a conversation; the edits of an update are made in their order.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum RowEdit {
    /// `remove` rows at `at` go, and `insert` comes in their place.
    Splice { at: u32, remove: u32, insert: Vec<RowItem> },
    /// The row at `at` says something else now.
    Replace { at: u32, item: Box<RowItem> },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum LinkState {
    /// The first connection is being made. `attempt` counts the tries that failed.
    Connecting { attempt: u32, problem: Option<LinkProblem> },
    /// It stands, and this is what the core says of itself now.
    Online { core: CoreInfo },
    /// The connection was lost and is being made again. What is on the screen stays as it was.
    Reconnecting { attempt: u32, problem: Option<LinkProblem> },
    /// It is over, and only another phone connects again.
    Closed { why: Closing },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ConnectedFrom {
    Home,
    Outside,
    Vpn,
    /// In a network that this phone makes, over a USB cable.
    Cable,
    /// The same over its hotspot.
    Hotspot,
}

/// This phone's address in a network that it makes: USB tethering or a hotspot.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OwnNetwork {
    /// IPv4.
    pub address: String,
    pub prefix: u8,
    pub cable: bool,
}

/// What a core says of itself. The app goes by what it can do, not by the kind of device it runs on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreInfo {
    pub connected_from: ConnectedFrom,
    pub version: String,
    /// The system it runs on, in the core's words (`windows`, `linux`).
    pub system: String,
    /// It has a browser that agents use.
    pub browser: bool,
    /// Agents can use the screen, the mouse and the keyboard of its device.
    pub computer: bool,
    /// It turns speech into text.
    pub voice: bool,
    /// Agents can write documents, sheets and slides.
    pub office: bool,
    /// Its folders can be looked through.
    pub folders: bool,
    /// Its files can be fetched.
    pub downloads: bool,
    #[uniffi(default = None)]
    pub computer_update: Option<crate::ComputerUpdate>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum LinkProblem {
    NoNetwork,
    Unreachable,
    Signer { why: String },
    Other { why: String },
}

impl From<core::LinkProblem> for LinkProblem {
    fn from(problem: core::LinkProblem) -> Self {
        match problem {
            core::LinkProblem::NoNetwork => Self::NoNetwork,
            core::LinkProblem::Unreachable => Self::Unreachable,
            core::LinkProblem::Signer(why) => Self::Signer { why },
            core::LinkProblem::Other(why) => Self::Other { why },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Closing {
    Removed,
    Contract {
        ours: u32,
        oldest: u32,
        newest: u32,
        core_version: String,
    },
    ByApp,
    /// The core does not take this version of the app.
    OtherVersion {
        core: String,
        app: String,
    },
    Failed {
        problem: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SessionItem {
    pub id: String,
    /// Empty until the core has made one up; the preview stands for it then.
    pub title: String,
    pub preview: String,
    pub folder: Option<String>,
    /// Epoch ms.
    pub active_at: i64,
    pub working: bool,
    pub needs_approval: bool,
    pub has_question: bool,
    /// How far it is with its steps. None for one that keeps no list, that does not work, or whose core does not say.
    #[uniffi(default = None)]
    pub how_far: Option<HowFar>,
    /// A limit has stopped it, and this is when the core goes on with it by itself (epoch ms). Nothing works in it until then.
    #[uniffi(default = None)]
    pub goes_on_at: Option<i64>,
}

/// Where the message is written. A new task without a project has no path.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Here {
    Session { id: String },
    Folder { path: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SkillName {
    pub name: String,
    pub about: String,
    pub plugin: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FoundSession {
    pub id: String,
    pub title: String,
    pub begins: String,
    pub folder: Option<String>,
    pub active_at: i64,
    pub archived: bool,
    pub passage: Option<Passage>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Passage {
    pub text: String,
    pub by_person: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Found {
    pub sessions: Vec<FoundSession>,
    pub next: Option<String>,
}

/// So many steps are done, of those that were not dropped.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HowFar {
    pub done: u32,
    /// Never 0.
    pub of: u32,
    /// The words of the step in hand, where they are told.
    pub in_hand: Option<String>,
}

/// The steps that an agent has set itself, as they are shown: what is in hand and what is left, then what was dropped, then what is done.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Steps {
    pub how_far: HowFar,
    pub pace: StepsPace,
    /// The step in hand first and its phase with it. A phase has a name only where there are several.
    pub left: Vec<StepGroup>,
    pub dropped: Vec<StepItem>,
    pub done: Vec<StepItem>,
    /// The agents that work beside the session's own now, each always in the same place.
    pub agents: Vec<AgentSteps>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StepsPace {
    GoesOn,
    /// Nobody is at them just now: the person is asked something, or a turn has ended a moment ago.
    Rests,
    /// Some are left, and nobody has been at them for a while.
    Stopped,
    /// None is left.
    Finished,
}

/// What is left of a phase.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StepGroup {
    pub heading: StepHeading,
    pub steps: Vec<StepItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum StepHeading {
    /// There is one group alone.
    None,
    Phase {
        name: String,
    },
    /// The steps that belong to no phase, beside others that do.
    Others,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StepItem {
    /// Stays the same for as long as the step is on the list, whatever becomes of it.
    pub id: String,
    pub words: String,
    /// What came of it, or why it was dropped.
    pub note: Option<String>,
    pub state: StepState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StepState {
    Open,
    InHand,
    Done,
    Dropped,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AgentSteps {
    pub name: String,
    /// None when it keeps no list.
    pub how_far: Option<HowFar>,
    /// It waits for the person.
    pub waits: bool,
}

fn whole(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

impl From<presentation::HowFar> for HowFar {
    fn from(far: presentation::HowFar) -> Self {
        Self { done: whole(far.count.done), of: whole(far.count.of), in_hand: far.in_hand }
    }
}

impl From<core::StepsNow> for Steps {
    fn from(now: core::StepsNow) -> Self {
        let presentation::Steps { list, agents, pace } = &now.steps;
        let step = |step: &presentation::Step| StepItem {
            id: format!("{} {}", step.nth, step.words),
            words: step.words.clone(),
            note: step.note.clone(),
            state: match step.state {
                presentation::StepState::Open => StepState::Open,
                presentation::StepState::InHand => StepState::InHand,
                presentation::StepState::Done => StepState::Done,
                presentation::StepState::Dropped => StepState::Dropped,
            },
        };
        let group = |(phase, steps): (&presentation::StepPhase, Vec<&presentation::Step>)| StepGroup {
            heading: match &phase.name {
                _ if !list.has_phases() => StepHeading::None,
                Some(name) => StepHeading::Phase { name: name.clone() },
                None => StepHeading::Others,
            },
            steps: steps.into_iter().map(step).collect(),
        };
        let over = |state| list.over(state).into_iter().map(step).collect();
        let agent = |agent: &presentation::AgentSteps| AgentSteps {
            name: agent.name.clone(),
            how_far: agent.count.map(|count| presentation::HowFar { count, in_hand: agent.in_hand.clone() }.into()),
            waits: agent.waits,
        };
        Self {
            how_far: now.steps.how_far().into(),
            pace: match pace {
                presentation::Pace::GoesOn => StepsPace::GoesOn,
                presentation::Pace::Stopped if now.is_still => StepsPace::Stopped,
                presentation::Pace::Waits | presentation::Pace::Stopped => StepsPace::Rests,
                presentation::Pace::Finished => StepsPace::Finished,
            },
            left: list.left().into_iter().map(group).collect(),
            dropped: over(presentation::StepState::Dropped),
            done: over(presentation::StepState::Done),
            agents: agents.iter().map(agent).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConversationState {
    #[uniffi(default = None)]
    pub goal: Option<Goal>,
    #[uniffi(default = None)]
    pub undo: Option<crate::Undo>,
    pub title: String,
    pub working: bool,
    pub doing: Option<Doing>,
    /// The messages that wait for the running turn.
    pub waiting: Vec<WaitingMessage>,
    /// The model of the next turn, and its effort.
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// How full the model's context is. None before the first reply.
    pub context: Option<ContextUse>,
    /// What is left at the provider. None for a model that runs on the core's device, and where the provider tells nothing.
    pub plan: Option<Plan>,
    /// None when the session cannot have ultracode.
    pub ultracode: Option<bool>,
    pub runs: Vec<Run>,
    /// None where the agent has set itself no steps.
    #[uniffi(default = None)]
    pub steps: Option<Steps>,
    /// How it can go on where a limit or an error has stopped it, for as long as it ends with that.
    #[uniffi(default = None)]
    pub ways_on: Option<WaysOn>,
    /// When the core goes on by itself with a turn that a limit has stopped (epoch ms).
    #[uniffi(default = None)]
    pub goes_on_at: Option<i64>,
    /// None where nothing was sent or the core said nothing about the cache.
    #[uniffi(default = None)]
    pub cache: Option<CacheView>,
    /// The stored record is damaged, and the conversation takes no message.
    #[uniffi(default = None)]
    pub damage: Option<Damage>,
    pub older: Older,
}

/// What a conversation has before its first row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Older {
    Nothing,
    More,
    Reading,
    Failed,
}

impl From<presentation::Older> for Older {
    fn from(older: presentation::Older) -> Self {
        match older {
            presentation::Older::None => Self::Nothing,
            presentation::Older::More => Self::More,
            presentation::Older::Reading => Self::Reading,
            presentation::Older::Failed => Self::Failed,
        }
    }
}

/// What is damaged in the stored record of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Damage {
    /// `repair_conversation` can cut it off there. Otherwise the conversation can only be read, copied and deleted.
    pub repairable: bool,
    /// When the last message before the damage was written (epoch ms), where it is known.
    pub kept_until: Option<i64>,
}

/// The ways on at the end of a conversation, for the row that says why it has stopped.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WaysOn {
    pub row: String,
    /// What the calls for them name.
    pub turn: String,
    /// As buttons, in their order. At least one is there.
    pub ways: Vec<WayOn>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WayOn {
    /// In a model that the person picks: [`CoreConnection::go_on_in`](crate::CoreConnection::go_on_in).
    OtherModel,
    /// By itself once the limit starts anew, at this time (epoch ms): [`CoreConnection::go_on_later`](crate::CoreConnection::go_on_later).
    WhenReset { at: i64 },
    /// At once, in the model that the conversation has: [`CoreConnection::go_on`](crate::CoreConnection::go_on).
    Now,
    /// The same once more, after an error that may have passed. The same call.
    Again,
}

/// Why the core did not go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NoWay {
    /// Nothing goes on for it: the turn is not the last one any more, or something else is on its way.
    NothingWent,
    /// It cannot go on by itself.
    NotPlanned,
    /// The conversation cannot go on in the model that was picked.
    Model,
}

impl From<core::WaysOn> for WaysOn {
    fn from(on: core::WaysOn) -> Self {
        let way = |way| match way {
            core::WayOn::OtherModel => WayOn::OtherModel,
            core::WayOn::WhenReset(at) => WayOn::WhenReset { at },
            core::WayOn::Now => WayOn::Now,
            core::WayOn::Again => WayOn::Again,
        };
        Self { row: on.row, turn: on.turn, ways: on.ways.into_iter().map(way).collect() }
    }
}

impl From<core::Refused> for NoWay {
    fn from(refused: core::Refused) -> Self {
        match refused {
            core::Refused::NothingWent => Self::NothingWent,
            core::Refused::CannotBePlanned => Self::NotPlanned,
            core::Refused::Model => Self::Model,
        }
    }
}

/// No summary has taken the place of what was said. `why`: in the words of the provider that was to write it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotCompacted {
    pub why: Option<String>,
}

/// Whether there was anything to clear, and how large the context was.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ContextClear {
    pub cleared: bool,
    pub tokens_before: u64,
}

/// Time is counted on the phone. All moments are milliseconds since the Unix epoch.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CacheView {
    pub ends_at: Option<i64>,
    /// The route declares the lifetime; no usage proved it.
    pub about: bool,
    pub gone: Option<CacheGone>,
    /// The provider names no lifetime.
    pub open: bool,
    pub keeps: Option<CacheKeeps>,
    /// Hide this once `ends_at` has passed.
    pub act: Option<CacheAct>,
    /// Once the cache is gone, even if that happens without another update.
    pub next: Option<CacheNext>,
    /// Tokens sent anew on a miss, as written, where there is enough to save.
    pub again: Option<String>,
    /// How often Coy has refreshed it in this conversation.
    pub refreshed: u32,
    #[uniffi(default = None)]
    pub stopped: Option<CacheStopped>,
    #[uniffi(default = false)]
    pub held: bool,
    /// Hide the front at its own expiry, independently of the conversation's entry.
    #[uniffi(default = None)]
    pub front: Option<CacheFront>,
}

/// The first part of the request, which outlives the rest. `tokens`: as they are written, `11.8k`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CacheFront {
    pub tokens: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CacheGone {
    Expired,
    Rewritten,
    Provider,
    Model,
    Account,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CacheKeeps {
    Refresh { at: i64 },
    Summary { at: i64 },
    HeadEdits { at: i64 },
    Ready,
    Held { resumes: CacheWork },
    Stopped { why: CacheStopped },
}

/// What Coy does with an entry before its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CacheWork {
    Refresh,
    Compact,
    Tidy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CacheAct {
    Stop,
    Resume,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CacheStopped {
    Off,
    Provider,
    Most,
    Quota,
    Late,
    Missed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CacheNext {
    HeadEdits,
    Summary,
    Held,
    Whole,
}

impl CacheView {
    fn of(state: &core::ConversationState) -> Option<Self> {
        use presentation::cache::{Cache, CacheGoneWhy, CacheKeepStopped, KeepAct, Keeps, Next, WORTH_TOKENS, Work};
        let cache = Cache::of(state.cache.as_ref()?);
        let used = state.context.as_ref().map_or(0, |context| context.used.used);
        let gone = cache.gone.map(|why| match why {
            CacheGoneWhy::Expired => CacheGone::Expired,
            CacheGoneWhy::Rewritten => CacheGone::Rewritten,
            CacheGoneWhy::Provider => CacheGone::Provider,
            CacheGoneWhy::Model => CacheGone::Model,
            CacheGoneWhy::Account => CacheGone::Account,
        });
        let stopped = |why| match why {
            CacheKeepStopped::Off => CacheStopped::Off,
            CacheKeepStopped::Provider => CacheStopped::Provider,
            CacheKeepStopped::Most => CacheStopped::Most,
            CacheKeepStopped::Quota => CacheStopped::Quota,
            CacheKeepStopped::Late => CacheStopped::Late,
            CacheKeepStopped::Missed => CacheStopped::Missed,
            CacheKeepStopped::Failed => CacheStopped::Failed,
        };
        let keeps = cache.keeps.map(|keep| match keep {
            Keeps::Refresh { at } => CacheKeeps::Refresh { at },
            Keeps::Summary { at } => CacheKeeps::Summary { at },
            Keeps::HeadEdits { at } => CacheKeeps::HeadEdits { at },
            Keeps::Ready => CacheKeeps::Ready,
            Keeps::Held { resumes } => CacheKeeps::Held {
                resumes: match resumes {
                    Work::Refresh => CacheWork::Refresh,
                    Work::Compact => CacheWork::Compact,
                    Work::Tidy => CacheWork::Tidy,
                },
            },
            Keeps::Stopped(why) => CacheKeeps::Stopped { why: stopped(why) },
        });
        let act = cache.renewal().map(|act| match act {
            KeepAct::Stop => CacheAct::Stop,
            KeepAct::Resume => CacheAct::Resume,
        });
        let next = cache.next(state.cache_settings.as_ref(), used);
        let next = next.map(|next| match next {
            Next::HeadEdits => CacheNext::HeadEdits,
            Next::Summary => CacheNext::Summary,
            Next::Held => CacheNext::Held,
            Next::Whole => CacheNext::Whole,
        });
        let again = (used >= WORTH_TOKENS).then(|| short_tokens(used));
        let front = cache.front.map(|front| CacheFront { tokens: short_tokens(i64::try_from(front.tokens).unwrap_or(i64::MAX)), expires_at: front.expires_at });
        Some(Self {
            front,
            ends_at: cache.ends_at,
            about: cache.about,
            gone,
            open: cache.open,
            keeps,
            act,
            next,
            again,
            refreshed: cache.refreshed,
            stopped: cache.stopped.map(stopped),
            held: cache.held,
        })
    }
}

/// Numbers of tokens come as they are written, `310k`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ContextUse {
    pub used: String,
    /// So many can be used.
    pub window: String,
    /// Of a hundred.
    pub percent: u32,
    pub nearly_full: bool,
    /// The sizes that it can have, from the smallest. Empty until [`CoreConnection::read_sizes`](crate::CoreConnection::read_sizes) was asked,
    /// and where there is nothing to choose.
    pub sizes: Vec<ContextSize>,
    /// The size from the next message on, where that is another one.
    pub next: Option<String>,
    /// A larger context uses up more of a plan. Else it costs more.
    pub by_plan: bool,
    /// The core puts a summary in the place of a conversation that has no room.
    pub compacts: bool,
    #[uniffi(default = false)]
    pub estimated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ContextSize {
    pub tokens: i64,
    pub said: String,
    /// The model has it by itself.
    pub by_default: bool,
    /// The next message goes with it.
    pub chosen: bool,
    /// The conversation has no room in it.
    pub tight: bool,
}

/// What a task would begin with. Numbers of tokens come as they are written, `11.2k`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StartContext {
    pub tokens: String,
    /// So many can be used, and how much of a hundred it is; None where that is not known.
    pub window: Option<String>,
    pub percent: Option<u32>,
    pub is_a_lot: bool,
    /// In the order in which they are shown.
    pub parts: Vec<StartPart>,
    /// MCP servers that are still connecting, and so not counted.
    pub waiting: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StartPart {
    pub kind: StartKind,
    pub tokens: String,
    /// The files and the servers, the largest first.
    pub items: Vec<StartItem>,
    /// The page of the computer's settings where it can be made smaller.
    pub page: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StartItem {
    /// A server's name, or the path of a file.
    pub name: String,
    pub tokens: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StartKind {
    /// Coy's own instructions.
    Base,
    /// Those of the model.
    Model,
    /// Instruction files, of the folder and of the person.
    Files,
    Project,
    Agents,
    Skills,
    Memory,
    Tools,
    Mcp,
}

impl From<presentation::start_context::StartContext> for StartContext {
    fn from(start: presentation::start_context::StartContext) -> Self {
        use presentation::start_context::Kind;
        let part = |part: presentation::start_context::Part| {
            let (kind, page) = match part.kind {
                Kind::Base => (StartKind::Base, Some("instructions")),
                Kind::Model => (StartKind::Model, Some("instructions")),
                Kind::Files => (StartKind::Files, None),
                Kind::Project => (StartKind::Project, None),
                Kind::Agents => (StartKind::Agents, Some("agents")),
                Kind::Skills => (StartKind::Skills, Some("skills")),
                Kind::Memory => (StartKind::Memory, None),
                Kind::Tools => (StartKind::Tools, None),
                Kind::Mcp => (StartKind::Mcp, Some("mcp")),
            };
            let items = part.items.into_iter().map(|item| StartItem { name: item.name, tokens: short_tokens(item.tokens) });
            StartPart { kind, tokens: short_tokens(part.tokens), items: items.collect(), page: page.map(str::to_owned) }
        };
        Self {
            tokens: short_tokens(start.tokens),
            window: start.window.map(short_tokens),
            percent: start.percent().and_then(|percent| u32::try_from(percent).ok()),
            is_a_lot: start.is_a_lot(),
            parts: start.parts.into_iter().map(part).collect(),
            waiting: start.waiting,
        }
    }
}

/// What is left at the provider for whoever goes on with this conversation.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Plan {
    /// Those that a message to the model counts for.
    pub limits: Vec<PlanLimit>,
    /// In the order in which they are shown.
    pub amounts: Vec<PlanAmount>,
    /// When the provider said so (epoch ms).
    pub updated_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlanLimit {
    /// How long it runs, in milliseconds. None where the provider has a word of its own for that: `label`.
    pub span: Option<i64>,
    pub label: String,
    /// The models it is for; none for all of them.
    pub models: Vec<String>,
    /// In percent.
    pub left: u32,
    pub nearly_used_up: bool,
    /// When it starts anew (epoch ms).
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlanAmount {
    pub kind: AmountKind,
    /// As it is written, `$12.50` or `8,938`. None: there is no end to it.
    pub left: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AmountKind {
    /// What somebody has paid in.
    Balance,
    /// What a plan still has in money.
    Remaining,
    Credits,
}

impl From<core::Context> for ContextUse {
    fn from(context: core::Context) -> Self {
        let core::Context { used, sizes, next, is_by_plan, compacts } = context;
        let size = |size: core::ContextSize| ContextSize {
            tokens: size.tokens,
            said: short_tokens(size.tokens),
            by_default: size.is_default,
            chosen: size.is_chosen,
            tight: size.is_tight,
        };
        Self {
            used: short_tokens(used.used),
            estimated: used.estimated,
            window: short_tokens(used.window),
            percent: u32::try_from(used.percent()).unwrap_or(0),
            nearly_full: used.is_nearly_full(),
            sizes: sizes.into_iter().map(size).collect(),
            next: next.map(short_tokens),
            by_plan: is_by_plan,
            // Until somebody has said otherwise the person is warned of the loss.
            compacts: compacts != Some(false),
        }
    }
}

impl From<core::Plan> for Plan {
    fn from(plan: core::Plan) -> Self {
        let limit = |limit: core::PlanLimit| PlanLimit {
            span: limit.span.and_then(|span| i64::try_from(span).ok()),
            label: limit.label,
            models: limit.models,
            left: u32::try_from(limit.left).unwrap_or(0),
            nearly_used_up: limit.is_nearly_used_up,
            resets_at: limit.resets_at,
        };
        let amount = |amount: core::PlanAmount| PlanAmount {
            kind: match amount.kind {
                core::AmountKind::Balance => AmountKind::Balance,
                core::AmountKind::Remaining => AmountKind::Remaining,
                core::AmountKind::Credits => AmountKind::Credits,
            },
            left: amount.left,
        };
        Self { limits: plan.limits.into_iter().map(limit).collect(), amounts: plan.amounts.into_iter().map(amount).collect(), updated_at: plan.updated_at }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RunState {
    Running,
    Done,
    Failed,
    Stopped,
}

/// One line above the message field, for as long as the run goes on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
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

impl From<core::Run> for Run {
    fn from(run: core::Run) -> Self {
        let state = match run.state {
            core::RunState::Running => RunState::Running,
            core::RunState::Done => RunState::Done,
            core::RunState::Stopped => RunState::Stopped,
            core::RunState::Failed => RunState::Failed,
        };
        Self { id: run.id, name: run.name, state, phase: run.phase, done: run.done, failed: run.failed, all: run.all, since: run.since }
    }
}

/// A copy in the app's folder. No file contents cross the language boundary.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PromptFile {
    pub path: String,
    pub name: String,
    pub mime: String,
}
impl From<PromptFile> for core::PromptFile {
    fn from(file: PromptFile) -> Self {
        Self { path: file.path, name: file.name, mime: file.mime }
    }
}

/// Convert unsupported formats such as HEIC before sending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FileRefusal {
    Missing,
    Unreadable,
    TooLarge,
    TooMany,
    Unsupported,
    Invalid,
}
impl From<core::FileRefusal> for FileRefusal {
    fn from(why: core::FileRefusal) -> Self {
        match why {
            core::FileRefusal::Missing => Self::Missing,
            core::FileRefusal::Unreadable => Self::Unreadable,
            core::FileRefusal::TooLarge => Self::TooLarge,
            core::FileRefusal::TooMany => Self::TooMany,
            core::FileRefusal::Unsupported => Self::Unsupported,
            core::FileRefusal::Invalid => Self::Invalid,
        }
    }
}

/// Keep the UUID on disk with the message before sending. Reuse it only for a retry.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Message {
    /// Copies in the app’s own folder. Keep them until the submission succeeds.
    pub files: Vec<PromptFile>,
    pub name: String,
    pub text: String,
}

impl From<Message> for core::Message {
    fn from(message: Message) -> Self {
        Self { files: message.files.into_iter().map(Into::into).collect(), name: message.name, text: message.text }
    }
}

/// A provider and its usable models in the order of the desktop picker.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub models: Vec<Model>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
    /// The access program that the account has for it: `Daybreak`, `CVP: Defense Access`.
    #[uniffi(default = None)]
    pub mark: Option<String>,
}

/// The provider and model ids, not their display names. None leaves effort to the core.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ModelChoice {
    pub provider: String,
    pub model: String,
    pub effort: Option<String>,
}

impl From<core::Provider> for Provider {
    fn from(provider: core::Provider) -> Self {
        Self {
            id: provider.id,
            name: provider.name,
            models: provider
                .models
                .into_iter()
                .map(|m| Model { id: m.id, name: m.name, efforts: m.efforts, default_effort: m.default_effort, mark: m.mark })
                .collect(),
        }
    }
}
impl From<ModelChoice> for core::ModelChoice {
    fn from(choice: ModelChoice) -> Self {
        Self { provider: choice.provider, model: choice.model, effort: choice.effort }
    }
}
impl From<core::ModelChoice> for ModelChoice {
    fn from(choice: core::ModelChoice) -> Self {
        Self { provider: choice.provider, model: choice.model, effort: choice.effort }
    }
}

/// A task whose first message must wait for files. Keep its operation name until the session is on disk.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpenTask {
    pub folder: Option<String>,
    pub model: Option<ModelChoice>,
    pub ultracode: Option<bool>,
    /// A saved UUIDv7. The first message will have its own submission id.
    pub name: String,
}

/// The first message and the settings chosen for a new conversation.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NewTask {
    /// None uses the model for new tasks.
    pub model: Option<ModelChoice>,
    /// Copies in the app’s own folder. Keep them until the submission succeeds.
    pub files: Vec<PromptFile>,
    /// The saved UUID of the first message. Repeating it is safe.
    pub name: String,
    pub folder: Option<String>,
    pub text: String,
    pub ultracode: Option<bool>,
}

/// What the running turn does.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Doing {
    /// The core's word for it: `requesting`, `thinking`, `responding`, `tool-use`, `compacting`, `reconnecting`, ...
    pub what: String,
    /// When it began (epoch ms), moved on by the waits for the person that are over; and since when it waits for them now.
    pub since: i64,
    pub waiting_since: Option<i64>,
    /// The provider has sent nothing for a while.
    pub quiet: bool,
    /// Why the provider is asked again (`rate_limited`, `overloaded`, ...).
    pub retry: Option<String>,
    /// What the local model is waiting for, only during `local-model`.
    #[uniffi(default = None)]
    pub waits_for: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WaitingMessage {
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Project {
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Request {
    pub id: String,
    pub session: String,
    pub kind: RequestKind,
    /// Why it is asked.
    pub reason: Option<String>,
    pub folder: Option<String>,
    /// Epoch ms.
    pub asked_at: i64,
    pub expires_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreOnly {
    /// A secret must be typed at the computer.
    Secret,
    /// The person must take over at the computer.
    Takeover,
    /// A different request, in the core's own words.
    Other { word: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum RequestKind {
    /// `target` is what the tool would do: the command, the file. `lasting`: how long `Answer.AllowAlways` holds, when it is offered.
    Tool {
        tool: String,
        target: Option<String>,
        lasting: Option<Lasting>,
        /// Only for a call that supplies the edit itself.
        change: Option<Change>,
        /// The name of the phone that the files of `target` are for.
        phone: Option<String>,
    },
    Questions {
        questions: Vec<Question>,
    },
    Command {
        command: String,
        /// What the agent says that it does.
        said: Option<String>,
        /// `false`: it may only work on in silence.
        sure: bool,
        question: String,
        before: Vec<String>,
        kind: Asks,
        yes: Option<String>,
        no: Option<String>,
        takes_answer: bool,
        can_run_again: bool,
    },
    /// It is allowed at the core alone. The phone can deny it.
    AtTheCore {
        what: CoreOnly,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Asks {
    YesNo,
    Text,
    Password,
    Code,
    Key,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Lasting {
    Session,
    /// For the agent that asks.
    Agent,
    Always,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Question {
    pub question: String,
    pub header: Option<String>,
    pub options: Vec<Choice>,
    /// Several options may be picked.
    pub several: bool,
    /// The option the agent would take, by its place.
    pub recommended: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Choice {
    pub label: String,
    pub description: Option<String>,
}

// Kotlin's data classes would otherwise print their fields in toString().
#[uniffi::export(Debug)]
#[derive(Clone, PartialEq, uniffi::Enum)]
pub enum Answer {
    Allow,
    AllowAlways,
    /// The rules of `rulesFor` go on the computer's list of allowed commands, and the call runs.
    AllowBy {
        rules: Vec<String>,
    },
    Deny {
        reason: Option<String>,
    },
    /// One for each question, in their order; null for one that is skipped. At least one is there: without any it is `Dismiss`.
    Answers {
        answers: Vec<Option<QuestionAnswer>>,
    },
    /// The questions answered in the person's own words.
    Reply {
        text: String,
    },
    /// The questions closed without an answer. A command goes on waiting without its card.
    Dismiss,
    /// One line for a command, empty for Enter alone.
    Type {
        text: String,
    },
    TypeSecret {
        text: String,
    },
    Stop,
    RunAgain,
}

impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        core::Answer::from(self.clone()).fmt(f)
    }
}

/// The labels of the options that were picked, or an answer in the person's own words.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct QuestionAnswer {
    pub picked: Vec<String>,
    pub text: Option<String>,
}

/// Why something asked of the core did not happen.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum PhoneFailure {
    /// The named file was refused before sending.
    #[error("{file}: {why:?}")]
    File { file: String, why: FileRefusal },
    /// The connection ended meanwhile. It can be asked again.
    #[error("the connection was lost")]
    Lost,
    /// This phone does not connect any more.
    #[error("the connection is closed")]
    Closed,
    /// The outcome of an operation is unknown. Named messages and tasks retry instead.
    #[error("it is not known whether the operation took effect")]
    Unknown { name: String },
    /// Something else came first: the request is decided or over.
    #[error("nothing is asked here any more")]
    NotAsked,
    /// The answer is none to this request.
    #[error("this cannot be answered that way")]
    WrongAnswer,
    /// The core refuses, in its own words.
    #[error("{why}")]
    Refused { code: Option<String>, why: String },
    #[error("the core and this app do not understand each other: {why}")]
    Protocol { why: String },
}

impl From<core::PhoneError> for PhoneFailure {
    fn from(error: core::PhoneError) -> Self {
        match error {
            core::PhoneError::File { file, why } => Self::File { file, why: why.into() },
            core::PhoneError::Lost => Self::Lost,
            core::PhoneError::Closed => Self::Closed,
            core::PhoneError::Unknown { name } => Self::Unknown { name },
            core::PhoneError::NotAsked => Self::NotAsked,
            core::PhoneError::WrongAnswer => Self::WrongAnswer,
            core::PhoneError::Refused { code, message } => Self::Refused { code, why: message },
            core::PhoneError::Protocol(why) => Self::Protocol { why },
        }
    }
}

/// A place in a list. No list of the phone comes near the end of these.
pub(crate) fn place(at: usize) -> u32 {
    u32::try_from(at).unwrap_or(u32::MAX)
}

impl PhoneUpdate {
    /// `phone`: what the core knows this phone by. `names`: what the person knows a provider by.
    pub(crate) fn of(update: core::Update, phone: &str, names: Names<'_>) -> Self {
        match update {
            core::Update::Link(state) => Self::Link { state: state.into() },
            core::Update::Sessions { edits, more, known } => {
                let edit = |edit: core::Edit<core::Session>| match edit {
                    core::Edit::Splice { at, remove, insert } => {
                        SessionEdit::Splice { at: place(at), remove: place(remove), insert: insert.into_iter().map(Into::into).collect() }
                    }
                    core::Edit::Replace { at, item } => SessionEdit::Replace { at: place(at), item: item.into() },
                };
                Self::Sessions { edits: edits.into_iter().map(edit).collect(), more, known }
            }
            core::Update::Requests(requests) => Self::Requests { requests: requests.into_iter().map(Into::into).collect() },
            core::Update::Conversation { session, edits, state } => {
                let edit = |edit: core::Edit<Arc<core::Row>>| match edit {
                    core::Edit::Splice { at, remove, insert } => {
                        RowEdit::Splice { at: place(at), remove: place(remove), insert: insert.iter().map(|row| RowItem::of(row, phone, names)).collect() }
                    }
                    core::Edit::Replace { at, item } => RowEdit::Replace { at: place(at), item: Box::new(RowItem::of(&item, phone, names)) },
                };
                Self::Conversation { session, edits: edits.into_iter().map(edit).collect(), state: state.map(|state| Box::new(state.into())) }
            }
            core::Update::Hooks { target, view } => Self::Hooks { target: target.into(), view: Box::new((*view).into()) },
            core::Update::SideChat { session, reset, edits, info } => {
                Self::SideChat { session, reset, edits: edits.into_iter().map(Into::into).collect(), info: Box::new((*info).into()) }
            }
            core::Update::SideRefused { session, refused } => Self::SideRefused { session, question: refused.question, trouble: refused.trouble.into() },
            core::Update::ConversationEnded { session } => Self::ConversationEnded { session },
            core::Update::GivenBack { session, text } => Self::GivenBack { session, text },
        }
    }
}

impl From<core::LinkState> for LinkState {
    fn from(state: core::LinkState) -> Self {
        match state {
            core::LinkState::Connecting { attempt, problem } => Self::Connecting { attempt, problem: problem.map(Into::into) },
            core::LinkState::Online(core) => Self::Online { core: core.into() },
            core::LinkState::Reconnecting { attempt, problem } => Self::Reconnecting { attempt, problem: problem.map(Into::into) },
            core::LinkState::Closed(why) => Self::Closed {
                why: match why {
                    core::Closed::Removed => Closing::Removed,
                    core::Closed::Contract { ours, oldest, newest, core_version } => Closing::Contract { ours, oldest, newest, core_version },
                    core::Closed::ByApp => Closing::ByApp,
                    core::Closed::OtherVersion { core, app } => Closing::OtherVersion { core, app },
                    core::Closed::Failed(problem) => Closing::Failed { problem },
                },
            },
        }
    }
}

impl From<core::CoreInfo> for CoreInfo {
    fn from(info: core::CoreInfo) -> Self {
        let core::CoreInfo { version, system, can, connected_from, computer_update } = info;
        let connected_from = match connected_from {
            core::ConnectedFrom::Home => ConnectedFrom::Home,
            core::ConnectedFrom::Outside => ConnectedFrom::Outside,
            core::ConnectedFrom::Vpn => ConnectedFrom::Vpn,
            core::ConnectedFrom::Cable => ConnectedFrom::Cable,
            core::ConnectedFrom::Hotspot => ConnectedFrom::Hotspot,
        };
        let core::Abilities { browser, computer, voice, office, folders, downloads } = can;
        Self { connected_from, version, system, browser, computer, voice, office, folders, downloads, computer_update: computer_update.map(Into::into) }
    }
}

impl From<Here> for core::Place {
    fn from(place: Here) -> Self {
        match place {
            Here::Session { id } => Self::Session(id),
            Here::Folder { path } => Self::Folder(path),
        }
    }
}

impl From<core::SkillName> for SkillName {
    fn from(skill: core::SkillName) -> Self {
        let core::SkillName { name, about, plugin } = skill;
        Self { name, about, plugin }
    }
}

impl From<core::FoundSession> for FoundSession {
    fn from(session: core::FoundSession) -> Self {
        let core::FoundSession { id, title, begins, folder, active_at, archived, passage } = session;
        Self { id, title, begins, folder, active_at, archived, passage: passage.map(Into::into) }
    }
}

impl From<core::Passage> for Passage {
    fn from(passage: core::Passage) -> Self {
        let core::Passage { text, by_person } = passage;
        Self { text, by_person }
    }
}

impl From<core::Found> for Found {
    fn from(found: core::Found) -> Self {
        let core::Found { sessions, next } = found;
        Self { sessions: sessions.into_iter().map(Into::into).collect(), next }
    }
}

impl From<core::Session> for SessionItem {
    fn from(session: core::Session) -> Self {
        let core::Session { id, title, preview, folder, active_at, working, needs_approval, has_question, how_far, goes_on_at } = session;
        Self { id, title, preview, folder, active_at, working, needs_approval, has_question, how_far: how_far.map(Into::into), goes_on_at }
    }
}

impl From<Box<core::ConversationState>> for ConversationState {
    fn from(state: Box<core::ConversationState>) -> Self {
        let doing = |doing: core::Activity| Doing {
            what: doing.mode,
            since: doing.since,
            waiting_since: doing.paused_since,
            quiet: doing.quiet,
            retry: doing.retry,
            waits_for: doing.waits_for,
        };
        let cache = CacheView::of(&state);
        let (provider, model, effort) = state.route.map_or((None, None, None), |route| (route.provider, route.model, route.effort));
        Self {
            goal: state.goal.map(Into::into),
            undo: state.undo.map(Into::into),
            title: state.title,
            working: state.working,
            doing: state.activity.map(doing),
            waiting: state.queued.into_iter().map(|waiting| WaitingMessage { name: waiting.id, text: waiting.text }).collect(),
            provider,
            model,
            effort,
            ultracode: state.ultracode,
            damage: state.damage.map(|damage| Damage { repairable: damage.repairable, kept_until: damage.kept_until }),
            runs: state.runs.into_iter().map(Into::into).collect(),
            context: state.context.map(Into::into),
            cache,
            plan: state.plan.map(Into::into),
            steps: state.steps.map(Into::into),
            ways_on: state.ways_on.map(Into::into),
            goes_on_at: state.goes_on_at,
            older: state.older.into(),
        }
    }
}

impl From<core::Request> for Request {
    fn from(request: core::Request) -> Self {
        let question = |question: core::Question| Question {
            question: question.question,
            header: question.header,
            options: question.options.into_iter().map(|option| Choice { label: option.label, description: option.description }).collect(),
            several: question.multi_select,
            recommended: question.recommended.map(place),
        };
        let kind = match request.kind {
            core::RequestKind::Tool { tool, target, lasting, change, phone } => {
                let lasting = lasting.and_then(|lasting| match lasting {
                    core::ApprovalRemember::Session => Some(Lasting::Session),
                    core::ApprovalRemember::Agent => Some(Lasting::Agent),
                    core::ApprovalRemember::Always => Some(Lasting::Always),
                    core::ApprovalRemember::Once => None,
                });
                RequestKind::Tool { tool, target, lasting, change: change.map(Into::into), phone }
            }
            core::RequestKind::Questions(questions) => RequestKind::Questions { questions: questions.into_iter().map(question).collect() },
            core::RequestKind::Command(command) => {
                let core::CommandQuestion { command, said, sure, question, before, kind, yes_no, takes_answer, can_run_again } = command;
                let kind = match kind {
                    core::ShellPromptKind::YesNo => Asks::YesNo,
                    core::ShellPromptKind::Text => Asks::Text,
                    core::ShellPromptKind::Password => Asks::Password,
                    core::ShellPromptKind::Code => Asks::Code,
                    core::ShellPromptKind::Key => Asks::Key,
                };
                let (yes, no) = yes_no.unzip();
                RequestKind::Command { command, said, sure, question, before, kind, yes, no, takes_answer, can_run_again }
            }
            core::RequestKind::AtTheCore { what } => RequestKind::AtTheCore {
                what: match what {
                    core::CoreOnly::Secret => CoreOnly::Secret,
                    core::CoreOnly::Takeover => CoreOnly::Takeover,
                    core::CoreOnly::Other { word } => CoreOnly::Other { word },
                },
            },
        };
        let core::Request { id, session, reason, folder, asked_at, expires_at, .. } = request;
        Self { id, session, kind, reason, folder, asked_at, expires_at }
    }
}

impl From<Answer> for core::Answer {
    fn from(answer: Answer) -> Self {
        match answer {
            Answer::Allow => Self::Allow,
            Answer::AllowAlways => Self::AllowAlways,
            Answer::AllowBy { rules } => Self::AllowBy { rules },
            Answer::Deny { reason } => Self::Deny { reason },
            Answer::Answers { answers } => {
                let given = |answer: QuestionAnswer| core::QuestionAnswer { selected: answer.picked, text: answer.text };
                Self::Answers(answers.into_iter().map(|answer| answer.map(given)).collect())
            }
            Answer::Reply { text } => Self::Reply(text),
            Answer::Dismiss => Self::Dismiss,
            Answer::Type { text } => Self::Type(text),
            Answer::TypeSecret { text } => Self::TypeSecret(text),
            Answer::Stop => Self::Stop,
            Answer::RunAgain => Self::RunAgain,
        }
    }
}

/// The first path and all the hunks. A patch can name more than one file.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Change {
    pub path: String,
    pub hunks: Vec<Hunk>,
    /// More lines were present than the preview can show.
    pub cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Hunk {
    pub path: String,
    /// Line numbers are relative to the excerpt when the call gives no file position.
    pub relative: bool,
    pub lines: Vec<ChangeLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ChangeLine {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

impl From<core::Change> for Change {
    fn from(change: core::Change) -> Self {
        let line = |line: core::ChangeLine| {
            let kind = match line.kind {
                core::LineKind::Added => LineKind::Added,
                core::LineKind::Removed => LineKind::Removed,
                core::LineKind::Context => LineKind::Context,
            };
            ChangeLine { kind, old: line.old, new: line.new, text: line.text }
        };
        let hunk = |h: core::Hunk| Hunk { path: h.path, relative: h.relative, lines: h.lines.into_iter().map(line).collect() };
        Self { path: change.path, cut: change.cut, hunks: change.hunks.into_iter().map(hunk).collect() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Became {
    Added,
    Changed,
    Deleted,
    Renamed,
}

/// A file that has changed. `added` and `removed` count its lines.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ChangedFile {
    pub path: String,
    /// What it was called before.
    pub before: Option<String>,
    pub became: Became,
    pub added: u64,
    pub removed: u64,
    pub binary: bool,
    /// The person has taken the change back.
    pub undone: bool,
}

/// What a turn changed, at its end. Only with a checkpoint can the core give its patches or take it back.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TurnChanges {
    pub checkpoint: Option<String>,
    pub files: Vec<ChangedFile>,
    pub can_undo: bool,
    pub can_reapply: bool,
}

impl From<core::ChangedFile> for ChangedFile {
    fn from(file: core::ChangedFile) -> Self {
        let became = match file.became {
            core::Became::Added => Became::Added,
            core::Became::Changed => Became::Changed,
            core::Became::Deleted => Became::Deleted,
            core::Became::Renamed => Became::Renamed,
        };
        Self { path: file.path, before: file.before, became, added: file.added, removed: file.removed, binary: file.binary, undone: file.undone }
    }
}

impl From<core::TurnChanges> for TurnChanges {
    fn from(changes: core::TurnChanges) -> Self {
        Self {
            checkpoint: changes.checkpoint,
            files: changes.files.into_iter().map(Into::into).collect(),
            can_undo: changes.can_undo,
            can_reapply: changes.can_reapply,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProjectChanges {
    pub branch: Option<String>,
    pub files: Vec<ChangedFile>,
    pub left_out: u64,
}

impl From<core::ProjectChanges> for ProjectChanges {
    fn from(changes: core::ProjectChanges) -> Self {
        Self { branch: changes.branch, files: changes.files.into_iter().map(Into::into).collect(), left_out: changes.left_out }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ChangesOf {
    Turn { session: String, checkpoint: String },
    Project { session: String },
}

impl From<ChangesOf> for core::ChangesOf {
    fn from(of: ChangesOf) -> Self {
        match of {
            ChangesOf::Turn { session, checkpoint } => Self::Turn { session, checkpoint },
            ChangesOf::Project { session } => Self::Project { session },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UndoTold {
    pub done: bool,
    pub says: Option<crate::Say>,
    pub why: Option<crate::Say>,
    pub files: Vec<String>,
    pub reasons: Vec<crate::Say>,
    pub note: Option<crate::Say>,
}

impl From<core::UndoTold> for UndoTold {
    fn from(told: core::UndoTold) -> Self {
        Self {
            done: told.done,
            says: told.says.map(Into::into),
            why: told.why.map(Into::into),
            files: told.files,
            reasons: told.reasons.into_iter().map(Into::into).collect(),
            note: told.note.map(Into::into),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum GoalAct {
    Pause,
    Resume,
    End,
    PutAway,
}

impl From<GoalAct> for core::GoalAct {
    fn from(act: GoalAct) -> Self {
        match act {
            GoalAct::Pause => Self::Pause,
            GoalAct::Resume => Self::Resume,
            GoalAct::End => Self::End,
            GoalAct::PutAway => Self::PutAway,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum GoalState {
    Active,
    Paused,
    Asks,
    Blocked { why: String },
    OutOfUsage,
    OutOfTime,
    Reached,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Goal {
    pub words: String,
    pub state: GoalState,
    pub turns: u32,
    pub limit_ms: Option<i64>,
    pub used_ms: i64,
    /// The clock goes on from this epoch time, in milliseconds, while work continues.
    pub runs_since: Option<i64>,
}

impl From<core::Goal> for Goal {
    fn from(goal: core::Goal) -> Self {
        let state = match goal.state {
            core::GoalState::Active => GoalState::Active,
            core::GoalState::Paused => GoalState::Paused,
            core::GoalState::Asks => GoalState::Asks,
            core::GoalState::Blocked(why) => GoalState::Blocked { why },
            core::GoalState::OutOfUsage => GoalState::OutOfUsage,
            core::GoalState::OutOfTime => GoalState::OutOfTime,
            core::GoalState::Reached => GoalState::Reached,
        };
        Self { words: goal.words, state, turns: goal.turns, limit_ms: goal.limit_ms, used_ms: goal.used_ms, runs_since: goal.runs_since }
    }
}
