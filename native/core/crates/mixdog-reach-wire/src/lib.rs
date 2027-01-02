//! What the two ends of a direct phone connection share (ADR 0010, ADR 0023): a **host**, which listens and runs the core,
//! and a **phone**, which dials it.
//!
//! - [`key`]: P-256 keys in one form, their digests, and the [`Signer`] a private key stands behind.
//! - [`tls`]: the one TLS configuration of each end: TLS 1.3, raw public keys on both sides, nothing resumed.
//! - [`invitation`]: the text of the QR code a pairing starts with.
//! - [`pairing`]: the messages of a pairing and both ends of it as steps from a message to the next one.
//! - [`contract`]: the number that lets a phone in, and what a host answers when it does not.
//!
//! No I/O, no clock and no async runtime: the callers own the sockets and the deadlines. The crate builds for Android too,
//! where the private key stays in the Keystore.

pub mod contract;
pub mod invitation;
pub mod key;
mod name;
pub mod page;
pub mod pairing;
pub mod tls;

use ring::rand::SecureRandom as _;

pub use invitation::Invitation;
pub use invitation::InvitationText;
pub use invitation::PairingSecret;
pub use key::KeyDigest;
pub use key::PublicKey;
pub use key::Signer;
pub use key::SignerError;
pub use key::SoftwareKey;
pub use name::MAX_NAME_CHARS;
pub use name::clean_name;

/// The TLS library both ends configure here, for the callers that own the sockets.
pub use rustls;

/// The system's random source did not answer; nothing that needs an unguessable value goes on without one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the system's random source does not answer")]
pub struct RandomError;

/// Bytes nobody can guess, from the system's random source.
pub(crate) fn random<const N: usize>() -> Result<[u8; N], RandomError> {
    let mut bytes = [0; N];
    ring::rand::SystemRandom::new().fill(&mut bytes).map_err(|_| RandomError)?;
    Ok(bytes)
}
