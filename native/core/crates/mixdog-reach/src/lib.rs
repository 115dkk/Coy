//! The Remote gateway (ADR 0023): paired phones reach this core directly, over TLS with keys that a pairing has pinned on
//! both sides, and speak protocol 2 inside it.
//!
//! - [`gateway`]: the whole of it. It owns this PC's key, the list of phones, the port and the connections; the core around it
//!   stands behind the trait [`Core`].
//! - `door`: one socket on its way in. What has not proved a key reaches nothing else and counts against its own bound.
//! - `files`: a phone's connection for one file, which another part of the core serves.
//! - `ceremony` and [`screen`]: a pairing, and the screen it runs on.
//!
//! What a phone and a host share is `mixdog-reach-wire`.

mod addresses;
mod cable;
mod ceremony;
mod cut;
mod door;
mod files;
#[cfg(windows)]
mod firewall;
mod gateway;
mod identity;
mod listen;
mod phones;
#[cfg(any(windows, test))]
mod port_program;
pub mod screen;
mod settings;
pub mod state;
mod strangers;
mod talk;

pub use addresses::invitation_addresses;
pub use files::FilesStream;
pub use files::PageStream;
pub use gateway::Core;
pub use gateway::Gateway;
pub use gateway::GatewayIn;
pub use gateway::Options;
pub use gateway::ReachError;
pub use identity::ACCOUNT;
pub use screen::Look;
pub use screen::PairingScreen;
pub use screen::ScreenProgram;
pub use settings::DEFAULT_PORT;
pub use settings::LOWEST_PORT;
pub use settings::Settings;
pub use state::PairingUpdate;
pub use state::ReachState;
