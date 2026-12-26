// SPDX-License-Identifier: Apache-2.0
// The commitment and the six digits after `crates/service-protocol/src/pairing/{reveal,frozen}.rs` of
// https://github.com/115dkk/Windows_UAC_Remote_Controller, relicensed for Coy (ADR 0004).
//! A pairing, both ends of it, without a socket and without a clock.
//!
//! Over a connection of [`Alpn::Pairing`](crate::tls::Alpn::Pairing) with a WebSocket at
//! [`UPGRADE_PATH`](crate::contract::UPGRADE_PATH), one JSON object to a text frame, [`MAX_MESSAGE_BYTES`] at most:
//!
//! ```text
//! phone → host  hello      { version, secret, commitment, phone: { name, model } }
//! host → phone  challenge  { random }
//! phone → host  reveal     { reveal }
//!               the phone shows the six digits, and the person types them at the host, which compares
//! host → phone  paired     { associationId, hostName }   or   refused { reason }
//! ```
//!
//! Each step is a value that takes the peer's next message and becomes the next step, so a step cannot be left out, repeated
//! or taken early. Any error is the end: the connection is closed, and the phone starts again from a new code.
//!
//! **Why the digits can be trusted.** They are made of both keys, the invitation's secret and a random value from each side.
//! The phone binds itself to its value ([`commitment`]) before it sees the host's, and the host draws its own only then. So
//! nobody between the two, not even somebody who has read the QR code, can look for a value that makes both show the same
//! digits: there is one try, at one in a million. That holds only while an invitation is good for one try, which is why
//! [`HostSide`] is spent by the first phone that knows the secret.
//!
//! The keys come from the TLS handshake that proved them ([`tls::peer`](crate::tls::peer)), never from a message.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest as _;
use sha2::Sha256;

use crate::Invitation;
use crate::KeyDigest;
use crate::PairingSecret;
use crate::PublicKey;
use crate::RandomError;
use crate::clean_name;

/// The version of the messages, in `hello`.
pub const PAIRING_VERSION: u32 = 1;

/// The longest message either end reads.
pub const MAX_MESSAGE_BYTES: usize = 2048;

const COMMITMENT_DOMAIN: &[u8] = b"coy/pairing-commitment/1\0";
const CODE_DOMAIN: &[u8] = b"coy/pairing-code/1\0";

/// Why a pairing did not go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PairingError {
    #[error("the message is longer than any of a pairing")]
    TooLong,
    #[error("the message is not one of a pairing")]
    Malformed,
    #[error("the message is not the one that was due")]
    OutOfOrder,
    #[error("the other side speaks another version of the pairing")]
    Version,
    #[error("the phone does not know the code that is shown")]
    Secret,
    #[error("the code was used already")]
    Spent,
    #[error("the phone did not reveal the value it had bound itself to")]
    Commitment,
    #[error("both sides have the same key")]
    SameKey,
    /// Only on the phone.
    #[error("the host refused: {0}")]
    Refused(RefusedReason),
    #[error(transparent)]
    Random(#[from] RandomError),
}

/// Why a host ends a pairing, as it tells the phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RefusedReason {
    /// The host speaks another version of the pairing.
    Version,
    /// Another try was made with this code already.
    Used,
    /// The person said that the numbers differ.
    Different,
    /// The time of the code is over.
    Expired,
    /// The person left the pairing.
    Cancelled,
    /// Something went wrong at the host.
    Failed,
}

impl fmt::Display for RefusedReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Version => "it speaks another version of the pairing",
            Self::Used => "the code was used already",
            Self::Different => "the numbers differ",
            Self::Expired => "the code is too old",
            Self::Cancelled => "the pairing was left",
            Self::Failed => "it could not finish the pairing",
        })
    }
}

/// What a phone says of itself. A stranger's text until the person has confirmed the pairing, so both parts went through
/// [`clean_name`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhoneDescription {
    name: String,
    model: String,
}

impl PhoneDescription {
    /// A phone without a name of its own goes by its model. `None` when neither says anything.
    pub fn new(name: &str, model: &str) -> Option<Self> {
        let model = clean_name(model);
        let name = clean_name(name).or_else(|| model.clone())?;
        Some(Self { model: model.unwrap_or_default(), name })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Empty when the phone did not say.
    pub fn model(&self) -> &str {
        &self.model
    }
}

/// The name of a pairing's result on both ends: 32 lower-case hexadecimal digits.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AssociationId(String);

impl AssociationId {
    pub fn random() -> Result<Self, RandomError> {
        let bytes: [u8; 16] = crate::random()?;
        Ok(Self(bytes.iter().map(|byte| format!("{byte:02x}")).collect()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for AssociationId {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let shaped = text.len() == 32 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        shaped.then_some(Self(text)).ok_or("not the id of an association")
    }
}

impl From<AssociationId> for String {
    fn from(id: AssociationId) -> Self {
        id.0
    }
}

impl fmt::Display for AssociationId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The six digits that the phone shows and a person types at the host. The host shows them to nobody (ADR 0044), so `Debug` hides them.
#[derive(Clone, PartialEq, Eq)]
pub struct ComparisonCode(String);

impl ComparisonCode {
    /// Six digits, leading zeros included.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ComparisonCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ComparisonCode(..)")
    }
}

/// What the phone binds itself to in `hello`:
/// `SHA-256(domain ‖ secret ‖ host key digest ‖ phone key digest ‖ reveal)`.
fn commitment(secret: &PairingSecret, host: KeyDigest, phone: KeyDigest, reveal: &[u8; 32]) -> [u8; 32] {
    let digest = Sha256::new().chain_update(COMMITMENT_DOMAIN).chain_update(secret.as_bytes());
    digest.chain_update(host.as_bytes()).chain_update(phone.as_bytes()).chain_update(reveal).finalize().into()
}

/// `SHA-256(domain ‖ host key digest ‖ phone key digest ‖ secret ‖ random ‖ reveal) mod 1,000,000`, the whole hash taken as one
/// big-endian number.
fn comparison_code(host: KeyDigest, phone: KeyDigest, secret: &PairingSecret, random: &[u8; 32], reveal: &[u8; 32]) -> ComparisonCode {
    let digest = Sha256::new().chain_update(CODE_DOMAIN).chain_update(host.as_bytes()).chain_update(phone.as_bytes());
    let hash: [u8; 32] = digest.chain_update(secret.as_bytes()).chain_update(random).chain_update(reveal).finalize().into();
    let code = hash.iter().fold(0u32, |rest, byte| (rest * 256 + u32::from(*byte)) % 1_000_000);
    ComparisonCode(format!("{code:06}"))
}

/// Fixed-length bytes as base64url without padding.
struct Bytes<const N: usize>([u8; N]);

impl<const N: usize> Serialize for Bytes<N> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&URL_SAFE_NO_PAD.encode(self.0))
    }
}

impl<'de, const N: usize> Deserialize<'de> for Bytes<N> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let mut bytes = [0; N];
        match URL_SAFE_NO_PAD.decode_slice(text, &mut bytes) {
            Ok(read) if read == N => Ok(Self(bytes)),
            // The error names no value: the text may be the secret.
            _ => Err(serde::de::Error::custom("not the bytes that belong here")),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Described {
    name: String,
    model: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
enum Message {
    Hello { version: u32, secret: Bytes<16>, commitment: Bytes<32>, phone: Described },
    Challenge { random: Bytes<32> },
    Reveal { reveal: Bytes<32> },
    Paired { association_id: AssociationId, host_name: String },
    Refused { reason: RefusedReason },
}

impl Message {
    fn read(text: &str) -> Result<Self, PairingError> {
        if text.len() > MAX_MESSAGE_BYTES {
            return Err(PairingError::TooLong);
        }
        serde_json::from_str(text).map_err(|_| PairingError::Malformed)
    }

    fn write(&self) -> String {
        serde_json::to_string(self).expect("strings and numbers are JSON")
    }
}

/// Whether `text` is a `hello` of another version, which may have other fields than this one's.
fn is_of_another_version(text: &str) -> bool {
    #[derive(Deserialize)]
    struct Hello {
        r#type: String,
        version: u32,
    }
    serde_json::from_str::<Hello>(text).is_ok_and(|hello| hello.r#type == "hello" && hello.version != PAIRING_VERSION)
}

/// What the host tells a phone instead of `paired`, at whatever step the pairing ends.
pub fn refused(reason: RefusedReason) -> String {
    Message::Refused { reason }.write()
}

/// The host's end of one invitation. It lives as long as the code is shown and hears the first message of every connection
/// made meanwhile; the first phone that knows the secret spends it.
pub struct HostSide {
    host: KeyDigest,
    /// `None` once a phone knew it.
    secret: Option<PairingSecret>,
}

impl HostSide {
    pub fn new(invitation: &Invitation) -> Self {
        Self { host: invitation.host(), secret: Some(invitation.secret().clone()) }
    }

    /// Whether a phone has had its try.
    pub fn is_spent(&self) -> bool {
        self.secret.is_none()
    }

    /// The first message of a phone whose handshake proved `phone`. A stranger that does not know the secret changes
    /// nothing. Whoever knows it has the one try this invitation has, whatever comes of it.
    pub fn hello(&mut self, phone: &PublicKey, text: &str) -> Result<HostChallenges, PairingError> {
        let phone = phone.digest();
        if phone == self.host {
            return Err(PairingError::SameKey);
        }
        let message = match Message::read(text) {
            Err(PairingError::TooLong) => return Err(PairingError::TooLong),
            _ if is_of_another_version(text) => return Err(PairingError::Version),
            message => message?,
        };
        let Message::Hello { version: _, secret: presented, commitment, phone: described } = message else {
            return Err(PairingError::OutOfOrder);
        };
        let described = PhoneDescription::new(&described.name, &described.model).ok_or(PairingError::Malformed)?;
        let presented = PairingSecret::from_bytes(presented.0);
        let secret = match self.secret.take() {
            None => return Err(PairingError::Spent),
            Some(secret) if !secret.matches(presented.as_bytes()) => {
                self.secret = Some(secret);
                return Err(PairingError::Secret);
            }
            Some(secret) => secret,
        };
        Ok(HostChallenges { host: self.host, phone, secret, commitment: commitment.0, random: crate::random()?, described })
    }
}

impl fmt::Debug for HostSide {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("HostSide").field("spent", &self.is_spent()).finish_non_exhaustive()
    }
}

/// The host has found the hello right: it sends [`challenge`](Self::challenge) and waits for the reveal.
pub struct HostChallenges {
    host: KeyDigest,
    phone: KeyDigest,
    secret: PairingSecret,
    commitment: [u8; 32],
    random: [u8; 32],
    described: PhoneDescription,
}

impl HostChallenges {
    pub fn challenge(&self) -> String {
        Message::Challenge { random: Bytes(self.random) }.write()
    }

    pub fn reveal(self, text: &str) -> Result<HostCompares, PairingError> {
        let Message::Reveal { reveal } = Message::read(text)? else {
            return Err(PairingError::OutOfOrder);
        };
        if commitment(&self.secret, self.host, self.phone, &reveal.0) != self.commitment {
            return Err(PairingError::Commitment);
        }
        Ok(HostCompares { code: comparison_code(self.host, self.phone, &self.secret, &self.random, &reveal.0), phone: self.described })
    }
}

/// Both ends can work out the digits now: the host shows them and waits for the person. The phone has nothing more to say; a
/// message from it is the end.
pub struct HostCompares {
    code: ComparisonCode,
    phone: PhoneDescription,
}

impl HostCompares {
    pub fn code(&self) -> &ComparisonCode {
        &self.code
    }

    pub fn phone(&self) -> &PhoneDescription {
        &self.phone
    }

    /// The person said that the numbers match, and the host has stored the association.
    pub fn paired(self, association: &AssociationId, host_name: &str) -> String {
        Message::Paired { association_id: association.clone(), host_name: clean_name(host_name).unwrap_or_default() }.write()
    }
}

/// The phone's end, waiting for the challenge.
pub struct PhoneSide {
    host: KeyDigest,
    phone: KeyDigest,
    secret: PairingSecret,
    reveal: [u8; 32],
}

impl PhoneSide {
    /// Starts a pairing with the host of `invitation`: the step to go on with, and the `hello` to send. `phone` is the key the
    /// connection was made with.
    pub fn begin(invitation: &Invitation, phone: &PublicKey, description: &PhoneDescription) -> Result<(Self, String), PairingError> {
        let side = Self { host: invitation.host(), phone: phone.digest(), secret: invitation.secret().clone(), reveal: crate::random()? };
        if side.phone == side.host {
            return Err(PairingError::SameKey);
        }
        let hello = Message::Hello {
            version: PAIRING_VERSION,
            secret: Bytes(*side.secret.as_bytes()),
            commitment: Bytes(commitment(&side.secret, side.host, side.phone, &side.reveal)),
            phone: Described { name: description.name.clone(), model: description.model.clone() },
        };
        Ok((side, hello.write()))
    }

    pub fn challenge(self, text: &str) -> Result<PhoneReveals, PairingError> {
        match Message::read(text)? {
            Message::Challenge { random } => {
                let code = comparison_code(self.host, self.phone, &self.secret, &random.0, &self.reveal);
                Ok(PhoneReveals { code, reveal: self.reveal })
            }
            Message::Refused { reason } => Err(PairingError::Refused(reason)),
            _ => Err(PairingError::OutOfOrder),
        }
    }
}

/// The phone has the host's random value: it sends [`reveal`](Self::reveal), and once that is on its way it may show the
/// digits.
pub struct PhoneReveals {
    code: ComparisonCode,
    reveal: [u8; 32],
}

impl PhoneReveals {
    pub fn reveal(&self) -> String {
        Message::Reveal { reveal: Bytes(self.reveal) }.write()
    }

    /// The reveal was written to the connection.
    pub fn sent(self) -> PhoneCompares {
        PhoneCompares { code: self.code }
    }
}

/// The phone shows the digits and waits for what the person says at the host.
pub struct PhoneCompares {
    code: ComparisonCode,
}

impl PhoneCompares {
    pub fn code(&self) -> &ComparisonCode {
        &self.code
    }

    /// The host's last word. The phone stores its side when this returns [`Paired`], and not before.
    pub fn answer(self, text: &str) -> Result<Paired, PairingError> {
        match Message::read(text)? {
            Message::Paired { association_id, host_name } => Ok(Paired { association_id, host_name: clean_name(&host_name) }),
            Message::Refused { reason } => Err(PairingError::Refused(reason)),
            _ => Err(PairingError::OutOfOrder),
        }
    }
}

/// What a phone keeps of a pairing, beside its own key and the host's digest from the invitation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paired {
    pub association_id: AssociationId,
    /// `None` when the host has no name.
    pub host_name: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two hashes against values worked out by hand from the words of ADR 0023, so that a phone written in another
    /// language, or a later version of this one, can be held against them.
    #[test]
    fn the_commitment_and_the_digits_are_fixed() {
        let (host, phone) = (KeyDigest::from_bytes([1; 32]), KeyDigest::from_bytes([2; 32]));
        let secret = PairingSecret::from_bytes([3; 16]);
        let (random, reveal) = ([4; 32], [5; 32]);
        let bound = [&b"coy/pairing-commitment/1\0"[..], &[3; 16], &[1; 32], &[2; 32], &[5; 32]].concat();
        assert_eq!(commitment(&secret, host, phone, &reveal), <[u8; 32]>::from(Sha256::digest(bound)));
        assert_eq!(comparison_code(host, phone, &secret, &random, &reveal).as_str(), "650530");
    }

    /// Every input changes both hashes; the random value, which comes later, only the digits.
    #[test]
    fn every_input_counts() {
        let of = |host: u8, phone: u8, secret: u8, random: u8, reveal: u8| {
            let (host, phone, secret) = (KeyDigest::from_bytes([host; 32]), KeyDigest::from_bytes([phone; 32]), PairingSecret::from_bytes([secret; 16]));
            (commitment(&secret, host, phone, &[reveal; 32]), comparison_code(host, phone, &secret, &[random; 32], &[reveal; 32]))
        };
        let (bound, code) = of(1, 2, 3, 4, 5);
        for (changed_bound, changed_code) in [of(9, 2, 3, 4, 5), of(1, 9, 3, 4, 5), of(1, 2, 9, 4, 5), of(1, 2, 3, 4, 9), of(2, 1, 3, 4, 5)] {
            assert!(changed_bound != bound && changed_code != code);
        }
        let (same_bound, other_code) = of(1, 2, 3, 9, 5);
        assert!(same_bound == bound && other_code != code);
    }
}
