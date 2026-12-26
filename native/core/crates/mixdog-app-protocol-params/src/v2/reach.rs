//! What a client on this PC is told: `reach/read`, `reach/updated` and `reach/pairing/updated`.
//!
//! Neither carries the invitation, its secret or the six digits. They pass between the core and the pairing screen alone.

use super::params::has_op_id;
use mixdog_protocol::OpId;
use serde::Deserialize;
use serde::Serialize;

/// The state of phone access.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct ReachState {
    /// Paired phones may connect.
    pub enabled: bool,
    pub port: u16,
    pub listener: ReachListener,
    #[serde(default)]
    pub outside: ReachOutside,
    pub phones: Vec<ReachPhoneState>,
    /// The list of phones could not be read or a change to it has not yet been saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<ReachProblem>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct ReachListener {
    pub state: ReachListening,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<ReachListenerFailure>,
    /// The system's or the store's own words for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Where a phone can dial this PC, with the port, while it listens.
    pub addresses: Vec<String>,
    /// Whether Windows Firewall allows this program inbound TCP on this port for at least some peers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub firewall: Option<ReachFirewall>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ReachFirewall {
    Allowed,
    Blocked,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ReachListening {
    /// Access is off and no pairing is under way.
    #[default]
    Off,
    Listening,
    /// It is tried again by itself.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ReachListenerFailure {
    /// Another program has the port.
    PortTaken,
    /// The secret store does not give this PC's key.
    KeyUnavailable,
    /// The secret store no longer has the key that the paired phones know: they have to be removed and paired again.
    KeyLost,
    /// The system refused for another reason.
    System,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReachProblem {
    pub reason: ReachProblemReason,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ReachProblemReason {
    /// The list is damaged. It is kept aside when the next phone is paired.
    PhonesDamaged,
    /// The list cannot be read, or a newer Coy wrote it: no phone can be paired either.
    PhonesUnreadable,
    /// The list in memory is in force, but a removed phone could return after a restart.
    PhonesUnwritten,
    SettingsUnreadable,
    SettingsUnwritten,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct ReachPhoneState {
    pub id: String,
    pub name: String,
    /// Empty when the phone did not say.
    pub model: String,
    /// Milliseconds since 1970.
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub paired_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub last_seen_at: Option<u64>,
    pub connected: bool,
}

/// What became of a pairing. `open` comes first, then exactly one of `paired` and `ended`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct PairingUpdate {
    pub pairing_id: String,
    pub state: PairingState,
    /// The phone that was paired, by then no stranger any more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<ReachPairedPhone>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<PairingEnd>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PairingState {
    Open,
    Paired,
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReachPairedPhone {
    pub id: String,
    pub name: String,
    pub model: String,
}

/// Why a pairing ended without a phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PairingEnd {
    /// The person left it.
    Left,
    /// The person said that the numbers differ.
    Different,
    /// Nothing was pressed for ten minutes.
    Idle,
    /// A client ended it, or the core stops.
    Cancelled,
    /// The pairing screen did not come up, or it went away.
    Screen,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReachReadParams {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct ReachWriteParams {
    pub op_id: OpId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outside: Option<ReachOutsideSettings>,
}
has_op_id!(ReachWriteParams);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReachPairingStartParams {
    pub op_id: OpId,
    pub look: ReachLook,
}
has_op_id!(ReachPairingStartParams);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReachPairingCancelParams {
    pub op_id: OpId,
    pub pairing_id: String,
}
has_op_id!(ReachPairingCancelParams);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReachPhoneRenameParams {
    pub op_id: OpId,
    pub id: String,
    pub name: String,
}
has_op_id!(ReachPhoneRenameParams);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReachPhoneRemoveParams {
    pub op_id: OpId,
    pub id: String,
}
has_op_id!(ReachPhoneRemoveParams);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReachLook {
    pub theme: String,
    pub locale: String,
    pub reduced_motion: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReachPairingStarted {
    pub pairing_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReachOutsideSettings {
    pub on: bool,
    /// `auto`, `forward <port>` or `fixed <address>:<port>`.
    pub way: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct ReachOutside {
    pub on: bool,
    pub way: String,
    pub state: ReachOutsideState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<ReachOutsideReason>,
    /// A candidate, not proof that a phone gets through.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// Last proof of a paired key from another network, in milliseconds since 1970.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(type = "number"))]
    pub last_came_at: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ReachOutsideState {
    Off,
    Opening,
    Open,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ReachOutsideReason {
    NoRouter,
    Refused,
    BehindAnother,
    NoNetwork,
    PublicAddressUnavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReachWays {
    pub ways: Vec<ReachWay>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReachWay {
    pub address: String,
    pub kind: ReachWayKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ReachWayKind {
    Home,
    Outside,
    Vpn,
}

// A previous core did not offer outside access. Its state still describes the paired phones.
impl Default for ReachOutside {
    fn default() -> Self {
        Self { on: false, way: "auto".into(), state: ReachOutsideState::Off, reason: None, address: None, last_came_at: None }
    }
}
