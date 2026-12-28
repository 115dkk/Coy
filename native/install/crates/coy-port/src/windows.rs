//! Only the listener lives here. The core alone touches the bytes of a connection.
use crate::protocol::{MAGIC, Message, Request};
use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::os::windows::io::{AsRawSocket, FromRawSocket};
use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Networking::WinSock::*;
use windows_sys::Win32::System::Threading::{ExitProcess, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

fn end(code: u32) -> ! {
    // SAFETY: nothing must wait for another thread, not even for the stdout lock if the pipe is full.
    unsafe { ExitProcess(code) }
}

fn send(message: Message<'_>) {
    if message.write(io::stdout().lock()).is_err() {
        end(1)
    }
}

fn failed(code: i32) -> ! {
    send(Message::Failed(code));
    end(1)
}

pub fn run() -> ! {
    let mut out = io::stdout().lock();
    if out.write_all(MAGIC).and_then(|()| out.flush()).is_err() {
        end(1)
    }
    drop(out);
    let Some(request) = Request::parse(std::env::args().skip(1)) else { failed(WSAEINVAL) };
    // SAFETY: request only the right to wait; the handle stays open until process exit.
    let core = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, request.pid) };
    if core.is_null() {
        failed(io::Error::last_os_error().raw_os_error().unwrap_or(WSAEINVAL))
    }
    // SAFETY: the data buffer is writable for WSAStartup. Winsock stays initialized until process exit.
    let error = unsafe { WSAStartup(0x0202, &mut WSADATA::default()) };
    if error != 0 {
        failed(error)
    }
    let mut listeners = Vec::new();
    let mut missing = WSAEAFNOSUPPORT;
    for address in request.addresses {
        match bind_one(address, request.port) {
            Ok(listener) => listeners.push(listener),
            Err(WSAEADDRINUSE | WSAEACCES) => {
                send(Message::Taken);
                end(2)
            }
            Err(code @ (WSAEAFNOSUPPORT | WSAEADDRNOTAVAIL)) if address.is_ipv6() => missing = code,
            Err(code) => failed(code),
        }
    }
    if listeners.is_empty() {
        failed(missing)
    }
    // Start every worker before promising L, but never let a connection get ahead of the greeting.
    let ready = std::sync::Arc::new(std::sync::Barrier::new(listeners.len() + 1));
    for listener in listeners {
        let ready = ready.clone();
        spawn(move || {
            ready.wait();
            accept_all(listener, request.pid);
        });
    }
    spawn(answers);
    send(Message::Listening);
    ready.wait();
    // SAFETY: this thread owns the process handle for the whole wait.
    unsafe { WaitForSingleObject(core, INFINITE) };
    end(0)
}

fn spawn(work: impl FnOnce() + Send + 'static) {
    if let Err(error) = thread::Builder::new().spawn(work) {
        failed(error.raw_os_error().unwrap_or(WSAENOBUFS));
    }
}

fn check(result: i32) -> Result<(), i32> {
    // SAFETY: read the calling thread's last Winsock error immediately after a failed call.
    if result == SOCKET_ERROR { Err(unsafe { WSAGetLastError() }) } else { Ok(()) }
}

fn bind_one(address: IpAddr, port: u16) -> Result<TcpListener, i32> {
    let family = if address.is_ipv6() { AF_INET6 } else { AF_INET };
    let flags = WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT;
    // SAFETY: Winsock is initialized. The new handle goes into its sole owner before any fallible work.
    let (socket, listener) = unsafe {
        let socket = WSASocketW(family.into(), SOCK_STREAM, IPPROTO_TCP, std::ptr::null(), 0, flags);
        if socket == INVALID_SOCKET {
            return Err(WSAGetLastError());
        }
        (socket, TcpListener::from_raw_socket(socket as _))
    };
    let on = 1i32.to_ne_bytes();
    // SAFETY: the listener owns the socket. Both options take a four-byte integer, and each address has
    // the family and length of the structure passed to bind, with port and IP in network order.
    unsafe {
        if address.is_ipv6() {
            check(setsockopt(socket, IPPROTO_IPV6, IPV6_V6ONLY, on.as_ptr(), 4))?;
        }
        check(setsockopt(socket, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, on.as_ptr(), 4))?;
        match address {
            IpAddr::V4(ip) => {
                let mut addr = SOCKADDR_IN { sin_family: family, sin_port: port.to_be(), ..Default::default() };
                addr.sin_addr.S_un.S_addr = u32::from_ne_bytes(ip.octets());
                check(bind(socket, (&raw const addr).cast(), size_of_val(&addr) as i32))?;
            }
            IpAddr::V6(ip) => {
                let mut addr = SOCKADDR_IN6 { sin6_family: family, sin6_port: port.to_be(), ..Default::default() };
                addr.sin6_addr.u.Byte = ip.octets();
                check(bind(socket, (&raw const addr).cast(), size_of_val(&addr) as i32))?;
            }
        }
        check(listen(socket, 64))?;
    }
    listener.set_nonblocking(true).map_err(|e| e.raw_os_error().unwrap_or(WSAEINVAL))?;
    Ok(listener)
}

// One budget for both families. Poll before taking a place: an idle family must not reserve one.
static PENDING: Mutex<Vec<(u32, TcpStream)>> = Mutex::new(Vec::new());
static ROOM: Condvar = Condvar::new();

fn answers() {
    let mut input = io::stdin().lock();
    let mut bytes = [0; 4];
    while input.read_exact(&mut bytes).is_ok() {
        let seq = u32::from_le_bytes(bytes);
        let mut pending = PENDING.lock().expect("socket list");
        let Some(at) = pending.iter().position(|(number, _)| *number == seq) else { end(1) };
        pending.swap_remove(at);
        ROOM.notify_one();
    }
    end(0)
}

fn hand_over(listener: &TcpListener, pid: u32) -> io::Result<()> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let mut poll = WSAPOLLFD { fd: listener.as_raw_socket() as _, events: POLLRDNORM, revents: 0 };
    // SAFETY: one live listening socket, one writable entry.
    check(unsafe { WSAPoll(&mut poll, 1, -1) }).map_err(io::Error::from_raw_os_error)?;
    let mut pending = ROOM.wait_while(PENDING.lock().expect("socket list"), |list| list.len() >= 64).expect("socket list");
    let (stream, _) = listener.accept()?;
    let raw = stream.as_raw_socket() as SOCKET;
    // SAFETY: the accepted socket is live and only this process owns it.
    if unsafe { SetHandleInformation(raw as _, HANDLE_FLAG_INHERIT, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut info = WSAPROTOCOL_INFOW::default();
    // Microsoft Learn: winsock2/nf-winsock2-wsaduplicatesocketw and winsock2/nf-winsock2-wsasocketw.
    // One use, same flags, shared state. Never shut down the socket: close only our descriptor, after the answer.
    // SAFETY: valid stream and a writable record for the core whose process handle we hold.
    check(unsafe { WSADuplicateSocketW(raw, pid, &mut info) }).map_err(io::Error::from_raw_os_error)?;
    let seq = loop {
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if !pending.iter().any(|(n, _)| *n == number) {
            break number;
        }
    };
    pending.push((seq, stream));
    drop(pending);
    // SAFETY: this C structure consists entirely of packed-together integer fields, initialized above.
    let bytes = unsafe { std::slice::from_raw_parts((&raw const info).cast(), size_of_val(&info)) };
    send(Message::Socket(seq, bytes));
    Ok(())
}

fn accept_all(listener: TcpListener, pid: u32) {
    use io::ErrorKind::{ConnectionAborted, ConnectionReset, Interrupted};
    let short = Duration::from_millis(50);
    let (mut pause, mut aborted) = (short, 0);
    loop {
        match hand_over(&listener, pid) {
            Ok(()) => (pause, aborted) = (short, 0),
            Err(error) if aborted < 64 && matches!(error.kind(), ConnectionAborted | ConnectionReset | Interrupted) => aborted += 1,
            Err(_) => {
                thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_secs(5));
            }
        }
    }
}
