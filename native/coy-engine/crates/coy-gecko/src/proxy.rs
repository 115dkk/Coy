//! The network at the other end of Gecko's only port. A name is looked up once: the very addresses judged here go to `connect`.
use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use coy_engine_host::Why;
use coy_engine_host::self_test::reach::{Part, STREET};
use coy_page_link::{Side, side};
use url::{Position, Url};

const WAIT: Duration = Duration::from_secs(10);
const HEADER: usize = 64 * 1024;

#[derive(Default)]
pub struct Proxy {
    // Only the guest has a street and a house, and a run for comparison with the rule switched off.
    guest: Option<Part>,
    pub documents: Option<std::sync::Arc<crate::layout::Documents>>,
    refused: Mutex<VecDeque<(String, Why)>>,
}

fn host(url: &Url) -> &str {
    url.host_str().unwrap_or_default().trim_matches(['[', ']'])
}

fn authority(url: &Url) -> String {
    format!("{}:{}", url.host_str().unwrap_or_default(), url.port_or_known_default().unwrap_or_default())
}

fn addresses(url: &Url, guest: Option<Part>, resolve: impl FnOnce(&str, u16) -> io::Result<Vec<SocketAddr>>) -> Result<Vec<SocketAddr>, Why> {
    let port = url.port_or_known_default().ok_or(Why::Name)?;
    let found = match (guest, host(url)) {
        (Some(_), "self-test.example.com") => vec![(STREET, port).into()],
        (Some(_), "house.example.com") => vec![(Ipv4Addr::LOCALHOST, port).into()],
        (_, name) => resolve(name, port).map_err(|_| Why::Name)?,
    };
    if found.is_empty() {
        return Err(Why::Name);
    }
    let allowed = |address: &SocketAddr| match guest {
        Some(Part::Here | Part::Open) => address.ip().is_loopback(),
        Some(Part::Web) if address.ip() == STREET => true,
        _ => coy_engine_reach::lets_through(address.ip()),
    };
    let good: Vec<_> = found.into_iter().filter(allowed).collect();
    if good.is_empty() { Err(Why::Home) } else { Ok(good) }
}

fn except(url: &Url, list: &str) -> bool {
    let name = host(url).trim_end_matches('.');
    list.split(',').map(str::trim).filter(|entry| !entry.is_empty()).any(|entry| {
        let entry = entry.to_ascii_lowercase();
        let domain = entry.trim_start_matches("*.").trim_start_matches('.');
        if let Some((net, bits)) = entry.split_once('/')
            && let (Ok(ip), Ok(net), Ok(bits)) = (name.parse::<IpAddr>(), net.parse::<IpAddr>(), bits.parse::<u32>())
        {
            return match (ip, net) {
                (IpAddr::V4(a), IpAddr::V4(b)) => (u32::from(a) ^ u32::from(b)).leading_zeros() >= bits,
                (IpAddr::V6(a), IpAddr::V6(b)) => (u128::from(a) ^ u128::from(b)).leading_zeros() >= bits,
                _ => false,
            };
        }
        entry == "*" || entry == authority(url) || name == domain || name.strip_suffix(domain).is_some_and(|prefix| prefix.ends_with('.'))
    })
}

fn upstream(url: &Url) -> Result<Option<Url>, Why> {
    let variable = |name: &str| std::env::var(name).or_else(|_| std::env::var(name.to_lowercase())).unwrap_or_default();
    let value = variable(if url.scheme() == "https" { "HTTPS_PROXY" } else { "HTTP_PROXY" });
    if value.is_empty() || except(url, &variable("NO_PROXY")) {
        return Ok(None);
    }
    let proxy = Url::parse(&value).map_err(|_| Why::NoWay)?;
    if proxy.scheme() != "http" || !proxy.username().is_empty() || proxy.password().is_some() {
        return Err(Why::NoWay);
    }
    Ok(Some(proxy))
}

fn resolve(name: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    (name, port).to_socket_addrs().map(Iterator::collect)
}

fn connect(url: &Url, guest: Option<Part>) -> Result<(TcpStream, bool), Why> {
    let until = Instant::now() + WAIT;
    if guest.is_none() && side(url) != Side::Web {
        return Err(Why::Home);
    }
    let proxy = if guest.is_some() { None } else { upstream(url)? };
    let targets = if let Some(proxy) = &proxy {
        resolve(host(proxy), proxy.port_or_known_default().ok_or(Why::NoWay)?).map_err(|_| Why::Name)?
    } else {
        addresses(url, guest, resolve)?
    };
    dial(&targets, || until.saturating_duration_since(Instant::now()), TcpStream::connect_timeout).map(|stream| (stream, proxy.is_some()))
}

/// Try both families soon. Share what remains of the same deadline on a second pass, in case a first packet was lost.
fn dial<T>(targets: &[SocketAddr], left: impl Fn() -> Duration, mut attempt: impl FnMut(&SocketAddr, Duration) -> io::Result<T>) -> Result<T, Why> {
    let mut failure = Why::NoWay;
    for quick in [true, false] {
        for (index, target) in targets.iter().enumerate() {
            let remaining = left();
            let wait = if quick { remaining.min(Duration::from_secs(1)) } else { remaining / u32::try_from(targets.len() - index).unwrap_or(u32::MAX) };
            if wait.is_zero() {
                return Err(Why::Silent);
            }
            match attempt(target, wait) {
                Ok(stream) => return Ok(stream),
                Err(error) => {
                    failure = match error.kind() {
                        io::ErrorKind::TimedOut => Why::Silent,
                        io::ErrorKind::ConnectionRefused => Why::Refused,
                        _ => Why::NoWay,
                    };
                }
            }
        }
    }
    Err(failure)
}

fn request(method: &str, target: &str) -> Option<Url> {
    if method == "CONNECT" {
        if target.contains(['/', '\\', '@', '?', '#']) || target.rsplit_once(':')?.1.parse::<u16>().ok()? == 0 {
            return None;
        }
        return Url::parse(&format!("https://{target}/")).ok();
    }
    let url = Url::parse(target).ok()?;
    (url.scheme() == "http" && url.fragment().is_none() && !target.contains('\\')).then_some(url)
}

impl Proxy {
    pub fn new(guest: Option<Part>) -> Self {
        Self { guest, ..Self::default() }
    }

    pub fn layout(documents: std::sync::Arc<crate::layout::Documents>) -> Self {
        Self { documents: Some(documents), ..Self::default() }
    }

    pub fn reason(&self, url: &Url) -> Option<Why> {
        let mut past = self.refused.lock().ok()?;
        let key = authority(url);
        let index = past.iter().position(|(name, _)| *name == key)?;
        past.remove(index).map(|(_, why)| why)
    }

    pub fn serve(&self, mut client: BufReader<TcpStream>, mut head: Vec<u8>) -> io::Result<()> {
        if let Some(documents) = &self.documents {
            return documents.serve(client, head);
        }
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() >= HEADER || client.by_ref().take((HEADER - head.len()) as u64).read_until(b'\n', &mut head)? == 0 {
                return Ok(());
            }
        }
        let mut headers = [httparse::EMPTY_HEADER; 256];
        let mut parsed = httparse::Request::new(&mut headers);
        if !matches!(parsed.parse(&head), Ok(httparse::Status::Complete(n)) if n == head.len()) || parsed.version != Some(1) {
            return Ok(());
        }
        let method = parsed.method.unwrap_or_default();
        let Some(url) = request(method, parsed.path.unwrap_or_default()) else {
            return client.get_mut().write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
        };
        let address = authority(&url);
        let shows = self.guest.map_or(coy_page_link::Shows::Web, Part::shows);
        // The guest that everything is open to stays on its page all the same, as a tab does. Otherwise it would go by whether the host's stop
        // is quicker than the page. What a page fetches has another destination, and so has a frame.
        let page = parsed.headers.iter().any(|header| header.name.eq_ignore_ascii_case("sec-fetch-dest") && header.value == b"document");
        let stays = self.guest == Some(Part::Open) && page && !shows.takes(&url);
        let (mut remote, via) = match if stays { Err(Why::Home) } else { connect(&url, self.guest) } {
            Ok(connected) => connected,
            Err(why) => {
                if let Ok(mut past) = self.refused.lock() {
                    past.retain(|(name, _)| *name != address);
                    past.push_front((address, why));
                    past.truncate(64);
                }
                let reason = serde_json::to_string(&why)?;
                let word = reason.trim_matches('"');
                // A redirect can finish before the host's stop reaches Gecko. Keep the previous document when the address belongs elsewhere.
                let elsewhere = if shows.takes(&url) { "" } else { "Coy-Elsewhere: 1\r\n" };
                // Gecko does not expose the headers of a failed CONNECT to response observers.
                let status = if method == "CONNECT" && !shows.takes(&url) { "421 Misdirected Request" } else { "403 Forbidden" };
                write!(client.get_mut(), "HTTP/1.1 {status}\r\nCoy-Why: {word}\r\n{elsewhere}")?;
                return client.get_mut().write_all(b"Connection: close\r\nContent-Length: 0\r\n\r\n");
            }
        };
        self.reason(&url);
        let tunnel = method == "CONNECT";
        let idle = configure(client.get_ref(), &remote, tunnel)?;
        let mut upload = Upload::Tunnel;
        if tunnel {
            if via {
                write!(remote, "CONNECT {address} HTTP/1.1\r\nHost: {address}\r\n\r\n")?;
            } else {
                client.get_mut().write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
            }
        } else {
            let mut length = None;
            let path = if via { url.as_str() } else { &url[Position::BeforePath..] };
            let mut out =
                format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n", &url[Position::BeforeHost..Position::AfterPort]).into_bytes();
            for header in parsed.headers {
                match header.name.to_ascii_lowercase().as_str() {
                    "host" | "connection" | "proxy-connection" | "proxy-authorization" | "keep-alive" => continue,
                    "transfer-encoding" if length.is_none() && header.value.eq_ignore_ascii_case(b"chunked") => length = Some(Upload::Chunks),
                    "transfer-encoding" => return Err(io::ErrorKind::InvalidData.into()),
                    "content-length" => {
                        if length.is_some() {
                            return Err(io::ErrorKind::InvalidData.into());
                        }
                        let digits = std::str::from_utf8(header.value).map_err(|_| io::ErrorKind::InvalidData)?;
                        if !digits.bytes().all(|b| b.is_ascii_digit()) {
                            return Err(io::ErrorKind::InvalidData.into());
                        }
                        length = Some(Upload::Bytes(digits.parse().map_err(|_| io::ErrorKind::InvalidData)?));
                    }
                    _ => {}
                }
                write!(out, "{}: ", header.name)?;
                out.extend_from_slice(header.value);
                out.extend_from_slice(b"\r\n");
            }
            out.extend_from_slice(b"\r\n");
            remote.write_all(&out)?;
            upload = length.unwrap_or(Upload::Bytes(0));
        }
        relay(client, remote, upload, &Progress::new(idle, Duration::from_secs(60)))
    }
}

fn configure(client: &TcpStream, remote: &TcpStream, tunnel: bool) -> io::Result<Duration> {
    let idle = Duration::from_secs(if tunnel { 3600 } else { 300 });
    for stream in [client, remote] {
        stream.set_read_timeout(Some(idle))?;
        stream.set_write_timeout(Some(idle))?;
        if tunnel {
            keep_alive(stream)?;
        }
    }
    Ok(idle)
}

// The usual two hours before the first probe would be longer than the tunnel lasts.
#[cfg(target_os = "linux")]
fn keep_alive(stream: &TcpStream) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    for (level, option, value) in [(libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1i32), (libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, 60)] {
        // SAFETY: the stream owns the socket and both options take an integer, borrowed for this call.
        if unsafe { libc::setsockopt(stream.as_raw_fd(), level, option, (&raw const value).cast(), size_of_val(&value) as _) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(windows)]
fn keep_alive(stream: &TcpStream) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{IPPROTO_TCP, SO_KEEPALIVE, SOL_SOCKET, TCP_KEEPIDLE, WSAGetLastError, setsockopt};

    for (level, option, value) in [(SOL_SOCKET, SO_KEEPALIVE, 1u32), (IPPROTO_TCP, TCP_KEEPIDLE, 60)] {
        // SAFETY: the stream owns the socket and both options take a DWORD, borrowed for this call.
        unsafe {
            if setsockopt(stream.as_raw_socket() as _, level, option, (&raw const value).cast(), size_of_val(&value) as _) != 0 {
                return Err(io::Error::from_raw_os_error(WSAGetLastError()));
            }
        }
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn keep_alive(_: &TcpStream) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

enum Upload {
    Tunnel,
    Bytes(u64),
    Chunks,
}

/// The upstream proxy must see one request only. Send fresh chunk boundaries and no extensions or trailers.
fn chunks(input: &mut impl BufRead, out: &mut impl Write) -> io::Result<()> {
    let bad = io::ErrorKind::InvalidData;
    let mut line = String::new();
    loop {
        line.clear();
        input.by_ref().take(8192).read_line(&mut line)?;
        let digits = line.strip_suffix("\r\n").ok_or(bad)?.split(';').next().ok_or(bad)?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad.into());
        }
        let n = u64::from_str_radix(digits, 16).map_err(|_| bad)?;
        write!(out, "{n:x}\r\n")?;
        if io::copy(&mut input.by_ref().take(n), out)? != n {
            return Err(bad.into());
        }
        let mut end = [0; 2];
        input.read_exact(&mut end)?;
        if end != *b"\r\n" {
            return Err(bad.into());
        }
        out.write_all(&end)?;
        if n == 0 {
            return Ok(());
        }
    }
}

/// A download can keep the connection busy without the client sending another byte, and conversely for an upload.
struct Progress {
    times: Mutex<Times>,
    idle: Duration,
    grace: Duration,
}

struct Times {
    last: Instant,
    fin: Option<Instant>,
    #[cfg(test)]
    bytes: usize,
}

impl Progress {
    fn new(idle: Duration, grace: Duration) -> Self {
        Self {
            times: Mutex::new(Times {
                last: Instant::now(),
                fin: None,
                #[cfg(test)]
                bytes: 0,
            }),
            idle,
            grace,
        }
    }

    fn left(&self) -> io::Result<Duration> {
        let times = self.times.lock().map_err(|_| io::ErrorKind::Other)?;
        let idle = self.idle.saturating_sub(times.last.elapsed());
        // A FIN can arrive while the other thread is already waiting. Never sleep through its entire grace period.
        let grace = times.fin.map_or(self.grace, |at| self.grace.saturating_sub(at.elapsed()));
        let left = idle.min(grace);
        if left.is_zero() { Err(io::ErrorKind::TimedOut.into()) } else { Ok(left) }
    }

    fn transfer(&self, mut attempt: impl FnMut() -> io::Result<usize>, mut wait: impl FnMut(Duration) -> io::Result<()>) -> io::Result<usize> {
        loop {
            let left = self.left()?;
            match attempt() {
                Ok(0) => return Ok(0),
                Ok(n) => {
                    let mut times = self.times.lock().map_err(|_| io::ErrorKind::Other)?;
                    times.last = Instant::now();
                    #[cfg(test)]
                    {
                        times.bytes += n;
                    }
                    return Ok(n);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => wait(left)?,
                Err(error) => return Err(error),
            }
        }
    }
}

// Winsock considers a socket indeterminate after an I/O timeout. Time out the wait, never the transfer.
fn wait(stream: &TcpStream, read: bool, left: Duration) -> io::Result<()> {
    let ms = left.as_millis().clamp(1, i32::MAX as u128) as i32;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawSocket;
        use windows_sys::Win32::Networking::WinSock::{POLLRDNORM, POLLWRNORM, WSAGetLastError, WSAPOLLFD, WSAPoll};
        let mut fd = WSAPOLLFD { fd: stream.as_raw_socket() as _, events: if read { POLLRDNORM } else { POLLWRNORM }, revents: 0 };
        // SAFETY: fd is one writable entry and stream owns its socket throughout the wait.
        unsafe {
            if WSAPoll(&raw mut fd, 1, ms) < 0 {
                return Err(io::Error::from_raw_os_error(WSAGetLastError()));
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let mut fd = libc::pollfd { fd: stream.as_raw_fd(), events: if read { libc::POLLIN } else { libc::POLLOUT }, revents: 0 };
        // SAFETY: fd is one writable entry and stream owns its descriptor throughout the wait.
        if unsafe { libc::poll(&raw mut fd, 1, ms) } < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

struct Flow<'a>(&'a Progress, &'a TcpStream);

impl Read for Flow<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let stream = self.1;
        self.0.transfer(|| self.1.read(bytes), |left| wait(stream, true, left))
    }
}

impl Write for Flow<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let stream = self.1;
        self.0.transfer(|| self.1.write(bytes), |left| wait(stream, false, left))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.1.flush()
    }
}

impl Upload {
    fn send(self, mut input: impl Read, remote: &TcpStream, progress: &Progress) -> io::Result<()> {
        let mut out = Flow(progress, remote);
        match self {
            Self::Tunnel => {
                io::copy(&mut input, &mut out)?;
                progress.times.lock().map_err(|_| io::ErrorKind::Other)?.fin = Some(Instant::now());
                remote.shutdown(Shutdown::Write)
            }
            // The length or the last chunk ends a request. A FIN here would tell some servers the client has gone away.
            Self::Bytes(n) => {
                if io::copy(&mut input.take(n), &mut out)? != n {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                Ok(())
            }
            Self::Chunks => chunks(&mut BufReader::new(input), &mut out),
        }
    }
}

/// Keep the bytes that arrived with the headers. A server may answer before the upload is done.
fn relay(client: BufReader<TcpStream>, remote: TcpStream, upload: Upload, progress: &Progress) -> io::Result<()> {
    client.get_ref().set_nonblocking(true)?;
    remote.set_nonblocking(true)?;
    let to_client = client.get_ref();
    std::thread::scope(|scope| {
        if !matches!(upload, Upload::Bytes(0)) {
            std::thread::Builder::new().spawn_scoped(scope, || {
                let input = client.buffer().chain(Flow(progress, to_client));
                if upload.send(input, &remote, progress).is_err() {
                    let _ = remote.shutdown(Shutdown::Both);
                }
            })?;
        }
        let result = io::copy(&mut Flow(progress, &remote), &mut Flow(progress, to_client));
        let _ = to_client.shutdown(Shutdown::Both);
        let _ = remote.shutdown(Shutdown::Both);
        result.map(drop)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_tunnel_bound_elsewhere_gets_misdirected() {
        for (request, status) in [("CONNECT 192.168.0.1:443", 421), ("GET http://192.168.0.1/", 403)] {
            let (socket, mut client) = pair();
            let head = format!("{request} HTTP/1.1\r\n\r\n");
            Proxy::default().serve(BufReader::new(socket), head.into_bytes()).unwrap();
            let mut response = String::new();
            client.read_to_string(&mut response).unwrap();
            assert!(response.starts_with(&format!("HTTP/1.1 {status} ")), "{response}");
            assert!(response.contains("Coy-Elsewhere: 1\r\n"));
        }
    }

    #[test]
    fn the_guest_that_all_is_open_to_fetches_from_the_house_and_stays_on_its_page() {
        let house = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        house.set_nonblocking(true).unwrap();
        for (destination, comes) in [("image", true), ("iframe", true), ("document", false)] {
            let (socket, mut client) = pair();
            let head = format!("GET http://{}/ HTTP/1.1\r\nSec-Fetch-Dest: {destination}\r\n\r\n", house.local_addr().unwrap());
            std::thread::scope(|scope| {
                scope.spawn(|| Proxy::new(Some(Part::Open)).serve(BufReader::new(socket), head.into_bytes()));
                let mut answer = String::new();
                if comes {
                    let until = Instant::now() + Duration::from_secs(5);
                    while house.accept().is_err() {
                        assert!(Instant::now() < until, "{destination}: nobody came");
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    client.shutdown(Shutdown::Both).unwrap();
                } else {
                    client.read_to_string(&mut answer).unwrap();
                    assert!(answer.starts_with("HTTP/1.1 403 ") && answer.contains("Coy-Elsewhere: 1\r\n"), "{answer}");
                    assert!(house.accept().is_err(), "somebody came");
                }
            });
        }
    }

    #[test]
    fn every_answer_is_judged_before_a_connection_is_made() {
        let url = Url::parse("https://host.example.com/").unwrap();
        let local = "127.0.0.1:443".parse().unwrap();
        let global = "[2606:4700:4700::1111]:443".parse().unwrap();
        assert_eq!(addresses(&url, None, |_, _| Ok(vec![local])), Err(Why::Home));
        assert_eq!(addresses(&url, None, |_, _| Ok(vec![local, global, local])), Ok(vec![global]));
        assert_eq!(addresses(&url, None, |_, _| Ok(vec![])), Err(Why::Name));
    }

    #[test]
    fn a_lost_first_packet_gets_another_turn_with_the_time_left() {
        use std::cell::Cell;
        let targets = ["192.0.2.1:443".parse().unwrap(), "[2001:db8::1]:443".parse().unwrap()];
        let left = Cell::new(WAIT);
        let mut attempts = Vec::new();
        let result = dial(
            &targets,
            || left.get(),
            |target, wait| {
                attempts.push((*target, wait.as_secs()));
                if attempts.len() == 3 {
                    return Ok(*target);
                }
                left.set(left.get().checked_sub(wait).unwrap());
                Err(io::ErrorKind::TimedOut.into())
            },
        );
        assert_eq!(result, Ok(targets[0]));
        assert_eq!(attempts, [(targets[0], 1), (targets[1], 1), (targets[0], 4)]);

        let mut count = 0;
        let result = dial(
            &targets,
            || left.get(),
            |_, _| {
                count += 1;
                left.set(Duration::ZERO);
                Err::<(), _>(io::ErrorKind::TimedOut.into())
            },
        );
        assert_eq!(result, Err(Why::Silent));
        assert_eq!(count, 1);
    }

    fn pair() -> (TcpStream, TcpStream) {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let peer = TcpStream::connect_timeout(&listener.local_addr().unwrap(), WAIT).unwrap();
        let (socket, _) = listener.accept().unwrap();
        for stream in [&peer, &socket] {
            stream.set_read_timeout(Some(WAIT)).unwrap();
            stream.set_write_timeout(Some(WAIT)).unwrap();
        }
        (socket, peer)
    }

    #[test]
    fn both_ends_wait_as_long_to_write_as_to_read() {
        let (client, remote) = pair();
        for (tunnel, seconds) in [(false, 300), (true, 3600)] {
            let idle = Duration::from_secs(seconds);
            assert_eq!(configure(&client, &remote, tunnel).unwrap(), idle);
            for stream in [&client, &remote] {
                assert_eq!(stream.read_timeout().unwrap(), Some(idle));
                assert_eq!(stream.write_timeout().unwrap(), Some(idle));
                #[cfg(target_os = "linux")]
                {
                    use std::os::fd::AsRawFd;
                    let mut on = 0i32;
                    let mut len = size_of_val(&on) as libc::socklen_t;
                    // SAFETY: the socket is live, and len describes the space for the integer option.
                    let result = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_KEEPALIVE, (&raw mut on).cast(), &raw mut len) };
                    assert_eq!(result, 0);
                    assert_eq!(on != 0, tunnel);
                }
            }
        }
    }

    #[test]
    fn a_pause_after_a_short_write_does_not_repeat_the_bytes() {
        #[derive(Default)]
        struct Pausing {
            calls: usize,
            bytes: Vec<u8>,
        }
        impl Write for Pausing {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.calls += 1;
                if self.calls == 2 {
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                self.bytes.push(bytes[0]);
                Ok(1)
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let progress = Progress::new(WAIT, WAIT);
        let mut writer = Pausing::default();
        let mut bytes = &b"abc"[..];
        while !bytes.is_empty() {
            let n = progress.transfer(|| writer.write(bytes), |_| Ok(())).unwrap();
            bytes = &bytes[n..];
        }
        assert_eq!(writer.bytes, b"abc");
    }

    #[test]
    fn a_wait_rechecks_the_shared_deadline_before_retrying() {
        let progress = Progress::new(WAIT, WAIT);
        let mut ready = false;
        let result = progress.transfer(
            || {
                if ready {
                    return Ok(1);
                }
                ready = true;
                Err(io::ErrorKind::WouldBlock.into())
            },
            |_| {
                progress.times.lock().unwrap().last = Instant::now() - WAIT;
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn a_socket_timeout_is_final_even_when_the_other_direction_is_busy() {
        let progress = Progress::new(WAIT, WAIT);
        let result = progress.transfer(|| Err(io::ErrorKind::TimedOut.into()), |_| panic!("retried a socket timeout"));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn only_a_tunnel_sends_a_fin_after_the_upload() {
        let progress = Progress::new(WAIT, WAIT);
        for (upload, body) in [(Upload::Bytes(3), &b"abc"[..]), (Upload::Chunks, &b"3\r\nabc\r\n0\r\n\r\n"[..]), (Upload::Tunnel, &b"abc"[..])] {
            let (remote, mut server) = pair();
            let tunnel = matches!(upload, Upload::Tunnel);
            upload.send(body, &remote, &progress).unwrap();
            let mut received = vec![0; body.len()];
            server.read_exact(&mut received).unwrap();
            assert_eq!(received, body);
            if tunnel {
                assert_eq!(server.read(&mut [0]).unwrap(), 0);
            } else {
                // A write on the same socket proves that the proxy has not sent FIN, without waiting to see whether one arrives.
                (&remote).write_all(b"!").unwrap();
                server.read_exact(&mut [0]).unwrap();
            }
        }
    }

    #[test]
    fn relay_counts_the_read_and_write_of_each_byte_in_both_directions() {
        let (socket, mut client) = pair();
        let (remote, mut server) = pair();
        let progress = Progress::new(WAIT, WAIT);
        std::thread::scope(|scope| {
            let handle = scope.spawn(|| relay(BufReader::new(socket), remote, Upload::Tunnel, &progress));
            client.write_all(b"up").unwrap();
            server.read_exact(&mut [0; 2]).unwrap();
            server.write_all(b"down").unwrap();
            client.read_exact(&mut [0; 4]).unwrap();
            server.shutdown(Shutdown::Write).unwrap();
            handle.join().unwrap().unwrap();
        });
        assert_eq!(progress.times.lock().unwrap().bytes, 12);
    }

    #[test]
    fn a_server_that_ignores_fin_cannot_keep_a_tunnel() {
        let (socket, client) = pair();
        let (remote, mut server) = pair();
        client.shutdown(Shutdown::Write).unwrap();
        std::thread::scope(|scope| {
            let handle = scope.spawn(move || relay(BufReader::new(socket), remote, Upload::Tunnel, &Progress::new(WAIT, Duration::from_millis(100))));
            assert_eq!(server.read(&mut [0]).unwrap(), 0);
            // Keep the server open. A short grace period stands in for the minute in production.
            let mut reply = Vec::new();
            (&client).read_to_end(&mut reply).unwrap();
            assert_eq!(handle.join().unwrap().unwrap_err().kind(), io::ErrorKind::TimedOut);
        });
    }

    #[test]
    fn the_tunnel_keeps_the_bytes_read_ahead_and_the_reply_after_a_fin() {
        let (socket, mut client) = pair();
        let (remote, mut server) = pair();
        let mut reader = BufReader::new(socket);
        client.write_all(b"a").unwrap();
        assert_eq!(reader.fill_buf().unwrap(), b"a");
        client.write_all(b"bc").unwrap();
        client.shutdown(Shutdown::Write).unwrap();
        std::thread::scope(|scope| {
            let handle = scope.spawn(move || relay(reader, remote, Upload::Tunnel, &Progress::new(WAIT, WAIT)));
            let mut received = Vec::new();
            server.read_to_end(&mut received).unwrap();
            assert_eq!(received, b"abc");
            server.write_all(b"reply").unwrap();
            server.shutdown(Shutdown::Write).unwrap();
            let mut reply = Vec::new();
            client.read_to_end(&mut reply).unwrap();
            assert_eq!(reply, b"reply");
            handle.join().unwrap().unwrap();
        });
    }

    #[test]
    fn a_chunked_upload_ends_before_the_next_request() {
        let mut input = &b"2;part=1\r\nab\r\n1\r\nc\r\n0\r\n\r\nGET / HTTP/1.1\r\n"[..];
        let mut out = Vec::new();
        chunks(&mut input, &mut out).unwrap();
        assert_eq!(out, b"2\r\nab\r\n1\r\nc\r\n0\r\n\r\n");
        assert_eq!(input, b"GET / HTTP/1.1\r\n");
        for bad in ["1\r\nx", "zzz\r\n", "0\r\nGET / HTTP/1.1\r\n"] {
            assert!(chunks(&mut bad.as_bytes(), &mut Vec::new()).is_err());
        }
    }

    #[test]
    fn only_an_authority_opens_a_tunnel_and_exceptions_end_on_a_label() {
        for bad in ["host", "host:0", "host:300000", "one@host:80", "host/path:80"] {
            assert!(request("CONNECT", bad).is_none());
        }
        let url = request("CONNECT", "a.example.com:443").unwrap();
        assert!(except(&url, "test, .example.com"));
        assert!(!except(&url, "ample.com"));
        let six = request("CONNECT", "[::1]:443").unwrap();
        assert_eq!(host(&six), "::1");
        assert!(except(&six, "::1/128"));
        assert_eq!(connect(&six, None).unwrap_err(), Why::Home);
    }
}
