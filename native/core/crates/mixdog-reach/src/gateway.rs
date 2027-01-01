//! The gateway: who is known, who is connected, and whether the door is open.
//!
//! One lock ([`Live`]) holds all of it, and a connection is let in under that lock in one step with the question whether its
//! phone is still known. So a phone that is removed, or access that is turned off, leaves no connection behind, however the
//! two fall together: either the connection is there to be closed, or it finds that it is not wanted.

use std::net::IpAddr;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::Weak;
use std::time::Duration;
use std::time::SystemTime;

use async_trait::async_trait;
use mixdog_app_protocol::limits::CloseCode;
use mixdog_app_server_transport::AcceptedConnection;
use mixdog_app_server_transport::ConnectionHub;
use mixdog_app_server_transport::ConnectionOrigin;
use mixdog_app_server_transport::ConnectionWriter;
use mixdog_app_server_transport::websocket::WsRead;
use mixdog_app_server_transport::websocket::WsWrite;
use mixdog_core_api::ids::ConnectionId;
use mixdog_reach_wire::KeyDigest;
use mixdog_reach_wire::PublicKey;
use mixdog_reach_wire::Signer;
use mixdog_reach_wire::clean_name;
use mixdog_reach_wire::pairing::AssociationId;
use mixdog_reach_wire::tls;
use mixdog_reach_wire::tls::Alpn;
use mixdog_reach_wire::tls::ClientKeys;
use mixdog_rt::DurabilityIo;
use mixdog_rt::Gate;
use mixdog_rt::TaskClass;
use mixdog_rt::time::Instant;
use mixdog_secrets::SecretStore;
use tokio::net::TcpStream;
use tokio::sync::Notify;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::addresses::invitation_addresses;
use crate::ceremony;
use crate::ceremony::Ceremony;
use crate::ceremony::Waiting;
use crate::cut::Cut;
use crate::door;
use crate::door::Entered;
use crate::door::PhoneStream;
use crate::door::Tls;
use crate::files;
use crate::files::FilesStream;
use crate::files::LastHeard;
use crate::files::PageStream;
use crate::identity;
use crate::identity::IdentityError;
use crate::listen;
use crate::listen::BindError;
use crate::phones::MAX_PHONES;
use crate::phones::Phone;
use crate::phones::PhonesFile;
use crate::phones::Standing;
use crate::screen::Look;
use crate::screen::PairingScreen;
use crate::settings::LOWEST_PORT;
use crate::settings::Settings;
use crate::state::Listener;
use crate::state::ListenerFailure;
use crate::state::Listening;
use crate::state::PhoneState;
use crate::state::PhonesProblem;
use crate::state::Problem;
use crate::state::ReachState;
use crate::state::{PairingEnd, PairingState, PairingUpdate};
use crate::strangers::Stranger;
use crate::strangers::Strangers;
use crate::talk;
use crate::talk::Heard as Hears;
use crate::talk::Said;
use crate::talk::Talks;
use mixdog_app_protocol::v2::reach::{ReachOutside, ReachOutsideSettings, ReachOutsideState, ReachWays};
use mixdog_reach_way::Way;

mod outside;

/// The gateway's bounds and times. The defaults are the product's; a test shortens what it would have to wait for.
#[derive(Clone, Debug)]
pub struct Options {
    /// Bounded reads of the system's networks. Without a lane, no router is selected on Linux and nobody is known to be at a cable.
    pub route_io: Option<mixdog_rt::InteractiveIo>,
    /// The addresses the port is opened at: all of the machine, IPv4 and IPv6.
    pub bind: Vec<IpAddr>,
    /// Exercise the outside policy with a real loopback socket.
    #[cfg(feature = "test-support")]
    pub outside_loopback: bool,
    /// An accept source that closes immediately on its first start.
    #[cfg(feature = "test-support")]
    pub end_first_listener: bool,
    /// Sockets that have not proved a key, in all and from one address.
    pub strangers: usize,
    pub strangers_of_one: usize,
    /// For TLS, the upgrade and, in a pairing, the first message, together.
    pub enter_within: Duration,
    /// How long a phone's last connection stays beside its new one that has not initialized.
    pub overlap: Duration,
    /// What a connection that is being closed gets for its goodbye before its socket is cut.
    pub farewell: Duration,
    /// Between two attempts at a port that could not be had.
    pub retry: Duration,
    /// The least time between two writes of when a phone was last seen.
    pub seen_every: Duration,
    /// How long a code is good for.
    pub code_lasts: Duration,
    /// For each message of a phone in the middle of a pairing.
    pub reveal_within: Duration,
    /// A pairing without input from the person ends after this.
    pub idle: Duration,
    /// For the pairing screen's first frame.
    pub screen_ready: Duration,
    /// The pairing screen says something at least this often, or it counts as gone.
    pub screen_silence: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            route_io: None,
            bind: vec![std::net::Ipv4Addr::UNSPECIFIED.into(), std::net::Ipv6Addr::UNSPECIFIED.into()],
            #[cfg(feature = "test-support")]
            outside_loopback: false,
            #[cfg(feature = "test-support")]
            end_first_listener: false,
            strangers: 32,
            strangers_of_one: 4,
            enter_within: Duration::from_secs(10),
            overlap: Duration::from_secs(30),
            farewell: Duration::from_secs(1),
            retry: Duration::from_secs(5),
            seen_every: Duration::from_secs(5 * 60),
            code_lasts: Duration::from_secs(2 * 60),
            reveal_within: Duration::from_secs(10),
            idle: Duration::from_secs(10 * 60),
            screen_ready: Duration::from_secs(15),
            screen_silence: Duration::from_secs(5),
        }
    }
}

/// What the gateway needs of the core around it. None of these may call the gateway back, but for [`serve`](Self::serve) and
/// [`serve_files`](Self::serve_files): the others are called while it decides.
#[async_trait]
pub trait Core: Send + Sync {
    /// The device registry learns of a phone's connection, before the connection exists: `attach_peer_in`, with the browser text
    /// of the phone app. `peer_id` names this one connection, `credential` is the association's id.
    fn attach_peer(&self, generation: u64, peer_id: &str, credential: &str, name: &str);

    /// The registry learns which connection it is, before its first frame: `connect_relay_in`.
    fn connect_peer(&self, connection: ConnectionId, peer_id: &str, generation: u64);

    /// The connection is over: `detach_peer_in`.
    fn detach_peer(&self, generation: u64, peer_id: &str);

    /// Schedule cleanup without waiting. The registry may already have detached these connections.
    fn association_ended(&self, id: &str, connections: Vec<ConnectionId>);

    /// Hands the connection to the server that drives it (`spawn_gateway_drive`). The server then says when the connection has
    /// initialized: [`Gateway::initialized`].
    fn serve(&self, accepted: AcceptedConnection);

    /// A paired phone made a connection for a file. Returns at once; what serves the connection keeps the stream until it is done.
    fn serve_files(&self, association: &str, stream: FilesStream);
    /// Like `serve_files`, but a silent page never makes way for a newer one. A core without pages closes it.
    fn serve_page(&self, _association: &str, _stream: PageStream) {}

    /// Up interfaces and their prefix lengths. Zero means unknown.
    fn interfaces(&self) -> Vec<(IpAddr, u8)>;

    /// Whether the connection with these ends came over a USB cable from the phone itself.
    fn is_over_cable(&self, lane: &mixdog_rt::InLane<mixdog_rt::InteractiveIo>, local: IpAddr, peer: IpAddr) -> bool {
        crate::cable::from_the_phone_itself(lane, local, peer)
    }

    /// What a phone is to call this PC.
    fn host_name(&self) -> String;

    /// Writes the private settings file. An error is in words.
    async fn store_settings(&self, settings: Settings) -> Result<(), String>;

    /// A change to the no-clients grace. This is synchronous with state publication.
    fn phone_access(&self, _on: bool) {}

    /// `reach/pairing/updated`.
    fn pairing_updated(&self, update: PairingUpdate);
}

pub struct GatewayIn {
    /// The core's data folder.
    pub data: PathBuf,
    /// What the private settings file held.
    pub settings: Result<Settings, String>,
    pub core_version: String,
    pub core: Arc<dyn Core>,
    pub hub: ConnectionHub,
    pub secrets: Arc<dyn SecretStore>,
    pub io: DurabilityIo,
    pub screen: Arc<dyn PairingScreen>,
    pub options: Options,
}

/// Why a call of a client's did not do what it asked for.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReachError {
    #[error("there is no such phone")]
    NoSuchPhone,
    #[error("there is no such pairing")]
    NoSuchPairing,
    #[error("a name needs a character that can be seen")]
    Name,
    #[error("a port is a number from {LOWEST_PORT} to 65535")]
    Port,
    #[error("expected auto, forward <port> or fixed <address>:<port>")]
    Way,
    #[error("the theme or the locale is not a name")]
    Look,
    #[error("the port cannot change while a phone is being paired")]
    PairingUnderWay,
    #[error("{MAX_PHONES} phones are paired, which is the most; remove one first")]
    TooManyPhones,
    #[error("the list of paired phones cannot be used: {0}")]
    Phones(String),
    #[error("phones cannot reach this PC: {0}")]
    Listener(String),
    #[error("the pairing screen did not start: {0}")]
    Screen(String),
    #[error("it could not be stored: {0}")]
    Storage(String),
    #[error("the core is stopping")]
    Stopping,
}

/// What the listener is to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Want {
    /// `None`: nobody has a reason to connect.
    port: Option<u16>,
    /// Moves when somebody wants a failed attempt repeated now.
    again: u64,
}

/// What the listener came to, and for which wish.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Heard {
    of: Want,
    /// The digest of this PC's key, while it listens.
    host: Option<KeyDigest>,
    listener: Listener,
}

/// The sockets one phone has at most, with those that are closing: its two connections, and room for an app that has just
/// started again. An app that connects in a loop would otherwise fill the core's connections and shut the desktop out.
const MOST_SOCKETS: usize = 4;

/// One phone's connection, from its entry until its socket is cut.
struct Connection {
    outside: bool,
    generation: u64,
    id: ConnectionId,
    peer_id: String,
    association: AssociationId,
    sink: ConnectionWriter,
    initialized: Arc<Notify>,
}

/// One phone's connection for a file or page, until its stream is dropped.
struct Beside {
    outside: bool,
    generation: u64,
    association: AssociationId,
    end: CancellationToken,
    /// Only files compete by the time they were last heard.
    heard: Option<LastHeard>,
}

/// The place of a connection for a file or page. Dropped, it is free.
pub(crate) struct Place {
    inner: Weak<Inner>,
    generation: u64,
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            inner.live().beside.retain(|filing| filing.generation != self.generation);
        }
    }
}

/// The pairing that is under way.
struct UnderWay {
    id: String,
    cancel: CancellationToken,
}

struct Live {
    settings: Settings,
    opening: outside::Status,
    settings_problem: Option<Problem>,
    phones: Vec<Phone>,
    standing: Standing,
    host: Option<KeyDigest>,
    connections: Vec<Connection>,
    beside: Vec<Beside>,
    /// When each phone's conversation last carried something, for its files.
    talks: Talks,
    generations: u64,
    /// A phone was seen since the file was written.
    seen: bool,
    // Removal takes effect without waiting for an earlier write. That write must not clear a later removal.
    removals: u64,
    unwritten: Option<String>,
    pairing: Option<UnderWay>,
    /// The code that is shown now, while nobody has used it.
    waiting: Option<Waiting>,
    want: Want,
    draining: bool,
    stopping: bool,
}

pub(crate) struct Inner {
    pub(crate) core: Arc<dyn Core>,
    pub(crate) options: Options,
    core_version: String,
    hub: ConnectionHub,
    secrets: Arc<dyn SecretStore>,
    screen: Arc<dyn PairingScreen>,
    #[cfg(windows)]
    io: DurabilityIo,
    file: PhonesFile,
    /// Orders the writes of the file.
    writes: Gate,
    settings_writes: Gate,
    live: Mutex<Live>,
    want: watch::Sender<Want>,
    heard: watch::Sender<Heard>,
    state: watch::Sender<ReachState>,
    ways: watch::Sender<ReachWays>,
    route: watch::Sender<Option<outside::Route>>,
    pub(crate) interfaces: watch::Sender<Vec<(IpAddr, u8)>>,
    strangers: Strangers,
    seen: Notify,
    pub(crate) stop: CancellationToken,
}

/// The gateway. Its tasks end with [`stop`](Self::stop), or when it is dropped.
pub struct Gateway {
    inner: Arc<Inner>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    routing: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.inner.stop.cancel();
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

impl Gateway {
    /// Reads the phones and starts listening if access is on. Nothing here fails: what goes wrong is in the state.
    pub async fn open(given: GatewayIn) -> Self {
        let GatewayIn { data, settings, core_version, core, hub, secrets, io, screen, options } = given;
        let file = PhonesFile::new(&data, io);
        let (phones, standing, host) = file.load().await;
        if standing != Standing::Good {
            tracing::error!(?standing, "the list of paired phones cannot be used; no phone is let in");
        }
        let settings_problem = settings.as_ref().err().map(|detail| Problem { reason: PhonesProblem::SettingsUnreadable, detail: detail.clone() });
        let settings = settings.unwrap_or_default();
        let want = Want { port: settings.enabled.then_some(settings.port), again: 0 };
        let live = Live {
            settings,
            opening: outside::Status::default(),
            settings_problem,
            host: host.filter(|_| !phones.is_empty()),
            phones,
            standing,
            connections: Vec::new(),
            beside: Vec::new(),
            talks: Talks::new(),
            generations: 0,
            seen: false,
            removals: 0,
            unwritten: None,
            pairing: None,
            waiting: None,
            want,
            draining: false,
            stopping: false,
        };
        let state = state_of(&live, &Listener::default());
        core.phone_access(state.enabled && !state.phones.is_empty());
        let inner = Arc::new(Inner {
            interfaces: watch::Sender::new(Vec::new()),
            strangers: Strangers::new(options.strangers, options.strangers_of_one),
            core,
            options,
            core_version,
            hub,
            secrets,
            screen,
            #[cfg(windows)]
            io,
            file,
            writes: Gate::new(),
            settings_writes: Gate::new(),
            live: Mutex::new(live),
            want: watch::Sender::new(want),
            heard: watch::Sender::new(Heard::default()),
            state: watch::Sender::new(state),
            ways: watch::Sender::new(ReachWays { ways: Vec::new() }),
            route: watch::Sender::new(None),
            seen: Notify::new(),
            stop: CancellationToken::new(),
        });
        let listening = mixdog_rt::spawn("reach.listen", TaskClass::Control, keep_listening(Arc::clone(&inner)));
        let noting = mixdog_rt::spawn("reach.seen", TaskClass::Work, keep_noting(Arc::clone(&inner)));
        let routing = mixdog_rt::spawn("reach.outside", TaskClass::Work, outside::keep(Arc::clone(&inner)));
        Self { inner, tasks: Mutex::new(vec![listening, noting]), routing: Mutex::new(Some(routing)) }
    }

    /// `reach/read`.
    pub fn read(&self) -> ReachState {
        self.inner.state.borrow().clone()
    }

    /// The state and its changes, for `reach/updated`.
    pub fn watch(&self) -> watch::Receiver<ReachState> {
        self.inner.state.subscribe()
    }

    /// `reach/write`.
    pub async fn write(&self, enabled: Option<bool>, port: Option<u16>) -> Result<ReachState, ReachError> {
        self.configure(enabled, port, None).await
    }

    pub async fn configure(&self, enabled: Option<bool>, port: Option<u16>, outside: Option<ReachOutsideSettings>) -> Result<ReachState, ReachError> {
        if outside.as_ref().is_some_and(|o| Way::parse(&o.way).is_none()) {
            return Err(ReachError::Way);
        }
        if port.is_some_and(|port| port < LOWEST_PORT) {
            return Err(ReachError::Port);
        }
        let _turn = self.inner.settings_turn().await?;
        let (settings, previous) = {
            let live = self.inner.live();
            let settings = Settings {
                enabled: enabled.unwrap_or(live.settings.enabled),
                port: port.unwrap_or(live.settings.port),
                outside: outside.or_else(|| live.settings.outside.clone()),
            };
            if live.pairing.is_some() && settings.port != live.settings.port {
                return Err(ReachError::PairingUnderWay);
            }
            (settings, live.settings.clone())
        };
        let disabling = previous.enabled && !settings.enabled || previous.outside_on() && !settings.outside_on();
        if disabling {
            // A simultaneous port change still needs a successful write.
            let mut safe = previous;
            safe.enabled &= settings.enabled;
            if settings.outside.as_ref().is_some_and(|o| !o.on) {
                safe.outside.clone_from(&settings.outside);
            }
            self.inner.apply(safe);
        }
        if let Err(detail) = self.inner.core.store_settings(settings.clone()).await {
            if disabling {
                let mut live = self.inner.live();
                live.settings_problem = Some(Problem { reason: PhonesProblem::SettingsUnwritten, detail: detail.clone() });
                self.inner.publish_of(&live);
                self.inner.seen.notify_one();
            }
            return Err(ReachError::Storage(detail));
        }
        self.inner.apply(settings);
        Ok(self.read())
    }

    /// Simulate a settings change during pairing.
    #[cfg(feature = "test-support")]
    pub fn apply(&self, settings: Settings) {
        self.inner.apply(settings);
    }

    /// `reach/phone/rename`.
    pub async fn rename(&self, id: &str, name: &str) -> Result<ReachState, ReachError> {
        let name = clean_name(name).ok_or(ReachError::Name)?;
        let inner = &self.inner;
        let _turn = inner.turn().await?;
        let (mut phones, removals) = inner.live().snapshot();
        phones.iter_mut().find(|phone| phone.id.as_str() == id).ok_or(ReachError::NoSuchPhone)?.name.clone_from(&name);
        inner.store(phones, false, removals).await?;
        if let Some(phone) = inner.live().phones.iter_mut().find(|phone| phone.id.as_str() == id) {
            phone.name = name;
        }
        inner.publish();
        Ok(self.read())
    }

    /// `reach/phone/remove`. The phone is out when this returns, even when saving the new list fails.
    pub async fn remove(&self, id: &str) -> Result<ReachState, ReachError> {
        self.inner.remove(id).await?;
        Ok(self.read())
    }

    /// `reach/pairing/start`: the id of the pairing that is under way now, which may have been before.
    pub async fn start_pairing(&self, look: Look) -> Result<String, ReachError> {
        if !look.is_plain() {
            return Err(ReachError::Look);
        }
        let id = uuid::Uuid::new_v4().to_string();
        let cancel = self.inner.stop.child_token();
        let mut reserved = {
            let mut live = self.inner.live();
            if live.stopping || live.draining {
                return Err(ReachError::Stopping);
            }
            if let Some(under_way) = &live.pairing {
                return Ok(under_way.id.clone());
            }
            may_pair(&live)?;
            live.pairing = Some(UnderWay { id: id.clone(), cancel: cancel.clone() });
            Reserved { inner: Arc::clone(&self.inner), id: id.clone(), starting: true }
        };
        let opening = async {
            let host = self.inner.listening().await?;
            self.inner.readdress();
            let link = self.inner.screen.open().await.map_err(ReachError::Screen)?;
            Ok((host, link))
        };
        let (host, link) = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(ReachError::Stopping),
            opened = opening => opened?,
        };
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        if cancel.is_cancelled() {
            return Err(ReachError::Stopping);
        }
        let ceremony = Ceremony::new(Arc::clone(&self.inner), id.clone(), host, link, cancel);
        let running = mixdog_rt::spawn("reach.pairing", TaskClass::Work, async move {
            reserved.starting = false;
            let end = ceremony.run(look).await;
            // First the place, then the word: whoever hears of the end may start the next pairing.
            let inner = Arc::clone(&reserved.inner);
            drop(reserved);
            if let Some(end) = end {
                inner.core.pairing_updated(end);
            }
        });
        tasks.retain(|task| !task.is_finished());
        tasks.push(running);
        Ok(id)
    }

    /// `reach/pairing/cancel`.
    pub fn cancel_pairing(&self, id: &str) -> Result<(), ReachError> {
        match &self.inner.live().pairing {
            Some(under_way) if under_way.id == id => {
                under_way.cancel.cancel();
                Ok(())
            }
            _ => Err(ReachError::NoSuchPairing),
        }
    }

    /// The PC's addresses may have changed: the state names the ones there are now. The port is open at all of them anyway.
    pub fn network_changed(&self) {
        self.inner.readdress();
    }

    /// Whether a pairing is under way. While it is, nothing may look at the screen or press anything on it for an agent.
    pub fn is_pairing(&self) -> bool {
        self.inner.live().pairing.is_some()
    }

    /// The server's word that `connection` has initialized: an older connection of the same phone goes now. Nothing for a
    /// connection that is none of the gateway's.
    pub fn initialized(&self, connection: ConnectionId) {
        if let Some(own) = self.inner.live().connections.iter().find(|own| own.id == connection) {
            own.initialized.notify_one();
        }
    }

    /// A drain can be cancelled. Keep the phones connected to observe the running turns.
    pub fn draining(&self, draining: bool) {
        let mut live = self.inner.live();
        live.draining = draining;
        if draining && let Some(pairing) = &live.pairing {
            pairing.cancel.cancel();
        }
    }

    /// The gateway's part in the core's stop, before the hub closes: no new connection, the phones told to go, the pairing's
    /// screen gone, the file written. Resolves when that is done.
    pub async fn stop(&self) {
        {
            let mut live = self.inner.live();
            live.stopping = true;
            live.close(|_| true, CloseCode::GoingAway);
            live.cut_beside(|_| true);
        }
        self.inner.stop.cancel();
        let tasks = std::mem::take(&mut *self.tasks.lock().unwrap_or_else(PoisonError::into_inner));
        for task in tasks {
            let _ = task.await;
        }
        self.inner.flush().await;
        self.inner.publish();
        let routing = self.routing.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(task) = routing {
            let _ = task.await;
        }
    }
}

/// Whether the list of phones has room for another, and can be written.
fn may_pair(live: &Live) -> Result<(), ReachError> {
    match &live.standing {
        Standing::Unusable(reason) => Err(ReachError::Phones(reason.clone())),
        _ if live.phones.len() >= MAX_PHONES => Err(ReachError::TooManyPhones),
        _ => Ok(()),
    }
}

/// The place of the one pairing. Dropped, it is free, and the port closes unless access is on.
struct Reserved {
    starting: bool,
    inner: Arc<Inner>,
    id: String,
}

impl Drop for Reserved {
    fn drop(&mut self) {
        let mut live = self.inner.live();
        if live.pairing.as_ref().is_some_and(|under_way| under_way.id == self.id) {
            let cancelled = live.pairing.as_ref().is_some_and(|p| p.cancel.is_cancelled());
            live.pairing = None;
            live.waiting = None;
            self.inner.steer(&mut live, false);
            drop(live);
            if self.starting {
                self.inner.core.pairing_updated(PairingUpdate {
                    pairing_id: self.id.clone(),
                    state: PairingState::Ended,
                    phone: None,
                    reason: Some(if cancelled { PairingEnd::Cancelled } else { PairingEnd::Screen }),
                });
            }
        }
    }
}

impl Live {
    fn snapshot(&self) -> (Vec<Phone>, u64) {
        (self.phones.clone(), self.removals)
    }

    /// Starts closing the connections `which` picks. Nothing more of them is served from here on.
    fn close(&self, which: impl Fn(&Connection) -> bool, code: CloseCode) {
        for connection in self.connections.iter().filter(|connection| which(connection)) {
            connection.sink.close(code);
        }
    }

    /// Ends the connections for files and pages of the phones `which` picks. There is no goodbye: a transfer goes on where it stopped.
    fn cut_beside(&self, which: impl Fn(&AssociationId) -> bool) {
        for filing in self.beside.iter().filter(|filing| which(&filing.association)) {
            filing.end.cancel();
        }
    }

    /// Whether paired phones may connect at all now. Where they may not, the door is closed without a word: only a phone that is
    /// in no good list is told that it is unknown, since it takes that for the end of its pairing.
    fn is_open_to_phones(&self) -> bool {
        self.settings.enabled && !self.stopping && self.standing == Standing::Good
    }

    fn knows(&self, key: &KeyDigest) -> bool {
        self.phones.iter().any(|phone| phone.has_key(key))
    }
}

fn state_of(live: &Live, listener: &Listener) -> ReachState {
    let connected = |phone: &Phone| live.connections.iter().any(|connection| connection.association == phone.id && !connection.sink.is_closed());
    let phones = live.phones.iter().map(|phone| PhoneState {
        id: phone.id.to_string(),
        name: phone.name.clone(),
        model: phone.model.clone(),
        paired_at: phone.paired_at,
        last_seen_at: phone.last_seen_at,
        connected: connected(phone),
    });
    ReachState {
        enabled: live.settings.enabled,
        port: live.settings.port,
        outside: outside::state(live, listener),
        listener: listener.clone(),
        phones: phones.collect(),
        // A removal not yet on disk can be undone by a restart. Never hide it behind a settings error.
        problem: match &live.standing {
            Standing::Good => live.unwritten.as_ref().map(|detail| Problem { reason: PhonesProblem::PhonesUnwritten, detail: detail.clone() }),
            Standing::Damaged(detail) => Some(Problem { reason: PhonesProblem::PhonesDamaged, detail: detail.clone() }),
            Standing::Unusable(detail) => Some(Problem { reason: PhonesProblem::PhonesUnreadable, detail: detail.clone() }),
        }
        .or_else(|| live.settings_problem.clone()),
    }
}

/// The phones a handshake asks about.
struct Known(Weak<Inner>);

impl ClientKeys for Known {
    fn allowed(&self, key: &KeyDigest) -> bool {
        self.0.upgrade().is_some_and(|inner| inner.live().knows(key))
    }
}

impl Inner {
    fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells the state's readers what changed. Under the lock, so that the last word is about the last change.
    pub(crate) fn publish(&self) {
        let live = self.live();
        self.publish_of(&live);
    }

    fn publish_of(&self, live: &Live) {
        let heard = self.heard.borrow();
        let route = outside::route(live, &heard);
        self.route.send_if_modified(|prev| std::mem::replace(prev, route) != *prev);
        let state = state_of(live, &heard.listener);
        let ways = outside::ways(&state, &self.interfaces.borrow());
        self.ways.send_if_modified(|prev| std::mem::replace(prev, ways) != *prev);
        self.state.send_if_modified(|last| {
            let holds = |s: &ReachState| s.enabled && !s.phones.is_empty();
            if holds(last) != holds(&state) {
                self.core.phone_access(holds(&state));
            }
            let changed = *last != state;
            *last = state;
            changed
        });
    }

    async fn turn(&self) -> Result<mixdog_rt::GateGuard, ReachError> {
        // Not `stop`: what a client asked for before the stop is still written.
        self.writes.enter(&CancellationToken::new()).await.map_err(|_| ReachError::Stopping)
    }

    // A partial write needs the previous writer's result, including when pairing turns access on.
    async fn settings_turn(&self) -> Result<mixdog_rt::GateGuard, ReachError> {
        self.settings_writes.enter(&CancellationToken::new()).await.map_err(|_| ReachError::Stopping)
    }

    /// Opens or closes the port as the settings and the pairing want it. A pairing keeps the port it began with, which its code
    /// names; another one in the settings has to wait for its end.
    fn steer(&self, live: &mut Live, again: bool) {
        let port = match (&live.pairing, live.want.port) {
            (Some(_), Some(port)) => Some(port),
            (Some(_), None) => Some(live.settings.port),
            (None, _) => live.settings.enabled.then_some(live.settings.port),
        };
        let again = live.want.again + u64::from(again);
        live.want = Want { port, again };
        let want = live.want;
        self.want.send_if_modified(|last| std::mem::replace(last, want) != want);
    }

    pub(crate) fn apply(&self, settings: Settings) {
        let mut live = self.live();
        if live.settings_problem.take().is_none() && live.settings == settings {
            return;
        }
        if live.settings.port != settings.port || live.settings.outside != settings.outside || live.settings.enabled != settings.enabled {
            live.opening = outside::Status::default();
        }
        live.settings = settings;
        if !live.settings.enabled {
            live.close(|_| true, CloseCode::GoingAway);
            live.cut_beside(|_| true);
        } else if !live.settings.outside_on() {
            live.close(|connection| connection.outside, CloseCode::GoingAway);
            for file in live.beside.iter().filter(|f| f.outside) {
                file.end.cancel();
            }
        }
        self.steer(&mut live, false);
        self.publish_of(&live);
    }

    /// Opens the port for a pairing and waits for what comes of it: the digest of the key a phone will meet there.
    async fn listening(&self) -> Result<KeyDigest, ReachError> {
        let mut heard = self.heard.subscribe();
        let want = {
            let mut live = self.live();
            let failed = heard.borrow().listener.state == Listening::Failed;
            self.steer(&mut live, failed);
            live.want
        };
        // The port does not change while the pairing is under way; a later wish for it is as good an answer.
        let answered = |heard: &Heard| heard.of.port == want.port && heard.of.again >= want.again && heard.listener.state != Listening::Off;
        let heard = tokio::select! {
            () = self.stop.cancelled() => return Err(ReachError::Stopping),
            heard = heard.wait_for(answered) => heard.map_err(|_| ReachError::Stopping)?.clone(),
        };
        match (heard.host, heard.listener) {
            (Some(host), Listener { state: Listening::Listening, .. }) => Ok(host),
            (_, Listener { reason, detail, .. }) => {
                let reason = if reason == Some(ListenerFailure::KeyLost) { IdentityError::Lost.to_string() } else { detail.unwrap_or_default() };
                Err(ReachError::Listener(reason))
            }
        }
    }

    pub(crate) fn invitation_addresses(&self) -> Vec<IpAddr> {
        invitation_addresses(self.interfaces.borrow().iter().map(|&(ip, _)| ip))
    }

    /// The addresses with the port, as a person reads them.
    fn addresses_at(&self, port: u16) -> Vec<String> {
        self.invitation_addresses().into_iter().map(|address| SocketAddr::new(address, port).to_string()).collect()
    }

    fn readdress(&self) {
        if self.heard.borrow().listener.state != Listening::Listening {
            return;
        }
        let interfaces = self.core.interfaces();
        let mut live = self.live();
        if *self.interfaces.borrow() == interfaces {
            return;
        }
        self.interfaces.send_replace(interfaces);
        self.heard.send_if_modified(|heard| {
            let Some(port) = heard.of.port.filter(|_| heard.listener.state == Listening::Listening) else { return false };
            let addresses = self.addresses_at(port);
            if addresses == heard.listener.addresses {
                return false;
            }
            heard.listener.addresses = addresses;
            // Taking the code and accepting a phone's hello are mutually exclusive.
            if let Some(waiting) = live.waiting.take() {
                let _ = waiting.arrived.send(None);
            }
            true
        });
        self.publish_of(&live);
    }

    /// Register the secret under the same lock as a network change. A code generated
    /// against an old snapshot must not become valid after that change.
    pub(crate) fn offer<T>(&self, make: impl FnOnce(u16, Vec<IpAddr>) -> Result<(Waiting, T), String>) -> Result<T, String> {
        let mut live = self.live();
        let (waiting, invitation) = make(live.want.port.unwrap_or(live.settings.port), self.invitation_addresses())?;
        live.waiting = Some(waiting);
        Ok(invitation)
    }

    pub(crate) fn withdraw_code(&self) {
        self.live().waiting = None;
    }

    fn association_ended(&self, live: &Live, id: &str) {
        let connections = live.connections.iter().filter(|c| c.association.as_str() == id).map(|c| c.id).collect();
        live.close(|c| c.association.as_str() == id, CloseCode::PolicyViolation);
        live.cut_beside(|association| association.as_str() == id);
        self.core.association_ended(id, connections);
    }

    async fn remove(&self, id: &str) -> Result<(), ReachError> {
        {
            let mut live = self.live();
            let before = live.phones.len();
            live.phones.retain(|phone| phone.id.as_str() != id);
            if live.phones.len() != before {
                self.association_ended(&live, id);
                live.removals += 1;
                live.unwritten = Some("the removal has not yet been written".to_owned());
                self.publish_of(&live);
                // Even if the caller leaves while waiting for the file, the removal must reach it.
                self.seen.notify_one();
            } else if live.unwritten.is_none() {
                return Err(ReachError::NoSuchPhone);
            }
        }
        let _turn = self.turn().await?;
        let (phones, removals) = self.live().snapshot();
        self.store(phones, false, removals).await
    }

    async fn store(&self, phones: Vec<Phone>, set_aside: bool, removals: u64) -> Result<(), ReachError> {
        let mut host = self.live().host;
        if phones.is_empty() {
            host = None;
        } else if host.is_none() {
            // A pre-digest list can be edited with access off, before the listener has read the key.
            // A missing or locked key must not prevent a removal.
            if let Ok(key) = identity::load_or_make(&*self.secrets, true).await {
                let mut live = self.live();
                host = Some(*live.host.get_or_insert_with(|| key.public_key().digest()));
            }
        }
        let removal = {
            let live = self.live();
            live.removals == removals && live.unwritten.is_some()
        };
        let result = self.file.store(phones, set_aside, host, removal).await;
        let mut live = self.live();
        if live.removals == removals && live.unwritten.is_some() {
            live.unwritten = result.as_ref().err().map(ToString::to_string);
            if live.unwritten.is_some() {
                self.seen.notify_one();
            }
            self.publish_of(&live);
        }
        result.map_err(|error| ReachError::Storage(error.to_string()))
    }

    /// Takes back a phone that never heard that it was paired.
    pub(crate) async fn forget(&self, id: &AssociationId) {
        if let Err(error) = self.remove(id.as_str()).await {
            tracing::warn!(%error, "a phone that left its pairing is still in the list");
        }
    }

    /// The person has confirmed a phone. It is in the file when this returns, and known from then on. A phone that was paired
    /// before with the same key takes its old place.
    pub(crate) async fn add(&self, key: &PublicKey, name: &str, model: &str) -> Result<AssociationId, ReachError> {
        let id = AssociationId::random().map_err(|error| ReachError::Storage(error.to_string()))?;
        let phone = Phone {
            id: id.clone(),
            key: key.clone(),
            name: name.to_owned(),
            model: model.to_owned(),
            paired_at: now_ms(),
            last_seen_at: None,
            last_came_at: None,
        };
        let _turn = self.turn().await?;
        let (phones, set_aside, removals) = {
            let live = self.live();
            may_pair(&live)?;
            let others = live.phones.iter().filter(|other| other.key != phone.key).cloned();
            (others.chain([phone.clone()]).collect(), matches!(live.standing, Standing::Damaged(_)), live.removals)
        };
        self.store(phones, set_aside, removals).await?;
        let mut live = self.live();
        let live = &mut *live;
        if let Some(at) = live.phones.iter().position(|other| other.key == phone.key) {
            let old = live.phones.remove(at);
            self.association_ended(live, old.id.as_str());
        }
        live.phones.push(phone);
        live.standing = Standing::Good;
        self.publish_of(live);
        Ok(id)
    }

    /// A phone was paired, so access goes on. When the setting cannot be stored it is on until the core ends.
    pub(crate) async fn enable(&self) {
        let Ok(_turn) = self.settings_turn().await else { return };
        let settings = Settings { enabled: true, ..self.live().settings.clone() };
        let failed = self.core.store_settings(settings.clone()).await.err();
        self.apply(settings);
        if let Some(detail) = failed {
            let mut live = self.live();
            live.settings_problem = Some(Problem { reason: PhonesProblem::SettingsUnwritten, detail });
            self.publish_of(&live);
        }
    }

    /// The configuration for a client that dials for `alpn`, while that is open.
    fn open_for(&self, alpn: Alpn, tls: &Tls, outside: bool) -> Option<Arc<mixdog_reach_wire::rustls::ServerConfig>> {
        let live = self.live();
        if outside && (alpn == Alpn::Pairing || !live.settings.outside_on()) {
            return None;
        }
        match alpn {
            Alpn::Phone => live.is_open_to_phones().then(|| Arc::clone(&tls.phones)),
            Alpn::Page => live.is_open_to_phones().then(|| Arc::clone(&tls.page)),
            Alpn::Files => live.is_open_to_phones().then(|| Arc::clone(&tls.files)),
            Alpn::Pairing => (live.waiting.is_some() && !live.stopping).then(|| Arc::clone(&tls.pairing)),
        }
    }

    /// A phone whose key the handshake proved goes to the hub, if it is still wanted. From the question to the entry in
    /// `connections` nobody else has the lock.
    fn let_in(self: &Arc<Self>, outside: bool, key: &PublicKey, read: WsRead<PhoneStream>, write: WsWrite<PhoneStream>, cut: CancellationToken) {
        let accepted = {
            let mut live = self.live();
            let live = &mut *live;
            let digest = key.digest();
            let known = if live.is_open_to_phones() && (!outside || live.settings.outside_on()) {
                live.phones.iter_mut().find(|phone| phone.has_key(&digest))
            } else {
                None
            };
            let Some(phone) = known else {
                tracing::info!("a phone that was removed or shut out while it connected is not let in");
                return;
            };
            let (association, name) = (phone.id.clone(), phone.name.clone());
            if live.connections.iter().filter(|other| other.association == association).count() >= MOST_SOCKETS {
                tracing::debug!("a phone connects faster than its last connections are gone");
                return;
            }
            live.generations += 1;
            let generation = live.generations;
            // One id for each connection: two of one phone overlap, and each is attached to its own record.
            let peer_id = format!("{association}-{generation:x}");
            let talk = talk::of(&mut live.talks, &association);
            let (read, write) = (Hears(read, talk.clone()), Said(write, talk));
            self.core.attach_peer(generation, &peer_id, association.as_str(), &name);
            let mut accepted = match self.hub.attach(ConnectionOrigin::Relay { peer_id: peer_id.clone() }, read, write) {
                Ok(accepted) => accepted,
                Err(_) => {
                    tracing::warn!("a phone is not let in: the core has as many connections as it takes");
                    self.core.detach_peer(generation, &peer_id);
                    return;
                }
            };
            self.core.connect_peer(accepted.id, &peer_id, generation);
            // Who the caller is across reconnects: an operation of this phone's is found again by the next connection.
            accepted.authenticated_relay_credential = Some(association.as_str().to_owned());
            phone.last_seen_at = Some(now_ms());
            live.seen = true;
            // At most two connections of a phone: the last one stays until this one has initialized, any before it goes.
            let last = live.connections.iter().filter(|other| other.association == association && !other.sink.is_closed()).map(|other| other.generation).max();
            live.close(|other| other.association == association && Some(other.generation) != last, CloseCode::Normal);
            let connection =
                Connection { outside, generation, id: accepted.id, peer_id, association, sink: accepted.sink.clone(), initialized: Arc::new(Notify::new()) };
            let watching = watch_over(Arc::clone(self), generation, connection.sink.clone(), Arc::clone(&connection.initialized), last, cut);
            live.connections.push(connection);
            mixdog_rt::spawn("reach.connection", TaskClass::Control, watching);
            self.publish_of(live);
            accepted
        };
        self.seen.notify_one();
        self.core.serve(accepted);
    }

    fn let_page_in(self: &Arc<Self>, outside: bool, key: &PublicKey, stream: Box<PhoneStream>, end: CancellationToken) {
        if let Some((association, stream)) = self.beside(outside, key, stream, end, None) {
            self.core.serve_page(association.as_str(), stream);
        }
    }

    fn let_file_in(self: &Arc<Self>, outside: bool, key: &PublicKey, stream: Box<PhoneStream>, end: CancellationToken) {
        let heard = LastHeard::now();
        if let Some((association, stream)) = self.beside(outside, key, stream, end, Some(heard.clone())) {
            let talked = talk::of(&mut self.live().talks, &association).subscribe();
            self.core.serve_files(association.as_str(), FilesStream { stream, heard, talked });
        }
    }

    /// From the check of the key to taking a place nobody else has the lock.
    fn beside(
        self: &Arc<Self>,
        outside: bool,
        key: &PublicKey,
        stream: Box<PhoneStream>,
        end: CancellationToken,
        heard: Option<LastHeard>,
    ) -> Option<(AssociationId, PageStream)> {
        let mut live = self.live();
        if !live.is_open_to_phones() || (outside && !live.settings.outside_on()) {
            return None;
        }
        let digest = key.digest();
        let association = live.phones.iter().find(|phone| phone.has_key(&digest))?.id.clone();
        let own = live.beside.iter().enumerate().filter(|(_, other)| other.association == association && other.heard.is_some() == heard.is_some());
        if heard.is_none() {
            if own.count() >= 32 {
                return None;
            }
        } else if own.clone().count() >= files::MOST
            && let Some((at, _)) = own.min_by_key(|(_, other)| other.heard.as_ref().map(LastHeard::at))
        {
            // After a change of network the phone makes its file connections anew while the old ones still look alive here.
            live.beside.remove(at).end.cancel();
        }
        live.generations += 1;
        let generation = live.generations;
        live.beside.push(Beside { outside, generation, association: association.clone(), end: end.clone(), heard });
        let place = Place { inner: Arc::downgrade(self), generation };
        Some((association, PageStream { stream, end, _place: place }))
    }

    /// The connection `generation` is closing: the phone is gone from it, whatever becomes of its socket.
    fn left(&self, generation: u64) {
        let mut live = self.live();
        let live = &mut *live;
        let Some(connection) = live.connections.iter().find(|connection| connection.generation == generation) else { return };
        self.core.detach_peer(generation, &connection.peer_id);
        if let Some(phone) = live.phones.iter_mut().find(|phone| phone.id == connection.association) {
            phone.last_seen_at = Some(now_ms());
            live.seen = true;
        }
        self.publish_of(live);
        self.seen.notify_one();
    }

    async fn flush(&self) {
        self.note_seen().await;
        let Ok(_turn) = self.settings_turn().await else { return };
        let settings = {
            let live = self.live();
            if !matches!(live.settings_problem.as_ref().map(|p| p.reason), Some(PhonesProblem::SettingsUnwritten)) {
                return;
            }
            live.settings.clone()
        };
        if self.core.store_settings(settings.clone()).await.is_ok() {
            self.apply(settings);
        } else {
            self.seen.notify_one();
        }
    }

    /// A failed removal needs another turn even when no phone has connected since.
    async fn note_seen(&self) {
        let Ok(_turn) = self.turn().await else { return };
        let (phones, removals) = {
            let mut live = self.live();
            if (!std::mem::take(&mut live.seen) && live.unwritten.is_none()) || live.standing != Standing::Good {
                return;
            }
            live.snapshot()
        };
        if let Err(error) = self.store(phones, false, removals).await {
            tracing::warn!(%error, "the list of phones could not be stored");
        }
    }
}

/// A connection from its first moment to its last: the phone's older connection goes once this one works, or after a while,
/// and the socket of a connection that is closing is cut after its goodbye, whether the phone listens or not.
async fn watch_over(inner: Arc<Inner>, generation: u64, sink: ConnectionWriter, initialized: Arc<Notify>, older: Option<u64>, cut: CancellationToken) {
    let closing = sink.closed();
    if let Some(older) = older {
        tokio::select! {
            // Gone before it worked: the older one may still be the phone's only one.
            () = closing.cancelled() => {}
            () = async { tokio::select! { () = initialized.notified() => {}, () = mixdog_rt::time::sleep(inner.options.overlap) => {} } } => {
                inner.live().close(|other| other.generation == older, CloseCode::Normal);
            }
        }
    }
    closing.cancelled().await;
    inner.left(generation);
    mixdog_rt::time::sleep(inner.options.farewell).await;
    cut.cancel();
    inner.live().connections.retain(|connection| connection.generation != generation);
}

/// Space out writes, even when the disk keeps refusing them.
async fn keep_noting(inner: Arc<Inner>) {
    loop {
        tokio::select! {
            () = inner.stop.cancelled() => break,
            () = inner.seen.notified() => {}
        }
        tokio::select! {
            () = inner.stop.cancelled() => break,
            () = mixdog_rt::time::sleep(inner.options.seen_every) => {}
        }
        inner.flush().await;
    }
}

/// The port, open while somebody has a reason to connect. Whatever fails is reported and tried again.
async fn keep_listening(inner: Arc<Inner>) {
    let mut wants = inner.want.subscribe();
    let mut identity = None;
    #[cfg(windows)]
    let mut failures = 0;
    #[cfg(feature = "test-support")]
    let mut end_first = inner.options.end_first_listener;
    let hear = |of: Want, host: Option<KeyDigest>, listener: Listener| {
        let live = inner.live();
        inner.heard.send_replace(Heard { of, host, listener });
        inner.publish_of(&live);
    };
    'listen: while !inner.stop.is_cancelled() {
        let want = *wants.borrow_and_update();
        let Some(port) = want.port else {
            hear(want, None, Listener::default());
            tokio::select! { () = inner.stop.cancelled() => {}, _ = wants.changed() => {} }
            continue;
        };
        let opened = tokio::select! {
            () = inner.stop.cancelled() => break,
            opened = open(
                &inner,
                &mut identity,
                port,
                #[cfg(windows)]
                &mut failures,
            ) => opened,
        };
        let (reason, detail) = match opened {
            Ok(Opened {
                host,
                tls,
                source,
                #[cfg(windows)]
                image,
            }) => {
                #[cfg(feature = "test-support")]
                let source = if std::mem::take(&mut end_first) { listen::Source::Here(Vec::new()) } else { source };
                let started = Instant::now();
                inner.interfaces.send_replace(inner.core.interfaces());
                hear(want, Some(host), Listener { state: Listening::Listening, addresses: inner.addresses_at(port), ..Listener::default() });
                #[cfg(windows)]
                let mut firewall = std::pin::pin!(crate::firewall::watch(port, image, |answer| {
                    let live = inner.live();
                    inner.heard.send_modify(|heard| heard.listener.firewall = answer);
                    inner.publish_of(&live);
                }));
                #[cfg(not(windows))]
                let mut firewall = std::future::pending::<()>();
                let mut accepting = std::pin::pin!(source.accept(|stream, from| {
                    let outside = !crate::addresses::local_source(from.ip(), &inner.interfaces.borrow());
                    #[cfg(feature = "test-support")]
                    let outside = outside || (from.ip().is_loopback() && inner.options.outside_loopback);
                    if outside && !inner.live().settings.outside_on() {
                        return;
                    }
                    let Some(stranger) = inner.strangers.admit_from(from.ip(), outside) else { return };
                    let entering = receive(Arc::clone(&inner), stream, stranger, Arc::clone(&tls), Instant::now());
                    // A stranger can make TLS sign a handshake. Keep that off the desktop's two threads.
                    mixdog_rt::spawn("reach.enter", TaskClass::Work, entering);
                }));
                loop {
                    tokio::select! {
                        () = inner.stop.cancelled() => break 'listen,
                        _ = &mut accepting => break,
                        () = &mut firewall => unreachable!("the firewall watch lives with the listener"),
                        _ = wants.changed() => {
                            let next = *wants.borrow_and_update();
                            if next.port != Some(port) {
                                wants.mark_changed();
                                continue 'listen;
                            }
                            // The same port for another reason: it stays open, and whoever asked is answered.
                            let listener = inner.heard.borrow().listener.clone();
                            hear(next, Some(host), listener);
                        }
                    }
                }
                // A long-lived listener can be opened again at once. One that dies on startup must not spin.
                if started.elapsed() >= inner.options.retry {
                    continue;
                }
                (ListenerFailure::System, "the phone listener ended".to_owned())
            }
            Err(failure) => failure,
        };
        let failed = Listener { state: Listening::Failed, reason: Some(reason), detail: Some(detail), ..Listener::default() };
        // Once for each failure, not for each attempt.
        if inner.heard.borrow().listener != failed {
            tracing::warn!(?reason, detail = failed.detail, "phones cannot connect; it is tried again");
        }
        hear(want, None, failed);
        tokio::select! {
            () = inner.stop.cancelled() => {}
            _ = wants.changed() => {}
            () = mixdog_rt::time::sleep(inner.options.retry) => {}
        }
    }
    hear(Want::default(), None, Listener::default());
}

struct Opened {
    host: KeyDigest,
    tls: Arc<Tls>,
    source: listen::Source,
    #[cfg(windows)]
    image: Option<std::path::PathBuf>,
}

/// This PC's key, kept in `identity` once it is there, and the port.
async fn open(
    inner: &Arc<Inner>,
    identity: &mut Option<(KeyDigest, Arc<Tls>)>,
    port: u16,
    #[cfg(windows)] failures: &mut u32,
) -> Result<Opened, (ListenerFailure, String)> {
    let (host, tls) = match identity {
        Some((host, tls)) => (*host, Arc::clone(tls)),
        None => {
            let has_phones = {
                let live = inner.live();
                !live.phones.is_empty() || live.standing != Standing::Good
            };
            let key = identity::load_or_make(&*inner.secrets, has_phones).await.map_err(|error| {
                let reason = if error == IdentityError::Lost { ListenerFailure::KeyLost } else { ListenerFailure::KeyUnavailable };
                (reason, error.to_string())
            })?;
            let digest = key.public_key().digest();
            {
                let mut live = inner.live();
                if !live.phones.is_empty() && live.host.is_some_and(|expected| digest != expected) {
                    return Err((ListenerFailure::KeyLost, IdentityError::Lost.to_string()));
                }
                live.host = Some(digest);
            }
            let key: Arc<dyn Signer> = Arc::new(key);
            let system = |error: tls::TlsError| (ListenerFailure::System, error.to_string());
            let known: Arc<dyn ClientKeys> = Arc::new(Known(Arc::downgrade(inner)));
            let phones = tls::server_config(Arc::clone(&key), Arc::clone(&known)).map_err(system)?;
            let page = tls::page_server_config(Arc::clone(&key), known.clone()).map_err(system)?;
            let files = tls::files_server_config(Arc::clone(&key), known).map_err(system)?;
            let pairing = tls::pairing_server_config(Arc::clone(&key)).map_err(system)?;
            let made = (digest, Arc::new(Tls { page: Arc::new(page), phones: Arc::new(phones), files: Arc::new(files), pairing: Arc::new(pairing) }));
            identity.insert(made).clone()
        }
    };
    #[cfg(windows)]
    let (source, image) = crate::port_program::open(inner.io, &inner.options.bind, port, failures).await;
    #[cfg(not(windows))]
    let source = listen::bind(&inner.options.bind, port).map(listen::Source::Here);
    let source = source.map_err(|error| {
        let reason = if matches!(error, BindError::Taken(_)) { ListenerFailure::PortTaken } else { ListenerFailure::System };
        (reason, error.to_string())
    })?;
    Ok(Opened {
        host,
        tls,
        source,
        #[cfg(windows)]
        image,
    })
}

/// One socket from its accept to the hub or the pairing. It is among the strangers until then.
async fn receive(inner: Arc<Inner>, stream: TcpStream, stranger: Stranger, tls: Arc<Tls>, accepted: Instant) {
    if let Err(error) = stream.set_nodelay(true) {
        tracing::debug!(%error, "set_nodelay failed");
    }
    let cut = (*stranger.cut).clone();
    let deadline = accepted + inner.options.enter_within;
    let hello_by = accepted + Duration::from_secs(2);
    let outside = stranger.outside;
    let ends = stream.local_addr().and_then(|local| Ok((local.ip(), stream.peer_addr()?.ip())));
    let proved = |key: &PublicKey| {
        if outside {
            let mut live = inner.live();
            if let Some(phone) = live.phones.iter_mut().find(|p| p.key == *key) {
                phone.last_came_at = Some(now_ms());
                live.seen = true;
                inner.publish_of(&live);
                inner.seen.notify_one();
            }
        }
    };
    let entering = door::enter(
        Cut::new(stream, cut.clone()),
        &stranger,
        hello_by,
        |alpn| inner.open_for(alpn, &tls, outside),
        proved,
        inner.hub.limits(),
        &inner.core_version,
    );
    let entered = tokio::select! {
        biased;
        () = inner.stop.cancelled() => return,
        () = cut.cancelled() => return,
        entered = mixdog_rt::time::timeout_at(deadline, entering) => entered,
    };
    match entered {
        Ok(Ok(Entered::Phone { key, read, write })) => {
            drop(stranger);
            if !cut.is_cancelled() {
                mixdog_rt::spawn("reach.attach", TaskClass::Control, async move { inner.let_in(outside, &key, read, write, cut) });
            }
        }
        Ok(Ok(Entered::Page { key, stream })) => {
            drop(stranger);
            if !cut.is_cancelled() {
                inner.let_page_in(outside, &key, stream, cut);
            }
        }
        Ok(Ok(Entered::Files { key, stream })) => {
            drop(stranger);
            if !cut.is_cancelled() {
                inner.let_file_in(outside, &key, stream, cut);
            }
        }
        Ok(Ok(Entered::Pairing { key, socket })) => {
            let cable = match ends {
                Ok((local, peer)) => inner.is_over_cable(local, peer).await,
                Err(_) => false,
            };
            ceremony::greet(&inner, socket, key, deadline, stranger, cable).await;
        }
        Ok(Err(error)) => tracing::debug!(%error, "a socket at the phone listener did not get in"),
        Err(_) => tracing::debug!("a socket at the phone listener took too long"),
    }
}

impl Inner {
    /// Asks the system about the cable where waiting for it is allowed. No answer in time counts as no: then the person types digits.
    async fn is_over_cable(self: &Arc<Self>, local: IpAddr, peer: IpAddr) -> bool {
        use mixdog_rt::LaneToken as _;
        let Some(io) = self.options.route_io else { return false };
        let (core, cancel) = (Arc::clone(&self.core), self.stop.child_token());
        let _guard = cancel.clone().drop_guard();
        let asked = async { io.submit_wait(&cancel, move |lane| core.is_over_cable(lane, local, peer)).await.ok()?.await.ok() };
        mixdog_rt::time::timeout(Duration::from_secs(1), asked).await.ok().flatten().unwrap_or(false)
    }

    /// The first message of a phone that dialled for a pairing, against the code that is shown now. The one that knows the
    /// secret takes the code with it.
    pub(crate) fn hello(&self, key: &PublicKey, text: &str) -> ceremony::Greeting {
        let mut live = self.live();
        let Some(waiting) = &mut live.waiting else { return ceremony::Greeting::NobodyWaits };
        match waiting.host.hello(key, text) {
            Ok(challenges) => match live.waiting.take() {
                Some(waiting) => ceremony::Greeting::Right(Box::new(challenges), waiting.arrived),
                None => ceremony::Greeting::NobodyWaits,
            },
            Err(error) => ceremony::Greeting::Wrong(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bounds that were decided, against a change made for a test's sake.
    #[test]
    fn the_products_bounds() {
        let options = Options::default();
        assert_eq!(options.bind, [IpAddr::from([0, 0, 0, 0]), IpAddr::from([0u16; 8])]);
        assert_eq!((options.strangers, options.strangers_of_one, options.enter_within.as_secs()), (32, 4, 10));
        assert_eq!((options.overlap.as_secs(), options.farewell.as_secs(), options.seen_every.as_secs()), (30, 1, 300));
        assert_eq!((options.code_lasts.as_secs(), options.idle.as_secs(), options.screen_silence.as_secs()), (120, 600, 5));
    }
}
