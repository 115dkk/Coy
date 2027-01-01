//! Settings, Browser: Coy's own, and the person's. In the page tab, whether it opens the web, the Gecko engine (`gecko_settings.rs`), what is stored
//! there and what agents do with pages (`agents_browser.rs`); the sign-ins that come over from Firefox (`sign_ins.rs`); then the browsers that the
//! person uses themselves (`own_browsers.rs`).

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::account::error_text;
use crate::agents_browser::{self, AgentsBrowser};
use crate::confirm::{self, Question};
use crate::connection::Core;
use crate::gecko_settings;
use crate::own_browsers::{self, OwnBrowsers};
use crate::prefs::Prefs;
use crate::settings::follow_agent_section;
use crate::sign_ins::SignIns;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::page::{self, gecko::Gecko};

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

pub struct BrowserPage {
    core: Option<Core>,
    data: SiteData,
    /// What agents do with pages, and what theirs have stored.
    agents: Entity<AgentsBrowser>,
    /// Made when the page is first drawn, where there are page tabs.
    sign_ins: Option<Entity<SignIns>>,
    error: Option<SharedString>,
    /// Hears when another window, or an agent that sets Coy up, has changed what agents do with pages.
    following: Option<Task<()>>,
}

impl BrowserPage {
    /// Whether there is anything on it: without the part that shows pages there is no page tab, and not every core knows the person's browsers.
    pub fn is_there(cx: &App) -> bool {
        page::is_offered(cx) || own_browsers::are_known(cx)
    }

    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let gecko = Gecko::shared(cx);
        cx.observe(&gecko, |_, _, cx| cx.notify()).detach();
        let own = OwnBrowsers::shared(cx);
        cx.observe(&own, |_, _, cx| cx.notify()).detach();
        // The sites that open with Gecko are among them.
        cx.observe_global::<Prefs>(|_, cx| cx.notify()).detach();
        let agents = cx.new(|cx| AgentsBrowser::new(None, cx));
        cx.observe(&agents, |page, agents, cx| {
            // What was taken over from Firefox for them went with the rest.
            if agents.read(cx).is_cleared() {
                page.read_sign_ins(cx);
            }
            cx.notify();
        })
        .detach();
        let mut page = BrowserPage { core: None, data: SiteData::Kept, agents, sign_ins: None, error: None, following: None };
        page.set_core(core, cx);
        page
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        if let Some(sign_ins) = &self.sign_ins {
            sign_ins.update(cx, |sign_ins, cx| sign_ins.set_core(core.clone(), cx));
        }
        self.agents.update(cx, |agents, cx| agents.set_core(core.clone(), cx));
        self.following = core.as_ref().map(|core| follow_agent_section(core, cx, |page: &mut Self, cx| page.read_agents(cx)));
        (self.core, self.error) = (core, None);
        cx.notify();
    }

    fn read_agents(&self, cx: &mut Context<Self>) {
        self.agents.update(cx, |agents, cx| agents.read(cx));
    }

    fn read_sign_ins(&self, cx: &mut Context<Self>) {
        if let Some(sign_ins) = &self.sign_ins {
            sign_ins.update(cx, |sign_ins, cx| sign_ins.read(cx));
        }
    }

    /// The page comes on the screen. The core tells nobody when an agent changed one of these by a tool.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        if self.data == SiteData::Gone {
            self.data = SiteData::Kept;
        }
        if let Some(sign_ins) = &self.sign_ins {
            sign_ins.update(cx, |sign_ins, cx| sign_ins.shown(cx));
        }
        self.error = None;
        self.read_agents(cx);
        // One may have been installed since.
        OwnBrowsers::shared(cx).update(cx, OwnBrowsers::read_again);
        cx.notify();
    }

    fn clear_site_data(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        page::data_is_cleared(cx);
        (self.data, self.error) = (SiteData::Goes, None);
        let asked = core.spawn(Core::clear_site_data(core.client.clone()));
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |page, cx| {
                page.data = SiteData::Kept;
                match answer {
                    Some(Ok(())) => {
                        page.data = SiteData::Gone;
                        page.read_sign_ins(cx);
                    }
                    Some(Err(error)) => {
                        log::warn!("the data of sites: {error}");
                        page.error = Some(error_text(&error).into());
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The page tab: whether it opens the web, the Gecko engine, what its pages have stored, and what agents do there.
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
                let page = cx.entity().downgrade();
                let (title, about) = CLEAR_QUESTION;
                let question = Question { title: t(cx, title), about: t(cx, about), confirm: t(cx, CLEAR.2), look: ButtonVariant::Danger };
                confirm::ask(question, window, cx, move |_, cx| {
                    let _ = page.update(cx, |page, cx| page.clear_site_data(cx));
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
}

impl Render for BrowserPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let tab = page::is_offered(cx).then(|| self.page_tab(&app, cx));
        if self.sign_ins.is_none() && tab.is_some() {
            let core = self.core.clone();
            let sign_ins = cx.new(|cx| SignIns::new(core, window, cx));
            // Whether it has anything to show is asked here.
            cx.observe(&sign_ins, |_, _, cx| cx.notify()).detach();
            self.sign_ins = Some(sign_ins);
        }
        let sign_ins = self.sign_ins.clone().filter(|sign_ins| sign_ins.read(cx).is_there());
        v_flex()
            .w_full()
            .gap(px(24.))
            .children(self.error.clone().map(|detail| widgets::error_notice(detail, None, &app)))
            .children(tab)
            .children(sign_ins)
            .children(own_browsers::settings(&app, cx))
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    use super::{CLEAR, CLEAR_QUESTION, WEB};

    #[test]
    fn the_switches_are_named_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in ["Page tab", WEB.0, WEB.1, CLEAR.0, CLEAR.1, CLEAR.2, CLEAR_QUESTION.0, CLEAR_QUESTION.1, "Cleared"] {
            assert_ne!(ko.t(text), text);
        }
    }
}
