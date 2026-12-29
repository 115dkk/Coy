//! The connection to the core: a client of protocol 2 that serves pages (docs/adr/0009).
//!
//! It speaks the few frames itself. The core's client library drops a request its protocol does not list before anyone can answer it, holds
//! feeds nobody reads here, and connects again when the connection ends, where this program is to end.
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::http::header::AUTHORIZATION;
use tungstenite::protocol::Role;
use tungstenite::{Message, WebSocket, client};

use crate::host::Wake;
use crate::start::Start;

/// A desktop asks only for this one.
pub const ATTACH: &str = "host/browser/surface/attach";
/// How many pages are open, told after the claim and at every change. The core ends an engine that has none for a while.
const PAGES: &str = "host/browser/pages";

/// How long the core may take for each step until the claim stands, and to take a frame.
const PATIENCE: Duration = Duration::from_secs(15);

const EARLY: &str = "the core ended the connection before the claim";

const INITIALIZE: u64 = 1;
const CLAIM: u64 = 2;

/// JSON-RPC's codes for a refusal.
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;

/// What the main loop hears of the core.
pub(crate) enum FromCore {
    Claimed,
    Resolved(Value),
    Asked {
        id: Value,
        method: String,
        params: Value,
    },
    /// The last thing, with the reason.
    Ended(End),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// The core closed the connection or is gone: this program's normal end.
    Closed,
    /// It never took this program on.
    Refused(String),
}

#[derive(Debug)]
pub(crate) struct Refusal {
    pub code: i64,
    pub message: String,
    pub data: Value,
}

/// The writing half, which belongs to the main thread.
pub(crate) struct Core(WebSocket<Line>);

impl Core {
    /// Connects, and leaves the rest to a thread, which claims and then tells `post` what the core asks. `last_resort` runs `grace` after the
    /// connection has ended, in case the main thread no longer listens.
    pub fn connect(start: &Start, post: SyncSender<Wake>, grace: Duration, last_resort: impl FnOnce() + Send + 'static) -> Result<Self, String> {
        let address = start.address()?;
        let said = |error: io::Error| format!("the core does not answer: {error}");
        let stream = coy_page_link::connect(address).map_err(said)?;
        let line = Line { stream, writing: Arc::default() };
        line.stream.set_nodelay(true).map_err(said)?;
        line.stream.set_read_timeout(Some(PATIENCE)).map_err(said)?;
        line.stream.set_write_timeout(Some(PATIENCE)).map_err(said)?;
        let writer = line.again().map_err(said)?;

        let mut request = format!("ws://{address}/rpc").into_client_request().map_err(|error| error.to_string())?;
        // The header's own error would not repeat the token, and neither does this.
        let token = HeaderValue::from_str(&format!("Bearer {}", start.token)).map_err(|_| "the core's token is none")?;
        request.headers_mut().insert(AUTHORIZATION, token);
        let (mut reader, _) = client(request, line).map_err(|error| format!("the core did not let this program in: {error}"))?;

        // The core compares this and the claim word for word with its list (mixdog-app-server/src/server/engine.rs) and takes nothing else.
        let version = start.version.clone().unwrap_or_else(|| env!("CARGO_PKG_VERSION").into());
        let hello = json!({"id": INITIALIZE, "method": "initialize", "params": {
            // There is no kind for an engine. This one has no window, follows no feed and gets no notifications of its own.
            "clientInfo": {"name": "coy-engine", "version": version, "kind": "cli"},
            "capabilities": {"host": {"browserEngine": {"version": 1, "features": []}}},
        }});
        write(&mut reader, &hello).map_err(|error| format!("the core does not answer: {error}"))?;
        let claim = json!({"id": CLAIM, "method": "host/claim", "params": {"hostId": start.host_id, "serves": crate::agent::serves(start.kind.agent())}});
        thread::Builder::new()
            .name("core".into())
            .spawn(move || {
                let end = listen(&mut reader, &claim, &post);
                let _ = reader.get_ref().stream.shutdown(Shutdown::Both);
                // Before the word to the main thread, which may never take it.
                let _ = thread::Builder::new().name("last-resort".into()).spawn(move || {
                    thread::sleep(grace);
                    last_resort();
                });
                let _ = post.send(Wake::Core(FromCore::Ended(end)));
            })
            .map_err(said)?;
        Ok(Self(WebSocket::from_raw_socket(writer, Role::Client, None)))
    }

    /// A core that is gone takes no answer, and the reading half says so.
    pub fn answer(&mut self, id: &Value, answer: Result<Value, Refusal>) {
        let _ = write(
            &mut self.0,
            &match answer {
                Ok(result) => json!({"id": id, "result": result}),
                Err(Refusal { code, message, data }) => {
                    let mut error = json!({"code":code,"message":message});
                    if !data.is_null() {
                        error["data"] = data;
                    }
                    json!({"id":id,"error":error})
                }
            },
        );
    }

    pub fn notify(&mut self, frame: Value) {
        let _ = write(&mut self.0, &frame);
    }

    pub fn pages(&mut self, count: usize) {
        let _ = write(&mut self.0, &json!({"method": PAGES, "params": {"count": count}}));
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.0.close(None);
        let _ = self.0.flush();
        // Ends the reading thread, which holds the same connection.
        let _ = self.0.get_ref().stream.shutdown(Shutdown::Both);
    }
}

fn write(socket: &mut WebSocket<Line>, frame: &Value) -> tungstenite::Result<()> {
    socket.send(Message::text(frame.to_string()))
}

/// Brings the claim about and then hears what the core asks, until the connection ends.
fn listen(socket: &mut WebSocket<Line>, claim: &Value, post: &SyncSender<Wake>) -> End {
    let mut claimed = false;
    loop {
        let text = match socket.read() {
            Ok(Message::Text(text)) => text,
            // The core's goodbye. The connection itself may stand for a while longer.
            Ok(Message::Close(_)) | Err(_) if claimed => return End::Closed,
            Ok(Message::Close(said)) => return End::Refused(format!("{EARLY}: {}", said.map_or_else(String::new, |frame| frame.to_string()))),
            Err(error) => return End::Refused(format!("{EARLY}: {error}")),
            Ok(_) => continue,
        };
        let Ok(mut frame) = serde_json::from_str::<Value>(&text) else {
            return End::Refused("the core sent no JSON".into());
        };
        let id = frame["id"].take();
        if let Some(method) = frame["method"].as_str() {
            if method == "serverRequest/resolved" && id.is_null() {
                let request = frame["params"]["requestId"].take();
                if !request.is_null() && post.send(Wake::Core(FromCore::Resolved(request))).is_err() {
                    return End::Closed;
                }
            } else if !id.is_null() {
                let asked = FromCore::Asked { id, method: method.to_owned(), params: frame["params"].take() };
                if post.send(Wake::Core(asked)).is_err() {
                    return End::Closed;
                }
            }
            continue;
        }
        if let Some(message) = frame["error"]["message"].as_str() {
            return End::Refused(format!("the core refused this program: {message}"));
        }
        match id.as_u64() {
            Some(INITIALIZE) => {
                if write(socket, &json!({"method": "initialized"})).and_then(|()| write(socket, claim)).is_err() {
                    return End::Refused(EARLY.into());
                }
            }
            Some(CLAIM) if !claimed => {
                claimed = true;
                // From here on it may be silent for as long as it likes.
                if socket.get_ref().stream.set_read_timeout(None).is_err() || post.send(Wake::Core(FromCore::Claimed)).is_err() {
                    return End::Closed;
                }
            }
            _ => {}
        }
    }
}

/// The connection in two hands: one thread reads and answers the core's pings, the main thread writes. Each write is of whole frames, which is
/// how tungstenite calls it, and goes out as a whole, so that no frame ends up inside another.
struct Line {
    stream: TcpStream,
    writing: Arc<Mutex<()>>,
}

impl Line {
    fn again(&self) -> io::Result<Self> {
        Ok(Self { stream: self.stream.try_clone()?, writing: self.writing.clone() })
    }
}

impl Read for Line {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        self.stream.read(into)
    }
}

impl Write for Line {
    fn write(&mut self, frames: &[u8]) -> io::Result<usize> {
        let _alone = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        self.stream.write_all(frames)?;
        Ok(frames.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
