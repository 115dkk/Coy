//! The invitation: what the QR code of a pairing says.
//!
//! `coy-pair:1:` and base64url without padding of: the host's key digest (32 bytes), a secret (16), the port (2, big endian),
//! the number of addresses (1) and each address as its family (4 or 6) and its octets. Whoever reads it can try to pair,
//! once and for as long as the host shows it; the six digits and the person at the host decide.

use std::fmt;
use std::net::IpAddr;
use std::net::SocketAddr;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use subtle::ConstantTimeEq as _;
use zeroize::Zeroize as _;

use crate::KeyDigest;
use crate::RandomError;

/// What the text starts with: the scheme and the version of what follows.
pub const INVITATION_PREFIX: &str = "coy-pair:1:";

/// The most addresses an invitation carries.
pub const MAX_ADDRESSES: usize = 8;

const FIXED_BYTES: usize = 32 + 16 + 2 + 1;
const MAX_BYTES: usize = FIXED_BYTES + MAX_ADDRESSES * 17;

/// The longest text an invitation can have.
pub const MAX_INVITATION_CHARS: usize = INVITATION_PREFIX.len() + (MAX_BYTES * 4).div_ceil(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvitationError {
    #[error("not an invitation of this version")]
    Prefix,
    #[error("the invitation is damaged")]
    Damaged,
    #[error("the invitation names no port")]
    Port,
    #[error("the invitation has no address, too many, or one that cannot be dialled")]
    Addresses,
}

/// The secret of one invitation. It never appears in a log: `Debug` hides it, and it has no `Display`.
#[derive(Clone)]
pub struct PairingSecret([u8; 16]);

impl PairingSecret {
    pub fn random() -> Result<Self, RandomError> {
        crate::random().map(Self)
    }

    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub(crate) const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// Equality whose time says nothing about where two secrets differ.
    pub(crate) fn matches(&self, other: &[u8; 16]) -> bool {
        self.0.ct_eq(other).into()
    }
}

impl Drop for PairingSecret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for PairingSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PairingSecret(..)")
    }
}

/// An invitation's text, for a QR code. `Debug` hides it; [`as_str`](Self::as_str) is the one way to it.
#[derive(Clone, PartialEq, Eq)]
pub struct InvitationText(String);

impl InvitationText {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for InvitationText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("InvitationText(..)")
    }
}

#[derive(Clone)]
pub struct Invitation {
    host: KeyDigest,
    secret: PairingSecret,
    port: u16,
    addresses: Vec<IpAddr>,
}

impl Invitation {
    /// `addresses` in the order the phone should prefer them: 1 to [`MAX_ADDRESSES`], each once.
    pub fn new(host: KeyDigest, secret: PairingSecret, port: u16, addresses: Vec<IpAddr>) -> Result<Self, InvitationError> {
        if port == 0 {
            return Err(InvitationError::Port);
        }
        let each_once = addresses.iter().enumerate().all(|(at, address)| dialable(address) && !addresses[..at].contains(address));
        if addresses.is_empty() || addresses.len() > MAX_ADDRESSES || !each_once {
            return Err(InvitationError::Addresses);
        }
        Ok(Self { host, secret, port, addresses })
    }

    /// Reads what a camera saw: the exact form [`to_text`](Self::to_text) writes and nothing near it.
    pub fn from_text(text: &str) -> Result<Self, InvitationError> {
        let encoded = text.strip_prefix(INVITATION_PREFIX).ok_or(InvitationError::Prefix)?;
        // As long as the longest invitation: a longer text does not fit and is refused.
        let mut bytes = zeroize::Zeroizing::new([0; MAX_BYTES]);
        let read = URL_SAFE_NO_PAD.decode_slice(encoded, bytes.as_mut_slice()).map_err(|_| InvitationError::Damaged)?;
        let mut rest = &bytes[..read];
        let host = KeyDigest::from_bytes(take(&mut rest)?);
        let secret = PairingSecret::from_bytes(take(&mut rest)?);
        let port = u16::from_be_bytes(take(&mut rest)?);
        let [count] = take(&mut rest)?;
        let mut addresses = Vec::new();
        for _ in 0..count {
            addresses.push(match take(&mut rest)? {
                [4] => IpAddr::from(take::<4>(&mut rest)?),
                [6] => IpAddr::from(take::<16>(&mut rest)?),
                [_] => return Err(InvitationError::Damaged),
            });
        }
        if !rest.is_empty() {
            return Err(InvitationError::Damaged);
        }
        Self::new(host, secret, port, addresses)
    }

    pub fn to_text(&self) -> InvitationText {
        let mut bytes = zeroize::Zeroizing::new(Vec::with_capacity(MAX_BYTES));
        bytes.extend_from_slice(self.host.as_bytes());
        bytes.extend_from_slice(self.secret.as_bytes());
        bytes.extend_from_slice(&self.port.to_be_bytes());
        bytes.push(self.addresses.len() as u8);
        for address in &self.addresses {
            match address {
                IpAddr::V4(address) => {
                    bytes.push(4);
                    bytes.extend_from_slice(&address.octets());
                }
                IpAddr::V6(address) => {
                    bytes.push(6);
                    bytes.extend_from_slice(&address.octets());
                }
            }
        }
        let mut text = INVITATION_PREFIX.to_owned();
        URL_SAFE_NO_PAD.encode_string(bytes.as_slice(), &mut text);
        InvitationText(text)
    }

    /// The digest of the only key the phone may meet at any of the addresses.
    pub fn host(&self) -> KeyDigest {
        self.host
    }

    pub fn secret(&self) -> &PairingSecret {
        &self.secret
    }

    /// Where to dial, in the order of preference. An address is a hint; the key decides.
    pub fn endpoints(&self) -> impl Iterator<Item = SocketAddr> + '_ {
        self.addresses.iter().map(|address| SocketAddr::new(*address, self.port))
    }
}

/// Neither the secret nor anything it could be found from.
impl fmt::Debug for Invitation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Invitation").field("port", &self.port).field("addresses", &self.addresses.len()).finish_non_exhaustive()
    }
}

/// An address one host can be dialled at with nothing but its digits. A loopback address is one: the host may run on the phone
/// itself. An IPv6 link-local address is none without the name of an interface, which differs on every device.
fn dialable(address: &IpAddr) -> bool {
    let link_local = matches!(address, IpAddr::V6(address) if address.is_unicast_link_local() || address.to_ipv4_mapped().is_some());
    let broadcast = matches!(address, IpAddr::V4(address) if address.is_broadcast());
    !(address.is_unspecified() || address.is_multicast() || broadcast || link_local)
}

fn take<const N: usize>(rest: &mut &[u8]) -> Result<[u8; N], InvitationError> {
    let (taken, after) = rest.split_first_chunk::<N>().ok_or(InvitationError::Damaged)?;
    *rest = after;
    Ok(*taken)
}
