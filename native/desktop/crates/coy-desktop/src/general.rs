//! Settings, General: what holds for the whole program. What Coy knows of the person (`about_you.rs`), whether the computer stays awake
//! while Coy works on it, what closing the window does (`standby.rs`), the proxy (`network.rs`) and the shell (`command_shell.rs`), dictation
//! (`dictation/section.rs`), whether dots beside a conversation stand for the person's messages, the way to bring conversations over from other apps (`import_talks.rs`), whether page tabs open the web and what is stored there, what becomes of
//! the provider's cache (`prompt_cache.rs`), how large a context is (`context_settings.rs`), whether the core compacts a conversation by itself, and how long
//! it keeps sessions (`retention.rs`). To compact is to put a summary in place of what was said, so a person who wants to choose the
//! moment switches it off and compacts from the composer's context button.

use coy_presentation::settings::words as settings_words;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::{ProtocolClient, StoreChange};
use mixdog_protocol::SectionName;
use serde_json::{Value, json};

use crate::about_you::AboutYou;
use crate::account::error_text;
use crate::agents_browser::{self, AgentsBrowser};
use crate::awake;
use crate::command_shell::{self, ShellGroup};
use crate::confirm::{self, Question};
use crate::connection::Core;
use crate::context_settings::ContextSizes;
use crate::dictation::{self, Dictation};
use crate::gecko_settings;
use crate::import_talks;
use crate::model_picker::{Models, Names};
use crate::network::NetworkGroup;
use crate::own_browsers::{self, OwnBrowsers};
use crate::prefs::Prefs;
use crate::prompt_cache::CacheGroup;
use crate::prompt_rail;
use crate::retention::SessionsGroup;
use crate::sign_ins::SignIns;
use crate::standby;
use crate::strings::t;
use crate::task_folder::list::TaskFolders;
use crate::terminal_command::TerminalCommand;
use crate::theme::AppTheme;
use crate::when_stopped;
use crate::widgets::{self, Look};
use crate::workbench::page::{self, gecko::Gecko};

/// The switches of the core's compaction settings: the field, the title and what it does. Both are on when they were never set.
use coy_presentation::settings::profile::COMPACTION;

/// Whether the page tab opens the web: the title and what it does.
const WEB: (&str, &str) = ("Open websites in page tabs", "Some sites do not work there yet. When off, websites open in your browser.");

/// What clears it: the title, what goes, the button, and the question before it.
const CLEAR: (&str, &str, &str) =
    ("Cookies and site data", "Removes sign-ins and all else that pages have stored in page tabs. Open pages are loaded again.", "Clear");
const CLEAR_QUESTION: (&str, &str) = ("Clear cookies and site data", "You will be signed out of the sites and apps that you have opened in page tabs.");

/// How it stands with what pages have stored.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SiteData {
    Kept,
    Goes,
    Gone,
}

pub struct GeneralPanel {
    core: Option<Core>,
    data: SiteData,
    /// What agents do with pages, and what theirs have stored.
    agents: Entity<AgentsBrowser>,
    /// `config/getCompactionSettings`; `None` until it was read.
    compaction: Option<Value>,
    error: Option<SharedString>,
    cache: Entity<CacheGroup>,
    sizes: Entity<ContextSizes>,
    /// Made when the page is first drawn.
    about: Option<Entity<AboutYou>>,
    /// Made when the page is first drawn.
    network: Option<Entity<NetworkGroup>>,
    /// Made when the page is first drawn, where the core goes by it.
    shell: Option<Entity<ShellGroup>>,
    /// Where Coy is installed.
    terminal: Option<Entity<TerminalCommand>>,
    /// Made when the page is first drawn.
    dictation: Option<Entity<dictation::Section>>,
    /// Somebody was led to it before that.
    to_dictation: bool,
    scroll: ScrollHandle,
    /// Made when the page is first drawn, where there are page tabs.
    sign_ins: Option<Entity<SignIns>>,
    /// Made when the page is first drawn.
    sessions: Option<Entity<SessionsGroup>>,
    folders: Entity<TaskFolders>,
    /// Hears when another window, or an agent that sets Coy up, has changed the proxy or the shell.
    following: Option<Task<()>>,
}

impl GeneralPanel {
    pub fn new(core: Option<Core>, scroll: ScrollHandle, cx: &mut Context<Self>) -> Self {
        let cache = cx.new(|cx| CacheGroup::new(None, cx));
        cx.observe(&cache, |_, _, cx| cx.notify()).detach();
        standby::follow(cx).into_iter().for_each(Subscription::detach);
        let gecko = Gecko::shared(cx);
        cx.observe(&gecko, |_, _, cx| cx.notify()).detach();
        let own = OwnBrowsers::shared(cx);
        cx.observe(&own, |_, _, cx| cx.notify()).detach();
        // The sites that open with Gecko are among them.
        cx.observe_global::<Prefs>(|_, cx| cx.notify()).detach();
        let sizes = cx.new(|cx| ContextSizes::new(None, cx));
        let folders = cx.new(|cx| TaskFolders::new(None, cx));
        let agents = cx.new(|cx| AgentsBrowser::new(None, cx));
        cx.observe(&agents, |panel, agents, cx| {
            // What was taken over from Firefox for them went with the rest.
            if agents.read(cx).is_cleared() {
                panel.read_sign_ins(cx);
            }
            cx.notify();
        })
        .detach();
        let terminal = TerminalCommand::of_this_installation(cx);
        // Whether it has anything to show is asked here.
        terminal.iter().for_each(|terminal| cx.observe(terminal, |_, _, cx| cx.notify()).detach());
        let (about, network, shell, sign_ins, sessions) = (None, None, None, None, None);
        let mut panel = GeneralPanel {
            core: None,
            data: SiteData::Kept,
            agents,
            compaction: None,
            error: None,
            cache,
            sizes,
            about,
            network,
            shell,
            terminal,
            dictation: None,
            to_dictation: false,
            scroll,
            sign_ins,
            sessions,
            folders,
            following: None,
        };
        panel.set_core(core, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        if let Some(about) = &self.about {
            about.update(cx, |about, cx| about.set_core(core.clone(), cx));
        }
        if let Some(network) = &self.network {
            network.update(cx, |network, cx| network.set_core(core.clone(), cx));
        }
        if let Some(shell) = &self.shell {
            shell.update(cx, |shell, cx| shell.set_core(core.clone(), cx));
        }
        if let Some(sign_ins) = &self.sign_ins {
            sign_ins.update(cx, |sign_ins, cx| sign_ins.set_core(core.clone(), cx));
        }
        if let Some(sessions) = &self.sessions {
            sessions.update(cx, |sessions, cx| sessions.set_core(core.clone(), cx));
        }
        self.cache.update(cx, |cache, cx| cache.set_core(core.clone(), cx));
        self.sizes.update(cx, |sizes, cx| sizes.set_core(core.clone(), cx));
        self.folders.update(cx, |folders, cx| folders.set_core(core.clone(), cx));
        self.agents.update(cx, |agents, cx| agents.set_core(core.clone(), cx));
        self.following = core.as_ref().map(|core| Self::follow(core, cx));
        self.core = core;
        self.compaction = None;
        self.compaction(None, cx);
    }

    fn follow(core: &Core, cx: &mut Context<Self>) -> Task<()> {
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
                let told = this.update(cx, |panel, cx| {
                    if let Some(network) = &panel.network {
                        network.update(cx, |network, cx| network.read_again(cx));
                    }
                    if let Some(shell) = &panel.shell {
                        shell.update(cx, |shell, cx| shell.read_again(cx));
                    }
                    panel.agents.update(cx, |agents, cx| agents.read(cx));
                });
                if told.is_err() {
                    break;
                }
            }
        })
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        self.sizes.update(cx, |sizes, cx| sizes.set_models(models, names, cx));
    }

    pub fn section_changed(&mut self, cx: &mut Context<Self>) {
        self.sizes.update(cx, |sizes, cx| sizes.read(cx));
        if let Some(sessions) = &self.sessions {
            sessions.update(cx, |sessions, cx| sessions.read(cx));
        }
        self.read_about(cx);
    }

    fn read_sign_ins(&self, cx: &mut Context<Self>) {
        if let Some(sign_ins) = &self.sign_ins {
            sign_ins.update(cx, |sign_ins, cx| sign_ins.read(cx));
        }
    }

    fn read_about(&mut self, cx: &mut Context<Self>) {
        if let Some(about) = &self.about {
            about.update(cx, |about, cx| about.read_again(cx));
        }
    }

    /// The page comes on the screen. The core tells nobody when an agent changed one of these by a tool.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        if self.data == SiteData::Gone {
            self.data = SiteData::Kept;
        }
        if let Some(network) = &self.network {
            network.update(cx, |network, cx| network.shown(cx));
        }
        if let Some(shell) = &self.shell {
            shell.update(cx, |shell, cx| shell.shown(cx));
        }
        if let Some(sign_ins) = &self.sign_ins {
            sign_ins.update(cx, |sign_ins, cx| sign_ins.shown(cx));
        }
        self.compaction(None, cx);
        standby::read_again(cx);
        self.cache.update(cx, |cache, cx| cache.read(cx));
        self.read_about(cx);
        self.sizes.update(cx, |sizes, cx| sizes.read(cx));
        self.folders.update(cx, |folders, cx| folders.read(cx));
        self.agents.update(cx, |agents, cx| agents.read(cx));
        Dictation::shared(cx).update(cx, Dictation::read);
        // A browser may have been installed since.
        OwnBrowsers::shared(cx).update(cx, OwnBrowsers::read_again);
    }

    /// Brings the part about dictation into view.
    pub fn show_dictation(&mut self, cx: &mut Context<Self>) {
        self.to_dictation = true;
        cx.notify();
    }

    fn clear_site_data(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        page::data_is_cleared(cx);
        (self.data, self.error) = (SiteData::Goes, None);
        let asked = core.spawn(Core::clear_site_data(core.client.clone()));
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                panel.data = SiteData::Kept;
                match answer {
                    Some(Ok(())) => {
                        panel.data = SiteData::Gone;
                        panel.read_sign_ins(cx);
                    }
                    Some(Err(error)) => {
                        log::warn!("the data of sites: {error}");
                        panel.error = Some(error_text(&error).into());
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The page tab: whether it opens the web, the Gecko engine, and what its pages have stored.
    fn page_tab(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let switch = Switch::new("web-in-tab").checked(!Prefs::get(cx).web_in_browser).on_click(cx.listener(|_, on: &bool, _, cx| {
            Prefs::update(cx, |prefs| prefs.web_in_browser = !*on);
            page::open_the_web(*on);
            cx.notify();
        }));
        let (title, help, clear) = CLEAR;
        let ready = self.core.is_some() && self.data != SiteData::Goes;
        let button = widgets::button("clear-site-data", t(cx, clear), Look::Plain, ready, app).when(ready, |button| {
            button.on_click(cx.listener(|_, _, window, cx| {
                let panel = cx.entity().downgrade();
                let (title, about) = CLEAR_QUESTION;
                let question = Question { title: t(cx, title), about: t(cx, about), confirm: t(cx, CLEAR.2), look: ButtonVariant::Danger };
                confirm::ask(question, window, cx, move |_, cx| {
                    let _ = panel.update(cx, |panel, cx| panel.clear_site_data(cx));
                });
            }))
        });
        let said = (self.data == SiteData::Gone).then(|| div().text_size(app.font_meta).text_color(app.text_muted).child(t(cx, "Cleared")));
        let button = h_flex().gap(px(10.)).children(said).child(button);
        let web = widgets::setting(t(cx, WEB.0), Some(t(cx, WEB.1)), switch, false, app);
        let clear = widgets::setting(t(cx, title), Some(t(cx, help)), button, false, app);
        let rows = [web].into_iter().chain(gecko_settings::row(app, cx)).chain([clear]).chain(agents_browser::rows(&self.agents, app, cx)).collect();
        let error = self.agents.read(cx).error.clone().map(|(what, detail)| widgets::error_notice(t(cx, what), Some(detail), app));
        v_flex().w_full().gap(px(12.)).child(widgets::group(t(cx, "Page tab"), None, rows, app)).children(error)
    }

    /// Reads the compaction settings, or writes those that `changed` names. The answer is what holds then.
    fn compaction(&mut self, changed: Option<Value>, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return cx.notify() };
        let writes = changed.is_some();
        let asked = core.spawn(Core::compaction_settings(core.client.clone(), changed));
        self.error = None;
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                match answer {
                    Some(Ok(settings)) => {
                        panel.compaction = Some(settings);
                        // A summary that was chosen for a cache that ends needs Auto-compact.
                        if writes {
                            panel.cache.update(cx, |cache, cx| cache.read(cx));
                        }
                    }
                    Some(Err(error)) => {
                        log::warn!("the compaction settings: {error}");
                        panel.error = Some(error_text(&error).into());
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for GeneralPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let awake = Switch::new("keep-awake").checked(!Prefs::get(cx).sleep_while_working).on_click(cx.listener(|_, on: &bool, _, cx| {
            Prefs::update(cx, |prefs| prefs.sleep_while_working = !on);
            cx.notify();
        }));
        let awake = widgets::setting(t(cx, awake::SETTING), None, awake, true, &app);
        let rail = Switch::new("message-list").checked(!Prefs::get(cx).hide_message_rail).on_click(cx.listener(|_, on: &bool, _, cx| {
            Prefs::update(cx, |prefs| prefs.hide_message_rail = !on);
            cx.notify();
        }));
        let (title, help) = prompt_rail::SETTING;
        let rail = widgets::setting(t(cx, title), Some(t(cx, help)), rail, false, &app);
        let import = widgets::button("import-talks", t(cx, "Import…"), Look::Plain, self.core.is_some(), &app).role(Role::Button);
        let import = import.when(self.core.is_some(), |button| button.on_click(|_, window, cx| import_talks::open(window, cx)));
        let import = widgets::wrapping_setting(t(cx, import_talks::FROM_OTHER_APPS), import_talks::apps(cx), import, true, &app);
        // Without the part that shows pages there is no such tab.
        let web = page::is_offered(cx).then(|| self.page_tab(&app, cx));
        let compaction = COMPACTION.iter().enumerate().map(|(at, (field, title, help))| {
            let on = self.compaction.as_ref().map(|settings| settings[*field] != false);
            // While nothing is compacted automatically, a change of the model does not do it either.
            let idle = at > 0 && self.compaction.as_ref().is_some_and(|settings| settings[COMPACTION[0].0] == false);
            let switch = Switch::new(*field)
                .checked(on.unwrap_or_default())
                .disabled(on.is_none() || idle)
                .on_click(cx.listener(move |this, on: &bool, _, cx| this.compaction(Some(json!({ *field: on })), cx)));
            widgets::setting(t(cx, title), Some(t(cx, help)), switch, at + 1 == COMPACTION.len(), &app)
        });
        let compaction = compaction.collect();
        let core = self.core.clone();
        let about = self.about.get_or_insert_with(|| cx.new(|cx| AboutYou::new(core.clone(), window, cx))).clone();
        let network = self.network.get_or_insert_with(|| cx.new(|cx| NetworkGroup::new(core.clone(), None, false, window, cx))).clone();
        if self.shell.is_none() && command_shell::is_offered() {
            self.shell = Some(cx.new(|cx| ShellGroup::new(core.clone(), window, cx)));
        }
        if self.sign_ins.is_none() && web.is_some() {
            let sign_ins = cx.new(|cx| SignIns::new(core.clone(), window, cx));
            // Whether it has anything to show is asked here.
            cx.observe(&sign_ins, |_, _, cx| cx.notify()).detach();
            self.sign_ins = Some(sign_ins);
        }
        let sign_ins = self.sign_ins.clone().filter(|sign_ins| sign_ins.read(cx).is_there());
        let scroll = self.scroll.clone();
        let dictation = self.dictation.get_or_insert_with(|| cx.new(|cx| dictation::Section::new(scroll, window, cx))).clone();
        if std::mem::take(&mut self.to_dictation) {
            dictation.update(cx, |section, cx| section.is_led_to(cx));
        }
        let sessions = self.sessions.get_or_insert_with(|| cx.new(|cx| SessionsGroup::new(core, window, cx))).clone();
        v_flex()
            .w_full()
            .gap(px(24.))
            .children(self.error.clone().map(|detail| widgets::error_notice(detail, None, &app)))
            .child(about)
            .child(widgets::card(vec![awake], &app))
            .children(standby::group(&app, cx))
            .child(network)
            .children(self.shell.clone())
            .children(self.terminal.clone().filter(|terminal| terminal.read(cx).is_there()))
            .child(dictation)
            .child(widgets::group(t(cx, settings_words::CONVERSATION), None, vec![rail, import], &app))
            .children(web)
            .children(sign_ins)
            .children(own_browsers::settings(&app, cx))
            .children((!self.cache.read(cx).is_empty()).then(|| self.cache.clone()))
            .child(self.sizes.clone())
            .child(widgets::group(t(cx, settings_words::COMPACTION), None, compaction, &app))
            .child(sessions)
            .child(self.folders.clone())
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    use super::{CLEAR, CLEAR_QUESTION, COMPACTION, WEB};

    #[test]
    fn the_switches_are_named_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in COMPACTION.iter().flat_map(|(_, title, help)| [*title, *help]).filter(|text| !text.is_empty()).chain([
            "Compaction",
            "Conversation",
            "Page tab",
            WEB.0,
            WEB.1,
            CLEAR.0,
            CLEAR.1,
            CLEAR.2,
            CLEAR_QUESTION.0,
            CLEAR_QUESTION.1,
            "Cleared",
        ]) {
            assert_ne!(ko.t(text), text);
        }
    }
}
