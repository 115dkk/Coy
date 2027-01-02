//! One connection to one core, and what a person does over it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::PromptFile;
use base64::{Engine, engine::general_purpose::STANDARD};
use coy_presentation::asking::{self, ShellPromptOutcome};
use coy_presentation::cache::CacheStatus;
use coy_presentation::compaction::NotCompacted;
use coy_presentation::limits::{self, Ask};
use coy_presentation::models::{self, ModelChoice as Choice};
use coy_presentation::start_context::StartContext;
use coy_presentation::{Activity, HandedBack, NullReducer, Plan, PresentationModel};
use mixdog_app_protocol::v2::thread::ThreadListResponse;
use mixdog_app_server_client::engine::{Client, ladder_delay};
use mixdog_app_server_client::{
    CallOptions, ClientError, ClientEvent, ClientInfo, Clock, ConnectOptions, ConnectionStatus, Connector, DEFAULT_LADDER, InitializeCapabilities, Json,
    ProtocolClient, ProtocolClientExt, ReplyAddress, ServerRequest, ServerRequestAnswer, StoreChange, Target, connect, options::SystemClock,
};
use mixdog_protocol::{ApprovalResolution, ConnectionKind, SectionName, ThreadSummary};
use serde::Deserialize;
use serde_json::json;
use tokio::runtime::Handle;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use crate::reach::{Hosts, PinnedConnector, Signer, StoreError};
use crate::requests::{Asked, COMMAND};
use crate::sessions::{PAGE, SessionList, shown};
use crate::updates::{ConversationState, Damage, StepsNow, Updates};
use crate::usage::Known;
use crate::{Answer, Closed, ConnectedFrom, LinkState, PhoneError, Request, Session, Sessions};

pub(crate) mod changes;
mod computer_update;
pub(crate) mod files_seen;
mod find;
pub(crate) mod folders;
pub(crate) mod goals;
pub(crate) mod going_back;
pub(crate) mod hooks;
mod mentions;
pub(crate) mod side_chat;
mod ways;

pub use mentions::{Place, SkillName};
pub use ways::WaysOn;

/// Every required call the phone makes of the core. A phone comes as the origin `relay`, to which not every method is open.
#[cfg(test)]
pub(crate) const METHODS: &[&str] = &[
    "initialize",
    "app/subscribe",
    "thread/list",
    "thread/resume",
    "thread/unsubscribe",
    "thread/start",
    "turn/start",
    "turn/interrupt",
    "project/list",
    "op/status",
    "thread/setUltracode",
    "ultracode/list",
    "ultracode/stop",
    "thread/queue/delete",
    "thread/archive",
    "thread/unarchive",
    "desktop/attachment/thumbnail",
    "model/list",
    "route/set",
    "blob/read",
    "blob/put",
];

// A refusal leaves a new task on the host's default route. See the scripted new-task test. A host that knows no files has none to list,
// and what is asked of it about one fails alone. One that does not say what is left at a provider has nothing shown of it, and without its
// settings the person is warned as if it compacted. A way on that it does not have is not offered once it has said so.
// An older core can still name changed files without supplying their patches or taking them back.
#[cfg(test)]
const OPTIONAL_METHODS: &[&str] = &[
    "agent/deleteAgentDefinition",
    "agent/getAgentDefinition",
    "agent/resetAgentDefinition",
    "agent/saveAgentDefinition",
    "autoMode/models",
    "commandRules/allow",
    "commandRules/check",
    "config/getNetworkProxy",
    "config/getOutputStyle",
    "config/getProfile",
    "config/getPromptCacheSettings",
    "config/getSystemShell",
    "config/getToolModuleSettings",
    "config/getWhenStopped",
    "config/installBuiltinFeature",
    "config/read",
    "config/setBuiltinToolEnabled",
    "config/setCacheWarmingEnabled",
    "config/setCompactionSettings",
    "config/setMemoryToolsEnabled",
    "config/setNetworkProxy",
    "config/setProfile",
    "config/setPromptCacheSettings",
    "config/setRecapEnabled",
    "config/setSystemShell",
    "config/setWhenStopped",
    "config/testNetworkProxy",
    "config/value/write",
    "document/previewPages",
    "feed/subscribe",
    "feed/unsubscribe",
    "git/diff",
    "git/status",
    "hooks/answerFolder",
    "hooks/folder",
    "hooks/list",
    "hooks/markSeen",
    "hooks/setAll",
    "hooks/setSwitch",
    "instructions/deletePromptLayer",
    "instructions/deleteSystemRule",
    "instructions/getHarnessMeta",
    "instructions/getInstructionFile",
    "instructions/getOutputStyle",
    "instructions/listInstructionFiles",
    "instructions/listPromptLayers",
    "instructions/resetInstructionFile",
    "instructions/saveHarnessMeta",
    "instructions/saveInstructionFile",
    "instructions/saveOutputStyle",
    "instructions/savePromptLayer",
    "instructions/saveSystemRule",
    "instructions/setInstructionFiles",
    "mcp/addMcpServer",
    "mcp/mcpStatus",
    "mcp/reconnectMcp",
    "mcp/removeMcpServer",
    "mcp/setMcpServerEnabled",
    "mcp/signOutMcpServer",
    "memory/changeEntry",
    "memory/readEntries",
    "notify/test",
    "plugins/pluginsStatus",
    "plugins/removePlugin",
    "plugins/setPluginEnabled",
    "plugins/updatePlugin",
    "project/create",
    "projectFs/look",
    "projectFs/makeFolder",
    "projectFs/places",
    "projectFs/previewFile",
    "projectFs/previewRange",
    "projectFs/readText",
    "projectFs/stat",
    "review/diff/get",
    "search/start",
    "search/stop",
    "search/update",
    "shell/prompt/act",
    "shell/prompt/answer",
    "shell/prompt/provideSecret",
    "sideChat/clear",
    "sideChat/read",
    "sideChat/send",
    "sideChat/setModel",
    "sideChat/stop",
    "skills/saveSkill",
    "skills/setSkillEnabled",
    "skills/skillContent",
    "skills/skillsStatus",
    "storage/cancelStorageClean",
    "storage/cleanStorage",
    "storage/getStorageSummary",
    "storage/listStorageItems",
    "storage/previewStorageClean",
    "thread/backgroundTerminals/output",
    "thread/compact/start",
    "thread/contextClear",
    "thread/items/list",
    "thread/fork",
    "thread/goal/control",
    "thread/goal/set",
    "thread/name/set",
    "thread/read",
    "thread/reapplyTurnChanges",
    "thread/repair",
    "thread/revertTurnChanges",
    "thread/rewind",
    "thread/undo",
    "thread/undo/abandon",
    "thread/undo/preview",
    "thread/search",
    "thread/setCacheKeep",
    "thread/setOutputStyle",
    "thread/startingContext",
    "thread/startingContext",
    "reach/ways",
    "agent/getLeadHomeRoute",
    "files/list",
    "files/offer",
    "files/answer",
    "files/pause",
    "files/resume",
    "files/cancel",
    "usage/getUsageDashboard",
    "config/getCompactionSettings",
    "thread/quotaResume/schedule",
    "thread/quotaResume/cancel",
    "thread/continueInModel",
    "turn/retryFailed",
    "update/desktop/command",
];

#[cfg(test)]
const NOTIFICATIONS: &[&str] = &[
    "reach/ways/updated",
    "ui/settings/changed",
    "search/updated",
    "sideChat/updated",
    "hooks/changed",
    "config/updated",
    "app/snapshot",
    "update/status/updated",
    "serverRequest/resolved",
    "shell/prompts/updated",
    "thread/damage/updated",
    "thread/ultracode/updated",
    "ultracode/run/updated",
    "thread/snapshot",
    "thread/started",
    "thread/summary/updated",
    "thread/deleted",
    "thread/archived",
    "thread/unarchived",
    "thread/unlisted",
    "thread/route/updated",
    "thread/runtime/updated",
    "thread/context/updated",
    "thread/queue/changed",
    "thread/promptRestore",
    "thread/pendingUndo/updated",
    "thread/goal/updated",
    "thread/goal/cleared",
    "thread/status/changed",
    "thread/name/updated",
    "thread/agents/updated",
    "thread/shellJobs/updated",
    "thread/todo/updated",
    "thread/quotaResume/updated",
    "thread/historyReset",
    "item/started",
    "item/completed",
    "item/agentMessage/delta",
    "item/reasoning/textDelta",
    "item/reasoning/summaryTextDelta",
    "files/changed",
];

#[cfg(test)]
const REQUESTS: &[&str] = &[
    "item/browser/requestApproval",
    "item/computer/requestApproval",
    "item/permissions/requestApproval",
    "item/tool/requestApproval",
    "item/tool/requestUserInput",
];

#[cfg(test)]
const ERRORS: &[&str] = &[
    "clientOutdated",
    "serverOutdated",
    "inflightLimit",
    "queueFull",
    "windowFull",
    "blobCorrupt",
    "blobNotFound",
    "domainError",
    "methodNotFound",
    "permissionDenied",
    "threadNotFound",
    "preconditionFailed",
    "invalidParams",
    "itemTooLarge",
];

/// How many sessions one call reads. The core ends a page early that would grow too large.
const READ: usize = 50;
/// How many of the messages sent here are remembered, for one that comes back.
const REMEMBERED: usize = 128;

/// Which core a connection is to. A phone may know several and have a connection to each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreRef {
    /// The one the phone keeps it under. The connector is given it ([`Target`]), and only the connector knows how it is reached.
    pub id: String,
    /// The one the person knows it by.
    pub name: String,
}

pub struct ConnectionOptions {
    pub core: CoreRef,
    /// The way to the core. It is asked for a new connection whenever the last one ended, and it alone notices a dead one: what it
    /// hands out has to end when the network does.
    pub connector: Arc<dyn Connector>,
    /// What the core calls this device where it names one.
    pub device: String,
    /// The version to name to the core when the connector was told none ([`Connector::version`]).
    pub version: String,
}

/// The connection to one core. It connects by itself, again and again, until it is closed or dropped; whatever is asked before it
/// stands, or while it is made again, waits for it.
pub struct Connection {
    core: CoreRef,
    pub(crate) inner: Arc<Inner>,
    keeper: JoinHandle<()>,
    searches: mentions::Searches,
    reads: Mutex<files_seen::Reads>,
    pub(crate) pinned: Option<Arc<PinnedConnector>>,
}

pub(crate) struct Inner {
    pub model: Arc<PresentationModel>,
    pub link: watch::Sender<LinkState>,
    pub computer_update: watch::Sender<Option<crate::ComputerUpdate>>,
    /// Something has changed that the model does not tell of.
    pub touched: Notify,
    pub hook_changed: Notify,
    hooks: Mutex<hooks::Watches>,
    pub side_changed: Notify,
    side_mail: Mutex<side_chat::Mail>,
    client: watch::Sender<Option<Arc<Client>>>,
    /// Ends the wait before the next try of the first connection.
    wake: Notify,
    list: Mutex<SessionList>,
    /// One page at a time.
    reading: tokio::sync::Mutex<()>,
    asked: Mutex<Asked>,
    open: Mutex<Opened>,
    gates: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    sent: Mutex<Vec<Sent>>,
    known: Mutex<Known>,
    /// The calls for a way on that this core has said it does not have.
    lacks: Mutex<HashSet<&'static str>>,
    /// The pages of settings as the person has seen them last, by their id.
    pages: Mutex<HashMap<String, SettingsPage>>,
    pub(crate) runtime: Handle,
}

/// The conversations that are to be open.
#[derive(Default)]
struct Opened {
    list: Vec<Open>,
    /// How often one was opened: the same session opened again is told from its beginning.
    count: u64,
}

struct Open {
    session: String,
    count: u64,
    /// The core has opened it.
    there: bool,
    side: Option<side_chat::Watch>,
}

impl Opened {
    /// The number of a new opening; `None` when the session is on the list already.
    fn want(&mut self, session: &str) -> Option<u64> {
        if self.list.iter().any(|open| open.session == session) {
            return None;
        }
        self.count += 1;
        self.list.push(Open { session: session.to_owned(), count: self.count, there: false, side: None });
        Some(self.count)
    }
}

/// A message that was sent here, for as long as it may come back.
struct Sent {
    name: String,
    /// It did.
    back: bool,
}

/// The core's answer even when there was nothing to clear.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextClear {
    pub cleared: bool,
    pub tokens_before: u64,
}

/// A project of the core, to start a task in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Project {
    pub path: String,
    pub name: String,
    #[serde(default)]
    hidden: bool,
}

/// Save this UUID and message together before sending. Repeating the same message under the same name is safe,
/// even after the app exits: the core keeps the first acceptance, whether queued or started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Copies in the app’s own folder. Keep them until the submission succeeds.
    pub files: Vec<PromptFile>,
    pub name: String,
    pub text: String,
}

/// A provider and its usable models in the order of the desktop picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub models: Vec<Model>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
    /// The access program that the account has for it, as the desktop's list says it: `Daybreak`, `CVP: Defense Access`.
    pub mark: Option<String>,
}

pub use coy_presentation::settings::ModelChoice;
use coy_presentation::settings::{self, Refused as SettingsRefused, SettingChange, SettingsPage, ultra};

/// A task whose first message must wait for files. Keep its operation name until the session is on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenTask {
    pub folder: Option<String>,
    pub model: Option<ModelChoice>,
    pub ultracode: Option<bool>,
    /// A saved UUIDv7. The first message will have its own submission id.
    pub name: String,
}

/// What a new task starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTask {
    /// None uses the model for new tasks.
    pub model: Option<ModelChoice>,
    /// Copies in the app’s own folder. Keep them until the submission succeeds.
    pub files: Vec<PromptFile>,
    /// The saved UUID of the first message. Use it again only for the same task.
    pub name: String,
    /// The folder on the core to work in; `None` for a task of no project.
    pub folder: Option<String>,
    /// None leaves the switch at the core's setting for new tasks.
    pub ultracode: Option<bool>,
    pub text: String,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Connection {
    /// Starts connecting, on the runtime this is called in. What comes of it is told by [`Updates`], which one reader has to read.
    pub fn start(options: ConnectionOptions) -> (Self, Updates) {
        Self::start_with(options, None)
    }

    fn start_with(options: ConnectionOptions, pinned: Option<Arc<PinnedConnector>>) -> (Self, Updates) {
        let (model, changes) = PresentationModel::new();
        let inner = Arc::new(Inner {
            model,
            link: watch::Sender::new(LinkState::Connecting { attempt: 0, problem: None }),
            computer_update: watch::Sender::new(None),
            touched: Notify::new(),
            hook_changed: Notify::new(),
            hooks: Mutex::default(),
            side_changed: Notify::new(),
            side_mail: Mutex::default(),
            client: watch::Sender::new(None),
            wake: Notify::new(),
            list: Mutex::default(),
            reading: tokio::sync::Mutex::default(),
            asked: Mutex::default(),
            open: Mutex::default(),
            gates: Mutex::default(),
            sent: Mutex::default(),
            known: Mutex::default(),
            lacks: Mutex::default(),
            pages: Mutex::default(),
            runtime: Handle::current(),
        });
        let core = options.core.clone();
        let keeper = tokio::spawn(keep(inner.clone(), options, pinned.clone()));
        let searches = mentions::Searches::new(inner.clone());
        (Self { core, inner: inner.clone(), keeper, pinned, searches, reads: Mutex::default() }, Updates::new(inner, changes))
    }

    /// Starts a direct connection. Reads the association once; a hint can never replace its key.
    pub fn to_host(id: &str, hosts: Hosts, signer: Arc<dyn Signer>, device: String, version: String) -> Result<(Self, Updates), StoreError> {
        let host = hosts.get(id)?;
        let core = CoreRef { id: id.to_owned(), name: host.display_name().to_owned() };
        let pinned = Arc::new(PinnedConnector::new(host, hosts, signer));
        Ok(Self::start_with(ConnectionOptions { core, connector: pinned.clone(), device, version }, Some(pinned)))
    }

    /// The network is another one, or what may be done over it is ([`crate::files::FilesOptions::carries`]). The conversation and the files
    /// see to themselves from there.
    pub fn network_changed(&self) {
        if let Some(pinned) = &self.pinned {
            pinned.network_changed();
        }
        self.wake();
    }

    /// [`PinnedConnector::set_own_networks`].
    pub fn set_own_networks(&self, networks: Vec<crate::reach::OwnNetwork>) {
        if self.pinned.as_ref().is_some_and(|pinned| pinned.set_own_networks(networks)) {
            self.wake();
        }
    }

    pub fn add_hint(&self, endpoint: std::net::SocketAddr) {
        if let Some(pinned) = &self.pinned {
            pinned.add_hint(endpoint);
            self.wake();
        }
    }

    pub fn core(&self) -> &CoreRef {
        &self.core
    }

    pub fn link(&self) -> LinkState {
        self.inner.reported_link(&self.inner.link.borrow())
    }

    /// Tries to connect at once in place of waiting for the next try: the network is back, the app is in front again.
    pub fn wake(&self) {
        self.inner.wake.notify_one();
        if let Some(client) = &*self.inner.client.borrow() {
            client.attacher().attach_now();
        }
    }

    /// Ends the connection for good. What still waits for an answer fails with [`PhoneError::Closed`].
    pub async fn close(&self) {
        self.keeper.abort();
        if let Some(client) = self.inner.end(Closed::ByApp) {
            self.searches.close(client).await;
        }
    }

    pub fn sessions(&self) -> Sessions {
        self.inner.lists().0
    }

    /// Puts a summary in place of what was said so far. While a turn runs, the core does it at its end. Otherwise this comes back once it is
    /// done, which can take minutes: meanwhile the conversation's activity tells of it. The answer says when it failed.
    pub async fn compact(&self, session: &str) -> Result<Option<NotCompacted>, PhoneError> {
        let answer = self.inner.client().await?.call_raw("thread/compact/start", json!({ "threadId": session }), CallOptions::default()).await?;
        Ok(NotCompacted::read(&answer))
    }

    /// Clears the context without removing messages. Unlike compaction this is refused with `CONTEXT_BUSY` while work runs.
    pub async fn clear_context(&self, session: &str) -> Result<ContextClear, PhoneError> {
        let client = self.inner.client().await?;
        Ok(client.call_typed("thread/contextClear", &json!({ "threadId": session }), CallOptions::default()).await?)
    }

    /// Reads the rows before the first one of an open conversation, a page of them. They come as an update, and `ConversationState::older`
    /// says how that goes.
    pub async fn read_older(&self, session: &str) -> Result<(), PhoneError> {
        // The list on the phone finds the place that is read again where not too much has come before it.
        const ROWS: u32 = 60;
        self.inner.client().await?;
        Ok(self.inner.model.read_older(session, ROWS).await?)
    }

    /// Repairs the record of a conversation up to what is damaged in it, as `ConversationState::damage` says. What follows is kept apart.
    pub async fn repair(&self, session: &str) -> Result<(), PhoneError> {
        let answer = self.inner.client().await?.call_raw("thread/repair", json!({ "threadId": session }), CallOptions::default()).await?;
        if answer["repaired"] != true {
            return Err(PhoneError::Refused { code: None, message: "the record could not be repaired".into() });
        }
        Ok(())
    }

    /// Copies a whole conversation, as far as it can be read, into a new one, and answers with its name.
    pub async fn copy_whole(&self, session: &str) -> Result<String, PhoneError> {
        let answer = self.inner.client().await?.call_raw("thread/fork", json!({ "threadId": session }), CallOptions::default()).await?;
        answer["thread"]["id"].as_str().map(str::to_owned).ok_or_else(|| PhoneError::Protocol("thread/fork: no thread".into()))
    }

    /// Names a conversation. A blank name changes nothing.
    pub async fn rename(&self, session: &str, title: &str) -> Result<(), PhoneError> {
        let title = title.trim();
        if !title.is_empty() {
            let params = json!({ "threadId": session, "title": title });
            self.inner.client().await?.call_raw("thread/name/set", params, CallOptions::default()).await?;
        }
        Ok(())
    }

    /// Hides the session at once. A refusal puts it back in its current place.
    pub async fn archive(&self, session: &str) -> Result<(), PhoneError> {
        self.set_archived(session, true).await
    }

    /// Returns an archived conversation to the list.
    pub async fn unarchive(&self, session: &str) -> Result<(), PhoneError> {
        self.set_archived(session, false).await
    }

    async fn set_archived(&self, session: &str, archived: bool) -> Result<(), PhoneError> {
        let gate = self.inner.gate(session);
        let _turn = gate.lock().await;
        let _pending = if archived {
            lock(&self.inner.list).hiding.insert(session.to_owned());
            self.inner.touched.notify_one();
            Some(Hiding(&self.inner, session))
        } else {
            None
        };
        let method = if archived { "thread/archive" } else { "thread/unarchive" };
        self.inner.client().await?.call_raw(method, json!({"threadId":session}), CallOptions::default()).await?;
        lock(&self.inner.list).archived(session, archived);
        self.inner.touched.notify_one();
        Ok(())
    }

    /// Reads the list anew, as far as it was read.
    pub async fn refresh_sessions(&self) -> Result<(), PhoneError> {
        let client = self.inner.client().await?;
        self.inner.read_list(&client).await
    }

    /// Reads the next page of the list, if there is one.
    pub async fn more_sessions(&self) -> Result<(), PhoneError> {
        let client = self.inner.client().await?;
        self.inner.read_more(&client).await
    }

    /// Opens a conversation. Its rows come as updates until [`Connection::close_conversation`], also over new connections.
    pub async fn open(&self, session: &str) -> Result<(), PhoneError> {
        self.inner.open(session).await
    }

    /// Stops following a conversation. Its work goes on.
    pub fn close_conversation(&self, session: &str) {
        self.inner.close_conversation(session);
    }

    /// Sends a message to a session and answers the name it went under, once the core has it. Its row has that name
    /// ([`Row::UserMessage`], `sent_as`), and so has its place among those that wait while a turn runs. It goes over a new connection
    /// when this one ends. Even if the outcome is unknown, the same name joins the first submission.
    pub async fn send(&self, session: &str, message: Message) -> Result<String, PhoneError> {
        let name = self.inner.remember(message.name)?;
        let params = json!({ "threadId": session, "input": input(&name,message.text,message.files).await? });
        let client = self.inner.client().await?;
        loop {
            return match client.call_raw("turn/start", params.clone(), CallOptions::default()).await {
                Ok(_) => Ok(name),
                Err(ClientError::ConnectionLost | ClientError::OpNotApplied(_) | ClientError::OpOutcomeUnknown { .. }) => continue,
                Err(error) => Err(error.into()),
            };
        }
    }

    /// The status after this press. Stopping twice can leave `held` true both times.
    pub async fn set_cache_keep(&self, session: &str, keep: bool) -> Result<CacheStatus, SettingsRefused> {
        let gate = self.inner.gate(session);
        let _turn = gate.lock().await;
        let client = self.inner.client().await.map_err(|_| SettingsRefused::Client(ClientError::ClientClosed))?;
        Ok(client.call_typed("thread/setCacheKeep", &json!({"threadId": session, "keep": keep}), CallOptions::default()).await?)
    }

    /// Sets the switch for the next turn. The feed tells all devices where it stands.
    pub async fn set_ultracode(&self, session: &str, on: bool) -> Result<(), PhoneError> {
        let gate = self.inner.gate(session);
        let _turn = gate.lock().await;
        self.inner.client().await?.call_raw("thread/setUltracode", json!({"threadId": session, "on":on}), CallOptions::default()).await?;
        Ok(())
    }

    /// Waits for the current list, for a caller that needs it before the next update.
    pub async fn refresh_runs(&self, session: &str) -> Result<Vec<crate::Run>, PhoneError> {
        self.inner.model.list_runs(session).await?;
        Ok(self.inner.running(session))
    }

    /// Stops a run shown in this conversation. The core takes only a run id, so check the session here.
    pub async fn stop_run(&self, session: &str, run: &str) -> Result<(), PhoneError> {
        if !self.inner.model.runs(session).iter().any(|known| known.id == run && known.state == coy_presentation::RunState::Running) {
            return Err(PhoneError::Refused { code: Some("notRunning".into()), message: "No such run in this session.".into() });
        }
        self.inner.client().await?.call_raw("ultracode/stop", json!({"runId":run}), CallOptions::default()).await?;
        Ok(())
    }

    /// The small copy of a stored picture, if the core still has one. The reference comes from the message row.
    pub async fn thumbnail(&self, reference: &str) -> Result<Option<Vec<u8>>, PhoneError> {
        let answer = self.inner.client().await?.call_raw("desktop/attachment/thumbnail", json!({"attachmentRef":reference}), CallOptions::default()).await?;
        let Some(url) = answer["dataUrl"].as_str() else { return Ok(None) };
        let Some((_, data)) = url.strip_prefix("data:image/").and_then(|url| url.split_once(";base64,")) else { return Ok(None) };
        Ok(STANDARD.decode(data).ok())
    }

    /// Takes a waiting message back by name. None means it has already left the queue.
    pub async fn take_back(&self, session: &str, name: &str) -> Result<Option<String>, PhoneError> {
        #[derive(Deserialize)]
        struct Restored {
            count: usize,
            text: String,
        }
        let client = self.inner.client().await?;
        let params = json!({"threadId":session,"queuedId":name,"restore":true});
        let restored: Restored = client.call_typed("thread/queue/delete", &params, CallOptions::default()).await?;
        Ok((restored.count != 0).then_some(restored.text))
    }

    /// Stops the running turn. What it has done stays. A message that nothing has come of yet leaves the conversation and is
    /// answered, to go back into the field.
    pub async fn stop(&self, session: &str) -> Result<Option<String>, PhoneError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Stopped {
            #[serde(default)]
            restore_text: String,
            #[serde(default)]
            restored_submission_ids: Vec<String>,
        }
        let client = self.inner.client().await?;
        let params = json!({ "threadId": session, "restorePrompt": true });
        let stopped: Stopped = client.call_typed("turn/interrupt", &params, CallOptions::default()).await?;
        let news = self.inner.comes_back(&stopped.restored_submission_ids, true);
        Ok(Some(stopped.restore_text).filter(|text| news && !text.trim().is_empty()))
    }

    /// The projects the core knows, to start a task in.
    pub async fn projects(&self) -> Result<Vec<Project>, PhoneError> {
        #[derive(Deserialize)]
        struct Known {
            projects: Vec<Project>,
        }
        let client = self.inner.client().await?;
        let known: Known = client.call_typed("project/list", &json!({}), CallOptions::default()).await?;
        Ok(known.projects.into_iter().filter(|project| !project.hidden).collect())
    }

    /// The full picker, not the quick list of models already in use.
    pub async fn models(&self) -> Result<Vec<Provider>, PhoneError> {
        let client = self.inner.client().await?;
        let models = read_models(&client, false).await?;
        let choices = providers(&client, &models);
        self.inner.remember_models(models);
        Ok(choices)
    }

    pub async fn settings_page(&self, id: &str) -> Result<SettingsPage, SettingsRefused> {
        let client = self.inner.client().await.map_err(|_| SettingsRefused::Client(ClientError::ClientClosed))?;
        told_of_agents(&client, id).await;
        let page = settings::page(client.as_ref(), id).await?;
        lock(&self.inner.pages).insert(id.to_owned(), page.clone());
        Ok(page)
    }
    pub async fn change_setting(&self, page: &str, setting: &str, change: SettingChange) -> Result<SettingsPage, SettingsRefused> {
        let client = self.inner.client().await.map_err(|_| SettingsRefused::Client(ClientError::ClientClosed))?;
        told_of_agents(&client, page).await;
        let seen = lock(&self.inner.pages).get(page).cloned();
        let now = settings::change(client.as_ref(), page, setting, change, seen.as_ref()).await?;
        if now.id == "context" {
            let mut known = lock(&self.inner.known);
            known.cache_read += 1;
            known.cache_settings.clone_from(&now.prompt_cache);
            self.inner.touched.notify_one();
        }
        lock(&self.inner.pages).insert(now.id.clone(), now.clone());
        Ok(now)
    }

    /// Change this session alone. Only the core can say whether a choice still exists.
    pub async fn set_model(&self, session: &str, choice: ModelChoice) -> Result<(), PhoneError> {
        let mut route = json!(choice);
        route["applyToCurrentSession"] = json!(true);
        route["keepMainModel"] = json!(true);
        self.inner.client().await?.call_raw("route/set", json!({"threadId":session,"route":route}), CallOptions::default()).await?;
        Ok(())
    }

    /// Asks the core what is left at the provider that an open conversation runs on: for whoever looks, and when a turn has ended. It comes
    /// with the conversation's state. Unless `anew`, nobody is asked for an answer of the last two minutes, and the core says what it has.
    /// `anew`: the person wants the provider itself asked.
    pub async fn ask_plan(&self, session: &str, anew: bool) -> Result<(), PhoneError> {
        let provider = self.inner.model.route(session).and_then(|route| route.provider);
        self.ask_limits(&provider.unwrap_or_default(), anew).await
    }

    async fn ask_limits(&self, provider: &str, anew: bool) -> Result<(), PhoneError> {
        if !limits::may_tell(provider) {
            return Ok(());
        }
        let ask = if anew {
            lock(&self.inner.known).is_asked();
            Ask::Anew(Some(provider.to_owned()))
        } else if lock(&self.inner.known).asks(provider) {
            Ask::Known
        } else {
            return Ok(());
        };
        let params = json!({ "options": ask.options() });
        let answer = async { Ok::<_, PhoneError>(self.inner.client().await?.call_raw("usage/getUsageDashboard", params, CallOptions::default()).await?) };
        let dashboard = answer.await.inspect_err(|_| lock(&self.inner.known).is_unanswered())?;
        lock(&self.inner.known).settle(&dashboard);
        self.inner.touched.notify_one();
        Ok(())
    }

    /// Reads which sizes the context of an open conversation can have, and what becomes of one that has no room. Both come with its state.
    pub async fn read_sizes(&self, session: &str) -> Result<(), PhoneError> {
        let Some(route) = self.inner.model.route(session) else { return Ok(()) };
        let client = self.inner.client().await?;
        let is_there =
            |models: &[Choice]| models.iter().any(|known| Some(&known.provider) == route.provider.as_ref() && Some(&known.id) == route.model.as_ref());
        // The quick answer has every model once the core has loaded them.
        let models = match read_models(&client, true).await? {
            models if is_there(&models) => models,
            _ => read_models(&client, false).await?,
        };
        let settings = client.call_raw("config/getCompactionSettings", json!({}), CallOptions::default()).await;
        {
            let mut known = lock(&self.inner.known);
            known.read_models(models);
            known.read_compaction(settings.as_ref().ok());
        }
        self.inner.touched.notify_one();
        Ok(())
    }

    /// Has the conversation go on with a context of `tokens` from its next message on. The core remembers it for the model too, but for its
    /// main one, whose settings a phone cannot write. The model's default is what it has by itself.
    pub async fn set_context_size(&self, session: &str, tokens: i64) -> Result<(), PhoneError> {
        let route = self.inner.model.route(session).unwrap_or_default();
        let (Some(provider), Some(model)) = (route.provider, route.model) else {
            return Err(PhoneError::Refused { code: Some("noRoute".into()), message: "The session has no model yet.".into() });
        };
        // All that was chosen for the model goes with it: what is not named, the core would take from another session's choice.
        let mut route = json!({ "provider": provider, "model": model, "modelParameters": route.parameters, "contextTokens": tokens,
            "effort": route.effort, "applyToCurrentSession": true, "keepMainModel": true });
        if route["effort"].is_null() {
            route.as_object_mut().expect("it was made as one").remove("effort");
        }
        self.inner.client().await?.call_raw("route/set", json!({ "threadId": session, "route": route }), CallOptions::default()).await?;
        Ok(())
    }

    /// The model for new tasks, if this host opens that read to a phone.
    pub async fn new_task_model(&self) -> Result<Option<ModelChoice>, PhoneError> {
        let client = self.inner.client().await?;
        Ok(Self::home_route(&client).await?.and_then(|route| ModelChoice::deserialize(route).ok()))
    }

    /// Whether a new task starts with ultracode when nobody says so. None from a host that does not tell.
    pub async fn new_task_ultracode(&self) -> Result<Option<bool>, PhoneError> {
        let client = self.inner.client().await?;
        loop {
            match client.call_raw("config/read", json!({ "keys": [ultra::SECTION] }), CallOptions::default()).await {
                Ok(answer) => return Ok(Some(ultra::is_on(&answer["config"][ultra::SECTION], &ultra::SWITCHES[0]))),
                Err(ClientError::Rpc(_)) => return Ok(None),
                Err(ClientError::ConnectionLost) => continue,
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// What a task in `folder` would begin with before anything is said: on `model`, or else on the one for new tasks, and with ultracode when
    /// that is `Some(true)`. None from a host that does not reckon it.
    pub async fn starting_context(
        &self,
        folder: Option<&str>,
        model: Option<&ModelChoice>,
        ultracode: Option<bool>,
    ) -> Result<Option<StartContext>, PhoneError> {
        let client = self.inner.client().await?;
        let mut params = folder.map_or_else(|| json!({}), |folder| json!({ "cwd": folder }));
        if let Some(choice) = model {
            (params["provider"], params["model"]) = (json!(choice.provider), json!(choice.model));
        }
        if let Some(on) = ultracode {
            params["ultracode"] = json!(on);
        }
        loop {
            match client.call_raw("thread/startingContext", params.clone(), CallOptions::default()).await {
                Ok(answer) => return Ok(StartContext::read(&answer)),
                Err(ClientError::Rpc(_)) => return Ok(None),
                Err(ClientError::ConnectionLost) => continue,
                Err(error) => return Err(error.into()),
            }
        }
    }

    // Keep all the host's settings when starting a task, even those the picker does not show.
    async fn home_route(client: &Client) -> Result<Option<Json>, ClientError> {
        loop {
            match client.call_raw("agent/getLeadHomeRoute", json!({}), CallOptions::default()).await {
                Ok(route) if route.is_object() => return Ok(Some(route)),
                Ok(_) | Err(ClientError::Rpc(_)) => return Ok(None),
                Err(ClientError::ConnectionLost) => continue,
                Err(error) => return Err(error),
            }
        }
    }

    /// Starts a task with its first message, on the chosen model or the core's default. The task and its message are one
    /// request: either both are there afterwards or neither, and there is one of them however often the connection ends.
    pub async fn start_task(&self, task: NewTask) -> Result<Session, PhoneError> {
        let name = self.inner.remember(task.name)?;
        let first = input(&name, task.text, task.files).await?;
        let settings = OpenTask { folder: task.folder, model: task.model, ultracode: task.ultracode, name };
        self.create_task(settings, Some(first)).await
    }

    /// Opens a task before sending files into it. A lost reply is asked for under the same operation id.
    pub async fn open_task(&self, task: OpenTask) -> Result<Session, PhoneError> {
        if !uuid::Uuid::try_parse(&task.name).is_ok_and(|id| id.get_version_num() == 7 && id.to_string() == task.name) {
            return Err(PhoneError::Refused { code: Some("invalidName".into()), message: "An opening name must be a UUIDv7.".into() });
        }
        self.create_task(task, None).await
    }

    async fn create_task(&self, task: OpenTask, first: Option<Json>) -> Result<Session, PhoneError> {
        let client = self.inner.client().await?;
        Ok(self.list_task(Self::start_thread(&client, task, first).await?))
    }

    fn list_task(&self, summary: ThreadSummary) -> Session {
        let session = Session::of(&summary, &[], &[], None, None);
        lock(&self.inner.list).upsert(summary);
        self.inner.touched.notify_one();
        session
    }

    async fn start_thread(client: &Client, task: OpenTask, first: Option<Json>) -> Result<ThreadSummary, ClientError> {
        let mut params = json!({ "kind": "task", "session": { "toolProfile": "interactive" }, "draft": {} });
        if let Some(input) = first {
            params["initialInput"] = input;
        } else {
            params["opId"] = json!(task.name);
        }
        if let Some(on) = task.ultracode {
            params["draft"]["ultracode"] = json!(on);
        }
        if let Some(folder) = &task.folder {
            params["projectPath"] = json!(folder);
            params["draft"]["projectPath"] = json!(folder);
        }
        if let Some(choice) = task.model {
            params["draft"]["route"] = json!(choice);
        } else if let Some(route) = Self::home_route(client).await? {
            params["draft"]["route"] = route;
        }
        let answer = loop {
            match client.call_raw("thread/start", params.clone(), CallOptions::default()).await {
                // The receipt names the first message or, without one, the opening operation.
                Err(ClientError::ConnectionLost | ClientError::OpNotApplied(_) | ClientError::OpOutcomeUnknown { .. }) => {}
                answer => break answer?,
            }
        };
        ThreadSummary::deserialize(&answer["thread"]).map_err(|error| ClientError::ProtocolViolation(format!("thread/start: {error}")))
    }

    /// All that waits for the person now.
    pub fn requests(&self) -> Vec<Request> {
        self.inner.lists().1
    }

    /// The rules that would let the command of this request run without a question from now on; none where the computer proposes none.
    pub async fn rules_for(&self, request: &str) -> Result<Vec<String>, PhoneError> {
        let client = self.inner.client().await?;
        let Some((asked, _)) = still_asked(&client, request).await? else { return Err(PhoneError::NotAsked) };
        let approval = coy_presentation::Approval::from_request(&asked);
        let Some(command) = approval.as_ref().and_then(|approval| approval.command_for_rules()) else { return Ok(Vec::new()) };
        let config = client.call_raw("config/read", json!({ "keys": ["commandRules"] }), CallOptions::default()).await?;
        let check = json!({ "command": command, "rules": config["config"]["commandRules"] });
        Ok(coy_presentation::settings::rules::offered(&client.call_typed("commandRules/check", &check, CallOptions::default()).await?))
    }

    /// Answers a request. After a lost connection an approval is given again if the core still asks. What was typed for a command
    /// is never repeated: the person looks again. [`PhoneError::NotAsked`]: something else came first.
    pub async fn answer(&self, request: &str, answer: Answer) -> Result<(), PhoneError> {
        let client = self.inner.client().await?;
        if let Some(id) = request.strip_prefix(COMMAND) {
            let reply = lock(&self.inner.asked).reply(id, answer)?;
            return match asking::reply(&*client, id, &reply).await?.outcome {
                ShellPromptOutcome::Accepted => Ok(()),
                ShellPromptOutcome::Ended | ShellPromptOutcome::Gone => Err(PhoneError::NotAsked),
            };
        }
        if let Answer::AllowBy { rules } = &answer {
            client.call_raw("commandRules/allow", json!({ "rules": rules }), CallOptions::default()).await?;
        }
        let mut given = false;
        loop {
            let mut events = client.events();
            let Some((asked, address)) = still_asked(&client, request).await? else {
                return if given { Ok(()) } else { Err(PhoneError::NotAsked) };
            };
            let approval = coy_presentation::Approval::from_request(&asked).ok_or(PhoneError::NotAsked)?;
            let decision = answer.decide(&Request::of(&approval, &asked).kind)?;
            match client.respond(address, ServerRequestAnswer::Result(json!(&decision))).await {
                Ok(()) => given = true,
                Err(ClientError::StaleAttachment | ClientError::ConnectionLost) => continue,
                Err(error) => return Err(error.into()),
            }
            loop {
                match events.recv().await {
                    Ok(ClientEvent::ServerRequestResolved(done)) if done.request_id == approval.id => {
                        return match done.resolution {
                            ApprovalResolution::Decided { decision: taken, .. } if taken.approved == decision.approved => Ok(()),
                            _ => Err(PhoneError::NotAsked),
                        };
                    }
                    // Whether it arrived shows in what the core still asks on the next connection.
                    Ok(ClientEvent::Status(ConnectionStatus::Reconnecting { .. })) | Err(RecvError::Lagged(_)) => break,
                    Ok(ClientEvent::Status(ConnectionStatus::Closed { .. })) | Err(RecvError::Closed) => return Err(PhoneError::Closed),
                    Ok(_) => {}
                }
            }
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.keeper.abort();
        // What still waits for an answer holds the client, which would go on connecting for it.
        if let Some(client) = self.inner.end(Closed::ByApp) {
            self.inner.runtime.spawn(self.searches.close(client));
        }
    }
}

/// The models that can be picked, in the core's order. `quick`: those that it has loaded already.
async fn read_models(client: &Client, quick: bool) -> Result<Vec<Choice>, PhoneError> {
    Ok(Choice::list(&client.call_raw("model/list", json!({ "quick": quick }), CallOptions::default()).await?))
}

/// The names of the providers as a person knows them, by their ids.
fn provider_names(client: &Client) -> HashMap<String, String> {
    client.store().section(SectionName::ProviderSetup, None).map(|setup| models::provider_names(&setup.value)).unwrap_or_default()
}

fn providers(client: &Client, choices: &[Choice]) -> Vec<Provider> {
    let provider = |card: models::Card| {
        let models = choices.iter().filter(|m| m.provider == card.id);
        let model = |m: &Choice| Model {
            id: m.id.clone(),
            name: m.name.clone(),
            efforts: m.efforts.clone(),
            default_effort: m.effort.clone(),
            mark: m.mark().map(str::to_owned),
        };
        Provider { models: models.map(model).collect(), id: card.id, name: card.name }
    };
    models::cards(choices, &provider_names(client)).into_iter().map(provider).collect()
}

/// Cancellation also ends the temporary change to the list.
struct Hiding<'a>(&'a Inner, &'a str);
impl Drop for Hiding<'_> {
    fn drop(&mut self) {
        lock(&self.0.list).hiding.remove(self.1);
        self.0.touched.notify_one();
    }
}

/// A page is on its way. However that ends, also when nobody waits for it any more, the list stops keeping what is told meanwhile.
struct Reading<'a>(&'a Mutex<SessionList>);

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        lock(self.0).stop();
    }
}

/// A message as `turn/start` and `thread/start` take it.
async fn input(name: &str, text: String, files: Vec<PromptFile>) -> Result<Json, PhoneError> {
    // Reading, checking and encoding the copies must not hold up the connection's heartbeat.
    let (prompt, mut options) = if files.is_empty() {
        (Json::String(text), serde_json::Map::new())
    } else {
        tokio::task::spawn_blocking(move || coy_presentation::prompt::read_files(&files, &text))
            .await
            .map_err(|error| PhoneError::Protocol(error.to_string()))?
            .map_err(|(file, why)| PhoneError::File { file, why })?
    };
    let words = if prompt.is_string() { &prompt } else { &prompt[0]["text"] };
    options.insert("displayText".into(), words.clone());
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
    options.insert("submittedAt".into(), json!(now));
    options.insert("clientSubmissionId".into(), json!(name));
    let mut input = json!({});
    input["prompt"] = prompt;
    input["options"] = Json::Object(options);
    Ok(input)
}

/// The request on the connection that is there now. The core asks everything again right after the greeting, so an answer to a call
/// says that it is all here. A connection that ends between that answer and the look leaves nothing to see: hence twice.
async fn still_asked(client: &Client, request: &str) -> Result<Option<(ServerRequest, ReplyAddress)>, PhoneError> {
    let look = || client.pending_replies().into_iter().find(|(asked, _)| asked.id().to_string() == request);
    for _ in 0..2 {
        if let Some(found) = look() {
            return Ok(Some(found));
        }
        loop {
            match client.call_raw("op/status", json!({ "scope": "core", "opIds": [] }), CallOptions::default()).await {
                Err(ClientError::ConnectionLost) => {}
                Err(ClientError::ClientClosed | ClientError::VersionRefused { .. }) => return Err(PhoneError::Closed),
                _ => break,
            }
        }
    }
    Ok(look())
}

impl Inner {
    /// The client, once the first connection stood.
    pub(crate) async fn client(&self) -> Result<Arc<Client>, PhoneError> {
        let (mut client, mut link) = (self.client.subscribe(), self.link.subscribe());
        loop {
            if matches!(*link.borrow_and_update(), LinkState::Closed(_)) {
                return Err(PhoneError::Closed);
            }
            if let Some(client) = &*client.borrow_and_update() {
                return Ok(client.clone());
            }
            tokio::select! {
                _ = client.changed() => {}
                _ = link.changed() => {}
            }
        }
    }

    /// Moves the link on, unless it is over: a keeper that was ended still runs to its next wait, and must not open it again. True when
    /// it did.
    fn move_to(&self, state: LinkState) -> bool {
        self.link.send_if_modified(|link| {
            let goes_on = !matches!(link, LinkState::Closed(_));
            if goes_on {
                *link = state;
            }
            goes_on
        })
    }

    /// The end, unless it has come already. Answers the client that is left, to be closed.
    fn end(&self, why: Closed) -> Option<Arc<Client>> {
        self.move_to(LinkState::Closed(why));
        self.client.send_replace(None)
    }

    /// Lets the calls through to a client, unless the link is over.
    fn serve(&self, client: &Arc<Client>) -> bool {
        self.client.send_if_modified(|slot| {
            let goes_on = !matches!(*self.link.borrow(), LinkState::Closed(_));
            if goes_on {
                *slot = Some(client.clone());
            }
            goes_on
        })
    }

    pub fn lists(&self) -> (Sessions, Vec<Request>) {
        let lanes = self.model.lanes();
        let open = lanes.iter().filter_map(|lane| Some((lane.thread_id.clone(), self.model.steps(&lane.thread_id)?.how_far()))).collect();
        let plan = |summary: &ThreadSummary| self.waits(summary.id.as_str(), || Plan::of(summary));
        let asked = lock(&self.asked);
        let mut sessions = lock(&self.list).view(&lanes, asked.list(), &open, plan);
        for session in &mut sessions.items {
            session.has_question |= asked.asks_in(&session.id);
        }
        (sessions, asked.requests())
    }

    /// The core's plan to go on with a session that a limit has stopped. Nothing works in it until then, whatever its agents do beside it. `else_of`:
    /// what is known of one that is not open.
    fn waits(&self, session: &str, else_of: impl FnOnce() -> Option<Plan>) -> Option<Plan> {
        self.model.plan(session).or_else(else_of).filter(|_| self.model.activity(session).is_none())
    }

    /// The name of a provider as the person knows it.
    pub fn provider_name(&self, id: &str) -> Option<String> {
        provider_names(self.client.borrow().as_deref()?).remove(id)
    }

    /// The conversations that are open, each with the number of its opening, and those that ended by themselves since this was last
    /// asked.
    pub fn conversations(&self) -> (Vec<(String, u64)>, Vec<String>) {
        let lanes = self.model.lanes();
        let mut ended = Vec::new();
        let mut open = lock(&self.open);
        open.list.retain(|open| {
            let gone = open.there && !lanes.iter().any(|lane| lane.thread_id == open.session);
            if gone {
                ended.push(open.session.clone());
            }
            !gone
        });
        (open.list.iter().filter(|open| open.there).map(|open| (open.session.clone(), open.count)).collect(), ended)
    }

    fn running(&self, session: &str) -> Vec<crate::Run> {
        self.model.runs(session).iter().filter(|run| run.state == coy_presentation::RunState::Running).map(|run| crate::Run::of(run)).collect()
    }

    pub fn state_of(&self, session: &str) -> Option<ConversationState> {
        let lane = self.model.lanes().into_iter().find(|lane| lane.thread_id == session)?;
        let (route, chosen, ways_on) = (self.model.route(session), self.model.chosen_window(session), self.ways_on(session));
        let waits = self.waits(session, || None);
        let activity = self.model.activity(session);
        // One that the person has asked for is no turn, and the session's own status knows only turns.
        let compacts = activity.as_ref().is_some_and(Activity::compacts);
        let known = lock(&self.known);
        Some(ConversationState {
            goal: self.model.goal(session),
            undo: self.model.undo(session).as_deref().and_then(going_back::Undo::of),
            title: lane.title,
            working: (lane.working || compacts) && waits.is_none(),
            activity,
            queued: self.model.queued(session),
            cache: self.model.cache(session),
            cache_settings: known.cache_settings.clone(),
            context: self.model.context(session).map(|used| known.context(route.as_ref(), used, chosen)),
            plan: route.as_ref().and_then(|route| known.plan(route)),
            route,
            ultracode: self.model.ultracode(session),
            damage: self.model.damage(session).map(|damage| Damage { repairable: damage.repairable, kept_until: damage.kept_until }),
            runs: self.running(session),
            steps: self.model.steps(session).map(|steps| StepsNow { steps, is_still: false }),
            ways_on,
            goes_on_at: waits.map(|plan| plan.at),
            older: self.model.older(session),
        })
    }

    /// What opens and closes one session goes one after the other: the end of a subscription must not overtake the next one.
    fn gate(&self, session: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut gates = lock(&self.gates);
        gates.retain(|_, gate| Arc::strong_count(gate) > 1);
        gates.entry(session.to_owned()).or_default().clone()
    }

    async fn open(self: &Arc<Self>, session: &str) -> Result<(), PhoneError> {
        let gate = self.gate(session);
        let (count, _turn) = loop {
            // It is on the list from here on, so that closing it finds it, however long opening takes.
            let count = lock(&self.open).want(session);
            let turn = gate.lock().await;
            match count {
                Some(count) => break (count, turn),
                None if lock(&self.open).list.iter().any(|open| open.session == session && open.there) => return Ok(()),
                // Somebody else was at it, and it did not open for them.
                None => {}
            }
        };
        let opened = self.subscribe(session).await;
        let left = {
            let mut open = lock(&self.open);
            match open.list.iter().position(|open| open.count == count) {
                Some(at) if opened.is_ok() => {
                    open.list[at].there = true;
                    false
                }
                Some(at) => {
                    open.list.remove(at);
                    false
                }
                None => opened.is_ok(),
            }
        };
        if opened.is_ok() && !left {
            // A missing list must not keep the conversation from opening. Its feed also tells of each step.
            self.list_runs(session);
            self.read_cache_settings();
        }
        if left {
            // It was closed while it was being opened.
            let _ = self.model.close(session).await;
        }
        self.touched.notify_one();
        opened
    }

    /// Optional on older cores. Never hold up opening a conversation or taking in its updates for this answer.
    fn read_cache_settings(self: &Arc<Self>) {
        if !lock(&self.open).list.iter().any(|open| open.there) {
            return;
        }
        let Some(client) = self.client.borrow().clone() else { return };
        let read = {
            let mut known = lock(&self.known);
            known.cache_read += 1;
            known.cache_settings = None;
            known.cache_read
        };
        self.touched.notify_one();
        let inner = self.clone();
        self.runtime.spawn(async move {
            let answer = client.call_typed("config/getPromptCacheSettings", &json!({}), CallOptions::default()).await;
            let mut known = lock(&inner.known);
            if known.cache_read == read {
                known.cache_settings = answer.ok();
                inner.touched.notify_one();
            }
        });
    }

    fn list_runs(&self, session: &str) {
        let (model, session) = (self.model.clone(), session.to_owned());
        self.runtime.spawn(async move {
            let _ = model.list_runs(&session).await;
        });
    }

    async fn subscribe(&self, session: &str) -> Result<(), PhoneError> {
        self.client().await?;
        loop {
            match self.model.open(session).await {
                Err(ClientError::ConnectionLost) => {}
                opened => return Ok(opened?),
            }
        }
    }

    fn close_conversation(&self, session: &str) {
        let there = {
            let mut open = lock(&self.open);
            let Some(at) = open.list.iter().position(|open| open.session == session) else { return };
            open.list.remove(at).there
        };
        self.touched.notify_one();
        // One that is still being opened is closed by whoever opens it.
        if there && let Ok(turn) = self.gate(session).try_lock_owned() {
            let (model, session) = (self.model.clone(), session.to_owned());
            self.runtime.spawn(async move {
                let _ = model.close(&session).await;
                drop(turn);
            });
        }
    }

    /// A retry must not give the person a second copy of a prompt already handed back.
    fn remember(&self, name: String) -> Result<String, PhoneError> {
        if uuid::Uuid::try_parse(&name).is_err() {
            return Err(PhoneError::Refused { code: Some("invalidName".into()), message: "A message name must be a UUID.".into() });
        }
        let mut sent = lock(&self.sent);
        if sent.iter().any(|known| known.name == name) {
            return Ok(name);
        }

        if sent.len() == REMEMBERED {
            sent.remove(0);
        }
        sent.push(Sent { name: name.clone(), back: false });
        Ok(name)
    }

    /// Whether a message of these names comes back now: it does once, though the core tells of it more than once. One that was not sent
    /// here (`asked`: it is the answer to something asked here, and so for here all the same) has no name here.
    fn comes_back(&self, names: &[String], asked: bool) -> bool {
        let mut sent = lock(&self.sent);
        let mine: Vec<&mut Sent> = sent.iter_mut().filter(|sent| names.contains(&sent.name)).collect();
        let news = if mine.is_empty() { asked } else { mine.iter().any(|sent| !sent.back) };
        mine.into_iter().for_each(|sent| sent.back = true);
        news
    }

    /// The store holds the whole section until the next snapshot or update, including while the connection is down.
    fn read_commands(self: &Arc<Self>, client: &Arc<Client>) {
        let prompts = asking::read(&*client.store());
        let new = lock(&self.asked).commands(prompts);
        self.touched.notify_one();
        for prompt in new {
            let inner = Arc::downgrade(self);
            let client = client.clone();
            tokio::spawn(async move {
                let lines = asking::lines_before(&*client, &prompt).await;
                if let Some(inner) = inner.upgrade() {
                    lock(&inner.asked).lines(&prompt.prompt_id, lines);
                    inner.touched.notify_one();
                }
            });
        }
    }

    /// What the core has sent by itself of the limits at the providers.
    fn read_limits(&self, client: &Client) {
        if let Some(entry) = client.store().section(SectionName::Usage, Some(limits::DASHBOARD)) {
            lock(&self.known).settle(&entry.value);
            self.touched.notify_one();
        }
    }

    pub fn given_back(&self, session: &str) -> Vec<String> {
        let mine = |back: &HandedBack| self.comes_back(&back.ids, false) && !back.text.trim().is_empty();
        self.model.take_handed_back(session).into_iter().filter(mine).map(|back| back.text).collect()
    }

    /// Reads the list from its beginning, as many sessions as it had.
    async fn read_list(&self, client: &Client) -> Result<(), PhoneError> {
        let _turn = self.reading.lock().await;
        let wanted = lock(&self.list).listed().max(PAGE);
        self.read(client, None, wanted).await
    }

    async fn read_more(&self, client: &Client) -> Result<(), PhoneError> {
        let _turn = self.reading.lock().await;
        let Some(cursor) = lock(&self.list).cursor() else { return Ok(()) };
        self.read(client, Some(cursor), PAGE).await
    }

    /// Reads on from `cursor` until the list has `wanted` sessions more, or there are none: a page also names archived ones and those
    /// of sub-agents, which the list does not show.
    async fn read(&self, client: &Client, mut cursor: Option<String>, wanted: usize) -> Result<(), PhoneError> {
        let anew = cursor.is_none();
        let mut threads = Vec::new();
        lock(&self.list).begin();
        let _reading = Reading(&self.list);
        loop {
            let mut params = json!({ "limit": READ });
            if let Some(cursor) = &cursor {
                params["cursor"] = json!(cursor);
            }
            let page: ThreadListResponse = client.call_typed("thread/list", &params, CallOptions::default()).await?;
            let next = page.next_cursor.filter(|next| !next.is_empty() && cursor.as_ref() != Some(next));
            threads.extend(page.data);
            cursor = next;
            if cursor.is_none() || shown(&threads) >= wanted {
                break;
            }
        }
        lock(&self.list).end(threads, cursor, anew);
        self.touched.notify_one();
        Ok(())
    }
}

/// Makes the first connection, however long that takes; `None` when the core does not take this app.
async fn first_connection(inner: &Inner, options: &ConnectionOptions) -> Option<Client> {
    let mut attempt = 0;
    loop {
        let info = ClientInfo {
            name: "coy-phone".to_owned(),
            title: Some(options.device.clone()),
            version: options.version.clone(),
            kind: ConnectionKind::Phone,
            build: None,
        };
        let mut connecting = ConnectOptions::new(Target { id: options.core.id.clone() }, options.connector.clone(), info);
        connecting.capabilities = InitializeCapabilities { approvals_inbox: Some(true), ..InitializeCapabilities::default() };
        // The presentation model observes the feeds itself, so no conversation is folded twice.
        connecting.thread_reducer = Some(Arc::new(NullReducer));
        let error = match connect(connecting).await {
            Ok(client) => return Some(client),
            Err(error) => error,
        };
        let failure = options.connector.failure();
        if matches!(error, ClientError::VersionRefused { .. }) || failure.as_ref().is_some_and(|why| why.terminal()) {
            inner.end(Closed::of(&error, failure));
            return None;
        }
        let wait = Duration::from_millis(ladder_delay(attempt, SystemClock.jitter(), DEFAULT_LADDER));
        attempt += 1;
        inner.move_to(LinkState::Connecting { attempt, problem: Some(failure.map_or_else(|| crate::LinkProblem::Other(error.to_string()), Into::into)) });
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = inner.wake.notified() => {}
        }
    }
}

/// Connects, and follows the connection for as long as there is one.
async fn keep(inner: Arc<Inner>, options: ConnectionOptions, pinned: Option<Arc<PinnedConnector>>) {
    use mixdog_app_protocol::v2::reach::ReachWays;
    let from = || pinned.as_ref().map_or(ConnectedFrom::Home, |p| p.connected_from());
    let Some(client) = first_connection(&inner, &options).await else { return };
    let client = Arc::new(client);
    let (mut events, mut sections) = (client.events(), client.store().subscribe());
    // The core asks right after the greeting, so some of it may have come before anybody listened.
    lock(&inner.asked).anew();
    for (request, _) in client.pending_replies() {
        lock(&inner.asked).ask(&request);
    }
    inner.model.attach_client(client.clone());
    inner.read_computer_update(&client);
    inner.move_to(LinkState::of(&client.status(), &client.server(), options.connector.failure(), from()));
    if !inner.serve(&client) {
        return client.close().await;
    }
    inner.hook_link();
    // A command may have asked before anybody listened as well.
    inner.read_commands(&client);
    let read = || {
        let (inner, client) = (inner.clone(), client.clone());
        tokio::spawn(async move { inner.read_list(&client).await })
    };
    let mut reading = Some(read());
    // Older hosts reject the optional read. Never replace saved ways on an error or a malformed answer.
    let ask = || Box::pin(client.call_raw("reach/ways", json!({}), CallOptions::default()));
    let mut ways = pinned.as_ref().map(|_| ask());
    loop {
        let event = tokio::select! {
            // What the core said before it answered comes first.
            biased;
            event = events.recv() => event,
            answer = async { ways.as_mut().expect("guarded").await }, if ways.is_some() => {
                ways = None;
                if let Some(pinned) = &pinned && let Ok(answer) = answer && let Ok(answer) = ReachWays::deserialize(answer) {
                    pinned.learn(answer);
                }
                continue;
            }
            // It ends with the client, and so do the events.
            change = sections.recv() => {
                match change {
                    Ok(StoreChange::Section { section: SectionName::Usage, key }) if key.as_deref() == Some(limits::DASHBOARD) => inner.read_limits(&client),
                    Ok(StoreChange::Section { section: SectionName::Config, key }) if key.as_deref() == Some("sideChat") => inner.refresh_side_chats(),
                    Ok(StoreChange::Section { section: SectionName::ShellPrompts, .. }) => inner.read_commands(&client),
                    Ok(StoreChange::Section { section: SectionName::Update, .. }) => inner.read_computer_update(&client),
                    Err(RecvError::Lagged(_)) => {
                        inner.read_computer_update(&client);
                        inner.refresh_side_chats();
                        inner.read_limits(&client);
                        inner.read_commands(&client);
                    }
                    Err(RecvError::Closed) => break,
                    Ok(_) => {}
                }
                continue;
            }
            answered = async { reading.as_mut().expect("guarded").await }, if reading.is_some() => {
                reading = None;
                // Any answer will do, a refusal too: everything that was asked before came ahead of it.
                if !matches!(answered, Ok(Err(PhoneError::Lost))) && lock(&inner.asked).settle() {
                    inner.touched.notify_one();
                }
                continue;
            }
        };
        let changed = match event {
            Ok(ClientEvent::Notification(news)) if news.method == coy_presentation::hooks::CHANGED => {
                inner.refresh_hooks();
                false
            }
            Ok(ClientEvent::Notification(news)) if news.method == "reach/ways/updated" => {
                if let Some(pinned) = &pinned
                    && let Some(answer) = news.params.and_then(|p| ReachWays::deserialize(p).ok())
                {
                    // The update supersedes an earlier read even when both arrived in the same poll.
                    ways = None;
                    pinned.learn(answer);
                }
                false
            }
            // The agent section omits promptCache. Its scope announcement also covers changes to Auto-compact.
            Ok(ClientEvent::Notification(news)) if news.method == "ui/settings/changed" => {
                if news.params.as_ref().is_some_and(|params| params["scope"] == "agent") {
                    inner.read_cache_settings();
                }
                false
            }
            Ok(ClientEvent::Notification(notification)) => lock(&inner.list).follow(&notification),
            Ok(ClientEvent::ServerRequest(request, _)) => lock(&inner.asked).ask(&request),
            Ok(ClientEvent::ServerRequestResolved(done)) => lock(&inner.asked).resolve(&done.request_id),
            Ok(ClientEvent::Status(status)) => {
                match &status {
                    ConnectionStatus::Ready { .. } => {
                        ways = pinned.as_ref().map(|_| ask());
                        abandon(reading.replace(read()));
                        // It may be another version of the core.
                        lock(&inner.lacks).clear();
                        inner.refresh_side_chats();
                        inner.read_cache_settings();
                        for open in &lock(&inner.open).list {
                            if open.there {
                                inner.list_runs(&open.session);
                            }
                        }
                    }
                    ConnectionStatus::Reconnecting { .. } => lock(&inner.asked).anew(),
                    ConnectionStatus::Closed { reason } => {
                        inner.end(Closed::of(reason, options.connector.failure()));
                        break;
                    }
                }
                inner.move_to(LinkState::of(&status, &client.server(), options.connector.failure(), from()));
                inner.hook_link();
                false
            }
            Err(RecvError::Lagged(_)) => {
                ways = pinned.as_ref().map(|_| ask());
                // Some of it is lost, so all of it is taken anew.
                inner.read_cache_settings();
                {
                    let mut asked = lock(&inner.asked);
                    asked.anew();
                    for (request, _) in client.pending_replies() {
                        asked.ask(&request);
                    }
                }
                inner.move_to(LinkState::of(&client.status(), &client.server(), options.connector.failure(), from()));
                inner.hook_link();
                abandon(reading.replace(read()));
                false
            }
            Err(RecvError::Closed) => break,
            Ok(_) => false,
        };
        if changed {
            inner.touched.notify_one();
        }
    }
    abandon(reading);
}

/// The pages of the agents go by what the computer tells by itself, a moment after the connection stands. Without it they would look like those
/// of a computer that has none.
async fn told_of_agents(client: &Client, page: &str) {
    if !page.starts_with("agents") {
        return;
    }
    let store = client.store();
    let mut changes = store.subscribe();
    let come = async { while store.section(SectionName::Agents, None).is_none() && !matches!(changes.recv().await, Err(RecvError::Closed)) {} };
    let _ = tokio::time::timeout(Duration::from_secs(5), come).await;
}

fn abandon(reading: Option<JoinHandle<Result<(), PhoneError>>>) {
    if let Some(reading) = reading {
        reading.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_method_the_phone_needs_is_open_to_a_phone() {
        for method in METHODS {
            let spec = mixdog_app_protocol::client_method_spec(method).unwrap_or_else(|| panic!("{method} is no method of the core"));
            assert!(spec.origins.contains(&mixdog_protocol::Origin::Relay), "{method} is closed to a phone");
        }
    }

    #[test]
    fn the_contract_names_every_message_the_readers_use() {
        use proc_macro2::{TokenStream, TokenTree};
        use std::{collections::HashSet, fs, path::Path};

        // Look through every module, including macro arguments, not just today's match arms. This sees literal wire names and
        // the protocol's variant identifiers, not computed names, aliases from another crate or generated code. The engine's
        // implicit subscriptions, calls and error policy are listed by hand. The phone uses the search results but not the end notice.
        fn collect(tokens: TokenStream, words: &mut HashSet<String>) {
            for token in tokens {
                match token {
                    TokenTree::Group(group) => collect(group.stream(), words),
                    TokenTree::Ident(name) => {
                        words.insert(format!("::{name}"));
                    }
                    TokenTree::Literal(value) => {
                        if let Ok(text) = serde_json::from_str::<String>(&value.to_string()) {
                            words.insert(text);
                        }
                    }
                    _ => {}
                }
            }
        }
        fn read(dir: &Path, words: &mut HashSet<String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    read(&path, words);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let source = fs::read_to_string(path).unwrap();
                    collect(source.parse().unwrap(), words);
                }
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut words = HashSet::new();
        read(&root.join("phone/crates/coy-phone-core/src"), &mut words);
        read(&root.join("desktop/crates/coy-presentation/src"), &mut words);
        let table: Json = serde_json::from_str(include_str!("../../../../core/crates/mixdog-app-protocol/schema/method_table.json")).unwrap();
        for (group, listed) in [("serverRequests", REQUESTS), ("serverNotifications", NOTIFICATIONS), ("clientMethods", METHODS)] {
            for row in table[group].as_array().unwrap() {
                let name = row["method"].as_str().unwrap();
                // The core tells of its phones to clients on its own computer alone. The last two are ordinary strings too (job states and notice
                // tones).
                let desktop = matches!(name, "search/completed" | "reach/read" | "reach/updated");
                if words.contains(name) && !desktop && !matches!(name, "error" | "warning") {
                    assert!(listed.contains(&name) || OPTIONAL_METHODS.contains(&name), "{name} is missing from {group}");
                }
            }
        }
        // The method table doesn't name the Rust variants. Read them from the same macro declarations that produce it.
        for (file, listed) in [("server_requests", REQUESTS), ("notifications", NOTIFICATIONS)] {
            let source = fs::read_to_string(root.join(format!("core/crates/mixdog-app-protocol/src/{file}.rs"))).unwrap();
            let mut count = 0;
            for line in source.lines() {
                let Some((variant, rest)) = line.trim().split_once(" => \"") else { continue };
                let name = rest.split('"').next().unwrap();
                if listed.contains(&name) {
                    count += 1;
                } else if words.contains(&format!("::{variant}")) {
                    assert!(matches!(name, "error" | "warning"), "{variant} ({name}) is missing from {file}");
                }
            }
            assert_eq!(count, listed.len(), "not every entry in {file} was found");
        }
        let errors: Json = serde_json::from_str(include_str!("../../../../core/crates/mixdog-app-protocol/schema/error_data.json")).unwrap();
        for reason in ERRORS {
            assert!(errors["oneOf"].as_array().unwrap().iter().any(|v| v["properties"]["reason"]["enum"][0] == *reason), "unknown reason {reason}");
        }
    }
}
