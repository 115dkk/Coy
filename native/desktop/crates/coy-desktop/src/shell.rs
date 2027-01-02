//! The window (App.tsx, ActivityRail.tsx and the shell's CSS layers): the title bar, the 48px activity rail, the
//! Sessions panel (`shell/session_panel.rs`), and the main panel with its tab strip, the connection banner, the transcript and the composer dock.
//! What stands beside them, the views of the side panel and the work pane, is the workbench's (`workbench/mod.rs`). There can be several windows
//! (`windows.rs`), and what they share, the link to the core first of all, is the program's (`program.rs`).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use coy_i18n::Arg;
use coy_presentation::listing::{self, SessionIndex};
use coy_presentation::{Approval, ApprovalKind, Lane, mirror::Batch};
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, TitleBar, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::{ClientError, engine::Client};
use mixdog_protocol::{ThreadSummary, ToolApprovalDecision};

use crate::approval::{self, Act, PlateIcon};
use crate::attachments::{self, Prompt};
use crate::auto_mode;
use crate::automations::AutomationsView;
use crate::command_card::CommandCard;
use crate::command_rules;
use crate::composer::{Composer, ComposerEvent, RouteLabel, Running, Wait};
use crate::connection::{Begin, Core, DEVICE, LinkState, LinkStatus};
use crate::context_settings;
use crate::conversation_width;
use crate::drafts::{Drafts, Owner};
use crate::fonts::{self, CodeText};
use crate::import_talks::Imports;
use crate::import_view::ImportView;
use crate::last_window::{LastWindow, Stood};
use crate::memory;
use crate::model_picker::{Models, Names, PickerEvent, RoutePick};
use crate::network;
use crate::notices;
use crate::notifications;
use crate::outbox::Outbox;
use crate::own_browsers::{self, OwnBrowsers};
use crate::prefs::Prefs;
use crate::program::{Listing, Program, Told};
use crate::project::{self, Chosen, Folders, Place, Start};
use crate::provider_model::ProviderPage;
use crate::question::{self, LONGEST_ANSWER, QuestionCard};
use crate::retention;
use crate::run_strip::WorksFor;
use crate::settings::{Category, SettingsView};
use crate::strings::{I18n, t, t_with};
use crate::task_folder::{chip, rules::works_in};
use crate::theme::{self, AppTheme};
use crate::transcript::{TranscriptEvent, TranscriptView};
use crate::ultracode_settings;
use crate::widgets;
use crate::windows;
use crate::wizard::{WizardEvent, WizardView};
use crate::workbench::side::{BAND, band_button};
use crate::workbench::{self, DraggedFile, ForPrompt, Side, Workbench};
use crate::working_mark::WorkingMark;
use coy_presentation::models::LOCAL;
use coy_presentation::settings::words as settings_words;
use mixdog_app_server_client::{ProtocolClient, StoreChange};
use mixdog_protocol::SectionName;

mod always_allow;
mod asking;
mod automations;
mod begun;
mod core_news;
mod damaged;
mod dictation;
mod early_stop;
mod goals;
mod going_back;
mod import_talks;
mod kept;
mod rail;
mod runs;
mod sent_files;
mod session_panel;
mod side_chat;
mod task_folders;
mod ultracode_switch;
mod update_mark;
mod was_open;
mod ways_on;

pub use dictation::{dictate, dictate_into, name_of_field, take_spoken};
pub use import_talks::show_sessions;
pub use side_chat::{conversation_title, put_into_message, show_office, show_providers};
pub use task_folders::{
    delete_task_folder, folder_settings_changed, go_on_with, look_at_project, open_session, open_worked_session, session_in, title_of_folder, worker_of,
};

/// The sections of the core's configuration that a page of Settings shows.
const SHOWN_IN_SETTINGS: [&str; 6] =
    [auto_mode::SECTION, command_rules::SECTION, context_settings::SECTION, notifications::SECTION, retention::SECTION, ultracode_settings::SECTION];

struct Tab {
    /// The session, once the tab has one; a new task's tab has none until its first prompt starts it.
    thread_id: Option<String>,
    transcript: Option<Entity<TranscriptView>>,
    composer: Entity<Composer>,
    /// Where a new task works.
    place: Chosen,
    /// The route picked for a new task; without one it starts on the default route.
    route: Option<RoutePick>,
    /// Whether a new task starts with ultracode; without a press it does as the setting says.
    ultracode: Option<bool>,
    /// The first prompt of a new task, from when it is sent until the core has taken it.
    first: Option<First>,
    /// That prompt is a goal, which the task begins with in the place of a message.
    goal: Option<goals::FirstGoal>,
    /// The same for words that came back into the field, because the task has no folder yet. Sent once more as they are, they are the goal again.
    goal_again: Option<(String, goals::FirstGoal)>,
    /// The model has had this tab's thread as a lane: a lane that goes later (archived, deleted, lost) takes the tab.
    opened: bool,
    /// The run of ultracode that the session's agent works for.
    works_for: Option<WorksFor>,
    /// What is kept of the prompt that was not sent yet.
    kept: kept::KeptPrompt,
    /// The new task that the session was in this tab.
    begun: Option<begun::Begun>,
    /// The folder that was made for the task, before it was new again, is being taken away.
    clears: Option<begun::Clears>,
    /// The last prompt that was sent from here, until its turn is seen.
    on_its_way: Option<early_stop::OnItsWay>,
}

/// A first prompt on its way.
enum First {
    /// It waits until it is known where the task works.
    Waits(Prompt),
    /// The thread is being started, and nobody but this window has the prompt yet.
    Starts(Prompt),
    /// The core is told it.
    Goes,
}

/// What the main area shows: the sessions with their tabs, the automations, or Settings.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Sessions,
    Automations,
    Settings,
}

pub struct Shell {
    window: WindowId,
    program: Entity<Program>,
    /// The side panel and the work pane around the conversation.
    bench: Entity<Workbench>,
    /// Follows the sections of the core at hand.
    _sections: Option<Task<()>>,
    /// The program's.
    core: Option<Core>,
    state: LinkState,
    /// The import offer, shown before any core starts (ADR 0016); `None` once it is answered or not needed.
    gate: Option<Entity<ImportView>>,
    page: Page,
    settings: Option<Entity<SettingsView>>,
    automations: Entity<AutomationsView>,
    wizard: Option<Entity<WizardView>>,
    /// The wizard finished or was skipped in this run: a section read before the core's push does not reopen it.
    wizard_done: bool,
    sessions: SessionIndex,
    listing: Listing,
    /// The Sessions panel lists the archived ones.
    in_archive: bool,
    /// The session on whose line or tab a mouse button was pressed, until the pointer leaves it: a tooltip would lie over its menu.
    pressed: Option<String>,
    tabs: Vec<Tab>,
    active: usize,
    /// The tab that was clicked last: a second click counts for it alone, not for one that has moved under the pointer.
    clicked: Option<String>,
    /// Where the next new task works (the project chip): where the last one did, or what was picked since.
    place: Option<Place>,
    /// What the folders of the sessions and the new tasks have said of themselves.
    folders: Folders,
    /// The route a new task starts on (the Lead's home route).
    default_route: Option<RouteLabel>,
    /// What the composers' pickers list, and the read of it: at the start, when other providers are connected, and when a list
    /// is opened.
    models: Models,
    reading_models: Option<Task<()>>,
    /// The providers' names (the `providerSetup` section).
    provider_names: Names,
    connected: Vec<(String, usize)>,
    /// Routes picked for open sessions that the core has not answered yet.
    picked: HashMap<String, RoutePick>,
    switches: ultracode_switch::Switches,
    asked: ways_on::Asked,
    /// Approvals answered here and not yet resolved by the core.
    answering: HashSet<String>,
    /// The rules that would allow the commands that wait for an answer.
    offers: always_allow::Offers,
    /// The cards of the pending questions, by their requests: each keeps what was picked in it.
    questions: HashMap<String, Entity<QuestionCard>>,
    /// The cards of the commands that ask, by the question, and the questions whose answers are on their way.
    commands: HashMap<String, Entity<CommandCard>>,
    replying: HashSet<String>,
    /// Sessions whose turn was told to stop and has not ended yet.
    stopping: HashSet<String>,
    /// Sessions that the person has deleted or put away here.
    parted: HashSet<String>,
    /// The runs of ultracode that were told to stop and have not ended yet.
    stopping_runs: HashSet<String>,
    outbox: Outbox,
    going_back: going_back::GoingBack,
    repairs: damaged::Repairs,
    /// The last failure of a request this window made, shown under the banner until the next one succeeds.
    notice: Option<SharedString>,
    /// What the core has told and the person has closed, by its key.
    closed_news: HashSet<String>,
    mode: coy_theme::Mode,
    /// The window is the one the person works in.
    in_front: bool,
    update: update_mark::UpdateMark,
    /// The sessions of the tabs that the last window had, with their titles, until each was opened.
    came_back: HashMap<String, String>,
    /// The person has asked for this session from outside, and it is shown once it is known which there are.
    wanted: Option<String>,
    /// Where the window stands.
    stood: Option<Stood>,
    _tasks: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(last: LastWindow, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mode = theme::mode_for(crate::prefs::Prefs::get(cx).appearance, window.appearance());
        theme::apply(mode, cx);
        let appearance = cx.observe_window_appearance(window, |this, window, cx| {
            let mode = theme::mode_for(crate::prefs::Prefs::get(cx).appearance, window.appearance());
            if mode != this.mode {
                this.mode = mode;
                theme::apply(mode, cx);
            }
        });
        let front = cx.observe_window_activation(window, |this, window, cx| {
            this.in_front = window.is_window_active();
            if this.in_front {
                windows::is_in_front(this.window, cx);
                // The person may come back from a program that has just put hooks into the folder.
                if let Some(tab) = this.tabs.get(this.active) {
                    tab.composer.read(cx).folder_card().clone().update(cx, |card, cx| card.read(cx));
                }
            }
            this.bench.update(cx, |bench, cx| bench.set_window_front(this.in_front, cx));
            this.look_at_task_folders(window, cx);
            cx.notify();
        });
        windows::opened(window, cx.weak_entity(), cx);
        let program = Program::of(cx);
        // What was begun last goes on where it was to work.
        let place = project::started_in().or_else(|| cx.default_global::<Drafts>().last_place());
        let bench = cx.new(|cx| Workbench::new(window, cx));
        let mut subscriptions = Self::follow_bench(&bench, window, cx);
        let (update, follows) = update_mark::UpdateMark::new(cx);
        subscriptions.extend(follows);
        let (automations, follows) = Self::follow_automations(window, cx);
        subscriptions.extend(follows);
        // What stands over the message field goes by both, and a line over the conversation by an import that has ended.
        let (own, agents) = (OwnBrowsers::shared(cx), workbench::page::agents::Agents::shared(cx));
        let imports = Imports::shared(cx);
        subscriptions.extend([
            appearance,
            front,
            cx.subscribe_in(&program, window, |shell, _, told: &Told, window, cx| shell.hear(told, window, cx)),
            cx.observe(&own, |_, _, cx| cx.notify()),
            cx.observe(&agents, |_, _, cx| cx.notify()),
            cx.observe(&imports, |_, _, cx| cx.notify()),
            cx.observe_self(Self::tell_screen),
            cx.observe_window_bounds(window, |shell, window, _| shell.stood = Some(window.inner_window_bounds().into())),
            cx.on_release(Self::go),
            // With the person's session on this computer the program ends at once.
            cx.on_app_quit(|shell, cx| {
                shell.keep_prompts(cx);
                std::future::ready(())
            }),
        ]);
        let (state, gate) = (program.read(cx).state().clone(), program.read(cx).import().cloned());
        let mut shell = Shell {
            window: window.window_handle().window_id(),
            program,
            bench,
            _sections: None,
            core: None,
            state,
            gate,
            page: Page::Sessions,
            settings: None,
            automations,
            wizard: None,
            wizard_done: false,
            sessions: SessionIndex::default(),
            listing: Listing::Reading,
            in_archive: false,
            pressed: None,
            tabs: Vec::new(),
            active: 0,
            clicked: None,
            place,
            folders: Folders::default(),
            default_route: None,
            models: Models::default(),
            reading_models: None,
            provider_names: Names::default(),
            connected: Vec::new(),
            picked: HashMap::new(),
            switches: Default::default(),
            asked: Default::default(),
            answering: HashSet::new(),
            offers: Default::default(),
            questions: HashMap::new(),
            commands: HashMap::new(),
            replying: HashSet::new(),
            stopping: HashSet::new(),
            parted: HashSet::new(),
            stopping_runs: HashSet::new(),
            outbox: Outbox::default(),
            going_back: Default::default(),
            repairs: Default::default(),
            notice: None,
            closed_news: HashSet::new(),
            mode,
            in_front: window.is_window_active(),
            update,
            came_back: HashMap::new(),
            wanted: None,
            stood: last.stood,
            _tasks: Vec::new(),
            _subscriptions: subscriptions,
        };
        shell.open_as_it_was(last, window, cx);
        // A window that is opened later finds the core there.
        shell.has_core(window, cx);
        shell.sync_composers(cx);
        shell
    }

    /// The program has given up its link, with its client and its model. The tabs keep their sessions and open them again once the new link attaches.
    fn lose_core(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._sections = None;
        self.core = None;
        self.bench.update(cx, |bench, cx| bench.set_core(None, window, cx));
        self.automations.update(cx, |view, cx| view.set_core(None, cx));
        for tab in &mut self.tabs {
            tab.transcript = None;
            tab.opened = false;
            match tab.first.take() {
                Some(First::Waits(prompt)) => tab.composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx)),
                // Its start ends with the link, and gives it back.
                starts @ Some(First::Starts(_)) => tab.first = starts,
                _ => {}
            }
        }
        self.answering.clear();
        self.offers.forget();
        self.going_back.forget();
        self.repairs.forget();
        self.switches.forget();
        self.asked.forget();
        self.notice = None;
        self.wizard = None;
        if let Some(settings) = &self.settings {
            settings.update(cx, |settings, cx| settings.set_core(None, window, cx));
        }
        self.sync_composers(cx);
        self.sync_runs(cx);
    }

    /// `account/updated` and the onboarding status reach the client's section store, not its notifications: the
    /// Settings page and the wizard follow the store.
    fn follow_sections(core: &Core, window: &Window, cx: &mut Context<Self>) -> Task<()> {
        let mut changes = core.client.store().subscribe();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let change = match changes.recv().await {
                    Ok(change) => Some(change),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => None,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                };
                let accounts = match &change {
                    Some(StoreChange::Section { section, .. }) => matches!(section, SectionName::ProviderSetup | SectionName::ProviderAccounts),
                    Some(StoreChange::Thread { .. }) => false,
                    None => true,
                };
                let onboarding = match &change {
                    Some(StoreChange::Section { section: SectionName::Config, key }) => key.as_deref() == Some("onboarding"),
                    Some(_) => false,
                    None => true,
                };
                // What a page of Settings shows of the configuration.
                let config = match &change {
                    Some(StoreChange::Section { section: SectionName::Config, key }) => key.as_deref().is_some_and(|key| SHOWN_IN_SETTINGS.contains(&key)),
                    Some(_) => false,
                    None => true,
                };
                let sizes =
                    matches!(&change, Some(StoreChange::Section { section: SectionName::Config, key }) if key.as_deref() == Some(context_settings::SECTION));
                // The model of new tasks is stored with the main models, or as the lead's own.
                let models = match &change {
                    Some(StoreChange::Section { section: SectionName::Config, key }) => key.as_deref() == Some("agent"),
                    Some(StoreChange::Section { section, .. }) => *section == SectionName::Agents,
                    Some(_) => false,
                    None => true,
                };
                if !accounts && !onboarding && !config && !models {
                    continue;
                }
                let updated = this.update_in(cx, |shell, window, cx| {
                    if accounts {
                        shell.sections_changed(cx);
                    }
                    if sizes {
                        // Every model may have another default size now.
                        shell.read_models(cx);
                    }
                    if models {
                        // The model of new tasks or its effort may be another one now, chosen here or on a phone.
                        shell.read_default_route(cx);
                    }
                    if onboarding {
                        shell.check_onboarding(window, cx);
                    }
                    if config {
                        if let Some(settings) = &shell.settings {
                            settings.update(cx, |settings, cx| settings.config_changed(window, cx));
                        }
                        // A new task's composer shows whether it starts with ultracode.
                        shell.sync_composers(cx);
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
    }

    fn sections_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(settings) = &self.settings {
            settings.update(cx, |settings, cx| settings.sections_changed(cx));
        }
        if let Some(wizard) = &self.wizard {
            wizard.update(cx, |wizard, cx| wizard.sections_changed(cx));
        }
        if self.read_providers(cx) {
            self.read_models(cx);
        }
        self.sync_composers(cx);
    }

    /// Answers whether other providers are connected than before.
    fn read_providers(&mut self, cx: &App) -> bool {
        let setup = self.core.as_ref().and_then(|core| core.section(SectionName::ProviderSetup, None));
        let Some(page) = setup.as_ref().and_then(ProviderPage::from_setup) else { return false };
        let mut names = page.names();
        names.insert(LOCAL.into(), t(cx, settings_words::LOCAL_MODELS).into());
        self.provider_names = Names::new(names);
        let connected = page.connected();
        std::mem::replace(&mut self.connected, connected.clone()) != connected
    }

    /// The first-run wizard opens when the core says onboarding is not complete (`config` section, key `onboarding`).
    fn check_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        // One window is enough to begin with.
        let elsewhere = windows::all(cx).into_iter().filter(|(window, _)| window.window_id() != self.window).any(|(_, shell)| shell.read(cx).wizard.is_some());
        if self.wizard.is_some() || self.wizard_done || elsewhere {
            return;
        }
        let incomplete =
            core.section(SectionName::Config, Some("onboarding")).is_some_and(|status| status.get("completed") == Some(&serde_json::Value::Bool(false)));
        if !incomplete {
            return;
        }
        let wizard = cx.new(|cx| WizardView::new(core, window, cx));
        let done = cx.subscribe_in(&wizard, window, |this, _, event: &WizardEvent, _, cx| match event {
            WizardEvent::Done => {
                this.wizard = None;
                this.wizard_done = true;
                this.read_default_route(cx);
                cx.notify();
            }
        });
        self._subscriptions.push(done);
        self.wizard = Some(wizard);
        cx.notify();
    }

    fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if page == Page::Settings && self.settings.is_none() {
            let core = self.core.clone();
            let settings = cx.new(|cx| SettingsView::new(core, cx));
            cx.subscribe(&settings, |this, _, event: &PickerEvent, cx| {
                if matches!(event, PickerEvent::Opened) {
                    this.read_models(cx);
                }
            })
            .detach();
            let (models, names) = (self.models.clone(), self.provider_names.clone());
            settings.update(cx, |settings, cx| settings.set_models(models, names, cx));
            self.settings = Some(settings);
        }
        if let Some(settings) = self.settings.as_ref().filter(|_| self.page != page) {
            if page == Page::Settings {
                // The list of the hooks begins with the project that the person comes from.
                let tab = self.tabs.get(self.active);
                let place = tab.and_then(|tab| match &tab.thread_id {
                    Some(thread) => self.sessions.get(thread).map(Place::of),
                    None => tab.place.place.clone(),
                });
                let projects = Rc::new(project::all(self.sessions.listed(), &self.folders).collect());
                let project = place.as_ref().and_then(Place::folder).map(str::to_owned);
                settings.update(cx, |settings, cx| settings.set_work(project, projects, cx));
            }
            settings.update(cx, |settings, cx| if page == Page::Settings { settings.entered(cx) } else { settings.left(cx) });
        }
        if page != Page::Automations {
            self.automations.update(cx, |view, _| view.left());
        }
        if let Some(tab) = self.tabs.get(self.active).filter(|_| page == Page::Sessions && self.page != page) {
            tab.composer.update(cx, |composer, cx| composer.look_at_start(cx));
        }
        self.page = page;
        cx.notify();
    }

    /// Shows the open conversation, whose composer gets the keys back from Settings or the automations.
    pub(crate) fn show_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let composer = self.tabs.get(self.active).filter(|_| self.page != Page::Sessions).map(|tab| tab.composer.clone());
        self.show_page(Page::Sessions, cx);
        if let Some(composer) = composer {
            composer.update(cx, |composer, cx| composer.focus(window, cx));
        }
    }

    /// What the program says, which has the link.
    fn hear(&mut self, told: &Told, window: &mut Window, cx: &mut Context<Self>) {
        match told {
            Told::Status => {
                self.state = self.program.read(cx).state().clone();
                self.sync_composers(cx);
                self.sync_runs(cx);
            }
            Told::Attached => self.has_core(window, cx),
            Told::Detached => self.lose_core(window, cx),
            Told::Imported => self.gate = None,
            Told::App(notification)
                if ["reach/", "storage/", command_rules::GRANTS_CHANGED, memory::CHANGED].iter().any(|page| notification.method.starts_with(page)) =>
            {
                if let Some(settings) = &self.settings {
                    settings.update(cx, |settings, cx| settings.told(notification, window, cx));
                }
            }
            Told::App(notification) if notification.method == coy_presentation::hooks::CHANGED => {
                self.look_at_hooks(cx);
                if let Some(settings) = &self.settings {
                    settings.update(cx, |settings, cx| settings.told(notification, window, cx));
                }
            }
            Told::App(notification) => {
                if notification.method == "thread/deleted"
                    && let Some(thread) = notification.params.as_ref().and_then(|params| params["threadId"].as_str())
                {
                    self.forget_prompt(thread, cx);
                }
                let folders = self.folders_of_tabs();
                if self.sessions.apply(notification) {
                    if self.folders_of_tabs() != folders {
                        self.sync_composers(cx);
                    }
                    cx.notify();
                }
            }
            Told::Relist => {
                if let Some(settings) = &self.settings {
                    settings.update(cx, |settings, cx| settings.reread(window, cx));
                }
                self.look_at_hooks(cx);
                self.list_all_runs();
                self.list_files();
                self.automations.update(cx, |view, cx| view.reread(cx));
            }
            Told::Listed(listed) => self.listed(listed.clone(), window, cx),
            Told::Changed(batch) => self.apply_batch(batch, window, cx),
            Told::News => self.follow_core_news(),
        }
        // What has changed in the model is looked at piece by piece.
        if !matches!(told, Told::Changed(_)) {
            cx.notify();
        }
    }

    /// Has the cards over the message fields ask the core again how it stands with the hooks of their folders.
    fn look_at_hooks(&self, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            tab.composer.read(cx).folder_card().clone().update(cx, |card, cx| card.read(cx));
        }
    }

    /// Takes over the program's core, if there is one.
    fn has_core(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.program.read(cx).core().cloned() else { return };
        self.core = Some(core.clone());
        self.bench.update(cx, |bench, cx| bench.set_core(Some(core.clone()), window, cx));
        self.automations.update(cx, |view, cx| view.set_core(Some(core.clone()), cx));
        self._sections = Some(Self::follow_sections(&core, window, cx));
        if let Some(settings) = &self.settings {
            let core = core.clone();
            settings.update(cx, |settings, cx| settings.set_core(Some(core), window, cx));
        }
        self.check_onboarding(window, cx);
        // Beside another window the sessions are known already, and are read once more for this one.
        if self.program.read(cx).listing() != Listing::Reading {
            self.relist(cx);
        }
        self.list_files();
        self.read_providers(cx);
        self.read_default_route(cx);
        // The composer shows what the model in use offers.
        self.read_models(cx);
        // Tabs that kept a session across Retry get their transcript back and open their threads again.
        for tab in &mut self.tabs {
            if let Some(thread) = tab.thread_id.clone().filter(|_| tab.transcript.is_none()) {
                tab.transcript = Some(Self::make_transcript(thread, &core, window, cx));
            }
        }
        for thread in self.tabs.iter().filter_map(|tab| tab.thread_id.clone()).collect::<Vec<_>>() {
            self.open_thread(thread, window, cx);
        }
    }

    /// The person has asked for a session from outside, as by its notification. If it is not known yet which there are, it is shown as soon as that is.
    pub fn come_to(&mut self, thread: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.sessions.get(&thread).is_some() {
            self.show_session(thread, window, cx);
            self.show_conversation(window, cx);
        } else if self.listing == Listing::Reading {
            self.wanted = Some(thread);
        }
    }

    /// The person wants a new task from outside.
    pub fn begin_a_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_task(window, cx);
        self.show_conversation(window, cx);
    }

    /// A new task before the person. The one that is on the screen is taken if it is new and nothing is written in it.
    fn bring_a_new_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_untouched = self.tabs.get(self.active).is_some_and(|tab| tab.thread_id.is_none() && tab.composer.read(cx).is_empty(cx));
        if !is_untouched {
            self.new_task(window, cx);
        }
        self.show_conversation(window, cx);
    }

    /// A new task that runs on `route`.
    pub fn begin_a_task_on(&mut self, route: RoutePick, window: &mut Window, cx: &mut Context<Self>) {
        self.bring_a_new_task(window, cx);
        self.pick_route(self.active, route, cx);
        // The model may be newer than the list that is known here.
        self.read_models(cx);
    }

    /// A new task that works in `place`.
    pub fn begin_a_task_in(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.bring_a_new_task(window, cx);
        if let Some(composer) = self.tabs.get(self.active).map(|tab| tab.composer.clone()) {
            self.set_place(&composer, place, window, cx);
        }
    }

    /// Whether a tab has this session.
    pub fn has_session(&self, thread: &str) -> bool {
        self.tabs.iter().any(|tab| tab.thread_id.as_deref() == Some(thread))
    }

    /// An open conversation need not be in the foreground for setup.
    pub(crate) fn shown_thread(&self, cx: &App) -> Option<&String> {
        let shown = self.page == Page::Sessions && self.gate.is_none() && self.wizard.is_none() && self.bench.read(cx).shows_conversation();
        self.tabs.get(self.active).filter(|_| shown)?.thread_id.as_ref()
    }

    fn on_screen(&self, cx: &App) -> Option<&String> {
        self.shown_thread(cx).filter(|_| self.in_front)
    }

    pub(crate) fn open_for_setup(&mut self, command: crate::commands::Command, window: &mut Window, cx: &mut Context<Self>) -> bool {
        use crate::commands::Command;
        match command {
            Command::Settings => self.show_page(Page::Settings, cx),
            // The list leaves out a page with nothing on it.
            Command::Page(category) if !category.is_there(cx) => return false,
            Command::Page(category) => self.show_settings(category, cx),
            Command::Automations => self.show_automations(None, window, cx),
            // Over another question it would only be in the way.
            Command::ImportTalks if window.has_active_dialog(cx) => return false,
            Command::ImportTalks => crate::import_talks::open(window, cx),
            Command::Model | Command::Context => {
                let Some(thread) = self.active_thread() else { return false };
                if command == Command::Context && self.core.as_ref().and_then(|core| core.model.context(thread)).is_none() {
                    return false;
                }
                if command == Command::Model && (self.blocked_reason(cx).is_some() || self.undoing(thread, cx).is_some()) {
                    return false;
                }
                self.tabs[self.active].composer.update(cx, |composer, cx| composer.give(command, false, window, cx));
            }
            _ => return false,
        }
        true
    }

    /// Tells the program which session that is, and it the core.
    fn tell_screen(&mut self, cx: &mut Context<Self>) {
        let on_screen: Vec<String> = self.on_screen(cx).cloned().into_iter().collect();
        let window = self.window;
        self.program.update(cx, |program, cx| program.looks_at(window, on_screen, cx));
    }

    fn apply_batch(&mut self, batch: &Batch, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        for tab in &self.tabs {
            let (Some(thread), Some(transcript)) = (&tab.thread_id, &tab.transcript) else { continue };
            if let Some(delta) = batch.delta(thread) {
                transcript.update(cx, |view, cx| view.apply(&core.model, &delta, cx));
            }
        }
        if batch.lanes || batch.everything {
            self.follow_lanes(&core, window, cx);
            for tab in &self.tabs {
                for offer in tab.thread_id.as_ref().map(|thread| core.model.take_handed_back(thread)).unwrap_or_default() {
                    // Every snapshot repeats it, also to the next run of the app, which does not know what this one sent or asked for.
                    if offer.device == DEVICE {
                        if Prefs::get(cx).prompts_back.contains(&offer.id) {
                            continue;
                        }
                        Prefs::update(cx, |prefs| prefs.note_prompt_back(offer.id.clone()));
                    }
                    if let Some(prompt) = self.outbox.offered(&offer) {
                        tab.composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx));
                    }
                }
            }
            self.take_all_undone(&core, window, cx);
        }
        if batch.approvals {
            let approvals = core.model.approvals();
            let pending: HashSet<String> = approvals.iter().map(request_key).collect();
            self.answering.retain(|id| pending.contains(id));
            self.questions.retain(|id, _| pending.contains(id));
            self.offers.keep(&pending);
            for approval in approvals {
                self.look_for_rules(&approval, cx);
                self.ask(approval, window, cx);
            }
            self.follow_commands(&core, window, cx);
        }
        self.stop_what_has_begun(&core, window, cx);
        if batch.lanes || batch.approvals {
            self.sync_composers(cx);
            cx.notify();
        }
        // Their steps come several times a second, and nothing else of the window goes by them.
        let structure = batch.everything || batch.threads.values().any(|delta| delta.structure);
        if batch.runs || structure {
            self.sync_runs(cx);
        }
        // The end of a turn may come before or after the word that nothing goes on any more.
        if structure {
            self.sync_ways(cx);
        }
    }

    /// Has the program read the sessions once more. Every window hears of it.
    fn relist(&mut self, cx: &mut Context<Self>) {
        if self.listing == Listing::Failed {
            self.listing = Listing::Reading;
        }
        self.program.update(cx, Program::list);
    }

    fn listed(&mut self, listed: Result<Rc<Vec<ThreadSummary>>, Rc<ClientError>>, window: &mut Window, cx: &mut Context<Self>) {
        match listed {
            Ok(threads) => {
                self.sessions.replace(threads.to_vec());
                self.listing = Listing::Read;
                self.check_folders(window, cx);
                if let Some(thread) = self.wanted.take() {
                    self.come_to(thread, window, cx);
                }
            }
            Err(error) if self.listing == Listing::Reading => {
                self.listing = Listing::Failed;
                self.stop_waiting(&error, window, cx);
            }
            Err(_) => {}
        }
    }

    /// Without the sessions nothing says where a new task works: the first prompts that wait for it go back to their fields.
    fn stop_waiting(&mut self, error: &ClientError, window: &mut Window, cx: &mut Context<Self>) {
        let mut waited = false;
        for tab in self.tabs.iter_mut().filter(|tab| tab.place.place.is_none()) {
            if let Some(First::Waits(prompt)) = tab.first.take_if(|first| matches!(first, First::Waits(_))) {
                waited = true;
                tab.composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx));
            }
        }
        if waited {
            self.notice = Some(SharedString::from(crate::account::error_text(error)));
            cx.notify();
        }
        log::warn!("thread/list: {error}");
    }

    /// Looks whether the folders are still there that the sessions and the new tasks work in.
    fn check_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let new = self.tabs.iter().filter(|tab| tab.thread_id.is_none()).filter_map(|tab| tab.place.place.as_ref()).chain(&self.place);
        let folders = new.filter_map(Place::folder).chain(project::folders(self.sessions.listed())).map(str::to_owned).collect();
        self.ask_folders(folders, window, cx);
        self.look_at_task_folders(window, cx);
    }

    /// Asks folders whether they are there, and goes on with each answer, and once more when those that have not answered are not
    /// waited for any longer.
    fn ask_folders(&mut self, folders: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let asked = self.folders.ask(folders, Instant::now());
        if !asked.is_empty() {
            let mut answers = project::look(asked);
            cx.spawn_in(window, async move |this, cx| {
                while let Some(answer) = answers.recv().await {
                    let more = std::iter::from_fn(|| answers.try_recv().ok());
                    let answers: Vec<_> = std::iter::once(answer).chain(more).collect();
                    let updated = this.update_in(cx, |shell, window, cx| {
                        for (folder, there) in answers {
                            shell.folders.answer(&folder, there);
                        }
                        shell.settle_places(window, cx);
                    });
                    if updated.is_err() {
                        break;
                    }
                }
            })
            .detach();
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(project::PATIENCE).await;
                let _ = this.update_in(cx, |shell, window, cx| shell.settle_places(window, cx));
            })
            .detach();
        }
        self.settle_places(window, cx);
    }

    /// Goes on with what is known of the folders: where the next task works, unless the person has said it, where the new tasks do
    /// that go by it, and the first prompts that wait for it. One that was sent for a folder that is gone goes back to its field:
    /// the person has not seen where it would go instead.
    fn settle_places(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.place.as_ref().and_then(Place::folder).is_some_and(|folder| self.folders.gone(folder)) {
            self.place = None;
        }
        if self.place.is_none() && self.listing == Listing::Read {
            self.place = project::last_used(self.sessions.listed(), &self.folders, now);
        }
        let mut ready = Vec::new();
        for (index, tab) in self.tabs.iter_mut().enumerate().filter(|(_, tab)| tab.thread_id.is_none()) {
            if let Start::Gone(folder) = tab.place.start(&self.folders, now)
                && let Some(First::Waits(prompt)) = tab.first.take_if(|first| matches!(first, First::Waits(_)))
            {
                let name = project::name(&folder);
                self.notice = Some(t_with(
                    cx,
                    "The folder “{{name}}” is gone, so the task was not started. Choose where it works, then send the message again.",
                    &[("name", Arg::Str(&name))],
                ));
                tab.composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx));
            }
            tab.place.follow(self.place.as_ref(), &self.folders);
            if matches!(tab.first, Some(First::Waits(_))) && tab.place.start(&self.folders, now) == Start::Go {
                ready.push(index);
            }
        }
        for index in ready {
            self.start_task(index, window, cx);
        }
        self.bring_new_prompts(window, cx);
        self.sync_composers(cx);
        cx.notify();
    }

    /// Why nothing can be asked of the core now.
    pub fn blocked_reason(&self, cx: &App) -> Option<SharedString> {
        match &self.state.status {
            LinkStatus::Ready => None,
            LinkStatus::Connecting => Some(t(cx, "Connecting…")),
            LinkStatus::Reconnecting { .. } => Some(t(cx, "Reconnecting…")),
            LinkStatus::Closed { .. } | LinkStatus::Exited { .. } | LinkStatus::OtherVersion { .. } | LinkStatus::Replacing { .. } => {
                Some(t(cx, "Not connected"))
            }
        }
    }

    /// Makes the card of a request that asks questions, unless it has one.
    fn ask(&mut self, approval: Approval, window: &mut Window, cx: &mut Context<Self>) {
        let ApprovalKind::Question(questions) = &approval.kind else { return };
        let key = request_key(&approval);
        if questions.is_empty() || self.questions.contains_key(&key) {
            return;
        }
        let card = cx.new(|cx| QuestionCard::new(questions.clone(), window, cx));
        cx.subscribe_in(&card, window, move |this, _, decision: &ToolApprovalDecision, window, cx| {
            this.answer(&approval, decision.clone(), None, window, cx);
        })
        .detach();
        self.questions.insert(key, card);
    }

    /// The question that the session waits for, with its card, when this window can answer it.
    fn open_question(&self, thread: &str) -> Option<(Approval, &Entity<QuestionCard>)> {
        let approvals = self.core.as_ref()?.model.approvals();
        let approval = approvals.into_iter().find(|approval| approval.thread_id() == thread && self.may_answer(approval))?;
        let card = self.questions.get(&request_key(&approval))?;
        Some((approval, card))
    }

    fn may_answer(&self, approval: &Approval) -> bool {
        approval.can_answer && !self.answering.contains(&request_key(approval)) && self.state.status == LinkStatus::Ready
    }

    /// Hands every composer what it shows: whether it may send, its place and its route; and the cards, whether they take an
    /// answer.
    fn sync_composers(&mut self, cx: &mut Context<Self>) {
        let blocked = self.blocked_reason(cx);
        let model = self.core.as_ref().map(|core| core.model.clone());
        self.repairs.settle(|thread| model.as_ref().is_some_and(|model| model.damage(thread).is_some()));
        let lanes = model.as_ref().map(|model| model.lanes()).unwrap_or_default();
        if let Some(settings) = &self.settings {
            let (models, names) = (self.models.clone(), self.provider_names.clone());
            settings.update(cx, |settings, cx| settings.set_models(models, names, cx));
        }
        cx.set_global(notices::Called { providers: self.provider_names.clone(), models: self.models.known.clone() });
        self.stopping.retain(|thread| model.as_ref().is_some_and(|model| model.activity(thread).is_some()));
        for approval in model.as_ref().map(|model| model.approvals()).unwrap_or_default() {
            if let Some(card) = self.questions.get(&request_key(&approval)) {
                let open = self.may_answer(&approval);
                card.update(cx, |card, cx| card.set_open(open, cx));
            }
        }
        self.sync_commands(cx);
        self.offer_automations(cx);
        self.sync_goals(cx);
        // Only a new task's composer offers them.
        let drafts = self.tabs.iter().any(|tab| tab.thread_id.is_none());
        let recent = Rc::new(if drafts { project::recent(self.sessions.listed(), &self.folders) } else { Vec::new() });
        for tab in &self.tabs {
            let queued = tab.thread_id.as_ref().zip(model.as_ref()).map(|(thread, model)| model.queued(thread)).unwrap_or_default();
            let context = tab.thread_id.as_ref().zip(model.as_ref()).and_then(|(thread, model)| model.context(thread));
            let cache = tab.thread_id.as_ref().zip(model.as_ref()).and_then(|(thread, model)| model.cache(thread));
            let chosen = tab.thread_id.as_ref().zip(model.as_ref()).and_then(|(thread, model)| model.chosen_window(thread));
            let running = tab.thread_id.as_ref().and_then(|thread| {
                let lane = lanes.iter().find(|lane| lane.thread_id == *thread);
                Some(Running { activity: model.as_ref()?.activity(thread)?, waits_for: lane.and_then(Wait::of), stopping: self.stopping.contains(thread) })
            });
            let (place, route) = match &tab.thread_id {
                Some(thread) => {
                    let route = model.as_ref().and_then(|model| model.route(thread)).map(|route| RouteLabel {
                        provider: route.provider,
                        model: route.model.unwrap_or_default(),
                        effort: route.effort,
                        parameters: Some(route.parameters),
                    });
                    (
                        self.sessions.get(thread).map(|session| self.place_of(session, cx)),
                        self.picked.get(thread).map(RoutePick::label).or(route).filter(|r| !r.model.is_empty()),
                    )
                }
                None => (tab.place.place.clone(), tab.route.as_ref().map(RoutePick::label).or_else(|| self.default_route.clone())),
            };
            let (default, models, names) = (self.default_route.clone(), self.models.clone(), self.provider_names.clone());
            let (draft, starting) = (tab.thread_id.is_none(), tab.first.is_some());
            let stops = tab.on_its_way.as_ref().is_some_and(early_stop::OnItsWay::stops);
            let thread = tab.thread_id.as_deref();
            let blocked = blocked.clone().or_else(|| self.undoing(thread?, cx)).or_else(|| self.damaged(thread?, cx));
            let locked = thread.and_then(|thread| self.locked(thread, cx));
            let ultracode = self.ultracode_of(tab);
            // The project that a session names. The folder that another client's session works in is not taken for one.
            let project = match &tab.thread_id {
                Some(thread) => self.sessions.get(thread).and_then(works_in),
                None => place.as_ref().and_then(Place::folder).map(str::to_owned),
            };
            let own = thread.and_then(|thread| Some((thread.to_owned(), self.own_folder(thread)?)));
            // In a turn the core has a row of its own for it from the beginning. Without the core nobody knows how it stands.
            let in_turn = || lanes.iter().any(|lane| Some(lane.thread_id.as_str()) == thread && lane.working);
            let compacts = blocked.is_none() && running.as_ref().is_some_and(|running| running.activity.compacts()) && !in_turn();
            tab.composer.update(cx, |composer, cx| {
                composer.set_own_folder(own, cx);
                composer.set_work(self.core.as_ref(), tab.thread_id.as_ref(), project.as_deref(), cx);
                composer.set_blocked(blocked, cx);
                composer.set_draft(draft, cx);
                composer.set_place(place, recent.clone(), cx);
                composer.picker().update(cx, |picker, cx| {
                    picker.set_routes(route, default, cx);
                    picker.set_models(models, names, cx);
                });
                composer.set_running(running, cx);
                composer.set_starting(starting, stops, cx);
                composer.set_queued(queued, cx);
                composer.set_context(context, chosen, cache, cx);
                composer.set_ultracode(ultracode, cx);
            });
            if let Some(transcript) = &tab.transcript {
                let program = tab.composer.read(cx).picker().read(cx).daybreak_to_offer();
                transcript.update(cx, |transcript, cx| {
                    transcript.set_daybreak(program, cx);
                    transcript.set_locked(locked, cx);
                    transcript.set_compacting(compacts, cx);
                });
            }
        }
        self.sync_ways(cx);
    }

    fn make_tab(&mut self, thread_id: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Tab {
        let composer = cx.new(|cx| Composer::new(thread_id.is_none(), window, cx));
        let subscription = cx.subscribe_in(&composer, window, |this, composer, event: &ComposerEvent, window, cx| match event {
            ComposerEvent::Send(prompt) => {
                if let Some(index) = this.tabs.iter().position(|tab| &tab.composer == composer) {
                    let again = this.tabs[index].goal_again.take().filter(|(words, _)| words.trim() == prompt.text.trim());
                    this.tabs[index].goal = again.map(|(_, minutes)| minutes);
                    this.send(index, prompt.clone(), window, cx);
                    this.keep_prompt(composer, cx);
                }
            }
            ComposerEvent::Edited => {
                this.update.typed = Some(Instant::now());
                this.keep_prompt_soon(composer, cx);
            }
            ComposerEvent::Stop => this.stop_in(composer, window, cx),
            ComposerEvent::Unqueue(id) => {
                if let Some(thread) = this.tabs.iter().find(|tab| &tab.composer == composer).and_then(|tab| tab.thread_id.clone()) {
                    this.unqueue(thread, id.clone(), composer.clone(), window, cx);
                }
            }
            ComposerEvent::PickFolder => this.pick_folder(composer.clone(), window, cx),
            ComposerEvent::Place(place) => this.set_place(composer, place.clone(), window, cx),
            ComposerEvent::Ultracode => this.switch_ultracode(composer, cx),
            ComposerEvent::SideChat(question) => this.ask_beside(composer, question.clone(), window, cx),
            ComposerEvent::NewTask => this.new_task(window, cx),
            ComposerEvent::Archived => {
                this.in_archive = true;
                cx.notify();
            }
            ComposerEvent::Automations => this.show_automations(None, window, cx),
            ComposerEvent::ImportTalks => crate::import_talks::open(window, cx),
            ComposerEvent::Settings(None) => this.show_page(Page::Settings, cx),
            ComposerEvent::Settings(Some(category)) => this.show_settings(*category, cx),
            ComposerEvent::Hooks => this.show_hooks(window, cx),
            ComposerEvent::Instructions { per_model } => {
                this.show_page(Page::Settings, cx);
                if let Some(settings) = &this.settings {
                    settings.update(cx, |settings, cx| settings.show_instructions(*per_model, window, cx));
                }
            }
            ComposerEvent::Size(tokens) => {
                let picker = composer.read(cx).picker().clone();
                let thread = this.tabs.iter().find(|tab| &tab.composer == composer).and_then(|tab| tab.thread_id.clone());
                if let (Some(thread), Some(route)) = (thread, picker.read(cx).route_in_use()) {
                    let tokens = *tokens;
                    this.change_session(|client| Core::set_context_size(client, thread, route.value(), tokens), cx);
                }
            }
            ComposerEvent::Compact => {
                if let Some(thread) = this.tabs.iter().find(|tab| &tab.composer == composer).and_then(|tab| tab.thread_id.clone()) {
                    this.compact(thread, cx);
                }
            }
            ComposerEvent::Clear => {
                if let Some(thread) = this.tabs.iter().find(|tab| &tab.composer == composer).and_then(|tab| tab.thread_id.clone()) {
                    this.clear_context(thread, cx);
                }
            }
        });
        self._subscriptions.push(subscription);
        let owner = composer.downgrade();
        let picker = composer.read(cx).picker().clone();
        self._subscriptions.push(cx.subscribe(&picker, move |this, _, event: &PickerEvent, cx| match event {
            PickerEvent::Opened => this.read_models(cx),
            PickerEvent::Picked(route) => {
                if let Some(index) = this.tabs.iter().position(|tab| tab.composer.downgrade() == owner) {
                    this.pick_route(index, route.clone(), cx);
                }
            }
            PickerEvent::Default(route) => this.make_default(route.clone(), cx),
            PickerEvent::Providers => this.show_settings(Category::Providers, cx),
            // A conversation always has a model.
            PickerEvent::Unset => {}
        }));
        self._subscriptions.push(Self::follow_going_on(&picker, cx));
        let strip = composer.read(cx).runs().clone();
        self._subscriptions.push(Self::follow_strip(&strip, window, cx));
        let wait = composer.read(cx).wait().clone();
        self._subscriptions.push(Self::follow_wait(&wait, cx));
        let goal = composer.read(cx).goal().clone();
        self._subscriptions.push(Self::follow_goal(&goal, window, cx));
        let kept = match &thread_id {
            Some(thread) => self.bring_prompt(&Owner::Session(thread.clone()), &composer, window, cx),
            None => Default::default(),
        };
        let transcript = match (&thread_id, &self.core) {
            (Some(thread), Some(core)) => Some(Self::make_transcript(thread.clone(), core, window, cx)),
            _ => None,
        };
        Tab {
            thread_id,
            transcript,
            composer,
            place: Chosen::default(self.place.clone()),
            route: None,
            ultracode: None,
            first: None,
            goal: None,
            goal_again: None,
            opened: false,
            works_for: None,
            kept,
            begun: None,
            clears: None,
            on_its_way: None,
        }
    }

    fn read_older(&self, thread: String) {
        /// A few screens of a conversation.
        const OLDER_ROWS: u32 = 200;
        let Some(core) = &self.core else { return };
        let model = core.model.clone();
        // The model tells of what comes, and of what does not.
        drop(core.spawn(async move {
            if let Err(error) = model.read_older(&thread, OLDER_ROWS).await {
                log::warn!("thread/items/list: {error}");
            }
        }));
    }

    fn make_transcript(thread: String, core: &Core, window: &Window, cx: &mut Context<Self>) -> Entity<TranscriptView> {
        let transcript = cx.new(|cx| TranscriptView::new(thread, &core.model, cx));
        cx.subscribe_in(&transcript, window, |this, transcript, event: &TranscriptEvent, window, cx| match event {
            TranscriptEvent::ReadOlder => this.read_older(transcript.read(cx).thread_id().to_owned()),
            TranscriptEvent::OpenSession(session) => this.show_agents_session(session.clone(), window, cx),
            TranscriptEvent::OpenAttachment(id) => {
                let thread = transcript.read(cx).thread_id().to_owned();
                this.open_attachment(thread, id.clone(), cx);
            }
            TranscriptEvent::ShowUsage => {
                this.show_page(Page::Settings, cx);
                if let Some(settings) = &this.settings {
                    settings.update(cx, |settings, cx| settings.show_limits(cx));
                }
            }
            TranscriptEvent::GoOn { turn, way } => this.take_way(transcript, turn.clone(), *way, window, cx),
            // Over the conversation, whose message can then be sent again.
            TranscriptEvent::ShowProxy => {
                if let Some(core) = this.core.clone() {
                    network::open(core, None, window, cx);
                }
            }
            TranscriptEvent::GoBack(point) => this.go_back(transcript.read(cx).thread_id().to_owned(), point.clone(), false, window, cx),
            TranscriptEvent::BranchOff(cut) => this.branch_off(transcript.read(cx).thread_id().to_owned(), cut.clone(), window, cx),
            TranscriptEvent::ChangeTurn { end, checkpoint, again } => {
                let thread = transcript.read(cx).thread_id().to_owned();
                this.change_turn(thread, end.clone(), checkpoint.clone(), *again, window, cx);
            }
            TranscriptEvent::PutBack(edit) => this.put_back(transcript.read(cx).thread_id().to_owned(), edit.clone(), window, cx),
            TranscriptEvent::ShowRun(run) => this.show_run(transcript.read(cx).thread_id().to_owned(), run.clone(), window, cx),
            TranscriptEvent::StopRun(run) => this.stop_run(transcript.read(cx).thread_id().to_owned(), run.clone(), window, cx),
            TranscriptEvent::ReadRun(run) => this.read_run(transcript.clone(), run.clone(), cx),
            TranscriptEvent::FileAct { transfer, act } => this.act_on_file(transfer.clone(), *act, cx),
            TranscriptEvent::ShowPhones => this.show_settings(Category::Phone, cx),
            TranscriptEvent::ShowCommandRule(rule) => {
                this.show_page(Page::Settings, cx);
                if let Some(settings) = &this.settings {
                    settings.update(cx, |settings, cx| settings.show_command_rule(rule.clone(), window, cx));
                }
            }
            TranscriptEvent::Daybreak => {
                if let Some(tab) = this.tabs.iter().find(|tab| tab.transcript.as_ref() == Some(transcript)) {
                    let picker = tab.composer.read(cx).picker().clone();
                    picker.update(cx, |picker, cx| picker.switch_daybreak(cx));
                }
            }
        })
        .detach();
        transcript
    }

    fn show_settings(&mut self, category: Category, cx: &mut Context<Self>) {
        self.show_page(Page::Settings, cx);
        if let Some(settings) = &self.settings {
            settings.update(cx, |settings, cx| settings.show(category, cx));
        }
    }

    fn show_hooks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_page(Page::Settings, cx);
        if let Some(settings) = &self.settings {
            settings.update(cx, |settings, cx| settings.show_hooks(window, cx));
        }
    }

    fn show_office(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_page(Page::Settings, cx);
        if let Some(settings) = &self.settings {
            settings.update(cx, |settings, cx| settings.show_office(window, cx));
        }
    }

    /// Shows an attachment of a message in the program that the system opens such a file with, or in its folder when that
    /// program would run it.
    fn open_attachment(&mut self, thread: String, attachment: String, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let writing = core.spawn(Core::attachment_file(core.client.clone(), thread, attachment));
        cx.spawn(async move |this, cx| {
            let file = writing.await;
            let _ = this.update(cx, |shell, cx| {
                match &file {
                    Some(Ok(path)) if attachments::only_shown(path) => cx.open_with_system(path),
                    Some(Ok(path)) => cx.reveal_path(path),
                    _ => {}
                }
                shell.report(file.map(|file| file.map(drop)), cx);
            });
        })
        .detach();
    }

    /// Opens a new task tab (the tab strip's `+` and the panel's New task).
    pub fn new_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bench.update(cx, |bench, _| bench.come_back());
        let tab = self.make_tab(None, window, cx);
        tab.composer.update(cx, |composer, cx| composer.focus(window, cx));
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        // Before the sessions are read there is nothing to look for, and no place to be learned from them.
        if self.listing == Listing::Read {
            self.check_folders(window, cx);
        }
        self.bring_new_prompts(window, cx);
        self.sync_composers(cx);
        cx.notify();
    }

    /// Shows a session: its tab when one is open, else a new tab subscribed to it. An archived one comes back first.
    fn show_session(&mut self, thread: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.sessions.is_archived(&thread) {
            return self.reopen_session(thread, window, cx);
        }
        if self.is_elsewhere(&thread, cx) {
            return;
        }
        self.bench.update(cx, |bench, _| bench.come_back());
        if let Some(index) = self.tabs.iter().position(|tab| tab.thread_id.as_deref() == Some(thread.as_str())) {
            self.active = index;
        } else {
            // An untouched new task's tab gives its place to the session.
            let reuse = self.tabs.get(self.active).is_some_and(|tab| tab.thread_id.is_none() && tab.first.is_none() && tab.composer.read(cx).is_empty(cx));
            let tab = self.make_tab(Some(thread.clone()), window, cx);
            if reuse {
                // What was emptied in it a moment ago is still on the disk.
                self.let_prompt_go(self.active, cx);
                self.tabs[self.active] = tab;
            } else {
                self.tabs.push(tab);
                self.active = self.tabs.len() - 1;
            }
            self.open_thread(thread, window, cx);
        }
        self.sync_composers(cx);
        cx.notify();
    }

    /// Whether another window has this session. Then the person is there now.
    fn is_elsewhere(&self, thread: &str, cx: &mut Context<Self>) -> bool {
        let elsewhere = windows::with_session(thread, Some(cx.entity_id()), cx).is_some();
        if elsewhere {
            let thread = thread.to_owned();
            cx.defer(move |cx| windows::show_session(&thread, None, cx));
        }
        elsewhere
    }

    /// Shows the session that a sub-agent works in. No list has it, and the core may have removed it since: it gets a tab once it
    /// is known to be there.
    fn show_agents_session(&mut self, thread: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_session(&thread) {
            return self.show_session(thread, window, cx);
        }
        if self.is_elsewhere(&thread, cx) {
            return;
        }
        let Some(core) = self.core.clone() else { return };
        let (model, session) = (core.model.clone(), thread.clone());
        let opening = core.spawn(async move { model.open(&session).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = opening.await;
            let _ = this.update_in(cx, |shell, window, cx| match result {
                Some(Err(error)) if error.reason().as_deref() == Some("threadNotFound") => {
                    shell.notice = Some(t(cx, "The session is no longer available."));
                    cx.notify();
                }
                // A second click may have been faster.
                Some(Ok(())) if shell.tabs.iter().all(|tab| tab.thread_id.as_ref() != Some(&thread)) => {
                    let tab = shell.make_tab(Some(thread), window, cx);
                    shell.tabs.push(Tab { opened: true, ..tab });
                    shell.active = shell.tabs.len() - 1;
                    shell.sync_composers(cx);
                    shell.sync_runs(cx);
                    shell.report(Some(Ok(())), cx);
                }
                result => shell.report(result, cx),
            });
        })
        .detach();
    }

    fn open_thread(&mut self, thread: String, window: &Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let model = core.model.clone();
        let opened = thread.clone();
        let opening = core.spawn(async move { model.open(&thread).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = opening.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if result.as_ref().is_some_and(|result| shell.gone_since(&opened, result, window, cx)) {
                    return;
                }
                if matches!(result, Some(Ok(()))) {
                    for tab in shell.tabs.iter_mut().filter(|tab| tab.thread_id.as_deref() == Some(opened.as_str())) {
                        tab.opened = true;
                    }
                    shell.list_runs(opened);
                }
                shell.report(result, cx);
            });
        })
        .detach();
    }

    /// Closing a tab ends its subscription (`PresentationModel::close`), not the session.
    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.remove_tab(index, true, window, cx);
    }

    fn remove_tab(&mut self, index: usize, unsubscribe: bool, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.let_prompt_go(index, cx);
        let tab = self.tabs.remove(index);
        self.clicked = None;
        if let (true, Some(thread), Some(core)) = (unsubscribe, tab.thread_id, self.core.clone()) {
            let model = core.model.clone();
            let closing = core.spawn(async move { model.close(&thread).await });
            cx.spawn(async move |this, cx| {
                let result = closing.await;
                let _ = this.update(cx, |shell, cx| shell.report(result, cx));
            })
            .detach();
        }
        if self.tabs.is_empty() {
            self.new_task(window, cx);
        } else if self.active > index {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len() - 1);
        cx.notify();
    }

    fn report(&mut self, result: Option<Result<(), ClientError>>, cx: &mut Context<Self>) {
        match result {
            Some(Err(error)) => {
                log::warn!("request failed: {error}");
                self.notice = Some(SharedString::from(crate::account::error_text(&error)));
            }
            _ => self.notice = None,
        }
        cx.notify();
    }

    /// The composer's prompt: a turn in an open session, or a new thread in the task's place and then its turn.
    fn send(&mut self, index: usize, prompt: Prompt, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(index) else { return };
        let composer = tab.composer.clone();
        if self.core.is_none() {
            return composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx));
        }
        if let Some(thread) = tab.thread_id.clone() {
            // What is typed while the agent waits for an answer is the answer.
            if prompt.attachments.is_empty()
                && prompt.text.encode_utf16().count() <= LONGEST_ANSWER
                && let Some((approval, card)) = self.open_question(&thread)
            {
                let decision = question::replied(&prompt.text, card.read(cx).given());
                self.answer(&approval, decision, Some((composer, prompt)), window, cx);
                return;
            }
            self.tabs[index].on_its_way = Some(early_stop::OnItsWay::default());
            return match self.own_folder(&thread) {
                Some(own) => self.send_to_folder(own.folder, thread, composer, prompt, window, cx),
                None => self.send_turn(thread, composer, prompt, window, cx),
            };
        }
        // The task has no session to send it to yet.
        if tab.first.is_some() {
            return composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx));
        }
        tab.first = Some(First::Waits(prompt));
        tab.on_its_way = Some(early_stop::OnItsWay::default());
        // It may have gone since it was last looked at.
        let folder = tab.place.place.as_ref().and_then(Place::folder).map(str::to_owned);
        if tab.place.place.is_none() && self.listing == Listing::Failed {
            self.relist(cx);
        }
        self.ask_folders(folder.into_iter().collect(), window, cx);
    }

    fn send_turn(&mut self, thread: String, composer: Entity<Composer>, prompt: Prompt, window: &mut Window, cx: &mut Context<Self>) {
        self.went_on(&thread);
        let Some(core) = self.core.clone() else {
            return composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx));
        };
        let name = self.outbox.send(prompt.clone());
        let turn = core.spawn(Core::start_turn(core.client.clone(), thread, name.clone(), prompt.clone()));
        cx.spawn_in(window, async move |this, cx| {
            let result = turn.await;
            let _ = this.update_in(cx, |shell, window, cx| shell.sent(&composer, result, Some(name), prompt, window, cx));
        })
        .detach();
    }

    /// Starts the new task of a tab with the first prompt that waits in it.
    fn start_task(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[index];
        let Some(First::Waits(prompt)) = tab.first.take() else { return };
        let composer = tab.composer.clone();
        let Some(core) = self.core.clone() else {
            return composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx));
        };
        tab.first = Some(First::Starts(prompt.clone()));
        let folder = tab.place.place.as_ref().and_then(Place::folder).map(str::to_owned);
        // On the model that the composer shows. Without a route the core would take its main model, which need not be the one that
        // new tasks were set to start on.
        let shown = tab.route.clone().or_else(|| RoutePick::in_use(self.default_route.as_ref()?));
        let route = shown.as_ref().map(RoutePick::value);
        // The person has seen how it starts, so that is what the core is told.
        let ultracode = self.ultracode_of_new(&self.tabs[index]);
        let choice = composer.read(cx).folder_choice().clone();
        choice.update(cx, |choice, cx| choice.remember(cx));
        if let (Some(folder), Some(wanted)) = (&folder, choice.read(cx).wanted(cx)) {
            return self.begin_in_folder(composer, prompt, wanted, (folder.clone(), route, ultracode), window, cx);
        }
        let starting = core.spawn(Core::start_thread(core.client.clone(), folder, route, ultracode));
        cx.spawn_in(window, async move |this, cx| {
            let started = starting.await;
            let _ = this.update_in(cx, |shell, window, cx| shell.thread_started(composer, started, prompt, window, cx));
        })
        .detach();
    }

    /// The core has answered a prompt: one that it did not take goes back to the composer it came from. `name` is the one it went
    /// under, if it went at all.
    fn sent(
        &mut self,
        composer: &Entity<Composer>,
        result: Option<Result<(), ClientError>>,
        name: Option<String>,
        prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_answered(composer, matches!(result, Some(Ok(()))));
        if !matches!(result, Some(Ok(())))
            && let Some(prompt) = self.outbox.answered(&Vec::from_iter(name), prompt)
        {
            composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx));
        }
        if let Some(tab) = self.tabs.iter_mut().find(|tab| &tab.composer == composer) {
            (tab.first, tab.goal) = (None, None);
        }
        self.sync_composers(cx);
        self.report(result, cx);
    }

    /// Reads the route new tasks start on.
    fn read_default_route(&mut self, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let route = core.spawn(Core::default_route_value(core.client.clone()));
        cx.spawn(async move |this, cx| {
            if let Some(Some(route)) = route.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.default_route = RouteLabel::from_value(&route);
                    shell.sync_composers(cx);
                });
            }
        })
        .detach();
    }

    /// Reads the models for the pickers: first what the core holds, then, unless that was all, the full list.
    fn read_models(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        self.models.reading = true;
        self.sync_composers(cx);
        self.reading_models = Some(cx.spawn(async move |this, cx| {
            for quick in [true, false] {
                let Some(read) = core.spawn(Core::models(core.client.clone(), quick)).await else { break };
                let done = this.update(cx, |shell, cx| {
                    let done = shell.models.read(read.as_ref().ok(), quick);
                    if let Err(error) = &read {
                        log::warn!("model/list: {error}");
                    }
                    shell.sync_composers(cx);
                    done
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        }));
    }

    /// Runs the tab on `route`: an open session from its next turn on, a new task when it starts.
    fn pick_route(&mut self, index: usize, route: RoutePick, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(index) else { return };
        // A session keeps it as well: its tab may be the new task again that it was.
        tab.route = Some(route.clone());
        let Some(thread) = tab.thread_id.clone() else {
            self.sync_composers(cx);
            // The first model that is ever picked is what new tasks start on, until another is made so.
            if self.default_route.is_none() {
                self.make_default(route, cx);
            }
            return;
        };
        let Some(core) = self.core.clone() else { return };
        let setting = core.spawn(Core::set_route(core.client.clone(), thread.clone(), route.value()));
        self.picked.insert(thread.clone(), route.clone());
        self.sync_composers(cx);
        cx.spawn(async move |this, cx| {
            let result = setting.await;
            let _ = this.update(cx, |shell, cx| {
                // Another pick may have followed this one.
                if shell.picked.get(&thread) == Some(&route) {
                    shell.picked.remove(&thread);
                }
                shell.sync_composers(cx);
                shell.report(result, cx);
            });
        })
        .detach();
    }

    /// Has new tasks start on `route`, here and wherever else the core is asked for one.
    fn make_default(&mut self, route: RoutePick, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let setting = core.spawn(Core::set_default_route(core.client.clone(), route.value()));
        cx.spawn(async move |this, cx| {
            let result = setting.await;
            let _ = this.update(cx, |shell, cx| {
                shell.read_default_route(cx);
                shell.report(result, cx);
            });
        })
        .detach();
    }

    /// Stops the session's running turn. The status says so until the turn has ended, and a prompt that nothing has come of yet
    /// goes back into the composer, above what has been typed since.
    fn stop(&mut self, thread: String, composer: Entity<Composer>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let stopping = core.spawn(Core::stop_turn(core.client.clone(), thread.clone()));
        self.stopping.insert(thread.clone());
        self.sync_composers(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = stopping.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                match &result {
                    // It ended the edit of the context alone. The turn can be stopped as well.
                    Some(Ok(stopped)) if stopped.goes_on => {
                        shell.stopping.remove(&thread);
                        shell.sync_composers(cx);
                    }
                    Some(Ok(stopped)) => {
                        if let Some(prompt) = shell.outbox.answered(&stopped.names, stopped.prompt.clone()) {
                            shell.give_back(&composer, prompt, window, cx);
                        }
                    }
                    Some(Err(_)) => {
                        shell.stopping.remove(&thread);
                        shell.sync_composers(cx);
                    }
                    None => {}
                }
                shell.report(result.map(|result| result.map(drop)), cx);
            });
        })
        .detach();
    }

    /// Puts a prompt that the person asked back into its composer, to be changed there.
    fn give_back(&self, composer: &Entity<Composer>, prompt: Prompt, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.page == Page::Sessions && self.tabs.get(self.active).is_some_and(|tab| &tab.composer == composer);
        composer.update(cx, |composer, cx| {
            if shown && !prompt.is_empty() {
                composer.focus(window, cx);
            }
            composer.take_back(prompt, window, cx);
        });
    }

    /// Takes a queued prompt back into the composer it was sent from.
    fn unqueue(&mut self, thread: String, queued: String, composer: Entity<Composer>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let sent = self.outbox.take(&queued);
        let taking = core.spawn(Core::unqueue(core.client.clone(), thread, queued.clone()));
        cx.spawn_in(window, async move |this, cx| {
            let result = taking.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                match &result {
                    Some(Ok(prompt)) if !prompt.is_empty() => shell.give_back(&composer, sent.unwrap_or_else(|| prompt.clone()), window, cx),
                    // It has gone to the model, or the core did not hear of it.
                    _ => shell.outbox.keep(&queued, sent),
                }
                shell.report(result.map(|result| result.map(drop)), cx);
            });
        })
        .detach();
    }

    fn thread_started(
        &mut self,
        composer: Entity<Composer>,
        started: Option<Result<ThreadSummary, ClientError>>,
        prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.tabs.iter().position(|tab| tab.composer == composer) else { return };
        let Some(core) = self.core.clone() else { return self.sent(&composer, None, None, prompt, window, cx) };
        let summary = match started {
            Some(Ok(summary)) => summary,
            other => {
                self.sent(&composer, other.map(|result| result.map(drop)), None, prompt, window, cx);
                return;
            }
        };
        let thread = summary.id.0.clone();
        self.sessions.upsert(summary);
        let transcript = Self::make_transcript(thread.clone(), &core, window, cx);
        let tab = &mut self.tabs[index];
        tab.thread_id = Some(thread.clone());
        tab.transcript = Some(transcript);
        tab.first = Some(First::Goes);
        // It is sent now, and what was typed since is the session's.
        self.keep_prompt(&composer, cx);
        let model = core.model.clone();
        let client = core.client.clone();
        let (first, goal) = (prompt.clone(), self.tabs[index].goal.take());
        let name = self.outbox.send(prompt.clone());
        let picks = composer.read(cx).folder_choice().read(cx).picks(cx);
        let words = goal.map(|minutes| (prompt.text.clone(), minutes));
        self.tabs[index].begun = Some(begun::Begun::new(name.clone(), words, picks, self.own_folder(&thread)));
        let of = thread.clone();
        let named = name.clone();
        let opening = core.spawn(async move {
            model.open(&thread).await?;
            match goal {
                Some(minutes) => Core::begin_with_goal(client, thread, first.text, minutes).await,
                None => Core::start_turn(client, thread, named, first).await,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = opening.await;
            let _ = this.update_in(cx, |shell, window, cx| shell.first_sent(&of, &composer, result, name, prompt, window, cx));
        })
        .detach();
        self.sync_composers(cx);
        cx.notify();
    }

    /// Asks for the folder that the composer's new task works in.
    fn pick_folder(&mut self, composer: Entity<Composer>, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let picked = paths.await;
            let _ = this.update_in(cx, |shell, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(folder) = paths.first() {
                        shell.set_place(&composer, Place::Folder(folder.display().to_string()), window, cx);
                    }
                }
                // A Linux session without a file dialog (xdg-desktop-portal).
                Ok(Err(error)) => {
                    log::warn!("picking a folder failed: {error}");
                    shell.notice = Some(SharedString::from(error.to_string()));
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    /// Has the composer's new task, and those begun after it, work in `place`. One that is open beside it keeps what it says. A
    /// folder that is gone is this task's alone: its first prompt comes back and the person is told.
    fn set_place(&mut self, composer: &Entity<Composer>, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| &tab.composer == composer && tab.thread_id.is_none()) else { return };
        tab.place = Chosen::by_hand(place.clone());
        let folder = place.folder().map(str::to_owned);
        self.place = Some(place);
        // It may have asked for this.
        self.notice = None;
        composer.update(cx, |composer, cx| composer.focus(window, cx));
        self.ask_folders(folder.into_iter().collect(), window, cx);
    }

    /// Answers a request. What was `typed` for it in a composer goes back there when the core did not take the answer.
    fn answer(
        &mut self,
        approval: &Approval,
        decision: ToolApprovalDecision,
        typed: Option<(Entity<Composer>, Prompt)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core.clone() else { return };
        self.answering.insert(request_key(approval));
        let model = core.model.clone();
        let id = approval.id.clone();
        let answering = core.spawn(async move { model.answer(&id, decision).await });
        let key = request_key(approval);
        cx.spawn_in(window, async move |this, cx| {
            let result = answering.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if matches!(result, Some(Err(_))) {
                    shell.answering.remove(&key);
                    if let Some((composer, text)) = typed {
                        composer.update(cx, |composer, cx| composer.take_back(text, window, cx));
                    }
                }
                shell.sync_composers(cx);
                shell.report(result, cx);
            });
        })
        .detach();
        self.sync_composers(cx);
        cx.notify();
    }

    /// Makes a change to a session. The list and the tabs follow the core's own events.
    fn change_session<F>(&mut self, change: impl FnOnce(Arc<Client>) -> F, cx: &mut Context<Self>)
    where
        F: Future<Output = Result<(), ClientError>> + Send + 'static,
    {
        let Some(core) = &self.core else { return };
        let changing = core.spawn(change(core.client.clone()));
        cx.spawn(async move |this, cx| {
            let result = changing.await;
            let _ = this.update(cx, |shell, cx| shell.report(result, cx));
        })
        .detach();
    }

    /// Puts a summary in place of what was said in `thread`. The composer says that it goes on, from the core's own word for it.
    fn compact(&mut self, thread: String, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let compacting = core.spawn(Core::compact(core.client.clone(), thread));
        self.notice = None;
        cx.spawn(async move |this, cx| {
            let Some(answer) = compacting.await else { return };
            let _ = this.update(cx, |shell, cx| match answer {
                Ok(Some(failed)) => {
                    let words = t(cx, "Compact failed");
                    shell.notice = Some(failed.why.map_or(words.clone(), |why| format!("{words}: {why}").into()));
                    cx.notify();
                }
                // Minutes may have passed, and what stands there now is about something else.
                Ok(None) => {}
                Err(error) => shell.report(Some(Err(error)), cx),
            });
        })
        .detach();
    }

    /// The model begins anew in the conversation. The core tells of it with a row, and the next prompt gives it a name.
    fn clear_context(&mut self, thread: String, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let clearing = core.spawn(Core::clear_context(core.client.clone(), thread));
        self.notice = None;
        cx.spawn(async move |this, cx| {
            let Some(answer) = clearing.await else { return };
            let _ = this.update(cx, |shell, cx| {
                shell.notice = match answer {
                    Ok(true) => return,
                    Ok(false) => Some(t(cx, "The context is empty already")),
                    Err(error) => {
                        log::warn!("thread/contextClear: {error}");
                        Some(t(cx, "The context could not be cleared"))
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn active_thread(&self) -> Option<&str> {
        self.tabs.get(self.active)?.thread_id.as_deref()
    }

    fn title_of(&self, thread: &str, cx: &App) -> SharedString {
        self.title_known(thread).map(SharedString::from).unwrap_or_else(|| t(cx, "Untitled session"))
    }

    fn title_known(&self, thread: &str) -> Option<String> {
        let lane = || self.core.as_ref()?.model.lanes().into_iter().find(|lane| lane.thread_id == thread).map(|lane| lane.title);
        let session = || self.sessions.get(thread).map(|summary| summary.title.clone());
        let named = |title: &String| !title.trim().is_empty();
        lane().filter(named).or_else(|| session().filter(named)).or_else(|| self.came_back.get(thread).cloned().filter(named))
    }

    // ── the frame ──

    fn title_bar(&self, app: &AppTheme) -> impl IntoElement {
        let bar = TitleBar::new().h(app.titlebar_height).bg(app.window_band).border_color(app.border_structure);
        bar.on_close_window(|_, window, cx| workbench::close_window(window, cx))
    }

    /// Shows the tab; two quick clicks on a session's ask for its name.
    fn click_tab(&mut self, index: usize, clicks: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else { return };
        let (thread, composer) = (tab.thread_id.clone(), tab.composer.clone());
        let again = clicks == 2 && self.clicked == thread;
        self.active = index;
        self.clicked = thread.clone();
        self.look_at_task_folders(window, cx);
        match thread.filter(|_| again) {
            Some(thread) => {
                let title = self.title_of(&thread, cx);
                self.rename_session(thread, title, window, cx);
            }
            None => composer.update(cx, |composer, cx| composer.focus(window, cx)),
        }
        cx.notify();
    }

    fn tab_strip(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.tabs.iter().enumerate().map(|(index, tab)| {
            let active = index == self.active;
            let title = match &tab.thread_id {
                Some(thread) => self.title_of(thread, cx),
                None => t(cx, "New task"),
            };
            let menu = tab.thread_id.as_ref().map(|thread| self.tab_menu(thread, title.clone(), cx));
            let own = tab.thread_id.as_deref().and_then(|thread| self.own_folder(thread)).map(|own| chip::words(&own, cx));
            let thread = tab.thread_id.clone();
            let pressed = thread.is_some() && self.pressed == thread;
            let close = t(cx, "Close tab");
            let group = SharedString::from(format!("tab-{index}"));
            h_flex()
                .id(("tab", index))
                .group(group.clone())
                .relative()
                .h(px(43.))
                .max_w(px(240.))
                .min_w(px(56.))
                .px(px(12.))
                .gap(px(4.))
                .cursor_pointer()
                .text_size(app.font_ui)
                .text_color(if active { app.text } else { app.tab_idle_ink })
                .child(
                    div()
                        .absolute()
                        .top(px(7.))
                        .bottom(px(6.))
                        .left(px(3.))
                        .right(px(3.))
                        .rounded(app.radius_md)
                        .when(active, |plate| plate.bg(app.tab_plate))
                        .when(!active, |plate| plate.group_hover(group.clone(), |style| style.bg(app.hover))),
                )
                .child(match own {
                    Some(words) => {
                        let mark = div().id(("tab-folder", index)).flex_none().child(chip::mark(app).size(px(15.)));
                        mark.when(!pressed, |mark| mark.tooltip(move |window, cx| Tooltip::new(words.clone()).build(window, cx))).into_any_element()
                    }
                    None => Icon::new(gpui_kit::assets::IconName::MessageSquare).size(px(15.)).flex_none().into_any_element(),
                })
                .child(div().min_w_0().truncate().when(active, |label| label.font_weight(fonts::LABEL)).child(title))
                .child(
                    div()
                        .id(("tab-close", index))
                        .size(px(18.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(app.radius_sm)
                        .text_color(app.text_muted)
                        .when(!active, |button| button.invisible().group_hover(group.clone(), |style| style.visible()))
                        .hover(|style| style.bg(app.hover).text_color(app.text))
                        .child(Icon::new(IconName::Close).size(px(12.)))
                        .when(!pressed, |button| button.tooltip(move |window, cx| Tooltip::new(close.clone()).build(window, cx)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(index, window, cx);
                        })),
                )
                .on_any_mouse_down(cx.listener(move |this, _, _, cx| {
                    this.pressed = thread.clone();
                    cx.notify();
                }))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if !hovered && this.pressed.take().is_some() {
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.click_tab(index, event.click_count(), window, cx)))
                .map(|tab| match menu {
                    Some(menu) => tab.context_menu(menu).into_any_element(),
                    None => tab.into_any_element(),
                })
        });
        let new_task = t(cx, "New task");
        // The strip has no closing hairline: the selected tab's plate carries the selection (04-workspace-tabs.css).
        let tabs = h_flex().id("tabs").h_full().min_w_0().overflow_x_scroll().children(tabs);
        let strip = h_flex().h(px(BAND)).flex_none().pl(px(4.)).pr(px(8.)).bg(app.sheet).child(tabs).child(
            div()
                .id("tab-new")
                .w(px(30.))
                .h_full()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(
                    div()
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(app.radius_md)
                        .text_color(app.text_soft)
                        .hover(|style| style.bg(app.hover).text_color(app.text))
                        .child(Icon::new(IconName::Plus).size(px(16.))),
                )
                .tooltip(move |window, cx| Tooltip::new(new_task.clone()).build(window, cx))
                .on_click(cx.listener(|this, _, window, cx| this.new_task(window, cx))),
        );
        strip.child(div().flex_1()).children(workbench::side_chat_button(app, cx)).children(workbench::pane_toggle(app, cx))
    }

    /// The core link's state (ConnectionStatusBanner.tsx `CoreLinkStatus`): hidden while ready; Connection lost says
    /// why and offers Reconnect, which runs the start path again. A core of another version can be stopped from here.
    fn banner(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let under_way = self.under_way().filter(|_| self.state.status == LinkStatus::Ready);
        if let Some(words) = under_way {
            return Some(banner_pill(app, true, t(cx, words), None, None));
        }
        let (spinning, title, detail) = match &self.state.status {
            LinkStatus::Ready => {
                let notice = self.notice.clone().map(|notice| banner_pill(app, false, notice, None, None));
                return notice.or_else(|| self.import_line(app, cx)).or_else(|| self.core_news_line(app, cx)).or_else(|| self.fell_back_line(app, cx));
            }
            LinkStatus::Connecting => (true, t(cx, "Connecting…"), None),
            LinkStatus::Reconnecting { attempt } => {
                let attempt = (*attempt as i64).max(1);
                (true, t_with(cx, "Reconnecting (attempt {{attempt}})", &[("attempt", coy_i18n::Arg::Int(attempt))]), Some(t(cx, "Trying now…")))
            }
            LinkStatus::Closed { reason, .. } => (false, t(cx, "Connection lost"), Some(SharedString::from(reason.clone()))),
            LinkStatus::Exited { exit, .. } => {
                (false, t(cx, "Connection lost"), Some(t_with(cx, "The core stopped: {{reason}}", &[("reason", coy_i18n::Arg::Str(exit))])))
            }
            LinkStatus::OtherVersion { app: ours, core } => {
                let versions = [("app", coy_i18n::Arg::Str(ours)), ("core", coy_i18n::Arg::Str(core))];
                (
                    false,
                    t(cx, "Another version of Coy is running"),
                    Some(t_with(
                        cx,
                        "This app is {{app}}, but the core running in the background is {{core}}. It can finish its work and stop, so that this app can start \
                        its own.",
                        &versions,
                    )),
                )
            }
            LinkStatus::Replacing { running } => (
                true,
                t(cx, "Waiting for the other version to finish its work and stop…"),
                (*running > 0).then(|| t_with(cx, "{{count}} tasks", &[("count", coy_i18n::Arg::Int(*running as i64))])),
            ),
        };
        // The first that is offered: a core of another version is stopped, not only asked again.
        let actions = [(Begin::Replace, "Stop and connect"), (Begin::Keep, "Cancel"), (Begin::Connect, "Reconnect")];
        let action = actions.into_iter().find(|(begin, _)| self.state.offers(*begin)).map(|(begin, label)| {
            div()
                .id("banner-action")
                .h(px(28.))
                .flex_none()
                .px(px(11.))
                .flex()
                .items_center()
                .rounded(app.radius_md)
                .font_weight(fonts::LABEL)
                .cursor_pointer()
                .map(|button| match begin {
                    Begin::Keep => button.border_1().border_color(app.border_muted).text_color(app.text).hover(|style| style.bg(app.hover)),
                    Begin::Replace | Begin::Connect => button.bg(app.accent_bg).text_color(app.accent_fg).hover(|style| style.bg(app.accent_bg_hover)),
                })
                .child(t(cx, label))
                .on_click(cx.listener(move |this, _, _, cx| this.program.update(cx, |program, cx| program.connect_anew(begin, cx))))
                .into_any_element()
        });
        Some(banner_pill(app, spinning, title, detail, action))
    }

    fn approval_card(&self, approval: &Approval, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = cx.global::<I18n>().0;
        let can_answer = self.may_answer(approval);
        let plate = approval::plate(&strings, approval);
        // A tab of the person's own browser cannot be brought here.
        let elsewhere = |act: &Act| matches!(act, Act::Open(tab) if own_browsers::has(tab, cx));
        let choices: Vec<_> = approval::choices(&strings, approval, self.offers.of(approval)).into_iter().filter(|choice| !elsewhere(&choice.act)).collect();
        let buttons = choices.into_iter().enumerate().map(|(index, choice)| {
            let approval = approval.clone();
            let act = choice.act.clone();
            div()
                .id(("approval-choice", index))
                .h(px(30.))
                .px(px(12.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .text_size(app.font_meta)
                .font_weight(fonts::LABEL)
                .map(|button| {
                    if choice.primary {
                        button.bg(app.accent_bg).text_color(app.accent_fg).hover(|style| style.bg(app.accent_bg_hover))
                    } else {
                        button.bg(app.approval_button).text_color(app.text).hover(|style| style.bg(app.approval_button_hover))
                    }
                })
                .map(|button| {
                    if can_answer {
                        button.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| match &act {
                            Act::Answer(decision) => this.answer(&approval, decision.clone(), None, window, cx),
                            Act::Open(tab) => workbench::open_agents_tab(tab, window, cx),
                            Act::AlwaysAllow(rules) => this.always_allow(&approval, rules.clone(), window, cx),
                        }))
                    } else {
                        button.opacity(0.6)
                    }
                })
                .child(choice.label)
        });
        let preview = approval::preview(approval);
        widgets::asking_card(app)
            .child(div().text_size(app.font_body).line_height(px(22.)).font_weight(fonts::TITLE).child(approval::title(&strings, approval)))
            .child(div().text_color(app.text_muted).child(approval::text(&strings, approval)))
            .when(plate.is_some() || preview.is_some(), |card| {
                card.child(
                    v_flex()
                        .w_full()
                        .overflow_hidden()
                        .rounded(app.radius_lg)
                        .bg(app.surface_plate)
                        .border_1()
                        .border_color(app.border_muted)
                        .when_some(plate, |frame, plate| {
                            let icon = match plate.icon {
                                PlateIcon::Terminal => Icon::new(IconName::SquareTerminal),
                                PlateIcon::File => Icon::new(IconName::FileText),
                                PlateIcon::Plug => Icon::new(gpui_kit::assets::IconName::Plug),
                                PlateIcon::Phone => Icon::new(gpui_kit::assets::IconName::Smartphone),
                                PlateIcon::Setup => Icon::new(gpui_kit::assets::IconName::Wrench),
                                PlateIcon::Page => Icon::new(IconName::Globe),
                            };
                            frame.child(
                                h_flex()
                                    .h(px(28.))
                                    .gap(px(8.))
                                    .px(px(10.))
                                    .text_size(app.font_meta)
                                    .child(icon.size(px(14.)).text_color(app.icon_muted).flex_none())
                                    .child(div().flex_none().font_weight(fonts::LABEL).child(plate.title))
                                    .when_some(plate.address, |head, address| head.child(div().min_w_0().truncate().text_color(app.text_muted).child(address))),
                            )
                        })
                        .when_some(preview, |frame, preview| {
                            frame.child(
                                // Twenty files with long paths must leave the buttons on the screen.
                                div()
                                    .id("approval-target")
                                    .w_full()
                                    .max_h(px(220.))
                                    .overflow_y_scroll()
                                    .px(px(10.))
                                    .py(px(6.))
                                    .border_t_1()
                                    .border_color(app.border_muted)
                                    .code_font(cx)
                                    .text_size(app.font_code)
                                    .child(preview),
                            )
                        }),
                )
            })
            .child(h_flex().w_full().flex_wrap().justify_end().gap(px(8.)).children(buttons))
    }

    fn conversation(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = &self.tabs[self.active];
        let approval = tab.thread_id.as_deref().and_then(|thread| {
            let approvals = self.core.as_ref()?.model.approvals();
            approvals.into_iter().find(|approval| approval.thread_id() == thread)
        });
        // One thing is asked at a time.
        let command = tab.thread_id.as_deref().filter(|_| approval.is_none()).and_then(|thread| self.command_card(thread)).cloned();
        let offer = own_browsers::offer(tab.thread_id.as_deref(), app, cx).filter(|_| approval.is_none() && command.is_none());
        let own_tabs = tab.thread_id.as_deref().map(|thread| own_browsers::shared_tabs(thread, app, cx)).unwrap_or_default();
        let undo = tab.thread_id.as_deref().and_then(|thread| self.undo_band(thread, app, cx));
        let damage = tab.thread_id.as_deref().and_then(|thread| self.damage_band(thread, app, cx));
        let automation = tab.thread_id.as_deref().and_then(|thread| self.automation_line(thread, app, cx));
        let gone = tab.thread_id.as_deref().and_then(|thread| self.gone_band(thread, app, cx));
        let transcript = tab.transcript.clone().filter(|view| !view.read(cx).is_empty());
        let empty_line = t(cx, "Start a fresh chat");
        let composer = tab.composer.clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(AppTheme::global(cx).hover))
            .on_drop(move |files: &ExternalPaths, window, cx| {
                composer.update(cx, |composer, cx| composer.take_files(files.paths().to_vec(), window, cx));
            })
            .drag_over::<DraggedFile>(|style, _, _, cx| style.bg(AppTheme::global(cx).hover))
            .on_drop(|file: &DraggedFile, window, cx| workbench::to_prompt(ForPrompt::Files(vec![file.path.clone()]), window, cx))
            .on_action(cx.listener(|this, _: &workbench::keys::Find, window, cx| {
                if let Some(transcript) = this.tabs.get(this.active).and_then(|tab| tab.transcript.clone()) {
                    transcript.update(cx, |transcript, cx| transcript.find(window, cx));
                }
            }))
            .child(match transcript {
                Some(view) => div().flex_1().min_h_0().w_full().child(view).into_any_element(),
                None => v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .text_size(app.font_body)
                    .text_color(app.text_muted)
                    .child(empty_line)
                    .into_any_element(),
            })
            .child(
                h_flex().w_full().flex_none().justify_center().child(
                    v_flex()
                        .w_full()
                        .max_w(conversation_width::column(cx))
                        .px(px(24.))
                        .when_some(approval, |dock, approval| {
                            dock.child(div().pt(px(8.)).child(match self.questions.get(&request_key(&approval)) {
                                Some(card) => card.clone().into_any_element(),
                                None => self.approval_card(&approval, app, cx).into_any_element(),
                            }))
                        })
                        .children(command.map(|card| div().pt(px(8.)).child(card)))
                        .children(offer.map(|card| div().pt(px(8.)).child(card)))
                        // Nothing waits for it, so what does stands above it.
                        .child(tab.composer.read(cx).folder_card().clone())
                        .children(undo)
                        .children(automation)
                        .children(gone)
                        .children(damage)
                        .children(own_tabs)
                        .child(tab.composer.clone()),
                ),
            )
            .children(self.banner(app, cx).map(|banner| div().absolute().top(px(12.)).left_0().right_0().flex().justify_center().child(banner)))
    }
}

/// An approval's key while it is answered (the request id as text).
fn request_key(approval: &Approval) -> String {
    serde_json::to_string(&approval.id).unwrap_or_default()
}

fn banner_pill(app: &AppTheme, spinning: bool, title: SharedString, detail: Option<SharedString>, action: Option<AnyElement>) -> Div {
    let sign = if spinning {
        WorkingMark::new(app.status_running).into_any_element()
    } else {
        Icon::new(IconName::TriangleAlert).size(px(14.)).text_color(app.warning).into_any_element()
    };
    banner_with(app, sign, title, detail, action)
}

fn banner_with(app: &AppTheme, sign: AnyElement, title: SharedString, detail: Option<SharedString>, action: Option<AnyElement>) -> Div {
    h_flex()
        .max_w(px(640.))
        .gap(px(10.))
        .px(px(14.))
        .py(px(8.))
        .rounded(app.radius_xl)
        .border_1()
        .border_color(app.border_muted)
        .bg(app.popup_bg)
        .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.24), offset: point(px(0.), px(8.)), blur_radius: px(20.), spread_radius: px(0.), inset: false }])
        .text_size(app.font_meta)
        .child(sign)
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .child(div().font_weight(fonts::TITLE).text_color(app.text).child(title))
                .when_some(detail, |copy, detail| copy.child(div().text_color(app.text_muted).child(detail))),
        )
        .children(action)
}

/// What the desktop does before it starts or finds a core: Coy's and Mixdog's folders as the core finds them, and the
/// person's earlier Not now (`desktop.json` in Coy's home).
impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let root = v_flex().relative().size_full().bg(app.window_band).text_color(app.text).text_size(app.font_ui).child(self.title_bar(&app));
        if let Some(gate) = &self.gate {
            return root.child(div().flex_1().min_h_0().w_full().child(gate.clone()));
        }
        let main = match (self.page, self.settings.clone()) {
            (Page::Settings, Some(settings)) => div().flex_1().min_w_0().h_full().child(settings).into_any_element(),
            (Page::Automations, _) => div().flex_1().min_w_0().h_full().child(self.automations.clone()).into_any_element(),
            _ => {
                let sessions = self.side_panel(&app, cx).into_any_element();
                let conversation = v_flex().size_full().bg(app.sheet).child(self.tab_strip(&app, cx)).child(self.conversation(&app, cx)).into_any_element();
                self.bench.clone().update(cx, |bench, cx| bench.frame(sessions, conversation, window, cx))
            }
        };
        let hidden = self.page != Page::Sessions || !self.bench.read(cx).shows_conversation();
        let banner = if hidden { self.banner(&app, cx).map(IntoElement::into_any_element) } else { None };
        let rail = self.rail(&app, cx);
        root.child(h_flex().flex_1().min_h_0().w_full().items_start().child(rail).child(main))
            .children(banner.map(|banner| div().absolute().top(px(56.)).left_0().right_0().flex().justify_center().child(banner)))
            .children(self.wizard.clone().map(|wizard| div().absolute().inset_0().child(wizard)))
    }
}
