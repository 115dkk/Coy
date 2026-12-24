//! The engine supervisor (ADR 0002, ADR 0009): it starts the engine host (`coy-engine`) when a desktop wants a page, gives the
//! desktop the way to it (`browser/surface/attach`), and ends the engine when nobody has a page any more.
//!
//! One program runs at a time, since its profile folder has one owner. It is told on its standard input where this core listens,
//! connects with a token that is good for this start and for showing pages alone ([`WayIn`], ADR 0029), and claims with the `hostId` it
//! was given ([`StartLine`]): that claim is the start's success. All who ask meanwhile wait for the same start. A program that ends by
//! itself is started again by the next one who asks, but not for a while when it has done so three times in a minute.
//!
//! The rules are here. The program and the connections are behind [`Launcher`] and [`Door`], so the rules are tested without either.

mod door;
mod program;

use std::any::Any;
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
use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceAttachParams;
use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceAttachResult;
use mixdog_app_protocol::v2::browser_surface::HostBrowserPagesParams;
use mixdog_core_api::CoreError;
use mixdog_core_api::DomainService;
use mixdog_core_api::HostError;
use mixdog_core_api::Reply;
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
use mixdog_rt::TaskClass;
use mixdog_rt::time::Instant;
use mixdog_rt::time::sleep;
use mixdog_rt::time::sleep_until;
use mixdog_rt::time::timeout;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::Notify;
use tokio::sync::watch;

pub use door::CoreDoor;
pub use program::EngineProgram;

use crate::connection_close::ConnectionOwner;

const ATTACH: &str = "browser/surface/attach";
const PAGES: &str = "host/browser/pages";

/// `capability` of a refusal, and `domain` of a failure.
const ENGINE: &str = "browserEngine";

/// From the start to the claim.
const CLAIM: Duration = Duration::from_secs(20);
/// From the question for a page to its answer.
const ANSWER: Duration = Duration::from_secs(20);
/// How long an engine without a page is kept. Not longer: a script that never ends goes on in Servo after its tab was closed, until the
/// engine ends. To start it again takes a second or two.
const IDLE: Duration = Duration::from_secs(20);
/// How long an engine that lost its connection, or was asked to end, may take to end.
const LEAVE: Duration = Duration::from_secs(5);
/// The longest the core's own end waits for the engine's.
const STOP: Duration = Duration::from_secs(1);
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
}

impl std::fmt::Debug for StartLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartLine").field("endpoint", &self.endpoint).field("host_id", &self.host_id).finish_non_exhaustive()
    }
}

/// Finds and starts the program.
#[async_trait]
pub trait Launcher: Send + Sync {
    async fn find(&self) -> Option<PathBuf>;
    /// The error is in words.
    async fn start(&self, program: &Path, line: StartLine) -> Result<Box<dyn Started>, String>;
}

/// The started program. Dropping it kills it.
#[async_trait]
pub trait Started: Send {
    /// Completes once the program has ended, with what it said last. Dropping the future loses nothing.
    async fn ended(&mut self) -> String;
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
    fn close(&self, connection: ConnectionId);
}

/// Why there is no page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoPage {
    NotInstalled,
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
    phase: watch::Sender<Phase>,
    usage: Mutex<Usage>,
    /// `usage` changed.
    used: Notify,
    /// Its connection is gone.
    lost: CancellationToken,
}

struct Usage {
    /// Those who wait for the start or for a page.
    asking: usize,
    /// What the engine said last of its pages. One that never says keeps its pages for as long as it runs, once it gave one.
    pages: Option<u32>,
    gave: bool,
    /// Since when nobody asks and no page is open, if so.
    since: Instant,
}

impl Usage {
    fn ends_at(&self) -> Option<Instant> {
        let empty = self.asking == 0 && self.pages.map_or(!self.gave, |count| count == 0);
        empty.then(|| self.since + IDLE)
    }
}

impl Run {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            host: HostId::from(format!("engine-{:032x}", rand::random::<u128>())),
            phase: watch::Sender::new(Phase::Starting),
            usage: Mutex::new(Usage { asking: 0, pages: None, gave: false, since: Instant::now() }),
            used: Notify::new(),
            lost: CancellationToken::new(),
        })
    }

    fn change(&self, change: impl FnOnce(&mut Usage)) {
        change(&mut locked(&self.usage));
        self.used.notify_one();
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
        self.0.change(|usage| {
            usage.asking -= 1;
            usage.since = Instant::now();
        });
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

struct Inner {
    launcher: Arc<dyn Launcher>,
    door: Arc<dyn Door>,
    profile: PathBuf,
    stop: CancellationToken,
    state: Mutex<State>,
    installed: AtomicBool,
}

pub struct EngineSupervisor(Arc<Inner>);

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
        data_dir: &Path,
        stop: &CancellationToken,
    ) -> Self {
        let door = Arc::new(CoreDoor::new(outgoing.clone()));
        let launcher = Arc::new(EngineProgram::new(native.clone()));
        let supervisor = EngineSupervisor::new(launcher, door.clone(), data_dir.join("engine").join("profile"), stop);
        supervisor.look().await;
        Self { supervisor, door }
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl EngineSupervisor {
    /// `stop`: the core is ending, and the engine ends with it at once.
    pub fn new(launcher: Arc<dyn Launcher>, door: Arc<dyn Door>, profile: PathBuf, stop: &CancellationToken) -> Arc<Self> {
        let (state, installed) = (Mutex::default(), AtomicBool::new(false));
        Arc::new(Self(Arc::new(Inner { launcher, door, profile, stop: stop.child_token(), state, installed })))
    }

    /// Looks for the program, for [`Self::capability`].
    pub async fn look(&self) {
        self.0.find().await;
    }

    /// What `initialize` says of the engine: whether the last look found it.
    pub fn capability(&self) -> CapabilityState {
        match self.0.installed.load(Ordering::Relaxed) {
            true => CapabilityState::Available,
            false => CapabilityState::Unavailable { detail: ENGINE_NOT_INSTALLED.to_owned() },
        }
    }

    /// A page for a desktop, from the engine that runs or from one started for it.
    pub async fn attach(&self, params: &BrowserSurfaceAttachParams) -> Result<BrowserSurfaceAttachResult, NoPage> {
        let params = serde_json::to_value(params).map_err(|error| NoPage::Failed(error.to_string()))?;
        loop {
            let asking = match self.0.join()? {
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
            let Ok(answer) = timeout(ANSWER, self.0.door.attach(&run.host, params.clone())).await else {
                self.0.give_up(run);
                return Err(NoPage::TimedOut);
            };
            match answer {
                Ok(page) => {
                    run.change(|usage| usage.gave = true);
                    // The error would quote what it could not read, the token among it.
                    return serde_json::from_value(page).map_err(|_| NoPage::Failed("The browser engine gave an answer the core cannot read.".to_owned()));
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
        if let Some(run) = self.0.serving(from) {
            run.change(|usage| {
                if count == 0 && usage.pages != Some(0) {
                    usage.since = Instant::now();
                }
                usage.pages = Some(count);
            });
        }
    }

    /// Ends the engine with the core. Returns when it is gone, and after [`STOP`] at the latest.
    pub async fn stop(&self) {
        self.0.stop.cancel();
        let current = locked(&self.0.state).current.clone();
        if let Some(run) = current
            && timeout(STOP, run.over()).await.is_err()
        {
            tracing::warn!("the browser engine was killed at the core's end and is not gone yet");
        }
    }
}

enum Joined {
    Asking(Asking),
    Leaving(Arc<Run>),
}

impl Inner {
    async fn find(&self) -> Option<PathBuf> {
        let program = self.launcher.find().await;
        self.installed.store(program.is_some(), Ordering::Relaxed);
        program
    }

    /// Joins the run there is, or starts one.
    fn join(self: &Arc<Self>) -> Result<Joined, NoPage> {
        let mut state = locked(&self.state);
        if self.stop.is_cancelled() {
            return Err(NoPage::NotServing);
        }
        if let Some(run) = &state.current {
            let leaving = matches!(*run.phase.borrow(), Phase::Leaving);
            return Ok(if leaving { Joined::Leaving(run.clone()) } else { Joined::Asking(Asking::of(run)) });
        }
        if let Some((until, words)) = &state.paused {
            if Instant::now() < *until {
                return Err(NoPage::FailedToStart(words.clone()));
            }
            state.paused = None;
        }
        let run = Run::new();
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
        // `_held` goes with this run, on every way out of it.
        let Some(WayIn { endpoint, token, held: _held }) = self.door.way_in(&run.host) else { return End::Wanted(NoPage::NotServing) };
        let profile = self.profile.to_string_lossy().into_owned();
        let line = StartLine { endpoint, token, host_id: run.host.as_str().to_owned(), profile, version: mixdog_rt::app_version().to_owned() };
        // Not given up by a stop: a start that is dropped halfway is killed by nobody but the system.
        let mut program = match self.launcher.start(&program, line).await {
            Ok(program) => program,
            Err(words) => return End::AtTheStart(words),
        };
        let connection = tokio::select! {
            biased;
            () = self.stop.cancelled() => return killed(&mut *program).await,
            words = program.ended() => return End::AtTheStart(words),
            connection = self.door.claimed(&run.host) => connection,
            () = sleep(CLAIM) => {
                program.kill();
                let words = timeout(LEAVE, program.ended()).await.unwrap_or_default();
                let late = format!("It did not connect to the core within {} seconds.", CLAIM.as_secs());
                return End::AtTheStart(if words.is_empty() { late } else { format!("{late}\n{words}") });
            }
        };
        run.phase.send_replace(Phase::Serving(connection));
        loop {
            tokio::select! {
                biased;
                () = self.stop.cancelled() => return killed(&mut *program).await,
                words = program.ended() => return End::Later(words),
                () = run.lost.cancelled() => return End::Later(self.gone(&mut *program).await),
                () = run.unused() => {
                    if self.leaves(run) {
                        self.door.close(connection);
                        self.gone(&mut *program).await;
                        return End::Wanted(NoPage::NotServing);
                    }
                }
            }
        }
    }

    /// Whether the unused engine leaves now. Decided under the lock that [`Self::join`] takes: one who asks at this moment has it
    /// either before the decision, or waits for the next.
    fn leaves(&self, run: &Run) -> bool {
        let _state = locked(&self.state);
        let unused = locked(&run.usage).ends_at().is_some_and(|at| at <= Instant::now());
        if unused {
            run.phase.send_replace(Phase::Leaving);
        }
        unused
    }

    /// The engine does not answer, though its connection lives: it is ended, and the next who asks gets another. Its other pages go with
    /// it. They stand still as well, for all of them are painted by the thread that is held up.
    fn give_up(&self, run: &Run) {
        let _state = locked(&self.state);
        // Several may have waited for the same answer, and one that has ended meanwhile is not to look alive again.
        run.phase.send_if_modified(|phase| {
            let serves = matches!(phase, Phase::Serving(_));
            if serves {
                *phase = Phase::Leaving;
            }
            serves
        });
        run.lost.cancel();
    }

    /// Waits for the end of a program that has no connection any more, and kills it when it does not come.
    async fn gone(&self, program: &mut dyn Started) -> String {
        tokio::select! {
            words = program.ended() => return words,
            () = sleep(LEAVE) => {}
            () = self.stop.cancelled() => {}
        }
        program.kill();
        timeout(LEAVE, program.ended()).await.unwrap_or_default()
    }

    fn serving(&self, connection: ConnectionId) -> Option<Arc<Run>> {
        let run = locked(&self.state).current.clone()?;
        let serves = matches!(*run.phase.borrow(), Phase::Serving(serving) if serving == connection);
        serves.then_some(run)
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
        &[ATTACH, PAGES]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        if req.method.as_str() != ATTACH {
            return Err(wrong_method("browser/surface", req.method.as_str()));
        }
        // The method table refuses these already, and this is the second line: the answer opens a page to whoever has it.
        if req.ctx.origin != Origin::Local || req.ctx.window.is_some() {
            return Err(CoreError::PermissionDenied { method: ATTACH.into(), origin: req.ctx.origin });
        }
        let params: BrowserSurfaceAttachParams = decode(&req)?;
        if params.url.trim().is_empty() {
            return Err(invalid("url", "an address"));
        }
        let page = tokio::select! {
            page = self.attach(&params) => page?,
            () = req.ctx.cancel.cancelled() => return Err(CoreError::ConnectionClosed),
        };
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
        if let Some(run) = self.0.serving(connection) {
            run.lost.cancel();
        }
    }
}

#[cfg(test)]
#[path = "engine_process/tests.rs"]
mod tests;
