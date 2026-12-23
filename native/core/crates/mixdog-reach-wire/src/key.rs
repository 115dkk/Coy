// SPDX-License-Identifier: Apache-2.0
// From `crates/secure-channel/src/{key,identity}.rs` of https://github.com/115dkk/Windows_UAC_Remote_Controller, relicensed for Coy (ADR 0004).
//! P-256 keys: the one form a public key travels and is stored in, its digest, and the [`Signer`] behind which a private key
//! stays where it is.

use std::fmt;
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::agreement;
use ring::rand::SystemRandom;
use ring::signature::ECDSA_P256_SHA256_ASN1;
use ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING;
use ring::signature::EcdsaKeyPair;
use ring::signature::KeyPair as _;
use ring::signature::UnparsedPublicKey;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest as _;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::RandomError;

/// The length of a P-256 `SubjectPublicKeyInfo` with an uncompressed point and no optional part.
pub const PUBLIC_KEY_BYTES: usize = 91;

/// What every such key starts with: `id-ecPublicKey` and `prime256v1`, then a bit string of 65 bytes, the point.
const SPKI_HEADER: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    #[error("not a P-256 public key in its canonical form")]
    PublicKey,
    #[error("not the digest of a public key")]
    Digest,
    #[error("not a P-256 private key")]
    PrivateKey,
    #[error(transparent)]
    Random(#[from] RandomError),
}

/// One valid P-256 point in its one accepted form: `SubjectPublicKeyInfo` of `id-ecPublicKey` and `prime256v1` with the
/// uncompressed point. Two equal keys have equal bytes, so a comparison of the bytes, or of their digest, compares the keys.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PublicKey([u8; PUBLIC_KEY_BYTES]);

impl PublicKey {
    /// Reads the canonical form and nothing else: another encoding of the same point is refused, and so is a point that is
    /// not on the curve.
    pub fn from_spki(bytes: &[u8]) -> Result<Self, KeyError> {
        let spki: [u8; PUBLIC_KEY_BYTES] = bytes.try_into().map_err(|_| KeyError::PublicKey)?;
        let point = spki.strip_prefix(&SPKI_HEADER).ok_or(KeyError::PublicKey)?;
        // An agreement with the point is the check ring offers: it takes a point with both coordinates that lies on the curve and
        // no other. The result is dropped.
        let own = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &SystemRandom::new()).map_err(|_| RandomError)?;
        let point = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, point);
        agreement::agree_ephemeral(own, &point, |_| ()).map_err(|_| KeyError::PublicKey)?;
        Ok(Self(spki))
    }

    pub fn as_spki(&self) -> &[u8] {
        &self.0
    }

    pub fn digest(&self) -> KeyDigest {
        KeyDigest(Sha256::digest(self.0).into())
    }

    /// Whether `signature` (ECDSA P-256 with SHA-256, in DER) is this key's over `message`.
    pub fn verifies(&self, message: &[u8], signature: &[u8]) -> bool {
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, &self.0[SPKI_HEADER.len()..]).verify(message, signature).is_ok()
    }
}

/// The text form: the canonical bytes in base64url without padding.
impl fmt::Display for PublicKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&URL_SAFE_NO_PAD.encode(self.0))
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "PublicKey({})", self.digest())
    }
}

impl FromStr for PublicKey {
    type Err = KeyError;

    fn from_str(text: &str) -> Result<Self, KeyError> {
        let mut bytes = [0; PUBLIC_KEY_BYTES];
        match URL_SAFE_NO_PAD.decode_slice(text, &mut bytes) {
            Ok(PUBLIC_KEY_BYTES) => Self::from_spki(&bytes),
            _ => Err(KeyError::PublicKey),
        }
    }
}

impl TryFrom<String> for PublicKey {
    type Error = KeyError;

    fn try_from(text: String) -> Result<Self, KeyError> {
        text.parse()
    }
}

impl From<PublicKey> for String {
    fn from(key: PublicKey) -> Self {
        key.to_string()
    }
}

/// SHA-256 of a public key's canonical bytes: what an invitation carries and what a peer is recognised by.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct KeyDigest([u8; 32]);

impl KeyDigest {
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// The text form: base64url without padding, 43 characters.
impl fmt::Display for KeyDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&URL_SAFE_NO_PAD.encode(self.0))
    }
}

impl fmt::Debug for KeyDigest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "KeyDigest({self})")
    }
}

impl FromStr for KeyDigest {
    type Err = KeyError;

    fn from_str(text: &str) -> Result<Self, KeyError> {
        let mut bytes = [0; 32];
        match URL_SAFE_NO_PAD.decode_slice(text, &mut bytes) {
            Ok(32) => Ok(Self(bytes)),
            _ => Err(KeyError::Digest),
        }
    }
}

impl TryFrom<String> for KeyDigest {
    type Error = KeyError;

    fn try_from(text: String) -> Result<Self, KeyError> {
        text.parse()
    }
}

impl From<KeyDigest> for String {
    fn from(digest: KeyDigest) -> Self {
        digest.to_string()
    }
}

/// Why a private key did not sign, in words for a log.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SignerError(String);

impl SignerError {
    pub fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

/// A private P-256 key that signs and never leaves its owner: a [`SoftwareKey`], or the Android Keystore.
///
/// `sign` is called in the middle of a TLS handshake and blocks the thread that drives it. The only message it is ever
/// given here is the handshake's own (`tls`), and what it returns is verified against `public_key` before it goes out.
pub trait Signer: Send + Sync {
    fn public_key(&self) -> PublicKey;

    /// ECDSA P-256 over the SHA-256 of `message` (the message itself is given, not its hash), in DER.
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, SignerError>;
}

/// A private key in this process's memory: the host's, which its secret store keeps as PKCS#8, and that of a phone in software.
pub struct SoftwareKey {
    pair: EcdsaKeyPair,
    pkcs8: Zeroizing<Vec<u8>>,
    public: PublicKey,
}

impl SoftwareKey {
    pub fn generate() -> Result<Self, KeyError> {
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &SystemRandom::new()).map_err(|_| RandomError)?;
        Self::from_pkcs8(pkcs8.as_ref())
    }

    /// Reads what [`to_pkcs8`](Self::to_pkcs8) gave: PKCS#8 with the public key in it, which has to be the private one's.
    pub fn from_pkcs8(der: &[u8]) -> Result<Self, KeyError> {
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, der, &SystemRandom::new()).map_err(|_| KeyError::PrivateKey)?;
        let public = PublicKey::from_spki(&[&SPKI_HEADER, pair.public_key().as_ref()].concat())?;
        Ok(Self { pair, pkcs8: Zeroizing::new(der.to_vec()), public })
    }

    pub fn to_pkcs8(&self) -> &[u8] {
        &self.pkcs8
    }
}

impl Signer for SoftwareKey {
    fn public_key(&self) -> PublicKey {
        self.public.clone()
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, SignerError> {
        let signature = self.pair.sign(&SystemRandom::new(), message).map_err(|_| SignerError::new(RandomError.to_string()))?;
        Ok(signature.as_ref().to_vec())
    }
}

impl fmt::Debug for SoftwareKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("SoftwareKey").field("public", &self.public).finish_non_exhaustive()
    }
}
