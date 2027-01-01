//! A race ends at the upgrade, not at the first open port. In particular neither a stale address nor a stranger's hint
//! gets to keep us from trying the next one.

use mixdog_app_protocol::v2::reach::{ReachWay, ReachWayKind as Kind};
use std::collections::{HashSet, VecDeque};
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::{StreamExt, stream::FuturesUnordered};
use mixdog_app_server_client::DialFailure;
use mixdog_reach_wire::contract::{self, UpgradeRequired};
use mixdog_reach_wire::pairing::MAX_MESSAGE_BYTES;
use mixdog_reach_wire::tls::{self, Alpn};
use mixdog_reach_wire::{KeyDigest, PublicKey, Signer, rustls};
use tokio::io::AsyncReadExt;
use tokio::net::{TcpSocket, TcpStream};
use tokio::runtime::Handle;
use tokio::time::{Instant, sleep_until, timeout};
use tokio_rustls::{TlsConnector, client::TlsStream};
use tokio_tungstenite::tungstenite::{
    Error,
    client::IntoClientRequest,
    http::StatusCode,
    protocol::{Role, WebSocketConfig},
};
use tokio_tungstenite::{WebSocketStream, client_async_with_config};
use tokio_util::sync::CancellationToken;

// Between two addresses. Don't spend seconds walking a home network from mobile data.
const STAGGER: Duration = Duration::from_millis(25);
/// How long the ways from outside wait while one at home may answer. Many routers answer at their outside address from inside as well, and a
/// phone that came home would go round by it for good, since that way has worked last.
const HOME_FIRST: Duration = Duration::from_millis(200);
const ONE: Duration = Duration::from_secs(10);
pub(super) const ALL: Duration = Duration::from_secs(15);

pub(super) type Socket = WebSocketStream<TlsStream<TcpStream>>;

pub(super) struct Opened {
    pub socket: Socket,
    pub endpoint: SocketAddr,
    pub version: Option<String>,
    pub phone: PublicKey,
    pub kind: Kind,
}

/// The stream of one file or page. It has no WebSocket, and nothing was said on it.
pub(super) struct Direct {
    pub stream: TlsStream<TcpStream>,
    pub endpoint: SocketAddr,
}

/// Numeric hints are ready immediately. Resolve names beside them, not before them.
pub(super) struct Addresses {
    pub numeric: Vec<SocketAddr>,
    pub ways: Vec<ReachWay>,
}

fn kind(endpoint: SocketAddr) -> Kind {
    use std::net::IpAddr;
    match endpoint.ip().to_canonical() {
        IpAddr::V4(ip) if matches!(ip.octets(), [100, 64..=127, _, _]) => Kind::Vpn,
        IpAddr::V6(ip) if ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0] => Kind::Vpn,
        IpAddr::V4(ip) if ip.is_private() || ip.is_loopback() || ip.is_link_local() => Kind::Home,
        IpAddr::V6(ip) if ip.is_unique_local() || ip.is_loopback() || ip.is_unicast_link_local() => Kind::Home,
        _ => Kind::Outside,
    }
}

pub(super) async fn race(
    addresses: Addresses,
    host: KeyDigest,
    signer: Arc<dyn Signer>,
    alpn: Alpn,
    discard: impl Fn(SocketAddr),
) -> Result<Opened, DialFailure> {
    let (mut opened, kind) = race_by(addresses, |endpoint| dial(endpoint, host, signer.clone(), alpn), discard).await?;
    opened.kind = kind;
    Ok(opened)
}

/// The first address at which the host proves its key. Whether it still knows this phone shows with the first byte it sends.
pub(super) async fn race_for_file(addresses: Addresses, host: KeyDigest, signer: Arc<dyn Signer>, discard: impl Fn(SocketAddr)) -> Result<Direct, DialFailure> {
    let one = |endpoint| {
        let secured = secure(endpoint, host, signer.clone(), Alpn::Files);
        async move { secured.await.map(|(stream, ..)| Direct { stream, endpoint }) }
    };
    race_by(addresses, one, discard).await.map(|(file, _)| file)
}

/// A core from before pages drops the ClientHello. A TCP refusal, a timeout and a wrong key say nothing about its age.
pub(super) async fn race_for_page(
    addresses: Addresses,
    host: KeyDigest,
    signer: Arc<dyn Signer>,
    discard: impl Fn(SocketAddr),
) -> Result<Direct, crate::PageRefusal> {
    use crate::PageRefusal;
    let closed = AtomicBool::new(false);
    let one = |endpoint| {
        let secured = secure(endpoint, host, signer.clone(), Alpn::Page);
        let closed = &closed;
        async move {
            match secured.await {
                Ok((stream, ..)) => Ok(Direct { stream, endpoint }),
                Err(Failed::Closed) => {
                    closed.store(true, Ordering::Relaxed);
                    Err(UNREACHABLE)
                }
                Err(other) => Err(other),
            }
        }
    };
    match race_by(addresses, one, discard).await {
        Ok((opened, _)) => Ok(opened),
        Err(DialFailure::Signer(_)) => Err(PageRefusal::Failed),
        Err(_) if closed.load(Ordering::Relaxed) => Err(PageRefusal::TooOld),
        Err(_) => Err(PageRefusal::Unreachable),
    }
}

async fn race_by<T, F: Future<Output = Result<T, Failed>>>(
    addresses: Addresses,
    one: impl Fn(SocketAddr) -> F,
    discard: impl Fn(SocketAddr),
) -> Result<(T, Kind), DialFailure> {
    // Home before a VPN, and in each what has worked last.
    let (mut home, mut vpn, mut outside) = (VecDeque::new(), VecDeque::new(), VecDeque::new());
    let mut queue = |endpoint, kind| match kind {
        Kind::Home => home.push_back((endpoint, kind)),
        Kind::Vpn => vpn.push_back((endpoint, kind)),
        Kind::Outside => outside.push_back((endpoint, kind)),
    };
    let mut resolving = FuturesUnordered::new();
    let mut tried = HashSet::new();
    let mut hints = addresses.numeric.into_iter();
    if let Some(last) = hints.next() {
        let known = addresses.ways.iter().find(|w| w.address.parse() == Ok(last));
        queue(last, known.map_or_else(|| kind(last), |w| w.kind));
    }
    for way in addresses.ways {
        if let Ok(endpoint) = way.address.parse::<SocketAddr>() {
            queue(endpoint, way.kind);
        } else {
            resolving.push(async move {
                let lookup = tokio::net::lookup_host(way.address);
                (way.kind, timeout(Duration::from_secs(3), lookup).await)
            });
        }
    }
    hints.for_each(|addr| queue(addr, kind(addr)));
    home.append(&mut vpn);
    let mut near = home;
    let mut running = FuturesUnordered::new();
    let mut next = Instant::now();
    let outside_from = next + HOME_FIRST;
    // How many near ones are asked and have not answered.
    let mut asked = 0;
    let mut failure = DialFailure::NoNetwork;
    loop {
        let due = if near.is_empty() && asked > 0 { next.max(outside_from) } else { next };
        tokio::select! {
            Some((kind, resolved)) = resolving.next(), if !resolving.is_empty() => {
                if let Ok(Ok(addresses)) = resolved {
                    let to = if kind == Kind::Outside { &mut outside } else { &mut near };
                    for endpoint in addresses { to.push_front((endpoint, kind)); }
                    next = Instant::now();
                }
            }
            Some((endpoint, kind, result)) = running.next(), if !running.is_empty() => {
                asked -= usize::from(kind != Kind::Outside);
                match result {
                    Ok(opened) => return Ok((opened, kind)),
                    Err(Failed::Tls | Failed::Closed) => {
                        discard(endpoint);
                        failure = DialFailure::Unreachable;
                    }
                    Err(Failed::Dial(DialFailure::NoNetwork)) => {}
                    Err(Failed::Dial(why)) if why.terminal() || matches!(why, DialFailure::Signer(_)) => return Err(why),
                    Err(Failed::Dial(why)) => failure = why,
                }
                next = Instant::now();
            }
            () = sleep_until(due), if !near.is_empty() || !outside.is_empty() => {
                let first = if Instant::now() >= outside_from { outside.pop_front() } else { None };
                let (endpoint, kind) = first.or_else(|| near.pop_front()).or_else(|| outside.pop_front()).expect("an address remains");
                if !tried.insert(endpoint) { continue; }
                asked += usize::from(kind != Kind::Outside);
                let dialling = timeout(ONE, one(endpoint));
                running.push(async move { (endpoint, kind, dialling.await.unwrap_or(Err(Failed::Tls))) });
                next = Instant::now() + STAGGER;
            }
            else => return Err(failure),
        }
    }
}

enum Failed {
    Closed,
    Tls,
    Dial(DialFailure),
}

const UNREACHABLE: Failed = Failed::Dial(DialFailure::Unreachable);

/// TCP and TLS to one address, with this phone's key and the host as the peer that proved its own.
async fn secure(endpoint: SocketAddr, host: KeyDigest, signer: Arc<dyn Signer>, alpn: Alpn) -> Result<(TlsStream<TcpStream>, PublicKey, tls::Peer), Failed> {
    let socket = if endpoint.is_ipv4() { TcpSocket::new_v4() } else { TcpSocket::new_v6() }.map_err(|_| UNREACHABLE)?;
    if matches!(alpn, Alpn::Phone | Alpn::Pairing) {
        // A flushed fragment counts as progress. Don't let the kernel take a whole upload on a dead network. A file has the word of
        // the other side for its progress, and would be slowed down by it.
        socket.set_send_buffer_size(64 * 1024).map_err(|_| UNREACHABLE)?;
    }
    let tcp = socket.connect(endpoint).await.map_err(|error| match error.kind() {
        io::ErrorKind::NetworkDown | io::ErrorKind::NetworkUnreachable => Failed::Dial(DialFailure::NoNetwork),
        _ => UNREACHABLE,
    })?;
    let _ = tcp.set_nodelay(true);
    // rustls calls the Keystore from inside poll. Drive just this handshake on a blocking thread, even on a
    // single-thread runtime. Dropping the race cancels its I/O; a signature already in progress can finish there.
    let stop = CancellationToken::new();
    let _cancel = stop.clone().drop_guard();
    tokio::task::spawn_blocking(move || {
        Handle::current().block_on(stop.run_until_cancelled(async move {
            let phone = signer.public_key();
            let config = tls::client_config(signer, host, alpn).map_err(|_| Failed::Tls)?;
            let stream = TlsConnector::from(Arc::new(config)).connect(tls::server_name(), tcp).await.map_err(|error| {
                match error.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
                    Some(rustls::Error::General(why)) => Failed::Dial(DialFailure::Signer(why.clone())),
                    None if alpn == Alpn::Page && matches!(error.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset) => Failed::Closed,
                    _ => Failed::Tls,
                }
            })?;
            let peer = tls::peer(stream.get_ref().1, alpn).map_err(|_| Failed::Tls)?;
            Ok((stream, phone, peer))
        }))
    })
    .await
    .map_err(|_| UNREACHABLE)?
    .ok_or(UNREACHABLE)?
}

async fn dial(endpoint: SocketAddr, host: KeyDigest, signer: Arc<dyn Signer>, alpn: Alpn) -> Result<Opened, Failed> {
    let (mut stream, phone, peer) = secure(endpoint, host, signer, alpn).await?;
    let mut request = format!("wss://{endpoint}{}", contract::UPGRADE_PATH).into_client_request().map_err(|_| UNREACHABLE)?;
    let limit = match alpn {
        Alpn::Files | Alpn::Page => return Err(UNREACHABLE),
        Alpn::Phone => {
            request.headers_mut().insert(contract::CONTRACT_HEADER, contract::CONTRACT.into());
            16 << 20
        }
        Alpn::Pairing => MAX_MESSAGE_BYTES,
    };
    let config = WebSocketConfig::default().max_frame_size(Some(limit)).max_message_size(Some(limit));
    // Borrow the stream: tungstenite hands back only the bytes after the headers in the same read on HTTP error.
    // On success neither protocol allows the host to speak before our first message (initialize or hello).
    let version = match client_async_with_config(request, &mut stream, Some(config)).await {
        Ok((_, response)) if alpn == Alpn::Phone => {
            let value = response.headers().get(contract::CORE_VERSION_HEADER).and_then(|h| h.to_str().ok()).filter(|v| !v.is_empty());
            Some(value.ok_or(UNREACHABLE)?.to_owned())
        }
        Ok(_) => None,
        Err(Error::Io(error)) if tls::refused(&peer, &error) => return Err(Failed::Dial(DialFailure::Removed)),
        Err(Error::Http(response)) if response.status() == StatusCode::UPGRADE_REQUIRED && alpn == Alpn::Phone => {
            let length = response.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse::<usize>().ok());
            let mut body = response.into_body().unwrap_or_default();
            if let Some(length) = length {
                if length > 4096 || length < body.len() {
                    return Err(UNREACHABLE);
                }
                let read = body.len();
                body.resize(length, 0);
                stream.read_exact(&mut body[read..]).await.map_err(|_| UNREACHABLE)?;
            }
            let answer: UpgradeRequired = serde_json::from_slice(&body).map_err(|_| UNREACHABLE)?;
            return Err(Failed::Dial(DialFailure::Contract {
                ours: contract::CONTRACT,
                oldest: answer.oldest,
                newest: answer.contract,
                core_version: answer.core_version,
            }));
        }
        Err(_) => return Err(UNREACHABLE),
    };
    let socket = WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await;
    Ok(Opened { socket, endpoint, version, phone, kind: kind(endpoint) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "192.168.0.7:22690";
    const VPN: &str = "100.64.1.5:22690";
    const OUT: &str = "5.5.5.5:22690";

    /// What wins and after how long. Each address answers after its time, with success or without; one that is not named never does.
    async fn wins(last: &[&str], ways: &[&str], answers: &[(&str, u64, bool)]) -> Option<(Kind, u64)> {
        let numeric = last.iter().map(|one| one.parse().unwrap()).collect();
        let ways = ways.iter().map(|one| ReachWay { address: (*one).to_owned(), kind: kind(one.parse().unwrap()) }).collect();
        let one = |endpoint: SocketAddr| {
            let answer = answers.iter().find(|(address, ..)| address.parse() == Ok(endpoint)).copied();
            async move {
                let Some((_, ms, good)) = answer else { std::future::pending().await };
                tokio::time::sleep(Duration::from_millis(ms)).await;
                if good { Ok(()) } else { Err(UNREACHABLE) }
            }
        };
        let began = Instant::now();
        let won = race_by(Addresses { numeric, ways }, one, |_| {}).await;
        won.ok().map(|((), kind)| (kind, began.elapsed().as_millis() as u64))
    }

    #[tokio::test(start_paused = true)]
    async fn at_home_the_way_at_home_wins_although_the_one_from_outside_worked_last() {
        let answers = [(OUT, 5, true), (HOME, 90, true), (VPN, 5, true)];
        assert_eq!(wins(&[OUT, HOME], &[OUT, HOME], &answers).await, Some((Kind::Home, 90)), "the router answers from inside as well");
        assert_eq!(wins(&[OUT], &[OUT, VPN], &answers).await.unwrap().0, Kind::Vpn);
    }

    #[tokio::test(start_paused = true)]
    async fn elsewhere_the_way_from_outside_is_not_held_up_for_long() {
        let answers = [(OUT, 40, true)];
        assert_eq!(wins(&[HOME, OUT], &[OUT, HOME], &answers).await, Some((Kind::Outside, 240)));
        let many: Vec<String> = (1..30).map(|n| format!("192.168.7.{n}:22690")).chain([OUT.to_owned()]).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let (kind, ms) = wins(&[HOME], &many, &answers).await.unwrap();
        assert!(kind == Kind::Outside && ms <= 265, "{ms} ms, however many addresses the home has");
        // Nobody is at home: refused, or no way there.
        assert_eq!(wins(&[HOME], &[OUT, HOME], &[(OUT, 40, true), (HOME, 3, false)]).await, Some((Kind::Outside, 43)));
        assert_eq!(wins(&[OUT], &[OUT], &answers).await, Some((Kind::Outside, 40)), "there is nothing to wait for");
    }
}
