#![cfg(windows)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::io::FromRawSocket;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use windows_sys::Win32::Networking::WinSock::*;

const PROGRAM: &str = env!("CARGO_BIN_EXE_coy-port");

fn start(program: &Path, port: u16, expected: u8) -> Child {
    let mut child = Command::new(program)
        .arg("listen")
        .arg(port.to_string())
        .arg(std::process::id().to_string())
        .arg("127.0.0.1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start coy-port");
    let mut hello = [0; 7];
    child.stdout.as_mut().expect("stdout pipe").read_exact(&mut hello).expect("listener greeting");
    assert_eq!(&hello[..4], b"CPT1");
    assert_eq!(hello[4..], [expected, 0, 0]);
    child
}

fn finish(mut child: Child) {
    drop(child.stdin.take());
    let until = Instant::now() + Duration::from_secs(5);
    while child.try_wait().expect("watch coy-port").is_none() {
        assert!(Instant::now() < until, "stdin ended but the program did not");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn free() -> u16 {
    TcpListener::bind("127.0.0.1:0").expect("loopback listener").local_addr().expect("ephemeral address").port()
}

#[test]
fn the_cores_descriptor_survives_the_program() {
    let port = free();
    let mut child = start(Path::new(PROGRAM), port, b'L');
    let client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut frame = [0; 7];
    let output = child.stdout.as_mut().unwrap();
    output.read_exact(&mut frame).unwrap();
    assert_eq!(frame[0], b'S');
    assert_eq!(usize::from(u16::from_le_bytes([frame[1], frame[2]])), 4 + size_of::<WSAPROTOCOL_INFOW>());
    let mut bytes = [0; size_of::<WSAPROTOCOL_INFOW>()];
    output.read_exact(&mut bytes).unwrap();
    // SAFETY: one complete protocol record from the listener for this process. The connecting stream initialized Winsock.
    let info = unsafe { bytes.as_ptr().cast::<WSAPROTOCOL_INFOW>().read_unaligned() };
    let from = FROM_PROTOCOL_INFO;
    // SAFETY: consume that record just once with the same flags as the listener.
    let raw = unsafe { WSASocketW(from, from, from, &info, 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT) };
    child.stdin.as_mut().unwrap().write_all(&frame[3..]).unwrap();
    assert_ne!(raw, INVALID_SOCKET);
    // SAFETY: the new descriptor has no other owner.
    let server = unsafe { TcpStream::from_raw_socket(raw as _) };
    assert_eq!(server.peer_addr().unwrap(), client.local_addr().unwrap());
    finish(child);
    server.set_nonblocking(false).unwrap();
    for (mut a, mut b) in [(&client, &server), (&server, &client)] {
        b.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut byte = [0];
        a.write_all(b"x").unwrap();
        b.read_exact(&mut byte).unwrap();
        assert_eq!(&byte, b"x");
    }
}

#[test]
fn a_taken_port_reports_t_and_exits() {
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut child = start(Path::new(PROGRAM), other.local_addr().unwrap().port(), b'T');
    assert_eq!(child.wait().unwrap().code(), Some(2));
}

#[test]
fn a_running_listener_can_move_aside() {
    let folder = std::env::temp_dir().join(format!("coy-port-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let program = folder.join("coy-port.exe");
    std::fs::copy(PROGRAM, &program).unwrap();
    let port = free();
    let old = start(&program, port, b'L');
    std::fs::rename(&program, folder.join("coy-port.exe.old")).unwrap();
    std::fs::copy(PROGRAM, &program).unwrap();
    finish(old);
    finish(start(&program, port, b'L'));
    std::fs::remove_dir_all(folder).unwrap();
}
