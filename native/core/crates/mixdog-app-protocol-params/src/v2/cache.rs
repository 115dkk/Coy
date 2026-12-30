//! The prompt cache of a conversation: until when the provider holds it, what the core does about that, and the settings
//! (ADR 0026). A client counts the time down itself: the status is sent when it changes, never by a clock.

use serde::{Deserialize, Serialize};

/// Whether the conversation's next request can still be read from the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CacheState {
    /// Until `expiresAt`. A client shows it as gone once that time has passed.
    Live,
    /// `goneWhy` says why; `expiresAt` since when, where that is known.
    Gone,
    /// Something was sent and the provider names no lifetime.
    Unknown,
    /// Nothing was sent.
    None,
}

/// How the lifetime is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CacheProof {
    /// The provider's usage showed the entry written or read.
    Usage,
    /// The route declares a lifetime, counted from the last request.
    Declared,
}

/// Why the next request reads nothing of the entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CacheGoneWhy {
    /// Its lifetime ran out.
    Expired,
    /// The history was rewritten and not sent since.
    Rewritten,
    /// The next request goes to another provider, model or account.
    Provider,
    Model,
    Account,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CacheKeepAction {
    /// The last request again with one token of output.
    Refresh,
    /// A summary, held until somebody comes back after the end.
    Summary,
}

/// Why nothing more is done to keep the entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CacheKeepStopped {
    /// Switched off.
    Off,
    /// The provider has nothing that prolongs an entry.
    Provider,
    /// As many refreshes went out as losing the entry costs.
    Most,
    /// The account's quota refused, or how much of it is left is not known.
    Quota,
    /// The entry ended before a refresh could reach the provider.
    Late,
    /// The refresh found no entry.
    Missed,
    Failed,
}

/// What the core does before the entry ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct CacheKeep {
    /// When it is done, in milliseconds since the Unix epoch; absent once nothing is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub acts_at: Option<i64>,
    pub action: CacheKeepAction,
    /// The refreshes since the conversation's last own request.
    pub done: u32,
    /// How many of them pay.
    pub most: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<CacheKeepStopped>,
    /// Whether the person has stopped it for this conversation: `stopped` is `off` then. `false` is told where something is to come, so that
    /// a client knows that this core can stop it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<bool>,
}

/// Until when the provider holds a conversation's prompt cache. Times are milliseconds since the Unix epoch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct CacheStatus {
    pub state: CacheState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub expires_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub ttl_ms: Option<u64>,
    /// The last use of the entry, which the lifetime counts from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub touched_at: Option<i64>,
    pub proof: CacheProof,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone_why: Option<CacheGoneWhy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep: Option<CacheKeep>,
    /// How often the core has refreshed an entry of this conversation, whatever became of it since. Absent where it never has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refreshed: Option<u32>,
}

/// What is done when the chosen share of the lifetime is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CacheBefore {
    Refresh,
    Summary,
}

/// What happens to a conversation whose cache is gone when its next turn begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CacheWhenGone {
    /// The head takes out of its own context what it no longer needs.
    HeadEdits,
    Summarise,
    Leave,
}

/// Who decides when an entry is refreshed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CacheRule {
    /// The chosen share of the lifetime.
    Share,
    /// The older switch `promptCacheWarming`, which learns from past returns and has no share.
    Learned,
    Off,
}

/// The answer of `config/getPromptCacheSettings` and `config/setPromptCacheSettings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PromptCacheSettings {
    pub keep: bool,
    /// 2 to 20 percent.
    pub share: u8,
    pub before: CacheBefore,
    pub when_gone: CacheWhenGone,
    pub rule: CacheRule,
    /// `false`: a summary was chosen and Auto-compact is off, so the choice does nothing.
    pub before_applies: bool,
    pub when_gone_applies: bool,
}

/// The fields to change; the others stay as they are.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct PromptCacheChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep: Option<bool>,
    /// A whole number from 2 to 20.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", schemars(range(min = 2, max = 20)))]
    pub share: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<CacheBefore>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when_gone: Option<CacheWhenGone>,
}
