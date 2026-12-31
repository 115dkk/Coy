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
    /// Compaction. The wire name stays `summary` for older clients.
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
    /// When the next action is due, in milliseconds since the Unix epoch, even if renewal has stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub acts_at: Option<i64>,
    pub action: CacheKeepAction,
    /// `true`: the head tidies its context instead of the action an older client knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits: Option<bool>,
    /// The refreshes since the conversation's last own request.
    pub done: u32,
    /// How many of them pay.
    pub most: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<CacheKeepStopped>,
    /// Whether the person has stopped renewal for this conversation and can take it up again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<bool>,
    /// `true`: the person can stop what comes next, even after stopping renewal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_stop: Option<bool>,
}

/// Tools and system prompt still cached after the conversation was rewritten.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CacheFront {
    /// Estimated from the last request that read or wrote these blocks.
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub tokens: u64,
    /// Milliseconds since the Unix epoch.
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub expires_at: i64,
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
    pub front: Option<CacheFront>,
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
    #[serde(alias = "summary")]
    Compact,
    HeadEdits,
}

/// What is done before a live entry ends when renewal has stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CacheWhenStopped {
    #[default]
    Leave,
    Compact,
    HeadEdits,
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
    #[serde(default)]
    pub when_stopped: CacheWhenStopped,
    pub when_gone: CacheWhenGone,
    pub rule: CacheRule,
    /// `false`: compaction was chosen and Auto-compact is off.
    pub before_applies: bool,
    #[serde(default = "leave_applies")]
    pub when_stopped_applies: bool,
    pub when_gone_applies: bool,
}

// Older cores leave the context alone when renewal stops, regardless of Auto-compact.
fn leave_applies() -> bool {
    true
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
    pub when_stopped: Option<CacheWhenStopped>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when_gone: Option<CacheWhenGone>,
}
