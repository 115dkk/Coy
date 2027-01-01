//! The question, the choices that go with it and the message to put in the field.

use crate::{Say, SessionItem};
use coy_phone_core as core;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct About {
    pub name: Say,
    pub tag: Option<Say>,
}

impl From<core::About> for About {
    fn from(item: core::About) -> Self {
        Self { name: item.name.into(), tag: item.tag.map(Into::into) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Told {
    pub line: Say,
    pub why: Option<Say>,
    pub about: Vec<About>,
}

impl From<core::Told> for Told {
    fn from(told: core::Told) -> Self {
        Self { line: told.line.into(), why: told.why.map(Into::into), about: told.about.into_iter().map(Into::into).collect() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Left {
    Stuck { told: Told },
    Over { told: Told },
}

impl From<core::Left> for Left {
    fn from(left: core::Left) -> Self {
        match left {
            core::Left::Stuck(told) => Self::Stuck { told: told.into() },
            core::Left::Over(told) => Self::Over { told: told.into() },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Undo {
    pub operation: String,
    pub goes_on: bool,
    pub unfinished: bool,
    pub kept: Option<Left>,
}

impl From<core::Undo> for Undo {
    fn from(undo: core::Undo) -> Self {
        Self { operation: undo.operation, goes_on: undo.goes_on, unfinished: undo.unfinished, kept: undo.kept.map(Into::into) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Back {
    Undo { position: String, token: String, files: bool },
    ConversationOnly { position: String },
}

impl From<core::Back> for Back {
    fn from(back: core::Back) -> Self {
        match back {
            core::Back::Undo { position, token, files } => Self::Undo { position, token, files },
            core::Back::ConversationOnly { position } => Self::ConversationOnly { position },
        }
    }
}

impl From<Back> for core::Back {
    fn from(back: Back) -> Self {
        match back {
            Back::Undo { position, token, files } => Self::Undo { position, token, files },
            Back::ConversationOnly { position } => Self::ConversationOnly { position },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WayBack {
    pub label: Say,
    pub back: Back,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Asked {
    pub files: Vec<About>,
    pub ends: Vec<About>,
    pub notes: Vec<Say>,
    pub ways: Vec<WayBack>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum GoingBack {
    Ask { asked: Asked },
    Refused { told: Told },
}

impl From<core::GoingBack> for GoingBack {
    fn from(result: core::GoingBack) -> Self {
        match result {
            core::GoingBack::Refused(told) => Self::Refused { told: told.into() },
            core::GoingBack::Ask { asked, choices } => {
                let ways = asked
                    .ways
                    .into_iter()
                    .zip(choices)
                    .map(|(way, back)| WayBack { label: core::settings::Say::from(way.label()).into(), back: back.into() })
                    .collect();
                let asked = Asked {
                    files: asked.files.into_iter().map(Into::into).collect(),
                    ends: asked.ends.into_iter().map(Into::into).collect(),
                    notes: asked.notes.into_iter().map(Into::into).collect(),
                    ways,
                };
                Self::Ask { asked }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReturnedFile {
    pub name: String,
    pub mime: String,
    pub bytes: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Returned {
    pub text: String,
    pub attachments: Vec<ReturnedFile>,
    pub lost: bool,
}

impl From<core::Returned> for Returned {
    fn from(prompt: core::Returned) -> Self {
        let attachments = prompt.attachments.into_iter().map(|file| ReturnedFile { name: file.name, mime: file.mime, bytes: file.bytes }).collect();
        Self { text: prompt.text, attachments, lost: prompt.lost }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WentBack {
    pub prompt: Option<Returned>,
    pub left: Option<Left>,
    pub operation: Option<String>,
    pub changed: Option<GoingBack>,
}

impl From<core::WentBack> for WentBack {
    fn from(result: core::WentBack) -> Self {
        Self { prompt: result.prompt.map(Into::into), left: result.left.map(Into::into), operation: result.operation, changed: result.changed.map(Into::into) }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum Branch {
    /// `prompt`: the message that it goes on from. After a reply there is none.
    Opened {
        session: SessionItem,
        prompt: Option<Returned>,
    },
    Refused {
        told: Told,
    },
}

impl From<core::Branch> for Branch {
    fn from(branch: core::Branch) -> Self {
        match branch {
            core::Branch::Opened { session, prompt } => Self::Opened { session: session.into(), prompt: prompt.map(Into::into) },
            core::Branch::Refused(told) => Self::Refused { told: told.into() },
        }
    }
}
