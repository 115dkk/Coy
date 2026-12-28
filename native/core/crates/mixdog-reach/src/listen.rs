// SPDX-License-Identifier: Apache-2.0
// The exclusive bind on Windows after `crates/windows-port-owner/src/ffi.rs` of
// https://github.com/115dkk/Windows_UAC_Remote_Controller, relicensed for Coy (ADR 0004).
//! The gateway's sockets: one port, IPv4 and IPv6, nobody else on it, and an accept loop that no error ends.

use std::future::Future;
use std::io;
use std::net::IpAddr;
use std::net::SocketAddr;
use std::time::Duration;

use socket2::Domain;
use socket2::Protocol;
use socket2::Socket;
use socket2::Type;
use tokio::net::TcpListener;

/// Connections the system may hold that the loop has not taken yet.
const BACKLOG: i32 = 64;

/// The wait after an accept that failed for want of something (files, memory), doubled up to the longest.
const SHORTEST_PAUSE: Duration = Duration::from_millis(50);
const LONGEST_PAUSE: Duration = Duration::from_secs(5);

/// Why the port could not be had.
#[derive(Debug, thiserror::Error)]
pub(crate) enum BindError {
    #[error("another program has port {0}")]
    Taken(u16),
    #[error("{0}")]
    System(io::Error),
}

/// The gateway owns either the listening sockets or the child that holds them.
pub(crate) enum Source {
    Here(Vec<TcpListener>),
    #[cfg(windows)]
    Program(crate::port_program::Program),
}

impl Source {
    pub(crate) async fn accept(self, take: impl Fn(tokio::net::TcpStream, SocketAddr) + Copy) {
        match self {
            Self::Here(listeners) => {
                let accepting = listeners.iter().map(|listener| accept_all(|| listener.accept(), take));
                futures::future::join_all(accepting).await;
            }
            #[cfg(windows)]
            Self::Program(program) => program.accept(take).await,
        }
    }
}

/// Listens at `port` on each of `addresses`. An address family the system does not have is left out as long as another is there;
/// a port that is taken in one of them is taken.
pub(crate) fn bind(addresses: &[IpAddr], port: u16) -> Result<Vec<TcpListener>, BindError> {
    let mut listeners = Vec::new();
    let mut missing = None;
    for address in addresses {
        match bind_one(SocketAddr::new(*address, port)) {
            Ok(listener) => listeners.push(listener),
            Err(error) if is_taken(&error) => return Err(BindError::Taken(port)),
            Err(error) if address.is_ipv6() && is_no_family(&error) => missing = Some(error),
            Err(error) => return Err(BindError::System(error)),
        }
    }
    match missing {
        Some(error) if listeners.is_empty() => Err(BindError::System(error)),
        _ => Ok(listeners),
    }
}

fn bind_one(address: SocketAddr) -> io::Result<TcpListener> {
    let socket = Socket::new(Domain::for_address(address), Type::STREAM, Some(Protocol::TCP))?;
    if address.is_ipv6() {
        // IPv4 has a socket of its own, so that neither depends on how the system maps one into the other.
        socket.set_only_v6(true)?;
    }
    alone(&socket)?;
    socket.bind(&address.into())?;
    socket.listen(BACKLOG)?;
    socket.set_nonblocking(true)?;
    TcpListener::from_std(socket.into())
}

/// Lets nobody else have the port beside this socket. Without the option Windows gives a wildcard address to one program while
/// another holds `127.0.0.1` at the same port, and a phone would reach whichever the system picks.
#[cfg(windows)]
fn alone(socket: &Socket) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket as _;

    use windows_sys::Win32::Networking::WinSock::SO_EXCLUSIVEADDRUSE;
    use windows_sys::Win32::Networking::WinSock::SOCKET_ERROR;
    use windows_sys::Win32::Networking::WinSock::SOL_SOCKET;
    use windows_sys::Win32::Networking::WinSock::setsockopt;

    let on = 1i32.to_ne_bytes();
    // SAFETY: the socket is open for the whole call, and `on` holds the `BOOL` the option takes, with its length.
    let set = unsafe { setsockopt(socket.as_raw_socket() as usize, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, on.as_ptr(), on.len() as i32) };
    if set == SOCKET_ERROR { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Elsewhere a port with a listener is taken for every address that overlaps. The option only lets a core that starts again have
/// its port back while old connections of the last one are still timing out.
#[cfg(not(windows))]
fn alone(socket: &Socket) -> io::Result<()> {
    socket.set_reuse_address(true)
}

/// On Windows a port that somebody holds exclusively is refused as "access denied".
fn is_taken(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::AddrInUse || (cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied)
}

/// The system has no IPv6, or none of its interfaces has.
fn is_no_family(error: &io::Error) -> bool {
    #[cfg(unix)]
    let unsupported = error.raw_os_error() == Some(libc::EAFNOSUPPORT);
    #[cfg(windows)]
    let unsupported = error.raw_os_error() == Some(windows_sys::Win32::Networking::WinSock::WSAEAFNOSUPPORT);
    unsupported || error.kind() == io::ErrorKind::AddrNotAvailable
}

/// Peers in a row that left before they were accepted, before that is waited out like any other error: a system that reports
/// it without end must not keep a processor busy.
const MOST_ABORTED: u32 = 64;

/// Hands every connection `accept` gives to `take`, until it is dropped. A peer that left before it was accepted is its own
/// affair; any other error is waited out, since a listener that ends would shut every phone out until the core starts again.
pub(crate) async fn accept_all<S, A>(mut accept: impl FnMut() -> A, mut take: impl FnMut(S, SocketAddr)) -> std::convert::Infallible
where
    A: Future<Output = io::Result<(S, SocketAddr)>>,
{
    let mut pause = SHORTEST_PAUSE;
    let mut aborted = 0;
    loop {
        match accept().await {
            Ok((stream, from)) => {
                (pause, aborted) = (SHORTEST_PAUSE, 0);
                take(stream, from);
            }
            Err(error) if aborted < MOST_ABORTED && is_the_peers(&error) => aborted += 1,
            Err(error) => {
                tracing::warn!(%error, "the phone listener could not accept a connection and tries again");
                mixdog_rt::time::sleep(pause).await;
                pause = (pause * 2).min(LONGEST_PAUSE);
            }
        }
    }
}

fn is_the_peers(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset | io::ErrorKind::Interrupted)
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::net::Ipv6Addr;

    use super::*;

    const LOOPBACK: [IpAddr; 2] = [IpAddr::V4(Ipv4Addr::LOCALHOST), IpAddr::V6(Ipv6Addr::LOCALHOST)];
    const EVERYWHERE: [IpAddr; 2] = [IpAddr::V4(Ipv4Addr::UNSPECIFIED), IpAddr::V6(Ipv6Addr::UNSPECIFIED)];

    /// A program on `127.0.0.1` alone has the port: the wildcard does not get it beside that program, and the other way round.
    #[tokio::test]
    async fn a_port_belongs_to_one_program() {
        let other = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = other.local_addr().unwrap().port();
        assert!(matches!(bind(&EVERYWHERE, port), Err(BindError::Taken(taken)) if taken == port));
        assert!(matches!(bind(&LOOPBACK, port), Err(BindError::Taken(_))));
        drop(other);
        let own = bind(&LOOPBACK, port).unwrap();
        assert!(own.iter().all(|listener| listener.local_addr().unwrap().port() == port));
        assert!(matches!(bind(&EVERYWHERE, port), Err(BindError::Taken(_))));
        drop(own);
        assert!(bind(&LOOPBACK, port).is_ok(), "and is free again");
    }

    /// Whatever goes wrong between them, both connections are taken, and only what lacks something is waited for.
    #[tokio::test(start_paused = true)]
    async fn no_error_ends_the_loop() {
        let from: SocketAddr = "10.0.0.1:5".parse().unwrap();
        let mut script = vec![Err(io::ErrorKind::ConnectionAborted), Ok(1), Err(io::ErrorKind::ConnectionReset)];
        script.extend([Err(io::ErrorKind::Other); 20]);
        script.extend([Ok(2), Err(io::ErrorKind::OutOfMemory), Ok(3)]);
        let mut script = script.into_iter();
        let (sender, mut taken) = tokio::sync::mpsc::unbounded_channel();
        let started = tokio::time::Instant::now();
        let looping = accept_all(
            || {
                let next = script.next();
                async move {
                    match next {
                        Some(next) => next.map(|stream: i32| (stream, from)).map_err(io::Error::from),
                        None => std::future::pending().await,
                    }
                }
            },
            |stream, _| {
                let _ = sender.send((stream, started.elapsed()));
            },
        );
        let heard = async { [taken.recv().await.unwrap(), taken.recv().await.unwrap(), taken.recv().await.unwrap()] };
        let heard = mixdog_rt::time::timeout(LONGEST_PAUSE * 60, heard);
        let heard = tokio::select! { biased; heard = heard => heard, never = looping => match never {} };
        let [first, second, third] = heard.expect("the loop goes on");
        assert_eq!(first, (1, Duration::ZERO));
        assert!(second.0 == 2 && second.1 > LONGEST_PAUSE * 10 && second.1 < LONGEST_PAUSE * 20, "{second:?}");
        assert_eq!((third.0, third.1 - second.1), (3, SHORTEST_PAUSE), "after a success the wait is short again");
    }

    /// An error that is a peer's own affair a few times, and the system's when it never stops: then the loop waits too.
    #[tokio::test(start_paused = true)]
    async fn an_error_without_end_does_not_spin() {
        let calls = std::cell::Cell::new(0u32);
        let looping = accept_all(
            || {
                calls.set(calls.get() + 1);
                async { Err::<((), SocketAddr), _>(io::ErrorKind::ConnectionAborted.into()) }
            },
            |(), _| {},
        );
        let minute = mixdog_rt::time::sleep(Duration::from_secs(60));
        tokio::select! { () = minute => {}, never = looping => match never {} }
        assert!((MOST_ABORTED..MOST_ABORTED + 40).contains(&calls.get()), "{} calls in a minute", calls.get());
    }
}
