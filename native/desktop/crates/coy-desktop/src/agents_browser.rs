//! Settings, General, Page tab: whether agents open pages of their own (docs/adr/0055), and what those pages have stored. The core has both: the
//! switch is `desktop.browserControl`, and agents may use the web unless a person has said no.

use std::sync::Arc;

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient};
use serde_json::{Value, json};

use crate::account::error_text;
use crate::confirm::{self, Question};
use crate::connection::Core;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::page;

const KEY: &str = "desktop.browserControl";

const USE: (&str, &str) = ("Web pages for agents", "Agents open pages in a tab beside the conversation. You can watch there and step in.");
/// What clears it: the title, what goes, the button, and the question before it.
const CLEAR: (&str, &str, &str) = ("Cookies and site data of agents", "Signs agents out of the sites where you have signed in for them.", "Clear");
const CLEAR_QUESTION: (&str, &str) = ("Clear cookies and site data of agents", "Agents will be signed out of all sites, and their open pages will close.");

fn is_on(answer: &Value) -> bool {
    answer["config"]["desktop"]["browserControl"] != json!(false)
}

impl Core {
    async fn agents_browse(client: Arc<Client>) -> Result<bool, ClientError> {
        client.call_raw("config/read", json!({ "keys": ["desktop"] }), CallOptions::default()).await.map(|answer| is_on(&answer))
    }

    async fn clear_agents_data(client: Arc<Client>) -> Result<(), ClientError> {
        client.call_raw("browser/surface/clear", json!({ "which": "agent" }), CallOptions::default()).await.map(drop)
    }
}

pub struct AgentsBrowser {
    core: Option<Core>,
    /// `None` until it was read.
    on: Option<bool>,
    clears: bool,
    cleared: bool,
    /// What went wrong, and the core's words for it.
    pub error: Option<(&'static str, SharedString)>,
    /// The last one that was begun counts.
    work: Option<Task<()>>,
}

impl AgentsBrowser {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let mut browser = AgentsBrowser { core, on: None, clears: false, cleared: false, error: None, work: None };
        browser.read(cx);
        browser
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        *self = AgentsBrowser { core, on: None, clears: false, cleared: false, error: None, work: None };
        self.read(cx);
        cx.notify();
    }

    pub fn is_cleared(&self) -> bool {
        self.cleared
    }

    /// The page comes on the screen, or an agent that sets Coy up has changed something.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.cleared = false;
        // What the person has just changed is on its way there.
        if self.clears || self.work.is_some() && self.on.is_some() {
            return;
        }
        let Some(core) = self.core.clone() else { return };
        let asked = core.spawn(Core::agents_browse(core.client.clone()));
        self.work = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |browser, cx| {
                browser.work = None;
                match answer {
                    Some(Ok(on)) => (browser.on, browser.error) = (Some(on), None),
                    Some(Err(error)) => browser.fails("config/read", "Couldn't load settings.", &error),
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    fn fails(&mut self, what: &str, words: &'static str, error: &ClientError) {
        log::warn!("{what}: {error}");
        self.error = Some((words, error_text(error).into()));
    }

    fn set(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let saving = core.spawn(Core::write_config(core.client.clone(), KEY, json!(on)));
        (self.on, self.error) = (Some(on), None);
        cx.notify();
        self.work = Some(cx.spawn(async move |this, cx| {
            let answer = saving.await;
            let _ = this.update(cx, |browser, cx| {
                browser.work = None;
                if let Some(Err(error)) = answer {
                    browser.on = Some(!on);
                    browser.fails("config/value/write", "The setting could not be saved.", &error);
                }
                cx.notify();
            });
        }));
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        page::data_is_cleared(cx);
        (self.clears, self.cleared, self.error) = (true, false, None);
        let asked = core.spawn(Core::clear_agents_data(core.client.clone()));
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |browser, cx| {
                browser.clears = false;
                match answer {
                    Some(Ok(())) => browser.cleared = true,
                    Some(Err(error)) => browser.fails("browser/surface/clear", "Could not clear the data.", &error),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

/// The rows, for the group of the page tab.
pub fn rows(browser: &Entity<AgentsBrowser>, app: &AppTheme, cx: &App) -> [AnyElement; 2] {
    let now = browser.read(cx);
    let switch = Switch::new("agents-browse").checked(now.on.unwrap_or(true)).disabled(now.on.is_none()).on_click({
        let browser = browser.downgrade();
        move |on: &bool, _, cx| drop(browser.update(cx, |browser, cx| browser.set(*on, cx)))
    });
    let ready = now.core.is_some() && !now.clears;
    let button = widgets::button("clear-agents-data", t(cx, CLEAR.2), Look::Plain, ready, app).when(ready, |button| {
        let browser = browser.downgrade();
        button.on_click(move |_, window, cx| {
            let browser = browser.clone();
            let (title, about) = CLEAR_QUESTION;
            let question = Question { title: t(cx, title), about: t(cx, about), confirm: t(cx, CLEAR.2), look: ButtonVariant::Danger };
            confirm::ask(question, window, cx, move |_, cx| drop(browser.update(cx, |browser, cx| browser.clear(cx))));
        })
    });
    let said = now.cleared.then(|| widgets::muted(t(cx, "Cleared"), app));
    let button = h_flex().gap(px(10.)).children(said).child(button);
    [
        widgets::setting(t(cx, USE.0), Some(t(cx, USE.1)), switch, false, app).into_any_element(),
        widgets::setting(t(cx, CLEAR.0), Some(t(cx, CLEAR.1)), button, true, app).into_any_element(),
    ]
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn agents_browse_unless_the_person_has_said_no() {
        assert!(is_on(&json!({ "config": {} })) && is_on(&json!({ "config": { "desktop": { "browserControl": true } } })));
        assert!(!is_on(&json!({ "config": { "desktop": { "browserControl": false } } })));
    }

    #[test]
    fn what_is_said_of_it_is_said_in_every_language() {
        let said = [USE.0, USE.1, CLEAR.0, CLEAR.1, CLEAR.2, CLEAR_QUESTION.0, CLEAR_QUESTION.1, "Could not clear the data."];
        assert_eq!(crate::strings::tests::untranslated(said), [""; 0]);
    }
}
