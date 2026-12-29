//! A desktop gets a page of the engine host through the real server: real sockets, the real claim table and method table, and the
//! real supervisor. The engine is a client that connects as `coy-engine` does, from nothing but the line it was started with. So does
//! the page that has taken it over, in the last test.
//!
//! The core behind the server is the mock with this one service (a composed core needs a database). The clock is the real one, so
//! what takes time is tested in `src/engine_process/tests.rs`.

use std::net::SocketAddr;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;

use futures::SinkExt;
use futures::StreamExt;
use mixdog_app_protocol::CLIENT_METHODS;
use mixdog_app_protocol::limits::Limits;
use mixdog_app_protocol::v1::CapabilityState;
use mixdog_app_protocol::v1::ServerCapabilities;
use mixdog_app_server::AppServer;
use mixdog_app_server::Outgoing;
use mixdog_app_server::ServerConfig;
use mixdog_app_server::VersionOrder;
use mixdog_app_server_daemon::browser_engine_service::ClaimantProbe;
use mixdog_app_server_daemon::compose_browser_engine::OutgoingClaimants;
use mixdog_app_server_daemon::compose_mcp::BridgeFeatures;
use mixdog_app_server_daemon::connection_close::ConnectionOwner;
use mixdog_app_server_daemon::engine_process::CoreDoor;
use mixdog_app_server_daemon::engine_process::EngineSupervisor;
use mixdog_app_server_daemon::engine_process::Launcher;
use mixdog_app_server_daemon::engine_process::StartLine;
use mixdog_app_server_daemon::engine_process::Started;
use mixdog_app_server_daemon::late_lifecycle::LateLifecycle;
use mixdog_app_server_daemon::lifecycle::ClientGrace;
use mixdog_app_server_daemon::lifecycle::testing::Fixture;
use mixdog_app_server_daemon::lifecycle::testing::ManualTimer;
use mixdog_app_server_daemon::lifecycle::testing::fixture_with_grace;
use mixdog_app_server_daemon::mcp_surface::ToolBridges;
use mixdog_app_server_daemon::server::Running;
use mixdog_app_server_daemon::sign_ins::SignIns;
use mixdog_app_server_transport::ConnectionHub;
use mixdog_app_server_transport::websocket::BearerAuth;
use mixdog_app_server_transport::websocket::EngineTokens;
use mixdog_app_server_transport::websocket::ListenerOrigin;
use mixdog_app_server_transport::websocket::WINDOW_HEADER;
use mixdog_app_server_transport::websocket::WebSocketListener;
use mixdog_core_api::CoreHandle;
use mixdog_core_api::CoreState;
use mixdog_core_api::DomainService;
use mixdog_core_api::FeedSource;
use mixdog_core_api::HostCapability;
use mixdog_core_api::HostChannel;
use mixdog_core_api::HostMediaSink;
use mixdog_core_api::OpIndex;
use mixdog_core_api::ThreadDirectory;
use mixdog_core_api::call::WindowRole;
use mixdog_core_api::call::WindowScope;
use mixdog_core_api::handle::RequestGuard;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::FeedId;
use mixdog_core_api::ids::Method;
use mixdog_core_api::mock::MockCore;
use mixdog_core_api::mock::MockLimits;
use mixdog_core_config::config::desktop_settings;
use mixdog_protocol::ConnectionKind;
use mixdog_protocol::Origin;
use serde_json::Value;
use serde_json::json;
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const TOKEN: &str = "engine-host-token";
const WAIT: Duration = Duration::from_secs(10);
const ATTACH: &str = "browser/surface/attach";
const CLOSE: &str = "browser/surface/close";
const HOST_ATTACH: &str = "host/browser/surface/attach";

/// The mock with the engine's supervisor and the count of the clients that keep a core running.
struct Core {
    mock: MockCore,
    engine: Arc<EngineSupervisor>,
    clients: Arc<LateLifecycle>,
    deferred_close: Arc<std::sync::Mutex<Option<Vec<ConnectionId>>>>,
    notifications: Arc<std::sync::OnceLock<mixdog_app_server_daemon::browser_engine_service::BrowserEngineService>>,
    sign_ins: Arc<std::sync::OnceLock<Arc<SignIns>>>,
}

impl CoreHandle for Core {
    fn threads(&self) -> &dyn ThreadDirectory {
        self.mock.threads()
    }

    fn app_feed(&self) -> Arc<dyn FeedSource> {
        self.mock.app_feed()
    }

    fn scoped_feed(&self, id: &FeedId) -> Option<Arc<dyn FeedSource>> {
        self.mock.scoped_feed(id)
    }

    fn ops(&self) -> &dyn OpIndex {
        self.mock.ops()
    }

    fn domain_for(&self, method: &str) -> Option<&dyn DomainService> {
        if let Some(service) = self.notifications.get()
            && service.methods().contains(&method)
        {
            return Some(service);
        }
        if let Some(service) = self.sign_ins.get()
            && service.methods().contains(&method)
        {
            return Some(service.as_ref());
        }
        if self.engine.methods().contains(&method) { Some(self.engine.as_ref()) } else { self.mock.domain_for(method) }
    }

    fn host_media(&self) -> &dyn HostMediaSink {
        self.mock.host_media()
    }

    fn lifecycle(&self) -> watch::Receiver<CoreState> {
        self.mock.lifecycle()
    }

    fn connection_closed(&self, connection: ConnectionId) {
        if let Some(queue) = self.deferred_close.lock().unwrap().as_mut() {
            queue.push(connection);
        } else {
            self.engine.connection_closed(connection);
        }
        self.clients.client_closed(connection);
        self.mock.connection_closed(connection);
    }

    fn connection_opened(&self, connection: ConnectionId, origin: Origin, device: &str, kind: ConnectionKind) -> String {
        self.clients.client_opened(connection, origin, kind).unwrap();
        self.mock.connection_opened(connection, origin, device, kind)
    }

    fn request_started(&self, method: &str, params: &Value) -> RequestGuard {
        self.mock.request_started(method, params)
    }
}

/// Starts engines that are tasks of this process. One that is `handed_over` does nothing by itself: the test speaks for it.
#[derive(Default)]
struct Engines {
    lines: Mutex<Vec<StartLine>>,
    handed_over: AtomicBool,
}

struct Engine {
    task: JoinHandle<()>,
    gone: watch::Receiver<bool>,
}

#[async_trait::async_trait]
impl Started for Engine {
    async fn ended(&mut self) -> String {
        // An aborted task drops its sender.
        let _ = self.gone.wait_for(|gone| *gone).await;
        "the engine's last words".to_owned()
    }

    fn went_well(&self) -> bool {
        *self.gone.borrow()
    }

    fn kill(&self) {
        self.task.abort();
    }
}

#[async_trait::async_trait]
impl Launcher for Engines {
    async fn find(&self) -> Option<PathBuf> {
        Some(PathBuf::from("coy-engine"))
    }

    async fn throw_away(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }

    async fn start(&self, _: &Path, line: StartLine) -> Result<Box<dyn Started>, String> {
        self.lines.lock().unwrap().push(line.clone());
        let (tell, gone) = watch::channel(false);
        let handed_over = self.handed_over.load(Ordering::SeqCst);
        let task = tokio::spawn(async move {
            if handed_over {
                std::future::pending::<()>().await;
            }
            // What the program gets is JSON.
            engine(&serde_json::to_value(line).unwrap()).await;
            tell.send_replace(true);
        });
        Ok(Box::new(Engine { task, gone }))
    }
}

/// An engine host: it claims, opens a page for each request, and ends with its connection. `http://localhost/crash` ends it at once. It is
/// asked for the pages of its own kind alone.
async fn engine(line: &Value) {
    let mut core = Client::engine(line).await;
    let mut serves = vec![HOST_ATTACH];
    if line["shows"] != json!("here") {
        serves.extend(["host/browser/signIns/put", "host/browser/signIns/forget"]);
    }
    let claimed = core.call("host/claim", json!({ "hostId": line["hostId"], "serves": serves })).await;
    assert_eq!(claimed["result"], json!({}));
    let (asked_as, called) = if line["shows"] == json!("web") { (json!("web"), "web") } else { (Value::Null, "page") };
    let mut pages = 0;
    while let Some(frame) = core.next().await {
        if frame["method"] == json!("host/browser/signIns/put") {
            let put = frame["params"]["cookies"].as_array().unwrap().len();
            core.send(json!({ "id": frame["id"], "result": { "put": put } })).await;
        } else if frame["method"] == json!("host/browser/signIns/forget") {
            core.send(json!({ "id": frame["id"], "result": {} })).await;
        }
        if frame["method"] != json!(HOST_ATTACH) {
            continue;
        }
        assert_eq!(frame["params"]["engine"], asked_as);
        if frame["params"]["url"] == json!("http://localhost/crash") {
            return;
        }
        pages += 1;
        core.send(json!({ "method": "host/browser/pages", "params": { "count": pages } })).await;
        let page = json!({ "pageId": format!("{called}-{pages}"), "address": "127.0.0.1:4000", "token": format!("one-time-{pages}") });
        core.send(json!({ "id": frame["id"], "result": page })).await;
    }
}

struct Harness {
    local: SocketAddr,
    ssh: SocketAddr,
    outgoing: Arc<Outgoing>,
    engine: Arc<EngineSupervisor>,
    engines: Arc<Engines>,
    lifecycle: Fixture,
    grace: Arc<ManualTimer>,
    deferred_close: Arc<std::sync::Mutex<Option<Vec<ConnectionId>>>>,
    notifications: Arc<std::sync::OnceLock<mixdog_app_server_daemon::browser_engine_service::BrowserEngineService>>,
    sign_ins: Arc<std::sync::OnceLock<Arc<SignIns>>>,
}

impl Harness {
    async fn start() -> Self {
        mixdog_rt::testing::tokens();
        let grace = ManualTimer::new();
        let lifecycle = fixture_with_grace(ClientGrace { local: ClientGrace::NODE_LOCAL, remote: None }, grace.clone());
        lifecycle.lifecycle.set_serving().unwrap();
        let clients = Arc::new(LateLifecycle::default());
        clients.bind(lifecycle.lifecycle.clone()).unwrap();

        let outgoing = Outgoing::new();
        let engines = Arc::new(Engines::default());
        let door = Arc::new(CoreDoor::new(outgoing.clone()));
        let engine = EngineSupervisor::new(engines.clone(), door.clone(), Path::new("/data/engine"), &mixdog_rt::CancellationToken::new());
        engine.look().await;

        let notifications = Arc::new(std::sync::OnceLock::new());
        let sign_ins = Arc::new(std::sync::OnceLock::new());
        let deferred_close = Arc::default();
        let core = Arc::new(Core {
            deferred_close: Arc::clone(&deferred_close),
            notifications: notifications.clone(),
            sign_ins: sign_ins.clone(),
            mock: MockCore::new(&[], MockLimits::default()),
            engine: engine.clone(),
            clients,
        });
        let hub = ConnectionHub::new(Limits::default()).unwrap();
        let (origins, windows) = (hub.clone(), hub.clone());
        let server = AppServer::new(core, outgoing.clone(), Arc::new(move |id| origins.origin_of(id)), server_config(engine.capability())).unwrap();
        let window_of = move |id| {
            let origin = windows.connection_origin(id)?;
            Some(WindowScope { id: Arc::from(origin.window_id()?), role: WindowRole::Main })
        };
        assert!(server.set_window_of(Arc::new(window_of)).is_ok());
        let tokens = EngineTokens::new(hub.clone());
        let listen = async |auth, origin| WebSocketListener::bind("127.0.0.1:0".parse().unwrap(), hub.clone(), auth, origin).await.unwrap();
        let first = listen(BearerAuth::new(TOKEN).with_engines(tokens.clone()), ListenerOrigin::Loopback).await;
        let second = listen(BearerAuth::new(TOKEN), ListenerOrigin::SshTunnel).await;
        let (local, ssh) = (first.local_addr(), second.local_addr());
        door.open(local.port(), tokens, hub.clone());
        let running = Running { server, hub, outgoing: outgoing.clone() };
        tokio::spawn(async move { running.serve_transports(first, second).await });
        Self { local, ssh, outgoing, engine, engines, lifecycle, grace, notifications, sign_ins, deferred_close }
    }

    fn starts(&self) -> usize {
        self.engines.lines.lock().unwrap().len()
    }

    /// The line of the newest engine, once there are `starts`.
    async fn line(&self, starts: usize) -> Value {
        eventually("the start of an engine", || self.starts() == starts).await;
        serde_json::to_value(self.engines.lines.lock().unwrap().last().unwrap()).unwrap()
    }

    /// Whether an agent finds a browser: the feature its tools are listed by, the pane its commands go to and the lane.
    fn a_browser_is_there(&self) -> bool {
        let said = self.says_of_a_browser();
        assert!(said.iter().all(|yes| *yes == said[0]), "{said:?}");
        said[0]
    }

    /// The four are asked one after the other. While a connection goes, its end can fall between two of them.
    fn says_of_a_browser(&self) -> [bool; 4] {
        let settings = json!({ "desktop": { "browserControl": true } });
        let desktop = desktop_settings(settings.as_object().unwrap());
        let bridges = ToolBridges { pages: None, host: self.outgoing.clone(), desktop: Arc::new(move || desktop.clone()), computer: Arc::default() };
        [
            bridges.present("browser"),
            self.outgoing.serves(HostCapability::Browser),
            self.outgoing.serves(HostCapability::BrowserEngine),
            self.outgoing.serves_method(HostCapability::BrowserEngine, Method("host/browser/pages/resolve")),
        ]
    }
}

fn server_config(browser_engine: CapabilityState) -> ServerConfig {
    let available = || CapabilityState::Available;
    ServerConfig {
        user_agent: "engine-host-test".to_owned(),
        platform_family: std::env::consts::FAMILY.to_owned(),
        platform_os: std::env::consts::OS.to_owned(),
        server_version: mixdog_rt::app_version().to_owned(),
        server_build: "test".to_owned(),
        server_instance_id: "instance-1".to_owned(),
        defaults_separation: Default::default(),
        capabilities: ServerCapabilities {
            office: available(),
            js_skills: available(),
            browser: available(),
            computer: available(),
            voice: available(),
            remote: Default::default(),
            window_scope: 1,
            browser_gecko: browser_engine.clone(),
            browser_engine,
        },
        native_push: Arc::new(|| false),
        limits: Limits::default(),
        version_gate: Arc::new(|client| if client.version == mixdog_rt::app_version() { VersionOrder::Equal } else { VersionOrder::ClientOlder }),
    }
}

struct Client {
    socket: WebSocketStream<TcpStream>,
    calls: u64,
    /// The notifications and the last request that came while it waited for an answer.
    heard: Vec<String>,
    asked: Option<Value>,
}

impl Client {
    async fn dial(address: SocketAddr, token: &str, headers: &[(&'static str, &str)]) -> Self {
        Self::try_dial(address, token, headers).await.unwrap()
    }

    /// The error is the status of the refusal.
    async fn try_dial(address: SocketAddr, token: &str, headers: &[(&'static str, &str)]) -> Result<Self, u16> {
        let mut request = format!("ws://{address}/rpc").into_client_request().unwrap();
        request.headers_mut().insert("authorization", format!("Bearer {token}").parse().unwrap());
        for (name, value) in headers {
            request.headers_mut().insert(tokio_tungstenite::tungstenite::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
        }
        let tcp = TcpStream::connect(address).await.unwrap();
        match tokio_tungstenite::client_async(request, tcp).await {
            Ok((socket, _)) => Ok(Self { socket, calls: 0, heard: Vec::new(), asked: None }),
            Err(tokio_tungstenite::tungstenite::Error::Http(refused)) => Err(refused.status().as_u16()),
            Err(other) => panic!("{other}"),
        }
    }

    /// The connection of the engine that was started with `line`, let in and greeted.
    async fn engine(line: &Value) -> Self {
        let (address, token) = way_in(line);
        let mut core = Self::dial(address, &token, &[]).await;
        let client = json!({ "name": "coy-engine", "version": line["version"], "kind": "cli" });
        let declared = json!({ "host": { "browserEngine": { "version": 1, "features": [] } } });
        let greeted = core.call("initialize", json!({ "clientInfo": client, "capabilities": declared })).await;
        assert_eq!(greeted["result"], json!({}), "it is told nothing of the core: {greeted}");
        core
    }

    /// A desktop's connection, and what the core said of the engine.
    async fn desktop(address: SocketAddr, headers: &[(&'static str, &str)], capabilities: Value) -> (Self, Value) {
        let mut client = Self::dial(address, TOKEN, headers).await;
        let info = json!({ "name": "coy", "version": mixdog_rt::app_version(), "kind": "desktop" });
        let answer = client.call("initialize", json!({ "clientInfo": info, "capabilities": capabilities })).await;
        (client, answer["result"]["capabilities"]["browserEngine"].clone())
    }

    async fn send(&mut self, frame: Value) {
        self.socket.send(Message::Text(frame.to_string().into())).await.unwrap();
    }

    /// The next frame, or `None` once the core closed the connection.
    async fn next(&mut self) -> Option<Value> {
        loop {
            match self.socket.next().await?.ok()? {
                Message::Text(text) => return Some(serde_json::from_str(text.as_str()).unwrap()),
                Message::Close(_) => return None,
                _ => {}
            }
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.calls += 1;
        let id = self.calls;
        self.send(json!({ "id": id, "method": method, "params": params })).await;
        let answered = async {
            loop {
                let frame = self.next().await.expect("the core closed the connection");
                match frame["method"].as_str() {
                    None if frame["id"] == json!(id) => return frame,
                    None => {}
                    Some(_) if frame.get("id").is_some() => self.asked = Some(frame),
                    Some(method) => self.heard.push(method.to_owned()),
                }
            }
        };
        mixdog_rt::time::timeout(WAIT, answered).await.expect("no answer")
    }
}

/// Where the line leads, and the token.
fn way_in(line: &Value) -> (SocketAddr, String) {
    let text = |key: &str| line[key].as_str().unwrap().to_owned();
    (text("endpoint").strip_prefix("ws://").unwrap().strip_suffix("/rpc").unwrap().parse().unwrap(), text("token"))
}

async fn eventually(what: &str, holds: impl Fn() -> bool) {
    let held = mixdog_rt::time::timeout(WAIT, async {
        while !holds() {
            mixdog_rt::time::sleep(Duration::from_millis(10)).await;
        }
    });
    held.await.unwrap_or_else(|_| panic!("never came: {what}"));
}

fn denied(answer: &Value, method: &str) -> bool {
    answer["error"]["data"]["reason"] == json!("permissionDenied") && answer["error"]["data"]["method"] == json!(method)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_desktop_gets_pages_of_one_engine_and_nobody_else_does() {
    let harness = Harness::start().await;
    let (mut desktop, said) = Client::desktop(harness.local, &[], json!({})).await;
    assert_eq!(said, json!({ "state": "available" }));
    let not_local = json!({ "state": "unavailable", "detail": "notLocal" });
    let (mut window, said) = Client::desktop(harness.local, &[(WINDOW_HEADER, "w-1")], json!({})).await;
    assert_eq!(said, not_local);
    let (mut remote, said) = Client::desktop(harness.ssh, &[], json!({})).await;
    assert_eq!(said, not_local);
    let wanted = json!({ "url": "http://localhost:3000/" });
    for client in [&mut window, &mut remote] {
        assert!(denied(&client.call(ATTACH, wanted.clone()).await, ATTACH));
        assert!(denied(&client.call(CLOSE, json!({ "pageId": "page-1" })).await, CLOSE));
    }
    assert_eq!(harness.starts(), 0, "nobody started it for them");

    let first = desktop.call(ATTACH, wanted.clone()).await;
    assert_eq!(first["result"], json!({ "pageId": "page-1", "address": "127.0.0.1:4000", "token": "one-time-1" }), "{first}");
    let second = desktop.call(ATTACH, wanted).await;
    assert_eq!(second["result"]["pageId"], json!("page-2"));
    assert_eq!(harness.starts(), 1);

    // It goes over a page. That page is not tried again, and the next one starts the engine anew.
    let crashed = desktop.call(ATTACH, json!({ "url": "http://localhost/crash" })).await;
    let data = &crashed["error"]["data"];
    assert_eq!((&data["domain"], &data["code"], &data["message"]), (&json!("browserEngine"), &json!("ended"), &json!("the engine's last words")), "{crashed}");
    assert_eq!(desktop.call(ATTACH, json!({ "url": "http://localhost/" })).await["result"]["pageId"], json!("page-1"));
    assert_eq!(harness.starts(), 2);
}

/// Both engines run at once, each with a claim of its own, and the end of one leaves the other's pages alone. A desktop says that a page is
/// gone, also of one that nobody knows.
#[tokio::test(flavor = "multi_thread")]
async fn the_web_comes_from_an_engine_of_its_own() {
    let harness = Harness::start().await;
    let (mut desktop, _) = Client::desktop(harness.local, &[], json!({})).await;
    let (here, web) = (json!({ "url": "http://localhost/" }), json!({ "url": "https://example.com/", "engine": "web" }));
    for (wanted, page) in [(&here, "page-1"), (&web, "web-1"), (&here, "page-2"), (&web, "web-2")] {
        let answer = desktop.call(ATTACH, wanted.clone()).await;
        assert_eq!(answer["result"]["pageId"], json!(page), "{answer}");
    }
    assert_eq!(harness.starts(), 2);
    let line = harness.line(2).await;
    assert_eq!((&line["shows"], &line["profile"]), (&json!("web"), &json!(Path::new("/data/engine").join("web").join("profile"))));

    for page in ["web-1", "web-1", "page-9"] {
        let answer = desktop.call(CLOSE, json!({ "pageId": page })).await;
        assert_eq!(answer["result"], json!({}), "{answer}");
    }
    let unnamed = desktop.call(CLOSE, json!({})).await;
    assert_eq!(unnamed["error"]["data"]["reason"], json!("invalidParams"), "{unnamed}");
    let nowhere = desktop.call(ATTACH, json!({ "url": "http://localhost/", "engine": "there" })).await;
    assert_eq!(nowhere["error"]["data"]["reason"], json!("invalidParams"), "{nowhere}");

    let crashed = desktop.call(ATTACH, json!({ "url": "http://localhost/crash", "engine": "web" })).await;
    assert_eq!(crashed["error"]["data"]["code"], json!("ended"), "{crashed}");
    assert_eq!(desktop.call(ATTACH, here).await["result"]["pageId"], json!("page-3"));
    assert_eq!(harness.starts(), 2);
    assert_eq!(desktop.call(ATTACH, web).await["result"]["pageId"], json!("web-1"));
    assert_eq!(harness.starts(), 3);
}

/// The engine is there, and to an agent, to the desktop's claim and to the core's own life it is as if it were not.
#[tokio::test(flavor = "multi_thread")]
async fn an_engine_changes_nothing_for_agents_and_keeps_no_core_running() {
    let harness = Harness::start().await;
    let (mut desktop, _) = Client::desktop(harness.local, &[], json!({})).await;
    assert!(!harness.a_browser_is_there());
    assert!(desktop.call(ATTACH, json!({ "url": "http://localhost/" })).await.get("result").is_some());
    assert!(!harness.a_browser_is_there(), "the engine shows pages to a person and drives none");

    // A desktop that brings a browser for agents, before and after the engine's claim, is the one that is asked.
    let declared = json!({ "host": { "browser": true, "browserEngine": { "version": 1 } } });
    let (mut host, _) = Client::desktop(harness.local, &[], declared).await;
    assert_eq!(host.call("host/claim", json!({ "hostId": "pc" })).await["result"], json!({}));
    assert!(harness.a_browser_is_there());
    let probe = OutgoingClaimants(harness.outgoing.clone());
    let lane: Vec<u64> = (1..=10).filter(|id| probe.is_claimant(ConnectionId(*id))).collect();
    assert_eq!(lane.len(), 1);
    assert!(desktop.call(ATTACH, json!({ "url": "http://localhost/" })).await.get("result").is_some(), "and the page is the engine's");
    drop(host);
    eventually("the end of the desktop's claim", || harness.says_of_a_browser() == [false; 4]).await;

    assert!(harness.grace.armed().is_empty(), "a desktop is here");
    drop(desktop);
    eventually("the core's leave after its last client", || !harness.grace.armed().is_empty()).await;
    harness.grace.advance(ClientGrace::NODE_LOCAL + Duration::from_secs(1));
    harness.lifecycle.recorder.wait_exit();

    harness.engine.stop().await;
    let (mut late, _) = Client::desktop(harness.local, &[], json!({})).await;
    let refused = late.call(ATTACH, json!({ "url": "http://localhost/" })).await;
    assert_eq!(refused["error"]["data"], json!({ "reason": "capabilityUnavailable", "capability": "browserEngine", "detail": "notServing" }), "{refused}");
    assert_eq!(harness.starts(), 1);
}

/// A page has taken the engine over. It has the token, knows this server's every method and speaks for the engine from its first word on.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_took_the_engine_over_gets_no_further_than_its_connection() {
    let harness = Harness::start().await;
    harness.engines.handed_over.store(true, Ordering::SeqCst);
    let (mut desktop, _) = Client::desktop(harness.local, &[], json!({ "approvalsInbox": true })).await;
    let asks = async |mut desktop: Client| {
        let answer = desktop.call(ATTACH, json!({ "url": "http://localhost/" })).await;
        (desktop, answer)
    };
    let asking = tokio::spawn(asks(desktop));
    let line = harness.line(1).await;
    let (address, token) = way_in(&line);
    assert_eq!((address, token.len()), (harness.local, 64));
    assert_ne!(token, TOKEN);

    // At the doors.
    assert_eq!(Client::try_dial(harness.ssh, &token, &[]).await.err(), Some(401));
    let mut engine = Client::engine(&line).await;
    for headers in [&[][..], &[(WINDOW_HEADER, "w-1")]] {
        assert_eq!(Client::try_dial(harness.local, &token, headers).await.err(), Some(401), "it is spent");
    }

    // Through the table, before the claim and after it.
    let claim = json!({ "hostId": line["hostId"], "serves": [HOST_ATTACH] });
    for claimed in [false, true] {
        if claimed {
            assert_eq!(engine.call("host/claim", claim.clone()).await["result"], json!({}));
        }
        for spec in CLIENT_METHODS {
            let answer = engine.call(spec.method, json!({ "threadId": "x", "hostId": line["hostId"], "opId": "x", "url": "http://localhost/" })).await;
            assert_eq!(answer["error"]["data"]["reason"], json!("permissionDenied"), "{}: {answer}", spec.method);
        }
    }
    assert_eq!(harness.starts(), 1, "it cannot ask for an engine");

    // What the desktop is told goes past it. The next thing it hears is the question for the page, whose answer the desktop gets.
    harness.outgoing.notify_local(Method("reach/pairing/updated"), &json!({ "code": "123456" }));
    let next = engine.call("thread/list", json!({})).await;
    assert_eq!(next["error"]["data"]["reason"], json!("permissionDenied"));
    let asked = engine.asked.take().expect("the question for the page came between");
    assert_eq!(asked["method"], json!(HOST_ATTACH));
    engine.send(json!({ "id": asked["id"], "result": { "pageId": "page-1", "address": "127.0.0.1:4000", "token": "one-time" } })).await;
    let answer;
    (desktop, answer) = asking.await.unwrap();
    assert_eq!(answer["result"]["pageId"], json!("page-1"), "{answer}");
    assert_eq!(desktop.heard, ["reach/pairing/updated"]);
    assert_eq!(engine.heard, Vec::<String>::new());

    // A picture ends the connection, and with it the engine, which is given a while. Its token does not come back.
    engine.socket.send(Message::Binary(vec![0; 64].into())).await.unwrap();
    assert_eq!(engine.next().await, None);
    let asking = tokio::spawn(asks(desktop));
    let line = harness.line(2).await;
    assert_eq!(Client::try_dial(harness.local, &token, &[]).await.err(), Some(401));

    // The next one lets the core go as if it were not there, also when it has not claimed, and goes with the core. Whoever holds on to
    // its connection is left with nothing.
    let mut engine = Client::engine(&line).await;
    assert!(harness.grace.armed().is_empty(), "a desktop is here");
    asking.abort();
    eventually("the core's leave after its last client", || !harness.grace.armed().is_empty()).await;
    harness.engine.stop().await;
    assert_eq!(mixdog_rt::time::timeout(WAIT, engine.next()).await.expect("the core closes it"), None);
    assert_eq!(Client::try_dial(harness.local, &way_in(&line).1, &[]).await.err(), Some(401));
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_page_claim_allows_only_named_requests() {
    let harness = Harness::start().await;
    harness.engines.handed_over.store(true, Ordering::SeqCst);
    let (mut desktop, _) = Client::desktop(harness.local, &[], json!({})).await;
    let asking = tokio::spawn(async move { desktop.call(ATTACH, json!({"url":"http://localhost/"})).await });
    let line = harness.line(1).await;
    let mut engine = Client::engine(&line).await;
    for refused in ["host/browser/cdp/send", "host/browser/cookies", "host/browser/pages/resolve"] {
        let claim = json!({"hostId":line["hostId"], "serves":[HOST_ATTACH,refused]});
        let reply = engine.call("host/claim", claim).await;
        assert_eq!(reply["error"]["data"]["reason"], "permissionDenied", "{reply}");
    }
    let claim = json!({"hostId":line["hostId"], "serves":[HOST_ATTACH,"host/browser/snapshot"]});
    let reply = engine.call("host/claim", claim).await;
    assert_eq!(reply["result"], json!({}), "{reply}");
    let id = harness.outgoing.engine_claimed(&mixdog_core_api::ids::HostId::from(line["hostId"].as_str().unwrap())).await;
    let refused = harness.outgoing.ask_engine(id, Method("host/browser/revision"), json!({"pageId":"absent"})).await;
    assert!(
        matches!(refused, Err(mixdog_core_api::HostError::Core(mixdog_core_api::CoreError::CapabilityUnavailable { detail, .. })) if &*detail == "unsupportedMethod")
    );
    let attach = engine.next().await.unwrap();
    engine.send(json!({"id":attach["id"],"result":{"pageId":"page","address":"local","token":"test"}})).await;
    asking.await.unwrap();
    harness.outgoing.notify_local(Method("serverRequest/resolved"), &json!({"requestId":"unrelated"}));
    let request = {
        let mut wait = std::pin::pin!(harness.outgoing.ask_engine(id, Method("host/browser/snapshot"), json!({"pageId":"page"})));
        tokio::select! {
            frame = engine.next() => frame.unwrap(),
            _ = &mut wait => panic!("the engine has not answered"),
        }
    };
    assert_eq!(request["method"], "host/browser/snapshot");
    let word = mixdog_rt::time::timeout(Duration::from_secs(2), engine.next()).await.expect("abandoned request").unwrap();
    assert_eq!(word["method"], "serverRequest/resolved");
    assert_eq!(word["params"]["requestId"], request["id"]);
    harness.engine.stop().await;
}

#[path = "agent_pages.rs"]
mod agent_pages;
#[path = "sign_ins.rs"]
mod sign_ins;
