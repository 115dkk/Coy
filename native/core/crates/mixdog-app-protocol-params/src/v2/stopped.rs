//! Who goes on when a safeguard of a provider has stopped an answer (ADR 0037).

use serde::{Deserialize, Serialize};

/// Who goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StoppedBy {
    /// Another model that the provider picks, where it has one for that (Anthropic). As without a choice.
    Provider,
    /// The model of `route`, of any provider, for the rest of that turn.
    Model,
    /// Nobody: the turn ends and says why.
    Nobody,
}

/// The picked model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct StoppedRoute {
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// The answer of `config/getWhenStopped` and `config/setWhenStopped`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct WhenStoppedSettings {
    pub by: StoppedBy,
    /// What the settings file holds does not read, so it is as if nothing were chosen.
    pub unread: bool,
    /// The model picked last. It counts only with `by: model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<StoppedRoute>,
}

/// The fields to change; the others stay as they are. A model that is not known, or cannot take over a turn, is refused with the reason.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct WhenStoppedChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<StoppedBy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<StoppedRoute>,
}
