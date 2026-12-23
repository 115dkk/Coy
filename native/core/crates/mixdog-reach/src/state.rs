//! Phone access as it appears to a local client. The schema and the gateway use the same types.
pub use mixdog_app_protocol::v2::reach::{
    PairingEnd, PairingState, PairingUpdate, ReachFirewall as Firewall, ReachListener as Listener, ReachListenerFailure as ListenerFailure,
    ReachListening as Listening, ReachPairedPhone as PairedPhone, ReachPhoneState as PhoneState, ReachProblem as Problem, ReachProblemReason as PhonesProblem,
    ReachState,
};
