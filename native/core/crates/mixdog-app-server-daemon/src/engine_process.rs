//! The engine supervisor (ADR 0002, ADR 0009): it starts the engine host (`coy-engine`) when a desktop wants a page, gives the
//! desktop the way to it (`browser/surface/attach`), and ends the engine when nobody has a page any more.
//!
//! Servo shows pages of this computer and the web separately (ADR 0030). Gecko shows the web too (ADR 0040).
//! Each has its own profile and can fail without stopping either of the others.
//!
//! One program runs at a time, since its profile folder has one owner. It is told on its standard input where this core listens,
//! connects with a token that is good for this start and for showing pages alone ([`WayIn`], ADR 0029), and claims with the `hostId` it
//! was given ([`StartLine`]): that claim is the start's success. All who ask meanwhile wait for the same start. A program that ends by
//! itself is started again by the next one who asks, but not for a while when it has done so three times in a minute.
//!
//! Whether anybody has a page is not the engine's to say alone, since one that a page has taken over could say so for ever. The desktops
//! say when a page is gone (`browser/surface/close`), and with a desktop's connection go the pages that it has.
//!
//! What pages have stored lies in the profiles. A person may have all of it thrown away (`browser/surface/clear`), and that is done here
//! because the programs have to be gone meanwhile.
//!
//! The rules are here. The program and the connections are behind [`Launcher`] and [`Door`], so the rules are tested without either.

mod door;
pub(crate) mod errand;
mod gecko;
mod program;

use std::any::Any;
use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;

use async_trait::async_trait;
use mixdog_app_protocol::error::INVALID_PARAMS;
use mixdog_app_protocol::v1::CapabilityState;
use mixdog_app_protocol::v1::ENGINE_NOT_INSTALLED;
use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignInTarget;
use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceAttachParams;
use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceAttachResult;
use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceCloseParams;
use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceEngine;
use mixdog_app_protocol::v2::browser_surface::HostBrowserPagesParams;
use mixdog_core_api::CoreError;
use mixdog_core_api::DomainService;
use mixdog_core_api::HostError;
use mixdog_core_api::Reply;
use mixdog_core_api::call::Caller;
use mixdog_core_api::call::CoreRequest;
use mixdog_core_api::host::CLAIMANT_CLOSED;
use mixdog_core_api::host::NO_CLAIMANT;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::HostId;
use mixdog_core_api::ids::Method;
use mixdog_core_api::service::Admit;
use mixdog_core_base::support::decode;
use mixdog_core_base::support::invalid;
use mixdog_core_base::support::wrong_method;
use mixdog_protocol::Origin;
use mixdog_rt::CancellationToken;
use mixdog_rt::InteractiveIo;
use mixdog_rt::MaintenanceIo;
use mixdog_rt::TaskClass;
use mixdog_rt::time::Instant;
use mixdog_rt::time::sleep;
use mixdog_rt::time::sleep_until;
use mixdog_rt::time::timeout;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use tokio::sync::Notify;
use tokio::sync::watch;

pub use door::CoreDoor;
pub use program::EngineProgram;

use crate::connection_close::ConnectionOwner;

const ATTACH: &str = "browser/surface/attach";
const SHARE: &str = "browser/surface/share";
const CLOSE: &str = "browser/surface/close";
const CLEAR: &str = "browser/surface/clear";
const PAGES: &str = "host/browser/pages";

/// `capability` of a refusal, and `domain` of a failure.
const ENGINE: &str = "browserEngine";

/// From the start to the claim.
const CLAIM: Duration = Duration::from_secs(20);
/// coy-gecko itself waits up to 45 seconds for Gecko. A virus scanner may see these files for the first time.
const GECKO_CLAIM: Duration = Duration::from_secs(60);
/// From the question for a page to its answer.
const ANSWER: Duration = Duration::from_secs(20);
/// How long an engine without a page is kept. Not longer: a script that never ends goes on in Servo after its tab was closed, until the
/// engine ends. To start it again takes a second or two. A desktop that lost its connection has as long to ask for its pages again.
const IDLE: Duration = Duration::from_secs(20);
/// How long an engine that lost its connection, or was asked to end, may take to end.
const LEAVE: Duration = Duration::from_secs(5);
/// Windows may hold on to a file for a moment after the end of the program that had it: so often is it tried to throw the profile away, and
/// this long lies in between.
const THROWS: usize = 10;
const BETWEEN: Duration = Duration::from_millis(200);
/// How long an engine has when the core ends. Servo writes the cookies of its pages at its own end and not before, so whoever has signed in on a page
/// that is still open would be signed out by the next start.
const PARTING: Duration = Duration::from_secs(2);
/// The longest the core's own end waits for the engine's.
const STOP: Duration = Duration::from_secs(3);
/// This many ends by itself in [`ENDS_WITHIN`], and the engine is left alone for [`PAUSE`].
const MOST_ENDS: usize = 3;
const ENDS_WITHIN: Duration = Duration::from_secs(60);
const PAUSE: Duration = Duration::from_secs(30);

/// What the program reads on its standard input: one line of JSON, and then the end.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartLine {
    /// `ws://127.0.0.1:<port>/rpc`.
    pub endpoint: String,
    /// Opens it once (`Authorization: Bearer`). Made for this start.
    pub token: String,
    /// The name the program claims with, new for each start.
    pub host_id: String,
    /// The folder that is the engine's alone.
    pub profile: String,
    /// This core's version: it refuses a client that states another as its own.
    pub version: String,
    /// What the engine shows. It judges every address by it.
    pub shows: BrowserSurfaceEngine,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gecko: Option<PathBuf>,
}

impl std::fmt::Debug for StartLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartLine").field("endpoint", &self.endpoint).field("host_id", &self.host_id).field("shows", &self.shows).finish_non_exhaustive()
    }
}

/// The file that says who knows the names of the web, or the folder it is in, by its device and its number there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameServers {
    pub device: u64,
    pub number: u64,
}

/// Finds and starts the program.
#[async_trait]
pub trait Launcher: Send + Sync {
    async fn find(&self) -> Option<PathBuf>;
    async fn find_gecko(&self) -> Option<PathBuf> {
        None
    }
    /// The program Gecko loads, not the host itself.
    async fn gecko_folder(&self) -> Result<PathBuf, NoPage> {
        Err(NoPage::GeckoNotInstalled)
    }
    /// Where a program that starts now may read who knows the names of the web. For as long as it runs it may read them nowhere else.
    /// `None` where there is no such file, or where a new one is no trouble.
    async fn name_servers(&self) -> Option<NameServers> {
        None
    }
    /// Another number once the person has set another proxy: a program goes by the one that there was when it started.
    fn proxies(&self) -> u64 {
        0
    }
    /// The error is in words.
    async fn start(&self, program: &Path, line: StartLine) -> Result<Box<dyn Started>, String>;
    /// Deletes the folder of a program that is gone, with all that is in it. The next one makes its own.
    async fn throw_away(&self, profile: &Path) -> Result<(), String>;
}

/// The started program. Dropping it kills it.
#[async_trait]
pub trait Started: Send {
    /// Completes once the program has ended, with what it said last. Dropping the future loses nothing.
    async fn ended(&mut self) -> String;
    /// Whether it ended by itself and says that it did all it had to: only then has Servo written the cookies of its pages. Asked when it has
    /// ended.
    fn went_well(&self) -> bool;
    fn kill(&self);
}

/// How one start of the program gets into the core.
pub struct WayIn {
    /// Where the core listens.
    pub endpoint: String,
    /// Lets one connection in, as the engine host it was made for.
    pub token: String,
    /// Dropped when that start is over, however it ends: then the token is forgotten, and whoever came in with it is out.
    pub held: Box<dyn Any + Send + Sync>,
}

/// The core's side of the program's connection.
#[async_trait]
pub trait Door: Send + Sync {
    /// A new way in for `host`; `None` for a core that takes no connections.
    fn way_in(&self, host: &HostId) -> Option<WayIn>;
    /// The connection that claimed as `host`, once one has.
    async fn claimed(&self, host: &HostId) -> ConnectionId;
    async fn attach(&self, host: &HostId, params: Value) -> Result<Value, HostError>;
    /// Asks for what is not a new page.
    async fn ask(&self, connection: ConnectionId, method: Method, params: Value) -> Result<Value, HostError>;
    fn close(&self, connection: ConnectionId);
}

/// Why there is no page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoPage {
    NotInstalled,
    GeckoNotInstalled,
    /// This core takes no connections, or is ending.
    NotServing,
    /// With what the program said last.
    FailedToStart(String),
    /// The program went while it was asked.
    Ended(String),
    TimedOut,
    /// The engine does not take the address, in its own words.
    Refused(String),
    /// It could not open the page.
    Failed(String),
}

impl From<NoPage> for CoreError {
    fn from(why: NoPage) -> Self {
        let unavailable = |detail: &str| CoreError::CapabilityUnavailable { capability: ENGINE.into(), detail: detail.into() };
        let failed = |code: &str, message: String| CoreError::DomainError {
            domain: ENGINE.into(),
            code: Some(code.into()),
            message: Some(message.into()),
            detail: None,
        };
        match why {
            NoPage::GeckoNotInstalled => unavailable(mixdog_app_protocol::v1::GECKO_NOT_INSTALLED),
            NoPage::NotInstalled => unavailable(ENGINE_NOT_INSTALLED),
            NoPage::NotServing => unavailable("notServing"),
            NoPage::FailedToStart(words) => failed("failedToStart", words),
            NoPage::Ended(words) => failed("ended", words),
            NoPage::TimedOut => failed("timedOut", "The browser engine did not answer in time.".to_owned()),
            NoPage::Refused(words) => failed("refused", words),
            NoPage::Failed(words) => failed("failed", words),
        }
    }
}

/// Where one run of the program is.
#[derive(Clone, Debug)]
enum Phase {
    Starting,
    Serving(ConnectionId),
    /// It was asked to end: nobody joins it, and the next one starts when it is gone.
    Leaving,
    Over(NoPage),
}

/// One run of the program, from the wish to start it to its end.
struct Run {
    host: HostId,
    /// Looked at before it was started.
    name_servers: Option<NameServers>,
    /// The proxies it started with ([`Launcher::proxies`]).
    proxies: u64,
    phase: watch::Sender<Phase>,
    usage: Mutex<Usage>,
    /// `usage` changed.
    used: Notify,
    /// Its connection is gone.
    lost: CancellationToken,
    retired: CancellationToken,
    /// It had the time to write what its pages have stored ([`Started::went_well`]).
    wrote: AtomicBool,
    /// It has heard what it is to forget before anything else is asked of it (`errand.rs`).
    prepared: tokio::sync::OnceCell<()>,
}

struct Usage {
    /// Those who wait for the start or for a page.
    asking: usize,
    /// The pages it gave that are not gone for a person, each with the connection of the desktop that asked for it last.
    held: HashMap<String, ConnectionId>,
    agents: std::collections::HashSet<String>,
    /// What the engine said last of its pages, if it ever did.
    pages: Option<u32>,
    /// Since when it is unused, if it is.
    since: Instant,
}

impl Usage {
    /// Nobody asks, and there is no page by the word of the desktops or by the engine's. Either is enough: an engine may say for ever that
    /// it has one, and a desktop may forget to say that one is gone.
    fn unused(&self) -> bool {
        self.unused_but_for(0)
    }

    /// The same with this many who ask.
    fn unused_but_for(&self, asking: usize) -> bool {
        self.asking == asking && self.agents.is_empty() && (self.held.is_empty() || self.pages == Some(0))
    }

    fn ends_at(&self) -> Option<Instant> {
        self.unused().then(|| self.since + IDLE)
    }
}

impl Run {
    fn new(name_servers: Option<NameServers>, proxies: u64) -> Arc<Self> {
        Arc::new(Self {
            host: HostId::from(format!("engine-{:032x}", rand::random::<u128>())),
            name_servers,
            proxies,
            phase: watch::Sender::new(Phase::Starting),
            usage: Mutex::new(Usage { asking: 0, held: HashMap::new(), agents: Default::default(), pages: None, since: Instant::now() }),
            used: Notify::new(),
            lost: CancellationToken::new(),
            retired: CancellationToken::new(),
            wrote: AtomicBool::new(false),
            prepared: tokio::sync::OnceCell::new(),
        })
    }

    fn change(&self, change: impl FnOnce(&mut Usage)) {
        let mut usage = locked(&self.usage);
        let before = usage.unused();
        change(&mut usage);
        if !before && usage.unused() {
            usage.since = Instant::now();
        }
        drop(usage);
        self.used.notify_one();
    }

    /// The connection is closed, and nobody has its pages any more.
    fn forget(&self, connection: ConnectionId) {
        self.change(|usage| usage.held.retain(|_, holder| *holder != connection));
    }

    /// The first phase from now on that `wanted` holds for.
    async fn reached(&self, wanted: impl FnMut(&Phase) -> bool) -> Phase {
        // The sender is this run's own, so it does not go while it is waited on.
        self.phase.subscribe().wait_for(wanted).await.map_or(Phase::Over(NoPage::NotServing), |phase| phase.clone())
    }

    async fn over(&self) -> NoPage {
        match self.reached(|phase| matches!(phase, Phase::Over(_))).await {
            Phase::Over(why) => why,
            _ => NoPage::NotServing,
        }
    }

    /// Nobody joins it from now on. One that has not claimed yet stays as it is, and so does one that has ended meanwhile, which is not to
    /// look alive again. Called under the lock of [`Inner::join`].
    fn leaves(&self) {
        self.phase.send_if_modified(|phase| {
            let serves = matches!(phase, Phase::Serving(_));
            if serves {
                *phase = Phase::Leaving;
            }
            serves
        });
    }

    /// Completes when nobody has wanted the engine for [`IDLE`].
    async fn unused(&self) {
        loop {
            let ends_at = locked(&self.usage).ends_at();
            match ends_at {
                Some(at) => tokio::select! {
                    () = sleep_until(at) => return,
                    () = self.used.notified() => {}
                },
                None => self.used.notified().await,
            }
        }
    }
}

/// Held by one who asks: the engine is not ended for want of use meanwhile.
struct Asking(Arc<Run>);

impl Asking {
    fn of(run: &Arc<Run>) -> Self {
        run.change(|usage| usage.asking += 1);
        Self(run.clone())
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        self.0.change(|usage| usage.asking -= 1);
    }
}

#[derive(Default)]
struct State {
    current: Option<Arc<Run>>,
    /// When the program ended by itself, the last [`ENDS_WITHIN`].
    ends: Vec<Instant>,
    /// Until when it is left alone, and why.
    paused: Option<(Instant, String)>,
}

/// How a run of the program ended.
enum End {
    /// The core wanted it so, or nothing was started.
    Wanted(NoPage),
    /// Before it had claimed, with what it said last.
    AtTheStart(String),
    Later(String),
}

/// What is known of one engine.
struct Inner {
    kind: BrowserSurfaceEngine,
    launcher: Arc<dyn Launcher>,
    door: Arc<dyn Door>,
    profile: PathBuf,
    stop: CancellationToken,
    state: Mutex<State>,
    /// The two Servo engines share this flag.
    installed: Arc<AtomicBool>,
}

pub struct EngineSupervisor {
    here: Arc<Inner>,
    web: Arc<Inner>,
    gecko: Arc<Inner>,
    agent: Arc<Inner>,
    agent_gecko: Arc<Inner>,
    pub(crate) directory: std::sync::OnceLock<std::sync::Weak<crate::agent_pages::AgentPages>>,
    pub(crate) sign_ins: std::sync::OnceLock<std::sync::Weak<crate::sign_ins::SignIns>>,
    installer: Option<Arc<gecko::Installer>>,
}

/// What the composition holds: the supervisor, and the door `serving::attach` opens for it.
#[derive(Clone)]
pub struct ComposedEngine {
    pub supervisor: Arc<EngineSupervisor>,
    pub door: Arc<CoreDoor>,
}

impl ComposedEngine {
    pub async fn new(
        outgoing: &Arc<mixdog_app_server::Outgoing>,
        native: &Arc<mixdog_core::run_host::native_tools::NativeToolPaths>,
        net: &mixdog_ai::netproxy::stack::NetworkStack,
        (io, writes, bulk): (InteractiveIo, MaintenanceIo, mixdog_rt::CpuBulk),
        data_dir: &Path,
        stop: &CancellationToken,
    ) -> Self {
        let door = Arc::new(CoreDoor::new(outgoing.clone()));
        let installer = gecko::Installer::open(data_dir, net.clients.clone(), outgoing.clone(), writes, bulk, stop).await;
        let launcher = Arc::new(EngineProgram::new(native.clone(), net.policy.clone(), io, writes, installer.clone()));
        let supervisor = EngineSupervisor::with_installer(launcher, door.clone(), &data_dir.join("engine"), stop, Some(installer));
        supervisor.look().await;
        Self { supervisor, door }
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl EngineSupervisor {
    /// `folder` holds the profiles. `stop`: the core is ending, and the engines end with it at once.
    pub fn new(launcher: Arc<dyn Launcher>, door: Arc<dyn Door>, folder: &Path, stop: &CancellationToken) -> Arc<Self> {
        Self::with_installer(launcher, door, folder, stop, None)
    }

    fn with_installer(
        launcher: Arc<dyn Launcher>,
        door: Arc<dyn Door>,
        folder: &Path,
        stop: &CancellationToken,
        installer: Option<Arc<gecko::Installer>>,
    ) -> Arc<Self> {
        let installed = Arc::new(AtomicBool::new(false));
        let one = |shows, profile| {
            let (launcher, door) = (launcher.clone(), door.clone());
            let installed = if matches!(shows, BrowserSurfaceEngine::Gecko | BrowserSurfaceEngine::AgentGecko) { Arc::default() } else { installed.clone() };
            Arc::new(Inner { kind: shows, launcher, door, profile, stop: stop.child_token(), state: Mutex::default(), installed })
        };
        let here = one(BrowserSurfaceEngine::Here, folder.join("profile"));
        let web = one(BrowserSurfaceEngine::Web, folder.join("web").join("profile"));
        let gecko = one(BrowserSurfaceEngine::Gecko, folder.join("gecko").join("profile"));
        let agent = one(BrowserSurfaceEngine::Agent, folder.join("agent/profile"));
        let agent_gecko = one(BrowserSurfaceEngine::AgentGecko, folder.join("agent-gecko/profile"));
        Arc::new(Self { here, web, gecko, agent, agent_gecko, installer, directory: Default::default(), sign_ins: Default::default() })
    }

    /// The runs there are now.
    fn runs(&self) -> impl Iterator<Item = Arc<Run>> {
        [&self.here, &self.web, &self.gecko, &self.agent, &self.agent_gecko].into_iter().filter_map(|engine| locked(&engine.state).current.clone())
    }

    /// The run whose program has this connection.
    fn serving(&self, connection: ConnectionId) -> Option<Arc<Run>> {
        self.runs().find(|run| matches!(*run.phase.borrow(), Phase::Serving(serving) if serving == connection))
    }

    /// Looks for the program, for [`Self::capability`].
    pub async fn look(&self) {
        self.here.find().await;
        self.gecko.find().await;
    }

    /// What `initialize` says of the engines: whether the last look found their program.
    pub fn capability(&self) -> CapabilityState {
        Self::availability(&self.here)
    }

    pub fn gecko_capability(&self) -> CapabilityState {
        Self::availability(&self.gecko)
    }

    fn availability(engine: &Inner) -> CapabilityState {
        match engine.installed.load(Ordering::Relaxed) {
            true => CapabilityState::Available,
            false => CapabilityState::Unavailable { detail: ENGINE_NOT_INSTALLED.to_owned() },
        }
    }

    /// A page for the desktop on the connection `from`, from the engine that runs or from one started for it.
    pub async fn attach(&self, wanted: &BrowserSurfaceAttachParams, from: ConnectionId) -> Result<BrowserSurfaceAttachResult, NoPage> {
        self.open(wanted, Some(from)).await.map(|(answer, _)| answer)
    }

    pub(crate) fn unresponsive(&self, connection: ConnectionId) {
        for engine in [&self.here, &self.agent, &self.agent_gecko] {
            let current = locked(&engine.state).current.clone();
            if let Some(run) = current
                && matches!(*run.phase.borrow(), Phase::Serving(id) if id == connection)
            {
                engine.give_up(&run);
                engine.door.close(connection);
                break;
            }
        }
    }

    pub(crate) fn end_agents(&self) {
        for engine in [&self.agent, &self.agent_gecko] {
            if let Some(run) = &locked(&engine.state).current {
                run.leaves();
                run.retired.cancel();
            }
        }
    }

    /// Only the desktop with the last attach may share, and never a tab that belongs to an agent.
    pub(crate) fn held(&self, kind: BrowserSurfaceEngine, page: &str, desktop: ConnectionId) -> Option<ConnectionId> {
        let engine = match kind {
            BrowserSurfaceEngine::Here => &self.here,
            BrowserSurfaceEngine::Web => &self.web,
            BrowserSurfaceEngine::Gecko => &self.gecko,
            _ => return None,
        };
        let run = locked(&engine.state).current.clone()?;
        let Phase::Serving(connection) = *run.phase.borrow() else { return None };
        let usage = locked(&run.usage);
        (*usage.held.get(page)? == desktop && !usage.agents.contains(page) && !run.lost.is_cancelled()).then_some(connection)
    }

    pub(crate) fn release(&self, connection: ConnectionId, page: &str) {
        if let Some(run) = self.serving(connection) {
            run.change(|usage| {
                usage.agents.remove(page);
            });
        }
    }

    fn engine(&self, kind: BrowserSurfaceEngine) -> &Arc<Inner> {
        match kind {
            BrowserSurfaceEngine::Here => &self.here,
            BrowserSurfaceEngine::Web => &self.web,
            BrowserSurfaceEngine::Gecko => &self.gecko,
            BrowserSurfaceEngine::Agent => &self.agent,
            BrowserSurfaceEngine::AgentGecko => &self.agent_gecko,
        }
    }

    pub(crate) async fn open(
        &self,
        wanted: &BrowserSurfaceAttachParams,
        from: Option<ConnectionId>,
    ) -> Result<(BrowserSurfaceAttachResult, ConnectionId), NoPage> {
        let engine = self.engine(wanted.engine);
        // The host judges addresses by the same rule as Servo on the web. It knows only here and web.
        let mut request = wanted.clone();
        request.engine = engine.shows();
        let mut params = serde_json::to_value(request).map_err(|error| NoPage::Failed(error.to_string()))?;
        if from.is_none() {
            params["agent"] = json!(true);
        }
        loop {
            let name_servers = match wanted.engine {
                // What this computer serves is found without them.
                BrowserSurfaceEngine::Here => None,
                _ => engine.launcher.name_servers().await,
            };
            let asking = match engine.join(name_servers)? {
                Joined::Asking(asking) => asking,
                Joined::Leaving(run) => {
                    run.over().await;
                    continue;
                }
            };
            let run = &asking.0;
            if let Phase::Over(why) = run.reached(|phase| !matches!(phase, Phase::Starting)).await {
                return Err(why);
            }
            self.prepare(engine, run).await;
            let Ok(answer) = timeout(ANSWER, engine.door.attach(&run.host, params.clone())).await else {
                engine.give_up(run);
                return Err(NoPage::TimedOut);
            };
            match answer {
                Ok(page) => {
                    // The error would quote what it could not read, the token among it.
                    let page: BrowserSurfaceAttachResult =
                        serde_json::from_value(page).map_err(|_| NoPage::Failed("The browser engine gave an answer the core cannot read.".to_owned()))?;
                    let Phase::Serving(connection) = *run.phase.borrow() else { return Err(NoPage::NotServing) };
                    run.change(|usage| {
                        let Some(from) = from else {
                            usage.agents.insert(page.page_id.clone());
                            return;
                        };
                        // With another page in its answer, the engine says that the one it was asked for again is gone.
                        if let Some(before) = &wanted.page_id {
                            usage.held.remove(before);
                        }
                        usage.held.insert(page.page_id.clone(), from);
                    });
                    if let Some(desktop) = from
                        && let Some(pages) = self.directory.get().and_then(std::sync::Weak::upgrade)
                    {
                        if let Some(before) = &wanted.page_id
                            && *before != page.page_id
                        {
                            pages.surface_closed(before);
                        }
                        pages.attached(connection, &page.page_id, desktop);
                    }
                    return Ok((page, connection));
                }
                Err(HostError::Rpc { code: INVALID_PARAMS, message, .. }) => return Err(NoPage::Refused(message)),
                Err(HostError::Rpc { message, .. }) => return Err(NoPage::Failed(message)),
                Err(HostError::Core(CoreError::CapabilityUnavailable { detail, .. })) if &*detail == NO_CLAIMANT => {
                    // It was gone before it was asked: the next one is.
                    run.lost.cancel();
                    run.over().await;
                }
                Err(HostError::Core(CoreError::CapabilityUnavailable { detail, .. })) if &*detail == CLAIMANT_CLOSED => {
                    run.lost.cancel();
                    return Err(run.over().await);
                }
                Err(HostError::Core(error)) => return Err(NoPage::Failed(error.to_string())),
            }
        }
    }

    /// The engine said how many pages it has open.
    fn pages(&self, from: ConnectionId, count: u32) {
        if let Some(run) = self.serving(from) {
            run.change(|usage| usage.pages = Some(count));
        }
    }

    /// A desktop said that the page is gone. Not only the one that has it may: its connection may be another by now, and nobody knows the
    /// name of a page that they were not given.
    fn close(&self, page: &str) {
        for run in self.runs() {
            run.change(|usage| {
                usage.held.remove(page);
            });
        }
        if let Some(pages) = self.directory.get().and_then(std::sync::Weak::upgrade) {
            pages.surface_closed(page);
        }
    }

    fn forget(&self, connection: ConnectionId) {
        for run in self.runs() {
            run.forget(connection);
        }
    }

    /// Throws away what the pages of all engines have stored, and the pages with it. Once it has begun it is done to the end, whoever waits.
    pub async fn clear(&self) -> Result<(), NoPage> {
        self.clear_of(BrowserSignInTarget::Person).await
    }

    async fn clear_profiles(profiles: Vec<Arc<Inner>>) -> Result<(), NoPage> {
        let clears = |engine: Arc<Inner>| mixdog_rt::spawn("engine-clear", TaskClass::Work, async move { engine.clear().await });
        let cleared: Vec<_> = profiles.into_iter().map(clears).collect();
        let mut whole = Ok(());
        for one in cleared {
            whole = whole.and(one.await.unwrap_or(Err(NoPage::NotServing)));
        }
        whole
    }

    /// Ends the engines with the core. Returns when they are gone, and after [`STOP`] at the latest.
    pub async fn stop(&self) {
        if let Some(installer) = &self.installer {
            installer.stop();
        }
        tokio::join!(self.here.end(), self.web.end(), self.gecko.end(), self.agent.end(), self.agent_gecko.end());
        // What they have written with their last breath is noted before the core is gone.
        if let Some(sign_ins) = self.sign_ins.get().and_then(std::sync::Weak::upgrade) {
            sign_ins.settled().await;
        }
    }
}

/// Stands in the place of a program while there is to be none: who asks for a page waits as for one that leaves.
struct Hold<'a> {
    engine: &'a Inner,
    run: Arc<Run>,
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        let mut state = locked(&self.engine.state);
        state.current = None;
        self.run.phase.send_replace(Phase::Over(NoPage::NotServing));
    }
}

enum Joined {
    Asking(Asking),
    Leaving(Arc<Run>),
}

impl Inner {
    async fn end(&self) {
        self.stop.cancel();
        let current = locked(&self.state).current.clone();
        if let Some(run) = current
            && timeout(STOP, run.over()).await.is_err()
        {
            tracing::warn!("the browser engine was killed at the core's end and is not gone yet");
        }
    }

    async fn find(&self) -> Option<PathBuf> {
        let program = if matches!(self.kind, BrowserSurfaceEngine::Gecko | BrowserSurfaceEngine::AgentGecko) {
            self.launcher.find_gecko().await
        } else {
            self.launcher.find().await
        };
        self.installed.store(program.is_some(), Ordering::Relaxed);
        program
    }

    fn shows(&self) -> BrowserSurfaceEngine {
        match self.kind {
            BrowserSurfaceEngine::Gecko => BrowserSurfaceEngine::Web,
            kind => kind,
        }
    }

    /// What this computer serves is asked for without a proxy.
    fn proxies(&self) -> u64 {
        if self.shows() != BrowserSurfaceEngine::Here { self.launcher.proxies() } else { 0 }
    }

    async fn clear(&self) -> Result<(), NoPage> {
        let _hold = self.hold().await?;
        let mut left = THROWS;
        loop {
            left -= 1;
            match self.launcher.throw_away(&self.profile).await {
                Err(words) if left == 0 => return Err(NoPage::Failed(words)),
                Err(_) => sleep(BETWEEN).await,
                Ok(()) => return Ok(()),
            }
        }
    }

    /// Ends the program that runs, and keeps the next from being started for as long as the answer is held.
    async fn hold(&self) -> Result<Hold<'_>, NoPage> {
        loop {
            let run = {
                let mut state = locked(&self.state);
                if self.stop.is_cancelled() {
                    return Err(NoPage::NotServing);
                }
                let Some(run) = &state.current else {
                    let run = Run::new(None, 0);
                    run.phase.send_replace(Phase::Leaving);
                    state.current = Some(run.clone());
                    return Ok(Hold { engine: self, run });
                };
                run.leaves();
                run.clone()
            };
            // One that has not claimed yet is sent away once it has.
            if !matches!(run.reached(|phase| !matches!(phase, Phase::Starting)).await, Phase::Serving(_)) {
                run.over().await;
            }
        }
    }

    /// Joins the run there is, or starts one. `name_servers`: as they are now.
    fn join(self: &Arc<Self>, name_servers: Option<NameServers>) -> Result<Joined, NoPage> {
        let mut state = locked(&self.state);
        if self.stop.is_cancelled() {
            return Err(NoPage::NotServing);
        }
        if let Some(run) = &state.current {
            // It would find no names, or go by a proxy of before. With a page open it stays all the same: the page is worth more.
            let moved = name_servers.is_some() && name_servers != run.name_servers || self.proxies() != run.proxies;
            if moved && locked(&run.usage).unused() {
                run.leaves();
            }
            let leaving = matches!(*run.phase.borrow(), Phase::Leaving);
            return Ok(if leaving { Joined::Leaving(run.clone()) } else { Joined::Asking(Asking::of(run)) });
        }
        if let Some((until, words)) = &state.paused {
            if Instant::now() < *until {
                return Err(NoPage::FailedToStart(words.clone()));
            }
            state.paused = None;
        }
        let run = Run::new(name_servers, self.proxies());
        let asking = Asking::of(&run);
        state.current = Some(run.clone());
        // A task of its own: who asked first may go, and the others still wait for it.
        mixdog_rt::spawn("engine-process", TaskClass::Work, self.clone().see_through(run));
        Ok(Joined::Asking(asking))
    }

    async fn see_through(self: Arc<Self>, run: Arc<Run>) {
        let end = self.live(&run).await;
        let mut state = locked(&self.state);
        let (why, words) = match end {
            End::Wanted(why) => (why, None),
            End::AtTheStart(words) => (NoPage::FailedToStart(words.clone()), Some(words)),
            End::Later(words) => (NoPage::Ended(words.clone()), Some(words)),
        };
        if let Some(words) = words {
            let now = Instant::now();
            state.ends.retain(|at| now.duration_since(*at) < ENDS_WITHIN);
            state.ends.push(now);
            tracing::warn!("the browser engine ended by itself, {} of {MOST_ENDS} times in a minute", state.ends.len());
            if state.ends.len() >= MOST_ENDS {
                state.ends.clear();
                state.paused = Some((now + PAUSE, words));
            }
        }
        state.current = None;
        run.phase.send_replace(Phase::Over(why));
    }

    async fn live(&self, run: &Run) -> End {
        let Some(program) = self.find().await else { return End::Wanted(NoPage::NotInstalled) };
        let gecko = if matches!(self.kind, BrowserSurfaceEngine::Gecko | BrowserSurfaceEngine::AgentGecko) {
            match self.launcher.gecko_folder().await {
                Ok(folder) => Some(folder),
                Err(why) => return End::Wanted(why),
            }
        } else {
            None
        };
        // `_held` goes with this run, on every way out of it.
        let Some(WayIn { endpoint, token, held: _held }) = self.door.way_in(&run.host) else { return End::Wanted(NoPage::NotServing) };
        let profile = self.profile.to_string_lossy().into_owned();
        let line = StartLine {
            endpoint,
            token,
            host_id: run.host.as_str().to_owned(),
            profile,
            version: mixdog_rt::app_version().to_owned(),
            shows: self.shows(),
            gecko,
        };
        // Not given up by a stop: a start that is dropped halfway is killed by nobody but the system.
        let mut program = match self.launcher.start(&program, line).await {
            Ok(program) => program,
            Err(words) => return End::AtTheStart(words),
        };
        let claim = if matches!(self.kind, BrowserSurfaceEngine::Gecko | BrowserSurfaceEngine::AgentGecko) { GECKO_CLAIM } else { CLAIM };
        let connection = tokio::select! {
            biased;
            () = self.stop.cancelled() => return killed(&mut *program).await,
            () = run.retired.cancelled() => return killed(&mut *program).await,
            words = program.ended() => return End::AtTheStart(words),
            connection = self.door.claimed(&run.host) => connection,
            () = sleep(claim) => {
                program.kill();
                let words = timeout(LEAVE, program.ended()).await.unwrap_or_default();
                let late = format!("It did not connect to the core within {} seconds.", claim.as_secs());
                return End::AtTheStart(if words.is_empty() { late } else { format!("{late}\n{words}") });
            }
        };
        run.phase.send_replace(Phase::Serving(connection));
        loop {
            tokio::select! {
                biased;
                () = self.stop.cancelled() => {
                    self.door.close(connection);
                    self.gone(run, &mut *program).await;
                    return End::Wanted(NoPage::NotServing);
                }
                () = run.retired.cancelled() => {
                    self.door.close(connection);
                    return killed(&mut *program).await;
                }
                words = program.ended() => {
                    // It has seen the end of its connection before this core did.
                    run.wrote.store(program.went_well(), Ordering::Relaxed);
                    return End::Later(words);
                }
                () = run.lost.cancelled() => return End::Later(self.gone(run, &mut *program).await),
                _ = run.reached(|phase| matches!(phase, Phase::Leaving)) => {
                    self.door.close(connection);
                    self.gone(run, &mut *program).await;
                    return End::Wanted(NoPage::NotServing);
                }
                () = run.unused() => self.dismiss(run),
            }
        }
    }

    /// The unused engine leaves now, if it still is. Decided under the lock that [`Self::join`] takes: one who asks at this moment has it
    /// either before the decision, or waits for the next.
    fn dismiss(&self, run: &Run) {
        let _state = locked(&self.state);
        if locked(&run.usage).ends_at().is_some_and(|at| at <= Instant::now()) {
            run.leaves();
        }
    }

    /// The engine does not answer, though its connection lives: it is ended, and the next who asks gets another. Its other pages go with
    /// it. They stand still as well, for all of them are painted by the thread that is held up.
    fn give_up(&self, run: &Run) {
        let _state = locked(&self.state);
        // First, or it would count as one that was sent away and not as one that failed.
        run.lost.cancel();
        run.leaves();
    }

    /// Waits for the end of a program that has no connection any more, and kills it when it does not come.
    async fn gone(&self, run: &Run, program: &mut dyn Started) -> String {
        tokio::select! {
            words = program.ended() => {
                run.wrote.store(program.went_well(), Ordering::Relaxed);
                return words;
            }
            () = sleep(LEAVE) => {}
            () = async {
                self.stop.cancelled().await;
                sleep(PARTING).await;
            } => {}
        }
        program.kill();
        timeout(LEAVE, program.ended()).await.unwrap_or_default()
    }
}

async fn killed(program: &mut dyn Started) -> End {
    program.kill();
    let _ = timeout(LEAVE, program.ended()).await;
    End::Wanted(NoPage::NotServing)
}

#[async_trait]
impl DomainService for EngineSupervisor {
    fn methods(&self) -> &'static [&'static str] {
        &["browser/agentPages/list", "browser/agentPages/close", ATTACH, SHARE, CLOSE, CLEAR, PAGES, gecko::READ, gecko::INSTALL, gecko::CANCEL, gecko::REMOVE]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        let method = req.method.as_str();
        if method == PAGES || !self.methods().contains(&method) {
            return Err(wrong_method("browser/surface", method));
        }
        // The method table refuses these already, and this is the second line: the answer opens a page to whoever has it.
        let from = match req.ctx.caller {
            Caller::Connection(from) if req.ctx.origin == Origin::Local && req.ctx.window.is_none() => from,
            _ => return Err(CoreError::PermissionDenied { method: method.into(), origin: req.ctx.origin }),
        };
        if method == SHARE || method.starts_with("browser/agentPages/") {
            let pages = self
                .directory
                .get()
                .and_then(std::sync::Weak::upgrade)
                .filter(|pages| pages.desktop(from))
                .ok_or_else(|| CoreError::PermissionDenied { method: method.into(), origin: req.ctx.origin })?;
            if method == SHARE {
                let params = decode(&req)?;
                return pages.share(from, params).await.map(Reply::Value).map_err(Into::into);
            }
            if method == "browser/agentPages/list" {
                return Ok(Reply::Value(pages.list()));
            }
            let BrowserSurfaceCloseParams { page_id } = decode(&req)?;
            pages.close(&page_id);
            return Ok(Reply::Value(json!({})));
        }
        if method.starts_with("browser/gecko/") {
            let installer = self.installer.as_ref().ok_or(NoPage::NotServing)?;
            // Removal holds the engine until its files are gone, even if the connection closes during the deletion.
            let status = if method == gecko::REMOVE {
                let (installer, engine) = (installer.clone(), self.gecko.clone());
                mixdog_rt::spawn("gecko-remove", TaskClass::Work, async move { installer.call(gecko::REMOVE, &engine).await })
                    .await
                    .map_err(|_| NoPage::NotServing)??
            } else {
                installer.call(method, &self.gecko).await?
            };
            return Ok(Reply::Value(json!(status)));
        }
        if method == CLOSE {
            let BrowserSurfaceCloseParams { page_id } = decode(&req)?;
            self.close(&page_id);
            return Ok(Reply::Value(json!({})));
        }
        if method == CLEAR {
            let params: mixdog_app_protocol::v2::browser_surface::BrowserSurfaceClearParams = decode(&req)?;
            self.clear_of(if params.which.is_some() { BrowserSignInTarget::Agents } else { BrowserSignInTarget::Person }).await?;
            return Ok(Reply::Value(json!({})));
        }
        let params: BrowserSurfaceAttachParams = decode(&req)?;
        if (matches!(params.engine, BrowserSurfaceEngine::Agent | BrowserSurfaceEngine::AgentGecko)
            || params.page_id.as_deref().is_some_and(|id| id.starts_with("agent-")))
            && !self.directory.get().and_then(std::sync::Weak::upgrade).is_some_and(|pages| pages.can_attach(from, &params))
        {
            return Err(invalid("pageId", "an open agent page"));
        }
        if params.url.trim().is_empty() {
            return Err(invalid("url", "an address"));
        }
        let page = tokio::select! {
            page = self.attach(&params, from) => page?,
            () = req.ctx.cancel.cancelled() => return Err(CoreError::ConnectionClosed),
        };
        // It closed while the page came. Its end may have been told before the page was noted, and is told once.
        if req.ctx.cancel.is_cancelled() {
            self.forget(from);
            return Err(CoreError::ConnectionClosed);
        }
        serde_json::to_value(page).map(Reply::Value).map_err(|_| invalid("result", "a page"))
    }

    /// Believed of the engine the core started alone.
    fn notify(&self, method: Method, params: Value, from: ConnectionId) -> Admit {
        if method.as_str() == PAGES
            && let Ok(HostBrowserPagesParams { count }) = serde_json::from_value(params)
        {
            self.pages(from, count);
        }
        Admit::Accepted
    }
}

impl ConnectionOwner for EngineSupervisor {
    fn connection_closed(&self, connection: ConnectionId) {
        if let Some(run) = self.serving(connection) {
            run.lost.cancel();
        }
        self.forget(connection);
        if let Some(pages) = self.directory.get().and_then(std::sync::Weak::upgrade) {
            pages.disconnected(connection);
        }
    }
}

#[cfg(test)]
#[path = "engine_process/tests.rs"]
mod tests;
