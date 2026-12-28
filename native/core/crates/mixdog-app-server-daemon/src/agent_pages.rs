//! The runner sees a stable page across a move. Only the engine and desktop see the physical id.
//! The caller comes from the command future, never from a tab selector or an engine's answer.
//!
//! Requests observed by `agent_page_requests`, once per method in first-use order.
//! R = pages/resolve, I = signIn, C = page/renderCheckpoint, S = snapshot,
//! E = page/eval, F = ref/call, B = input/batch. A lease ends with lease/release.
//!
//! | Action | Requests |
//! | --- | --- |
//! | navigate, back | R page/navigate C S I |
//! | snapshot, wait (URL) | R S I |
//! | locate | R S E screenshot I |
//! | evaluate, scroll | R E C S I |
//! | click | R F E I B C S |
//! | fill | R I F C S |
//! | type | R I F B C S |
//! | select | R F I |
//! | hover | R F B C S I |
//! | handle_dialog | R page/dialog/answer C S I |
//! | press | R E B C S I |
//! | sequence (two presses) | R B C S I |
//! | read, extract | R page/read I |
//! | status | pages/list R I |
//! | console, open | R I |
//! | list_tabs | pages/list |
//! | close_tab | pages/list pages/close |
//! | hide | pages/surface |
//!
//! A new page also needs surface/attach and page/sync. A gap needs page/sync.
//! Other paths can use revision, ref/mint, screenshot, page/stop or page/domQuiet.
//! A sequence also needs the requests of its steps.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

use async_trait::async_trait;
use mixdog_app_protocol::v1::CapabilityState;
use mixdog_app_protocol::v2::browser_engine::{HostBrowserPagesResolveParams, PageDescriptor, PageFacts};
use mixdog_app_protocol::v2::browser_surface::{BrowserAgentPage, BrowserAgentPages, BrowserSurfaceAttachParams, BrowserSurfaceEngine as Kind};
use mixdog_app_server::Outgoing;
use mixdog_browser_engine::runner::runner::{BrowserEngine, address_is_here, command_thread};
use mixdog_core_api::ids::{ConnectionId, Method};
use mixdog_core_api::{CoreError, HostCapability, HostChannel, HostError};
use mixdog_protocol::ThreadId;
use mixdog_rt::time::{Instant, sleep};
use mixdog_rt::{CancellationToken, TaskClass};
use mixdog_services::memory::tool::MemoryCallers;
use mixdog_tools::desktop::browser_engine::BrowserSwitch;
use serde_json::{Value, json};

use crate::engine_process::EngineSupervisor;

const CLOSE: Method = Method("host/browser/pages/close");
const SYNC: Method = Method("host/browser/page/sync");
const IDLE: Duration = Duration::from_secs(30 * 60);
const LOST: &str = "The browser engine stopped and its tabs closed. Try again to open a new tab.";

fn failed(message: &str) -> HostError {
    HostError::Rpc { code: -32000, message: message.to_owned(), data: None }
}

fn gone() -> HostError {
    HostError::Rpc { code: -32011, message: "This tab is not open in this conversation.".into(), data: None }
}

fn kind(url: &str) -> Kind {
    if address_is_here(url) { Kind::Here } else { Kind::Agent }
}

#[derive(Clone)]
struct Link {
    connection: ConnectionId,
    physical: String,
    engine: Kind,
    offset: u64,
}

#[derive(Clone)]
struct Page {
    link: Link,
    row: PageDescriptor,
    lead: String,
    active: bool,
    leases: HashSet<String>,
    used: Instant,
}

impl Page {
    fn facts(&self, facts: &mut PageFacts) -> bool {
        if facts.page_id != self.link.physical {
            return false;
        }
        facts.page_id.clone_from(&self.row.page_id);
        facts.seq = facts.seq.saturating_add(self.link.offset);
        facts.background = self.row.background;
        true
    }
}

#[derive(Default)]
struct Directory {
    pages: Vec<Page>,
    lost: HashSet<String>,
}

pub struct AgentPages {
    outgoing: Arc<Outgoing>,
    other: Arc<dyn HostChannel>,
    switch: Arc<dyn BrowserSwitch>,
    supervisor: OnceLock<Arc<EngineSupervisor>>,
    runner: OnceLock<Weak<BrowserEngine>>,
    leads: OnceLock<Arc<dyn MemoryCallers>>,
    directory: Mutex<Directory>,
    openings: tokio::sync::Semaphore,
    changed: tokio::sync::Notify,
}

impl AgentPages {
    pub fn new(outgoing: Arc<Outgoing>, other: Arc<dyn HostChannel>, switch: Arc<dyn BrowserSwitch>) -> Arc<Self> {
        Arc::new(Self {
            outgoing,
            other,
            switch,
            supervisor: OnceLock::new(),
            runner: OnceLock::new(),
            leads: OnceLock::new(),
            directory: Mutex::default(),
            openings: tokio::sync::Semaphore::new(1),
            changed: Default::default(),
        })
    }

    /// `leads` knows which conversation an agent works for.
    pub fn bind(self: &Arc<Self>, supervisor: Arc<EngineSupervisor>, runner: &Arc<BrowserEngine>, leads: Arc<dyn MemoryCallers>, stop: CancellationToken) {
        let _ = self.leads.set(leads);
        runner.use_agent_pages();
        let _ = self.runner.set(Arc::downgrade(runner));
        let _ = supervisor.directory.set(Arc::downgrade(self));
        let _ = self.supervisor.set(supervisor);
        let pages = self.clone();
        mixdog_rt::spawn("agent-pages", TaskClass::Work, async move {
            loop {
                let occupied = !pages.state().pages.is_empty();
                tokio::select! {
                    () = stop.cancelled() => break,
                    () = pages.switch.off(), if occupied => pages.close_all().await,
                    () = sleep(Duration::from_secs(15)), if occupied => pages.expire().await,
                    () = pages.changed.notified() => {
                        sleep(Duration::from_millis(250)).await;
                        pages.expire().await;
                        pages.outgoing.notify_desktops(Method("browser/agentPages/changed"), &pages.list());
                    }
                }
            }
        });
    }

    pub fn available(&self) -> bool {
        self.outgoing.local_desktop_seen()
            && self.switch.enabled()
            && self.supervisor.get().is_some_and(|s| matches!(s.capability(), CapabilityState::Available))
    }

    fn state(&self) -> MutexGuard<'_, Directory> {
        self.directory.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn list(&self) -> Value {
        let pages = self
            .state()
            .pages
            .iter()
            .map(|page| BrowserAgentPage {
                tab_id: page.row.page_id.clone(),
                page_id: page.link.physical.clone(),
                engine: page.link.engine,
                thread_id: page.row.session_id.clone(),
                lead_thread_id: page.lead.clone(),
                url: page.row.facts.url.clone(),
                title: page.row.facts.title.clone(),
                active: page.active,
                working: !page.leases.is_empty(),
            })
            .collect();
        json!(BrowserAgentPages { pages })
    }

    pub(crate) fn can_attach(&self, from: ConnectionId, params: &BrowserSurfaceAttachParams) -> bool {
        self.outgoing.local_desktop(from)
            && self.state().pages.iter().any(|p| p.link.engine == params.engine && Some(&p.link.physical) == params.page_id.as_ref())
    }

    pub(crate) fn desktop(&self, from: ConnectionId) -> bool {
        self.outgoing.local_desktop(from)
    }

    fn forget(&self, id: &str) {
        if let Some(runner) = self.runner.get().and_then(Weak::upgrade) {
            runner.page_closed(id);
        }
        self.changed.notify_one();
    }

    pub(crate) fn disconnected(&self, from: ConnectionId) {
        let mut state = self.state();
        let Directory { pages, lost } = &mut *state;
        pages.retain(|page| {
            if page.link.connection != from {
                return true;
            }
            lost.insert(page.row.session_id.clone());
            self.forget(&page.row.page_id);
            false
        });
    }

    pub(crate) fn accept(&self, from: ConnectionId, params: &mut Value) -> bool {
        let mut state = self.state();
        let Some(page) = state.pages.iter_mut().find(|p| p.link.connection == from && params["pageId"] == p.link.physical) else { return false };
        if let Some(events) = params["events"].as_array()
            && !events.iter().all(|e| {
                matches!(
                    e["method"].as_str(),
                    Some("Page.javascriptDialogOpening" | "Page.javascriptDialogClosed" | "Runtime.consoleAPICalled" | "Runtime.exceptionThrown")
                )
            })
        {
            return false;
        }
        if let Some(raw) = params.get_mut("facts") {
            let Ok(mut facts) = serde_json::from_value::<PageFacts>(raw.clone()) else { return false };
            if !page.facts(&mut facts) || facts.seq < page.row.facts.seq {
                return false;
            }
            *raw = json!(facts);
            page.row.facts = facts;
            self.changed.notify_one();
        }
        params["pageId"] = json!(page.row.page_id);
        if let Some(seq) = params["seq"].as_u64() {
            params["seq"] = json!(seq.saturating_add(page.link.offset));
        }
        true
    }

    async fn retire(&self, link: &Link) {
        if let Some(supervisor) = self.supervisor.get() {
            supervisor.release(link.connection, &link.physical);
        }
        let _ = self.outgoing.ask_engine(link.connection, CLOSE, json!({"pageId":link.physical,"reason":"agent"})).await;
    }

    async fn remove(&self, predicate: impl Fn(&Page) -> bool) {
        let removed: Vec<_> = self.state().pages.extract_if(.., |p| predicate(p)).collect();
        for page in &removed {
            self.forget(&page.row.page_id);
        }
        for page in removed {
            self.retire(&page.link).await;
        }
    }

    pub(crate) async fn close_all(&self) {
        let _guard = self.openings.acquire().await.expect("semaphore is never closed");
        self.remove(|_| true).await;
        self.state().lost.clear();
    }

    pub(crate) async fn close(&self, physical: &str) {
        self.remove(|p| p.link.physical == physical).await;
    }

    async fn expire(&self) {
        self.remove(|p| p.leases.is_empty() && p.used.elapsed() >= IDLE).await;
    }

    async fn room(&self, session: &str) -> Result<(), HostError> {
        let id = {
            let state = self.state();
            let full = state.pages.iter().filter(|p| p.row.session_id == session).count() >= 8;
            if !full && state.pages.len() < 24 {
                return Ok(());
            }
            state
                .pages
                .iter()
                .filter(|p| p.leases.is_empty() && (!full || p.row.session_id == session))
                .min_by_key(|p| p.used)
                .map(|p| p.row.page_id.clone())
                .ok_or_else(|| failed("All browser tabs are busy. Try again when one is free."))?
        };
        self.remove(|p| p.row.page_id == id).await;
        Ok(())
    }

    async fn open(&self, url: &str, engine: Kind, offset: u64) -> Result<(Link, PageFacts), HostError> {
        let supervisor = self.supervisor.get().ok_or_else(gone)?;
        let params = BrowserSurfaceAttachParams { url: url.into(), engine, page_id: None };
        let (answer, connection) = supervisor.open(&params, None).await.map_err(CoreError::from)?;
        let link = Link { connection, physical: answer.page_id, engine, offset };
        if self.state().pages.iter().any(|p| p.link.physical == link.physical) {
            return Err(failed("The browser returned an existing tab."));
        }
        let result = self.outgoing.ask_engine(connection, SYNC, json!({"pageId":link.physical})).await;
        if let Ok(value) = &result
            && let Ok(facts) = serde_json::from_value::<PageFacts>(value["facts"].clone())
            && facts.page_id == link.physical
            && self.available()
        {
            return Ok((link, facts));
        }
        self.retire(&link).await;
        Err(result.err().unwrap_or_else(gone))
    }

    async fn resolve(&self, session: &str, params: Value) -> Result<Value, HostError> {
        let wanted: HostBrowserPagesResolveParams = serde_json::from_value(params).map_err(|_| gone())?;
        let _guard = self.openings.acquire().await.expect("semaphore is never closed");
        let tab = wanted.tab.and_then(|t| t.page_id);
        let existing = {
            let state = self.state();
            let mut own = state.pages.iter().filter(|p| p.row.session_id == session);
            match tab.as_deref() {
                Some(name) => own.find(|p| p.row.tab_id == name || p.row.page_id == name),
                None => own.min_by_key(|p| (!p.active, std::cmp::Reverse(p.used))),
            }
            .map(|p| p.row.page_id.clone())
        };
        let created = existing.is_none();
        let id = if let Some(id) = existing {
            id
        } else {
            if let Some(name) = &tab
                && (wanted.open.is_none() || self.state().pages.iter().any(|p| p.row.page_id == *name || p.link.physical == *name))
            {
                return Err(gone());
            }
            self.room(session).await?;
            let url = wanted.open.as_ref().and_then(|open| open.url.as_deref()).unwrap_or("about:blank");
            let (link, mut facts) = self.open(url, kind(url), 0).await?;
            let lead = match self.leads.get() {
                Some(leads) => leads.runtime_owner(&ThreadId::from(session)).await,
                None => session.to_owned(),
            };
            let id = format!("tab-{:032x}", rand::random::<u128>());
            facts.page_id.clone_from(&id);
            let background = wanted.background.unwrap_or(tab.is_some());
            facts.background = background;
            let row = PageDescriptor {
                session_id: session.into(),
                page_id: id.clone(),
                tab_id: tab.unwrap_or_else(|| "v1".into()),
                created: false,
                disposable: false,
                background,
                facts,
            };
            self.state().pages.push(Page { link, row, lead, active: false, used: Instant::now(), leases: HashSet::new() });
            id
        };
        let mut state = self.state();
        for p in state.pages.iter_mut().filter(|p| p.row.session_id == session) {
            p.active = p.row.page_id == id;
        }
        let page = state.pages.iter_mut().find(|p| p.row.page_id == id).ok_or_else(gone)?;
        let lease = wanted.lease.map(|l| l.command_id);
        if let Some(key) = &lease {
            page.leases.insert(key.clone());
        }
        page.used = Instant::now();
        let mut row = page.row.clone();
        row.created = created;
        self.changed.notify_one();
        Ok(json!({"page":row,"leaseId":lease,"placement":"pending"}))
    }

    async fn move_page(&self, page: &Page, url: &str, params: &Value) -> Result<Value, HostError> {
        let _guard = self.openings.acquire().await.expect("semaphore is never closed");
        if params["expect"]["documentId"] != page.row.facts.document_id {
            return Err(failed("The page changed. Take another snapshot."));
        }
        let (link, mut facts) = self.open(url, kind(url), page.row.facts.seq).await?;
        let moved = {
            let mut state = self.state();
            state.pages.iter_mut().find(|p| p.row.page_id == page.row.page_id && p.row.facts.seq == page.row.facts.seq).is_some_and(|p| {
                p.link = link.clone();
                p.facts(&mut facts);
                p.row.facts = facts.clone();
                true
            })
        };
        if !moved {
            self.retire(&link).await;
            return Err(gone());
        }
        self.changed.notify_one();
        self.retire(&page.link).await;
        Ok(json!({"facts":facts}))
    }

    async fn dispatch(&self, session: &str, method: Method, mut params: Value) -> Result<Value, HostError> {
        if !self.available() {
            return Err(failed("Browser Use is not available on this computer."));
        }
        if self.state().lost.remove(session) {
            return Err(failed(LOST));
        }
        if let Some(owner) = params.get("sessionId")
            && owner != session
        {
            return Err(gone());
        }
        match method.as_str() {
            "host/browser/pages/resolve" => return self.resolve(session, params).await,
            "host/browser/pages/list" => {
                let state = self.state();
                let own = state.pages.iter().filter(|p| p.row.session_id == session);
                let active = own.clone().find(|p| p.active).map(|p| &p.row.page_id);
                return Ok(json!({"pages":own.map(|p| &p.row).collect::<Vec<_>>(),"activePageId":active}));
            }
            "host/browser/pages/surface" => {
                for p in self.state().pages.iter_mut().filter(|p| p.row.session_id == session) {
                    p.active = false;
                }
                self.changed.notify_one();
                return Ok(json!({}));
            }
            "host/browser/signIn" => return Ok(json!({})),
            _ => {}
        }
        let page = self.state().pages.iter().find(|p| p.row.session_id == session && params["pageId"] == p.row.page_id).cloned().ok_or_else(gone)?;
        if method == CLOSE {
            self.remove(|p| p.row.page_id == page.row.page_id).await;
            return Ok(json!({"closed":true}));
        }
        if method.as_str() == "host/browser/page/navigate"
            && let Some(url) = params["url"].as_str()
            && kind(url) != page.link.engine
        {
            return self.move_page(&page, url, &params).await;
        }
        params["pageId"] = json!(page.link.physical);
        if params["asset"].is_string()
            && let Some(fields) = params.as_object_mut()
        {
            fields.shift_remove("expression");
            fields.shift_remove("functionDeclaration");
        }
        let mut result = self.outgoing.ask_engine(page.link.connection, method, params).await;
        let body = match &mut result {
            Ok(value) | Err(HostError::Rpc { data: Some(value), .. }) => value,
            _ => return result,
        };
        if let Some(raw) = body.get_mut("facts") {
            let mut facts: PageFacts = serde_json::from_value(raw.clone()).map_err(|_| gone())?;
            if !page.facts(&mut facts) {
                return Err(gone());
            }
            *raw = json!(facts);
            let mut state = self.state();
            let current = state.pages.iter_mut().find(|p| p.row.page_id == page.row.page_id && p.link.physical == page.link.physical).ok_or_else(gone)?;
            if facts.seq >= current.row.facts.seq && facts != current.row.facts {
                current.row.facts = facts;
                self.changed.notify_one();
            }
        }
        result
    }
}

#[async_trait]
impl HostChannel for AgentPages {
    fn serves(&self, capability: HostCapability) -> bool {
        capability == HostCapability::BrowserEngine || self.other.serves(capability)
    }

    async fn request(&self, capability: HostCapability, method: Method, params: Value) -> Result<Value, HostError> {
        if capability != HostCapability::BrowserEngine {
            return self.other.request(capability, method, params).await;
        }
        if method.as_str() == "host/browser/turn" {
            if params["op"] == "forget"
                && let Some(session) = params["sessionId"].as_str()
            {
                let _guard = self.openings.acquire().await.expect("semaphore is never closed");
                self.remove(|p| p.row.session_id == session).await;
                self.state().lost.remove(session);
            }
            return Ok(json!({}));
        }
        self.dispatch(&command_thread().ok_or_else(gone)?, method, params).await
    }

    fn notify(&self, capability: HostCapability, method: Method, params: Value) -> Result<(), CoreError> {
        if capability != HostCapability::BrowserEngine {
            return self.other.notify(capability, method, params);
        }
        if method.as_str() == "host/browser/lease/release"
            && let Some(id) = params["leaseId"].as_str()
            && let Some(page) = self.state().pages.iter_mut().find(|p| params["pageId"] == p.row.page_id)
        {
            page.leases.remove(id);
            page.used = Instant::now();
            self.changed.notify_one();
        }
        Ok(())
    }
}
