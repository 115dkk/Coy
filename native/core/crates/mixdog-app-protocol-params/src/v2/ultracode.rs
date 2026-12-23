//! The runs of ultracode as clients see them (ADR 0022): `ultracode/list`, `ultracode/read`, `ultracode/stop` and
//! `ultracode/run/updated`.

use mixdog_protocol::*;
use serde::Deserialize;
use serde::Serialize;

use super::params::has_op_id;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum UltracodeRunState {
    Running,
    Done,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum UltracodeAgentState {
    /// Asked for; as many work as may at once.
    Queued,
    Running,
    Done,
    Failed,
    Stopped,
    /// Its answer was taken from the run this one started again from. No agent works for it.
    Kept,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct UltracodeAgent {
    /// Its place among the calls of the run, from 0.
    pub index: u32,
    pub label: String,
    pub state: UltracodeAgentState,
    /// The sub-agent session it works in, which reads like any other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub started_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub ended_at: Option<i64>,
    /// Why it has no answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct UltracodePhase {
    /// Empty for the agents that belong to none.
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub agents: Vec<UltracodeAgent>,
}

/// How many agents of the run stand where. `failed` counts those that were stopped too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UltracodeCounts {
    pub queued: u32,
    pub running: u32,
    pub done: u32,
    pub failed: u32,
    pub kept: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct UltracodeRun {
    /// Also the id of its background task, and what `toolMeta.runId` of the call that started it names.
    pub id: String,
    pub name: String,
    pub description: String,
    pub state: UltracodeRunState,
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub ended_at: Option<i64>,
    pub phases: Vec<UltracodePhase>,
    pub agents: UltracodeCounts,
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub budget: Option<u64>,
    /// The last 50 lines.
    pub log: Vec<String>,
    /// The start of the result as JSON, at most 4,000 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Params of `ultracode/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UltracodeListParams {
    pub thread_id: ThreadId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UltracodeListResponse {
    /// Oldest first.
    pub runs: Vec<UltracodeRun>,
}

/// Params of `ultracode/read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UltracodeReadParams {
    pub run_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UltracodeReadResponse {
    pub thread_id: ThreadId,
    pub run: UltracodeRun,
    pub script: String,
    /// All lines.
    pub log: Vec<String>,
}

/// Params of `ultracode/stop`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UltracodeStopParams {
    pub op_id: OpId,
    pub run_id: String,
}

has_op_id!(UltracodeStopParams);

/// Params of `ultracode/run/updated`: how a run of the thread stands now. At most four a second for each run, and always the last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UltracodeRunUpdatedParams {
    pub thread_id: ThreadId,
    pub run: UltracodeRun,
}
