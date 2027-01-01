//! A core small enough to look into: the gateway and the app server as the daemon puts them together, over the mock core.

use std::collections::HashMap;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::Weak;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use mixdog_app_protocol::limits::Limits;
use mixdog_app_protocol::v1::CapabilityState;
use mixdog_app_protocol::v1::ServerCapabilities;
use mixdog_app_server::AppServer;
use mixdog_app_server::Inbound;
use mixdog_app_server::Outgoing;
use mixdog_app_server::ServerConfig;
use mixdog_app_server::VersionOrder;
use mixdog_app_server_transport::AcceptedConnection;
use mixdog_app_server_transport::ConnectionHub;
use mixdog_app_server_transport::Transport as _;
use mixdog_app_server_transport::websocket::BearerAuth;
use mixdog_app_server_transport::websocket::ListenerOrigin;
use mixdog_app_server_transport::websocket::WebSocketListener;
use mixdog_core_api::CoreError;
use mixdog_core_api::CoreHandle;
use mixdog_core_api::CoreState;
use mixdog_core_api::FeedSource;
use mixdog_core_api::Reply;
use mixdog_core_api::call::CallContext;
use mixdog_core_api::handle::RequestGuard;
use mixdog_core_api::host::HostMediaSink;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::FeedId;
use mixdog_core_api::ids::OpId;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_api::mock::MockCore;
use mixdog_core_api::mock::MockLimits;
use mixdog_core_api::ops::OpIndex;
use mixdog_core_api::ops::OpScope;
use mixdog_core_api::ops::OpStatus;
use mixdog_core_api::service::DomainService;
use mixdog_core_api::thread::ThreadDirectory;
use mixdog_reach::FilesStream;
use mixdog_reach::Gateway;
use mixdog_reach::GatewayIn;
use mixdog_reach::Options;
use mixdog_reach::PageStream;
use mixdog_reach::PairingUpdate;
use mixdog_reach::ReachState;
use mixdog_reach::Settings;
use mixdog_reach::screen::stand_in::StandIn;
use mixdog_reach::screen::stand_in::StandInScreen;
use mixdog_reach_wire::KeyDigest;
use mixdog_reach_wire::Signer as _;
use mixdog_reach_wire::SoftwareKey;
use mixdog_secrets::MemoryStore;
use mixdog_secrets::SecretStore;
use serde_json::Value;
use serde_json::json;
use tokio::sync::mpsc;
use tokio::sync::watch;

pub const VERSION: &str = "1.5.8";
const TOKEN: &str = "the-desktops-token";

/// The operations the core was given, each with the caller it belongs to: what `mixdog-core-base` keeps durably.
#[derive(Default)]
pub struct Ops(Mutex<HashMap<OpId, Option<Arc<str>>>>);

#[async_trait]
impl OpIndex for Ops {
    async fn status(&self, _: &OpScope, ids: &[OpId], _: bool, ctx: &CallContext) -> Result<Vec<OpStatus>, CoreError> {
        let kept = self.0.lock().unwrap();
        let of = |id: &OpId| match kept.get(id) {
            None => Ok(OpStatus::NotApplied),
            Some(owner) if owner.is_some() && *owner == ctx.replay_principal => Ok(OpStatus::InProgress),
            Some(_) => Err(CoreError::PermissionDenied { method: "op/status".into(), origin: ctx.origin }),
        };
        ids.iter().map(of).collect()
    }
}

/// The mock core with the operations above, which tells the gateway when a connection has initialized.
struct Handle {
    mock: Arc<MockCore>,
    ops: Arc<Ops>,
    gateway: Arc<OnceLock<Weak<Gateway>>>,
}

impl CoreHandle for Handle {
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
        &*self.ops
    }

    fn domain_for(&self, method: &str) -> Option<&dyn DomainService> {
        self.mock.domain_for(method)
    }

    fn host_media(&self) -> &dyn HostMediaSink {
        self.mock.host_media()
    }

    fn lifecycle(&self) -> watch::Receiver<CoreState> {
        self.mock.lifecycle()
    }

    fn connection_closed(&self, connection: ConnectionId) {
        self.mock.connection_closed(connection);
    }

    fn connection_opened(&self, connection: ConnectionId, origin: mixdog_protocol::Origin, device: &str, kind: mixdog_protocol::ConnectionKind) -> String {
        if let Some(gateway) = self.gateway.get().and_then(Weak::upgrade) {
            gateway.initialized(connection);
        }
        self.mock.connection_opened(connection, origin, device, kind)
    }

    fn request_started(&self, method: &str, params: &Value) -> RequestGuard {
        self.mock.request_started(method, params)
    }
}

/// The core around the gateway, keeping what it was told.
pub struct Around {
    server: AppServer,
    /// What the device registry and the server were told, in order.
    pub told: Mutex<Vec<String>>,
    pub ended: Mutex<Vec<String>>,
    pub stored: Mutex<Vec<Settings>>,
    /// In words, why the config section cannot be written.
    pub refuses_settings: Mutex<Option<String>>,
    pub addresses: Mutex<Vec<IpAddr>>,
    /// Every connection is one over the cable.
    pub cable: Mutex<bool>,
    pub connected: Mutex<Vec<ConnectionId>>,
    /// The connections for files, with their phones, which nobody serves unless a test does.
    pub files: Mutex<Vec<(String, FilesStream)>>,
    pub pages: Mutex<Vec<(String, PageStream)>>,
    updates: mpsc::UnboundedSender<PairingUpdate>,
}

#[async_trait]
impl mixdog_reach::Core for Around {
    fn attach_peer(&self, generation: u64, peer_id: &str, credential: &str, name: &str) {
        self.told.lock().unwrap().push(format!("attach {generation} {peer_id} {credential} {name}"));
    }

    fn connect_peer(&self, connection: ConnectionId, peer_id: &str, generation: u64) {
        self.connected.lock().unwrap().push(connection);
        self.told.lock().unwrap().push(format!("connect {generation} {peer_id}"));
    }

    fn detach_peer(&self, generation: u64, peer_id: &str) {
        self.told.lock().unwrap().push(format!("detach {generation} {peer_id}"));
    }

    fn association_ended(&self, id: &str, _: Vec<ConnectionId>) {
        self.ended.lock().unwrap().push(id.to_owned());
    }
    fn serve(&self, accepted: AcceptedConnection) {
        self.told.lock().unwrap().push(format!("serve {:?} as {:?}", accepted.origin, accepted.authenticated_relay_credential));
        tokio::spawn(drive(self.server.clone(), accepted));
    }

    fn serve_page(&self, association: &str, stream: PageStream) {
        self.pages.lock().unwrap().push((association.to_owned(), stream));
    }
    fn serve_files(&self, association: &str, stream: FilesStream) {
        self.files.lock().unwrap().push((association.to_owned(), stream));
    }

    fn is_over_cable(&self, _: &mixdog_rt::InLane<mixdog_rt::InteractiveIo>, _: IpAddr, _: IpAddr) -> bool {
        *self.cable.lock().unwrap()
    }
    fn interfaces(&self) -> Vec<(IpAddr, u8)> {
        self.addresses.lock().unwrap().iter().map(|&ip| (ip, 0)).collect()
    }

    fn host_name(&self) -> String {
        "서재 PC".to_owned()
    }

    async fn store_settings(&self, settings: Settings) -> Result<(), String> {
        if let Some(refusal) = self.refuses_settings.lock().unwrap().clone() {
            return Err(refusal);
        }
        // A real store yields while the disk writes. Another caller can arrive in the meantime.
        tokio::task::yield_now().await;
        self.stored.lock().unwrap().push(settings);
        Ok(())
    }

    fn pairing_updated(&self, update: PairingUpdate) {
        let _ = self.updates.send(update);
    }
}

/// One connection's life, as the daemon drives it.
async fn drive(server: AppServer, accepted: AcceptedConnection) {
    let AcceptedConnection { id, authenticated_relay_credential, mut inbound, sink, .. } = accepted;
    let closed = sink.closed();
    let handle = server.open_gateway(id, Arc::new(sink.clone()), authenticated_relay_credential.map(Arc::from), closed.clone());
    let pump = async {
        while let Some(message) = inbound.recv().await {
            match handle.on_message(message) {
                Inbound::Continue => {}
                Inbound::Pause(resume) => resume.await,
                Inbound::Close(code) => {
                    sink.close(code);
                    break;
                }
            }
        }
    };
    tokio::select! {biased; () = closed.cancelled() => {}, () = pump => {}}
}

fn server_config() -> ServerConfig {
    let available = || CapabilityState::Available;
    ServerConfig {
        user_agent: "test".to_owned(),
        platform_family: "unix".to_owned(),
        platform_os: "linux".to_owned(),
        server_version: VERSION.to_owned(),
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
            browser_gecko: available(),
            browser_engine: available(),
        },
        native_push: Arc::new(|| false),
        limits: Limits::default(),
        version_gate: Arc::new(|_| VersionOrder::Equal),
    }
}

/// What a test starts from.
pub struct Given {
    pub enabled: bool,
    /// The list of paired phones as the file has it, if there is one.
    pub phones: Option<String>,
    pub secrets: Arc<dyn SecretStore>,
    /// This PC's key is in the store already, as it is once a phone was paired.
    pub has_key: bool,
    pub options: Options,
}

impl Default for Given {
    fn default() -> Self {
        Self { enabled: true, phones: None, secrets: Arc::new(MemoryStore::default()), has_key: true, options: quick() }
    }
}

impl Given {
    pub fn knowing(phones: &[&Known]) -> Self {
        Self { phones: Some(list_of(phones)), ..Self::default() }
    }
}

/// The product's bounds, on loopback, with the times a test waits for cut short.
pub fn quick() -> Options {
    Options { bind: vec![Ipv4Addr::LOCALHOST.into()], farewell: Duration::from_millis(100), retry: Duration::from_millis(50), ..Options::default() }
}

/// A phone the PC knows.
pub struct Known {
    pub id: String,
    pub key: Arc<SoftwareKey>,
    pub name: String,
}

impl Known {
    pub fn new(name: &str) -> Self {
        let id = mixdog_reach_wire::pairing::AssociationId::random().unwrap().to_string();
        Self { id, key: Arc::new(SoftwareKey::generate().unwrap()), name: name.to_owned() }
    }
}

/// `phones.json` with these phones.
pub fn list_of(phones: &[&Known]) -> String {
    let phones =
        phones.iter().map(|phone| json!({ "id": phone.id, "key": phone.key.public_key().to_string(), "name": phone.name, "model": "SM-F966N", "pairedAt": 5 }));
    json!({ "version": 1, "phones": phones.collect::<Vec<_>>() }).to_string()
}

pub struct Bench {
    pub gateway: Arc<Gateway>,
    pub around: Arc<Around>,
    pub hub: ConnectionHub,
    pub mock: Arc<MockCore>,
    pub ops: Arc<Ops>,
    pub outgoing: Arc<Outgoing>,
    pub port: u16,
    /// This PC's key, when the test put it there.
    pub host: KeyDigest,
    pub stand_in: Arc<StandIn>,
    pub screens: mpsc::UnboundedReceiver<StandInScreen>,
    pub updates: mpsc::UnboundedReceiver<PairingUpdate>,
    data: tempfile::TempDir,
}

/// A port that no other test has. On Windows a connection to a port that has closed is tried for two seconds, and another test that opened it
/// meanwhile would answer.
pub fn free_port() -> u16 {
    /// Below the ports that the system gives out on Linux (32768 and up) and on Windows (49152 and up).
    const FROM: u32 = 12_000;
    const COUNT: u32 = 20_000;
    /// The tests that run at the same time are processes of their own. nextest numbers them, and each number has its part of the ports. Without
    /// a number a test has all of them.
    const SLOTS: u32 = 64;
    /// The next process begins somewhere else.
    const EACH: u32 = 8;
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let slot = std::env::var("NEXTEST_TEST_GLOBAL_SLOT").ok().and_then(|slot| slot.parse::<u32>().ok());
    let (from, part) = slot.map_or((FROM, COUNT), |slot| (FROM + slot % SLOTS * (COUNT / SLOTS), COUNT / SLOTS));
    let first = std::process::id().wrapping_mul(EACH);
    (0..part)
        .map(|_| from + first.wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed)) % part)
        .find_map(|port| std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port as u16)).ok()?.local_addr().ok())
        .expect("a free port")
        .port()
}

impl Bench {
    pub async fn new(given: Given) -> Self {
        Self::at(free_port(), given).await
    }

    pub async fn at(port: u16, given: Given) -> Self {
        let tokens = mixdog_rt::testing::tokens();
        let data = tempfile::tempdir().unwrap();
        if let Some(phones) = &given.phones {
            write(&data.path().join("reach").join("phones.json"), phones);
        }
        let key = SoftwareKey::generate().unwrap();
        if given.has_key {
            use base64::Engine as _;
            let text = base64::engine::general_purpose::STANDARD.encode(key.to_pkcs8());
            given.secrets.set(mixdog_reach::ACCOUNT, &text).await.unwrap();
        }

        let mock = Arc::new(MockCore::new(&["project/list"], MockLimits::default()));
        let ops = Arc::new(Ops::default());
        let own_gateway = Arc::new(OnceLock::new());
        let handle = Handle { mock: mock.clone(), ops: ops.clone(), gateway: own_gateway.clone() };
        let hub = ConnectionHub::new(Limits::default()).unwrap();
        let outgoing = Outgoing::new();
        let origins = hub.clone();
        let server = AppServer::new(Arc::new(handle), outgoing.clone(), Arc::new(move |id| origins.origin_of(id)), server_config()).unwrap();
        let (updates_in, updates) = mpsc::unbounded_channel();
        let around = Arc::new(Around {
            server,
            told: Mutex::default(),
            stored: Mutex::default(),
            ended: Mutex::default(),
            refuses_settings: Mutex::default(),
            addresses: Mutex::new(vec!["127.0.0.1".parse().unwrap(), "192.168.0.7".parse().unwrap()]),
            cable: Mutex::default(),
            connected: Mutex::default(),
            files: Mutex::default(),
            pages: Mutex::default(),
            updates: updates_in,
        });
        let (stand_in, screens) = StandIn::new();
        let gateway = Gateway::open(GatewayIn {
            data: data.path().to_owned(),
            settings: Ok(Settings { enabled: given.enabled, port, outside: None }),
            core_version: VERSION.to_owned(),
            core: around.clone(),
            hub: hub.clone(),
            secrets: given.secrets,
            io: tokens.durability_io,
            screen: stand_in.clone(),
            options: given.options,
        });
        let gateway = Arc::new(gateway.await);
        own_gateway.set(Arc::downgrade(&gateway)).unwrap();
        Self { gateway, around, hub, mock, ops, outgoing, port, host: key.public_key().digest(), stand_in, screens, updates, data }
    }

    /// The state once it is as `wanted`.
    pub async fn state(&self, wanted: impl FnMut(&ReachState) -> bool) -> ReachState {
        let mut states = self.gateway.watch();
        let state = mixdog_rt::time::timeout(Duration::from_secs(20), states.wait_for(wanted)).await;
        match state {
            Ok(state) => state.unwrap().clone(),
            Err(_) => panic!("the state never came to that; it is {:?}", self.gateway.read()),
        }
    }

    pub async fn listening(&self) {
        self.state(|state| state.listener.state == mixdog_reach::state::Listening::Listening).await;
    }

    pub fn address(&self) -> SocketAddr {
        (Ipv4Addr::LOCALHOST, self.port).into()
    }

    pub fn file(&self) -> PathBuf {
        self.data.path().join("reach").join("phones.json")
    }

    pub fn told(&self) -> Vec<String> {
        self.around.told.lock().unwrap().clone()
    }

    /// `turn/start` on the thread `id` is taken and not answered for as long as the test runs, as one whose turn goes on.
    pub fn take_turns_of(&self, id: &str) {
        let ops = self.ops.clone();
        self.mock.directory().insert(ThreadId::from(id)).set_handler(Arc::new(move |request| {
            let op = OpId::from(request.params["opId"].as_str().unwrap());
            ops.0.lock().unwrap().insert(op, request.ctx.replay_principal.clone());
            Ok(Reply::Value(json!({ "kind": "started", "turnId": "turn-1" })))
        }));
    }

    /// Whether the core was given the operation `op`.
    pub fn was_given(&self, op: &str) -> bool {
        self.ops.0.lock().unwrap().contains_key(&OpId::from(op))
    }

    /// The desktop's listener on the same hub, served until the bench goes, and its address.
    pub async fn desktops(&self) -> SocketAddr {
        let any = (Ipv4Addr::LOCALHOST, 0).into();
        let mut listener = WebSocketListener::bind(any, self.hub.clone(), BearerAuth::new(TOKEN), ListenerOrigin::Loopback).await.unwrap();
        let address = listener.local_addr();
        let server = self.around.server.clone();
        tokio::spawn(async move {
            while let Some(accepted) = listener.accept().await {
                tokio::spawn(drive(server.clone(), accepted));
            }
        });
        address
    }
}

pub fn desktops_authorization() -> String {
    format!("Bearer {TOKEN}")
}

#[allow(clippy::disallowed_methods, reason = "a test puts a file where the code under test finds it")]
pub fn write(path: &std::path::Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Puts a file where the folder `path` is, so that nothing can be written into it, by root either.
#[allow(clippy::disallowed_methods, reason = "a test breaks the disk under the code under test")]
pub fn replace_with_a_file(path: &std::path::Path) {
    std::fs::remove_dir_all(path).unwrap();
    std::fs::write(path, "").unwrap();
}

#[allow(clippy::disallowed_methods, reason = "a test looks at the file the code under test wrote")]
pub fn read(path: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Waits for what another task does, and gives up after a while.
pub async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..2_000 {
        if done() {
            return;
        }
        mixdog_rt::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("{what} never happened");
}

/// MockCore installs the inline runtime. A test of the real executors needs no server behind a closed door.
struct NoServer;

#[async_trait]
impl mixdog_reach::Core for NoServer {
    fn attach_peer(&self, _: u64, _: &str, _: &str, _: &str) {
        unreachable!()
    }
    fn connect_peer(&self, _: ConnectionId, _: &str, _: u64) {
        unreachable!()
    }
    fn detach_peer(&self, _: u64, _: &str) {
        unreachable!()
    }
    fn association_ended(&self, _: &str, _: Vec<ConnectionId>) {
        unreachable!()
    }
    fn serve(&self, _: AcceptedConnection) {
        unreachable!()
    }
    fn serve_files(&self, _: &str, _: FilesStream) {
        unreachable!()
    }
    fn interfaces(&self) -> Vec<(IpAddr, u8)> {
        Vec::new()
    }
    fn host_name(&self) -> String {
        unreachable!()
    }
    async fn store_settings(&self, _: Settings) -> Result<(), String> {
        unreachable!()
    }
    fn pairing_updated(&self, _: PairingUpdate) {
        unreachable!()
    }
}

pub async fn without_phones(data: PathBuf, port: u16, io: mixdog_rt::DurabilityIo) -> (Gateway, KeyDigest) {
    use base64::Engine as _;
    let key = SoftwareKey::generate().unwrap();
    let secrets = Arc::new(MemoryStore::default());
    secrets.set(mixdog_reach::ACCOUNT, &base64::engine::general_purpose::STANDARD.encode(key.to_pkcs8())).await.unwrap();
    let gateway = Gateway::open(GatewayIn {
        data,
        settings: Ok(Settings { enabled: true, port, outside: None }),
        core_version: VERSION.to_owned(),
        core: Arc::new(NoServer),
        hub: ConnectionHub::new(Limits::default()).unwrap(),
        secrets,
        io,
        screen: StandIn::new().0,
        options: quick(),
    })
    .await;
    gateway.watch().wait_for(|state| state.listener.state == mixdog_reach::state::Listening::Listening).await.unwrap();
    (gateway, key.public_key().digest())
}
