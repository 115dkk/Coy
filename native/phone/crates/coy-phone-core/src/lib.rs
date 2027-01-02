//! The phone's core (docs/adr/0001, docs/adr/0010), without a language binding.
//!
//! A [`Connection`] is that to one core, and it keeps it: it connects again whenever it ends. A phone may know several cores and
//! have a connection to each; they share nothing. How a core is reached is known to the [`Connector`] alone, and what it can do is
//! what it says when it is greeted ([`CoreInfo`]): it may even run on this device.
//!
//! Over a connection a person sees the sessions, opens conversations, sends messages, stops a turn, starts a task and answers what
//! is asked. What changes comes from one [`Updates`] as edits of the lists an app shows, so an app needs no other state than those.
//!
//! Files pass beside the conversation, over connections of their own ([`files`]).
//!
//! The rows are the desktop's own (`coy-presentation`), and so are the marks in the list of sessions and the cards' choices.

mod change;
mod connection;
mod error;
pub mod files;
mod link;
pub mod page;
pub use page::{PageRefusal, PageWay};
pub mod reach;
mod requests;
mod sessions;
mod updates;
mod usage;

pub use change::{Change, ChangeLine, Hunk, LineKind};
pub use connection::changes::{Became, ChangedFile, ChangesOf, ProjectChanges, TurnChanges, UndoTold};
pub use connection::files_seen::{SeenFailure, SeenFile, SeenKind, SeenPage, SeenPicture, SeenText};
pub use connection::folders::{FolderFailure, FolderInside, FolderPlace, FolderPlaceKind, FolderShown};
pub use connection::goals::GoalAct;
pub use connection::going_back::{Branch, GoingBack, Returned, ReturnedFile, Undo, WentBack};
pub use connection::hooks::{HookFailure, HookTarget, HookView};
pub use connection::side_chat::{SideAnswerer, SideInfo, SideItem};
pub use connection::{
    Connection, ConnectionOptions, ContextClear, CoreRef, Message, Model, ModelChoice, NewTask, OpenTask, Place, Project, Provider, SkillName, WaysOn,
};
pub use coy_presentation as presentation;
pub use coy_presentation::computer_update::{Act as UpdateAct, ComputerUpdate};
pub use coy_presentation::prompt::{FileRefusal, PromptFile};
pub use coy_presentation::rewind::{About, Asked, Back, Left, Told, Way};
pub use coy_presentation::settings::{self, Refused as SettingsRefused, SettingChange, SettingsPage};
pub use coy_presentation::{Activity, ContextUse, Question, Queued, Refused, Route, Row, RunState, WayOn};
pub use coy_presentation::{GoalState, SessionGoal as Goal};
pub use error::PhoneError;
pub use link::{Abilities, Closed, ConnectedFrom, CoreInfo, LinkProblem, LinkState};
pub use mixdog_app_server_client::{Connector, Target, TransportClosed, TransportEvent, TransportHalves, TransportReader, TransportWriter};
pub use mixdog_protocol::{ApprovalRemember, QuestionAnswer};
pub use requests::{Answer, CommandQuestion, CoreOnly, Request, RequestKind, ShellPromptKind};
pub use sessions::{Found, FoundSession, Passage, Session, Sessions};
pub use updates::{ConversationState, Damage, Edit, Run, StepsNow, Update, Updates};
pub use usage::{AmountKind, Context, ContextSize, Plan, PlanAmount, PlanLimit};
