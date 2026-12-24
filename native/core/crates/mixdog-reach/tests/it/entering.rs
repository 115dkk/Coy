//! The way in: who gets through TLS and the upgrade, and that nobody else reaches the core.

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use mixdog_reach_wire::contract;
use mixdog_reach_wire::contract::UpgradeRequired;
use mixdog_reach_wire::rustls;
use mixdog_reach_wire::rustls::ClientConfig;
use mixdog_reach_wire::tls;
use mixdog_reach_wire::tls::Alpn;
use serde_json::json;
use tokio::io::AsyncReadExt as _;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::Error as WsError;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;

use crate::bench::Bench;
use crate::bench::Given;
use crate::bench::Known;
use crate::bench::quick;
use crate::phone::CONTRACT;
use crate::phone::Rpc;
use crate::phone::config;
use crate::phone::connect;
use crate::phone::dial_from;
use crate::phone::secure;
use crate::phone::soon;
use crate::phone::upgrade;
use crate::phone::verdict;

/// Nothing of the ones that were refused was ever a connection of the core's.
fn nobody_reached_the_core(bench: &Bench) {
    assert!(bench.told().is_empty() && bench.hub.is_empty(), "{:?}", bench.told());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_known_phone_talks_to_the_core_as_itself() {
    let phone = Known::new("내 휴대폰");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let mut rpc = connect(&bench, &phone).await;
    assert!(rpc.works().await);

    let told = bench.told();
    let peer = format!("{}-1", phone.id);
    let served = format!("serve Relay {{ peer_id: {peer:?} }} as Some({:?})", phone.id);
    assert_eq!(told, [format!("attach 1 {peer} {} 내 휴대폰", phone.id), format!("connect 1 {peer}"), served], "the registry before the server");
    let state = bench.state(|state| state.phones[0].connected).await;
    assert!(state.phones[0].last_seen_at.is_some() && state.enabled);

    drop(rpc);
    bench.state(|state| !state.phones[0].connected).await;
    assert_eq!(bench.told().last(), Some(&format!("detach 1 {peer}")));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_key_fails_the_handshake() {
    let (known, stranger) = (Known::new("a"), Known::new("b"));
    let bench = Bench::new(Given::knowing(&[&known])).await;
    bench.listening().await;
    let mut stream = secure(bench.address(), config(&stranger.key, bench.host, Alpn::Phone)).await.unwrap();
    let host = tls::peer(stream.get_ref().1, Alpn::Phone).unwrap();
    let error = verdict(&mut stream).await.expect("the host says why");
    assert!(tls::refused(&host, &error), "{error}");
    nobody_reached_the_core(&bench);
}

/// The inline test runtime puts both classes on the same threads. Use the core's own executors here.
#[tokio::test]
async fn a_strangers_handshake_stays_off_the_desktops_threads() {
    let (runtime, tokens) = mixdog_rt::exec::boot(mixdog_rt::exec::RtConfig::for_cores(4)).unwrap();
    let data = tempfile::tempdir().unwrap();
    let port = crate::bench::free_port();
    let (gateway, host) = crate::bench::without_phones(data.path().to_owned(), port, tokens.durability_io).await;
    let phone = Known::new("a");
    let tls = TlsConnector::from(Arc::new(config(&phone.key, host, Alpn::Phone)));
    // Stay within the initial allowance for an unfamiliar address.
    for _ in 0..10 {
        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        let mut stream = tls.connect(tls::server_name(), tcp).await.unwrap();
        assert!(verdict(&mut stream).await.is_some());
    }
    gateway.stop().await;
    let tasks = runtime.diagnostics().tasks;
    let entry = tasks.iter().find(|row| row.task == "reach.enter").unwrap();
    println!("10 unknown keys: {:?} in {:?}, {:?} per attempt", entry.poll.sum, entry.class, entry.poll.sum / 10);
    assert_eq!(entry.class, mixdog_rt::TaskClass::Work);
}

/// The same client gets a connection with TLS 1.3 and with a key, and loses it by one of the two.
#[tokio::test(flavor = "multi_thread")]
async fn tls_1_2_and_a_client_without_a_key_are_refused() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let client = |version: &'static rustls::SupportedProtocolVersion, with_key: bool| {
        let own = config(&phone.key, bench.host, Alpn::Phone);
        let builder = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()));
        let builder = builder.with_protocol_versions(&[version]).unwrap().dangerous().with_custom_certificate_verifier(Arc::new(AnyHost));
        let mut config =
            if with_key { builder.with_client_cert_resolver(own.client_auth_cert_resolver) } else { builder.with_client_cert_resolver(Arc::new(NoKey)) };
        config.alpn_protocols = own.alpn_protocols;
        config
    };
    let stream = secure(bench.address(), client(&rustls::version::TLS13, true)).await.unwrap();
    assert!(upgrade(stream, "/phone", &CONTRACT).await.is_ok(), "the client itself is a right one");
    bench.gateway.stop().await;

    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let error = secure(bench.address(), client(&rustls::version::TLS12, true)).await.unwrap_err();
    assert_eq!(alert(&error), Some(rustls::AlertDescription::ProtocolVersion), "{error}");
    let mut stream = secure(bench.address(), client(&rustls::version::TLS13, false)).await.unwrap();
    let error = verdict(&mut stream).await.expect("the host says why");
    assert_eq!(alert(&error), Some(rustls::AlertDescription::CertificateRequired), "{error}");
    nobody_reached_the_core(&bench);
}

fn alert(error: &std::io::Error) -> Option<rustls::AlertDescription> {
    match error.get_ref()?.downcast_ref::<rustls::Error>()? {
        rustls::Error::AlertReceived(alert) => Some(*alert),
        _ => None,
    }
}

/// What a client dials for has to be one thing, and open. Otherwise the socket is closed, without a word of TLS.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_dials_for_one_thing_that_is_open() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let naming = |alpn: &[&str]| {
        let mut config = config(&phone.key, bench.host, Alpn::Phone);
        config.alpn_protocols = alpn.iter().map(|name| name.as_bytes().to_vec()).collect();
        config
    };
    assert!(secure(bench.address(), naming(&["coy/1"])).await.is_ok());
    for alpn in
        [&[][..], &["coy/2"], &["h2"], &["coy/1", "coy-pair/1"], &["coy-pair/1", "coy/1"], &["h2", "coy/1"], &["coy-files/2"], &["coy-files/1", "coy/1"]]
    {
        let error = secure(bench.address(), naming(alpn)).await.unwrap_err();
        assert_eq!(alert(&error), None, "{alpn:?}: {error}");
    }
    // Nobody is being paired, so not even a known phone gets a connection for that.
    assert!(secure(bench.address(), config(&phone.key, bench.host, Alpn::Pairing)).await.is_err());
    nobody_reached_the_core(&bench);
}

/// A phone whose contract this core does not serve is told which side is behind. The last case is the same request with a
/// contract that is served.
#[tokio::test(flavor = "multi_thread")]
async fn a_contract_outside_the_range_is_answered_with_both_ends_of_it() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let name = contract::CONTRACT_HEADER;
    for headers in [&[][..], &[(name, "0")], &[(name, "2")], &[(name, "one")], &[(name, "1"), (name, "1")]] {
        let stream = secure(bench.address(), config(&phone.key, bench.host, Alpn::Phone)).await.unwrap();
        let Err(WsError::Http(answer)) = upgrade(stream, "/phone", headers).await else { panic!("{headers:?} got in") };
        assert_eq!(answer.status(), 426, "{headers:?}");
        assert_eq!(answer.headers()[contract::CORE_VERSION_HEADER], crate::bench::VERSION);
        let body: UpgradeRequired = serde_json::from_slice(answer.body().as_deref().unwrap()).unwrap();
        assert_eq!(body, UpgradeRequired { core_version: crate::bench::VERSION.to_owned(), contract: 1, oldest: 1 });
    }
    nobody_reached_the_core(&bench);
    let stream = secure(bench.address(), config(&phone.key, bench.host, Alpn::Phone)).await.unwrap();
    assert!(upgrade(stream, "/phone", &[(name, "1")]).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_web_page_and_another_path_are_refused() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let page = [CONTRACT[0], ("origin", "https://example.org")];
    for (path, headers, status) in
        [("/phone", &page[..], 403), ("/phone", &[CONTRACT[0], ("origin", "null")], 403), ("/rpc", &CONTRACT, 404), ("/phone/", &CONTRACT, 404)]
    {
        let stream = secure(bench.address(), config(&phone.key, bench.host, Alpn::Phone)).await.unwrap();
        let Err(WsError::Http(answer)) = upgrade(stream, path, headers).await else { panic!("{path} got in") };
        assert_eq!(answer.status(), status, "{path} {headers:?}");
    }
    nobody_reached_the_core(&bench);
}

/// Two hundred sockets that say nothing: the desktop connects as usual, and so does a phone from another machine.
#[tokio::test(flavor = "multi_thread")]
async fn strangers_that_hang_shut_nobody_out() {
    let phone = Known::new("a");
    let given = Given { options: mixdog_reach::Options { enter_within: Duration::from_secs(3), ..quick() }, ..Given::knowing(&[&phone]) };
    let bench = Bench::new(given).await;
    bench.listening().await;
    let desktops = bench.desktops().await;

    let mut hanging = Vec::new();
    for _ in 0..200 {
        hanging.push(TcpStream::connect(bench.address()).await.unwrap());
    }
    assert_eq!(bench.hub.len(), 0, "none of them counts as a connection of the core");
    let mut request = format!("ws://{desktops}/rpc").into_client_request().unwrap();
    request.headers_mut().insert("authorization", crate::bench::desktops_authorization().parse().unwrap());
    let (socket, _) = soon("the desktop's connection", tokio_tungstenite::client_async(request, TcpStream::connect(desktops).await.unwrap())).await.unwrap();
    let mut desktop = Rpc { socket };
    desktop.initialize(json!({})).await;
    assert!(desktop.works().await);
    assert_eq!(bench.hub.len(), 1);

    // The two hundred came from one address, which has four places. A phone at another one gets in at once.
    let at = |last: u8| Ipv4Addr::new(127, 0, 0, last);
    let from = async |last: u8| {
        let stream = dial_from(at(last), bench.address()).await?;
        TlsConnector::from(Arc::new(config(&phone.key, bench.host, Alpn::Phone))).connect(tls::server_name(), stream).await
    };
    let stream = soon("a phone beside the strangers", from(2)).await.unwrap();
    upgrade(stream, "/phone", &CONTRACT).await.unwrap();

    assert!(desktop.works().await);
}

#[tokio::test]
async fn a_phone_gets_in_beside_silent_sockets_even_at_its_own_address() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let to = bench.address();
    // Once this address has proved a key, the unfamiliar-origin rate limit no longer applies.
    assert!(connect(&bench, &phone).await.works().await);
    let mut silent = tokio::task::JoinSet::new();
    for last in 1..=9 {
        let from = Ipv4Addr::new(127, 0, 0, last);
        for _ in 0..4 {
            let mut stream = dial_from(from, to).await.unwrap();
            silent.spawn(async move {
                loop {
                    let _ = stream.read_u8().await;
                    stream = dial_from(from, to).await.unwrap();
                }
            });
        }
    }
    let mut longest = Duration::ZERO;
    for _ in 0..20 {
        // Even a closed socket counts towards the separate bound of four connections of this phone.
        mixdog_rt::time::sleep(Duration::from_millis(40)).await;
        let at = std::time::Instant::now();
        mixdog_rt::time::timeout(Duration::from_secs(3), async {
            assert!(connect(&bench, &phone).await.works().await);
        })
        .await
        .unwrap();
        longest = longest.max(at.elapsed());
        assert!(silent.try_join_next().is_none());
    }
    println!("20 calls, longest {longest:?}");
}

/// Somebody who has proved nothing has ten seconds in all, wherever they stop.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_stops_on_its_way_in_is_dropped() {
    let phone = Known::new("a");
    let given = Given { options: mixdog_reach::Options { enter_within: Duration::from_millis(300), ..quick() }, ..Given::knowing(&[&phone]) };
    let bench = Bench::new(given).await;
    bench.listening().await;
    let mut silent = TcpStream::connect(bench.address()).await.unwrap();
    verdict(&mut silent).await;
    let mut secured = secure(bench.address(), config(&phone.key, bench.host, Alpn::Phone)).await.unwrap();
    verdict(&mut secured).await;
    nobody_reached_the_core(&bench);
}

#[derive(Debug)]
struct NoKey;

impl rustls::client::ResolvesClientCert for NoKey {
    fn resolve(&self, _: &[&[u8]], _: &[rustls::SignatureScheme]) -> Option<Arc<rustls::sign::CertifiedKey>> {
        None
    }

    fn only_raw_public_keys(&self) -> bool {
        true
    }

    fn has_certs(&self) -> bool {
        true
    }
}

/// Takes every host, so that what a test sees is the host's judgement of the client.
#[derive(Debug)]
struct AnyHost;

type Verified = Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error>;

impl rustls::client::danger::ServerCertVerifier for AnyHost {
    fn verify_server_cert(
        &self,
        _: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(&self, _: &[u8], _: &rustls::pki_types::CertificateDer<'_>, _: &rustls::DigitallySignedStruct) -> Verified {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(&self, _: &[u8], _: &rustls::pki_types::CertificateDer<'_>, _: &rustls::DigitallySignedStruct) -> Verified {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        vec![rustls::SignatureScheme::ECDSA_NISTP256_SHA256]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}
