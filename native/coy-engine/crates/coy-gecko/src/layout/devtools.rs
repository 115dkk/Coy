//! Flat sessions. Only a connection's own targets, streams and containers have names on it.
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::{Message, WebSocket};

use super::{Call, Documents, files, picture};
use crate::link::random;

pub(super) struct Browser {
    pub documents: Arc<Documents>,
    pub frames: PathBuf,
    pub send: mpsc::SyncSender<Call>,
    pub main: std::thread::Thread,
}

fn allowed(request: &Request, key: &str) -> bool {
    request.uri().path_and_query().is_some_and(|path| path.as_str().strip_prefix('/') == Some(key))
}

impl Browser {
    pub fn listen(self, listener: TcpListener, key: &str) {
        let browser = Arc::new(self);
        for client in listener.incoming().flatten() {
            if Arc::strong_count(&browser) > 64 {
                continue;
            }
            let (browser, key) = (browser.clone(), key.to_owned());
            let _ = std::thread::Builder::new().spawn(move || browser.connect(client, &key));
        }
    }

    #[allow(clippy::result_large_err, reason = "the handshake callback returns an HTTP response")]
    fn connect(&self, mut client: TcpStream, key: &str) {
        let timeout = Some(Duration::from_secs(10));
        let _ = client.set_read_timeout(timeout);
        let _ = client.set_write_timeout(timeout);
        let _ = client.set_nodelay(true);
        let check = |request: &Request, response: Response| {
            if allowed(request, key) {
                Ok(response)
            } else {
                let mut refused = ErrorResponse::new(None);
                *refused.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
                Err(refused)
            }
        };
        let mut socket = match tungstenite::accept_hdr(&mut client, check) {
            Ok(socket) => socket,
            Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Protocol(_))) => {
                // An ordinary HTTP request never reaches the upgrade callback.
                let _ = client.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                return;
            }
            Err(_) => return,
        };
        let _ = socket.get_ref().set_read_timeout(None);
        let mut connection = Connection::new(self);
        while let Ok(message) = socket.read() {
            if message.is_close() {
                let _ = socket.flush();
                break;
            }
            if let Message::Text(text) = message {
                let Ok(request) = serde_json::from_str::<Value>(&text) else { break };
                if connection.answer(&request, &mut socket).is_err() {
                    break;
                }
            }
        }
    }

    fn call(&self, message: Value) -> io::Result<()> {
        if serde_json::to_vec(&message)?.len() > 1024 * 1024 - 64 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let (reply, answer) = mpsc::channel();
        self.send.send(Call { message, reply }).map_err(|_| io::ErrorKind::BrokenPipe)?;
        self.main.unpark();
        answer.recv_timeout(Duration::from_secs(35)).map_err(|error| match error {
            mpsc::RecvTimeoutError::Timeout => io::ErrorKind::TimedOut,
            mpsc::RecvTimeoutError::Disconnected => io::ErrorKind::BrokenPipe,
        })?
    }
}

// Keep the original handles. Not even a replacement of a file by the guest can direct a read elsewhere.
struct Slot {
    path: PathBuf,
    file: Option<File>,
}

impl Slot {
    fn new(browser: &Browser) -> io::Result<Self> {
        let path = browser.frames.join(random()?);
        let file = File::options().read(true).write(true).create_new(true).open(&path)?;
        Ok(Self { path, file: Some(file) })
    }

    fn file(&mut self) -> &mut File {
        self.file.as_mut().expect("open until dropped")
    }

    fn read(&mut self) -> io::Result<Vec<u8>> {
        const LIMIT: u64 = 256 * 1024 * 1024;
        let mut bytes = Vec::new();
        self.file().take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(bytes)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = fs::remove_file(&self.path);
    }
}

struct Target {
    context: String,
    attached: bool,
    events: bool,
    transparent: bool,
}

struct Connection<'a> {
    browser: &'a Browser,
    contexts: HashMap<String, u32>,
    targets: HashMap<String, Target>,
    streams: HashMap<String, (String, Slot)>,
}

fn text(value: &Value) -> io::Result<&str> {
    value.as_str().ok_or(io::ErrorKind::InvalidInput.into())
}

const WRITE: &str = "((html) => { document.open(); document.write(html); document.close(); })(";

fn expression(source: &str) -> io::Result<(String, bool)> {
    let Some(arg) = source.strip_prefix(WRITE).and_then(|s| s.strip_suffix(')')) else { return Ok((source.to_owned(), false)) };
    let html: String = serde_json::from_str(arg)?;
    Ok((format!("{WRITE}{})", json!(files::rewrite(&html))), true))
}

impl<'a> Connection<'a> {
    fn new(browser: &'a Browser) -> Self {
        Self { browser, contexts: HashMap::new(), targets: HashMap::new(), streams: HashMap::new() }
    }

    fn answer(&mut self, request: &Value, socket: &mut WebSocket<&mut TcpStream>) -> tungstenite::Result<()> {
        let session = &request["sessionId"];
        let mut reply = json!({"id":request["id"]});
        if !session.is_null() {
            reply["sessionId"] = session.clone();
        }
        let mut events = Vec::new();
        match self.dispatch(request, &mut events) {
            Ok(value) => reply["result"] = value,
            Err(error) => {
                let code = if error.kind() == io::ErrorKind::Unsupported { -32601 } else { -32000 };
                reply["error"] = json!({"code":code,"message":error.to_string()});
            }
        }
        for params in events {
            let event = json!({"method":"Page.lifecycleEvent","sessionId":session,"params":params});
            socket.send(Message::text(event.to_string()))?;
        }
        socket.send(Message::text(reply.to_string()))
    }

    fn dispose(&mut self, context: &str) -> io::Result<Value> {
        let container = self.contexts.remove(context).ok_or(io::ErrorKind::NotFound)?;
        self.browser.documents.remove(context);
        self.targets.retain(|_, t| t.context != context);
        self.streams.retain(|_, (session, _)| self.targets.contains_key(session));
        self.browser.call(json!({"type":"dispose","container":container}))?;
        Ok(json!({}))
    }

    fn dispatch(&mut self, request: &Value, events: &mut Vec<Value>) -> io::Result<Value> {
        static NEXT: AtomicU32 = AtomicU32::new(100);
        let method = text(&request["method"])?;
        let params = &request["params"];
        let missing = io::ErrorKind::NotFound;
        match method {
            "Target.createBrowserContext" => {
                let context = random()?;
                self.browser.documents.blank(&context)?;
                self.contexts.insert(context.clone(), NEXT.fetch_add(1, Ordering::Relaxed));
                return Ok(json!({"browserContextId":context}));
            }
            "Target.disposeBrowserContext" => return self.dispose(text(&params["browserContextId"])?),
            "Target.createTarget" => {
                let context = text(&params["browserContextId"])?;
                let container = self.contexts.get(context).ok_or(missing)?;
                if params["url"] != "about:blank" {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                let target = random()?;
                self.browser.call(json!({"type":"create","target":target,"container":container,"key":context}))?;
                self.targets.insert(target.clone(), Target { context: context.into(), attached: false, events: false, transparent: false });
                return Ok(json!({"targetId":target}));
            }
            "Target.attachToTarget" => {
                let id = text(&params["targetId"])?;
                self.targets.get_mut(id).ok_or(missing)?.attached = true;
                return Ok(json!({"sessionId":id}));
            }
            "Target.closeTarget" => {
                let target = text(&params["targetId"])?;
                self.targets.remove(target).ok_or(missing)?;
                self.streams.retain(|_, (session, _)| session != target);
                self.browser.call(json!({"type":"close","target":target}))?;
                return Ok(json!({"success":true}));
            }
            "Page.enable"
            | "Page.setLifecycleEventsEnabled"
            | "Page.getFrameTree"
            | "Page.navigate"
            | "Page.captureScreenshot"
            | "Page.printToPDF"
            | "Emulation.setDeviceMetricsOverride"
            | "Emulation.setTouchEmulationEnabled"
            | "Emulation.setEmulatedMedia"
            | "Emulation.setDefaultBackgroundColorOverride"
            | "Runtime.evaluate"
            | "IO.read"
            | "IO.close" => {}
            _ => return Err(io::Error::new(io::ErrorKind::Unsupported, "Method not found")),
        }
        let id = text(&request["sessionId"])?;
        let target = self.targets.get_mut(id).filter(|t| t.attached).ok_or(missing)?;
        let mut call = json!({"type":method,"target":id});
        let browser = self.browser;
        match method {
            "Page.enable" | "Emulation.setTouchEmulationEnabled" => {}
            "Page.setLifecycleEventsEnabled" => target.events = params["enabled"] == true,
            "Page.getFrameTree" => return Ok(json!({"frameTree":{"frame":{"id":id}}})),
            "Page.navigate" => {
                let url = text(&params["url"])?;
                call["url"] = if url == "about:blank" { json!(url) } else { json!(browser.documents.register(&target.context, url)?) };
                browser.call(call)?;
                let loader = random()?;
                if target.events {
                    for name in ["DOMContentLoaded", "load"] {
                        events.push(json!({"name":name,"loaderId":loader,"frameId":id}));
                    }
                }
                return Ok(json!({"frameId":id,"loaderId":loader}));
            }
            "Emulation.setDefaultBackgroundColorOverride" => target.transparent = params["color"]["a"].as_f64() == Some(0.),
            "Runtime.evaluate" => {
                let (source, write) = expression(text(&params["expression"])?)?;
                let mut input = Slot::new(browser)?;
                input.file().write_all(source.as_bytes())?;
                let mut output = Slot::new(browser)?;
                call["input"] = json!(input.path);
                call["output"] = json!(output.path);
                call["write"] = json!(write);
                browser.call(call)?;
                let bytes = output.read()?;
                let answer = files::restore(std::str::from_utf8(&bytes).map_err(io::Error::other)?);
                let result: Value = serde_json::from_str(&answer)?;
                if write && target.events && result.get("exceptionDetails").is_none() {
                    events.push(json!({"name":"load","frameId":id}));
                }
                return Ok(result);
            }
            "Page.captureScreenshot" => {
                let mut output = Slot::new(browser)?;
                call["clip"] = params["clip"].clone();
                call["transparent"] = json!(target.transparent);
                call["output"] = json!(output.path);
                browser.call(call)?;
                return Ok(json!({"data":STANDARD.encode(picture::png(output.file())?)}));
            }
            "Page.printToPDF" => {
                let output = Slot::new(browser)?;
                call["params"] = params.clone();
                call["output"] = json!(output.path);
                browser.call(call)?;
                let handle = random()?;
                self.streams.insert(handle.clone(), (id.into(), output));
                return Ok(json!({"stream":handle}));
            }
            "IO.read" | "IO.close" => {
                let handle = text(&params["handle"])?;
                let (_, output) = self.streams.get_mut(handle).filter(|(session, _)| session == id).ok_or(missing)?;
                if method == "IO.close" {
                    self.streams.remove(handle);
                } else {
                    let mut bytes = Vec::new();
                    output.file().take(512 * 1024).read_to_end(&mut bytes)?;
                    return Ok(json!({"base64Encoded":true,"data":STANDARD.encode(&bytes),"eof":bytes.len()<512*1024}));
                }
            }
            _ => {
                call["params"] = params.clone();
                browser.call(call)?;
            }
        }
        Ok(json!({}))
    }
}

impl Drop for Connection<'_> {
    fn drop(&mut self) {
        for context in self.contexts.keys().cloned().collect::<Vec<_>>() {
            let _ = self.dispose(&context);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_whole_key_names_a_socket() {
        let key = random().unwrap();
        assert_eq!(key.len(), 64);
        assert_ne!(key, random().unwrap());
        for suffix in ["", "?", "/", "1"] {
            let request = Request::builder().uri(format!("/{key}{suffix}")).body(()).unwrap();
            assert_eq!(allowed(&request, &key), suffix.is_empty());
        }
    }

    #[test]
    fn another_method_never_reaches_gecko() {
        let (send, calls) = mpsc::sync_channel(1);
        let browser = Browser { documents: Arc::default(), frames: PathBuf::new(), send, main: std::thread::current() };
        let error = Connection::new(&browser).dispatch(&json!({"method":"Browser.close"}), &mut vec![]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        assert!(calls.try_recv().is_err());
    }
}
