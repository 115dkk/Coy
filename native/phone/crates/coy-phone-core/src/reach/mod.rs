//! Direct connections to hosts. Only a pairing supplies a key; an address never does.

mod dial;
pub(crate) mod hosts;
mod own;
mod pairing;
mod pinned;
mod transport;

pub use mixdog_app_server_client::DialFailure;
pub use own::OwnNetwork;
pub use pairing::{Pairing, PairingError};
pub use pinned::PinnedConnector;

pub use hosts::{Address, Association, Hosts, Problem, StoreError};
pub use mixdog_reach_wire::pairing::{AssociationId, ComparisonCode, PhoneDescription};
pub use mixdog_reach_wire::{KeyDigest, PublicKey, Signer, SignerError, SoftwareKey};
