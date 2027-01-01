//! Settings, General: what belongs to the person or to the program as a whole and has no subject of its own (docs/adr/0065). What Coy knows of the
//! person (`about_you.rs`), whether the computer stays awake while Coy works on it, what closing the window does (`standby.rs`), the command `coy` in
//! a terminal (`terminal_command.rs`), the way to bring conversations over from other apps (`import_talks.rs`), and the proxy (`network.rs`).

use gpui_kit::component::switch::Switch;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::about_you::AboutYou;
use crate::awake;
use crate::connection::Core;
use crate::import_talks;
use crate::network::NetworkGroup;
use crate::prefs::Prefs;
use crate::settings::follow_agent_section;
use crate::standby;
use crate::strings::t;
use crate::terminal_command::TerminalCommand;
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

pub struct GeneralPanel {
    core: Option<Core>,
    /// Made when the page is first drawn.
    about: Option<Entity<AboutYou>>,
    /// Where Coy is installed.
    terminal: Option<Entity<TerminalCommand>>,
    /// Made when the page is first drawn.
    network: Option<Entity<NetworkGroup>>,
    /// Hears when another window, or an agent that sets Coy up, has changed the proxy.
    following: Option<Task<()>>,
}

impl GeneralPanel {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        standby::follow(cx).into_iter().for_each(Subscription::detach);
        let terminal = TerminalCommand::of_this_installation(cx);
        // Whether it has anything to show is asked here.
        terminal.iter().for_each(|terminal| cx.observe(terminal, |_, _, cx| cx.notify()).detach());
        let mut panel = GeneralPanel { core: None, about: None, terminal, network: None, following: None };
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
        self.following = core.as_ref().map(|core| {
            follow_agent_section(core, cx, |panel: &mut Self, cx| {
                if let Some(network) = &panel.network {
                    network.update(cx, |network, cx| network.read_again(cx));
                }
            })
        });
        self.core = core;
        cx.notify();
    }

    pub fn section_changed(&mut self, cx: &mut Context<Self>) {
        self.read_about(cx);
    }

    fn read_about(&mut self, cx: &mut Context<Self>) {
        if let Some(about) = &self.about {
            about.update(cx, |about, cx| about.read_again(cx));
        }
    }

    /// The page comes on the screen. The core tells nobody when an agent changed one of these by a tool.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        if let Some(network) = &self.network {
            network.update(cx, |network, cx| network.shown(cx));
        }
        standby::read_again(cx);
        self.read_about(cx);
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
        let import = widgets::button("import-talks", t(cx, "Import…"), Look::Plain, self.core.is_some(), &app).role(Role::Button);
        let import = import.when(self.core.is_some(), |button| button.on_click(|_, window, cx| import_talks::open(window, cx)));
        let import = widgets::wrapping_setting(t(cx, import_talks::FROM_OTHER_APPS), import_talks::apps(cx), import, true, &app);
        let core = self.core.clone();
        let about = self.about.get_or_insert_with(|| cx.new(|cx| AboutYou::new(core.clone(), window, cx))).clone();
        let network = self.network.get_or_insert_with(|| cx.new(|cx| NetworkGroup::new(core, None, false, window, cx))).clone();
        v_flex()
            .w_full()
            .gap(px(24.))
            .child(about)
            .child(widgets::card(vec![awake], &app))
            .children(standby::group(&app, cx))
            .children(self.terminal.clone().filter(|terminal| terminal.read(cx).is_there()))
            .child(widgets::card(vec![import], &app))
            .child(network)
    }
}
