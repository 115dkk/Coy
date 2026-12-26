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
    pub guest: Option<Part>,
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
    let mut failure = Why::NoWay;
    let mut targets = targets.into_iter();
    while let Some(target) = targets.next() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Why::Silent);
        }
        // Leave the next address a turn too, in particular on a network that has only one of the two families.
        let wait = if targets.len() == 0 { left } else { left.min(Duration::from_secs(1)) };
        match TcpStream::connect_timeout(&target, wait) {
            Ok(stream) => return Ok((stream, proxy.is_some())),
            Err(error) => {
                failure = match error.kind() {
                    io::ErrorKind::TimedOut => Why::Silent,
                    io::ErrorKind::ConnectionRefused => Why::Refused,
                    _ => Why::NoWay,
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

    pub fn reason(&self, url: &Url) -> Option<Why> {
        let mut past = self.refused.lock().ok()?;
        let key = authority(url);
        let index = past.iter().position(|(name, _)| *name == key)?;
        past.remove(index).map(|(_, why)| why)
    }

    pub fn serve(&self, mut client: BufReader<TcpStream>, mut head: Vec<u8>) -> io::Result<()> {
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
        let (mut remote, via) = match connect(&url, self.guest) {
            Ok(connected) => connected,
            Err(why) => {
                if let Ok(mut past) = self.refused.lock() {
                    past.retain(|(name, _)| *name != address);
                    past.push_front((address, why));
                    past.truncate(64);
                }
                let reason = serde_json::to_string(&why)?;
                let word = reason.trim_matches('"');
                return write!(client.get_mut(), "HTTP/1.1 403 Forbidden\r\nCoy-Why: {word}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
            }
        };
        self.reason(&url);
        for stream in [client.get_ref(), &remote] {
            stream.set_read_timeout(Some(Duration::from_secs(300)))?;
            stream.set_write_timeout(Some(WAIT))?;
        }
        let mut length = None;
        if method == "CONNECT" {
            if via {
                write!(remote, "CONNECT {address} HTTP/1.1\r\nHost: {address}\r\n\r\n")?;
            } else {
                client.get_mut().write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
            }
        } else {
            let path = if via { url.as_str() } else { &url[Position::BeforePath..] };
            let mut out =
                format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n", &url[Position::BeforeHost..Position::AfterPort]).into_bytes();
            for header in parsed.headers {
                match header.name.to_ascii_lowercase().as_str() {
                    "host" | "connection" | "proxy-connection" | "proxy-authorization" | "keep-alive" => continue,
                    "transfer-encoding" => return Err(io::ErrorKind::InvalidData.into()),
                    "content-length" => {
                        if length.is_some() {
                            return Err(io::ErrorKind::InvalidData.into());
                        }
                        length = Some(std::str::from_utf8(header.value).ok().and_then(|n| n.parse::<u64>().ok()).ok_or(io::ErrorKind::InvalidData)?);
                    }
                    _ => {}
                }
                write!(out, "{}: ", header.name)?;
                out.extend_from_slice(header.value);
                out.extend_from_slice(b"\r\n");
            }
            out.extend_from_slice(b"\r\n");
            remote.write_all(&out)?;
            length = Some(length.unwrap_or(0));
        }
        relay(client, remote, length)
    }
}

/// Keep the bytes that arrived with the headers. A server may answer before the upload is done.
fn relay(client: BufReader<TcpStream>, mut remote: TcpStream, length: Option<u64>) -> io::Result<()> {
    let mut to_client = client.get_ref().try_clone()?;
    let mut to_server = remote.try_clone()?;
    std::thread::scope(|scope| {
        if length != Some(0) {
            std::thread::Builder::new().spawn_scoped(scope, move || {
                let _ = io::copy(&mut client.take(length.unwrap_or(u64::MAX)), &mut to_server);
                let _ = to_server.shutdown(Shutdown::Write);
            })?;
        }
        let result = io::copy(&mut remote, &mut to_client);
        let _ = to_client.shutdown(Shutdown::Both);
        let _ = remote.shutdown(Shutdown::Both);
        result.map(drop)
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_answer_is_judged_before_a_connection_is_made() {
        let url = Url::parse("https://host.example.com/").unwrap();
        let local = "127.0.0.1:443".parse().unwrap();
        let global = "[2606:4700:4700::1111]:443".parse().unwrap();
        assert_eq!(addresses(&url, None, |_, _| Ok(vec![local])), Err(Why::Home));
        assert_eq!(addresses(&url, None, |_, _| Ok(vec![local, global, local])), Ok(vec![global]));
        assert_eq!(addresses(&url, None, |_, _| Ok(vec![])), Err(Why::Name));
    }
}
