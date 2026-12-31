//! Native messaging owns stdout. Neither the discovery socket nor the handshake on the second socket is ever relayed.
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use mixdog_app_protocol::v2::browser_link::*;
use mixdog_app_server_client::discovery::{Discovery, Endpoint, discovery_path};
use mixdog_app_server_client::ws::{FixedEndpoint, WsConnector};
use mixdog_app_server_client::{Connector, Target, TransportEvent, TransportHalves};
use mixdog_rt::time::{sleep, timeout};
use serde_json::{Value, json};
use tokio::sync::mpsc;

const MAX: usize = 1024 * 1024;
const ABSENT: &str = "absent";
const OLD: &str = "outdated";
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn caller(args: &[OsString]) -> Option<Result<bool, ()>> {
    if let Some(origin) = args.iter().filter_map(|s| s.to_str()).find(|s| s.starts_with("chrome-extension://")) {
        return Some(IDS.chrome.iter().any(|id| origin == format!("chrome-extension://{id}/")).then_some(false).ok_or(()));
    }
    let [manifest, id, ..] = args else { return None };
    let path = Path::new(manifest);
    if path.file_name()? == "dev.dkk115.coy.json" || (path.file_name()? == "firefox.json" && path.parent()?.ends_with("browser-link")) {
        return Some(IDS.firefox.iter().any(|allowed| id == *allowed).then_some(true).ok_or(()));
    }
    None
}

fn read(input: &mut impl Read) -> Option<String> {
    let mut length = [0; 4];
    input.read_exact(&mut length).ok()?;
    let size = u32::from_ne_bytes(length) as usize;
    if !(1..=64 * MAX).contains(&size) {
        return None;
    }
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

fn write(out: &mut impl Write, text: &str) -> io::Result<()> {
    if text.len() > MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    out.write_all(&(text.len() as u32).to_ne_bytes())?;
    out.write_all(text.as_bytes())?;
    out.flush()
}

async fn rpc(socket: &mut TransportHalves, id: u32, method: &str, params: Value) -> Result<Value, &'static str> {
    socket.writer.send(json!({"id":id,"method":method,"params":params}).to_string()).await.map_err(|_| ABSENT)?;
    while let TransportEvent::Frame(text) = socket.reader.recv().await {
        let message: Value = serde_json::from_str(&text).map_err(|_| OLD)?;
        if message["id"] != id || message.get("method").is_some() {
            continue;
        }
        if let Some(result) = message.get("result") {
            return Ok(result.clone());
        }
        return Err(if message["error"]["data"]["code"] == "off" { "off" } else { OLD });
    }
    Err(ABSENT)
}

async fn open(endpoint: Endpoint, browser: bool) -> Result<TransportHalves, &'static str> {
    let mut socket = WsConnector::new(Arc::new(FixedEndpoint(endpoint))).open(&Target { id: "local".into() }).await.map_err(|_| ABSENT)?;
    let mut params = json!({"clientInfo":{"name":"coy-browser","kind":"cli","version":VERSION}});
    if browser {
        params["capabilities"] = json!({"host":{"browserEngine":{"version":1,"features":[]}}});
    }
    rpc(&mut socket, 1, "initialize", params).await?;
    socket.writer.send(json!({"method":"initialized"}).to_string()).await.map_err(|_| ABSENT)?;
    Ok(socket)
}

async fn join(hello: &BrowserLinkJoinParams) -> Result<TransportHalves, &'static str> {
    let discovery = Discovery::read(&discovery_path()).map_err(|_| ABSENT)?;
    let mut client = open(discovery.rpc_endpoint().map_err(|_| ABSENT)?, false).await?;
    let answer = rpc(&mut client, 2, "browser/link/join", json!(hello)).await?;
    drop(client);
    let ticket: BrowserLinkJoinResult = serde_json::from_value(answer).map_err(|_| OLD)?;
    let port = ticket.endpoint.strip_prefix("ws://127.0.0.1:").and_then(|s| s.strip_suffix("/rpc")).and_then(|p| p.parse().ok()).ok_or(OLD)?;
    let mut socket = open(Endpoint { port, token: ticket.token }, true).await?;
    rpc(&mut socket, 2, "host/claim", json!({"hostId":ticket.host_id,"serves":REQUESTS})).await?;
    Ok(socket)
}

fn state(next: &str) -> io::Result<()> {
    write(&mut io::stdout().lock(), &json!({"jsonrpc":"2.0","method":"link/state","params":{"coy":next}}).to_string())
}

/// Whether the browser would start another program by now: that of the version which an update has brought.
fn replaced(registration: &Path) -> bool {
    replaced_program(registration, std::env::current_exe())
}

fn replaced_program(registration: &Path, own: io::Result<std::path::PathBuf>) -> bool {
    let registered = std::fs::read(registration).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let program = registered.and_then(|doc| std::fs::canonicalize(doc["path"].as_str()?).ok());
    let Some(program) = program else { return false };
    match own.and_then(std::fs::canonicalize) {
        Ok(own) => program != own,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

async fn relay(hello: BrowserLinkJoinParams, registration: Option<&Path>, mut input: mpsc::Receiver<String>) -> io::Result<()> {
    let mut last = "";
    loop {
        let attempt = timeout(Duration::from_secs(5), join(&hello)).await.unwrap_or(Err(ABSENT));
        // The port may have queued messages while the core was unavailable or a handshake was in flight.
        while input.try_recv().is_ok() {}
        let next = attempt.as_ref().err().copied().unwrap_or("ready");
        if next != last {
            state(next)?;
            last = next;
        }
        // The new core takes no program of an older version. Firefox has this one for as long as it runs, so it makes way.
        if next == OLD && registration.is_some_and(replaced) {
            return Ok(());
        }
        if let Ok(mut socket) = attempt {
            loop {
                tokio::select! {
                    text=input.recv()=>{
                        let Some(text)=text else {return Ok(())};
                        if socket.writer.send(text).await.is_err(){break;}
                    }
                    frame=socket.reader.recv()=>{
                        let TransportEvent::Frame(text)=frame else {break};
                        if text.len()<=MAX {write(&mut io::stdout().lock(),&text)?;} else {
                            let id=serde_json::from_str::<Value>(&text)?["id"].take();
                            let error=json!({"id":id,"error":{"code":-32000,"message":"Message exceeds the browser's 1 MiB limit."}});
                            if socket.writer.send(error.to_string()).await.is_err(){break;}
                        }
                    }
                }
            }
            state(ABSENT)?;
            last = ABSENT;
        }
        // Nothing the browser sent for a dead connection may reach a new one.
        let retry = sleep(Duration::from_secs(2));
        tokio::pin!(retry);
        loop {
            tokio::select! {()=&mut retry=>break, msg=input.recv()=>if msg.is_none(){return Ok(())}}
        }
    }
}

pub fn run(args: &[OsString]) -> Option<i32> {
    let Ok(firefox) = caller(args)? else { return Some(1) };
    let Some(frame) = read(&mut io::stdin().lock()) else { return Some(0) };
    let Ok(msg) = serde_json::from_str::<Value>(&frame) else { return Some(1) };
    if msg["method"] != "link/hello" || msg.get("id").is_some() {
        return Some(1);
    }
    let Ok(hello) = serde_json::from_value::<BrowserLinkJoinParams>(msg["params"].clone()) else { return Some(1) };
    if (hello.browser == Browser::Firefox) != firefox {
        return Some(1);
    }
    if hello.protocol != PROTOCOL {
        let _ = state(OLD);
        return Some(0);
    }
    let (tx, rx) = mpsc::channel(8);
    // A blocking read on a runtime worker would keep the port alive during shutdown. EOF must also interrupt a pending dial.
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        while let Some(text) = read(&mut input) {
            if tx.blocking_send(text).is_err() {
                return;
            }
        }
        std::process::exit(0);
    });
    // Firefox names the registration that it has started this program from. Chrome does not, and ends it with each share.
    let registration = args.first().filter(|_| firefox).map(Path::new);
    if let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
        let _ = rt.block_on(relay(hello, registration, rx));
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_frames_count_bytes_and_never_truncate() {
        let mut buf = Vec::new();
        write(&mut buf, "한").unwrap();
        assert_eq!(buf[..4], 3u32.to_ne_bytes());
        assert_eq!(read(&mut buf.as_slice()).unwrap(), "한");
        assert!(read(&mut &buf[..6]).is_none());
        assert!(write(&mut buf, &"x".repeat(MAX + 1)).is_err());
        assert_eq!(buf.len(), 7);
    }
    #[test]
    fn a_removed_program_makes_way_for_an_installed_update() {
        let dir = tempfile::tempdir().unwrap();
        let registration = dir.path().join("firefox.json");
        let newer = dir.path().join("new");
        let gone = dir.path().join("old");
        std::fs::write(&registration, json!({"path":newer}).to_string()).unwrap();
        assert!(!replaced_program(&registration, Ok(gone.clone())));
        std::fs::write(newer, "").unwrap();
        assert!(replaced_program(&registration, Ok(gone)));
    }

    #[test]
    fn a_program_makes_way_only_for_another_one_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let registration = dir.path().join("firefox.json");
        let newer = dir.path().join("coy");
        std::fs::write(&newer, "").unwrap();
        for (program, makes_way) in [(newer, true), (std::env::current_exe().unwrap(), false), (dir.path().join("gone"), false)] {
            std::fs::write(&registration, json!({"path":program}).to_string()).unwrap();
            assert_eq!(replaced(&registration), makes_way);
        }
        assert!(!replaced(&dir.path().join("no registration")));
    }
    #[test]
    fn invalid_ids_do_not_fall_through_to_the_cli() {
        assert_eq!(caller(&["chrome-extension://other/".into()]), Some(Err(())));
        assert_eq!(caller(&[format!("chrome-extension://{}/", IDS.chrome[0]).into()]), Some(Ok(false)));
        assert_eq!(caller(&["dev.dkk115.coy.json".into(), IDS.firefox[0].into()]), Some(Ok(true)));
        assert_eq!(caller(&["dev.dkk115.coy.json".into(), "other".into()]), Some(Err(())));
        assert_eq!(caller(&["--help".into()]), None);
    }
}
