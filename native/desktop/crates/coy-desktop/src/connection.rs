//! The link to the core (ADR 0017, decisions 4 and 5).
//!
//! A tokio runtime on threads of its own finds or starts the core through `mixdog-launch` (Coy's names, ADR 0007),
//! connects the client, builds the presentation model and attaches it. What the GPUI side learns arrives as one
//! [`LinkEvent`] stream; what it asks for runs on the runtime ([`Core::spawn`]) and comes back as a future any executor
//! can await.

use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use coy_presentation::compaction::NotCompacted;
use coy_presentation::{ChangeReceiver, PresentationModel};
use mixdog_app_protocol::v1::HostCapabilities;
use mixdog_app_protocol::v2::host::HostUpdateCommandParams;
use mixdog_app_protocol::v2::thread::ThreadListResponse;
use mixdog_app_server_client::ctl::{CtlClient, CtlError, StopMode, StopReason};
use mixdog_app_server_client::discovery::DiscoveryError;
use mixdog_app_server_client::{
    CallOptions, ClientError, ClientEvent, ClientInfo, ConnectOptions, ConnectionStatus, InitializeCapabilities, ProtocolClient, ProtocolClientExt,
    ReplyAddress, RpcNotification, ServerRequest, ServerRequestAnswer, Target, connect, engine::Client, ws::WsConnector,
};
use mixdog_launch::crash_capture::exit_record::describe_exit;
use mixdog_launch::crash_capture::spawn_capture::SpawnCapture;
use mixdog_launch::ensure_core::{CoreHost, CoreView, EnsureError, EnsureOptions, POLL, SystemHost, client_error_line, wait_for_core};
use mixdog_protocol::{ConnectionKind, SectionName, ThreadSummary};
use serde_json::{Value, json};
use tokio::runtime::{Handle, Runtime};
use tokio::sync::{broadcast::error::RecvError, mpsc, oneshot, watch};

use crate::attachments::{self, Prompt};
use crate::{idle, updates};

/// The core's message to show a notification, and its question whether this desktop can.
pub const SHOW_NOTIFICATION: &str = "host/notification/show";
const UPDATE: &str = "host/update/command";
const NOTIFICATION_STATUS: &str = "host/notification/status";

/// Tells a core that the desktop that starts it looks for newer versions, or that the person does not want anybody to: then it does not ask
/// GitHub as well (`mixdog_core_domains::domains::update`).
const LOOKS_FOR_UPDATES: &str = "COY_DESKTOP_LOOKS_FOR_UPDATES";

/// How many sessions the side panel knows, archived ones and those of sub-agents among them (the newest first).
const LIST_LIMIT: usize = 5000;

/// What the connection banner shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkStatus {
    /// Finding or starting the core, then the first handshake.
    Connecting,
    Ready,
    Reconnecting {
        attempt: u32,
    },
    /// Terminal: the core could not be found or started, or the client closed.
    Closed {
        reason: String,
        /// It is this version's own core that cannot be started or ends at its start. The version before may do better.
        own_core: bool,
    },
    /// Terminal: the core that runs is another version of Coy, and a core takes clients of its own version only. It goes on
    /// for whoever uses it until the person has it stopped ([`Begin::Replace`]).
    OtherVersion {
        app: String,
        core: String,
    },
    /// That core finishes the work it has and ends. This desktop then starts its own.
    Replacing {
        running: usize,
    },
    /// Terminal: the core this desktop started ended while the desktop was attached to it (its exit in words).
    Exited {
        exit: String,
        /// Somebody has told it to, as the setup does before it takes Coy away.
        told: bool,
    },
}

impl LinkStatus {
    /// The link has ended and only the person starts it again.
    pub fn ended(&self) -> bool {
        matches!(self, LinkStatus::Closed { .. } | LinkStatus::Exited { .. } | LinkStatus::OtherVersion { .. })
    }

    /// What a client that closed for good leaves behind.
    fn closed(error: &ClientError) -> Self {
        match error {
            ClientError::VersionRefused { server_version, client_version, .. } => {
                LinkStatus::OtherVersion { app: client_version.clone(), core: server_version.clone() }
            }
            other => LinkStatus::Closed { reason: client_error_line(other), own_core: false },
        }
    }
}

/// Why there is no core. One that is not ready in time may only be slow, and one that waits for a decision of the person's would do so with any
/// version.
fn no_core(error: &EnsureError) -> LinkStatus {
    let own_core = matches!(error, EnsureError::Spawn { .. } | EnsureError::EndedBeforeServing { .. });
    LinkStatus::Closed { reason: error.to_string(), own_core }
}

/// What a new link does first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Begin {
    /// Finds the core that runs, or starts one.
    Connect,
    /// Has the core of another version finish its work and end, then connects.
    Replace,
    /// Takes that back: the core goes on, and connecting finds it of another version again.
    Keep,
}

/// The link's state across the links the person starts, without a window: the status the banner shows, and the generation
/// of the link it follows. What an older link still sends is dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkState {
    pub status: LinkStatus,
    generation: u64,
}

impl Default for LinkState {
    fn default() -> Self {
        LinkState { status: LinkStatus::Connecting, generation: 1 }
    }
}

impl LinkState {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// A status from the link of `generation`; true when the state changed. Statuses of a link another one replaced are
    /// dropped, and an ended link stays ended until the person starts the next.
    pub fn on_status(&mut self, generation: u64, status: LinkStatus) -> bool {
        if generation != self.generation || self.status.ended() || self.status == status {
            return false;
        }
        self.status = status;
        true
    }

    /// Whether the person can start a new link with `begin` now. Connecting again is offered once the link has ended, never
    /// while the client still reconnects on its own.
    pub fn offers(&self, begin: Begin) -> bool {
        match begin {
            Begin::Connect => self.status.ended(),
            Begin::Replace => matches!(self.status, LinkStatus::OtherVersion { .. }),
            Begin::Keep => matches!(self.status, LinkStatus::Replacing { .. }),
        }
    }

    /// Starts over, under a new generation the next link's events carry. `None` when `begin` is not offered.
    pub fn begin(&mut self, begin: Begin) -> Option<u64> {
        if !self.offers(begin) {
            return None;
        }
        self.generation += 1;
        self.status = if begin == Begin::Replace { LinkStatus::Replacing { running: 0 } } else { LinkStatus::Connecting };
        Some(self.generation)
    }
}

impl From<&ConnectionStatus> for LinkStatus {
    fn from(status: &ConnectionStatus) -> Self {
        match status {
            ConnectionStatus::Ready { .. } => LinkStatus::Ready,
            ConnectionStatus::Reconnecting { attempt } => LinkStatus::Reconnecting { attempt: *attempt },
            ConnectionStatus::Closed { reason } => LinkStatus::closed(reason),
        }
    }
}

/// The connected client and the model attached to it.
pub struct Attachment {
    pub core: Core,
    pub changes: ChangeReceiver,
}

pub enum LinkEvent {
    Status(LinkStatus),
    Attached(Attachment),
    Updater,
    Update(HostUpdateCommandParams, ReplyAddress),
    /// An app-feed notification the session list follows (`thread/started`, `thread/summary/updated`, …).
    App(RpcNotification),
    SetupChange {
        thread: String,
        id: String,
    },
    /// The client missed events or reconnected: the session list reads `thread/list` again.
    Relist,
}

/// The runtime the client lives on. Dropping it stops the client.
pub struct Link {
    runtime: Runtime,
}

impl Link {
    /// Starts the runtime and the connection. Events arrive on the returned receiver until the client closes. The core words
    /// its notifications in `language`.
    pub fn start(begin: Begin, language: &'static str) -> std::io::Result<(Link, mpsc::UnboundedReceiver<LinkEvent>)> {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("coy-link").enable_all().build()?;
        let (events, receiver) = mpsc::unbounded_channel();
        runtime.spawn(run(begin, language, events));
        Ok((Link { runtime }, receiver))
    }

    pub fn handle(&self) -> Handle {
        self.runtime.handle().clone()
    }
}

/// What the core calls this device: it takes a client's title for that.
pub const DEVICE: &str = "Coy";

/// What this program says of itself at `initialize`: the desktop, at the release version the core's gate compares.
pub fn client_info() -> ClientInfo {
    ClientInfo {
        name: "coy-desktop".to_owned(),
        title: Some(DEVICE.to_owned()),
        version: mixdog_rt::app_version().to_owned(),
        kind: ConnectionKind::Desktop,
        build: None,
    }
}

/// The local core through its discovery file, every pending approval (as the terminal declares), and no thread folded
/// twice: the presentation model observes the feeds itself. Of the host roles (ADR 0015, decision 9) it shows notifications
/// and answers for newer versions.
fn connect_options(events: mpsc::UnboundedSender<LinkEvent>) -> ConnectOptions {
    let mut options = ConnectOptions::new(Target { id: "local".to_owned() }, Arc::new(WsConnector::local()), client_info());
    let host = HostCapabilities { notifications: true, updater: !crate::smoke::active(), ..HostCapabilities::default() };
    options.capabilities =
        InitializeCapabilities { approvals_inbox: Some(true), open_pages: Some(true), host: Some(host), ..InitializeCapabilities::default() };
    options.thread_reducer = Some(Arc::new(crate::setup::Changes(events)));
    options
}

/// Takes the host role and says in which language the core words its notifications. Both end with their connection.
async fn take_host_role(client: Arc<Client>, language: &'static str, events: mpsc::UnboundedSender<LinkEvent>) {
    // An id for each program: of two the newest serves, and the other one again once that is gone.
    let claim = json!({ "hostId": format!("coy-desktop:{}", std::process::id()), "serves": [SHOW_NOTIFICATION, NOTIFICATION_STATUS, UPDATE] });
    let words = json!({ "key": "displayPreferences", "value": { "language": language } });
    for (method, params) in [("host/claim", claim), ("host/state/set", words)] {
        if let Err(error) = client.call_raw(method, params, CallOptions::default()).await {
            log::warn!("{method} failed, so this window shows no notifications: {error}");
            return;
        }
        if method == "host/claim" && !crate::smoke::active() {
            let _ = events.send(LinkEvent::Updater);
        }
    }
}

/// Says that this PC shows notifications, and for how long nobody has used it: the core archives and deletes old sessions, where
/// the person chose that, only at a computer at rest (ADR 0020). It is answered also where the system does not tell the time.
async fn answer_status(client: Arc<Client>, address: ReplyAddress) {
    let status = json!({ "supported": true, "idleSeconds": idle::seconds().await });
    if let Err(error) = client.respond(address, ServerRequestAnswer::Result(status)).await {
        log::debug!("{NOTIFICATION_STATUS} was not answered: {error}");
    }
}

/// Tells the core which sessions the person is looking at: they need no notification.
async fn tell_screen(client: &Client, sessions: Vec<String>) {
    if let Err(error) = client.notify("ui/screenSessions/changed", json!({ "sessionIds": sessions })).await {
        log::debug!("the core was not told what is on screen: {error}");
    }
}

async fn run(begin: Begin, language: &'static str, events: mpsc::UnboundedSender<LinkEvent>) {
    let send = |event| {
        let _ = events.send(event);
    };
    // The desktop owns the core it starts: an ordinary child, not a detached one. The host keeps that child's capture,
    // which `ensure_core` drops, so the desktop learns when the core it started ends.
    let env = vec![(LOOKS_FOR_UPDATES.into(), "1".into())];
    let options = EnsureOptions { detached: false, log: Arc::new(|line: &str| log::info!("{line}")), env, ..EnsureOptions::default() };
    let host = KeepCapture { inner: SystemHost::new(&options), capture: Mutex::new(None) };
    let waiting = |running| send(LinkEvent::Status(LinkStatus::Replacing { running }));
    match begin {
        // An update has left the core of the version before running, and nobody uses it any more.
        Begin::Connect if left_over(&host) => {
            if let Err(error) = stop_running(&host, waiting).await {
                log::warn!("the core of the version before could not be ended: {error}");
            }
        }
        Begin::Connect => {}
        Begin::Replace => {
            if let Err(error) = stop_running(&host, waiting).await {
                send(LinkEvent::Status(LinkStatus::Closed { reason: error.to_string(), own_core: false }));
                return;
            }
        }
        Begin::Keep => keep_running(&host).await,
    }
    send(LinkEvent::Status(LinkStatus::Connecting));
    let view = match wait_for_core(&host, options.ready_timeout, POLL).await {
        Ok(view) => view,
        Err(error) => {
            send(LinkEvent::Status(no_core(&error)));
            return;
        }
    };
    let started = host.started(&view);
    let client = match connect(connect_options(events.clone())).await {
        Ok(client) => Arc::new(client),
        Err(error) => {
            send(LinkEvent::Status(LinkStatus::closed(&error)));
            return;
        }
    };
    // Subscribed before the model attaches, so no status after this point is missed.
    let mut client_events = client.events();
    let (model, changes) = PresentationModel::new();
    model.attach_client(client.clone());
    let screen = Arc::new(watch::Sender::new(Vec::new()));
    let mut on_screen = screen.subscribe();
    // This task holds `screen` too, so that the wait for a change below ends with the link and not before.
    let core = Core { client: client.clone(), model, handle: Handle::current(), screen: screen.clone() };
    send(LinkEvent::Attached(Attachment { core, changes }));
    send(LinkEvent::Status(LinkStatus::from(&client.status())));
    tokio::spawn(take_host_role(client.clone(), language, events.clone()));
    let heard = watch::Sender::new(true);
    let mut exited = Box::pin(core_exit(started, heard.subscribe()));
    loop {
        let event = tokio::select! {
            (exit, told) = &mut exited => {
                // The core this desktop started is gone: say how it ended, and stop the client's reconnecting, which
                // would only knock on a closed port. Retry starts a core again.
                send(LinkEvent::Status(LinkStatus::Exited { exit, told }));
                client.close().await;
                break;
            }
            _ = on_screen.changed() => {
                let sessions = on_screen.borrow_and_update().clone();
                tell_screen(&client, sessions).await;
                continue;
            }
            event = client_events.recv() => event,
        };
        match event {
            Ok(ClientEvent::Status(status)) => {
                let ready = matches!(status, ConnectionStatus::Ready { .. });
                heard.send_replace(ready);
                let closed = matches!(status, ConnectionStatus::Closed { .. });
                send(LinkEvent::Status(LinkStatus::from(&status)));
                if ready {
                    tokio::spawn(take_host_role(client.clone(), language, events.clone()));
                    let sessions = screen.borrow().clone();
                    tell_screen(&client, sessions).await;
                    send(LinkEvent::Relist);
                }
                if closed {
                    break;
                }
            }
            Ok(ClientEvent::Notification(notification)) => send(LinkEvent::App(notification)),
            Ok(ClientEvent::ServerRequest(ServerRequest::HostUpdateCommand { params, .. }, address)) => {
                send(LinkEvent::Update(params, address));
            }
            Ok(ClientEvent::ServerRequest(ServerRequest::HostNotificationStatus { .. }, address)) => {
                // Beside this loop, which the system's answer must not hold up.
                tokio::spawn(answer_status(client.clone(), address));
            }
            Err(RecvError::Lagged(_)) => {
                send(LinkEvent::Status(LinkStatus::from(&client.status())));
                send(LinkEvent::Relist);
            }
            Err(RecvError::Closed) => break,
            Ok(_) => {}
        }
    }
}

fn left_over(host: &impl CoreHost) -> bool {
    host.read_discovery().is_ok_and(|view| view.is_some_and(|view| host.runs(view.discovery.pid) && updates::start::is_left_over(&view)))
}

/// How often the desktop looks at a core that finishes its work.
const STOP_POLL: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 500 });

/// The core that runs and its control listener; `None` when no core runs.
fn running_core(host: &impl CoreHost) -> Result<Option<(u32, CtlClient)>, CtlError> {
    let Some(view) = host.read_discovery()? else { return Ok(None) };
    let pid = view.discovery.pid;
    Ok(host.runs(pid).then(|| (pid, CtlClient::new(view.discovery.control_endpoint()))))
}

/// Has the core that runs finish the work it has and end: nothing is cancelled, and it takes nothing new meanwhile
/// (`/mgmt/stop`, `whenIdle`). `waiting` hears how much still runs. Resolves once the core's process is gone.
async fn stop_running(host: &impl CoreHost, waiting: impl Fn(usize)) -> Result<(), CtlError> {
    let Some((pid, core)) = running_core(host)? else { return Ok(()) };
    let mut status = core.stop(StopMode::WhenIdle, StopReason::UserStop, None).await?;
    while host.runs(pid) {
        waiting(status.running.len());
        tokio::time::sleep(STOP_POLL).await;
        // No answer is no news: a core about to end closes its listener first.
        if let Ok(next) = core.status().await {
            status = next;
        }
    }
    Ok(())
}

/// Has the core that is finishing its work go on after all. When it is too late for that, it ends, and connecting starts
/// this desktop's own.
async fn keep_running(host: &impl CoreHost) {
    let Ok(Some((_, core))) = running_core(host) else { return };
    if let Ok(Some(drain)) = core.status().await.map(|status| status.drain)
        && let Err(error) = core.cancel_drain(&drain.drain_id).await
    {
        log::warn!("the other version could not be kept: {error}");
    }
}

/// So long the core may take to end when it is told to: it stops what it does in good order, and writes that down.
const TO_END: Duration = Duration::from_secs(20);

/// Has the core that runs stop all that it does and end, and comes back when its process is gone. One that does not end in time is ended by the
/// system. Nothing else in the program may still be connected to it. It blocks, so it is not for the thread of the windows.
pub fn end_core() {
    let ends = async {
        let host = SystemHost::new(&EnsureOptions::default());
        let Some((pid, core)) = running_core(&host).inspect_err(|error| log::warn!("nobody knows which core runs: {error}")).ok().flatten() else { return };
        let until = tokio::time::Instant::now() + TO_END;
        match tokio::time::timeout(TO_END, core.stop(StopMode::Force, StopReason::UserStop, None)).await {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => log::warn!("the core was told to end: {error}"),
            Err(_) => log::warn!("the core does not answer"),
        }
        while host.runs(pid) {
            if tokio::time::Instant::now() > until {
                log::warn!("the core {pid} did not end, so the system ends it: {:?}", coy_standby::end_other(pid));
                break;
            }
            tokio::time::sleep(STOP_POLL).await;
        }
    };
    on_its_own(ends);
}

/// Tells the core that runs to end, without waiting for that.
pub fn tell_core_to_end() {
    on_its_own(async {
        if let Ok(Some((_, core))) = running_core(&SystemHost::new(&EnsureOptions::default())) {
            let _ = tokio::time::timeout(Duration::from_millis(500), core.stop(StopMode::Force, StopReason::UserStop, None)).await;
        }
    });
}

fn on_its_own(work: impl Future<Output = ()>) {
    match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime.block_on(work),
        Err(error) => log::warn!("the core was not told to end: {error}"),
    }
}

/// The machine as `ensure_core` sees it, keeping the capture of the core it starts.
struct KeepCapture {
    inner: SystemHost,
    capture: Mutex<Option<SpawnCapture>>,
}

impl KeepCapture {
    /// The capture of the serving core when this desktop started it (another launcher may have won the start).
    fn started(&self, view: &CoreView) -> Option<SpawnCapture> {
        let capture = self.capture.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
        (capture.snapshot().pid == Some(view.discovery.pid)).then_some(capture)
    }
}

impl CoreHost for KeepCapture {
    fn read_discovery(&self) -> Result<Option<CoreView>, DiscoveryError> {
        self.inner.read_discovery()
    }

    fn runs(&self, pid: u32) -> bool {
        self.inner.runs(pid)
    }

    fn launch(&self) -> Result<SpawnCapture, EnsureError> {
        let capture = self.inner.launch()?;
        *self.capture.lock().unwrap_or_else(PoisonError::into_inner) = Some(capture.clone());
        Ok(capture)
    }
}

/// How often the desktop looks at the core it started.
const EXIT_POLL: Duration = Duration::from_millis(250);

/// Resolves with the exit, in words, of the core this desktop started, and whether it ended because it was told to; never for a core it found
/// running. It looks only while the core is not `heard`: a program that waits in the tray for days is not to wake up four times a second for this.
async fn core_exit(started: Option<SpawnCapture>, mut heard: watch::Receiver<bool>) -> (String, bool) {
    let Some(capture) = started else { return std::future::pending().await };
    loop {
        // Without the other end the link goes, and this with it.
        let _ = heard.wait_for(|heard| !heard).await;
        let record = capture.snapshot();
        if record.exited_at.is_some() {
            return (exit_words(&capture), capture.summary().exit_code == Some(0));
        }
        tokio::time::sleep(EXIT_POLL).await;
    }
}

/// The core's own reason when it wrote one, else the signal or code, then the error line it printed, if any (its last
/// line is usually a progress line, which says nothing of the exit).
fn exit_words(capture: &SpawnCapture) -> String {
    let summary = capture.summary();
    let code = summary.exit_code.and_then(|code| i32::try_from(code).ok());
    let how = summary.exit_reason.filter(|reason| !reason.is_empty()).unwrap_or_else(|| describe_exit(code, summary.exit_signal.as_deref()));
    match summary.stderr_error_line.filter(|line| !line.trim().is_empty()) {
        Some(said) => format!("{how}: {}", said.trim()),
        None => how,
    }
}

/// Runs `future` on a runtime until it is done or its answer is dropped.
fn while_wanted<F, T>(handle: &Handle, future: F) -> impl Future<Output = Option<T>> + Send + 'static + use<F, T>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    struct Work<T>(tokio::task::JoinHandle<T>);
    impl<T> Drop for Work<T> {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let mut work = Work(handle.spawn(future));
    async move { (&mut work.0).await.ok() }
}

/// The connected client and its model, with the runtime they run on.
#[derive(Clone)]
pub struct Core {
    pub client: Arc<Client>,
    pub model: Arc<PresentationModel>,
    handle: Handle,
    /// The sessions the person is looking at; the link tells the core each change.
    screen: Arc<watch::Sender<Vec<String>>>,
}

/// What a stop came to.
#[derive(Debug)]
pub struct Stopped {
    /// The prompt that comes back, and the names it went under.
    pub prompt: Prompt,
    pub names: Vec<String>,
    /// The stop ended only the head's edit of its context: the turn goes on, and the next stop is for the turn.
    pub goes_on: bool,
}

impl Core {
    /// The value of a section of the app feed (`providerSetup`, `providerAccounts/<id>`, `config/onboarding`); `None`
    /// until the app snapshot or a notification brought it, or when it was removed.
    pub fn section(&self, section: SectionName, key: Option<&str>) -> Option<Value> {
        self.client.store().section(section, key).map(|entry| entry.value).filter(|value| !value.is_null())
    }

    /// Every keyed value of a section (`providerAccounts`), by key.
    pub fn sections(&self, section: SectionName) -> Vec<(String, Value)> {
        self.client.store().sections(section).into_iter().filter_map(|entry| Some((entry.key?, entry.value)).filter(|(_, value)| !value.is_null())).collect()
    }

    /// Says which sessions the person is looking at now; true when they are others than before.
    pub fn look_at(&self, sessions: &[String]) -> bool {
        self.screen.send_if_modified(|on_screen| {
            let other = on_screen != sessions;
            if other {
                *on_screen = sessions.to_vec();
            }
            other
        })
    }

    /// Runs `future` on the client's runtime. The answer is a future any executor can await; `None` when the runtime
    /// stopped first.
    pub fn spawn<F, T>(&self, future: F) -> impl Future<Output = Option<T>> + Send + 'static + use<F, T>
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let (answer, receiver) = oneshot::channel();
        self.handle.spawn(async move {
            let _ = answer.send(future.await);
        });
        async move { receiver.await.ok() }
    }

    /// The same for work that ends when nobody waits for its answer any more. A call that it has made of the core is taken back then, where
    /// the core can end one.
    pub fn spawn_while_wanted<F, T>(&self, future: F) -> impl Future<Output = Option<T>> + Send + 'static + use<F, T>
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        while_wanted(&self.handle, future)
    }

    /// The newest sessions first, at most [`LIST_LIMIT`] (`thread/list` pages).
    pub async fn list_threads(client: Arc<Client>) -> Result<Vec<ThreadSummary>, ClientError> {
        let mut params = json!({ "limit": 500 });
        let mut threads = Vec::new();
        loop {
            let page: ThreadListResponse = client.call_typed("thread/list", &params, CallOptions::default()).await?;
            threads.extend(page.data);
            let Some(cursor) = page.next_cursor.filter(|cursor| !cursor.is_empty()) else { break };
            if threads.len() >= LIST_LIMIT || params["cursor"] == cursor {
                break;
            }
            params["cursor"] = Value::String(cursor);
        }
        Ok(threads)
    }

    /// `thread/start` for a new task in `folder` (the composer's project chip), on `route` when one is known for it, else on
    /// the Lead's home route, which the core has to be asked for: a task without a route runs on its main model. `ultracode`:
    /// whether it starts with it, as the setting for new tasks says when `None`.
    pub async fn start_thread(
        client: Arc<Client>,
        folder: Option<String>,
        route: Option<Value>,
        ultracode: Option<bool>,
    ) -> Result<ThreadSummary, ClientError> {
        let params = Self::task_params(&client, folder, route, ultracode).await;
        let answer = client.call_raw("thread/start", params, CallOptions::default()).await?;
        serde_json::from_value(answer["thread"].clone()).map_err(|error| ClientError::ProtocolViolation(format!("thread/start: {error}")))
    }

    /// What `thread/start` is asked for a new task.
    pub async fn task_params(client: &Arc<Client>, folder: Option<String>, route: Option<Value>, ultracode: Option<bool>) -> Value {
        let mut params = json!({ "kind": "task", "session": { "toolProfile": "interactive" }, "draft": {} });
        if let Some(folder) = folder {
            params["projectPath"] = json!(folder);
            params["draft"]["projectPath"] = json!(folder);
        }
        let route = match route {
            Some(route) => Some(route),
            None => Self::default_route_value(client.clone()).await.filter(|home| home["model"].as_str().is_some_and(|model| !model.is_empty())),
        };
        if let Some(route) = route {
            params["draft"]["route"] = route;
        }
        if let Some(on) = ultracode {
            params["draft"]["ultracode"] = json!(on);
        }
        params
    }

    /// `turn/start` with one prompt, under the name it is known by here ([`crate::outbox::Outbox::send`]).
    pub async fn start_turn(client: Arc<Client>, thread_id: String, name: String, prompt: Prompt) -> Result<(), ClientError> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or_default();
        let (content, mut options) = prompt.input();
        options.insert("displayText".into(), prompt.words().into());
        options.insert("submittedAt".into(), now.into());
        options.insert("clientSubmissionId".into(), name.into());
        let params = json!({ "threadId": thread_id, "input": { "prompt": content, "options": options } });
        client.call_raw("turn/start", params, CallOptions::default()).await.map(|_| ())
    }

    /// `turn/interrupt`: stops the thread's running turn. What it has done stays. A prompt that nothing has come of yet leaves
    /// the transcript and is handed back, with the names it went under. Else the answer is empty, also when another device sent the
    /// prompt: that one gets it back.
    pub async fn stop_turn(client: Arc<Client>, thread_id: String) -> Result<Stopped, ClientError> {
        let answer = client.call_raw("turn/interrupt", json!({ "threadId": thread_id, "restorePrompt": true }), CallOptions::default()).await?;
        let names = answer["restoredSubmissionIds"].as_array().into_iter().flatten().filter_map(|name| Some(name.as_str()?.to_owned())).collect();
        Ok(Stopped { prompt: attachments::returned(&answer, "restoreText"), names, goes_on: answer["reason"] == "context-edit" })
    }

    /// `thread/queue/delete`: takes a queued prompt back. The answer is empty when it has left the queue already.
    pub async fn unqueue(client: Arc<Client>, thread_id: String, queued_id: String) -> Result<Prompt, ClientError> {
        let params = json!({ "threadId": thread_id, "queuedId": queued_id, "restore": true });
        let answer = client.call_raw("thread/queue/delete", params, CallOptions::default()).await?;
        Ok(attachments::returned(&answer, "text"))
    }

    /// `desktop/attachment/thumbnail`: a small copy of a picture in the store; `None` when there is none to show.
    pub async fn thumbnail(client: Arc<Client>, reference: String) -> Option<Arc<gpui_kit::Image>> {
        let answer = client.call_raw("desktop/attachment/thumbnail", json!({ "attachmentRef": reference }), CallOptions::default()).await.ok()?;
        attachments::from_data_url(answer["dataUrl"].as_str()?)
    }

    /// `desktop/attachment/stage`: an attachment of the thread as a file under its own name, for the program that opens such files.
    pub async fn attachment_file(client: Arc<Client>, thread_id: String, attachment: String) -> Result<std::path::PathBuf, ClientError> {
        let answer = client.call_raw("desktop/attachment/stage", json!({ "sessionId": thread_id, "attachmentId": attachment }), CallOptions::default()).await?;
        Ok(answer["path"].as_str().unwrap_or_default().into())
    }

    /// `thread/compact/start`: puts a summary in place of what was said so far. While a turn runs, the core does it at its end. The answer
    /// comes once it is done, and says why it is not.
    pub async fn compact(client: Arc<Client>, thread_id: String) -> Result<Option<NotCompacted>, ClientError> {
        let answer = client.call_raw("thread/compact/start", json!({ "threadId": thread_id }), CallOptions::default()).await?;
        Ok(NotCompacted::read(&answer))
    }

    /// `thread/contextClear`: whether something was in the model's context, which is empty now.
    pub async fn clear_context(client: Arc<Client>, thread_id: String) -> Result<bool, ClientError> {
        let answer = client.call_raw("thread/contextClear", json!({ "threadId": thread_id }), CallOptions::default()).await?;
        Ok(answer["cleared"].as_bool().unwrap_or_default())
    }

    /// The compaction settings, after those that `changed` names were set.
    pub async fn compaction_settings(client: Arc<Client>, changed: Option<Value>) -> Result<Value, ClientError> {
        let (method, params) = match changed {
            Some(input) => ("config/setCompactionSettings", json!({ "input": input })),
            None => ("config/getCompactionSettings", json!({})),
        };
        client.call_raw(method, params, CallOptions::default()).await
    }

    /// Throws away what the pages in page tabs have stored. The engines that show them end for it.
    pub async fn clear_site_data(client: Arc<Client>) -> Result<(), ClientError> {
        client.call_raw("browser/surface/clear", json!({}), CallOptions::default()).await.map(drop)
    }

    /// The client gives each operation a fresh v7 id, including the claim and its completion.
    pub(crate) async fn setup_call(client: Arc<Client>, method: &'static str, params: Value) -> Result<Value, ClientError> {
        client.call_raw(method, params, CallOptions::default()).await
    }

    pub(crate) async fn decline_setup(client: Arc<Client>, id: String) {
        if let Err(error) = client.notify("setup/declined", json!({ "id": id })).await {
            log::debug!("setup/declined: {error}");
        }
    }

    /// `config/value/write`: one section of the core's configuration, whole.
    pub async fn write_config(client: Arc<Client>, section: &'static str, value: Value) -> Result<(), ClientError> {
        client.call_raw("config/value/write", json!({ "path": section, "value": value }), CallOptions::default()).await.map(drop)
    }

    /// `usage/getUsageDashboard`: what the providers report of their limits ([`coy_presentation::limits::Ask`]).
    pub async fn usage(client: Arc<Client>, options: Value) -> Result<Value, ClientError> {
        client.call_raw("usage/getUsageDashboard", json!({ "options": options }), CallOptions::default()).await
    }

    /// `usage/getUsageStats`: what the requests of a period have used, by model.
    pub async fn usage_stats(client: Arc<Client>, options: Value) -> Result<Value, ClientError> {
        client.call_raw("usage/getUsageStats", json!({ "options": options }), CallOptions::default()).await
    }

    /// `usage/getUsageRequests`: some of the requests themselves, the newest first.
    pub async fn usage_requests(client: Arc<Client>, options: Value) -> Result<Value, ClientError> {
        client.call_raw("usage/getUsageRequests", json!({ "options": options }), CallOptions::default()).await
    }

    /// `account/updateProviderAccounts`: whether requests go on with the account's credits once a limit is reached.
    pub async fn use_credits(client: Arc<Client>, provider: String, on: bool) -> Result<(), ClientError> {
        let params = json!({ "providerId": provider, "change": { "useCredits": on } });
        client.call_raw("account/updateProviderAccounts", params, CallOptions::default()).await.map(drop)
    }

    /// `instructions/listPromptLayers`: the person's own instruction texts, in the order a prompt takes them.
    pub async fn prompt_layers(client: Arc<Client>) -> Result<Value, ClientError> {
        client.call_raw("instructions/listPromptLayers", json!({}), CallOptions::default()).await
    }

    pub async fn save_prompt_layer(client: Arc<Client>, input: Value) -> Result<(), ClientError> {
        client.call_raw("instructions/savePromptLayer", json!({ "input": input }), CallOptions::default()).await.map(drop)
    }

    pub async fn delete_prompt_layer(client: Arc<Client>, id: String, revision: Value) -> Result<(), ClientError> {
        client.call_raw("instructions/deletePromptLayer", json!({ "id": id, "expectedRevision": revision }), CallOptions::default()).await.map(drop)
    }

    /// `instructions/matchPromptLayer`: for each of the `candidates` in the question, whether its text is for it.
    pub async fn match_prompt_layer(client: Arc<Client>, question: Value) -> Result<Vec<bool>, ClientError> {
        let answer = client.call_raw("instructions/matchPromptLayer", question, CallOptions::default()).await?;
        Ok(answer["matches"].as_array().into_iter().flatten().map(|matches| *matches == true).collect())
    }

    /// This PC's notification settings: those that `changed` names, the others stay.
    pub async fn write_notifications(client: Arc<Client>, changed: Value) -> Result<(), ClientError> {
        let params = json!({ "path": "notifications.devices.pc", "value": changed, "mode": "mergePatch" });
        client.call_raw("config/value/write", params, CallOptions::default()).await.map(drop)
    }

    /// `notify/test`: one notification to this PC now, whatever the settings say. The core answers whether it was sent.
    pub async fn test_notification(client: Arc<Client>) -> Result<bool, ClientError> {
        let answer = client.call_raw("notify/test", json!({ "target": "pc" }), CallOptions::default()).await?;
        Ok(answer["ok"] == true)
    }

    /// `thread/name/set`: a session has the name that the person gave it, and no generated one replaces it.
    pub async fn rename(client: Arc<Client>, thread_id: String, title: String) -> Result<(), ClientError> {
        client.call_raw("thread/name/set", json!({ "threadId": thread_id, "title": title }), CallOptions::default()).await.map(drop)
    }

    /// `thread/archive` and `thread/unarchive`: a session goes to the archive with its sub-agent sessions, or comes back from it.
    pub async fn archive(client: Arc<Client>, thread_id: String, archived: bool) -> Result<(), ClientError> {
        let method = if archived { "thread/archive" } else { "thread/unarchive" };
        client.call_raw(method, json!({ "threadId": thread_id }), CallOptions::default()).await.map(drop)
    }

    /// `thread/delete`: a session goes with its transcript.
    pub async fn delete(client: Arc<Client>, thread_id: String) -> Result<(), ClientError> {
        client.call_raw("thread/delete", json!({ "threadId": thread_id }), CallOptions::default()).await.map(drop)
    }

    /// `model/list`: the models of the connected providers. A quick read answers from what the core holds and has it look for
    /// the rest.
    pub async fn models(client: Arc<Client>, quick: bool) -> Result<Value, ClientError> {
        client.call_raw("model/list", json!({ "quick": quick }), CallOptions::default()).await
    }

    /// `route/set` for an open session, whose next turn runs on `route`; the home route stays as it is.
    pub async fn set_route(client: Arc<Client>, thread_id: String, mut route: Value) -> Result<(), ClientError> {
        route["applyToCurrentSession"] = json!(true);
        route["keepMainModel"] = json!(true);
        client.call_raw("route/set", json!({ "threadId": thread_id, "route": route }), CallOptions::default()).await.map(drop)
    }

    /// `route/set` for the Lead: `route` becomes the home route.
    pub async fn set_default_route(client: Arc<Client>, route: Value) -> Result<(), ClientError> {
        client.call_raw("route/set", json!({ "agentId": "lead", "route": route }), CallOptions::default()).await.map(drop)
    }

    /// The route a new task starts on: the Lead's home route (`agent/getLeadHomeRoute`). The core has no read of a
    /// draft's route before its thread exists, and this is the route `thread/start` gives a new thread.
    pub async fn default_route_value(client: Arc<Client>) -> Option<Value> {
        client.call_raw("agent/getLeadHomeRoute", json!({}), CallOptions::default()).await.ok().filter(Value::is_object)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    use mixdog_app_server_client::discovery::Discovery;
    use mixdog_app_server_client::mock::{MockConn, MockNetwork};

    use super::*;

    /// The next frame the client sends.
    pub(crate) async fn sent(conn: &MockConn) -> Value {
        let frame = tokio::time::timeout(Duration::from_secs(5), conn.next_sent()).await.expect("a frame");
        serde_json::from_str(&frame).unwrap()
    }

    /// Its next call, which `result` answers: the method and the params.
    pub(crate) async fn answered(conn: &MockConn, result: Value) -> (String, Value) {
        let call = sent(conn).await;
        conn.server_send(&json!({ "id": call["id"], "result": result }));
        (call["method"].as_str().unwrap().to_owned(), call["params"].clone())
    }

    fn known() -> Value {
        serde_json::from_str(include_str!("../../../../../packages/protocol-client/conformance/options.json")).unwrap()
    }

    /// A client that has greeted its core, the core's end of the line, and what the client said of itself.
    pub(crate) async fn connected() -> (Arc<Client>, MockConn, Value) {
        connected_over(Arc::new(MockNetwork::default())).await
    }

    /// The same for whoever wants to see the client come back over `net`.
    pub(crate) async fn connected_over(net: Arc<MockNetwork>) -> (Arc<Client>, MockConn, Value) {
        mixdog_rt::set_app_version("2.0.0-test");
        let client_info = serde_json::from_value(known()["clientInfo"].clone()).unwrap();
        let connecting = tokio::spawn(connect(ConnectOptions { connector: net.clone(), client_info, ..connect_options(mpsc::unbounded_channel().0) }));
        let conn = net.accept().await;
        let hello = greeted(&conn).await;
        (Arc::new(connecting.await.unwrap().unwrap()), conn, hello)
    }

    /// The core lets the client in, and hears what it says of itself.
    pub(crate) async fn greeted(conn: &MockConn) -> Value {
        let mut welcome = known()["initializeResult"].clone();
        welcome["serverInstanceId"] = json!("core");
        let (_, hello) = answered(conn, welcome).await;
        assert_eq!(sent(conn).await["method"], "initialized");
        hello
    }

    /// "Ask A, ask B": the core is told that nobody waits for A, whose answer comes to nobody, and B is answered.
    #[tokio::test]
    async fn a_call_that_nobody_waits_for_is_taken_back() {
        let (client, conn, _) = connected().await;
        let search = |query: &str| {
            let (client, params) = (client.clone(), json!({ "root": "/w", "options": { "query": query } }));
            while_wanted(&Handle::current(), async move { client.call_raw("projectFs/searchText", params, CallOptions::default()).await })
        };
        let first = search("a");
        let asked = sent(&conn).await;
        drop(first);
        assert_eq!(sent(&conn).await, json!({ "method": "$/cancelRequest", "params": { "id": asked["id"] } }));
        let second = tokio::spawn(search("b"));
        let then = sent(&conn).await;
        assert_eq!(then["params"]["options"]["query"], "b");
        for (id, found) in [(&asked["id"], "of a"), (&then["id"], "of b")] {
            conn.server_send(&json!({ "id": id, "result": found }));
        }
        assert_eq!(second.await.unwrap().unwrap().unwrap(), "of b");
    }

    #[tokio::test]
    async fn a_stopped_prompt_is_asked_back_whatever_was_typed_since() {
        let (client, conn, _) = connected().await;
        let stopping = tokio::spawn(Core::stop_turn(client, "sess_a".to_owned()));
        let (stop, params) = answered(&conn, json!({ "restoreText": "first", "restoredSubmissionIds": ["one"] })).await;
        assert_eq!((stop.as_str(), params), ("turn/interrupt", json!({ "threadId": "sess_a", "restorePrompt": true })));
        let stopped = stopping.await.unwrap().unwrap();
        assert_eq!((stopped.prompt.text.as_str(), stopped.names, stopped.goes_on), ("first", vec!["one".to_owned()], false));
    }

    #[tokio::test]
    async fn a_stop_that_ends_only_the_edit_of_the_context_gives_nothing_back() {
        let (client, conn, _) = connected().await;
        let stopping = tokio::spawn(Core::stop_turn(client, "sess_a".to_owned()));
        let answer =
            json!({ "cancelRequested": false, "aborted": false, "restoreText": "", "restoredSubmissionIds": [], "turnId": "t", "reason": "context-edit" });
        answered(&conn, answer).await;
        let stopped = stopping.await.unwrap().unwrap();
        assert!(stopped.goes_on && stopped.prompt.is_empty() && stopped.names.is_empty());
    }

    #[tokio::test]
    async fn a_new_task_runs_on_the_route_that_new_tasks_start_on() {
        let (client, conn, _) = connected().await;
        let home = json!({ "provider": "p", "model": "home", "fast": false, "modelParameters": {} });
        let picked = json!({ "provider": "p", "model": "picked" });
        let started = json!({ "thread": { "id": "sess_a", "preview": "", "title": "", "updatedAt": 1, "messageCount": 0, "cwd": "/w",
            "classification": {}, "projectPath": null } });

        let task = tokio::spawn(Core::start_thread(client.clone(), None, Some(picked.clone()), None));
        let (start, params) = answered(&conn, started.clone()).await;
        assert_eq!((start.as_str(), &params["draft"]["route"]), ("thread/start", &picked));
        task.await.unwrap().unwrap();

        // With none known here the core is asked: left to itself it would take its main model.
        for (home, route) in [(home.clone(), home), (Value::Null, Value::Null)] {
            let task = tokio::spawn(Core::start_thread(client.clone(), None, None, None));
            assert_eq!(answered(&conn, home).await.0, "agent/getLeadHomeRoute");
            let (start, params) = answered(&conn, started.clone()).await;
            assert_eq!((start.as_str(), &params["draft"]["route"]), ("thread/start", &route));
            task.await.unwrap().unwrap();
        }
    }

    /// Its next call, which is refused with this code.
    async fn turned_down(conn: &MockConn, code: &str) -> (String, Value) {
        let call = sent(conn).await;
        let data = json!({ "reason": "domainError", "domain": "x", "code": code, "message": code });
        conn.server_send(&json!({ "id": call["id"], "error": { "code": -32600, "message": "domainError", "data": data } }));
        (call["method"].as_str().unwrap().to_owned(), call["params"].clone())
    }

    #[tokio::test]
    async fn a_new_task_from_a_message_is_a_copy_cut_there_and_one_that_fails_is_deleted() {
        let (client, conn, _) = connected().await;
        let branch = || {
            let (client, route) = (client.clone(), json!({ "provider": "p", "model": "m" }));
            tokio::spawn(Core::branch_off(client, "sess_a".into(), "a1".into(), Some("/w".into()), Some(route), Some(true)))
        };
        let target = |position: &str, text: &str| json!({ "position": position, "text": text });
        let mine = json!({ "data": [target("a2", "later"), target("a1", "this one")] });
        let summary =
            json!({ "id": "sess_b", "title": "", "preview": "", "updatedAt": 1, "messageCount": 0, "cwd": "/w", "classification": {}, "projectPath": "/w" });

        let branching = branch();
        assert_eq!(answered(&conn, mine.clone()).await.1["threadId"], "sess_a");
        let (_, start) = answered(&conn, json!({ "thread": summary })).await;
        assert_eq!((&start["projectPath"], &start["draft"]["route"]["model"]), (&json!("/w"), &json!("m")), "where it is and what it runs on");
        assert_eq!(start["draft"]["ultracode"], true, "and with ultracode as it had it");
        let (fork, params) = answered(&conn, json!({ "thread": summary, "compacted": false })).await;
        assert_eq!((fork.as_str(), &params["threadId"], &params["intoThreadId"]), ("thread/fork", &json!("sess_a"), &json!("sess_b")));
        assert_eq!(answered(&conn, json!({ "data": [target("b2", "later"), target("b1", "this one")] })).await.1["threadId"], "sess_b");
        let (rewind, params) = answered(&conn, json!({ "text": "this one", "removed": 4, "messages": 4 })).await;
        assert_eq!(
            (rewind.as_str(), &params["threadId"], &params["itemId"]),
            ("thread/rewind", &json!("sess_b"), &json!("b1")),
            "the copy goes back, by its own name"
        );
        let (new, prompt) = branching.await.unwrap().unwrap();
        assert_eq!((new.id.as_str(), prompt.text.as_str()), ("sess_b", "this one"));

        let branching = branch();
        answered(&conn, mine).await;
        answered(&conn, json!({ "thread": summary })).await;
        turned_down(&conn, "turnRunning").await;
        let (delete, params) = answered(&conn, json!(true)).await;
        assert_eq!((delete.as_str(), &params["threadId"]), ("thread/delete", &json!("sess_b")));
        assert!(branching.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn an_undo_that_waits_for_the_person_is_named_by_its_operation_alone() {
        let (client, conn, _) = connected().await;
        let done = |outcome: Value| json!({ "outcome": outcome, "removedTurns": 1, "removedMessages": 2 });
        for (go_on, method, outcome) in
            [(true, "thread/undo", json!({ "kind": "committed" })), (false, "thread/undo/abandon", json!({ "kind": "abandoned", "reason": "userAbandoned" }))]
        {
            let settling = tokio::spawn(coy_presentation::rewind::settle_undo(client.clone(), "sess_a".into(), "op1".into(), go_on));
            let (called, params) = answered(&conn, done(outcome)).await;
            assert_eq!((called.as_str(), params), (method, json!({ "threadId": "sess_a", "opId": "op1" })));
            assert!(settling.await.unwrap().is_ok());
        }
    }

    #[tokio::test]
    async fn a_turns_files_that_changed_meanwhile_are_read_once_more_and_not_again() {
        let (client, conn, _) = connected().await;
        let files = |revision: i64| json!({ "status": "ready", "revision": revision, "canUndo": true, "canReapply": false, "files": [] });
        let changing = tokio::spawn(coy_presentation::rewind::change_turn(client.clone(), "sess_a".into(), "c1".into(), false));
        let (read, params) = answered(&conn, files(1)).await;
        assert_eq!((read.as_str(), &params["scope"], &params["checkpointId"]), ("review/diff/get", &json!("turn"), &json!("c1")));
        let (undo, params) = turned_down(&conn, "staleRevision").await;
        assert_eq!((undo.as_str(), &params["revision"], &params["file"]), ("thread/revertTurnChanges", &json!(1), &Value::Null));
        answered(&conn, files(2)).await;
        assert_eq!(turned_down(&conn, "staleRevision").await.1["revision"], 2);
        assert!(changing.await.unwrap().is_err());

        // It can be taken back and not brought again: nothing is asked of the core for that.
        let changing = tokio::spawn(coy_presentation::rewind::change_turn(client, "sess_a".into(), "c1".into(), true));
        answered(&conn, files(2)).await;
        assert!(changing.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn the_desktop_shows_the_cores_notifications_and_says_what_is_on_screen() {
        let (client, conn, hello) = connected().await;
        assert_eq!(hello["capabilities"]["host"]["notifications"], true);
        assert_eq!(hello["capabilities"]["host"]["updater"], true);
        let (to, mut events) = mpsc::unbounded_channel();
        let taking = tokio::spawn(take_host_role(client.clone(), "ko", to));
        let (claim, params) = answered(&conn, json!({})).await;
        assert_eq!((claim.as_str(), &params["serves"]), ("host/claim", &json!([SHOW_NOTIFICATION, NOTIFICATION_STATUS, UPDATE])));
        let (words, params) = answered(&conn, json!({})).await;
        assert_eq!((words.as_str(), &params["value"]), ("host/state/set", &json!({ "language": "ko" })));
        taking.await.unwrap();
        assert!(matches!(events.recv().await, Some(LinkEvent::Updater)));

        tell_screen(&client, vec!["sess_a".to_owned()]).await;
        let told = sent(&conn).await;
        assert_eq!((told["method"].as_str(), &told["params"]), (Some("ui/screenSessions/changed"), &json!({ "sessionIds": ["sess_a"] })));

        // Without an answer the core would take this PC for one that shows no notifications.
        let mut events = client.events();
        conn.server_send(&json!({ "id": 7, "method": NOTIFICATION_STATUS, "params": {} }));
        while let Ok(event) = events.recv().await {
            if let ClientEvent::ServerRequest(ServerRequest::HostNotificationStatus { .. }, address) = event {
                answer_status(client.clone(), address).await;
                break;
            }
        }
        let status = sent(&conn).await;
        assert_eq!((&status["id"], &status["result"]["supported"]), (&json!(7), &json!(true)));
        assert!(status["result"].as_object().unwrap()["idleSeconds"].as_f64().is_none_or(|idle| idle >= 0.));
    }

    /// A core that runs until its control listener has given `replies`, one a request.
    struct Running {
        document: Value,
        left: Arc<AtomicUsize>,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl Running {
        fn new(replies: Vec<Value>) -> Self {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let control = json!({ "port": listener.local_addr().unwrap().port() });
            let core = json!({ "version": "0.1.0", "build": "b", "instanceId": "i", "processStartTime": "0", "state": "serving", "control": control });
            let document = json!({ "pid": 7, "endpoints": { "session": { "port": control["port"], "token": "t" } }, "core": core });
            let (left, asked) = (Arc::new(AtomicUsize::new(replies.len())), Arc::new(Mutex::new(Vec::new())));
            std::thread::spawn({
                let (left, asked) = (left.clone(), asked.clone());
                move || {
                    for reply in replies {
                        let (mut stream, _) = listener.accept().unwrap();
                        let mut request = Vec::new();
                        let mut byte = [0];
                        while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() > 0 {
                            request.push(byte[0]);
                        }
                        let head = String::from_utf8(request).unwrap();
                        let length = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
                        let mut body = vec![0; length];
                        stream.read_exact(&mut body).unwrap();
                        let line = head.lines().next().unwrap().trim_end_matches(" HTTP/1.1");
                        asked.lock().unwrap().push(format!("{line} {}", String::from_utf8(body).unwrap()).trim_end().to_owned());
                        let reply = reply.to_string();
                        // Before the answer: whoever has read the last one finds the core gone.
                        left.fetch_sub(1, SeqCst);
                        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
                    }
                }
            });
            Running { document, left, asked }
        }

        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl CoreHost for Running {
        fn read_discovery(&self) -> Result<Option<CoreView>, DiscoveryError> {
            let discovery = Discovery::parse(self.document.to_string().as_bytes(), Path::new("daemon.json"))?;
            Ok(Some(CoreView { discovery, blocked: None }))
        }

        fn runs(&self, pid: u32) -> bool {
            assert_eq!(pid, 7);
            self.left.load(SeqCst) > 0
        }

        fn launch(&self) -> Result<SpawnCapture, EnsureError> {
            unreachable!("stopping or keeping a core starts none")
        }
    }

    fn status(running: usize) -> Value {
        let work = json!({ "kind": "turn", "threadId": null, "turnId": null, "title": "a turn" });
        json!({
            "state": "draining", "version": "0.1.0", "instanceId": "i", "hold": false, "clients": 1, "running": vec![work; running],
            "blocked": null, "migration": null, "fenced": null, "terminateToken": "t", "seqOfSnapshot": 1, "stalledMs": 0,
            "drain": { "drainId": "d1", "reason": "userStop", "confirmToken": "c", "releasing": false },
        })
    }

    #[tokio::test]
    async fn stopping_a_core_cancels_nothing_and_lasts_until_its_process_is_gone() {
        let core = Running::new(vec![status(2), status(1), status(0)]);
        let seen = Mutex::new(Vec::new());
        stop_running(&core, |running| seen.lock().unwrap().push(running)).await.unwrap();
        assert_eq!(*seen.lock().unwrap(), [2, 1], "what still ran, until the process was gone");
        assert_eq!(core.asked(), [r#"POST /mgmt/stop {"mode":"whenIdle","reason":"userStop"}"#, "GET /mgmt/status", "GET /mgmt/status"]);

        let gone = Running::new(Vec::new());
        stop_running(&gone, |_| panic!("no core runs: nothing to wait for")).await.unwrap();
        assert!(gone.asked().is_empty());
    }

    #[tokio::test]
    async fn keeping_a_core_takes_its_own_drain_back() {
        let core = Running::new(vec![status(1), status(1)]);
        keep_running(&core).await;
        assert_eq!(core.asked(), ["GET /mgmt/status", r#"POST /mgmt/cancelDrain {"drainId":"d1"}"#]);
    }

    #[test]
    fn connecting_again_is_offered_only_once_the_link_has_ended() {
        let mut state = LinkState::default();
        assert_eq!(state.status, LinkStatus::Connecting);
        assert!(!state.offers(Begin::Connect) && state.begin(Begin::Connect).is_none(), "nothing to start while connecting");
        assert!(state.on_status(1, LinkStatus::Ready));
        assert!(state.on_status(1, LinkStatus::Reconnecting { attempt: 1 }));
        assert!(!state.offers(Begin::Connect), "the client reconnects on its own");
        assert!(state.on_status(1, LinkStatus::Exited { exit: "killed by signal SIGKILL".into(), told: false }));
        assert!(state.offers(Begin::Connect) && !state.offers(Begin::Replace), "no other core to stop");
        assert!(!state.on_status(1, LinkStatus::Closed { reason: "coy: client closed".into(), own_core: false }), "an ended link keeps its first cause");
        assert_eq!(state.status, LinkStatus::Exited { exit: "killed by signal SIGKILL".into(), told: false });
    }

    #[test]
    fn a_core_of_another_version_is_stopped_or_kept_as_the_person_says() {
        let refused = ClientError::VersionRefused { reason: "serverOutdated".into(), server_version: "0.1.0".into(), client_version: "0.2.0".into() };
        let other = LinkStatus::closed(&refused);
        assert_eq!(other, LinkStatus::OtherVersion { app: "0.2.0".into(), core: "0.1.0".into() });
        assert!(matches!(LinkStatus::closed(&ClientError::ProtocolViolation("x".into())), LinkStatus::Closed { .. }));

        let mut state = LinkState::default();
        assert!(state.begin(Begin::Replace).is_none(), "no core of another version is known");
        state.on_status(1, other.clone());
        assert!(state.offers(Begin::Connect), "the other core may have ended meanwhile");
        assert_eq!(state.begin(Begin::Replace), Some(2));
        assert_eq!(state.status, LinkStatus::Replacing { running: 0 });
        assert!(state.on_status(2, LinkStatus::Replacing { running: 3 }));
        assert!(!state.offers(Begin::Connect) && !state.offers(Begin::Replace));

        // Taken back: the next link finds the other core still there.
        assert_eq!(state.begin(Begin::Keep), Some(3));
        assert!(!state.on_status(2, LinkStatus::Replacing { running: 2 }), "the link that waited is gone");
        assert!(state.on_status(3, other));

        // Or it ends, and the same link goes on to start this desktop's own.
        assert_eq!(state.begin(Begin::Replace), Some(4));
        assert!(state.on_status(4, LinkStatus::Connecting) && state.on_status(4, LinkStatus::Ready));
        assert!(!state.offers(Begin::Keep));
    }

    #[test]
    fn a_new_link_drops_the_old_one() {
        let mut state = LinkState::default();
        state.on_status(1, LinkStatus::Closed { reason: "core is not ready".into(), own_core: false });
        assert_eq!(state.begin(Begin::Connect), Some(2));
        assert_eq!(state.status, LinkStatus::Connecting);
        assert!(state.begin(Begin::Connect).is_none(), "once, until the new link ends");
        assert!(!state.on_status(1, LinkStatus::Ready), "the replaced link's late status is dropped");
        assert_eq!(state.status, LinkStatus::Connecting);
        assert!(state.on_status(2, LinkStatus::Ready));
        assert_eq!(state.generation(), 2);
        assert!(!state.on_status(2, LinkStatus::Ready), "the same status twice is no change");
    }
}
