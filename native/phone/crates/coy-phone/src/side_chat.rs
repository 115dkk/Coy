//! The side chat crosses the binding independently of the conversation, one changed exchange at a time.

use core::presentation::{reading::short_tokens, side_chat as side};
use coy_phone_core as core;

use crate::{ModelChoice, types::place};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SideEdit {
    Splice { at: u32, remove: u32, insert: Vec<SideExchange> },
    Replace { at: u32, item: SideExchange },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SideExchange {
    pub id: String,
    pub question: String,
    pub asked_at: i64,
    pub answer: String,
    pub state: SideState,
    pub trouble: Option<SideTrouble>,
    pub model: String,
    /// As `linked` of a reply.
    #[uniffi(default = None)]
    pub linked: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SideState {
    Running,
    Done,
    Stopped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SideAnswerer {
    pub choice: ModelChoice,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SideInfo {
    pub sending: Option<String>,
    pub is_read: bool,
    pub supported: bool,
    pub trouble: Option<SideTrouble>,
    pub answers: Option<SideAnswerer>,
    pub chosen: Option<SideAnswerer>,
    pub tokens: Option<String>,
    pub cached: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SideTrouble {
    pub why: SideWhy,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SideWhy {
    NoConversation,
    NoModel,
    Busy,
    TooLong,
    OtherVersion,
    Unreachable,
    CutOff,
    NoWords,
    Other,
}

impl From<core::Edit<core::SideItem>> for SideEdit {
    fn from(edit: core::Edit<core::SideItem>) -> Self {
        match edit {
            core::Edit::Splice { at, remove, insert } => {
                Self::Splice { at: place(at), remove: place(remove), insert: insert.into_iter().map(Into::into).collect() }
            }
            core::Edit::Replace { at, item } => Self::Replace { at: place(at), item: item.into() },
        }
    }
}

impl From<core::SideItem> for SideExchange {
    fn from(item: core::SideItem) -> Self {
        let exchange = item.exchange;
        let state = match exchange.state {
            side::SideState::Running => SideState::Running,
            side::SideState::Done => SideState::Done,
            side::SideState::Stopped => SideState::Stopped,
            side::SideState::Failed => SideState::Failed,
        };
        Self {
            id: exchange.id.clone(),
            question: exchange.asked.clone(),
            asked_at: exchange.asked_at,
            answer: exchange.answer.clone(),
            linked: crate::files_seen::linked(&exchange.answer, state == SideState::Running),
            state,
            trouble: side::SideTrouble::in_exchange(&exchange).map(Into::into),
            model: item.name,
        }
    }
}

impl From<core::SideInfo> for SideInfo {
    fn from(info: core::SideInfo) -> Self {
        let answerer =
            |it: core::SideAnswerer| SideAnswerer { choice: ModelChoice { provider: it.choice.provider, model: it.choice.model, effort: None }, name: it.name };
        Self {
            sending: info.sending,
            is_read: info.is_read,
            supported: info.supported,
            trouble: info.trouble.map(Into::into),
            answers: info.answers.map(answerer),
            chosen: info.chosen.map(answerer),
            tokens: info.next.map(|(tokens, _)| short_tokens(tokens)),
            cached: info.next.is_some_and(|(_, cached)| cached),
        }
    }
}

impl From<side::SideTrouble> for SideTrouble {
    fn from(trouble: side::SideTrouble) -> Self {
        let why = match trouble.why {
            side::SideWhy::NoConversation => SideWhy::NoConversation,
            side::SideWhy::NoModel => SideWhy::NoModel,
            side::SideWhy::Busy => SideWhy::Busy,
            side::SideWhy::TooLong => SideWhy::TooLong,
            side::SideWhy::OtherVersion => SideWhy::OtherVersion,
            side::SideWhy::Unreachable => SideWhy::Unreachable,
            side::SideWhy::CutOff => SideWhy::CutOff,
            side::SideWhy::NoWords => SideWhy::NoWords,
            side::SideWhy::Other => SideWhy::Other,
        };
        Self { why, detail: trouble.detail }
    }
}
