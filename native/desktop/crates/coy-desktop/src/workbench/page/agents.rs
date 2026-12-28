//! The pages that agents have open on this computer (docs/adr/0055). The core has them and tells of each change. Here is what the tabs go by: which
//! page belongs to which conversation, what it shows, and whether the agent is using it now. All windows see the same, so it is held once.
//!
//! **A page of an agent has one tab**, in whichever window shows its conversation first. The engine lets one desktop look at a page at a time, and
//! two tabs would take it from each other without an end.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, AppContext, Context, Entity, Global, SharedString, WindowId};
use mixdog_app_protocol::v2::browser_surface::{BrowserAgentPage as AgentPage, BrowserAgentPages, BrowserSurfaceCloseParams};
use mixdog_app_server_client::{CallOptions, ProtocolClientExt, RpcNotification};
use serde_json::{Value, json};

use super::link;
use crate::connection::Core;
use crate::workbench::document::DocumentKey;

/// The core's message that they are others now.
pub const CHANGED: &str = "browser/agentPages/changed";

const LIST: &str = "browser/agentPages/list";
const CLOSE: &str = "browser/agentPages/close";

/// What the id of a tab begins with that has a page of an agent. Those of a person's tabs begin with `page-`.
const MARK: &str = "agent:";

/// The key of the tab for a page of an agent.
pub fn key(page: &str) -> DocumentKey {
    DocumentKey::Page { id: format!("{MARK}{page}").into() }
}

/// The page of an agent that the tab with this id has.
pub fn page_of(id: &str) -> Option<&str> {
    id.strip_prefix(MARK)
}

pub fn is_agents(key: &DocumentKey) -> bool {
    matches!(key, DocumentKey::Page { id } if page_of(id).is_some())
}

#[derive(Default)]
pub struct Agents {
    core: Option<Core>,
    /// `None` until the core has said.
    pages: Option<Vec<AgentPage>>,
    /// How often the core has told of them. An answer to a question from before that may be older.
    told: u64,
    /// The window that has the tab of a page.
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

    pub fn page(&self, page: &str) -> Option<&AgentPage> {
        self.pages.as_ref()?.iter().find(|known| known.page_id == page)
    }

    /// Whether the core has said that there is no such page any more.
    pub fn is_gone(&self, page: &str) -> bool {
        self.pages.is_some() && self.page(page).is_none()
    }

    /// The pages of this conversation and of the agents that work for it which no window has a tab of.
    pub fn without_a_tab(&self, thread: &str) -> Vec<String> {
        without_a_tab(self.pages.as_deref().unwrap_or_default(), thread, &self.tabs)
    }

    pub fn has_tab(&mut self, page: &str, window: WindowId) {
        self.tabs.insert(page.to_owned(), window);
    }

    /// The tab is gone. Of a page that still is there another window may have one now.
    pub fn has_no_tab(&mut self, page: &str, cx: &mut Context<Self>) {
        self.tabs.remove(page);
        cx.notify();
    }

    /// The person has closed the tab, and the page with it. The agent hears of that at its next step.
    pub fn close(&mut self, page: &str, cx: &mut Context<Self>) {
        let Some(at) = self.pages.as_ref().and_then(|pages| pages.iter().position(|known| known.page_id == page)) else { return };
        // Until the core has said so, nobody is to open a tab for it again.
        self.pages.iter_mut().for_each(|pages| drop(pages.remove(at)));
        cx.notify();
        let Some(core) = &self.core else { return };
        let (client, params) = (core.client.clone(), BrowserSurfaceCloseParams { page_id: page.to_owned() });
        drop(core.spawn(async move {
            if let Err(error) = client.call_typed::<_, Value>(CLOSE, &params, CallOptions::default()).await {
                log::warn!("{CLOSE}: {error}");
            }
        }));
    }
}

fn without_a_tab(pages: &[AgentPage], thread: &str, tabs: &HashMap<String, WindowId>) -> Vec<String> {
    let belongs = |page: &&AgentPage| page.thread_id == thread;
    pages.iter().filter(belongs).map(|page| page.page_id.clone()).filter(|id| !tabs.contains_key(id)).collect()
}

/// What is known of a page of an agent, for whoever only looks.
pub fn known<'a>(page: &str, cx: &'a App) -> Option<&'a AgentPage> {
    cx.try_global::<Shared>()?.0.as_ref()?.read(cx).page(page)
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
        let page = |page: &str, thread: &str| -> AgentPage {
            let told = json!({ "pageId": page, "engine": "here", "threadId": thread, "url": "", "title": "", "active": false, "working": false });
            serde_json::from_value(told).unwrap()
        };
        let pages = [page("a", "t"), page("b", "t"), page("c", "u")];
        let tabs = HashMap::from([("a".to_owned(), WindowId::from(1))]);
        assert_eq!(without_a_tab(&pages, "t", &tabs), ["b"]);
        assert_eq!(without_a_tab(&pages, "u", &HashMap::new()), ["c"]);
        assert!(without_a_tab(&pages, "v", &HashMap::new()).is_empty());
    }

    #[test]
    fn a_tab_is_known_by_its_key_for_an_agents() {
        let DocumentKey::Page { id } = key("p7") else { panic!("a page") };
        assert_eq!(page_of(&id), Some("p7"));
        assert!(is_agents(&key("p7")) && !is_agents(&DocumentKey::Page { id: "page-7".into() }));
    }
}
