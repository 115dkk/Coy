use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::Duration;

const PAGE: &str = include_str!("fixture.html");
const SCRIPT: &str = include_str!("fixture.js");

pub struct Server {
    pub origin: String,
    pub reports: Receiver<String>,
    stop: mpsc::Sender<()>,
}

impl Server {
    pub fn start() -> io::Result<Self> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        let origin = format!("http://{}", listener.local_addr()?);
        listener.set_nonblocking(true)?;
        let (tx, reports) = mpsc::sync_channel(1024);
        let (stop, done) = mpsc::channel();
        thread::Builder::new().name("fixture".into()).spawn(move || {
            while done.try_recv().is_err() {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = serve(stream, &tx);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(2)),
                    Err(_) => break,
                }
            }
        })?;
        Ok(Self { origin, reports, stop })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

fn serve(mut stream: TcpStream, reports: &SyncSender<String>) -> io::Result<()> {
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
    let (status, mime, body) = match (words.next(), words.next().and_then(|s| s.split('?').next())) {
        (Some("GET"), Some("/")) => ("200 OK", "text/html", PAGE),
        (Some("GET"), Some("/fixture.js")) => ("200 OK", "text/javascript", SCRIPT),
        (Some("POST"), Some("/report")) if matches!(length, Some(1..=1024)) => {
            let mut data = vec![0; length.unwrap_or_default()];
            reader.read_exact(&mut data)?;
            if let Ok(message) = String::from_utf8(data) {
                let _ = reports.try_send(message);
            }
            ("204 No Content", "text/plain", "")
        }
        _ => {
            // A connection that is closed over something unread is cut, and on Windows the answer is lost with it.
            io::copy(&mut reader.by_ref().take(length.unwrap_or_default() as u64), &mut io::sink())?;
            ("404 Not Found", "text/plain", "")
        }
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: {mime}; charset=utf-8\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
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
