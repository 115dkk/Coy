use std::borrow::Cow;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::Duration;

const PAGE: &str = include_str!("fixture.html");
const SCRIPT: &str = include_str!("fixture.js");

pub struct Server {
    pub origin: String,
    pub port: u16,
    pub reports: Receiver<String>,
    /// How often somebody came, whether they said anything or not.
    pub visits: Arc<AtomicUsize>,
    stop: mpsc::Sender<()>,
}

/// What a server says to somebody who asks for a path.
pub struct Answer {
    pub status: &'static str,
    pub mime: &'static str,
    /// Where a redirect leads.
    pub location: Option<String>,
    pub body: Cow<'static, str>,
}

impl Answer {
    pub fn with(mime: &'static str, body: impl Into<Cow<'static, str>>) -> Self {
        Self { status: "200 OK", mime, location: None, body: body.into() }
    }

    pub fn moved(to: String) -> Self {
        Self { status: "302 Found", location: Some(to), ..Self::with("text/plain", "") }
    }
}

impl Server {
    pub fn start() -> io::Result<Self> {
        Self::at(Ipv4Addr::LOCALHOST.into(), |path| match path {
            "/" => Some(Answer::with("text/html", PAGE)),
            "/fixture.js" => Some(Answer::with("text/javascript", SCRIPT)),
            _ => None,
        })
    }

    /// A server at an address of this computer. It takes the reports of a page as well, whatever it serves.
    pub fn at(address: IpAddr, pages: impl Fn(&str) -> Option<Answer> + Send + 'static) -> io::Result<Self> {
        let listener = TcpListener::bind((address, 0))?;
        let (origin, port) = (format!("http://{}", listener.local_addr()?), listener.local_addr()?.port());
        listener.set_nonblocking(true)?;
        let (tx, reports) = mpsc::sync_channel(1024);
        let (stop, done) = mpsc::channel();
        let visits = Arc::new(AtomicUsize::new(0));
        let count = visits.clone();
        thread::Builder::new().name("fixture".into()).spawn(move || {
            while done.try_recv().is_err() {
                match listener.accept() {
                    Ok((stream, _)) => {
                        count.fetch_add(1, Ordering::Relaxed);
                        let _ = serve(stream, &tx, &pages);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(2)),
                    Err(_) => break,
                }
            }
        })?;
        Ok(Self { origin, port, reports, visits, stop })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

fn serve(mut stream: TcpStream, reports: &SyncSender<String>, pages: &impl Fn(&str) -> Option<Answer>) -> io::Result<()> {
    // On Windows a connection inherits that its listener does not wait: a request that arrives a moment after it would be lost.
    stream.set_nonblocking(false)?;
    let timeout = Some(Duration::from_secs(1));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    let mut reader = BufReader::new(&stream).take(16 * 1024);
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        if line == "\r\n" {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.eq_ignore_ascii_case("Content-Length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let mut words = request.split_ascii_whitespace();
    let (method, path) = (words.next(), words.next().and_then(|s| s.split('?').next()));
    let page = path.filter(|_| method == Some("GET")).and_then(pages);
    let Answer { status, mime, location, body } = match (page, method, path) {
        (Some(page), ..) => page,
        (_, Some("POST"), Some("/report")) if matches!(length, Some(1..=1024)) => {
            let mut data = vec![0; length.unwrap_or_default()];
            reader.read_exact(&mut data)?;
            if let Ok(message) = String::from_utf8(data) {
                let _ = reports.try_send(message);
            }
            Answer { status: "204 No Content", ..Answer::with("text/plain", "") }
        }
        _ => {
            // A connection that is closed over something unread is cut, and on Windows the answer is lost with it.
            io::copy(&mut reader.by_ref().take(length.unwrap_or_default() as u64), &mut io::sink())?;
            Answer { status: "404 Not Found", ..Answer::with("text/plain", "") }
        }
    };
    let location = location.map_or_else(String::new, |to| format!("Location: {to}\r\n"));
    let length = body.len();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nConnection: close\r\nCache-Control: no-store\r\n{location}Content-Type: {mime}; charset=utf-8\r\n\
         Content-Length: {length}\r\n\r\n{body}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loopback_serves_only_fixture_and_preserves_utf8() {
        let server = Server::start().unwrap();
        let request = |line: &str, body: &str| {
            let mut stream = TcpStream::connect(server.origin.trim_start_matches("http://")).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            // Later than the server takes the connection.
            thread::sleep(Duration::from_millis(20));
            write!(stream, "{line} HTTP/1.1\r\ncontent-length: {}\r\n\r\n{body}", body.len()).unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).unwrap();
            reply
        };
        assert!(request("GET /?1", "").ends_with(PAGE));
        assert!(request("GET /fixture.js", "").ends_with(SCRIPT));
        assert!(request("GET /other", "").contains("404"));
        let event = "2 area input 한글";
        assert!(request("POST /report", event).contains("204"));
        assert_eq!(server.reports.recv_timeout(Duration::from_secs(1)).unwrap(), event);
        assert!(request("POST /report", &"x".repeat(1025)).contains("404"));
        assert!(server.reports.try_recv().is_err());
    }
}
