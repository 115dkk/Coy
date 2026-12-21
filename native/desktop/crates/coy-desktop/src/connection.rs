//! The link to the core (ADR 0017, decisions 4 and 5).
//!
//! A tokio runtime on threads of its own finds or starts the core through `mixdog-launch` (Coy's names, ADR 0007),
//! connects the client, builds the presentation model and attaches it. What the GPUI side learns arrives as one
//! [`LinkEvent`] stream; what it asks for runs on the runtime ([`Core::spawn`]) and comes back as a future any executor
//! can await.

use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use coy_presentation::{ChangeReceiver, NullReducer, PresentationModel};
use mixdog_app_protocol::v2::thread::ThreadListResponse;
use mixdog_app_server_client::discovery::DiscoveryError;
use mixdog_app_server_client::{
    CallOptions, ClientError, ClientEvent, ClientInfo, ConnectOptions, ConnectionStatus, InitializeCapabilities, ProtocolClient, ProtocolClientExt,
    RpcNotification, Target, connect, engine::Client, ws::WsConnector,
};
use mixdog_launch::crash_capture::exit_record::describe_exit;
use mixdog_launch::crash_capture::spawn_capture::SpawnCapture;
use mixdog_launch::ensure_core::{CoreHost, CoreView, EnsureError, EnsureOptions, POLL, SystemHost, client_error_line, wait_for_core};
use mixdog_protocol::{ConnectionKind, SectionName, ThreadSummary};
use serde_json::{Value, json};
use tokio::runtime::{Handle, Runtime};
use tokio::sync::{broadcast::error::RecvError, mpsc, oneshot};

/// How many sessions the side panel reads at start (the newest first).
const LIST_LIMIT: usize = 200;

/// What the connection banner shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkStatus {
    /// Finding or starting the core, then the first handshake.
    Connecting,
    Ready,
    Reconnecting {
        attempt: u32,
    },
    /// Terminal: the core could not be found or started, refused this version, or the client closed.
    Closed {
        reason: String,
    },
    /// Terminal: the core this desktop started ended while the desktop was attached to it (its exit in words).
    Exited {
        exit: String,
    },
}

impl LinkStatus {
    /// The link has ended and only the person's Retry starts it again.
    pub fn ended(&self) -> bool {
        matches!(self, LinkStatus::Closed { .. } | LinkStatus::Exited { .. })
    }
}

/// The link's state across Retry, without a window: the status the banner shows, and the generation of the link it
/// follows. Retry starts a new link (a new generation); what an older link still sends is dropped.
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

    /// A status from the link of `generation`; true when the state changed. Statuses of a link Retry replaced are
    /// dropped, and an ended link stays ended until Retry.
    pub fn on_status(&mut self, generation: u64, status: LinkStatus) -> bool {
        if generation != self.generation || self.status.ended() || self.status == status {
            return false;
        }
        self.status = status;
        true
    }

    /// Retry is offered once the link has ended (closed, or the core it started exited), never while the client still
    /// reconnects on its own.
    pub fn can_retry(&self) -> bool {
        self.status.ended()
    }

    /// Starts over: Connecting, under a new generation the next link's events carry. `None` when Retry is not offered.
    pub fn retry(&mut self) -> Option<u64> {
        if !self.can_retry() {
            return None;
        }
        self.generation += 1;
        self.status = LinkStatus::Connecting;
        Some(self.generation)
    }
}

impl From<&ConnectionStatus> for LinkStatus {
    fn from(status: &ConnectionStatus) -> Self {
        match status {
            ConnectionStatus::Ready { .. } => LinkStatus::Ready,
            ConnectionStatus::Reconnecting { attempt } => LinkStatus::Reconnecting { attempt: *attempt },
            ConnectionStatus::Closed { reason } => LinkStatus::Closed { reason: client_error_line(reason) },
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
    /// An app-feed notification the session list follows (`thread/started`, `thread/summary/updated`, …).
    App(RpcNotification),
    /// The client missed events or reconnected: the session list reads `thread/list` again.
    Relist,
}

/// The runtime the client lives on. Dropping it stops the client.
pub struct Link {
    runtime: Runtime,
}

impl Link {
    /// Starts the runtime and the connection. Events arrive on the returned receiver until the client closes.
    pub fn start() -> std::io::Result<(Link, mpsc::UnboundedReceiver<LinkEvent>)> {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("coy-link").enable_all().build()?;
        let (events, receiver) = mpsc::unbounded_channel();
        runtime.spawn(run(events));
        Ok((Link { runtime }, receiver))
    }

    pub fn handle(&self) -> Handle {
        self.runtime.handle().clone()
    }
}

/// What this program says of itself at `initialize`: the desktop, at the release version the core's gate compares.
pub fn client_info() -> ClientInfo {
    ClientInfo {
        name: "coy-desktop".to_owned(),
        title: Some("Coy".to_owned()),
        version: mixdog_rt::app_version().to_owned(),
        kind: ConnectionKind::Desktop,
        build: None,
    }
}

/// The local core through its discovery file, every pending approval (as the terminal declares), and no thread folded
/// twice: the presentation model observes the feeds itself. No host capability is declared yet (ADR 0015, decision 9).
fn connect_options() -> ConnectOptions {
    let mut options = ConnectOptions::new(Target { id: "local".to_owned() }, Arc::new(WsConnector::local()), client_info());
    options.capabilities = InitializeCapabilities { approvals_inbox: Some(true), ..InitializeCapabilities::default() };
    options.thread_reducer = Some(Arc::new(NullReducer));
    options
}

async fn run(events: mpsc::UnboundedSender<LinkEvent>) {
    let send = |event| {
        let _ = events.send(event);
    };
    send(LinkEvent::Status(LinkStatus::Connecting));
    // The desktop owns the core it starts: an ordinary child, not a detached one. The host keeps that child's capture,
    // which `ensure_core` drops, so the desktop learns when the core it started ends.
    let options = EnsureOptions { detached: false, log: Arc::new(|line: &str| log::info!("{line}")), ..EnsureOptions::default() };
    let host = KeepCapture { inner: SystemHost::new(&options), capture: Mutex::new(None) };
    let view = match wait_for_core(&host, options.ready_timeout, POLL).await {
        Ok(view) => view,
        Err(error) => {
            send(LinkEvent::Status(LinkStatus::Closed { reason: error.to_string() }));
            return;
        }
    };
    let started = host.started(&view);
    let client = match connect(connect_options()).await {
        Ok(client) => Arc::new(client),
        Err(error) => {
            send(LinkEvent::Status(LinkStatus::Closed { reason: client_error_line(&error) }));
            return;
        }
    };
    // Subscribed before the model attaches, so no status after this point is missed.
    let mut client_events = client.events();
    let (model, changes) = PresentationModel::new();
    model.attach_client(client.clone());
    let core = Core { client: client.clone(), model, handle: Handle::current() };
    send(LinkEvent::Attached(Attachment { core, changes }));
    send(LinkEvent::Status(LinkStatus::from(&client.status())));
    let mut exited = Box::pin(core_exit(started));
    loop {
        let event = tokio::select! {
            exit = &mut exited => {
                // The core this desktop started is gone: say how it ended, and stop the client's reconnecting, which
                // would only knock on a closed port. Retry starts a core again.
                send(LinkEvent::Status(LinkStatus::Exited { exit }));
                client.close().await;
                break;
            }
            event = client_events.recv() => event,
        };
        match event {
            Ok(ClientEvent::Status(status)) => {
                let ready = matches!(status, ConnectionStatus::Ready { .. });
                let closed = matches!(status, ConnectionStatus::Closed { .. });
                send(LinkEvent::Status(LinkStatus::from(&status)));
                if ready {
                    send(LinkEvent::Relist);
                }
                if closed {
                    break;
                }
            }
            Ok(ClientEvent::Notification(notification)) => send(LinkEvent::App(notification)),
            Err(RecvError::Lagged(_)) => {
                send(LinkEvent::Status(LinkStatus::from(&client.status())));
                send(LinkEvent::Relist);
            }
            Err(RecvError::Closed) => break,
            Ok(_) => {}
        }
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

/// Resolves with the exit, in words, of the core this desktop started; never for a core it found running.
async fn core_exit(started: Option<SpawnCapture>) -> String {
    let Some(capture) = started else { return std::future::pending().await };
    loop {
        let record = capture.snapshot();
        if record.exited_at.is_some() {
            return exit_words(&capture);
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

/// The connected client and its model, with the runtime they run on.
#[derive(Clone)]
pub struct Core {
    pub client: Arc<Client>,
    pub model: Arc<PresentationModel>,
    handle: Handle,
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

    /// Runs `future` on the client's runtime. The answer is a future any executor can await; `None` when the runtime
    /// stopped first.
    pub fn spawn<F, T>(&self, future: F) -> impl Future<Output = Option<T>> + Send + 'static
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

    /// The newest sessions first, at most [`LIST_LIMIT`] (`thread/list` pages).
    pub async fn list_threads(client: Arc<Client>) -> Result<Vec<ThreadSummary>, ClientError> {
        let mut params = json!({ "limit": 100 });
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

    /// `thread/start` for a new task in `folder` (the composer's project chip).
    pub async fn start_thread(client: Arc<Client>, folder: Option<String>) -> Result<ThreadSummary, ClientError> {
        let mut params = json!({ "kind": "task", "session": { "toolProfile": "interactive" } });
        if let Some(folder) = folder {
            params["projectPath"] = json!(folder);
            params["draft"] = json!({ "projectPath": folder });
        }
        let answer = client.call_raw("thread/start", params, CallOptions::default()).await?;
        serde_json::from_value(answer["thread"].clone()).map_err(|error| ClientError::ProtocolViolation(format!("thread/start: {error}")))
    }

    /// `turn/start` with one typed prompt.
    pub async fn start_turn(client: Arc<Client>, thread_id: String, prompt: String) -> Result<(), ClientError> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or_default();
        let params = json!({
            "threadId": thread_id,
            "input": { "prompt": prompt, "options": { "displayText": prompt, "submittedAt": now, "clientSubmissionId": format!("coy-desktop-{now}") } },
        });
        client.call_raw("turn/start", params, CallOptions::default()).await.map(|_| ())
    }

    /// The route a new task starts on: the Lead's home route (`agent/getLeadHomeRoute`). The core has no read of a
    /// draft's route before its thread exists, and this is the route `thread/start` gives a new thread.
    pub async fn default_route_value(client: Arc<Client>) -> Option<Value> {
        client.call_raw("agent/getLeadHomeRoute", json!({}), CallOptions::default()).await.ok().filter(Value::is_object)
    }
}

#[cfg(test)]
mod tests {
    use super::{LinkState, LinkStatus};

    #[test]
    fn retry_is_offered_only_once_the_link_has_ended() {
        let mut state = LinkState::default();
        assert_eq!(state.status, LinkStatus::Connecting);
        assert!(!state.can_retry() && state.retry().is_none(), "nothing to retry while connecting");
        assert!(state.on_status(1, LinkStatus::Ready));
        assert!(state.on_status(1, LinkStatus::Reconnecting { attempt: 1 }));
        assert!(!state.can_retry(), "the client reconnects on its own: no Retry");
        assert!(state.on_status(1, LinkStatus::Exited { exit: "killed by signal SIGKILL".into() }));
        assert!(state.can_retry());
        assert!(!state.on_status(1, LinkStatus::Closed { reason: "coy: client closed".into() }), "an ended link keeps its first cause");
        assert_eq!(state.status, LinkStatus::Exited { exit: "killed by signal SIGKILL".into() });
    }

    #[test]
    fn retry_starts_a_new_link_and_drops_the_old_one() {
        let mut state = LinkState::default();
        state.on_status(1, LinkStatus::Closed { reason: "core is not ready".into() });
        assert_eq!(state.retry(), Some(2));
        assert_eq!(state.status, LinkStatus::Connecting);
        assert!(state.retry().is_none(), "Retry runs once until the new link ends");
        assert!(!state.on_status(1, LinkStatus::Ready), "the replaced link's late status is dropped");
        assert_eq!(state.status, LinkStatus::Connecting);
        assert!(state.on_status(2, LinkStatus::Ready));
        assert_eq!(state.generation(), 2);
        assert!(!state.on_status(2, LinkStatus::Ready), "the same status twice is no change");
    }
}
