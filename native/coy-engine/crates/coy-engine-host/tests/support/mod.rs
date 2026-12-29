//! The other sides of the engine: a core small enough for a test, over a real connection, and the ear of a desktop.
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::task::{Context, Poll, Wake};
use std::thread;
use std::time::Duration;

use coy_page_link::{Folders, Incoming, Shows, ToDesktop};
use futures_core::Stream;
use serde_json::{Value, json};
use tungstenite::handshake::server::{Request, Response};
use tungstenite::{Message, WebSocket, accept_hdr};

pub const ATTACH: &str = "host/browser/surface/attach";
/// What has not come by then hangs. On a Windows runner of main five seconds were not enough once, for a reason that nobody knows yet: the
/// failure now names who waited.
const SOON: Duration = Duration::from_secs(30);

/// The core's side of the engine's connection.
pub struct FakeCore {
    pub socket: WebSocket<TcpStream>,
    asked: u64,
    pages: Vec<u64>,
}

/// Coy's data folder for one test, by its name. The program makes it, and whoever starts the program deletes it.
pub fn data(test: &str) -> PathBuf {
    std::env::temp_dir().join(format!("coy-engine-test-{}-{test}", std::process::id()))
}

/// Where the core listens, and the line that says so to the engine of this computer. It says no more than a core that knows of no other engine.
pub fn listen(data: &Path) -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("ws://{}/rpc", listener.local_addr().unwrap());
    let start = json!({"endpoint": endpoint, "token": "secret", "hostId": "engine-7", "profile": data.join("engine").join("profile"), "version": "1.2.3"});
    (listener, format!("{start}\n"))
}

/// The same for either engine.
pub fn listen_for(data: &Path, shows: Shows) -> (TcpListener, String) {
    let (listener, line) = listen(data);
    let mut start: Value = serde_json::from_str(&line).unwrap();
    start["shows"] = json!(shows);
    start["profile"] = json!(Folders::of(data, shows).profile());
    (listener, format!("{start}\n"))
}

#[allow(clippy::result_large_err, reason = "the callback's error type is tungstenite's")]
pub fn accept(listener: &TcpListener) -> FakeCore {
    let (stream, _) = listener.accept().unwrap();
    stream.set_read_timeout(Some(SOON)).unwrap();
    let socket = accept_hdr(stream, |request: &Request, response: Response| {
        assert_eq!(request.uri().path(), "/rpc");
        assert_eq!(request.headers()["authorization"], "Bearer secret");
        assert!(!request.headers().contains_key("origin"));
        Ok(response)
    });
    FakeCore { socket: socket.unwrap(), asked: 0, pages: Vec::new() }
}

impl FakeCore {
    #[track_caller]
    pub fn read(&mut self) -> Value {
        loop {
            if let Message::Text(text) = self.socket.read().unwrap() {
                return serde_json::from_str(&text).unwrap();
            }
        }
    }

    pub fn write(&mut self, frame: Value) {
        self.socket.send(Message::text(frame.to_string())).unwrap();
    }

    /// An engine that shows a person's pages.
    #[track_caller]
    pub fn take_on(&mut self, shows: Shows) {
        self.claim(true, shows);
    }

    pub fn claim(&mut self, personal: bool, shows: Shows) {
        let hello = self.read();
        // Word for word, as the core's own list has it (native/core/crates/mixdog-app-server/src/server/engine.rs). It takes no other.
        assert_eq!(hello["method"], "initialize");
        let client = json!({"name": "coy-engine", "version": "1.2.3", "kind": "cli"});
        assert_eq!(hello["params"], json!({"clientInfo": client, "capabilities": {"host": {"browserEngine": {"version": 1, "features": []}}}}));
        self.write(json!({"id": hello["id"], "result": {}}));
        assert_eq!(self.read(), json!({"method": "initialized"}));
        let claim = self.read();
        assert_eq!(claim["method"], "host/claim");
        assert_eq!(claim["params"]["hostId"], "engine-7");
        assert_eq!(claim["params"]["serves"][0], ATTACH);
        let serves = claim["params"]["serves"].as_array().unwrap();
        let web = shows == Shows::Web;
        assert_eq!(serves.len(), 16 + if personal { 2 } else { 0 } + if web { 2 } else { 0 });
        for method in ["host/browser/page/share", "host/browser/page/unshare"] {
            assert_eq!(serves.contains(&json!(method)), personal);
        }
        for method in ["host/browser/signIns/put", "host/browser/signIns/forget"] {
            assert_eq!(serves.contains(&json!(method)), web);
        }
        self.write(json!({"id": claim["id"], "result": {}}));
        assert_eq!(self.read(), json!({"method": "host/browser/pages", "params": {"count": 0}}));
    }

    /// Asks as the core does. What the engine says of its pages meanwhile is kept.
    #[track_caller]
    pub fn ask(&mut self, method: &str, params: Value) -> Value {
        self.asked += 1;
        let id = format!("host-{}", self.asked);
        self.write(json!({"id": id, "method": method, "params": params}));
        loop {
            let frame = self.read();
            if frame["id"] == json!(id) {
                return frame;
            }
            if frame["method"] == "host/browser/pages" {
                self.pages.push(frame["params"]["count"].as_u64().unwrap());
            }
        }
    }

    #[track_caller]
    pub fn attach(&mut self, params: Value) -> Value {
        let answer = self.ask(ATTACH, params);
        assert!(answer["result"].is_object(), "{answer}");
        answer["result"].clone()
    }

    #[track_caller]
    pub fn next_count(&mut self) -> u64 {
        if self.pages.is_empty() {
            let frame = self.read();
            assert_eq!(frame["method"], "host/browser/pages");
            self.pages.push(frame["params"]["count"].as_u64().unwrap());
        }
        self.pages.remove(0)
    }
}

struct Unpark(thread::Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// What the engine says to a desktop, for a test to wait for.
pub fn follow(mut incoming: Incoming) -> Receiver<ToDesktop> {
    let (tell, said) = mpsc::channel();
    thread::spawn(move || {
        let waker = Arc::new(Unpark(thread::current())).into();
        loop {
            match Pin::new(&mut incoming).poll_next(&mut Context::from_waker(&waker)) {
                Poll::Ready(Some(message)) => {
                    if tell.send(message).is_err() {
                        return;
                    }
                }
                Poll::Ready(None) => return,
                Poll::Pending => thread::park(),
            }
        }
    });
    said
}
