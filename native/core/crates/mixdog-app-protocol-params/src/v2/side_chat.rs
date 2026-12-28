//! The conversation beside a thread. Its exchanges never become turns of the thread.

use mixdog_protocol::OpId;
use mixdog_protocol::ThreadId;
use serde::Deserialize;
use serde::Serialize;

use super::params::has_op_id;

// These keys are always present, even when null. `schemars(required)` alone removes null from an Option's schema.
#[cfg(feature = "codegen")]
fn nullable<T: schemars::JsonSchema>(generator: &mut schemars::r#gen::SchemaGenerator) -> schemars::schema::Schema {
    generator.subschema_for::<Option<T>>()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SideModel {
    pub provider: String,
    pub model: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SideState {
    Running,
    Done,
    Stopped,
    Failed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SideUsage {
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub input: u64,
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub cached: u64,
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub output: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SideExchange {
    pub id: String,
    pub asked: String,
    /// Unix time in milliseconds.
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub asked_at: i64,
    /// The whole answer so far, not a delta.
    pub answer: String,
    pub state: SideState,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[cfg_attr(feature = "codegen", schemars(schema_with = "nullable::<String>"))]
    pub error: Option<String>,
    pub provider: String,
    pub model: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[cfg_attr(feature = "codegen", schemars(schema_with = "nullable::<SideUsage>"))]
    pub usage: Option<SideUsage>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SideNext {
    /// Estimated input for the next question.
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub tokens: u64,
    /// How much of that input was sent to the same model in the same form.
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub again: u64,
}

/// Result of `sideChat/read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SideChat {
    pub thread_id: ThreadId,
    /// Oldest first.
    pub exchanges: Vec<SideExchange>,
    /// The person's choice for all side chats, or null when Coy chooses.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[cfg_attr(feature = "codegen", schemars(schema_with = "nullable::<SideModel>"))]
    pub model: Option<SideModel>,
    /// Who would answer now, or null if no model is available.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[cfg_attr(feature = "codegen", schemars(schema_with = "nullable::<SideModel>"))]
    pub answers: Option<SideModel>,
    pub next: SideNext,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SideChatReadParams {
    pub thread_id: ThreadId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SideChatSendParams {
    pub op_id: OpId,
    pub thread_id: ThreadId,
    #[serde(deserialize_with = "question")]
    pub text: String,
}

fn question<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text = String::deserialize(deserializer)?;
    if text.trim().is_empty() {
        return Err(serde::de::Error::custom("The question is empty."));
    }
    Ok(text)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SideChatSendResponse {
    pub exchange_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SideChatStopParams {
    pub op_id: OpId,
    pub thread_id: ThreadId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SideChatClearParams {
    pub op_id: OpId,
    pub thread_id: ThreadId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SideChatSetModelParams {
    pub op_id: OpId,
    /// Only an explicit null asks Coy to choose again.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[cfg_attr(feature = "codegen", schemars(schema_with = "nullable::<SideModel>"))]
    pub model: Option<SideModel>,
}

has_op_id!(SideChatSendParams, SideChatStopParams, SideChatClearParams, SideChatSetModelParams);

/// `sideChat/updated` on the thread feed. Replace the exchange by id, or clear all exchanges on null.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SideChatUpdatedNotification {
    pub thread_id: ThreadId,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[cfg_attr(feature = "codegen", schemars(schema_with = "nullable::<SideExchange>"))]
    pub exchange: Option<SideExchange>,
}
