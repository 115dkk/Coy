//! The files that pass between this computer and its phones (ADR 0027): `files/*`. The bytes have a connection of their own; these
//! are the words about them.
//!
//! A phone and a client of this computer see the same transfer differently. A phone never hears a path of the computer (`place`),
//! and a client never the stamp of the source, which is between the two ends of the bytes.

use super::params::has_op_id;
use mixdog_protocol::OpId;
use mixdog_protocol::ThreadId;
use serde::Deserialize;
use serde::Serialize;

/// One file on its way, or one that was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct FileTransfer {
    /// 32 lower-case hexadecimal digits.
    pub id: String,
    /// The phone at the other end, as `reach/read` names it.
    pub phone: String,
    pub way: FileWay,
    pub name: String,
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub size: u64,
    pub from: FileFrom,
    /// What the file is for, in the words of whoever sends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The session a file for the computer goes to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    pub state: FileState,
    /// Why it `failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<FileFailure>,
    /// The bytes that have passed.
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub held: u64,
    /// Where it landed on this computer. Not for a phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// What tells this version of the source from another. For the phone alone, which compares it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stamp: Option<String>,
    /// Milliseconds since 1970: when it was offered, and when its state last changed.
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub at: u64,
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub changed_at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FileWay {
    ToPhone,
    ToComputer,
}

/// Who sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FileFrom {
    Person,
    Agent { session: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FileState {
    /// The phone has not answered.
    Offered,
    /// Agreed, and nobody is connected for it now. The phone dials.
    Waiting,
    Moving,
    /// By either side. Nobody dials until it is resumed.
    Paused,
    /// The file is there, whole.
    Done,
    /// The phone did not want it.
    Refused,
    Cancelled,
    /// `why` says what a person has to do. What came is kept while it can still be of use, and `files/resume` goes on from there.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FileFailure {
    /// The source is not what was offered any more. It has to be offered again.
    Changed,
    /// No room on the receiving side.
    NoSpace,
    /// The sending side cannot read the source.
    Unreadable,
    /// The receiving side cannot write the file.
    Unwritable,
    /// The phone does not know it, or not any more.
    UnknownOffer,
    /// The phone was removed.
    PhoneRemoved,
    /// The two sides did not understand each other.
    Protocol,
}

/// The answer to every `files/` call that changes a transfer, and the news of `files/changed`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FileNews {
    pub transfer: FileTransfer,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilesListParams {}

/// The newest first. A phone sees its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FilesListResponse {
    pub transfers: Vec<FileTransfer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct FilesSendParams {
    pub op_id: OpId,
    pub phone: String,
    /// The whole path of a file of this computer.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
has_op_id!(FilesSendParams);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct FilesOfferParams {
    pub op_id: OpId,
    /// 16 random bytes as 32 lower-case hexadecimal digits, of the phone's making. The same id again is the same offer.
    pub id: String,
    pub name: String,
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub size: u64,
    pub stamp: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The session the file is for. It lands in that session's folder, else in `Coy` in the downloads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
}
has_op_id!(FilesOfferParams);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilesAnswerParams {
    pub op_id: OpId,
    pub id: String,
    pub accept: bool,
}
has_op_id!(FilesAnswerParams);

/// Params of `files/pause`, `files/resume` and `files/cancel`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilesTransferParams {
    pub op_id: OpId,
    pub id: String,
}
has_op_id!(FilesTransferParams);
