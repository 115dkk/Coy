//! What a client on this PC is told: `reach/read`, `reach/updated` and `reach/pairing/updated`.
//!
//! Neither carries the invitation, its secret or the six digits. They pass between the core and the pairing screen alone.

use mixdog_reach_wire::pairing::AssociationId;
use serde::Serialize;

/// The state of phone access.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReachState {
    /// Paired phones may connect.
    pub enabled: bool,
    pub port: u16,
    pub listener: Listener,
    pub phones: Vec<PhoneState>,
    /// The list of phones could not be read or a change to it has not yet been saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listener {
    pub state: Listening,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<ListenerFailure>,
    /// The system's or the store's own words for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Where a phone can dial this PC, with the port, while it listens.
    pub addresses: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Listening {
    /// Access is off and no pairing is under way.
    #[default]
    Off,
    Listening,
    /// It is tried again by itself.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ListenerFailure {
    /// Another program has the port.
    PortTaken,
    /// The secret store does not give this PC's key.
    KeyUnavailable,
    /// The secret store no longer has the key that the paired phones know: they have to be removed and paired again.
    KeyLost,
    /// The system refused for another reason.
    System,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub reason: PhonesProblem,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PhonesProblem {
    /// The list is damaged. It is kept aside when the next phone is paired.
    PhonesDamaged,
    /// The list cannot be read, or a newer Coy wrote it: no phone can be paired either.
    PhonesUnreadable,
    /// The list in memory is in force, but a removed phone could return after a restart.
    PhonesUnwritten,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneState {
    pub id: AssociationId,
    pub name: String,
    /// Empty when the phone did not say.
    pub model: String,
    /// Milliseconds since 1970.
    pub paired_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<u64>,
    pub connected: bool,
}

/// What became of a pairing. `open` comes first, then exactly one of `paired` and `ended`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingUpdate {
    pub pairing_id: String,
    pub state: PairingState,
    /// The phone that was paired, by then no stranger any more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<PairedPhone>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<PairingEnd>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PairingState {
    Open,
    Paired,
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedPhone {
    pub id: AssociationId,
    pub name: String,
    pub model: String,
}

/// Why a pairing ended without a phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
