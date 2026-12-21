//! The link to the core (ADR 0017, decisions 4 and 5).
//!
//! A tokio runtime on threads of its own finds or starts the core through `mixdog-launch` (Coy's names, ADR 0007),
//! connects the client, builds the presentation model and attaches it. What the GPUI side learns arrives as one
//! [`LinkEvent`] stream; what it asks for runs on the runtime ([`Core::spawn`]) and comes back as a future any executor
//! can await.

use std::future::Future;
use std::sync::Arc;

use coy_presentation::{ChangeReceiver, NullReducer, PresentationModel};
use mixdog_app_protocol::v2::thread::ThreadListResponse;
use mixdog_app_server_client::{
    CallOptions, ClientError, ClientEvent, ClientInfo, ConnectOptions, ConnectionStatus, InitializeCapabilities, ProtocolClient, ProtocolClientExt,
    RpcNotification, Target, connect, engine::Client, ws::WsConnector,
};
use mixdog_launch::ensure_core::{EnsureOptions, client_error_line, ensure_core};
use mixdog_protocol::{ConnectionKind, ThreadSummary};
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
    // The desktop owns the core it starts: an ordinary child, not a detached one.
    let options = EnsureOptions { detached: false, log: Arc::new(|line: &str| log::info!("{line}")), ..EnsureOptions::default() };
    if let Err(error) = ensure_core(options).await {
        send(LinkEvent::Status(LinkStatus::Closed { reason: error.to_string() }));
        return;
    }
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
    loop {
        match client_events.recv().await {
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

/// The connected client and its model, with the runtime they run on.
#[derive(Clone)]
pub struct Core {
    pub client: Arc<Client>,
    pub model: Arc<PresentationModel>,
    handle: Handle,
}

impl Core {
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
