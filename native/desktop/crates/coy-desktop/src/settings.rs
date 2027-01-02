//! The Settings page (SettingsView.tsx, 17-settings.css, settings.css): Mixdog's category list and panel, in the main area. A setting stands on the
//! page of its subject, and General has only what has none (docs/adr/0065).

use coy_presentation::hooks;
use coy_presentation::settings::words as settings_words;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::LazyLock;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::{ProtocolClient, RpcNotification, StoreChange};
use mixdog_protocol::SectionName;

use crate::agents::AgentsPanel;
use crate::auto_mode::AutoModePanel;
use crate::browser_page::BrowserPage;
use crate::checkup::Checkup;
use crate::command_rules::{CommandRulesPanel, GRANTS_CHANGED};
use crate::connection::Core;
use crate::context_page::ContextPage;
use crate::conversation_width;
use crate::dictation::{self, Dictation};
use crate::extensions::{Extensions, ExtensionsPage, List};
use crate::font_settings::FontsPanel;
use crate::fonts;
use crate::gecko_settings;
use crate::general::GeneralPanel;
use crate::hooks_panel::Hooks;
use crate::import_gate::Appearance;
use crate::instructions::InstructionsPage;
use crate::local_models::LocalModelsPanel;
use crate::mcp::McpPanel;
use crate::memory::{self, MemoryPanel};
use crate::model_picker::{Models, Names, PickerEvent};
use crate::notifications::NotificationsPanel;
use crate::own_browsers::OwnBrowsers;
use crate::own_folders;
use crate::phone_settings::PhonePanel;
use crate::prefs::Prefs;
use crate::prompt_rail;
use crate::providers::{PanelMode, ProvidersPanel};
use crate::storage::StoragePanel;
use crate::strings::t;
use crate::theme::{self, AppTheme};
use crate::ultracode_settings::UltracodePanel;
use crate::updates::panel::UpdatesPanel;
use crate::usage_page::UsagePage;
use crate::when_stopped;
use crate::widgets::{self, fact};
use crate::workbench::page::gecko::Gecko;

/// A category of the settings list, with Mixdog's label and Lucide icon (`CATEGORY_ICONS`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    General,
    Appearance,
    Notifications,
    Phone,
    Providers,
    LocalModels,
    Usage,
    Context,
    Instructions,
    Memory,
    Agents,
    Ultracode,
    AutoMode,
    Commands,
    Browser,
    Mcp,
    Extensions,
    Dictation,
    Storage,
    About,
}

/// The list: the program and the person, the models, what a model works with, what an agent may do and with what, and the data of it all.
pub const BLOCKS: [&[Category]; 5] = [
    &[Category::General, Category::Appearance, Category::Notifications, Category::Phone],
    &[Category::Providers, Category::LocalModels, Category::Usage],
    &[Category::Context, Category::Instructions, Category::Memory, Category::Agents, Category::Ultracode],
    &[Category::AutoMode, Category::Commands, Category::Browser, Category::Mcp, Category::Extensions, Category::Dictation],
    &[Category::Storage, Category::About],
];

impl Category {
    /// Whether the list has it: a page with nothing on it is left out.
    pub fn is_there(self, cx: &App) -> bool {
        self != Category::Browser || BrowserPage::is_there(cx)
    }

    pub fn label(self) -> &'static str {
        match self {
            Category::General => settings_words::GENERAL,
            Category::Appearance => "Appearance",
            Category::Notifications => settings_words::NOTIFICATIONS,
            Category::Phone => "Phone",
            Category::Providers => "Providers",
            Category::LocalModels => "Local models",
            Category::Usage => "Usage",
            Category::Context => settings_words::CONTEXT,
            Category::Instructions => settings_words::INSTRUCTIONS,
            Category::Memory => settings_words::MEMORY,
            Category::Agents => settings_words::AGENTS,
            Category::Ultracode => settings_words::ULTRACODE,
            Category::AutoMode => settings_words::AUTO_MODE,
            Category::Commands => settings_words::COMMANDS,
            Category::Browser => "Browser",
            Category::Mcp => settings_words::MCP,
            Category::Extensions => "Skills and plugins",
            Category::Dictation => "Dictation",
            Category::Storage => "Settings: Storage",
            Category::About => "About",
        }
    }

    fn icon(self) -> Lucide {
        match self {
            Category::General => Lucide::SlidersHorizontal,
            Category::Appearance => Lucide::Palette,
            Category::Notifications => Lucide::Bell,
            Category::Phone => Lucide::Smartphone,
            Category::Providers => Lucide::Cable,
            Category::LocalModels => Lucide::Cpu,
            Category::Usage => Lucide::Gauge,
            Category::Context => Lucide::Layers,
            Category::Instructions => Lucide::ScrollText,
            Category::Memory => Lucide::Brain,
            Category::Agents => Lucide::Bot,
            Category::Ultracode => Lucide::Network,
            Category::AutoMode => Lucide::ShieldCheck,
            Category::Commands => Lucide::SquareTerminal,
            Category::Browser => Lucide::Globe,
            Category::Mcp => Lucide::Plug,
            Category::Extensions => Lucide::Blocks,
            Category::Dictation => Lucide::Mic,
            Category::Storage => Lucide::HardDrive,
            Category::About => Lucide::Heart,
        }
    }
}

/// Has a page read again what another window, or an agent that sets Coy up, has changed in the section of the core's configuration that holds the
/// proxy, the shell and what agents do with pages.
pub fn follow_agent_section<P: 'static>(core: &Core, cx: &mut Context<P>, read_again: impl Fn(&mut P, &mut Context<P>) + 'static) -> Task<()> {
    use tokio::sync::broadcast::error::RecvError;
    let mut changes = core.client.store().subscribe();
    cx.spawn(async move |this, cx| {
        loop {
            match changes.recv().await {
                Ok(StoreChange::Section { section: SectionName::Config, key }) if key.as_deref() == Some(when_stopped::SECTION) => {}
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
                Ok(_) => continue,
            }
            if this.update(cx, |page, cx| read_again(page, cx)).is_err() {
                break;
            }
        }
    })
}

/// The Appearance tiles (appearance-choice.tsx `THEME_TILES`): System, Dark, Light.
pub const APPEARANCES: [(Appearance, &str); 3] = [(Appearance::System, settings_words::SYSTEM), (Appearance::Dark, "Dark"), (Appearance::Light, "Light")];

/// Where a panel stands in the scroll that the pages of Settings share: what is opened from a list begins at its top, and the list is
/// where it was when one comes back to it.
pub struct Place {
    pub scroll: ScrollHandle,
    list: Point<Pixels>,
    /// Where the view that has come begins. An answer may bring one while another page is on the screen, so the page moves only once
    /// the panel is drawn.
    next: Option<Point<Pixels>>,
}

impl Place {
    pub fn new(scroll: ScrollHandle) -> Self {
        Place { scroll, list: Point::default(), next: None }
    }

    /// Something is opened from the list.
    pub fn open(&mut self) {
        self.list = self.next.unwrap_or_else(|| self.scroll.offset());
        self.next = Some(Point::default());
    }

    /// Something else is opened from what is open.
    pub fn go_on(&mut self) {
        self.next = Some(Point::default());
    }

    /// Back to the list.
    pub fn close(&mut self) {
        self.next = Some(self.list);
    }

    pub fn drawn(&mut self) {
        if let Some(next) = self.next.take() {
            self.scroll.set_offset(next);
        }
    }
}

pub struct SettingsView {
    category: Category,
    core: Option<Core>,
    /// Moves the page.
    scroll: ScrollHandle,
    /// Moves the list of the pages, which a low window does not show whole.
    list: ScrollHandle,
    /// Has the keys when a page comes on the screen, so that Tab goes to the page's first control. The button that brought it is not in
    /// the page, or has no focus at all.
    focus: FocusHandle,
    refocus: bool,
    /// Made when it is first shown.
    general: Option<Entity<GeneralPanel>>,
    providers: Entity<ProvidersPanel>,
    /// Made when it is first shown.
    context: Option<Entity<ContextPage>>,
    /// Made when it is first shown.
    browser: Option<Entity<BrowserPage>>,
    /// Made when it is first shown.
    dictation: Option<Entity<dictation::Section>>,
    /// Made when it is first shown.
    local_models: Option<Entity<LocalModelsPanel>>,
    /// Made when it is first shown.
    usage: Option<Entity<UsagePage>>,
    /// Made when it is first shown.
    instructions: Option<Entity<InstructionsPage>>,
    /// Made when it is first shown.
    auto_mode: Option<Entity<AutoModePanel>>,
    /// Made when it is first shown.
    command_rules: Option<Entity<CommandRulesPanel>>,
    memory: Option<Entity<MemoryPanel>>,
    /// Made when it is first shown.
    ultracode: Option<Entity<UltracodePanel>>,
    /// Made when it is first shown.
    phone: Option<Entity<PhonePanel>>,
    /// Made when it is first shown.
    mcp: Option<Entity<McpPanel>>,
    /// Made when it is first shown.
    agents: Option<Entity<AgentsPanel>>,
    /// The skills and the plugins, which two pages show: that of the agents says which plugins each of them has.
    lists: Entity<Extensions>,
    hooks: Entity<Hooks>,
    /// Made when it is first shown.
    extensions: Option<Entity<ExtensionsPage>>,
    /// The project of the conversation that the window shows, and all that there are.
    work: (Option<String>, Rc<Vec<String>>),
    notifications: Entity<NotificationsPanel>,
    /// Made when the Appearance page is first shown.
    fonts: Option<Entity<FontsPanel>>,
    /// Made when it is first shown.
    storage: Option<Entity<StoragePanel>>,
    /// Made when About is first shown.
    updates: Option<Entity<UpdatesPanel>>,
    /// Made when About is first shown.
    checkup: Option<Entity<Checkup>>,
    /// What the panels' model pickers list.
    models: (Models, Names),
}

/// A panel's model picker asks for the models, or for the providers' page.
impl EventEmitter<PickerEvent> for SettingsView {}

impl SettingsView {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let providers = cx.new(|cx| ProvidersPanel::new(PanelMode::Settings, core.clone(), cx));
        let notifications = cx.new(|cx| NotificationsPanel::new(core.clone(), cx));
        let lists = cx.new(|_| Extensions::new(core.clone()));
        let hooks = cx.new(|_| Hooks::new(core.clone()));
        // The page About names Gecko as soon as the core has said that it can be had.
        let gecko = Gecko::shared(cx);
        cx.observe(&gecko, |this, _, cx| {
            if this.category == Category::About {
                cx.notify()
            }
        })
        .detach();
        // The core says which browsers of the person it knows, and the list has a page for them then.
        let own = OwnBrowsers::shared(cx);
        cx.observe(&own, |_, _, cx| cx.notify()).detach();
        SettingsView {
            category: Category::Providers,
            core,
            scroll: ScrollHandle::new(),
            list: ScrollHandle::new(),
            focus: cx.focus_handle(),
            refocus: true,
            general: None,
            providers,
            context: None,
            browser: None,
            dictation: None,
            local_models: None,
            usage: None,
            instructions: None,
            auto_mode: None,
            command_rules: None,
            memory: None,
            ultracode: None,
            phone: None,
            mcp: None,
            agents: None,
            lists,
            hooks,
            extensions: None,
            work: Default::default(),
            notifications,
            fonts: None,
            storage: None,
            updates: None,
            checkup: None,
            models: Default::default(),
        }
    }

    pub fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.core = core.clone();
        if let Some(panel) = &self.auto_mode {
            panel.update(cx, |panel, cx| panel.set_core(core.clone(), window, cx));
        }
        if let Some(panel) = &self.command_rules {
            panel.update(cx, |panel, cx| panel.set_core(core.clone(), cx));
        }
        if let Some(panel) = &self.memory {
            panel.update(cx, |panel, cx| panel.set_core(core.clone(), cx));
        }
        if let Some(panel) = &self.local_models {
            panel.update(cx, |panel, cx| panel.set_core(core.clone(), cx));
        }
        if let Some(panel) = &self.ultracode {
            panel.update(cx, |panel, cx| panel.set_core(core.clone(), window, cx));
        }
        if let Some(panel) = &self.phone {
            panel.update(cx, |panel, cx| panel.set_core(core.clone(), window, cx));
        }
        if let Some(panel) = &self.agents {
            panel.update(cx, |panel, cx| panel.set_core(core.clone(), window, cx));
        }
        if let Some(panel) = &self.general {
            panel.update(cx, |panel, cx| panel.set_core(core.clone(), cx));
        }
        if let Some(page) = &self.context {
            page.update(cx, |page, cx| page.set_core(core.clone(), cx));
        }
        if let Some(page) = &self.browser {
            page.update(cx, |page, cx| page.set_core(core.clone(), cx));
        }
        if let Some(page) = &self.instructions {
            page.update(cx, |page, cx| page.set_core(core.clone(), window, cx));
        }
        if let Some(page) = &self.usage {
            page.update(cx, |page, cx| page.set_core(core.clone(), cx));
        }
        if let Some(panel) = &self.mcp {
            panel.update(cx, |panel, cx| panel.set_core(core.clone(), cx));
        }
        if let Some(checkup) = &self.checkup {
            checkup.update(cx, |checkup, cx| checkup.set_core(core.clone(), cx));
        }
        if let Some(panel) = &self.storage {
            panel.update(cx, |panel, cx| panel.set_core(core.clone(), cx));
        }
        self.lists.update(cx, |lists, cx| lists.set_core(core.clone(), cx));
        self.hooks.update(cx, |hooks, cx| hooks.set_core(core.clone(), cx));
        self.notifications.update(cx, |panel, cx| panel.set_core(core.clone(), cx));
        self.providers.update(cx, |panel, cx| panel.set_core(core, cx));
        cx.notify();
    }

    pub fn sections_changed(&mut self, cx: &mut Context<Self>) {
        self.providers.update(cx, |panel, cx| panel.sections_changed(cx));
    }

    /// A section of the core's configuration changed that a page shows.
    pub fn config_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = &self.auto_mode {
            panel.update(cx, |panel, cx| panel.section_changed(window, cx));
        }
        if let Some(panel) = &self.command_rules {
            panel.update(cx, |panel, cx| panel.read(cx));
        }
        if let Some(panel) = &self.ultracode {
            panel.update(cx, |panel, cx| panel.read(window, cx));
        }
        if let Some(panel) = &self.general {
            panel.update(cx, |panel, cx| panel.section_changed(cx));
        }
        if let Some(page) = &self.context {
            page.update(cx, |page, cx| page.section_changed(cx));
        }
        if let Some(panel) = &self.storage {
            panel.update(cx, |panel, cx| panel.section_changed(cx));
        }
        self.notifications.update(cx, |panel, cx| panel.section_changed(cx));
    }

    /// What the core tells a page without being asked.
    pub fn told(&mut self, notification: &RpcNotification, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.phone.as_ref().filter(|_| notification.method.starts_with("reach/")) {
            panel.update(cx, |panel, cx| panel.told(notification, window, cx));
        }
        if let Some(panel) = self.storage.as_ref().filter(|_| notification.method.starts_with("storage/")) {
            panel.update(cx, |panel, cx| panel.told(notification, cx));
        }
        if let Some(panel) = self.command_rules.as_ref().filter(|_| notification.method == GRANTS_CHANGED) {
            panel.update(cx, |panel, cx| panel.read_saved(cx));
        }
        if let Some(panel) = self.memory.as_ref().filter(|_| notification.method == memory::CHANGED) {
            panel.update(cx, |panel, cx| panel.read(cx));
        }
        if notification.method == hooks::CHANGED {
            self.hooks.update(cx, |hooks, cx| hooks.changed(cx));
        }
    }

    /// News of the core may have been missed.
    pub fn reread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = &self.phone {
            panel.update(cx, |panel, cx| panel.reread(window, cx));
        }
        if let Some(panel) = &self.storage {
            panel.update(cx, |panel, cx| panel.reread(cx));
        }
        if let Some(panel) = &self.command_rules {
            panel.update(cx, |panel, cx| panel.read_saved(cx));
        }
        if let Some(panel) = &self.memory {
            panel.update(cx, |panel, cx| panel.read(cx));
        }
        self.hooks.update(cx, |hooks, cx| hooks.changed(cx));
    }

    /// The project of the conversation that the window shows, and all that there are.
    pub fn set_work(&mut self, project: Option<String>, projects: Rc<Vec<String>>, cx: &mut Context<Self>) {
        self.work = (project.clone(), projects.clone());
        if let Some(page) = &self.extensions {
            page.update(cx, |page, cx| page.set_work(project, projects, cx));
        }
    }

    fn extensions(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<ExtensionsPage> {
        if let Some(page) = &self.extensions {
            return page.clone();
        }
        let (lists, hooks, scroll) = (self.lists.clone(), self.hooks.clone(), self.scroll.clone());
        let page = cx.new(|cx| ExtensionsPage::new(lists, hooks, scroll, window, cx));
        let (project, projects) = self.work.clone();
        page.update(cx, |page, cx| page.set_work(project, projects, cx));
        self.extensions.insert(page).clone()
    }

    pub fn show_hooks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Category::Extensions, cx);
        self.extensions(window, cx).update(cx, |page, cx| page.turn(List::Hooks, cx));
    }

    /// The line of the program that shows the pages of documents.
    pub fn show_office(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Category::Extensions, cx);
        self.extensions(window, cx).update(cx, |page, cx| page.show_office(window, cx));
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        self.models = (models.clone(), names.clone());
        if let Some(page) = &self.instructions {
            page.update(cx, |page, cx| page.set_models(models.clone(), names.clone(), cx));
        }
        if let Some(panel) = &self.agents {
            panel.update(cx, |panel, cx| panel.set_models(models.clone(), names.clone(), cx));
        }
        if let Some(panel) = &self.ultracode {
            panel.update(cx, |panel, cx| panel.set_models(models.clone(), names.clone(), cx));
        }
        if let Some(page) = &self.context {
            page.update(cx, |page, cx| page.set_models(models.clone(), names.clone(), cx));
        }
        if let Some(panel) = &self.auto_mode {
            panel.update(cx, |panel, cx| panel.set_models(models, names, cx));
        }
    }

    /// A panel asks for the models, or for the providers' page.
    fn follow<P: EventEmitter<PickerEvent> + 'static>(panel: &Entity<P>, cx: &mut Context<Self>) {
        cx.subscribe(panel, |this, _, event: &PickerEvent, cx| match event {
            PickerEvent::Providers => this.show(Category::Providers, cx),
            PickerEvent::Opened => cx.emit(PickerEvent::Opened),
            PickerEvent::Picked(_) | PickerEvent::Unset | PickerEvent::Default(_) => {}
        })
        .detach();
    }

    fn instructions(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InstructionsPage> {
        if let Some(page) = &self.instructions {
            return page.clone();
        }
        let (core, scroll) = (self.core.clone(), self.scroll.clone());
        let page = cx.new(|cx| InstructionsPage::new(core, scroll, window, cx));
        Self::follow(&page, cx);
        let (models, names) = self.models.clone();
        page.update(cx, |page, cx| page.set_models(models, names, cx));
        self.instructions.insert(page).clone()
    }

    fn auto_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<AutoModePanel> {
        if let Some(panel) = &self.auto_mode {
            return panel.clone();
        }
        let core = self.core.clone();
        let panel = cx.new(|cx| AutoModePanel::new(core, window, cx));
        Self::follow(&panel, cx);
        let (models, names) = self.models.clone();
        panel.update(cx, |panel, cx| panel.set_models(models, names, cx));
        self.auto_mode.insert(panel).clone()
    }

    fn memory(&mut self, cx: &mut Context<Self>) -> Entity<MemoryPanel> {
        let core = self.core.clone();
        self.memory.get_or_insert_with(|| cx.new(|cx| MemoryPanel::new(core, cx))).clone()
    }

    fn local_models(&mut self, cx: &mut Context<Self>) -> Entity<LocalModelsPanel> {
        let core = self.core.clone();
        self.local_models.get_or_insert_with(|| cx.new(|cx| LocalModelsPanel::new(core, cx))).clone()
    }

    fn command_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<CommandRulesPanel> {
        let (core, scroll) = (self.core.clone(), self.scroll.clone());
        self.command_rules.get_or_insert_with(|| cx.new(|cx| CommandRulesPanel::new(core, scroll, window, cx))).clone()
    }

    /// Shows a rule that forbids a command, for whoever comes from the card of a call that it blocked.
    pub fn show_command_rule(&mut self, rule: String, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Category::Commands, cx);
        self.command_rules(window, cx).update(cx, |panel, cx| panel.show_rule(rule, cx));
    }

    fn ultracode(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<UltracodePanel> {
        if let Some(panel) = &self.ultracode {
            return panel.clone();
        }
        let core = self.core.clone();
        let place = Place::new(self.scroll.clone());
        let panel = cx.new(|cx| UltracodePanel::new(core, place, window, cx));
        Self::follow(&panel, cx);
        let (models, names) = self.models.clone();
        panel.update(cx, |panel, cx| panel.set_models(models, names, cx));
        self.ultracode.insert(panel).clone()
    }

    fn agents(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<AgentsPanel> {
        if let Some(panel) = &self.agents {
            return panel.clone();
        }
        let (core, lists) = (self.core.clone(), self.lists.clone());
        let place = Place::new(self.scroll.clone());
        let panel = cx.new(|cx| AgentsPanel::new(core, lists, place, window, cx));
        Self::follow(&panel, cx);
        let (models, names) = self.models.clone();
        panel.update(cx, |panel, cx| panel.set_models(models, names, cx));
        self.agents.insert(panel).clone()
    }

    fn general(&mut self, cx: &mut Context<Self>) -> Entity<GeneralPanel> {
        let core = self.core.clone();
        self.general.get_or_insert_with(|| cx.new(|cx| GeneralPanel::new(core, cx))).clone()
    }

    fn context(&mut self, cx: &mut Context<Self>) -> Entity<ContextPage> {
        if let Some(page) = &self.context {
            return page.clone();
        }
        let core = self.core.clone();
        let page = cx.new(|cx| ContextPage::new(core, cx));
        let (models, names) = self.models.clone();
        page.update(cx, |page, cx| page.set_models(models, names, cx));
        self.context.insert(page).clone()
    }

    fn browser(&mut self, cx: &mut Context<Self>) -> Entity<BrowserPage> {
        let core = self.core.clone();
        self.browser.get_or_insert_with(|| cx.new(|cx| BrowserPage::new(core, cx))).clone()
    }

    fn usage(&mut self, cx: &mut Context<Self>) -> Entity<UsagePage> {
        if let Some(page) = &self.usage {
            return page.clone();
        }
        let (core, scroll) = (self.core.clone(), self.scroll.clone());
        let page = cx.new(|cx| UsagePage::new(core, scroll, cx));
        Self::follow(&page, cx);
        self.usage.insert(page).clone()
    }

    /// Shows how much of the limits is left, for whoever comes because one is reached.
    /// The instructions: the ones that every model gets, or those of one model.
    pub fn show_instructions(&mut self, per_model: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.instructions(window, cx).update(cx, |page, cx| page.open_tab(per_model, cx));
        self.show(Category::Instructions, cx);
    }

    pub fn show_limits(&mut self, cx: &mut Context<Self>) {
        self.show(Category::Usage, cx);
        if let Some(page) = &self.usage {
            page.update(cx, |page, cx| page.show_limits(cx));
        }
    }

    fn checkup(&mut self, cx: &mut Context<Self>) -> Entity<Checkup> {
        if let Some(checkup) = &self.checkup {
            return checkup.clone();
        }
        let core = self.core.clone();
        let checkup = cx.new(|cx| Checkup::new(core, cx));
        // A problem leads to the page where something can be done about it.
        cx.subscribe(&checkup, |this, _, page: &Category, cx| this.show(*page, cx)).detach();
        self.checkup.insert(checkup).clone()
    }

    fn phone(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<PhonePanel> {
        let core = self.core.clone();
        self.phone.get_or_insert_with(|| cx.new(|cx| PhonePanel::new(core, window, cx))).clone()
    }

    fn storage(&mut self, cx: &mut Context<Self>) -> Entity<StoragePanel> {
        let (core, place) = (self.core.clone(), Place::new(self.scroll.clone()));
        self.storage.get_or_insert_with(|| cx.new(|cx| StoragePanel::new(core, place, cx))).clone()
    }

    pub fn show(&mut self, category: Category, cx: &mut Context<Self>) {
        // Another page begins at its top.
        if self.category != category {
            self.scroll.set_offset(Point::default());
            self.left(cx);
        }
        self.refocus = true;
        self.category = category;
        if let Some(at) = self.listed(cx).iter().position(|(listed, _)| *listed == category) {
            self.list.scroll_to_item(at);
        }
        if let (Category::Instructions, Some(page)) = (category, &self.instructions) {
            page.update(cx, |page, cx| page.shown(cx));
        }
        if let (Category::General, Some(panel)) = (category, &self.general) {
            panel.update(cx, |panel, cx| panel.shown(cx));
        }
        if let (Category::Context, Some(page)) = (category, &self.context) {
            page.update(cx, |page, cx| page.shown(cx));
        }
        if let (Category::Commands, Some(panel)) = (category, &self.command_rules) {
            panel.update(cx, |panel, cx| panel.shown(cx));
        }
        if let (Category::Browser, Some(page)) = (category, &self.browser) {
            page.update(cx, |page, cx| page.shown(cx));
        }
        if let (Category::Dictation, Some(_)) = (category, &self.dictation) {
            Dictation::shared(cx).update(cx, Dictation::read);
        }
        if let (Category::Agents, Some(panel)) = (category, &self.agents) {
            panel.update(cx, |panel, cx| panel.shown(cx));
        }
        if let (Category::Ultracode, Some(panel)) = (category, &self.ultracode) {
            panel.update(cx, |panel, cx| panel.shown(cx));
        }
        if let (Category::Phone, Some(panel)) = (category, &self.phone) {
            panel.update(cx, |panel, cx| panel.shown(cx));
        }
        if let (Category::Usage, Some(page)) = (category, &self.usage) {
            page.update(cx, |page, cx| page.shown(cx));
        }
        if let (Category::Extensions, Some(page)) = (category, &self.extensions) {
            page.update(cx, |page, cx| page.shown(cx));
        }
        if let (Category::Storage, Some(panel)) = (category, &self.storage) {
            panel.update(cx, |panel, cx| panel.shown(cx));
        }
        cx.notify();
    }

    /// Settings comes back on the screen, with the page that was shown last.
    pub fn entered(&mut self, cx: &mut Context<Self>) {
        self.show(self.category, cx);
    }

    /// The page that is shown goes off the screen, or Settings does.
    pub fn left(&mut self, cx: &mut Context<Self>) {
        if let (Category::Phone, Some(panel)) = (self.category, &self.phone) {
            panel.update(cx, |panel, cx| panel.left(cx));
        }
        if let (Category::Commands, Some(panel)) = (self.category, &self.command_rules) {
            panel.update(cx, |panel, _| panel.left());
        }
        if let (Category::LocalModels, Some(panel)) = (self.category, &self.local_models) {
            panel.update(cx, |panel, _| panel.left());
        }
        if let (Category::Extensions, Some(page)) = (self.category, &self.extensions) {
            page.update(cx, |page, cx| page.left(cx));
        }
        if let (Category::Storage, Some(panel)) = (self.category, &self.storage) {
            panel.update(cx, |panel, _| panel.left());
        }
    }

    /// The pages in the list, and whether one begins a block. The one that is open stays while the connection comes back.
    fn listed(&self, cx: &App) -> Vec<(Category, bool)> {
        let there = |category: &Category| *category == self.category || category.is_there(cx);
        let blocks = BLOCKS.iter().enumerate();
        blocks.flat_map(|(at, block)| block.iter().copied().filter(there).enumerate().map(move |(n, page)| (page, at > 0 && n == 0))).collect()
    }

    fn rail(&self, app: &AppTheme, cx: &Context<Self>) -> impl IntoElement + use<> {
        // Each page is a child of the list itself, so that the list can be moved to the one that is open.
        let pages = self.listed(cx).into_iter().map(|(page, begins)| self.entry(page, app, cx).when(begins, |row| row.mt(px(8.))));
        let pages: Vec<_> = pages.collect();
        // A low window has no room for all of them. One that is moved into sight keeps off the window's edge.
        let list = v_flex().id("settings-rail").size_full().px(px(16.)).py(px(8.)).gap(px(4.)).overflow_y_scroll().track_scroll(&self.list);
        let rail = v_flex().w(px(240.)).h_full().flex_none().py(px(8.)).border_r_1().border_color(app.border_muted).bg(app.window_band);
        rail.child(list.children(pages))
    }

    fn entry(&self, category: Category, app: &AppTheme, cx: &Context<Self>) -> Stateful<Div> {
        let active = category == self.category;
        h_flex()
            .id(category.label())
            .w_full()
            .flex_none()
            .min_h(px(32.))
            .gap(px(10.))
            .px(px(10.))
            .py(px(4.))
            .rounded(app.radius_lg)
            .cursor_pointer()
            .text_size(app.font_body)
            .when(active, |row| row.bg(app.pressed).text_color(app.text).font_weight(fonts::LABEL))
            .when(!active, |row| row.text_color(app.text_soft).hover(|style| style.bg(app.hover).text_color(app.text)))
            .child(Icon::new(category.icon()).size(px(16.)).text_color(if active { app.icon } else { app.text_soft }))
            .child(t(cx, category.label()))
            .on_click(cx.listener(move |this, _, _, cx| this.show(category, cx)))
    }

    fn appearance(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        appearance_tiles(app, cx).into_any_element()
    }

    /// How a conversation looks: how wide its text runs, and the dots beside it that stand for the person's messages.
    fn of_conversations(app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let rail = Switch::new("message-list").checked(!Prefs::get(cx).hide_message_rail).on_click(cx.listener(|_, on: &bool, _, cx| {
            Prefs::update(cx, |prefs| prefs.hide_message_rail = !on);
            cx.notify();
        }));
        let (title, help) = prompt_rail::SETTING;
        let rail = widgets::setting(t(cx, title), Some(t(cx, help)), rail, true, app);
        widgets::card(vec![conversation_width::setting(app, cx), rail], app)
    }

    fn about(&mut self, app: &AppTheme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let core_version = self.core.as_ref().map(|core| core.client.server().server_version).filter(|version| !version.is_empty());
        let mut rows = vec![
            widgets::row(
                t(cx, "Core"),
                vec![],
                Some(
                    core_version
                        .map(|version| SharedString::from(format!("{} {version}", t(cx, settings_words::VERSION))))
                        .unwrap_or_else(|| t(cx, settings_words::NOT_CONNECTED)),
                ),
                vec![],
                false,
                app,
            )
            .into_any_element(),
        ];
        let write = widgets::action("about-feedback", t(cx, "Create issue"), widgets::Look::Plain, true, app);
        let write = write.on_click(|_, _, cx| cx.open_url(ISSUES)).into_any_element();
        rows.push(widgets::row_with(t(cx, "Feedback"), vec![], [], vec![write], false, app).into_any_element());
        let (folder, detail) = &*LICENCES;
        let gecko = gecko_settings::whose(app, cx);
        rows.push(
            widgets::row_with(
                t(cx, "Licenses"),
                vec![],
                detail.iter().cloned().map(fact),
                folder
                    .clone()
                    .map(|path| {
                        widgets::action("about-licences", t(cx, "Open folder"), widgets::Look::Plain, true, app)
                            .on_click(move |_, _, cx| cx.reveal_path(&path))
                            .into_any_element()
                    })
                    .into_iter()
                    .collect(),
                gecko.is_none(),
                app,
            )
            .into_any_element(),
        );
        rows.extend(gecko);
        let updates = self.updates.get_or_insert_with(|| cx.new(|cx| UpdatesPanel::new(window, cx))).clone();
        let checkup = self.checkup(cx);
        // The page title already says About: the rows sit on their card alone.
        let page = v_flex().w_full().gap(px(24.)).child(updates).child(checkup);
        page.children(own_folders::group(app, cx)).child(widgets::card(rows, app)).into_any_element()
    }
}

/// Where people write what is missing or broken.
const ISSUES: &str = "https://github.com/115dkk/Coy/issues/new";

/// Where the licences are: an archive's `licenses` folder beside the program (release.yml packs `LICENSE` and the crate
/// notice there), else the repository's `LICENSES/` with the desktop's and the core's crate notices.
/// Asked once: the page is drawn often.
#[allow(clippy::disallowed_methods, reason = "asked once, of the program's own folder")]
static LICENCES: LazyLock<(Option<PathBuf>, [SharedString; 2])> = LazyLock::new(|| {
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join("licenses")));
    match beside.filter(|dir| dir.is_dir()) {
        Some(dir) => (Some(dir.clone()), [dir.display().to_string().into(), "LICENSE, rust-crates-NOTICE.txt".into()]),
        None => (None, ["LICENSES/".into(), "rust-crates-desktop-NOTICE.txt, rust-crates-NOTICE.txt".into()]),
    }
});

/// The three Appearance tiles; choosing one saves it and applies it at once (Settings and the wizard share them).
pub fn appearance_tiles(app: &AppTheme, cx: &mut App) -> Div {
    let current = Prefs::get(cx).appearance;
    let tiles = APPEARANCES.map(|(appearance, label)| {
        let selected = appearance == current;
        let (band, sheet, ink) = match appearance {
            Appearance::Dark => (gpui_kit::rgb(0x1a1a1c), gpui_kit::rgb(0x222225), gpui_kit::rgb(0xe6e6e6)),
            Appearance::Light => (gpui_kit::rgb(0xf3f3f3), gpui_kit::rgb(0xffffff), gpui_kit::rgb(0x1f1f1f)),
            Appearance::System => (gpui_kit::rgb(0x1a1a1c), gpui_kit::rgb(0xffffff), gpui_kit::rgb(0x8a8a8a)),
        };
        let thumb = h_flex()
            .w_full()
            .h(px(72.))
            .rounded(app.radius_lg)
            .overflow_hidden()
            .border_1()
            .border_color(if selected { app.text } else { app.border_muted })
            .child(div().w(px(28.)).h_full().bg(band))
            .child(
                v_flex()
                    .flex_1()
                    .h_full()
                    .bg(sheet)
                    .p(px(10.))
                    .gap(px(6.))
                    .child(div().w(px(48.)).h(px(6.)).rounded_full().bg(ink))
                    .child(div().w(px(72.)).h(px(6.)).rounded_full().bg(ink).opacity(0.5)),
            );
        v_flex()
            .id(label)
            .w(px(150.))
            .gap(px(8.))
            .p(px(6.))
            .rounded(app.radius_xl)
            .cursor_pointer()
            .when(selected, |tile| tile.bg(app.pressed))
            .when(!selected, |tile| tile.hover(|style| style.bg(app.hover)))
            .child(thumb)
            .child(div().text_size(app.font_ui).text_color(app.text).when(selected, |label| label.font_weight(fonts::LABEL)).child(t(cx, label)))
            .on_click(move |_, window, cx| {
                Prefs::update(cx, |prefs| prefs.appearance = appearance);
                theme::apply(theme::mode_for(appearance, window.appearance()), cx);
            })
    });
    v_flex().gap(px(12.)).child(h_flex().gap(px(12.)).children(tiles))
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        if std::mem::take(&mut self.refocus) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let body: AnyElement = match self.category {
            Category::General => self.general(cx).into_any_element(),
            Category::Context => self.context(cx).into_any_element(),
            Category::Browser => self.browser(cx).into_any_element(),
            Category::Dictation => self.dictation.get_or_insert_with(|| cx.new(|cx| dictation::Section::new(window, cx))).clone().into_any_element(),
            Category::Providers => self.providers.clone().into_any_element(),
            Category::LocalModels => self.local_models(cx).into_any_element(),
            Category::Usage => self.usage(cx).into_any_element(),
            Category::Instructions => self.instructions(window, cx).into_any_element(),
            Category::Memory => self.memory(cx).into_any_element(),
            Category::AutoMode => self.auto_mode(window, cx).into_any_element(),
            Category::Commands => self.command_rules(window, cx).into_any_element(),
            Category::Ultracode => self.ultracode(window, cx).into_any_element(),
            Category::Phone => self.phone(window, cx).into_any_element(),
            Category::Mcp => {
                let core = self.core.clone();
                self.mcp.get_or_insert_with(|| cx.new(|_| McpPanel::new(core))).clone().into_any_element()
            }
            Category::Agents => self.agents(window, cx).into_any_element(),
            Category::Extensions => self.extensions(window, cx).into_any_element(),
            Category::Notifications => self.notifications.clone().into_any_element(),
            Category::Appearance => v_flex()
                .gap(px(16.))
                .child(div().text_size(app.font_body).font_weight(fonts::TITLE).text_color(app.text).child(t(cx, "Choose an appearance")))
                .child(self.appearance(&app, cx))
                .child(Self::of_conversations(&app, cx))
                .child(div().pt(px(16.)).child(self.fonts.get_or_insert_with(|| cx.new(|cx| FontsPanel::new(window, cx))).clone()))
                .into_any_element(),
            Category::Storage => self.storage(cx).into_any_element(),
            Category::About => self.about(&app, window, cx),
        };
        // A long list there scrolls by itself, below what can be done with it.
        let fills = self.category == Category::Storage && self.storage.as_ref().is_some_and(|panel| panel.read(cx).fills());
        h_flex().size_full().min_h_0().child(self.rail(&app, cx)).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(app.bg_base)
                .child(
                    h_flex().h(px(64.)).flex_none().pl(px(40.)).pr(px(20.)).child(
                        div()
                            .text_size(app.font_page_title)
                            .line_height(app.line_page_title)
                            .font_weight(fonts::TITLE)
                            .text_color(app.text)
                            .child(t(cx, self.category.label())),
                    ),
                )
                .child(
                    div()
                        .id("settings-body")
                        .track_focus(&self.focus)
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .child(v_flex().w_full().max_w(px(860.)).when(fills, |page| page.h_full()).pt(px(8.)).px(px(40.)).pb(px(40.)).child(body)),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use coy_presentation::settings::{CATEGORIES, words};
    use gpui_kit::{ScrollHandle, point, px};

    use super::{APPEARANCES, BLOCKS, Category, Place};
    use crate::import_gate::Appearance;
    use crate::strings::tests::untranslated;

    #[test]
    fn an_answer_moves_the_page_only_once_its_panel_is_drawn() {
        let scroll = ScrollHandle::new();
        let mut place = Place::new(scroll.clone());
        let at = |y: f32| point(px(0.), px(y));
        scroll.set_offset(at(-300.));
        place.open();
        place.drawn();
        assert_eq!(scroll.offset(), at(0.), "what is opened begins at its top");
        // Another page is on the screen, and scrolled, when the answer comes.
        scroll.set_offset(at(-80.));
        place.go_on();
        assert_eq!(scroll.offset(), at(-80.), "the answer leaves that page alone");
        place.drawn();
        assert_eq!(scroll.offset(), at(0.));
        scroll.set_offset(at(-50.));
        place.close();
        place.drawn();
        assert_eq!(scroll.offset(), at(-300.), "the list is where it was");
        scroll.set_offset(at(-10.));
        place.drawn();
        assert_eq!(scroll.offset(), at(-10.), "and stays where the person moves it");
        // From the list to something else before the list was drawn again.
        place.close();
        place.open();
        place.close();
        place.drawn();
        assert_eq!(scroll.offset(), at(-300.));
    }

    /// By subject, and no page twice.
    #[test]
    fn the_pages_stand_in_five_blocks() {
        let labels = BLOCKS.map(|block| block.iter().map(|category| category.label()).collect::<Vec<_>>());
        let expected: [&[&str]; 5] = [
            &["General", "Appearance", "Notifications", "Phone"],
            &["Providers", "Local models", "Usage"],
            &["Context", "Instructions", "Memory", "Agents", "Ultracode"],
            &["Auto mode", "Commands", "Browser", "MCP", "Skills and plugins", "Dictation"],
            &["Settings: Storage", "About"],
        ];
        assert_eq!(labels, expected.map(<[&str]>::to_vec));
        let (all, icons) = (BLOCKS.concat(), BLOCKS.concat().into_iter().map(|category| format!("{:?}", category.icon())));
        assert_eq!(icons.collect::<std::collections::HashSet<_>>().len(), all.len(), "no icon stands for two pages");
        assert_eq!(APPEARANCES.map(|(appearance, _)| appearance), [Appearance::System, Appearance::Dark, Appearance::Light]);
    }
    /// The phone has the same pages in the same order, without those whose settings the core does not know. It has the skills and the plugins apart.
    #[test]
    fn the_phone_follows_the_order_of_the_desktop() {
        let desktop: Vec<_> = BLOCKS.concat().into_iter().map(Category::label).collect();
        let on_desktop = |title| if [words::SKILLS, words::PLUGINS].contains(&title) { Category::Extensions.label() } else { title };
        let places = CATEGORIES.map(|(id, title)| desktop.iter().position(|label| *label == on_desktop(title)).unwrap_or_else(|| panic!("{id}")));
        assert!(places.is_sorted(), "{places:?}");
        assert_eq!(places.iter().collect::<std::collections::HashSet<_>>().len() + 1, places.len(), "only the two that the desktop has on one page");
    }

    #[test]
    fn the_names_of_the_pages_are_in_the_catalogs() {
        // Some languages write these like English.
        let same = ["MCP", "Ultracode", "Usage", "Browser", "Agents", "General", "Notifications", "Instructions"];
        let labels = BLOCKS.concat().into_iter().map(Category::label).filter(|label| !same.contains(label));
        assert_eq!(untranslated(labels), [""; 0]);
    }
}
