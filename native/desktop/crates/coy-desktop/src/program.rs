//! What the program has once, however many windows it has, or none: the link to its core with the model that is attached to it, and what the core
//! needs a desktop for (docs/adr/0033). It shows the notifications, says for how long nobody has used the computer, and keeps that awake while
//! something works.
//!
//! A window hears of all this by events ([`Told`]) and begins with what is known by then. It has a list of the sessions and a state of the link
//! of its own, which are the same as the program's, because what it draws goes by them.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use coy_presentation::listing::SessionIndex;
use coy_presentation::mirror::{self, Batch};
use gpui_kit::*;
use mixdog_app_server_client::{ClientError, ProtocolClient, RpcNotification, StoreChange};
use mixdog_protocol::{SectionName, ThreadSummary};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::attachments::Thumbnails;
use crate::awake::{Awake, Work};
use crate::connection::{self, Attachment, Begin, Core, Link, LinkEvent, LinkState, LinkStatus, SHOW_NOTIFICATION};
use crate::dictation::Dictation;
use crate::import_gate::{self, Gate};
use crate::import_talks::{self, Imports};
use crate::import_view::{ImportEvent, ImportView};
use crate::limits::{self, Quotas};
use crate::notifications::{self, Shown};
use crate::own_browsers::{self, OwnBrowsers};
use crate::prefs::Prefs;
use crate::strings::{I18n, t};
use crate::updates::Updates;
use crate::workbench::page::agents::{self, Agents};
use crate::workbench::page::gecko::{self, Gecko};
use crate::{leaving, windows};

/// How long a Coy that waits leaves it before it starts another core.
const PAUSES: [Duration; 4] = [Duration::from_secs(1), Duration::from_secs(10), Duration::from_secs(60), Duration::from_secs(600)];

/// Whether the core's sessions are known: they say where the last task worked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listing {
    Reading,
    Read,
    Failed,
}

/// What a window hears.
pub enum Told {
    /// It stands otherwise with the link ([`Program::state`]).
    Status,
    /// There is a core ([`Program::core`]).
    Attached,
    /// The link and the core are given up, and another link begins.
    Detached,
    /// The offer to import was answered ([`Program::import`]).
    Imported,
    /// A notification of the app's feed.
    App(RpcNotification),
    /// The client has missed something, or was away: whatever was read before may be another now.
    Relist,
    /// The sessions, as the core lists them.
    Listed(Result<Rc<Vec<ThreadSummary>>, Rc<ClientError>>),
    /// What has changed in the model.
    Changed(Rc<Batch>),
    /// What the core has to tell whoever sits here (section `notice`).
    News,
}

pub struct Program {
    /// The runtime of the link. To connect anew drops it with its tasks and starts another.
    link: Option<Link>,
    /// They follow the link at hand: its events, the model's change sets, the section store.
    link_tasks: Vec<Task<()>>,
    reports: Option<Task<()>>,
    core: Option<Core>,
    state: LinkState,
    /// The import offer, shown before any core starts (ADR 0016); `None` once it is answered or not needed.
    import: Option<Entity<ImportView>>,
    sessions: SessionIndex,
    listing: Listing,
    awake: Awake,
    /// The sessions that the person looks at, by the window that shows them.
    looks: HashMap<WindowId, Vec<String>>,
    /// Starts another core while Coy waits without a window, and how often that was needed.
    again: Option<Task<()>>,
    tries: usize,
    _follows: Vec<Subscription>,
}

struct Shared(Entity<Program>);

impl Global for Shared {}

impl EventEmitter<Told> for Program {}

impl Program {
    /// The one that there is. The first to ask has it connect.
    pub fn of(cx: &mut App) -> Entity<Program> {
        if let Some(shared) = cx.try_global::<Shared>() {
            return shared.0.clone();
        }
        let program = cx.new(|cx| Program {
            link: None,
            link_tasks: Vec::new(),
            reports: None,
            core: None,
            state: LinkState::default(),
            import: None,
            sessions: SessionIndex::default(),
            listing: Listing::Reading,
            awake: Awake::default(),
            looks: HashMap::new(),
            again: None,
            tries: 0,
            _follows: vec![cx.observe_self(Self::keep_awake), cx.observe_global::<Prefs>(Self::keep_awake), crate::setup::follow_fonts(cx)],
        });
        cx.set_global(Shared(program.clone()));
        cx.on_system_notification_response(|response, cx| windows::show_session(&response.tag, None, cx));
        program.update(cx, Self::begin);
        program
    }

    /// The same for whoever hears what it says, and does not want one that connects for that alone.
    pub fn there(cx: &App) -> Option<Entity<Program>> {
        Some(cx.try_global::<Shared>()?.0.clone())
    }

    /// What it is just now, for whoever only looks.
    pub fn now(cx: &App) -> Option<&Program> {
        Some(cx.try_global::<Shared>()?.0.read(cx))
    }

    pub fn state(&self) -> &LinkState {
        &self.state
    }

    pub fn core(&self) -> Option<&Core> {
        self.core.as_ref()
    }

    pub fn import(&self) -> Option<&Entity<ImportView>> {
        self.import.as_ref()
    }

    pub fn sessions(&self) -> &SessionIndex {
        &self.sessions
    }

    pub fn listing(&self) -> Listing {
        self.listing
    }

    /// The start path: find or start the core, connect, attach the model. What Mixdog has left is asked about first.
    fn begin(&mut self, cx: &mut Context<Self>) {
        match import_gate_of(cx) {
            Gate::Start => self.connect(Begin::Connect, cx),
            gate => {
                Updates::of(cx).read(cx).asks_first();
                let view = cx.new(|_| ImportView::new(gate));
                self._follows.push(cx.subscribe(&view, |this, _, event: &ImportEvent, cx| match event {
                    ImportEvent::Start => {
                        this.import = None;
                        this.connect(Begin::Connect, cx);
                        cx.emit(Told::Imported);
                    }
                }));
                self.import = Some(view);
            }
        }
    }

    fn connect(&mut self, begin: Begin, cx: &mut Context<Self>) {
        match Link::start(begin, cx.global::<I18n>().0.locale().tag()) {
            Ok((link, events)) => {
                self.link = Some(link);
                self.link_tasks.push(Self::follow_link(events, self.state.generation(), cx));
            }
            Err(error) => self.stands(LinkStatus::Closed { reason: error.to_string(), own_core: false }, cx),
        }
    }

    /// The button of a banner: the old link, its client, model and tasks go, and another one begins.
    pub fn connect_anew(&mut self, begin: Begin, cx: &mut Context<Self>) {
        if self.state.begin(begin).is_none() {
            return;
        }
        self.link_tasks.clear();
        self.link = None;
        self.has_core(None, cx);
        cx.emit(Told::Detached);
        cx.emit(Told::Status);
        self.connect(begin, cx);
        cx.notify();
    }

    /// Quits: the client goes, then the core with all that it does. The answer comes when its process is gone.
    pub fn end(&mut self, cx: &mut Context<Self>) -> Task<()> {
        self.link_tasks.clear();
        self.again = None;
        let link = self.link.take();
        self.has_core(None, cx);
        cx.emit(Told::Detached);
        cx.background_spawn(async move {
            drop(link);
            connection::end_core();
        })
    }

    /// There is no core any more, and nobody sees that. A Coy that waits needs one, for the phone and for what begins by itself, so it starts one
    /// again, with a pause that grows: one that dies again and again is not to keep the computer busy. A core that somebody has told to end takes
    /// the desktop with it.
    fn comes_again(&mut self, cx: &mut Context<Self>) {
        if self.state.status == LinkStatus::Ready {
            (self.again, self.tries) = (None, 0);
        }
        if !self.state.status.ended() || windows::front(cx).is_some() || windows::are_on_their_way(cx) || leaving::is_under_way(cx) {
            return;
        }
        if matches!(self.state.status, LinkStatus::Exited { told: true, .. }) {
            log::info!("the core was told to end, and nobody uses this desktop");
            return cx.defer(leaving::go);
        }
        let pause = PAUSES[self.tries.min(PAUSES.len() - 1)];
        self.tries += 1;
        self.again = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let _ = this.update(cx, |program, cx| {
                if windows::front(cx).is_none() {
                    program.connect_anew(Begin::Connect, cx);
                }
            });
        }));
    }

    fn has_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.reports = None;
        self.core = core.clone();
        Thumbnails::set_core(core.clone(), cx);
        Quotas::shared(cx).update(cx, |quotas, cx| quotas.set_core(core.clone(), cx));
        Gecko::shared(cx).update(cx, |gecko, cx| gecko.set_core(core.clone(), cx));
        Agents::shared(cx).update(cx, |agents, cx| agents.set_core(core.clone(), cx));
        OwnBrowsers::shared(cx).update(cx, |browsers, cx| browsers.set_core(core.clone(), cx));
        Imports::shared(cx).update(cx, |imports, cx| imports.set_core(core.clone(), cx));
        Dictation::shared(cx).update(cx, |dictation, cx| dictation.set_core(core, cx));
    }

    fn follow_link(mut events: UnboundedReceiver<LinkEvent>, generation: u64, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while let Some(event) = events.recv().await {
                if this.update(cx, |program, cx| program.hear(generation, event, cx)).is_err() {
                    break;
                }
            }
        })
    }

    fn stands(&mut self, status: LinkStatus, cx: &mut Context<Self>) {
        if status != LinkStatus::Ready {
            self.reports = None;
        }
        if self.state.on_status(self.state.generation(), status) {
            Updates::of(cx).update(cx, |updates, _| updates.link(&self.state.status));
        }
        crate::smoke::observe(&self.state.status);
        self.comes_again(cx);
        cx.emit(Told::Status);
        cx.notify();
    }

    fn hear(&mut self, generation: u64, event: LinkEvent, cx: &mut Context<Self>) {
        if generation != self.state.generation() {
            return;
        }
        match event {
            LinkEvent::Updater => {
                self.reports = self.core.clone().map(|core| leaving::phone::reports(core, cx));
            }
            LinkEvent::Update(params, address) => {
                if let Some(core) = self.core.clone() {
                    let this = cx.weak_entity();
                    cx.defer(move |cx| {
                        leaving::phone::command(core.clone(), params, address, cx);
                        // What comes of the press is told at once.
                        let _ = this.update(cx, |this, cx| this.reports = Some(leaving::phone::reports(core, cx)));
                    });
                }
            }
            LinkEvent::Status(status) => self.stands(status, cx),
            LinkEvent::Attached(Attachment { core, changes }) => {
                self.has_core(Some(core.clone()), cx);
                self.link_tasks.push(Self::follow_changes(changes, cx));
                self.link_tasks.push(Self::follow_sections(&core, cx));
                self.list(cx);
                cx.emit(Told::Attached);
                cx.notify();
            }
            LinkEvent::App(notification) if notification.method == "setup/hostRequest" => {
                if let (Some(core), Some(params)) = (&self.core, notification.params) {
                    crate::setup::host(core, params, cx);
                }
            }
            LinkEvent::SetupChange { thread, id } => {
                if let Some(core) = &self.core {
                    crate::setup::change(core, thread, id, cx);
                }
            }
            LinkEvent::App(notification) if notification.method == SHOW_NOTIFICATION => {
                if let Some(shown) = notification.params.as_ref().and_then(Shown::read) {
                    self.show(shown, cx);
                }
            }
            // The model has it and hands it to the cards that show the file. Its steps come several times a second, and nothing else goes by them.
            LinkEvent::App(notification) if notification.method == "files/changed" => {}
            // How far the download is comes several times a second, too.
            LinkEvent::App(notification) if notification.method == gecko::UPDATED => {
                Gecko::shared(cx).update(cx, |gecko, cx| gecko.is_told(&notification, cx));
            }
            LinkEvent::App(notification) if notification.method == import_talks::PROGRESS => {
                Imports::shared(cx).update(cx, |imports, cx| imports.is_told(&notification, cx));
            }
            LinkEvent::App(notification) if notification.method == agents::CHANGED => {
                Agents::shared(cx).update(cx, |agents, cx| agents.is_told(&notification, cx));
            }
            LinkEvent::App(notification) if notification.method == own_browsers::CHANGED => {
                OwnBrowsers::shared(cx).update(cx, |browsers, cx| browsers.is_told(&notification, cx));
            }
            LinkEvent::App(notification) => {
                if self.sessions.apply(&notification) {
                    cx.notify();
                }
                cx.emit(Told::App(notification));
            }
            LinkEvent::Relist => {
                self.list(cx);
                Gecko::shared(cx).update(cx, Gecko::read_again);
                Agents::shared(cx).update(cx, Agents::read_again);
                OwnBrowsers::shared(cx).update(cx, OwnBrowsers::read_again);
                Imports::shared(cx).update(cx, Imports::read_again);
                Dictation::shared(cx).update(cx, Dictation::read);
                cx.emit(Told::Relist);
            }
        }
    }

    /// Reads the sessions, and every window hears what came of it.
    pub fn list(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        if self.listing == Listing::Failed {
            self.listing = Listing::Reading;
        }
        let listing = core.spawn(Core::list_threads(core.client.clone()));
        cx.spawn(async move |this, cx| {
            let Some(listed) = listing.await else { return };
            let _ = this.update(cx, |program, cx| {
                match &listed {
                    Ok(threads) => {
                        program.sessions.replace(threads.clone());
                        program.listing = Listing::Read;
                    }
                    Err(_) if program.listing == Listing::Reading => program.listing = Listing::Failed,
                    Err(error) => log::warn!("thread/list: {error}"),
                }
                cx.emit(Told::Listed(listed.map(Rc::new).map_err(Rc::new)));
                cx.notify();
            });
        })
        .detach();
    }

    /// The bridge's foreground half: each wakeup drains what is queued and merges it, and the windows update the entities that it names.
    fn follow_changes(mut changes: coy_presentation::ChangeReceiver, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while let Some(first) = changes.recv().await {
                let mut queued = vec![first];
                while let Some(more) = changes.try_recv() {
                    queued.push(more);
                }
                let batch = mirror::coalesce(queued);
                let told = this.update(cx, |_, cx| {
                    // Whether somebody has to answer, and what works.
                    if batch.lanes || batch.approvals || batch.everything {
                        cx.notify();
                    }
                    cx.emit(Told::Changed(Rc::new(batch)));
                });
                if told.is_err() {
                    break;
                }
            }
        })
    }

    fn follow_sections(core: &Core, cx: &mut Context<Self>) -> Task<()> {
        let mut changes = core.client.store().subscribe();
        cx.spawn(async move |this, cx| {
            loop {
                let [commands, quotas, news] = match changes.recv().await {
                    Ok(StoreChange::Section { section: SectionName::Usage, key }) => [false, key.as_deref() == Some(limits::DASHBOARD), false],
                    Ok(StoreChange::Section { section: SectionName::HostShellJobs, .. }) => [true, false, false],
                    Ok(StoreChange::Section { section: SectionName::Notice, .. }) => [false, false, true],
                    Ok(_) => continue,
                    Err(RecvError::Lagged(_)) => [true, true, true],
                    Err(RecvError::Closed) => break,
                };
                if !commands && !quotas && !news {
                    continue;
                }
                let told = this.update(cx, |_, cx| {
                    if quotas {
                        Quotas::shared(cx).update(cx, |quotas, cx| quotas.told(cx));
                    }
                    if commands {
                        cx.notify();
                    }
                    if news {
                        cx.emit(Told::News);
                    }
                });
                if told.is_err() {
                    break;
                }
            }
        })
    }

    /// Has the computer stay awake while the core works. A core that cannot be heard cannot say that its work ended.
    fn keep_awake(&mut self, cx: &mut Context<Self>) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
        let work = match self.core.as_ref().filter(|_| self.state.status == LinkStatus::Ready && !Prefs::get(cx).sleep_while_working) {
            Some(core) => Work::of(self.sessions.working(), core.section(SectionName::HostShellJobs, None).as_ref(), now),
            None => Work::None,
        };
        self.awake.set(work, now, cx);
    }

    /// What the core tells goes to the person through the system, a session's newest in the place of its last, and marks the button of the window
    /// in the taskbar. The core words a test, which is of no session, in English.
    fn show(&self, mut shown: Shown, cx: &mut Context<Self>) {
        if shown.thread.is_empty() {
            shown.body = t(cx, &shown.body).to_string();
        }
        cx.show_system_notification(SystemNotification { tag: shown.thread.into(), title: shown.title.into(), body: shown.body.into(), actions: Vec::new() });
        if self.core.as_ref().is_some_and(|core| notifications::preferences(core).taskbar_flash) {
            // Whoever is told this is in the middle of something else.
            cx.defer(|cx| {
                if let Some((window, _)) = windows::front(cx) {
                    let _ = window.update(cx, |_, window, _| window.request_attention());
                }
            });
        }
    }

    /// The person looks at these sessions in a window now. The core is told those of all windows, and a notification of one has been seen.
    pub fn looks_at(&mut self, window: WindowId, sessions: Vec<String>, cx: &mut Context<Self>) {
        self.looks.insert(window, sessions);
        self.tell_screen(cx);
    }

    /// The window is closed.
    pub fn looks_no_more(&mut self, window: WindowId, cx: &mut Context<Self>) {
        self.looks.remove(&window);
        self.tell_screen(cx);
    }

    fn tell_screen(&self, cx: &mut Context<Self>) {
        let mut on_screen: Vec<String> = self.looks.values().flatten().cloned().collect();
        on_screen.sort_unstable();
        if self.core.as_ref().is_some_and(|core| core.look_at(&on_screen)) {
            for thread in &on_screen {
                cx.dismiss_system_notification(thread).detach();
            }
        }
    }
}

fn import_gate_of(cx: &App) -> Gate {
    let Some(folders) = import_gate::Folders::from_process() else { return Gate::Start };
    let data = match import_gate::coy_data_state(&folders) {
        Ok(data) => data,
        Err(error) => {
            log::warn!("import: reading {} failed: {error}", folders.coy_data.display());
            return Gate::Start;
        }
    };
    let mixdog = folders.mixdog_home.as_deref().is_some_and(import_gate::mixdog_present);
    let gate = import_gate::gate(&data, mixdog, Prefs::get(cx).mixdog_import_declined);
    log::info!("import: coy data {data:?}, mixdog {mixdog}, gate {gate:?}");
    gate
}
