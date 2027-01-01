// SPDX-License-Identifier: Apache-2.0
// From `crates/secure-channel/src/{config,identity}.rs` of https://github.com/115dkk/Windows_UAC_Remote_Controller, relicensed for Coy (ADR 0004).
//! The one TLS configuration of each end (ADR 0010): TLS 1.3 alone, raw public keys (RFC 7250) on both sides, both ends
//! proving their key in every handshake, and nothing kept from one connection for the next: no resumption, no tickets, no
//! early data. There is no name in it either, neither checked nor sent: a peer is its key.
//!
//! A phone gives the digest of the one host it will speak to ([`client_config`]). A host asks a [`ClientKeys`] about the key of
//! whoever dials ([`server_config`], [`files_server_config`], [`page_server_config`]); only a pairing takes a key it does not know
//! ([`pairing_server_config`]). Each of the four has an ALPN of its own, so that a connection made for one can never pass for
//! another.
//!
//! **Both ends call [`peer`] once the handshake is over** and go on with the peer it returns. rustls lets a peer through that
//! names no ALPN at all, and [`peer`] does not.
//!
//! In TLS 1.3 a client's handshake is over before the host has looked at its key. A phone the host does not know therefore
//! hears of it only on its first read: [`refused`] recognises that error.

use std::fmt;
use std::io;
use std::sync::Arc;

use rustls::AlertDescription;
use rustls::CertificateError;
use rustls::ClientConfig;
use rustls::CommonState;
use rustls::DigitallySignedStruct;
use rustls::DistinguishedName;
use rustls::Error;
use rustls::HandshakeKind;
use rustls::NoKeyLog;
use rustls::ProtocolVersion;
use rustls::ServerConfig;
use rustls::SignatureAlgorithm;
use rustls::SignatureScheme;
use rustls::client::AlwaysResolvesClientRawPublicKeys;
use rustls::client::Resumption;
use rustls::client::danger::HandshakeSignatureValid;
use rustls::client::danger::ServerCertVerified;
use rustls::client::danger::ServerCertVerifier;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::ServerName;
use rustls::pki_types::SubjectPublicKeyInfoDer;
use rustls::pki_types::UnixTime;
use rustls::server::AlwaysResolvesServerRawPublicKeys;
use rustls::server::NoServerSessionStorage;
use rustls::server::ProducesTickets;
use rustls::server::danger::ClientCertVerified;
use rustls::server::danger::ClientCertVerifier;
use rustls::sign::CertifiedKey;

use crate::KeyDigest;
use crate::PublicKey;
use crate::Signer;

/// What a connection is for, as its ALPN names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alpn {
    /// A paired phone: `coy/1`.
    Phone,
    /// One file to or from a paired phone (`mixdog-parcel`), without a WebSocket: `coy-files/1`.
    Files,
    /// A connection to a page on the computer: `coy-page/1`.
    Page,
    /// A pairing, by a phone the host does not know yet: `coy-pair/1`.
    Pairing,
}

impl Alpn {
    pub const fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::Phone => b"coy/1",
            Self::Page => b"coy-page/1",
            Self::Files => b"coy-files/1",
            Self::Pairing => b"coy-pair/1",
        }
    }
}

/// The phones a host lets in, by the digest of their key. Asked once in each handshake.
pub trait ClientKeys: Send + Sync {
    fn allowed(&self, key: &KeyDigest) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TlsError {
    #[error("the TLS library refused the configuration")]
    Configuration,
    #[error("a peer cannot have this end's own key")]
    OwnKey,
    #[error("the connection is not over TLS 1.3 with a full handshake")]
    Handshake,
    #[error("the connection was made for something else (ALPN)")]
    Alpn,
    #[error("the peer showed no raw P-256 key")]
    PeerKey,
}

/// A host's configuration for paired phones ([`Alpn::Phone`]).
pub fn server_config(signer: Arc<dyn Signer>, clients: Arc<dyn ClientKeys>) -> Result<ServerConfig, TlsError> {
    host_config(signer, Some(clients), Alpn::Phone)
}

/// A host's configuration for the files of paired phones ([`Alpn::Files`]).
pub fn files_server_config(signer: Arc<dyn Signer>, clients: Arc<dyn ClientKeys>) -> Result<ServerConfig, TlsError> {
    host_config(signer, Some(clients), Alpn::Files)
}

/// A host's configuration for the pages of paired phones ([`Alpn::Page`]).
pub fn page_server_config(signer: Arc<dyn Signer>, clients: Arc<dyn ClientKeys>) -> Result<ServerConfig, TlsError> {
    host_config(signer, Some(clients), Alpn::Page)
}

/// A host's configuration for a pairing ([`Alpn::Pairing`]): any client that proves a key. What it may then do is
/// [`pairing`](crate::pairing)'s to say.
pub fn pairing_server_config(signer: Arc<dyn Signer>) -> Result<ServerConfig, TlsError> {
    host_config(signer, None, Alpn::Pairing)
}

fn host_config(signer: Arc<dyn Signer>, clients: Option<Arc<dyn ClientKeys>>, alpn: Alpn) -> Result<ServerConfig, TlsError> {
    let identity = Identity::new(signer, End::Host);
    let verifier = PhoneVerifier { own: identity.key.digest(), clients };
    let mut config = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| TlsError::Configuration)?
        .with_client_cert_verifier(Arc::new(verifier))
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(identity.certified())));
    config.alpn_protocols = vec![alpn.as_bytes().to_vec()];
    config.session_storage = Arc::new(NoServerSessionStorage {});
    config.ticketer = Arc::new(NoTickets);
    config.send_tls13_tickets = 0;
    config.max_tls13_tickets = 0;
    config.max_early_data_size = 0;
    config.send_half_rtt_data = false;
    config.key_log = Arc::new(NoKeyLog {});
    config.enable_secret_extraction = false;
    config.cert_compressors.clear();
    config.cert_decompressors.clear();
    config.cert_compression_cache = Arc::new(rustls::compress::CompressionCache::Disabled);
    Ok(config)
}

/// A phone's configuration for the one host with the key `server`. The name rustls asks a client connection for is
/// [`server_name`]; it is neither sent nor checked.
pub fn client_config(signer: Arc<dyn Signer>, server: KeyDigest, alpn: Alpn) -> Result<ClientConfig, TlsError> {
    let identity = Identity::new(signer, End::Phone);
    if identity.key.digest() == server {
        return Err(TlsError::OwnKey);
    }
    let mut config = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| TlsError::Configuration)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(HostVerifier { host: server }))
        .with_client_cert_resolver(Arc::new(AlwaysResolvesClientRawPublicKeys::new(identity.certified())));
    config.alpn_protocols = vec![alpn.as_bytes().to_vec()];
    config.check_selected_alpn = true;
    config.enable_sni = false;
    config.enable_early_data = false;
    config.resumption = Resumption::disabled();
    config.send_ticket_request = None;
    config.key_log = Arc::new(NoKeyLog {});
    config.enable_secret_extraction = false;
    config.cert_compressors.clear();
    config.cert_decompressors.clear();
    config.cert_compression_cache = Arc::new(rustls::compress::CompressionCache::Disabled);
    Ok(config)
}

/// The name a client connection is made with: rustls wants one, and it means nothing here.
pub fn server_name() -> ServerName<'static> {
    ServerName::try_from("coy.invalid").expect("a constant DNS name")
}

/// Evidence of a completed handshake. Only `peer` can give this out.
#[derive(Debug, PartialEq, Eq)]
pub struct Peer(PublicKey);

impl Peer {
    pub fn into_key(self) -> PublicKey {
        self.0
    }
}

/// The key the peer of a finished handshake proved. An error means the connection is not what this end asked for, and it
/// must be closed without a byte of its data being read.
pub fn peer(connection: &CommonState, alpn: Alpn) -> Result<Peer, TlsError> {
    if connection.is_handshaking()
        || connection.protocol_version() != Some(ProtocolVersion::TLSv1_3)
        || !matches!(connection.handshake_kind(), Some(HandshakeKind::Full | HandshakeKind::FullWithHelloRetryRequest))
    {
        return Err(TlsError::Handshake);
    }
    if connection.alpn_protocol() != Some(alpn.as_bytes()) {
        return Err(TlsError::Alpn);
    }
    match connection.peer_certificates() {
        Some([key]) => PublicKey::from_spki(key).map(Peer).map_err(|_| TlsError::PeerKey),
        _ => Err(TlsError::PeerKey),
    }
}

/// Whether an error of a phone's connection means that the host does not know its key (any more): the phone has to be paired
/// again, and another attempt will not help. Any other error may be the network's.
/// Use the peer of this same connection. Before the host proves its key, anyone can send this alert.
pub fn refused(_host: &Peer, error: &io::Error) -> bool {
    let inner = error.get_ref().and_then(|inner| inner.downcast_ref::<Error>());
    matches!(inner, Some(Error::AlertReceived(AlertDescription::AccessDenied)))
}

/// Which end a key belongs to: each signs a handshake under its own words (RFC 8446, 4.4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Host,
    Phone,
}

impl End {
    /// Whether `message` is what this end signs in a TLS 1.3 handshake and nothing else, so that a peer cannot have a key
    /// sign words of its choice.
    fn signs(self, message: &[u8]) -> bool {
        let context: &[u8] = match self {
            Self::Host => b"TLS 1.3, server CertificateVerify\0",
            Self::Phone => b"TLS 1.3, client CertificateVerify\0",
        };
        let Some((padding, rest)) = message.split_at_checked(64) else { return false };
        // The transcript's hash: SHA-256 or SHA-384, by the cipher suite.
        padding == [0x20; 64] && rest.strip_prefix(context).is_some_and(|hash| matches!(hash.len(), 32 | 48))
    }
}

/// This end's key as rustls uses it.
struct Identity {
    signer: Arc<dyn Signer>,
    key: PublicKey,
    end: End,
}

impl Identity {
    fn new(signer: Arc<dyn Signer>, end: End) -> Arc<Self> {
        Arc::new(Self { key: signer.public_key(), signer, end })
    }

    fn certified(self: &Arc<Self>) -> Arc<CertifiedKey> {
        let key = CertificateDer::from(self.key.as_spki().to_vec());
        Arc::new(CertifiedKey::new(vec![key], Arc::new(HandshakeKey(Arc::clone(self)))))
    }
}

struct HandshakeKey(Arc<Identity>);

impl fmt::Debug for HandshakeKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("HandshakeKey").field("end", &self.0.end).finish_non_exhaustive()
    }
}

impl rustls::sign::SigningKey for HandshakeKey {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn rustls::sign::Signer>> {
        offered.contains(&SignatureScheme::ECDSA_NISTP256_SHA256).then(|| Box::new(Self(Arc::clone(&self.0))) as Box<dyn rustls::sign::Signer>)
    }

    fn public_key(&self) -> Option<SubjectPublicKeyInfoDer<'_>> {
        Some(SubjectPublicKeyInfoDer::from(self.0.key.as_spki()))
    }

    fn algorithm(&self) -> SignatureAlgorithm {
        SignatureAlgorithm::ECDSA
    }
}

impl rustls::sign::Signer for HandshakeKey {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Error> {
        let Identity { signer, key, end } = &*self.0;
        if !end.signs(message) {
            return Err(Error::General("only a handshake of this end is signed".into()));
        }
        let signature = signer.sign(message).map_err(|error| Error::General(format!("the key did not sign: {error}")))?;
        // A signer may stand in another process or in hardware: a signature it got wrong says something about the key.
        if !key.verifies(message, &signature) {
            return Err(Error::General("the key's signature is not its own".into()));
        }
        Ok(signature)
    }

    fn scheme(&self) -> SignatureScheme {
        SignatureScheme::ECDSA_NISTP256_SHA256
    }
}

#[derive(Debug)]
struct NoTickets;

impl ProducesTickets for NoTickets {
    fn enabled(&self) -> bool {
        false
    }

    fn lifetime(&self) -> u32 {
        0
    }

    fn encrypt(&self, _plain: &[u8]) -> Option<Vec<u8>> {
        None
    }

    fn decrypt(&self, _cipher: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

/// The one key a peer presents: a chain is refused, and so is another form of a key.
fn presented(end_entity: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>]) -> Result<PublicKey, Error> {
    if !intermediates.is_empty() {
        return Err(CertificateError::BadEncoding.into());
    }
    PublicKey::from_spki(end_entity).map_err(|_| CertificateError::BadEncoding.into())
}

/// The handshake's signature by the peer at `end`, really verified: rustls takes this function's word for it.
fn verify_signature(end: End, message: &[u8], cert: &CertificateDer<'_>, signed: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
    let key = presented(cert, &[])?;
    if signed.scheme != SignatureScheme::ECDSA_NISTP256_SHA256 || !end.signs(message) || !key.verifies(message, signed.signature()) {
        return Err(CertificateError::BadSignature.into());
    }
    Ok(HandshakeSignatureValid::assertion())
}

fn no_tls12() -> Error {
    Error::General("TLS 1.2 is not spoken here".into())
}

/// A phone's view of the host: one key.
#[derive(Debug)]
struct HostVerifier {
    host: KeyDigest,
}

impl ServerCertVerifier for HostVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if presented(end_entity, intermediates)?.digest() != self.host || !ocsp_response.is_empty() {
            return Err(CertificateError::ApplicationVerificationFailure.into());
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Err(no_tls12())
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, signed: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_signature(End::Host, message, cert, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

/// A host's view of whoever dials: the phones it knows, or for a pairing (`clients` is `None`) anyone with a key.
struct PhoneVerifier {
    own: KeyDigest,
    clients: Option<Arc<dyn ClientKeys>>,
}

impl fmt::Debug for PhoneVerifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("PhoneVerifier").field("pairing", &self.clients.is_none()).finish_non_exhaustive()
    }
}

impl ClientCertVerifier for PhoneVerifier {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(&self, end_entity: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>], _now: UnixTime) -> Result<ClientCertVerified, Error> {
        let key = presented(end_entity, intermediates)?.digest();
        // The host's own key says that somebody plays the host's words back to it.
        if key == self.own || self.clients.as_ref().is_some_and(|clients| !clients.allowed(&key)) {
            return Err(CertificateError::ApplicationVerificationFailure.into());
        }
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Err(no_tls12())
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, signed: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_signature(End::Phone, message, cert, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SignerError;
    use crate::SoftwareKey;

    fn handshake_message(end: &[u8], hash: usize) -> Vec<u8> {
        [&[0x20; 64][..], end, &[7; 64][..hash]].concat()
    }

    /// Each end signs the message of its own handshake; the other end's, a shorter one and free words are refused.
    #[test]
    fn a_key_signs_nothing_but_its_own_handshake() {
        const HOST: &[u8] = b"TLS 1.3, server CertificateVerify\0";
        const PHONE: &[u8] = b"TLS 1.3, client CertificateVerify\0";
        let signer: Arc<dyn Signer> = Arc::new(SoftwareKey::generate().unwrap());
        for (end, own, other) in [(End::Host, HOST, PHONE), (End::Phone, PHONE, HOST)] {
            let key = HandshakeKey(Identity::new(Arc::clone(&signer), end));
            for hash in [32, 48] {
                let message = handshake_message(own, hash);
                let signature = rustls::sign::Signer::sign(&key, &message).unwrap();
                assert!(signer.public_key().verifies(&message, &signature));
            }
            for wrong in [handshake_message(other, 32), handshake_message(own, 31), handshake_message(own, 0), b"pay 100".to_vec(), Vec::new()] {
                assert!(rustls::sign::Signer::sign(&key, &wrong).is_err());
            }
        }
    }

    /// A signer that shows one key and signs with another, or whose signature is no signature.
    #[test]
    fn a_signature_that_is_not_the_keys_never_goes_out() {
        struct Wrong(SoftwareKey, Vec<u8>);
        impl Signer for Wrong {
            fn public_key(&self) -> PublicKey {
                self.0.public_key()
            }
            fn sign(&self, message: &[u8]) -> Result<Vec<u8>, SignerError> {
                if self.1.is_empty() { SoftwareKey::generate().unwrap().sign(message) } else { Ok(self.1.clone()) }
            }
        }
        let message = handshake_message(b"TLS 1.3, server CertificateVerify\0", 32);
        for returned in [Vec::new(), vec![0x30], vec![0; 200]] {
            let key = HandshakeKey(Identity::new(Arc::new(Wrong(SoftwareKey::generate().unwrap(), returned)), End::Host));
            assert!(rustls::sign::Signer::sign(&key, &message).is_err());
        }
    }

    /// One key and nothing beside it, whatever stands behind the first one.
    #[test]
    fn a_chain_is_no_key() {
        let key = CertificateDer::from(SoftwareKey::generate().unwrap().public_key().as_spki().to_vec());
        assert!(presented(&key, &[]).is_ok());
        assert!(presented(&key, std::slice::from_ref(&key)).is_err());
    }

    /// What no handshake test can see: the switches that would only matter for a second connection or an attacker's tool.
    #[test]
    fn nothing_is_kept_from_a_connection() {
        struct Everyone;
        impl ClientKeys for Everyone {
            fn allowed(&self, _: &KeyDigest) -> bool {
                true
            }
        }
        let host: Arc<dyn Signer> = Arc::new(SoftwareKey::generate().unwrap());
        let phone: Arc<dyn Signer> = Arc::new(SoftwareKey::generate().unwrap());
        for config in [
            server_config(Arc::clone(&host), Arc::new(Everyone)).unwrap(),
            page_server_config(Arc::clone(&host), Arc::new(Everyone)).unwrap(),
            files_server_config(Arc::clone(&host), Arc::new(Everyone)).unwrap(),
            pairing_server_config(Arc::clone(&host)).unwrap(),
        ] {
            assert!(!config.session_storage.can_cache() && !config.ticketer.enabled());
            assert_eq!((config.send_tls13_tickets, config.max_tls13_tickets, config.max_early_data_size), (0, 0, 0));
            assert!(!config.send_half_rtt_data && !config.enable_secret_extraction && !config.key_log.will_log("CLIENT_TRAFFIC_SECRET_0"));
            assert!(config.cert_compressors.is_empty() && config.cert_decompressors.is_empty());
        }
        let config = client_config(Arc::clone(&phone), host.public_key().digest(), Alpn::Phone).unwrap();
        assert!(!config.enable_early_data && !config.enable_secret_extraction && !config.enable_sni && config.check_selected_alpn);
        assert!(!config.key_log.will_log("CLIENT_TRAFFIC_SECRET_0"));
        assert!(config.cert_compressors.is_empty() && config.cert_decompressors.is_empty());
        assert_eq!(client_config(host.clone(), host.public_key().digest(), Alpn::Phone).unwrap_err(), TlsError::OwnKey);
    }
}
