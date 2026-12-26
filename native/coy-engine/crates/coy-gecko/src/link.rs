//! One listener for the scripts and for the requests of pages. Nothing here has a reference to a page on the main thread.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use coy_engine_host::{DialogKind, Edit, EngineError, Missing, Row};
use serde::Deserialize;
use serde_json::Value;
use url::Url;

use crate::proxy::Proxy;

const LIMIT: usize = 1024 * 1024;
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
    Connected { id: u64, ok: bool },
    Facts { url: String, title: String, loading: bool, back: bool, forward: bool, icon: Option<String>, missing: Option<Missing> },
    Frame { number: u64, width: u32, height: u32, x: u32, y: u32, w: u32, h: u32 },
    Cursor { kind: String },
    Caret { x: Option<f32>, y: Option<f32>, width: Option<f32>, height: Option<f32> },
    Extent { x: f32, y: f32, width: f32, height: f32, view_width: f32, view_height: f32, percent: u16 },
    Opens { url: String },
    Leads { url: String },
    Copied { text: String },
    Dialog { id: u64, kind: DialogKind, message: String, value: Option<String> },
    Choice { id: u64, x: f32, y: f32, width: f32, height: f32, multiple: bool, rows: Vec<Row> },
    Files { id: u64, multiple: bool, folder: bool, kinds: Vec<String> },
    Menu { id: u64, x: f32, y: f32, link: Option<String>, picture: Option<String>, writes: bool, edits: Vec<Edit> },
    Gone { id: u64 },
    Failed { why: String },
}

fn decode(line: &[u8]) -> io::Result<Message> {
    use Body::*;
    let invalid = io::ErrorKind::InvalidData;
    if line.len() > LIMIT {
        return Err(invalid.into());
    }
    let message: Message = serde_json::from_slice(line)?;
    let number = |n: &u64| (1..=SAFE).contains(n);
    let address = |s: &String| s.len() <= 65536 && Url::parse(s).is_ok();
    let point = |x: f32, y: f32| x.abs() <= 1e9 && y.abs() <= 1e9;
    let size = |w: f32, h: f32| point(w, h) && w >= 0. && h >= 0.;
    let page = !matches!(message.body, Ready { .. } | Connected { .. });
    if message.page.is_some() != page || !message.page.as_ref().is_none_or(number) {
        return Err(invalid.into());
    }
    let valid = match &message.body {
        Ready { gecko } => !gecko.is_empty() && gecko.len() <= 128 && gecko.bytes().all(|b| b.is_ascii_graphic()),
        Connected { id, .. } | Gone { id } | Dialog { id, .. } => number(id),
        Facts { url, icon, missing, .. } => {
            address(url)
                && icon.as_ref().is_none_or(|s| {
                    (s.len() <= 512 * 1024 && s.starts_with("data:image/")) || (address(s) && (s.starts_with("http://") || s.starts_with("https://")))
                })
                && missing.as_ref().is_none_or(|m| address(&m.at) && Url::parse(&m.at).is_ok_and(|u| matches!(u.scheme(), "http" | "https")))
        }
        Frame { number: n, width, height, x, y, w, h } => {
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
    if valid { Ok(message) } else { Err(invalid.into()) }
}

pub struct Link {
    pub at: SocketAddr,
    pub key: String,
    pub proxy: Arc<Proxy>,
    pub heard: Receiver<Message>,
    shared: Arc<Shared>,
}

struct Shared {
    wake: Wake,
    stream: Mutex<Option<TcpStream>>,
    closed: AtomicBool,
    claimed: AtomicBool,
    // There is one allowance for the process, even while connections of an earlier run are closing.
    slots: Arc<Mutex<Vec<TcpStream>>>,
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

    fn handle(&self, client: TcpStream, key: &str, proxy: &Proxy, send: &SyncSender<Message>) -> io::Result<()> {
        client.set_read_timeout(Some(Duration::from_secs(10)))?;
        client.set_write_timeout(Some(Duration::from_secs(2)))?;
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

    fn listen(&self, mut reader: BufReader<TcpStream>, send: &SyncSender<Message>) -> io::Result<()> {
        reader.get_ref().set_read_timeout(None)?;
        reader.get_ref().set_nodelay(true)?;
        *self.stream.lock().map_err(|_| io::ErrorKind::BrokenPipe)? = Some(reader.get_ref().try_clone()?);
        let mut line = Vec::new();
        loop {
            line.clear();
            reader.by_ref().take((LIMIT + 1) as u64).read_until(b'\n', &mut line)?;
            if !line.ends_with(b"\n") {
                return Ok(());
            }
            send.send(decode(&line)?).map_err(|_| io::ErrorKind::BrokenPipe)?;
            (self.wake)();
        }
    }
}

impl Link {
    pub fn new(proxy: Proxy, wake: Wake) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let at = listener.local_addr()?;
        let key = random()?;
        let (send, heard) = mpsc::sync_channel(32);
        let shared = Arc::new(Shared { wake, stream: Mutex::default(), closed: false.into(), claimed: false.into(), slots: Arc::default() });
        let link = Self { at, key: key.clone(), proxy: Arc::new(proxy), heard, shared: shared.clone() };
        let proxy = link.proxy.clone();
        std::thread::Builder::new().spawn(move || {
            for client in listener.incoming() {
                let Ok(client) = client else { break };
                let Ok(mut slots) = shared.slots.lock() else { break };
                if shared.closed.load(Ordering::Acquire) {
                    break;
                }
                if slots.len() >= 512 {
                    continue;
                }
                let Ok(copy) = client.try_clone() else { continue };
                let Ok(peer) = client.peer_addr() else { continue };
                slots.push(copy);
                let (state, send, key, proxy) = (shared.clone(), send.clone(), key.clone(), proxy.clone());
                if std::thread::Builder::new()
                    .spawn(move || {
                        let _ = state.handle(client, &key, &proxy, &send);
                        if let Ok(mut slots) = state.slots.lock() {
                            slots.retain(|stream| stream.peer_addr().ok() != Some(peer));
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

    pub fn say(&self, message: Value) -> Result<(), EngineError> {
        let failed = || EngineError("the connection to Gecko ended".into());
        let mut line = serde_json::to_vec(&message).map_err(|_| failed())?;
        line.push(b'\n');
        if line.len() > LIMIT {
            return Err(EngineError("the message to Gecko is too long".into()));
        }
        let mut guard = self.shared.stream.lock().map_err(|_| failed())?;
        if guard.as_mut().ok_or_else(failed)?.write_all(&line).is_err() {
            self.shared.close();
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
    let bytes = getrandom::u64().map_err(io::Error::other)?;
    let mut key = format!("{bytes:016x}");
    for _ in 0..3 {
        key.push_str(&format!("{:016x}", getrandom::u64().map_err(io::Error::other)?));
    }
    Ok(key)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nonsense_is_not_an_event() {
        for line in [
            r#"{"type":"caret","page":1,"x":0}"#,
            r#"{"type":"opens","page":1,"url":"not a url"}"#,
            r#"{"type":"cursor","page":0,"kind":"text"}"#,
            r#"{"type":"ready","gecko":"1","extra":true}"#,
        ] {
            assert!(decode(line.as_bytes()).is_err(), "{line}");
        }
        assert!(decode(br#"{"type":"caret","page":1}"#).is_ok());
    }
}
