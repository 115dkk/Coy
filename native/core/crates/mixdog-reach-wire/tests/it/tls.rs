//! The two configurations against each other and against peers made with rustls directly. No sockets: the bytes go from one
//! end to the other by hand.

use std::io;
use std::io::Read as _;
use std::io::Write as _;
use std::sync::Arc;

use mixdog_reach_wire::KeyDigest;
use mixdog_reach_wire::PublicKey;
use mixdog_reach_wire::Signer;
use mixdog_reach_wire::SoftwareKey;
use mixdog_reach_wire::rustls;
use mixdog_reach_wire::tls;
use mixdog_reach_wire::tls::Alpn;
use mixdog_reach_wire::tls::ClientKeys;
use mixdog_reach_wire::tls::TlsError;
use rustls::AlertDescription;
use rustls::CertificateError;
use rustls::ClientConfig;
use rustls::ClientConnection;
use rustls::Error;
use rustls::HandshakeKind;
use rustls::PeerIncompatible;
use rustls::ServerConfig;
use rustls::ServerConnection;
use rustls::SignatureAlgorithm;
use rustls::SignatureScheme;
use rustls::client::AlwaysResolvesClientRawPublicKeys;
use rustls::client::ResolvesClientCert;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::SubjectPublicKeyInfoDer;
use rustls::server::AlwaysResolvesServerRawPublicKeys;
use rustls::sign::CertifiedKey;

use crate::support::key;

struct Known(Vec<KeyDigest>);

impl ClientKeys for Known {
    fn allowed(&self, key: &KeyDigest) -> bool {
        self.0.contains(key)
    }
}

/// A host that knows the phones in `known`.
fn host(key: &Arc<SoftwareKey>, known: &[&Arc<SoftwareKey>]) -> ServerConfig {
    let known = known.iter().map(|phone| phone.public_key().digest()).collect();
    tls::server_config(key.clone(), Arc::new(Known(known))).unwrap()
}

fn phone(key: &Arc<SoftwareKey>, host: &Arc<SoftwareKey>, alpn: Alpn) -> ClientConfig {
    tls::client_config(key.clone(), host.public_key().digest(), alpn).unwrap()
}

struct Met {
    client: ClientConnection,
    server: ServerConnection,
    /// The first error of each end.
    client_error: Option<Error>,
    server_error: Option<Error>,
}

impl Met {
    /// The error the host ended the connection with, and the alert the phone heard of it.
    fn refused_by_host(self) -> (Error, AlertDescription) {
        match (self.server_error, self.client_error) {
            (Some(error), Some(Error::AlertReceived(alert))) => (error, alert),
            (server, client) => panic!("the host was to refuse: host {server:?}, phone {client:?}"),
        }
    }
}

/// Carries the bytes of a handshake until neither end has more to say.
fn meet(client: ClientConfig, server: ServerConfig) -> Met {
    let mut client = ClientConnection::new(Arc::new(client), tls::server_name()).unwrap();
    let mut server = ServerConnection::new(Arc::new(server)).unwrap();
    let (mut client_error, mut server_error) = (None, None);
    loop {
        let mut wire = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut wire).unwrap();
        }
        let moved = !wire.is_empty();
        let mut rest = &wire[..];
        while !rest.is_empty() && server_error.is_none() {
            server.read_tls(&mut rest).unwrap();
            server_error = server.process_new_packets().err();
        }
        wire.clear();
        while server.wants_write() {
            server.write_tls(&mut wire).unwrap();
        }
        let moved = moved || !wire.is_empty();
        let mut rest = &wire[..];
        while !rest.is_empty() && client_error.is_none() {
            client.read_tls(&mut rest).unwrap();
            client_error = client.process_new_packets().err();
        }
        if !moved {
            return Met { client, server, client_error, server_error };
        }
    }
}

#[test]
fn a_known_phone_and_its_host_meet() {
    let (pc, known) = (key(), key());
    let mut met = meet(phone(&known, &pc, Alpn::Phone), host(&pc, &[&key(), &known]));
    assert_eq!((&met.client_error, &met.server_error), (&None, &None));
    assert_eq!(tls::peer(&met.server, Alpn::Phone).map(tls::Peer::into_key), Ok(known.public_key()));
    assert_eq!(tls::peer(&met.client, Alpn::Phone).map(tls::Peer::into_key), Ok(pc.public_key()));

    met.client.writer().write_all(b"words").unwrap();
    let mut wire = Vec::new();
    met.client.write_tls(&mut wire).unwrap();
    met.server.read_tls(&mut &wire[..]).unwrap();
    met.server.process_new_packets().unwrap();
    let mut heard = [0; 5];
    met.server.reader().read_exact(&mut heard).unwrap();
    assert_eq!(&heard, b"words");
    assert_eq!(tls::peer(&met.server, Alpn::Pairing), Err(TlsError::Alpn), "a connection is for one thing");
}

/// The handshake in small records, looked at after every byte: a key that was shown, and even one that was proved, is no peer
/// before the last message has said that nobody changed the ones before it.
#[test]
fn a_connection_in_the_middle_of_its_handshake_has_no_peer() {
    let (pc, known) = (key(), key());
    let (mut client, mut server) = (phone(&known, &pc, Alpn::Phone), host(&pc, &[&known]));
    (client.max_fragment_size, server.max_fragment_size) = (Some(64), Some(64));
    let mut client = ClientConnection::new(Arc::new(client), tls::server_name()).unwrap();
    let mut server = ServerConnection::new(Arc::new(server)).unwrap();
    while client.is_handshaking() || server.is_handshaking() {
        let mut wire = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut wire).unwrap();
        }
        for byte in &wire {
            assert_eq!(tls::peer(&server, Alpn::Phone), Err(TlsError::Handshake));
            server.read_tls(&mut std::slice::from_ref(byte)).unwrap();
            server.process_new_packets().unwrap();
        }
        wire.clear();
        while server.wants_write() {
            server.write_tls(&mut wire).unwrap();
        }
        for byte in &wire {
            assert_eq!(tls::peer(&client, Alpn::Phone), Err(TlsError::Handshake));
            client.read_tls(&mut std::slice::from_ref(byte)).unwrap();
            client.process_new_packets().unwrap();
        }
    }
    assert_eq!(
        (tls::peer(&client, Alpn::Phone).map(tls::Peer::into_key), tls::peer(&server, Alpn::Phone).map(tls::Peer::into_key)),
        (Ok(pc.public_key()), Ok(known.public_key()))
    );
}

#[test]
fn an_alert_before_the_host_proves_its_key_is_not_a_refusal() {
    let config = phone(&key(), &key(), Alpn::Phone);
    let mut client = ClientConnection::new(Arc::new(config), tls::server_name()).unwrap();
    client.write_tls(&mut io::sink()).unwrap();
    let alert = [0x15, 3, 3, 0, 2, 2, 49];
    client.read_tls(&mut &alert[..]).unwrap();
    let error = client.process_new_packets().unwrap_err();
    assert_eq!(error, Error::AlertReceived(AlertDescription::AccessDenied));
    let error = io::Error::new(io::ErrorKind::InvalidData, error);
    let host = tls::peer(&client, Alpn::Phone);
    assert_eq!(host, Err(TlsError::Handshake));
    assert!(!host.is_ok_and(|peer| tls::refused(&peer, &error)));
}

#[test]
fn an_unknown_phone_is_refused_and_can_tell() {
    let (pc, known, stranger) = (key(), key(), key());
    let met = meet(phone(&stranger, &pc, Alpn::Phone), host(&pc, &[&known]));
    let peer = tls::peer(&met.client, Alpn::Phone).unwrap();
    let (error, alert) = met.refused_by_host();
    assert_eq!(error, Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure));
    assert_eq!(alert, AlertDescription::AccessDenied);

    assert!(tls::refused(&peer, &io::Error::new(io::ErrorKind::InvalidData, Error::AlertReceived(alert))));
    assert!(!tls::refused(&peer, &io::Error::new(io::ErrorKind::InvalidData, Error::AlertReceived(AlertDescription::InternalError))));
    assert!(!tls::refused(&peer, &io::ErrorKind::ConnectionReset.into()));
}

#[test]
fn a_host_with_another_key_is_refused_by_the_phone() {
    let (pc, impostor, known) = (key(), key(), key());
    let met = meet(phone(&known, &pc, Alpn::Phone), host(&impostor, &[&known]));
    assert_eq!(met.client_error, Some(Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)));
    assert!(matches!(met.server_error, Some(Error::AlertReceived(_))));
}

/// A pairing's configuration takes a phone nobody knows, and says who it is; a paired phone's connection is not made there.
#[test]
fn a_pairing_takes_a_stranger_and_nothing_else() {
    let (pc, stranger) = (key(), key());
    let pairing = || tls::pairing_server_config(pc.clone()).unwrap();
    let met = meet(phone(&stranger, &pc, Alpn::Pairing), pairing());
    assert_eq!(tls::peer(&met.server, Alpn::Pairing).map(tls::Peer::into_key), Ok(stranger.public_key()));
    assert_eq!(tls::peer(&met.server, Alpn::Phone), Err(TlsError::Alpn));

    let (error, alert) = meet(phone(&stranger, &pc, Alpn::Phone), pairing()).refused_by_host();
    assert_eq!((error, alert), (Error::NoApplicationProtocol, AlertDescription::NoApplicationProtocol));
    let (error, _) = meet(phone(&stranger, &pc, Alpn::Pairing), host(&pc, &[&stranger])).refused_by_host();
    assert_eq!(error, Error::NoApplicationProtocol);
}

/// A paired phone has three kinds of connection, and one made for the one is never taken for the other. For files too the host takes
/// nobody it does not know.
#[test]
fn a_connection_for_files_is_one_of_its_own() {
    let (pc, known, stranger) = (key(), key(), key());
    let files = || tls::files_server_config(pc.clone(), Arc::new(Known(vec![known.public_key().digest()]))).unwrap();
    let met = meet(phone(&known, &pc, Alpn::Files), files());
    assert_eq!(tls::peer(&met.server, Alpn::Files).map(tls::Peer::into_key), Ok(known.public_key()));
    for (connection, end) in [(&**met.server, "host"), (&**met.client, "phone")] {
        for other in [Alpn::Phone, Alpn::Pairing] {
            assert_eq!(tls::peer(connection, other), Err(TlsError::Alpn), "{end}");
        }
    }
    let page = tls::page_server_config(pc.clone(), Arc::new(Known(vec![known.public_key().digest()]))).unwrap();
    assert_eq!(Alpn::Page.as_bytes(), b"coy-page/1");
    let dialled = [Alpn::Phone, Alpn::Files, Alpn::Page, Alpn::Pairing];
    for (at, server) in [host(&pc, &[&known]), files(), page, tls::pairing_server_config(pc.clone()).unwrap()].into_iter().enumerate() {
        for (other, alpn) in dialled.into_iter().enumerate().filter(|(other, _)| *other != at) {
            let (error, _) = meet(phone(&known, &pc, alpn), server.clone()).refused_by_host();
            assert_eq!(error, Error::NoApplicationProtocol, "{other} at {at}");
        }
    }
    let met = meet(phone(&stranger, &pc, Alpn::Files), files());
    assert_eq!(met.server_error, Some(Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)));
}

/// rustls takes a client that names no protocol; `peer` does not, on either end.
#[test]
fn a_peer_that_names_no_protocol_is_no_peer() {
    let (pc, known) = (key(), key());
    let mut silent = phone(&known, &pc, Alpn::Phone);
    silent.alpn_protocols.clear();
    let met = meet(silent, host(&pc, &[&known]));
    assert_eq!((&met.client_error, &met.server_error), (&None, &None));
    assert_eq!(tls::peer(&met.server, Alpn::Phone), Err(TlsError::Alpn));

    let mut silent = host(&pc, &[&known]);
    silent.alpn_protocols.clear();
    let met = meet(phone(&known, &pc, Alpn::Phone), silent);
    assert_eq!(tls::peer(&met.client, Alpn::Phone), Err(TlsError::Alpn));
}

/// The same client is taken with TLS 1.3 and refused with TLS 1.2, which this test's build of rustls can speak.
#[test]
fn tls_1_2_is_refused() {
    let (pc, known) = (key(), key());
    let with = |version: &'static rustls::SupportedProtocolVersion| {
        let own = phone(&known, &pc, Alpn::Phone);
        let mut config = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[version])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyHost))
            .with_client_cert_resolver(own.client_auth_cert_resolver.clone());
        config.alpn_protocols = own.alpn_protocols;
        config
    };
    assert_eq!(meet(with(&rustls::version::TLS13), host(&pc, &[&known])).server_error, None);
    let (error, alert) = meet(with(&rustls::version::TLS12), host(&pc, &[&known])).refused_by_host();
    assert_eq!(error, Error::PeerIncompatible(PeerIncompatible::Tls12NotOfferedOrEnabled));
    assert_eq!(alert, AlertDescription::ProtocolVersion);
}

#[derive(Debug)]
struct NoKey {
    raw: bool,
}

impl ResolvesClientCert for NoKey {
    fn resolve(&self, _: &[&[u8]], _: &[SignatureScheme]) -> Option<Arc<CertifiedKey>> {
        None
    }

    fn only_raw_public_keys(&self) -> bool {
        self.raw
    }

    fn has_certs(&self) -> bool {
        self.raw
    }
}

/// Neither a client that shows no key gets in, nor one that would show a certificate instead, not even to pair.
#[test]
fn a_client_without_a_key_is_refused() {
    let (pc, known) = (key(), key());
    for (server, alpn) in [(host(&pc, &[&known]), Alpn::Phone), (tls::pairing_server_config(pc.clone()).unwrap(), Alpn::Pairing)] {
        let server = Arc::new(server);
        for (raw, wanted) in [(true, Error::NoCertificatesPresented), (false, Error::PeerIncompatible(PeerIncompatible::IncorrectCertificateTypeExtension))] {
            let mut client = phone(&known, &pc, alpn);
            client.client_auth_cert_resolver = Arc::new(NoKey { raw });
            let (error, _) = meet(client, ServerConfig::clone(&server)).refused_by_host();
            assert_eq!(error, wanted);
        }
    }
}

/// Shows one key and signs with another: what somebody can do who knows a public key and not the private one.
struct Thief {
    shows: PublicKey,
    has: Arc<SoftwareKey>,
}

impl std::fmt::Debug for Thief {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Thief")
    }
}

impl Thief {
    fn certified(shows: &Arc<SoftwareKey>, has: &Arc<SoftwareKey>) -> Arc<CertifiedKey> {
        let shows = shows.public_key();
        Arc::new(CertifiedKey::new(vec![CertificateDer::from(shows.as_spki().to_vec())], Arc::new(Self { shows, has: has.clone() })))
    }
}

impl rustls::sign::SigningKey for Thief {
    fn choose_scheme(&self, _: &[SignatureScheme]) -> Option<Box<dyn rustls::sign::Signer>> {
        Some(Box::new(Self { shows: self.shows.clone(), has: self.has.clone() }))
    }

    fn public_key(&self) -> Option<SubjectPublicKeyInfoDer<'_>> {
        Some(SubjectPublicKeyInfoDer::from(self.shows.as_spki()))
    }

    fn algorithm(&self) -> SignatureAlgorithm {
        SignatureAlgorithm::ECDSA
    }
}

impl rustls::sign::Signer for Thief {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Error> {
        self.has.sign(message).map_err(|error| Error::General(error.to_string()))
    }

    fn scheme(&self) -> SignatureScheme {
        SignatureScheme::ECDSA_NISTP256_SHA256
    }
}

#[test]
fn a_public_key_without_its_private_key_opens_nothing() {
    let (pc, known, thief) = (key(), key(), key());
    for (has, wanted) in [(&known, None), (&thief, Some(Error::InvalidCertificate(CertificateError::BadSignature)))] {
        let mut client = phone(&known, &pc, Alpn::Phone);
        client.client_auth_cert_resolver = Arc::new(AlwaysResolvesClientRawPublicKeys::new(Thief::certified(&known, has)));
        assert_eq!(meet(client, host(&pc, &[&known])).server_error, wanted);
    }
    for (has, wanted) in [(&pc, None), (&thief, Some(Error::InvalidCertificate(CertificateError::BadSignature)))] {
        let mut server = host(&pc, &[&known]);
        server.cert_resolver = Arc::new(AlwaysResolvesServerRawPublicKeys::new(Thief::certified(&pc, has)));
        assert_eq!(meet(phone(&known, &pc, Alpn::Phone), server).client_error, wanted);
    }
}

/// Somebody who can make the host's key sign as a client would otherwise pair the host with itself.
#[test]
fn the_hosts_own_key_does_not_get_in() {
    let (pc, other) = (key(), key());
    let mut client = phone(&other, &pc, Alpn::Pairing);
    client.client_auth_cert_resolver = tls::client_config(pc.clone(), other.public_key().digest(), Alpn::Pairing).unwrap().client_auth_cert_resolver;
    let (error, _) = meet(client, tls::pairing_server_config(pc.clone()).unwrap()).refused_by_host();
    assert_eq!(error, Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure));
}

/// A second connection with the same configurations is a handshake like the first: the phone proves its key again, so one that
/// was removed in between does not get in on what an earlier connection left.
#[test]
fn every_connection_proves_the_keys_again() {
    let (pc, known) = (key(), key());
    let (client, server) = (phone(&known, &pc, Alpn::Phone), host(&pc, &[&known]));
    for _ in 0..2 {
        let met = meet(client.clone(), server.clone());
        assert_eq!(met.client.handshake_kind(), Some(HandshakeKind::Full));
        assert_eq!(met.server.handshake_kind(), Some(HandshakeKind::Full));
    }

    // Against ends that would resume: a host that hands tickets out, and a phone that keeps them. Together they do resume.
    let mut handing_out = server.clone();
    handing_out.session_storage = rustls::server::ServerSessionMemoryCache::new(8);
    handing_out.send_tls13_tickets = 2;
    let mut keeping = client.clone();
    keeping.resumption = rustls::client::Resumption::in_memory_sessions(8);
    for (client, server, second) in
        [(&keeping, &handing_out, HandshakeKind::Resumed), (&client, &handing_out, HandshakeKind::Full), (&keeping, &server, HandshakeKind::Full)]
    {
        assert_eq!(meet(client.clone(), server.clone()).client.handshake_kind(), Some(HandshakeKind::Full));
        let met = meet(client.clone(), server.clone());
        assert_eq!(met.client.handshake_kind(), Some(second));
        assert_eq!(tls::peer(&met.client, Alpn::Phone).is_ok(), second == HandshakeKind::Full, "a resumed connection has no peer");
    }
}

/// What goes over the wire in clear names nobody.
#[test]
fn the_first_message_carries_no_name() {
    let (pc, known) = (key(), key());
    let mut client = ClientConnection::new(Arc::new(phone(&known, &pc, Alpn::Phone)), tls::server_name()).unwrap();
    let mut hello = Vec::new();
    client.write_tls(&mut hello).unwrap();
    assert!(hello.windows(5).any(|window| window == b"coy/1"));
    for secret in [&b"coy.invalid"[..], &known.public_key().as_spki()[26..], known.public_key().digest().as_bytes(), pc.public_key().digest().as_bytes()] {
        assert!(!hello.windows(secret.len()).any(|window| window == secret));
    }
}

/// Another version of the client's verifier, for the client of the TLS 1.2 test.
#[derive(Debug)]
struct AnyHost;

impl rustls::client::danger::ServerCertVerifier for AnyHost {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}
