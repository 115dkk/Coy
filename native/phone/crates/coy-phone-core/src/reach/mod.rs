//! Direct connections to hosts. Only a pairing supplies a key; an address never does.

mod hosts;

pub use hosts::{Address, Association, Hosts, Problem, StoreError};
pub use mixdog_reach_wire::pairing::{AssociationId, ComparisonCode, PhoneDescription};
pub use mixdog_reach_wire::{KeyDigest, PublicKey, Signer, SignerError, SoftwareKey};
