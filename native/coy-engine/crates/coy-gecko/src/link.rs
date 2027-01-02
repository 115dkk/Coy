//! One listener for the scripts and for the requests of pages. Nothing here has a reference to a page on the main thread.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use coy_engine_host::{DialogKind, Edit, EngineError, Missing, Row};
use serde::Deserialize;
use serde_json::Value;
use url::Url;

use crate::proxy::Proxy;

const LIMIT: usize = 1024 * 1024;
const WAIT: Duration = Duration::from_secs(10);
/// What the start of Gecko may take. Windows looks through each new program before it lets it run.
pub const START: Duration = Duration::from_secs(if cfg!(windows) { 45 } else { 20 });
const QUEUED: usize = 16 * LIMIT;
const SAFE: u64 = (1 << 53) - 1;
pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Deserialize)]
pub struct Message {
    #[serde(default)]
    pub page: Option<u64>,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Body {
    Ready { gecko: String },
    Layout { id: u64, error: Option<String> },
    Connected { id: u64, ok: bool },
    Done { id: u64, count: Option<u64> },
    Facts { url: String, title: String, loading: bool, back: bool, forward: bool, icon: Option<String>, missing: Option<Missing> },
    Frame { number: u64, capture: Option<u64>, width: u32, height: u32, x: u32, y: u32, w: u32, h: u32 },
    Cursor { kind: String },
    Caret { x: Option<f32>, y: Option<f32>, width: Option<f32>, height: Option<f32> },
    Extent { x: f32, y: f32, width: f32, height: f32, view_width: f32, view_height: f32, percent: u16 },
    Opens { url: String },
    Leads { url: String },
    Handled { number: u64 },
    Typed { number: u64 },
    Copied { text: String },
    Dialog { id: u64, kind: DialogKind, message: String, value: Option<String> },
    Choice { id: u64, x: f32, y: f32, width: f32, height: f32, multiple: bool, rows: Vec<Row> },
    Files { id: u64, multiple: bool, folder: bool, kinds: Vec<String> },
    Menu { id: u64, x: f32, y: f32, link: Option<String>, picture: Option<String>, writes: bool, edits: Vec<Edit> },
    Gone { id: u64 },
    Failed { why: String },
    Document { loaded: bool, origin: Option<String> },
    Left,
    Origin { origin: Option<String> },
    Told { id: u64, text: Option<String>, error: Option<String> },
    Closed,
}

fn decode(line: &[u8], issued: u64) -> io::Result<Option<Message>> {
    use Body::*;
    let invalid = io::ErrorKind::InvalidData;
    if line.len() > LIMIT {
        return Err(invalid.into());
    }
    std::str::from_utf8(line).map_err(|_| invalid)?;
    let value: Value = match serde_json::from_slice(line) {
        Ok(value) => value,
        Err(_) => {
            // A number outside Rust's range, for example, may still be JSON.
            serde_json::from_slice::<serde::de::IgnoredAny>(line)?;
            return Ok(None);
        }
    };
    if let Some(id) = value.get("page").and_then(Value::as_u64)
        && !(1..=issued).contains(&id)
    {
        return Err(invalid.into());
    }
    let Ok(message) = serde_json::from_value::<Message>(value) else { return Ok(None) };
    let number = |n: &u64| (1..=SAFE).contains(n);
    let address = |s: &String| s.len() <= 65536 && Url::parse(s).is_ok();
    let point = |x: f32, y: f32| x.abs() <= 1e9 && y.abs() <= 1e9;
    let size = |w: f32, h: f32| point(w, h) && w >= 0. && h >= 0.;
    let page = !matches!(message.body, Layout { .. } | Ready { .. } | Connected { .. } | Done { .. });
    if message.page.is_some() != page || !message.page.as_ref().is_none_or(number) {
        return Ok(None);
    }
    let valid = match &message.body {
        Closed | Document { .. } | Origin { .. } | Left => true,
        Told { id, text, error } => number(id) && (text.is_some() != error.is_some()),
        Layout { id, error } => number(id) && error.as_ref().is_none_or(|s| s.len() <= 4096),
        Ready { gecko } => !gecko.is_empty() && gecko.len() <= 128 && gecko.bytes().all(|b| b.is_ascii_graphic()),
        Connected { id, .. } | Done { id, .. } | Gone { id } | Dialog { id, .. } => number(id),
        Facts { url, icon, missing, .. } => {
            address(url)
                && icon.as_ref().is_none_or(|s| s.len() <= 65536 && s.starts_with("data:image/png;base64,"))
                && missing.as_ref().is_none_or(|m| address(&m.at) && Url::parse(&m.at).is_ok_and(|u| matches!(u.scheme(), "http" | "https")))
        }
        Frame { number: n, width, height, x, y, w, h, .. } => {
            number(n) && *w > 0 && *h > 0 && x.checked_add(*w).is_some_and(|end| end <= *width) && y.checked_add(*h).is_some_and(|end| end <= *height)
        }
        Cursor { kind } => !kind.is_empty() && kind.len() <= 64 && kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
        Caret { x, y, width, height } => match (*x, *y, *width, *height) {
            (None, None, None, None) => true,
            (Some(x), Some(y), Some(w), Some(h)) => point(x, y) && size(w, h),
            _ => false,
        },
        Extent { x, y, width, height, view_width, view_height, percent } => {
            point(*x, *y) && size(*width, *height) && size(*view_width, *view_height) && (1..=1000).contains(percent)
        }
        Opens { url } | Leads { url } => address(url),
        Handled { number: at } | Typed { number: at } => number(at),
        Copied { text } => text.len() <= 900 * 1024,
        Choice { id, x, y, width, height, rows, .. } => number(id) && point(*x, *y) && size(*width, *height) && rows.len() <= 10000,
        Files { id, kinds, .. } => number(id) && kinds.len() <= 1000,
        Menu { id, x, y, link, picture, edits, .. } => {
            number(id)
                && point(*x, *y)
                && link.as_ref().is_none_or(address)
                && picture.as_ref().is_none_or(address)
                && edits.len() <= 3
                && !edits.contains(&Edit::Unknown)
        }
        Failed { why } => !why.is_empty() && why.len() <= 16384,
    };
    Ok(valid.then_some(message))
}

pub struct Link {
    pub at: SocketAddr,
    pub key: String,
    pub proxy: Arc<Proxy>,
    pub heard: Receiver<Message>,
    shared: Arc<Shared>,
    outgoing: SyncSender<Vec<u8>>,
}

struct Shared {
    wake: Wake,
    outgoing: Mutex<Option<Receiver<Vec<u8>>>>,
    waiting: AtomicUsize,
    issued: AtomicU64,
    closed: AtomicBool,
    claimed: AtomicBool,
    slots: Mutex<Vec<Arc<TcpStream>>>,
}

impl Shared {
    fn close(&self) {
        if !self.closed.swap(true, Ordering::AcqRel) {
            if let Ok(slots) = self.slots.lock() {
                for stream in slots.iter() {
                    let _ = stream.shutdown(Shutdown::Both);
                }
            }
            (self.wake)();
        }
    }

    fn accept(&self, mut next: impl FnMut() -> io::Result<TcpStream>) -> Option<TcpStream> {
        while !self.closed.load(Ordering::Acquire) {
            if let Ok(client) = next() {
                return Some(client);
            }
            // The system may have no descriptors to spare until a request ends.
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }

    /// Gecko's network thread connects while its first thread may still be starting, and only that one writes. To hang up on it ends Gecko.
    fn first_line_within(&self) -> Duration {
        if self.claimed.load(Ordering::Acquire) { WAIT } else { START }
    }

    fn handle(self: &Arc<Self>, client: TcpStream, key: &str, proxy: &Proxy, send: &SyncSender<Message>) -> io::Result<()> {
        client.set_read_timeout(Some(self.first_line_within()))?;
        client.set_write_timeout(Some(WAIT))?;
        let mut reader = BufReader::new(client);
        let mut line = Vec::new();
        reader.by_ref().take(65536).read_until(b'\n', &mut line)?;
        if !line.ends_with(b"\n") {
            return Ok(());
        }
        if !line.starts_with(b"COY ") {
            return proxy.serve(reader, line);
        }
        if line != format!("COY {key}\n").as_bytes() || self.claimed.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let result = self.listen(reader, send);
        self.close();
        result
    }

    fn listen(self: &Arc<Self>, mut reader: BufReader<TcpStream>, send: &SyncSender<Message>) -> io::Result<()> {
        reader.get_ref().set_read_timeout(None)?;
        reader.get_ref().set_nodelay(true)?;
        let outgoing = self.outgoing.lock().map_err(|_| io::ErrorKind::BrokenPipe)?.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let shared = self.clone();
        let mut writer = reader.get_ref().try_clone()?;
        std::thread::Builder::new().name("gecko-write".into()).spawn(move || {
            for line in outgoing {
                shared.waiting.fetch_sub(line.len(), Ordering::Relaxed);
                trace(">", &line);
                if write_line(&mut writer, &line).is_err() {
                    shared.close();
                    break;
                }
            }
        })?;
        let mut line = Vec::new();
        loop {
            line.clear();
            reader.by_ref().take((LIMIT + 1) as u64).read_until(b'\n', &mut line)?;
            if !line.ends_with(b"\n") {
                return Ok(());
            }
            trace("<", &line);
            let Some(message) = decode(&line, self.issued.load(Ordering::Acquire))? else { continue };
            send.send(message).map_err(|_| io::ErrorKind::BrokenPipe)?;
            (self.wake)();
        }
    }
}

/// See the feature in Cargo.toml.
fn trace(way: &str, line: &[u8]) {
    if cfg!(feature = "trace") {
        // Not even here is it said what a person's sign-in is made of.
        let line = if holds_cookies(line) { &b"cookies, which are not shown"[..] } else { line };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        eprintln!("TRACE {} {}.{:03} {way} {}", std::process::id(), now.as_secs(), now.subsec_millis(), String::from_utf8_lossy(line).trim_end());
    }
}

/// Whether the program says `cookies`. A page that has these words in a text of its own is not shown either.
fn holds_cookies(line: &[u8]) -> bool {
    const MARK: &[u8] = br#""type":"cookies""#;
    line.windows(MARK.len()).any(|part| part == MARK)
}

// A short write does not buy another ten seconds.
fn write_line(stream: &mut TcpStream, mut line: &[u8]) -> io::Result<()> {
    let until = Instant::now() + WAIT;
    while !line.is_empty() {
        let left = until.checked_duration_since(Instant::now()).ok_or(io::ErrorKind::TimedOut)?;
        stream.set_write_timeout(Some(left))?;
        match stream.write(line) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => line = &line[n..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn allow_descriptors() -> io::Result<()> {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: both calls take a pointer to one rlimit. Only this process's soft limit changes.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) != 0 {
            return Err(io::Error::last_os_error());
        }
        if limit.rlim_cur < limit.rlim_max {
            limit.rlim_cur = limit.rlim_max;
            if libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
    Ok(())
}

impl Link {
    pub fn new(proxy: Proxy, wake: Wake) -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        if let Err(error) = allow_descriptors() {
            eprintln!("WARN cannot raise the limit on open files: {error}");
        }
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let at = listener.local_addr()?;
        let key = random()?;
        let (send, heard) = mpsc::sync_channel(32);
        let (outgoing, lines) = mpsc::sync_channel(8192);
        let shared = Arc::new(Shared {
            wake,
            outgoing: Mutex::new(Some(lines)),
            waiting: 0.into(),
            issued: 0.into(),
            closed: false.into(),
            claimed: false.into(),
            slots: Mutex::default(),
        });
        let link = Self { at, key: key.clone(), proxy: Arc::new(proxy), heard, outgoing, shared: shared.clone() };
        let proxy = link.proxy.clone();
        std::thread::Builder::new().spawn(move || {
            while let Some(client) = shared.accept(|| listener.accept().map(|(client, _)| client)) {
                let Ok(mut slots) = shared.slots.lock() else { break };
                if shared.closed.load(Ordering::Acquire) {
                    break;
                }
                if slots.len() >= 512 {
                    continue;
                }
                let Ok(copy) = client.try_clone() else { continue };
                // A socket that was shut down no longer knows the address of its peer.
                let copy = Arc::new(copy);
                slots.push(copy.clone());
                let (state, send, key, proxy) = (shared.clone(), send.clone(), key.clone(), proxy.clone());
                if std::thread::Builder::new()
                    .spawn(move || {
                        let _ = state.handle(client, &key, &proxy, &send);
                        if let Ok(mut slots) = state.slots.lock() {
                            slots.retain(|stream| !Arc::ptr_eq(stream, &copy));
                        }
                    })
                    .is_err()
                {
                    slots.pop();
                }
            }
            shared.close();
        })?;
        Ok(link)
    }

    pub fn close(&self) {
        self.shared.close();
    }

    pub fn closed(&self) -> bool {
        self.shared.closed.load(Ordering::Acquire)
    }

    pub fn next_page(&self) -> u64 {
        self.shared.issued.load(Ordering::Relaxed) + 1
    }

    pub fn say(&self, message: Value) -> Result<(), EngineError> {
        let failed = || EngineError("the connection to Gecko ended".into());
        let mut line = serde_json::to_vec(&message).map_err(|_| failed())?;
        line.push(b'\n');
        if line.len() > LIMIT {
            if message["type"] == "ask" {
                return Err(EngineError("the page script is too long".into()));
            }
            if message["type"] == "open" {
                return Err(EngineError("the address is too long to open in Gecko".into()));
            }
            if message["type"] == "cookies" {
                return Err(EngineError("the cookies are too long for Gecko".into()));
            }
            return Ok(());
        }
        if self.closed() {
            return Err(failed());
        }
        if message["type"] == "open" {
            self.shared.issued.fetch_add(1, Ordering::Release);
        }
        let bytes = self.shared.waiting.fetch_add(line.len(), Ordering::Relaxed) + line.len();
        if bytes > QUEUED || self.outgoing.try_send(line).is_err() {
            self.close();
            return Err(failed());
        }
        Ok(())
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.shared.close();
        let _ = TcpStream::connect_timeout(&self.at, Duration::from_millis(100));
    }
}

pub fn random() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortage_of_descriptors_does_not_end_the_listener() {
        let link = Link::new(Proxy::default(), Arc::new(|| {})).unwrap();
        let mut attempts = 0;
        let stream = link.shared.accept(|| {
            attempts += 1;
            match attempts {
                1 => Err(io::ErrorKind::ResourceBusy.into()),
                2 => TcpStream::connect_timeout(&link.at, WAIT),
                _ => panic!("listener did not recover"),
            }
        });
        assert!(stream.is_some() && !link.closed());
    }

    #[test]
    fn the_writer_cannot_hold_up_the_main_thread_or_queue_without_limit() {
        // Before the scripts connect there is no reader of the queue at all.
        let link = Link::new(Proxy::default(), Arc::new(|| {})).unwrap();
        let message = serde_json::json!({"type":"paste","text":"x".repeat(LIMIT - 100)});
        for _ in 0..QUEUED / LIMIT {
            link.say(message.clone()).unwrap();
        }
        assert!(link.say(message).is_err());
        assert!(link.closed());
        assert_eq!(WAIT, Duration::from_secs(10));
    }

    #[test]
    fn nonsense_is_not_an_event() {
        for line in [
            r#"{"type":"caret","page":1,"x":0}"#,
            r#"{"type":"opens","page":1,"url":"not a url"}"#,
            r#"{"type":"facts","page":1,"url":"https://example.org","title":"","icon":"http://","loading":true,"back":false,"forward":false}"#,
            r#"{"type":"cursor","page":1,"kind":1e500}"#,
            r#"{"type":"ready","gecko":"1","extra":true}"#,
        ] {
            assert!(decode(line.as_bytes(), 1).unwrap().is_none(), "{line}");
        }
        assert!(decode(br#"{"type":"caret","page":1}"#, 1).unwrap().is_some());
        for broken in [r#"{"page":1"#, r#"{"page":0}"#, r#"{"page":2,"type":"caret"}"#] {
            assert!(decode(broken.as_bytes(), 1).is_err());
        }
    }

    #[test]
    fn cookies_are_neither_dropped_without_a_word_nor_traced() {
        let link = Link::new(Proxy::default(), Arc::new(|| {})).unwrap();
        let message = |value: &str| serde_json::json!({"type":"cookies","id":1,"cookies":[{"value":value}],"last":true});
        assert!(link.say(message(&"x".repeat(LIMIT))).is_err());
        link.say(message("secret")).unwrap();
        assert!(holds_cookies(&serde_json::to_vec(&message("secret")).unwrap()));
        assert!(!holds_cookies(br#"{"type":"forget","id":1,"site":"a.test"}"#));
        assert!(decode(br#"{"type":"done","id":1,"count":3}"#, 0).unwrap().is_some());
        assert!(decode(br#"{"type":"done","id":1,"count":null}"#, 0).unwrap().is_some());
        assert!(decode(br#"{"type":"done","id":1,"count":-1}"#, 0).unwrap().is_none());
        assert!(decode(br#"{"type":"done","id":1,"page":1,"count":3}"#, 1).unwrap().is_none());
    }

    #[test]
    fn an_overlong_open_fails_without_issuing_a_page() {
        let link = Link::new(Proxy::default(), Arc::new(|| {})).unwrap();
        let open = |url: &str| link.say(serde_json::json!({"type":"open","page":1,"url":url}));
        assert!(open(&"x".repeat(LIMIT)).is_err());
        assert_eq!(link.next_page(), 1);
        open("about:blank").unwrap();
        assert_eq!(link.next_page(), 2);
        assert!(!link.closed());
    }

    #[test]
    fn long_pastes_and_bad_icons_leave_the_next_message_alone() {
        let link = Link::new(Proxy::default(), Arc::new(|| {})).unwrap();
        let mut stream = TcpStream::connect(link.at).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let page = link.next_page();
        link.shared.issued.store(page, Ordering::Release);
        writeln!(stream, "COY {}", link.key).unwrap();
        writeln!(
            stream,
            r#"{{"type":"facts","page":{page},"url":"https://example.org","title":"","icon":"http://","loading":true,"back":false,"forward":false}}"#
        )
        .unwrap();
        writeln!(stream, r#"{{"type":"caret","page":{page}}}"#).unwrap();
        assert!(matches!(link.heard.recv_timeout(WAIT).unwrap().body, Body::Caret { .. }));
        link.say(serde_json::json!({"type":"paste","text":"x".repeat(LIMIT)})).unwrap();
        link.say(serde_json::json!({"type":"reload"})).unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        assert_eq!(line.trim(), r#"{"type":"reload"}"#);
    }

    #[test]
    fn only_the_first_caller_with_the_key_can_speak_for_the_pages() {
        let link = Link::new(Proxy::default(), Arc::new(|| {})).unwrap();
        let connect = |key: &str| {
            let mut stream = TcpStream::connect(link.at).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            writeln!(stream, "COY {key}").unwrap();
            stream
        };
        let mut bad = connect("not-the-key");
        assert_eq!(bad.read(&mut [0]).unwrap(), 0);
        assert_eq!(link.shared.first_line_within(), START);
        let mut first = connect(&link.key);
        first.write_all(b"{\"type\":\"ready\",\"gecko\":\"153\"}\n").unwrap();
        assert!(matches!(link.heard.recv_timeout(Duration::from_secs(2)).unwrap().body, Body::Ready { .. }));
        assert_eq!(link.shared.first_line_within(), WAIT);
        assert_eq!(connect(&link.key).read(&mut [0]).unwrap(), 0);
        first.write_all(&vec![b'x'; LIMIT + 1]).unwrap();
        assert_eq!(first.read(&mut [0]).unwrap(), 0);
        assert!(link.closed());
    }

    #[test]
    fn a_refusal_stays_with_its_host_and_port() {
        let link = Link::new(Proxy::default(), Arc::new(|| {})).unwrap();
        let mut client = TcpStream::connect(link.at).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        client.write_all(b"CONNECT localhost:8001 HTTP/1.1\r\nHost: localhost:8001\r\n\r\n").unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 421 Misdirected Request\r\nCoy-Why: home\r\n"));
        assert!(reply.contains("\r\nCoy-Elsewhere: 1\r\n"));
        assert_eq!(link.proxy.reason(&Url::parse("https://localhost:8002").unwrap()), None);
        let url = Url::parse("https://localhost:8001").unwrap();
        assert_eq!(link.proxy.reason(&url), Some(coy_engine_host::Why::Home));
        assert_eq!(link.proxy.reason(&url), None);
    }
}
