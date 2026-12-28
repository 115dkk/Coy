//! The blocking pipe and Winsock calls run together on one thread. Dropping the owner kills the
//! child, which closes the pipes; dropping the receiver also wakes a thread waiting for room.
use std::io;
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::os::windows::io::FromRawSocket;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use mixdog_rt::{DurabilityIo, LaneToken as _};
use mixdog_spawn::owned::{OwnedChild, OwnedCommand, OwnedPipes};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use windows_sys::Win32::Networking::WinSock::*;

use super::{Files, greeting, receive};
use crate::listen::{self, BindError, Source};

const PORT: &str = "coy-port.exe";

/// `failures` counts how often in a row the program could not listen. The core listens by itself only when that has happened
/// [`super::TRIES`] times: Windows takes the core of each version for a new program and asks, and whoever is away cannot answer.
pub(crate) async fn open(io: DurabilityIo, addresses: &[IpAddr], port: u16, failures: &mut u32) -> (Result<Source, BindError>, Option<PathBuf>) {
    let mut image = None;
    match installed(io, &mut image, addresses, port).await {
        Ok(Some(program)) => {
            *failures = 0;
            return (Ok(Source::Program(program)), image);
        }
        Ok(None) => (),
        Err(error @ BindError::Taken(_)) => return (Err(error), None),
        Err(BindError::System(error)) => {
            if super::tries_again(failures) {
                return (Err(BindError::System(error)), None);
            }
            tracing::warn!(%error, "coy-port could not listen; the core will listen itself");
        }
    }
    (listen::bind(addresses, port).map(Source::Here), image)
}

async fn installed(io: DurabilityIo, image: &mut Option<PathBuf>, addresses: &[IpAddr], port: u16) -> Result<Option<Program>, BindError> {
    let job = io
        .submit_wait(&CancellationToken::new(), |lane| {
            let files = Files(lane);
            let core = std::env::current_exe()?;
            // In a shared home the setup writes the file. Without one there is nothing to wait for, and the core listens by itself.
            let program = files.home_of(&core).filter(|home| !files.is_shared(home) || mixdog_fsio::is_file(lane, home.join(PORT))).map(|home| {
                let to = home.join(PORT);
                if files.is_shared(&home) {
                    return Ok(to);
                }
                // One that could not be renewed still listens.
                if let Err(error) = files.put_in_place(&core.with_file_name(PORT), &to)
                    && !mixdog_fsio::is_file(lane, &to)
                {
                    return Err(error);
                }
                Ok(to)
            });
            Ok::<_, io::Error>((core, program))
        })
        .await
        .map_err(|_| BindError::System(io::Error::other("the core cannot reach its files now")))?;
    let (core, program) = job.await.map_err(|_| BindError::System(io::Error::other("the file lane stopped")))?.map_err(BindError::System)?;
    *image = Some(core);
    let Some(path) = program else { return Ok(None) };
    let path = path.map_err(BindError::System)?;
    let command =
        OwnedCommand::new(&path).bare().arg("listen").arg(port.to_string()).arg(std::process::id().to_string()).args(addresses.iter().map(ToString::to_string));
    let program = Program::start(command, port).await?;
    *image = Some(path);
    Ok(Some(program))
}

pub(crate) struct Program {
    _child: OwnedChild,
    sockets: mpsc::Receiver<TcpStream>,
}

impl Program {
    async fn start(command: OwnedCommand, port: u16) -> Result<Self, BindError> {
        let (child, pipes) = OwnedChild::spawn(&command).await.map_err(BindError::System)?;
        let OwnedPipes { mut output, mut input, errors } = pipes;
        drop(errors);
        let (ready, heard) = oneshot::channel();
        let (offer, sockets) = mpsc::channel(1);
        std::thread::Builder::new()
            .name("reach-port".into())
            .spawn(move || {
                let answer = greeting(&mut output, port);
                let listens = answer.is_ok();
                if ready.send(answer).is_ok() && listens {
                    let _ = receive(&mut output, &mut input, import, |socket| offer.blocking_send(socket).is_ok());
                }
            })
            .map_err(BindError::System)?;
        let result = match mixdog_rt::time::timeout(Duration::from_secs(10), heard).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(BindError::System(io::Error::other("coy-port did not answer"))),
            Err(_) => Err(BindError::System(io::ErrorKind::TimedOut.into())),
        };
        if let Err(error) = result {
            // A child with the wrong protocol might already have bound the port. Give it up before the fallback.
            child.kill();
            child.reaped().wait().await;
            return Err(error);
        }
        Ok(Self { _child: child, sockets })
    }

    pub(crate) async fn accept(mut self, take: impl Fn(tokio::net::TcpStream, SocketAddr)) {
        while let Some(socket) = self.sockets.recv().await {
            match tokio::net::TcpStream::from_std(socket).and_then(|stream| Ok((stream.peer_addr()?, stream))) {
                Ok((peer, stream)) => take(stream, peer),
                Err(error) => tracing::warn!(%error, "a phone socket could not be registered"),
            }
        }
    }
}

fn import(bytes: &[u8]) -> io::Result<TcpStream> {
    if bytes.len() != size_of::<WSAPROTOCOL_INFOW>() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // This can be the first socket the core opens. One initialization lasts for the life of the process.
    static STARTED: OnceLock<i32> = OnceLock::new();
    let code = *STARTED.get_or_init(|| {
        // SAFETY: the data buffer stays writable until startup returns.
        unsafe { WSAStartup(0x0202, &mut WSADATA::default()) }
    });
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code));
    }
    // SAFETY: exact length checked above, all fields accept every bit pattern. Copy to aligned storage.
    let info = unsafe { bytes.as_ptr().cast::<WSAPROTOCOL_INFOW>().read_unaligned() };
    let from = FROM_PROTOCOL_INFO;
    // SAFETY: use the record just once, with the same flags as the listener, for this process only.
    let raw = unsafe { WSASocketW(from, from, from, &info, 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT) };
    if raw == INVALID_SOCKET {
        // SAFETY: on the thread of the failed Winsock call.
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    // SAFETY: sole owner of the new descriptor, not the listener's descriptor.
    let socket = unsafe { TcpStream::from_raw_socket(raw as _) };
    socket.set_nonblocking(true)?;
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::os::windows::io::AsRawSocket as _;
    use tokio::io::AsyncReadExt as _;

    #[tokio::test]
    async fn the_core_takes_a_real_socket_and_answers_even_a_bad_record() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (original, _) = listener.accept().unwrap();
        let mut info = WSAPROTOCOL_INFOW::default();
        // SAFETY: stand in for the port program: a live socket, this process as target and a full output record.
        assert_eq!(unsafe { WSADuplicateSocketW(original.as_raw_socket() as _, std::process::id(), &mut info) }, 0);
        // SAFETY: all fields of this integer-only structure were initialized above.
        let bytes = unsafe { std::slice::from_raw_parts((&raw const info).cast::<u8>(), size_of_val(&info)) };
        let mut frames = b"CPT1L\0\0S\x05\0abcd!S".to_vec();
        frames.extend_from_slice(&((4 + bytes.len()) as u16).to_le_bytes());
        frames.extend_from_slice(b"efgh");
        frames.extend_from_slice(bytes);
        let mut reader = &frames[..];
        greeting(&mut reader, 1).unwrap();
        let mut answers = Vec::new();
        let mut got = None;
        receive(&mut reader, &mut answers, import, |socket| {
            got = Some(socket);
            false
        })
        .unwrap();
        assert_eq!(answers, b"abcdefgh");
        drop(original);
        let mut socket = tokio::net::TcpStream::from_std(got.unwrap()).unwrap();
        assert_eq!(socket.peer_addr().unwrap(), peer.local_addr().unwrap());
        peer.write_all(b"x").unwrap();
        assert_eq!(socket.read_u8().await.unwrap(), b'x');
    }
}
