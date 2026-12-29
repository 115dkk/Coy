//! The pages that agents have open on this computer (docs/adr/0055). The core has them and tells of each change. Here is what the tabs go by: which
//! page belongs to which conversation, what it shows, and whether the agent is using it now. All windows see the same, so it is held once.
//!
//! **A page of an agent has one tab**, in whichever window shows its conversation first. The engine lets one desktop look at a page at a time, and
//! two tabs would take it from each other without an end. The tab stays when the page goes from this computer to the web or back, for which
//! another engine takes it over: the core has a name for the tab, and one for the page that is in it now.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, AppContext, Context, Entity, Global, SharedString, WindowId};
use mixdog_app_protocol::v2::browser_surface::{BrowserAgentPage as AgentPage, BrowserAgentPages, BrowserSurfaceCloseParams};
use mixdog_app_server_client::{CallOptions, ProtocolClientExt, RpcNotification};
use serde_json::{Value, json};

use super::link::{self, Engine};
use crate::connection::Core;
use crate::workbench::document::DocumentKey;

/// The core's message that they are others now.
pub const CHANGED: &str = "browser/agentPages/changed";

const LIST: &str = "browser/agentPages/list";
const CLOSE: &str = "browser/agentPages/close";

/// What the id of a tab begins with that has a page of an agent. Those of a person's tabs begin with `page-`.
const MARK: &str = "agent:";

/// The key of the document for a tab of an agent.
pub fn key(tab: &str) -> DocumentKey {
    DocumentKey::Page { id: format!("{MARK}{tab}").into() }
}

/// The agent's tab that the document with this id is.
pub fn tab_of(id: &str) -> Option<&str> {
    id.strip_prefix(MARK)
}

pub fn is_agents(key: &DocumentKey) -> bool {
    matches!(key, DocumentKey::Page { id } if tab_of(id).is_some())
}

#[derive(Default)]
pub struct Agents {
    core: Option<Core>,
    /// `None` until the core has said.
    pages: Option<Vec<AgentPage>>,
    /// How often the core has told of them. An answer to a question from before that may be older.
    told: u64,
    /// The window that shows a tab.
    tabs: HashMap<String, WindowId>,
}

#[derive(Default)]
struct Shared(Option<Entity<Agents>>);

impl Global for Shared {}

impl Agents {
    /// The one that the whole program has.
    pub fn shared(cx: &mut App) -> Entity<Agents> {
        if let Some(agents) = &cx.default_global::<Shared>().0 {
            return agents.clone();
        }
        let agents = cx.new(|_| Agents::default());
        cx.default_global::<Shared>().0 = Some(agents.clone());
        agents
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        // While the connection is away the pages may live on, and their tabs stay.
        self.core = core.filter(link::is_offered);
        self.told += 1;
        self.read_again(cx);
    }

    /// The core has told of them by itself.
    pub fn is_told(&mut self, notification: &RpcNotification, cx: &mut Context<Self>) {
        let Some(told) = notification.params.clone().and_then(|params| serde_json::from_value(params).ok()) else { return };
        self.told += 1;
        self.takes(told, cx);
    }

    pub(in crate::workbench) fn takes(&mut self, told: BrowserAgentPages, cx: &mut Context<Self>) {
        if self.pages.as_ref() != Some(&told.pages) {
            self.pages = Some(told.pages);
            cx.notify();
        }
    }

    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let (client, told) = (core.client.clone(), self.told);
        let asked = core.spawn(async move { client.call_typed::<_, BrowserAgentPages>(LIST, &json!({}), CallOptions::default()).await });
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |agents, cx| {
                let same = agents.core.as_ref().is_some_and(|now| Arc::ptr_eq(&now.client, &core.client));
                match answer {
                    Some(Ok(pages)) if same && agents.told == told => agents.takes(pages, cx),
                    Some(Err(error)) => log::debug!("{LIST}: {error}"),
                    _ => {}
                }
            });
        })
        .detach();
    }

    /// The tabs of the person's own browsers that are shared with this conversation (docs/adr/0056).
    pub fn of_own_browsers<'a>(thread: &'a str, cx: &'a App) -> impl Iterator<Item = &'a AgentPage> {
        let pages = cx.try_global::<Shared>().and_then(|shared| shared.0.as_ref()?.read(cx).pages.as_ref());
        pages.into_iter().flatten().filter(move |page| page.browser.is_some() && page.shared.is_some() && is_of(page, thread))
    }

    /// The page that is in this tab now.
    pub fn page_in(&self, tab: &str) -> Option<&AgentPage> {
        self.pages.as_ref()?.iter().find(|known| known.tab_id == tab)
    }

    /// Whether the core has said that there is no such tab any more.
    pub fn is_gone(&self, tab: &str) -> bool {
        self.pages.is_some() && self.page_in(tab).is_none()
    }

    /// The tabs of this conversation and of the agents that work for it which no window shows.
    pub fn nowhere_shown(&self, thread: &str) -> Vec<String> {
        nowhere_shown(self.pages.as_deref().unwrap_or_default(), thread, &self.tabs)
    }

    pub fn is_shown(&mut self, tab: &str, window: WindowId) {
        self.tabs.insert(tab.to_owned(), window);
    }

    /// Another window may show it now, if there still is something to show.
    pub fn is_shown_no_more(&mut self, tab: &str, cx: &mut Context<Self>) {
        self.tabs.remove(tab);
        cx.notify();
    }

    /// The person has closed the tab, and the page with it. The agent hears of that at its next step.
    pub fn close(&mut self, tab: &str, cx: &mut Context<Self>) {
        let Some(pages) = &mut self.pages else { return };
        let Some(at) = pages.iter().position(|known| known.tab_id == tab) else { return };
        // Until the core has said so, nobody is to open a tab for it again.
        let page_id = pages.remove(at).page_id;
        cx.notify();
        let Some(core) = &self.core else { return };
        let (client, params) = (core.client.clone(), BrowserSurfaceCloseParams { page_id });
        drop(core.spawn(async move {
            if let Err(error) = client.call_typed::<_, Value>(CLOSE, &params, CallOptions::default()).await {
                log::warn!("{CLOSE}: {error}");
            }
        }));
    }
}

fn is_of(page: &AgentPage, thread: &str) -> bool {
    page.lead_thread_id == thread || page.thread_id == thread
}

fn nowhere_shown(pages: &[AgentPage], thread: &str, tabs: &HashMap<String, WindowId>) -> Vec<String> {
    // The conversation of an agent itself can be looked at, too. A tab of the person that is shared is where it was.
    pages.iter().filter(|page| page.shared.is_none() && is_of(page, thread)).map(|page| page.tab_id.clone()).filter(|tab| !tabs.contains_key(tab)).collect()
}

/// The page that is in a tab of an agent, for whoever only looks.
pub fn known<'a>(tab: &str, cx: &'a App) -> Option<&'a AgentPage> {
    cx.try_global::<Shared>()?.0.as_ref()?.read(cx).page_in(tab)
}

/// What the core knows of a tab of the person, if they share it.
pub fn shared_page<'a>(page_id: &str, engine: Engine, cx: &'a App) -> Option<&'a AgentPage> {
    let pages = cx.try_global::<Shared>()?.0.as_ref()?.read(cx).pages.as_ref()?;
    pages.iter().find(|known| known.shared.is_some() && known.page_id == page_id && known.engine == Some(engine))
}

pub fn title(page: &AgentPage) -> SharedString {
    super::one_line(&page.title)
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_page_has_a_tab_once_and_with_the_conversation_that_it_belongs_to() {
        let page = |tab: &str, thread: &str, lead: &str| -> AgentPage {
            let told = json!({
                "tabId": tab, "pageId": "1", "engine": "here", "threadId": thread, "leadThreadId": lead,
                "url": "", "title": "", "active": false, "working": false,
            });
            serde_json::from_value(told).unwrap()
        };
        let pages = [page("a", "t", "t"), page("b", "helper", "t"), page("c", "u", "u")];
        let tabs = HashMap::from([("a".to_owned(), WindowId::from(1))]);
        assert_eq!(nowhere_shown(&pages, "t", &tabs), ["b"], "the helper works for the conversation");
        assert_eq!(nowhere_shown(&pages, "helper", &HashMap::new()), ["b"]);
        assert_eq!(nowhere_shown(&pages, "u", &HashMap::new()), ["c"]);
        assert!(nowhere_shown(&pages, "v", &HashMap::new()).is_empty());
    }

    #[test]
    fn a_tab_is_known_by_its_key_for_an_agents() {
        let DocumentKey::Page { id } = key("p7") else { panic!("a page") };
        assert_eq!(tab_of(&id), Some("p7"));
        assert!(is_agents(&key("p7")) && !is_agents(&DocumentKey::Page { id: "page-7".into() }));
    }
}
