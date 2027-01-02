//! Real sockets, raw keys and WebSockets. The host here has no core behind it: it can go silent at any step.

#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use coy_phone_core::reach::{Address, Association, AssociationId, DialFailure, Hosts, OwnNetwork, Pairing, PairingError, PhoneDescription, PinnedConnector};
use coy_phone_core::{Closed, ConnectedFrom, Connection, Connector, LinkProblem, LinkState, Target, TransportEvent, TransportHalves, Update, Updates};
use futures::{SinkExt, StreamExt};
use mixdog_reach_wire::contract::{self, UpgradeRequired};
use mixdog_reach_wire::pairing::{self, HostSide, RefusedReason};
use mixdog_reach_wire::tls::{self, Alpn, ClientKeys};
use mixdog_reach_wire::{Invitation, KeyDigest, PairingSecret, PublicKey, Signer, SignerError, SoftwareKey};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::time::{Instant, advance, pause, timeout};
use tokio_rustls::{TlsAcceptor, server::TlsStream};
use tokio_tungstenite::tungstenite::{
    Message,
    handshake::server::{Request, Response},
};
use tokio_tungstenite::{WebSocketStream, accept_hdr_async};

const SECOND: Duration = Duration::from_secs(1);
type Socket = WebSocketStream<TlsStream<TcpStream>>;

fn key() -> Arc<SoftwareKey> {
    Arc::new(SoftwareKey::generate().unwrap())
}

struct Known(KeyDigest);
impl ClientKeys for Known {
    fn allowed(&self, key: &KeyDigest) -> bool {
        self.0 == *key
    }
}

async fn listen() -> TcpListener {
    TcpListener::bind("127.0.0.1:0").await.unwrap()
}

struct Host {
    listener: TcpListener,
    key: Arc<SoftwareKey>,
    phone: Arc<SoftwareKey>,
    hosts: Hosts,
    _folder: tempfile::TempDir,
}

impl Host {
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let hosts = Hosts::open(folder.path()).unwrap().0;
        Self { listener: listen().await, key: key(), phone: key(), hosts, _folder: folder }
    }

    fn address(&self) -> SocketAddr {
        self.listener.local_addr().unwrap()
    }

    fn association(&self, addresses: &[SocketAddr]) -> Association {
        Association {
            id: AssociationId::random().unwrap(),
            host: self.key.public_key().digest(),
            host_name: Some("Home".into()),
            name: None,
            addresses: addresses.iter().map(|&endpoint| Address { endpoint, last_worked: None }).collect(),
            ways: Vec::new(),
            paired_at: 0,
            last_online: None,
        }
    }

    fn connector(&self) -> PinnedConnector {
        PinnedConnector::new(self.association(&[self.address()]), self.hosts.clone(), self.phone.clone())
    }

    fn connect(&self, addresses: &[SocketAddr]) -> (Connection, Updates) {
        let host = self.association(addresses);
        let id = host.id.clone();
        self.hosts.add(host).unwrap();
        Connection::to_host(id.as_str(), self.hosts.clone(), self.phone.clone(), "Phone".into(), "app".into()).unwrap()
    }

    async fn tls(&self, alpn: Alpn, known: KeyDigest) -> std::io::Result<TlsStream<TcpStream>> {
        let config = match alpn {
            Alpn::Phone => tls::server_config(self.key.clone(), Arc::new(Known(known))),
            Alpn::Files => tls::files_server_config(self.key.clone(), Arc::new(Known(known))),
            Alpn::Page => tls::page_server_config(self.key.clone(), Arc::new(Known(known))),
            Alpn::Pairing => tls::pairing_server_config(self.key.clone()),
        }
        .unwrap();
        let (tcp, _) = self.listener.accept().await?;
        tcp.set_nodelay(true)?;
        TlsAcceptor::from(Arc::new(config)).accept(tcp).await
    }

    #[allow(clippy::result_large_err, reason = "the callback's type is tungstenite's")]
    async fn socket(&self, alpn: Alpn) -> Socket {
        let stream = self.tls(alpn, self.phone.public_key().digest()).await.unwrap();
        assert_eq!(tls::peer(stream.get_ref().1, alpn).unwrap().into_key(), self.phone.public_key());
        accept_hdr_async(stream, |req: &Request, mut response: Response| {
            assert_eq!(req.method(), "GET");
            assert_eq!(req.uri().path(), contract::UPGRADE_PATH);
            assert!(!req.headers().contains_key("origin"));
            if alpn == Alpn::Phone {
                assert_eq!(req.headers()[contract::CONTRACT_HEADER], contract::CONTRACT.to_string());
                response.headers_mut().insert(contract::CORE_VERSION_HEADER, "host-7".parse().unwrap());
            } else {
                assert!(!req.headers().contains_key(contract::CONTRACT_HEADER));
            }
            Ok(response)
        })
        .await
        .unwrap()
    }

    async fn greet(&self) -> Socket {
        let mut socket = self.socket(Alpn::Phone).await;
        let init: Value = serde_json::from_str(&text(&mut socket).await).unwrap();
        assert_eq!(init["method"], "initialize");
        assert_eq!(init["params"]["clientInfo"]["version"], "host-7");
        let known: Value = serde_json::from_str(include_str!("../../../../../packages/protocol-client/conformance/options.json")).unwrap();
        let mut welcome = known["initializeResult"].clone();
        welcome["serverInstanceId"] = json!("host");
        socket.send(Message::text(json!({"id": init["id"], "result": welcome}).to_string())).await.unwrap();
        assert!(text(&mut socket).await.contains("initialized"));
        socket
    }

    fn invitation(&self) -> Invitation {
        Invitation::new(self.key.public_key().digest(), PairingSecret::random().unwrap(), self.address().port(), vec![self.address().ip()]).unwrap()
    }

    fn pairing(&self, invitation: &Invitation) -> Pairing {
        Pairing::begin(invitation.to_text().as_str(), self.phone.clone(), description()).unwrap()
    }

    async fn compare(&self, invitation: &Invitation) -> (Socket, pairing::HostCompares) {
        let mut socket = self.socket(Alpn::Pairing).await;
        let mut side = HostSide::new(invitation);
        let challenge = side.hello(&self.phone.public_key(), &text(&mut socket).await).unwrap();
        socket.send(Message::text(challenge.challenge())).await.unwrap();
        let compares = challenge.reveal(&text(&mut socket).await).unwrap();
        (socket, compares)
    }
}

fn description() -> PhoneDescription {
    PhoneDescription::new("Pocket", "Test").unwrap()
}

fn target() -> Target {
    Target { id: "test".into() }
}

async fn text(socket: &mut Socket) -> String {
    let Some(Ok(Message::Text(text))) = socket.next().await else { panic!("expected text") };
    text.to_string()
}

async fn link(updates: &mut Updates, until: impl Fn(&LinkState) -> bool) -> LinkState {
    while let Some(update) = updates.next().await {
        if let Update::Link(state) = update
            && until(&state)
        {
            return state;
        }
    }
    panic!("updates ended")
}

#[tokio::test]
async fn only_the_right_key_and_the_upgrade_win_the_race() {
    let host = Host::new().await;
    let silent = listen().await;
    let stranger = Host::new().await;
    let dead = listen().await.local_addr().unwrap();
    let (_connection, mut updates) = host.connect(&[dead, silent.local_addr().unwrap(), stranger.address(), host.address()]);
    timeout(SECOND, async {
        let (silent, wrong, socket, _) = tokio::join!(
            silent.accept(),
            stranger.tls(Alpn::Phone, host.phone.public_key().digest()),
            host.greet(),
            link(&mut updates, |state| matches!(state, LinkState::Online(_)))
        );
        assert!(wrong.is_err());
        let (mut silent, _) = silent.unwrap();
        let mut bytes = Vec::new();
        let _ = silent.read_to_end(&mut bytes).await;
        assert!(!bytes.is_empty());
        drop(socket);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_removed_phone_stops_on_the_first_connection_and_on_a_reconnect() {
    for reconnect in [false, true] {
        let host = Host::new().await;
        let (_connection, mut updates) = host.connect(&[host.address()]);
        if reconnect {
            let (socket, _) = tokio::join!(host.greet(), link(&mut updates, |state| matches!(state, LinkState::Online(_))));
            drop(socket);
        }
        assert!(host.tls(Alpn::Phone, key().public_key().digest()).await.is_err());
        let state = link(&mut updates, |state| {
            matches!(state, LinkState::Closed(_) | LinkState::Connecting { problem: Some(_), .. } | LinkState::Reconnecting { attempt: 1.., .. })
        })
        .await;
        assert_eq!(state, LinkState::Closed(Closed::Removed));
    }
}

/// "Access denied" is what a host says to a phone it has removed. In the clear anybody on the way can send it.
#[tokio::test]
async fn a_forged_refusal_does_not_end_the_pairing() {
    let host = Host::new().await;
    let (_connection, mut updates) = host.connect(&[host.address()]);
    let (mut forger, _) = host.listener.accept().await.unwrap();
    assert!(forger.read(&mut [0; 1024]).await.unwrap() > 0);
    forger.write_all(&[21, 3, 3, 0, 2, 2, 49]).await.unwrap();
    drop(forger);
    let (_socket, state) = timeout(Duration::from_secs(10), async {
        tokio::join!(host.greet(), link(&mut updates, |state| matches!(state, LinkState::Online(_) | LinkState::Closed(_))))
    })
    .await
    .unwrap();
    assert!(matches!(state, LinkState::Online(_)), "{state:?}");
}

#[tokio::test]
async fn an_older_or_newer_contract_is_a_terminal_answer_even_when_the_body_comes_later() {
    for (oldest, newest) in [(0, 0), (2, 3)] {
        let host = Host::new().await;
        let (_connection, mut updates) = host.connect(&[host.address()]);
        let mut stream = host.tls(Alpn::Phone, host.phone.public_key().digest()).await.unwrap();
        let mut request = [0; 1024];
        assert!(stream.read(&mut request).await.unwrap() > 0);
        let body = serde_json::to_string(&UpgradeRequired { core_version: "other".into(), contract: newest, oldest }).unwrap();
        stream
            .write_all(format!("HTTP/1.1 426 Upgrade Required\r\nContent-Length: {}\r\nCoy-Core-Version: other\r\n\r\n", body.len()).as_bytes())
            .await
            .unwrap();
        stream.flush().await.unwrap();
        tokio::task::yield_now().await;
        stream.write_all(body.as_bytes()).await.unwrap();
        stream.flush().await.unwrap();
        let state = link(&mut updates, |state| matches!(state, LinkState::Closed(_) | LinkState::Connecting { problem: Some(_), .. })).await;
        assert_eq!(state, LinkState::Closed(Closed::Contract { ours: contract::CONTRACT, oldest, newest, core_version: "other".into() }));
    }
}

#[tokio::test]
async fn network_change_restarts_a_dial_and_a_hint_can_rescue_it() {
    let host = Host::new().await;
    let silent = listen().await;
    let (connection, mut updates) = host.connect(&[silent.local_addr().unwrap()]);
    let _old = silent.accept().await.unwrap();
    connection.add_hint(host.address());
    connection.network_changed();
    timeout(SECOND, async {
        let (_socket, _) = tokio::join!(host.greet(), link(&mut updates, |state| matches!(state, LinkState::Online(_))));
    })
    .await
    .unwrap();
}

/// The phone shares its connection over USB. The computer has an address there that nobody has told it.
#[tokio::test]
async fn the_computer_is_found_in_a_network_that_the_phone_makes() {
    let host = Host::new().await;
    let stale = SocketAddr::from(([127, 0, 9, 9], host.address().port()));
    let (connection, mut updates) = host.connect(&[stale]);
    connection.set_own_networks(vec![OwnNetwork { address: "127.0.0.9".parse().unwrap(), prefix: 24, cable: true }]);
    let online = link(&mut updates, |state| matches!(state, LinkState::Online(_)));
    let greeted = async {
        // It looks whether the port is open first.
        drop(host.listener.accept().await);
        host.greet().await
    };
    let (_socket, state) = timeout(5 * SECOND, async { tokio::join!(greeted, online) }).await.unwrap();
    let LinkState::Online(core) = state else { unreachable!() };
    assert_eq!(core.connected_from, ConnectedFrom::Cable);
}

#[tokio::test]
async fn a_dead_address_keeps_trying() {
    let host = Host::new().await;
    let dead = listen().await.local_addr().unwrap();
    let (connection, mut updates) = host.connect(&[dead]);
    let state = link(&mut updates, |state| matches!(state, LinkState::Connecting { attempt: 2.., .. })).await;
    assert!(matches!(state, LinkState::Connecting { problem: Some(LinkProblem::Unreachable), .. }));
    connection.close().await;
}

async fn opened(host: &Host) -> (PinnedConnector, TransportHalves, Socket) {
    let connector = host.connector();
    let target = target();
    let (socket, halves) = tokio::join!(host.socket(Alpn::Phone), connector.open(&target));
    (connector, halves.unwrap(), socket)
}

#[tokio::test]
async fn silence_after_the_upgrade_has_its_own_deadline_even_if_frames_arrive() {
    let (_connector, mut halves, mut socket) = opened(&Host::new().await).await;
    pause();
    halves.writer.send(r#"{"method":"initialize","id":1}"#.into()).await.unwrap();
    advance(15 * SECOND).await;
    socket.send(Message::text("notification")).await.unwrap();
    assert!(matches!(halves.reader.recv().await, TransportEvent::Frame(_)));
    advance(5 * SECOND).await;
    assert!(matches!(halves.reader.recv().await, TransportEvent::Closed { .. }));
}

#[tokio::test]
async fn silence_probes_after_twenty_seconds_and_a_network_change_probes_at_once() {
    for network in [false, true] {
        let (connector, mut halves, mut socket) = opened(&Host::new().await).await;
        halves.writer.send(r#"{"method":"initialized"}"#.into()).await.unwrap();
        text(&mut socket).await;
        pause();
        let before = Instant::now();
        if network {
            connector.network_changed();
        }
        let read = tokio::spawn(async move { halves.reader.recv().await });
        if !network {
            advance(20 * SECOND).await;
        }
        assert!(matches!(socket.next().await, Some(Ok(Message::Ping(_)))));
        // Tokio rounds deadlines up to a timer tick. A real socket can also take another poll to become readable.
        let quiet = if network { Duration::ZERO } else { 20 * SECOND };
        assert!((quiet..=quiet + Duration::from_millis(2)).contains(&before.elapsed()));
        // No further read or flush at the host: tungstenite's automatic pong stays queued.
        let patience = if network { 3 * SECOND } else { 10 * SECOND };
        advance(patience - SECOND).await;
        assert!(!read.is_finished());
        advance(SECOND).await;
        assert!(matches!(read.await.unwrap(), TransportEvent::Closed { .. }));
        assert!(before.elapsed() <= quiet + patience + Duration::from_millis(4));
        tokio::time::resume();
    }
}

#[tokio::test]
async fn a_host_that_stops_reading_mid_upload_is_noticed_within_thirty_five_seconds() {
    let mut host = Host::new().await;
    // Keep loopback's receive window from swallowing the rest of the message on the host's behalf.
    let listener = TcpSocket::new_v4().unwrap();
    listener.set_recv_buffer_size(16 * 1024).unwrap();
    listener.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    host.listener = listener.listen(1).unwrap();
    let (_connector, mut halves, mut socket) = opened(&host).await;
    halves.writer.send(r#"{"method":"initialized"}"#.into()).await.unwrap();
    text(&mut socket).await;
    halves.writer.send("a".repeat(256 * 1024)).await.unwrap();
    socket.get_mut().read_exact(&mut [0; 32 * 1024]).await.unwrap();
    pause();
    let before = Instant::now();
    let event = timeout(35 * SECOND, halves.reader.recv()).await.unwrap();
    assert!(matches!(event, TransportEvent::Closed { reason, .. } if reason == "write failed"));
    assert!(before.elapsed() <= 35 * SECOND);
}

struct Slow {
    key: Arc<SoftwareKey>,
    started: Arc<tokio::sync::Notify>,
    fail: bool,
}

impl Signer for Slow {
    fn public_key(&self) -> PublicKey {
        self.key.public_key()
    }
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, SignerError> {
        self.started.notify_one();
        if self.fail {
            return Err(SignerError::new("locked"));
        }
        std::thread::sleep(Duration::from_millis(500));
        self.key.sign(message)
    }
}

#[tokio::test]
async fn a_blocking_signer_cannot_delay_a_second_socket_on_the_same_thread() {
    let host = Host::new().await;
    let (_other, mut halves, mut socket) = opened(&host).await;
    let started = Arc::new(tokio::sync::Notify::new());
    let slow = Arc::new(Slow { key: host.phone.clone(), started: started.clone(), fail: false });
    let connector = PinnedConnector::new(host.association(&[host.address()]), host.hosts.clone(), slow);
    let target = target();
    let before = Instant::now();
    let (_, result, ()) = tokio::join!(host.socket(Alpn::Phone), connector.open(&target), async {
        started.notified().await;
        socket.send(Message::text("alive")).await.unwrap();
        assert_eq!(halves.reader.recv().await, TransportEvent::Frame("alive".into()));
        assert!(before.elapsed() < Duration::from_millis(450));
    });
    assert!(result.is_ok());
}

#[tokio::test]
async fn the_signers_failure_reaches_the_caller() {
    let host = Host::new().await;
    let signer = Arc::new(Slow { key: host.phone.clone(), started: Arc::default(), fail: true });
    let connector = PinnedConnector::new(host.association(&[host.address()]), host.hosts.clone(), signer);
    let target = target();
    let (_, result) = tokio::join!(host.tls(Alpn::Phone, host.phone.public_key().digest()), connector.open(&target));
    assert!(result.is_err());
    assert!(matches!(connector.failure(), Some(DialFailure::Signer(why)) if why.contains("locked")));
}

#[tokio::test]
async fn pairing_proves_the_same_numbers_and_remembers_only_the_confirmed_host() {
    let host = Host::new().await;
    let invitation = host.invitation();
    let pairing = host.pairing(&invitation);
    let ((mut socket, compares), code) = tokio::join!(host.compare(&invitation), pairing.compare());
    assert_eq!(compares.code(), &code.unwrap());
    assert_eq!(compares.phone().name(), "Pocket");
    let id = AssociationId::random().unwrap();
    socket.send(Message::text(compares.paired(&id, "Home"))).await.unwrap();
    let association = pairing.finish().await.unwrap();
    assert_eq!(association.host, invitation.host());
    assert_eq!(association.id, id);
    assert_eq!(association.display_name(), "Home");
    assert_eq!(association.addresses[0].endpoint, host.address());
    host.hosts.add(association).unwrap();
    assert!(matches!(pairing.finish().await, Err(PairingError::WrongStep)));
    let (_connection, mut updates) = Connection::to_host(id.as_str(), host.hosts.clone(), host.phone.clone(), "Pocket".into(), "app".into()).unwrap();
    let (_socket, _) = tokio::join!(host.greet(), link(&mut updates, |state| matches!(state, LinkState::Online(_))));
}

#[tokio::test]
async fn each_host_refusal_has_its_own_end() {
    for (reason, expected) in [
        (RefusedReason::Expired, PairingError::Expired),
        (RefusedReason::Used, PairingError::Used),
        (RefusedReason::Version, PairingError::Version),
        (RefusedReason::Different, PairingError::Refused),
        (RefusedReason::Cancelled, PairingError::Cancelled),
        (RefusedReason::Failed, PairingError::HostFailed),
    ] {
        let host = Host::new().await;
        let invitation = host.invitation();
        let pairing = host.pairing(&invitation);
        if matches!(reason, RefusedReason::Expired | RefusedReason::Used | RefusedReason::Version) {
            let (_, code) = tokio::join!(
                async {
                    let mut socket = host.socket(Alpn::Pairing).await;
                    text(&mut socket).await;
                    socket.send(Message::text(pairing::refused(reason))).await.unwrap();
                },
                pairing.compare()
            );
            assert_eq!(code.unwrap_err(), expected);
        } else {
            let ((mut socket, _), code) = tokio::join!(host.compare(&invitation), pairing.compare());
            code.unwrap();
            socket.send(Message::text(pairing::refused(reason))).await.unwrap();
            assert_eq!(pairing.finish().await.unwrap_err(), expected);
        }
    }
}

#[tokio::test]
async fn a_wrong_key_never_gets_the_invitation_and_a_missing_listener_is_not_a_refusal() {
    assert!(matches!(Pairing::begin("other", key(), description()), Err(PairingError::Invitation)));
    let host = Host::new().await;
    let invitation = Invitation::new(key().public_key().digest(), PairingSecret::random().unwrap(), host.address().port(), vec![host.address().ip()]).unwrap();
    let pairing = host.pairing(&invitation);
    let (tls, code) = tokio::join!(host.tls(Alpn::Pairing, host.phone.public_key().digest()), pairing.compare());
    assert!(tls.is_err());
    assert_eq!(code.unwrap_err(), PairingError::Unreachable);
    let pairing = host.pairing(&host.invitation());
    drop(host);
    assert_eq!(pairing.compare().await.unwrap_err(), PairingError::Unreachable);
}

#[tokio::test]
async fn leaving_and_losing_the_socket_are_different_ends() {
    for end in [PairingError::Lost, PairingError::Cancelled] {
        let host = Host::new().await;
        let invitation = host.invitation();
        let pairing = host.pairing(&invitation);
        let ((socket, _), code) = tokio::join!(host.compare(&invitation), pairing.compare());
        code.unwrap();
        let finish = pairing.finish();
        tokio::pin!(finish);
        tokio::select! {
            biased;
            _ = &mut finish => panic!("no answer yet"),
            () = std::future::ready(()) => {}
        }
        if end == PairingError::Lost {
            drop(socket);
        } else {
            pairing.cancel();
        }
        assert_eq!(finish.await.unwrap_err(), end);
    }
}

#[tokio::test]
async fn comparison_keeps_the_socket_alive_for_ten_minutes_but_no_longer() {
    for confirm in [true, false] {
        let host = Host::new().await;
        let invitation = host.invitation();
        let pairing = host.pairing(&invitation);
        let ((mut socket, compares), code) = tokio::join!(host.compare(&invitation), pairing.compare());
        assert_eq!(compares.code(), &code.unwrap());
        pause();
        let start = Instant::now();
        // The app has not called finish yet. The host reads throughout the comparison, as in the ceremony.
        for n in 1..30 {
            assert!(matches!(socket.next().await, Some(Ok(Message::Ping(_)))));
            assert!(start.elapsed().abs_diff(n * 20 * SECOND) < SECOND);
            socket.flush().await.unwrap();
        }
        if confirm {
            let id = AssociationId::random().unwrap();
            socket.send(Message::text(compares.paired(&id, "Home"))).await.unwrap();
            assert_eq!(pairing.finish().await.unwrap().id, id);
        } else {
            assert_eq!(pairing.finish().await.unwrap_err(), PairingError::TimedOut);
            assert!(start.elapsed().abs_diff(600 * SECOND) < SECOND);
        }
        tokio::time::resume();
    }
}

#[tokio::test]
async fn a_silent_host_is_lost_ten_seconds_after_the_comparison_ping() {
    let host = Host::new().await;
    let invitation = host.invitation();
    let pairing = host.pairing(&invitation);
    let ((mut socket, _), code) = tokio::join!(host.compare(&invitation), pairing.compare());
    code.unwrap();
    pause();
    let start = Instant::now();
    assert!(matches!(socket.next().await, Some(Ok(Message::Ping(_)))));
    assert!(start.elapsed().abs_diff(20 * SECOND) < SECOND);
    // Leave the automatic pong queued.
    assert_eq!(pairing.finish().await.unwrap_err(), PairingError::Lost);
    assert!(start.elapsed().abs_diff(30 * SECOND) < SECOND);
}

#[tokio::test]
async fn ten_silent_addresses_do_not_delay_the_one_that_answers() {
    let host = Host::new().await;
    let mut silent = Vec::new();
    for _ in 0..10 {
        silent.push(listen().await);
    }
    let mut addresses: Vec<_> = silent.iter().map(|s| s.local_addr().unwrap()).collect();
    addresses.push(host.address());
    let (_connection, mut updates) = host.connect(&addresses);
    timeout(SECOND, async {
        tokio::join!(host.greet(), link(&mut updates, |state| matches!(state, LinkState::Online(_))));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn the_phone_learns_and_replaces_ways_on_the_pinned_connection() {
    let host = Host::new().await;
    let (connection, mut updates) = host.connect(&[host.address()]);
    let mut socket = host.greet().await;
    link(&mut updates, |state| matches!(state, LinkState::Online(_))).await;
    let request = timeout(SECOND, async {
        loop {
            let call: Value = serde_json::from_str(&text(&mut socket).await).unwrap();
            if call["method"] == "reach/ways" {
                break call;
            }
        }
    })
    .await
    .unwrap();
    let first = json!({"ways":[{"address":"localhost:22690", "kind":"outside"}]});
    socket.send(Message::text(json!({"id":request["id"],"result":first}).to_string())).await.unwrap();
    let hosts = &host.hosts;
    let saved = |expected: Value| async move {
        timeout(SECOND, async {
            loop {
                let saved = serde_json::to_value(hosts.list().unwrap()).unwrap();
                if saved[0]["ways"] == expected {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    };
    saved(first["ways"].clone()).await;
    let next = json!({"ways":[{"address":"100.64.0.1:22690", "kind":"vpn"}]});
    socket.send(Message::text(json!({"method":"reach/ways/updated", "params":next}).to_string())).await.unwrap();
    saved(next["ways"].clone()).await;
    // Do not let the test phone dial any non-loopback address on reconnect.
    let local = json!({"ways":[{"address":host.address(), "kind":"home"}]});
    socket.send(Message::text(json!({"method":"reach/ways/updated", "params":local}).to_string())).await.unwrap();
    saved(local["ways"].clone()).await;
    drop(socket);
    let mut older = timeout(Duration::from_secs(10), host.greet()).await.unwrap();
    timeout(SECOND, async {
        let mut asked = false;
        while !asked || !connection.sessions().known {
            let message = tokio::select! {
                message = text(&mut older) => message,
                _ = tokio::time::sleep(Duration::from_millis(10)) => continue,
            };
            let call: Value = serde_json::from_str(&message).unwrap();
            if call["id"].is_null() {
                continue;
            }
            let answer = if call["method"] == "thread/list" {
                json!({"id":call["id"],"result":{"data":[]}})
            } else {
                asked |= call["method"] == "reach/ways";
                json!({"id":call["id"],"error":{"code":-32601,"message":"unknown method"}})
            };
            older.send(Message::text(answer.to_string())).await.unwrap();
        }
    })
    .await
    .unwrap();
    saved(local["ways"].clone()).await;
}

#[tokio::test]
async fn a_saved_name_is_dialled_and_the_winning_way_reaches_the_screen() {
    use mixdog_app_protocol::v2::reach::{ReachWay, ReachWayKind};
    let host = Host::new().await;
    let silent = listen().await;
    let mut saved = host.association(&[silent.local_addr().unwrap()]);
    saved.ways.push(ReachWay { address: format!("localhost:{}", host.address().port()), kind: ReachWayKind::Outside });
    let id = saved.id.clone();
    host.hosts.add(saved).unwrap();
    let (_connection, mut updates) = Connection::to_host(id.as_str(), host.hosts.clone(), host.phone.clone(), "Phone".into(), "app".into()).unwrap();
    let (_socket, state) =
        timeout(SECOND, async { tokio::join!(host.greet(), link(&mut updates, |state| matches!(state, LinkState::Online(_)))) }).await.unwrap();
    let LinkState::Online(info) = state else { panic!("expected a live connection") };
    assert_eq!(info.connected_from, ConnectedFrom::Outside);
}
