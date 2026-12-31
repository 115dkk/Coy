//! Standing memory belongs to a project or to all projects. Only an explicit null names the latter.

use mixdog_protocol::OpId;
use serde::{Deserialize, Serialize};

use super::params::has_op_id;

#[cfg(feature = "codegen")]
fn nullable<T: schemars::JsonSchema>(generator: &mut schemars::r#gen::SchemaGenerator) -> schemars::schema::Schema {
    generator.subschema_for::<Option<T>>()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct MemoryReadEntriesParams {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MemoryChangeEntryParams {
    pub op_id: OpId,
    pub change: MemoryChange,
}

has_op_id!(MemoryChangeEntryParams);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct MemoryDestination {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[cfg_attr(feature = "codegen", schemars(schema_with = "nullable::<String>"))]
    pub project: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum MemoryChange {
    Add {
        #[serde(deserialize_with = "Deserialize::deserialize")]
        #[cfg_attr(feature = "codegen", schemars(schema_with = "nullable::<String>"))]
        project: Option<String>,
        text: String,
    },
    Edit {
        #[serde(deserialize_with = "Deserialize::deserialize")]
        #[cfg_attr(feature = "codegen", schemars(schema_with = "nullable::<String>"))]
        project: Option<String>,
        revision: String,
        id: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "codegen", ts(optional))]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "codegen", ts(optional))]
        topic: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "codegen", ts(optional))]
        to: Option<MemoryDestination>,
    },
    Delete {
        #[serde(deserialize_with = "Deserialize::deserialize")]
        #[cfg_attr(feature = "codegen", schemars(schema_with = "nullable::<String>"))]
        project: Option<String>,
        revision: String,
        id: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum MemoryState {
    Off,
    Starting,
    Ready,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
pub struct MemoryFailure {
    pub code: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MemoryEntries {
    pub enabled: bool,
    pub state: MemoryState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(optional))]
    pub step: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[cfg_attr(feature = "codegen", schemars(schema_with = "nullable::<MemoryFailure>"))]
    pub failure: Option<MemoryFailure>,
    pub history_paused: bool,
    pub groups: Vec<MemoryGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
pub struct MemoryGroup {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[cfg_attr(feature = "codegen", schemars(schema_with = "nullable::<String>"))]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(optional))]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(optional))]
    pub folder: Option<String>,
    pub revision: String,
    pub entries: Vec<MemoryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
pub struct MemoryEntry {
    /// One-based position in this revision of the group.
    pub id: u32,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(optional))]
    pub topic: Option<String>,
}
