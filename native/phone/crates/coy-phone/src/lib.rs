//! The phone's core as the Android app calls it (docs/adr/0001): what `coy-phone-core` does, in types that UniFFI carries into
//! Kotlin. A call is a `suspend` function there. What changes comes to a [`PhoneObserver`] as edits of the lists that the app shows,
//! and there is nothing else to ask for.
//!
//! Each core that the phone knows has a [`CoreConnection`] of its own, with an observer of its own. How a core is reached is a matter
//! of the constructor alone. One tokio runtime serves them all. A call runs on it and not on the coroutine that waits for it: a coroutine
//! that is cancelled, because its screen was left, takes back no message that is on its way.

mod computer_update;
mod files;
mod files_seen;
mod page;
pub use page::{PageRefusal, PageWay};
mod folders;
mod going_back;
mod hooks;
pub use hooks::*;
mod reach;
mod rows;
mod settings;
mod side_chat;
pub use side_chat::{SideAnswerer, SideEdit, SideExchange, SideInfo, SideState, SideTrouble, SideWhy};
mod types;
pub use settings::{Confirms, Entry, Say, Setting, SettingChange, SettingKind, SettingOption, SettingsGroup, SettingsPage, SettingsRefused};

use std::future::Future;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use coy_phone_core::{Connection, ConnectionOptions, Connector, Target, TransportHalves, Updates};
use mixdog_app_server_client::discovery::Endpoint;
use mixdog_app_server_client::ws::{FixedEndpoint, WsConnector};
use tokio::runtime::Runtime;

pub use computer_update::{ComputerUpdate, UpdateAct, UpdateStand, UpdateTrouble, UpdateWaitsFor};
pub use files::{
    CoreFiles, DrawerFailure, FileDesk, FileDrawer, FileEdit, FileItem, FileProblem, FileState, FileWay, FilesObserver, LandedFile, NewFile, new_file_id,
};
pub use files_seen::{FileLink, SeenFailure, SeenFile, SeenKind, SeenPage, SeenPicture, SeenText, file_link};
pub use folders::{FolderFailure, FolderInside, FolderPlace, FolderPlaceKind, FolderShown};
pub use going_back::{About, Asked, Back, Branch, GoingBack, Left, Returned, ReturnedFile, Told, Undo, WayBack, WentBack};
pub use reach::{Association, Host, HostAddress, HostProblem, Hosts, KeyFailure, KeystoreSigner, PhonePairing, ReachFailure};
pub use rows::{Agent, Attachment, Ending, Failure, NoticeTone, RowContent, RowItem, SentFile, ToolState, UsedUp, Verdict};
pub use types::{
    AmountKind, Answer, Asks, Became, CacheAct, CacheFront, CacheGone, CacheKeeps, CacheNext, CacheStopped, CacheView, CacheWork, Change, ChangeLine,
    ChangedFile, ChangesOf, Choice, Closing, ConnectedFrom, ContextClear, ContextSize, ContextUse, ConversationState, CoreInfo, CoreOnly, Damage, Doing,
    FileRefusal, Found, FoundSession, Goal, GoalAct, GoalState, Here, Hunk, Lasting, LineKind, LinkProblem, LinkState, Message, Model, ModelChoice, NewTask,
    NoWay, NotCompacted, Older, OpenTask, OwnNetwork, Passage, PhoneFailure, PhoneUpdate, Plan, PlanAmount, PlanLimit, Project, ProjectChanges, PromptFile,
    Provider, Question, QuestionAnswer, Request, RequestKind, RowEdit, Run, RunState, SessionEdit, SessionItem, SkillName, StartContext, StartItem, StartKind,
    StartPart, TurnChanges, UndoTold, WaitingMessage, WayOn, WaysOn,
};

uniffi::setup_scaffolding!();

/// Two threads: one may be busy with a long conversation while the other keeps the connection.
static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("coy-phone").enable_all().build().expect("the system starts two threads")
});

/// Runs `work` to its end on the runtime, whoever waits for it.
async fn run<T: Send + 'static>(work: impl Future<Output = Result<T, coy_phone_core::PhoneError>> + Send + 'static) -> Result<T, PhoneFailure> {
    match RUNTIME.spawn(work).await {
        Ok(done) => Ok(done?),
        Err(error) => Err(PhoneFailure::Protocol { why: error.to_string() }),
    }
}

/// The app's side: it is told of every change.
#[uniffi::export(foreign)]
pub trait PhoneObserver: Send + Sync {
    /// Takes in one update. The calls come one after the other and in order, so a list that applies the edits is always the one that
    /// is meant. They come from one native thread of the connection's own, which may wait here: what happens meanwhile comes as fewer,
    /// larger updates. JNA makes a new Java thread of it for each call, unless the app has it stay attached before it first uses this
    /// library (`Native.setCallbackThreadInitializer` for each callback of the generated `vtable`, with a `CallbackThreadInitializer`
    /// that does not detach). An exception ends the connection, since the app's lists would be wrong from then on.
    fn updated(&self, update: PhoneUpdate) -> Result<(), ObserverFailure>;
}

/// The observer threw something.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ObserverFailure {
    #[error("the observer failed: {why}")]
    Failed { why: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for ObserverFailure {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed { why: error.reason }
    }
}

/// What the app says of itself.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PhoneSettings {
    /// What the core calls this device, as the person knows it.
    pub device: String,
    pub app_version: String,
    /// The person's locale (a BCP 47 tag). Android tells it to nobody but the Java side. The first connection of the process decides:
    /// a change takes effect when the app starts again.
    pub locale: String,
}

/// Which core a connection is to: the id the app keeps it under, and the name the person knows it by.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreRef {
    pub id: String,
    pub name: String,
}

/// The way to a core over a port of the phone itself. For development: `adb reverse` lays the port of a host's core there. The three
/// are in that core's discovery file (`daemon.json`: `core.rpc.port`, `endpoints.session.token`, `core.version`).
#[derive(Debug, Clone, uniffi::Record)]
pub struct LoopbackEndpoint {
    pub port: u16,
    pub token: String,
    pub version: String,
}

struct Loopback {
    connector: WsConnector,
    version: String,
}

#[async_trait::async_trait]
impl Connector for Loopback {
    async fn open(&self, target: &Target) -> Result<TransportHalves, String> {
        self.connector.open(target).await
    }

    fn version(&self) -> Option<String> {
        Some(self.version.clone())
    }
}

/// The connection to one core. It connects by itself, again and again, until [`CoreConnection::disconnect`] or until the app lets go of it.
#[derive(uniffi::Object)]
pub struct CoreConnection {
    connection: Arc<Connection>,
}

impl CoreConnection {
    fn start(core: CoreRef, connector: Arc<dyn Connector>, settings: PhoneSettings, observer: Arc<dyn PhoneObserver>) -> Arc<Self> {
        // Refused when another connection of this process, or something it called, was first.
        let _ = mixdog_js::set_default_locale(&settings.locale);
        let _on_runtime = RUNTIME.enter();
        let (connection, updates) = Connection::start(ConnectionOptions {
            core: coy_phone_core::CoreRef { id: core.id, name: core.name },
            connector,
            device: settings.device,
            version: settings.app_version,
        });
        Self::observe(connection, updates, observer)
    }

    fn observe(connection: Connection, updates: Updates, observer: Arc<dyn PhoneObserver>) -> Arc<Self> {
        let connection = Arc::new(connection);
        let told = Arc::downgrade(&connection);
        // A thread of its own that lives as long as the connection: the Java side is called from here alone, and never while a worker
        // of the runtime waits for it.
        let phone = connection.core().id.clone();
        let tell = move || {
            if RUNTIME.block_on(tell(updates, &phone, &*observer)).is_err()
                && let Some(connection) = told.upgrade()
            {
                RUNTIME.block_on(connection.close());
            }
        };
        std::thread::Builder::new().name("coy-phone-updates".to_owned()).spawn(tell).expect("the system starts a thread");
        Arc::new(Self { connection })
    }
}

/// The least time between two updates of a conversation. A reply streams in more pieces than a screen has frames, and each would
/// carry its row as it is by then into Kotlin; what comes in this time is one.
const BEAT: Duration = Duration::from_millis(30);

/// `phone`: the association, by which the core knows the phone as well. A connection for development has another id, and no files.
async fn tell(mut updates: Updates, phone: &str, observer: &dyn PhoneObserver) -> Result<(), ObserverFailure> {
    while let Some(update) = updates.next().await {
        let streams = matches!(update, coy_phone_core::Update::Conversation { .. });
        observer.updated(PhoneUpdate::of(update, phone, &|provider| updates.provider_name(provider)))?;
        if streams {
            tokio::time::sleep(BEAT).await;
        }
    }
    Ok(())
}

#[uniffi::export]
impl CoreConnection {
    #[uniffi::constructor]
    pub fn over_loopback(core: CoreRef, endpoint: LoopbackEndpoint, settings: PhoneSettings, observer: Arc<dyn PhoneObserver>) -> Arc<Self> {
        let connector = WsConnector::new(Arc::new(FixedEndpoint(Endpoint { port: endpoint.port, token: endpoint.token })));
        Self::start(core, Arc::new(Loopback { connector, version: endpoint.version }), settings, observer)
    }

    #[uniffi::constructor]
    pub async fn to_host(
        id: String,
        hosts: Arc<Hosts>,
        signer: Arc<dyn KeystoreSigner>,
        settings: PhoneSettings,
        observer: Arc<dyn PhoneObserver>,
    ) -> Result<Arc<Self>, ReachFailure> {
        let _ = mixdog_js::set_default_locale(&settings.locale);
        RUNTIME
            .spawn_blocking(move || {
                let (connection, updates) = Connection::to_host(&id, hosts.store.clone(), reach::key(signer)?, settings.device, settings.app_version)?;
                Ok(Self::observe(connection, updates, observer))
            })
            .await?
    }

    pub fn network_changed(&self) {
        self.connection.network_changed();
    }

    /// The networks that this phone makes, all of them, each time one comes or goes. The computer is looked for in them.
    pub fn set_own_networks(&self, networks: Vec<OwnNetwork>) {
        let read = |own: OwnNetwork| Some(coy_phone_core::reach::OwnNetwork { address: own.address.parse().ok()?, prefix: own.prefix, cable: own.cable });
        self.connection.set_own_networks(networks.into_iter().filter_map(read).collect());
    }

    /// The files between this phone and the core. There is one of these at a time for a core: the one before has to be stopped. Refused
    /// for a connection over a port of the phone itself.
    pub fn files(&self, desk: Arc<FileDesk>, observer: Arc<dyn FilesObserver>) -> Result<Arc<CoreFiles>, PhoneFailure> {
        let _on_runtime = RUNTIME.enter();
        CoreFiles::open(&self.connection, desk, observer)
    }

    /// A numeric socket address, with brackets around an IPv6 address.
    pub fn add_hint(&self, endpoint: String) -> Result<(), ReachFailure> {
        self.connection.add_hint(endpoint.parse().map_err(|_| ReachFailure::Address)?);
        Ok(())
    }

    /// Which core this is.
    pub fn core(&self) -> CoreRef {
        let core = self.connection.core();
        CoreRef { id: core.id.clone(), name: core.name.clone() }
    }

    /// Tries to connect at once in place of waiting for the next try: the network is back, the app is in front again.
    pub fn wake(&self) {
        self.connection.wake();
    }

    /// Ends the connection for good. The observer hears of it last.
    pub async fn disconnect(&self) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move {
            connection.close().await;
            Ok(())
        })
        .await
    }

    /// Asks the desktop to act. Progress comes with the online core's next report.
    pub async fn update_computer(&self, act: UpdateAct) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.update_computer(act.into()).await }).await
    }

    /// Reads the list of sessions anew.
    pub async fn refresh_sessions(&self) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.refresh_sessions().await }).await
    }

    /// Reads older sessions into the list.
    pub async fn more_sessions(&self) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.more_sessions().await }).await
    }

    /// The person's sessions, the newest first, archived ones among them. `next` of what comes leads to those after it.
    pub async fn all_sessions(&self, after: Option<String>) -> Result<Found, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.all_sessions(after.as_deref()).await }).await?.into())
    }

    /// Archived sessions, the newest first.
    pub async fn archived_sessions(&self, after: Option<String>) -> Result<Found, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.archived_sessions(after.as_deref()).await }).await?.into())
    }

    /// Sessions in which this was said, archived ones among them, in the order of the core.
    pub async fn search(&self, words: String) -> Result<Vec<FoundSession>, PhoneFailure> {
        let connection = self.connection.clone();
        let sessions = run(async move { connection.search(&words).await }).await?;
        Ok(sessions.into_iter().map(Into::into).collect())
    }

    /// What has changed since the last commit in this session's folder.
    pub async fn project_changes(&self, session: String) -> Result<Option<ProjectChanges>, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.project_changes(&session).await }).await?.map(Into::into))
    }

    /// The lines of a file's change, when there is a patch to show.
    pub async fn change_of(&self, of: ChangesOf, path: String) -> Result<Option<Change>, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.change_of(&of.into(), &path).await }).await?.map(Into::into))
    }

    /// Takes back the turn's changes to files, or makes them again.
    pub async fn undo_changes(&self, session: String, checkpoint: String, again: bool) -> Result<UndoTold, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.undo_changes(&session, &checkpoint, again).await }).await?.into())
    }

    /// What going back to this row would take along.
    pub async fn outlook(&self, session: String, message: String) -> Result<GoingBack, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.outlook(&session, &message).await }).await?.into())
    }

    /// Give the choice as it came with the question. A changed conversation brings a fresh question.
    pub async fn go_back(&self, session: String, back: Back) -> Result<WentBack, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.go_back(&session, &back.into()).await }).await?.into())
    }

    pub async fn settle_undo(&self, session: String, operation: String, go_on: bool) -> Result<WentBack, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.settle_undo(&session, &operation, go_on).await }).await?.into())
    }

    /// A new conversation that goes on from this row: a message of the person (`can_go_back`), or the end of a turn whose last reply
    /// `can_branch`.
    pub async fn branch_off(&self, session: String, row: String) -> Result<Branch, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.branch_off(&session, &row).await }).await?.into())
    }

    pub fn watch_side_chat(&self, session: String) {
        self.connection.watch_side_chat(&session);
    }

    pub fn unwatch_side_chat(&self, session: String) {
        self.connection.unwatch_side_chat(&session);
    }

    /// A refusal comes by the observer even if the screen has gone away.
    pub fn ask_beside(&self, session: String, question: String) {
        self.connection.ask_beside(&session, question);
    }

    pub async fn stop_side_chat(&self, session: String) -> Result<Option<SideTrouble>, PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { Ok(connection.stop_side_chat(&session).await.map(Into::into)) }).await
    }

    pub async fn clear_side_chat(&self, session: String) -> Result<Option<SideTrouble>, PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { Ok(connection.clear_side_chat(&session).await.map(Into::into)) }).await
    }

    pub async fn choose_side_model(&self, choice: Option<ModelChoice>) -> Result<Option<SideTrouble>, PhoneFailure> {
        let connection = self.connection.clone();
        let choice = choice.map(|it| coy_phone_core::presentation::side_chat::SideModel { provider: it.provider, model: it.model });
        run(async move { Ok(connection.choose_side_model(choice).await.map(Into::into)) }).await
    }

    pub async fn set_goal(&self, session: String, words: String, minutes: Option<u32>) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.set_goal(&session, &words, minutes).await }).await
    }

    pub async fn control_goal(&self, session: String, act: GoalAct) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.control_goal(&session, act.into()).await }).await
    }

    /// The skills that a message can name here, without the dollar sign.
    pub async fn skills_here(&self, place: Here) -> Result<Vec<SkillName>, PhoneFailure> {
        let connection = self.connection.clone();
        let skills = run(async move { connection.skills_here(&place.into()).await }).await?;
        Ok(skills.into_iter().map(Into::into).collect())
    }

    /// The best matches in the project here. A folder ends in a slash.
    pub async fn files_here(&self, place: Here, words: String) -> Result<Vec<String>, PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.files_here(&place.into(), &words).await }).await
    }

    /// Puts a summary in place of what was said so far, at the end of the turn if one runs. Without one it comes back once that is done, which
    /// can take minutes, and says when it failed.
    pub async fn compact(&self, session: String) -> Result<Option<NotCompacted>, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.compact(&session).await }).await?.map(|failed| NotCompacted { why: failed.why }))
    }

    /// Reads messages from before the first row of an open conversation. They come as an update, and its state says how that goes.
    pub async fn read_older(&self, session: String) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.read_older(&session).await }).await
    }

    /// Clears the context without removing messages. A busy conversation refuses with `CONTEXT_BUSY`.
    pub async fn clear_context(&self, session: String) -> Result<ContextClear, PhoneFailure> {
        let connection = self.connection.clone();
        let coy_phone_core::ContextClear { cleared, tokens_before } = run(async move { connection.clear_context(&session).await }).await?;
        Ok(ContextClear { cleared, tokens_before })
    }

    /// Repairs the record of a conversation up to what is damaged in it. What follows is kept apart.
    pub async fn repair_conversation(&self, session: String) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.repair(&session).await }).await
    }

    /// Copies a whole conversation, as far as it can be read, into a new one, and answers with its name.
    pub async fn copy_conversation(&self, session: String) -> Result<String, PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.copy_whole(&session).await }).await
    }

    /// Names a conversation. A blank name changes nothing.
    pub async fn rename_conversation(&self, session: String, title: String) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.rename(&session, &title).await }).await
    }

    /// Hides this session at once and restores it if the core refuses.
    pub async fn archive(&self, session: String) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.archive(&session).await }).await
    }

    /// Brings an archived session back to the list.
    pub async fn unarchive(&self, session: String) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.unarchive(&session).await }).await
    }

    /// Opens a conversation, whose rows are told from now on until [`CoreConnection::close_conversation`].
    pub async fn open_conversation(&self, session: String) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.open(&session).await }).await
    }

    /// Stops following a conversation. Its work goes on.
    pub fn close_conversation(&self, session: String) {
        self.connection.close_conversation(&session);
    }

    /// Sends a message and answers the name it went under, which its row has too (`sent_as`). While there is no connection it waits
    /// for one. Repeating it with the same UUID is safe even after the app exits.
    pub async fn send(&self, session: String, message: Message) -> Result<String, PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.send(&session, message.into()).await }).await
    }

    pub async fn set_cache_keep(&self, session: String, keep: bool) -> Result<(), SettingsRefused> {
        let connection = self.connection.clone();
        settings::run(async move { connection.set_cache_keep(&session, keep).await.map(drop) }).await
    }

    /// Switches ultracode for the next turn.
    pub async fn set_ultracode(&self, session: String, on: bool) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.set_ultracode(&session, on).await }).await
    }

    /// Stops a run shown above the message field.
    pub async fn stop_run(&self, session: String, run_id: String) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.stop_run(&session, &run_id).await }).await
    }

    /// Reads the small picture named on a message row. None when no preview is available.
    pub async fn thumbnail(&self, reference: String) -> Result<Option<Vec<u8>>, PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.thumbnail(&reference).await }).await
    }

    /// Takes a waiting message back by name. None means it has already left the queue.
    pub async fn take_back(&self, session: String, name: String) -> Result<Option<String>, PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.take_back(&session, &name).await }).await
    }

    /// Stops the running turn. The answer is a message that nothing had come of yet: it goes back into the field.
    pub async fn stop(&self, session: String) -> Result<Option<String>, PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.stop(&session).await }).await
    }

    pub async fn settings_page(&self, id: String) -> Result<SettingsPage, SettingsRefused> {
        let connection = self.connection.clone();
        settings::run(async move { connection.settings_page(&id).await }).await
    }
    pub async fn change_setting(&self, page: String, setting: String, change: SettingChange) -> Result<SettingsPage, SettingsRefused> {
        let connection = self.connection.clone();
        settings::run(async move { connection.change_setting(&page, &setting, change.into()).await }).await
    }
    /// Providers and their models in picker order.
    pub async fn models(&self) -> Result<Vec<Provider>, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.models().await }).await?.into_iter().map(Into::into).collect())
    }

    /// The choice for a new task, if the host lets a phone read it.
    pub async fn new_task_model(&self) -> Result<Option<ModelChoice>, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.new_task_model().await }).await?.map(Into::into))
    }

    /// Whether a new task starts with ultracode when nobody says so. None from a computer that does not tell.
    pub async fn new_task_ultracode(&self) -> Result<Option<bool>, PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.new_task_ultracode().await }).await
    }

    /// What a task in `folder` would begin with on `model`, before anything is said. None from a computer that does not reckon it.
    pub async fn starting_context(
        &self,
        folder: Option<String>,
        model: Option<ModelChoice>,
        ultracode: Option<bool>,
    ) -> Result<Option<StartContext>, PhoneFailure> {
        let connection = self.connection.clone();
        let model = model.map(Into::into);
        Ok(run(async move { connection.starting_context(folder.as_deref(), model.as_ref(), ultracode).await }).await?.map(Into::into))
    }

    /// Changes this conversation alone, leaving the default alone.
    pub async fn set_model(&self, session: String, choice: ModelChoice) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.set_model(&session, choice.into()).await }).await
    }

    /// Asks what is left at the provider that an open conversation runs on, for whoever looks and when a turn has ended. It comes with the
    /// conversation's state. The core is asked at most every two minutes. `anew`: the person wants the provider itself asked, now.
    pub async fn ask_plan(&self, session: String, anew: bool) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.ask_plan(&session, anew).await }).await
    }

    /// Reads which sizes the context of an open conversation can have. They come with its state.
    pub async fn read_sizes(&self, session: String) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.read_sizes(&session).await }).await
    }

    /// Has the conversation go on with a context of `tokens` from its next message on.
    pub async fn set_context_size(&self, session: String, tokens: i64) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.set_context_size(&session, tokens).await }).await
    }

    /// Reads what decides which ways on an open conversation has that a limit has stopped, for whoever looks at it. They come with its state.
    pub async fn look_for_ways(&self, session: String) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.look_for_ways(&session).await }).await
    }

    /// The models that a conversation can go on in that a limit has stopped: without those that the limit is for, and those whose own is used up.
    pub async fn models_to_go_on(&self, session: String) -> Result<Vec<Provider>, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.models_to_go_on(&session).await }).await?.into_iter().map(Into::into).collect())
    }

    /// Has the stopped `turn` go on in the model that the conversation has. None when it does.
    pub async fn go_on(&self, session: String, turn: String) -> Result<Option<NoWay>, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.go_on(&session, &turn).await }).await?.map(Into::into))
    }

    /// Has it go on in another model, which the conversation keeps.
    pub async fn go_on_in(&self, session: String, turn: String, provider: String, model: String) -> Result<Option<NoWay>, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.go_on_in(&session, &turn, &provider, &model).await }).await?.map(Into::into))
    }

    /// Has the core go on by itself once the limit starts anew. When that is comes with the conversation's state.
    pub async fn go_on_later(&self, session: String) -> Result<Option<NoWay>, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.go_on_later(&session).await }).await?.map(Into::into))
    }

    /// The core is not to go on by itself.
    pub async fn stop_waiting(&self, session: String) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.stop_waiting(&session).await }).await
    }

    /// The projects of the core, to start a task in.
    pub async fn projects(&self) -> Result<Vec<Project>, PhoneFailure> {
        let connection = self.connection.clone();
        let projects = run(async move { connection.projects().await }).await?;
        Ok(projects.into_iter().map(Into::into).collect())
    }

    /// Opens the folder for a task that needs files before its first message.
    pub async fn open_task(&self, task: OpenTask) -> Result<SessionItem, PhoneFailure> {
        let connection = self.connection.clone();
        let task = coy_phone_core::OpenTask { folder: task.folder, model: task.model.map(Into::into), ultracode: task.ultracode, name: task.name };
        Ok(run(async move { connection.open_task(task).await }).await?.into())
    }

    /// Starts a task with its first message, in a folder of the core or in none, and answers its session.
    pub async fn start_task(&self, task: NewTask) -> Result<SessionItem, PhoneFailure> {
        let connection = self.connection.clone();
        Ok(run(async move {
            connection
                .start_task(coy_phone_core::NewTask {
                    model: task.model.map(Into::into),
                    files: task.files.into_iter().map(Into::into).collect(),
                    name: task.name,
                    folder: task.folder,
                    text: task.text,
                    ultracode: task.ultracode,
                })
                .await
        })
        .await?
        .into())
    }

    /// The rules that would let the command of this request run without a question from now on; empty where the computer proposes none.
    pub async fn rules_for(&self, request: String) -> Result<Vec<String>, PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.rules_for(&request).await }).await
    }

    /// Answers a request, and returns once the core has taken it. An answer to a command is not repeated after a loss.
    pub async fn answer(&self, request: String, answer: Answer) -> Result<(), PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { connection.answer(&request, answer.into()).await }).await
    }
}

#[cfg(test)]
mod tests;
