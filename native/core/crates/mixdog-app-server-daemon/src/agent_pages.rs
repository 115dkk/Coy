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

mod outside;
mod shared;
use mixdog_app_protocol::v2::browser_link::Browser;
use mixdog_app_protocol::v2::browser_surface::BrowserPageShare;
#[cfg(test)]
pub(crate) use shared::tests::{directory as test_directory, lend};
use shared::{Ownership, Sharing};
pub(crate) use shared::{ShareRefusal, origin};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

use async_trait::async_trait;
use mixdog_app_protocol::v1::CapabilityState;
use mixdog_app_protocol::v2::browser_engine::{HostBrowserPagesResolveParams, PageDescriptor, PageFacts};
use mixdog_app_protocol::v2::browser_surface::{BrowserAgentPage, BrowserAgentPages, BrowserSurfaceAttachParams, BrowserSurfaceEngine as Kind};
use mixdog_app_server::Outgoing;
use mixdog_browser_engine::port::HOST_METHODS;
use mixdog_browser_engine::runner::runner::{BrowserEngine, address_is_here, command_thread};
use mixdog_core_api::ids::{ConnectionId, Method};
use mixdog_core_api::{CoreError, HostCapability, HostChannel, HostError};
use mixdog_protocol::ThreadId;
use mixdog_rt::time::{Instant, sleep, timeout};
use mixdog_rt::{CancellationToken, TaskClass};
use mixdog_services::memory::tool::MemoryCallers;
use mixdog_tools::desktop::browser_engine::BrowserSwitch;
use serde_json::{Value, json};

use crate::engine_process::EngineSupervisor;

const CLOSE: Method = Method("host/browser/pages/close");
const SYNC: Method = Method("host/browser/page/sync");
const IDLE: Duration = Duration::from_secs(30 * 60);
const LOST: &str = "The browser engine stopped and its tabs closed. Try again to open a new tab.";

pub(crate) fn failed(message: &str) -> HostError {
    HostError::Rpc { code: -32000, message: message.to_owned(), data: None }
}

const NOT_OPEN: &str = "This tab is not open in this conversation.";

fn gone() -> HostError {
    HostError::Rpc { code: -32011, message: NOT_OPEN.into(), data: None }
}

fn document_is_showing(answer: &Value, live: &PageFacts) -> bool {
    answer["facts"]["documentId"] == live.document_id
        && answer["facts"]["loadId"].as_str() == live.load_id.as_deref()
        && matches!(answer["payload"]["documents"][0]["readyState"].as_str(), Some("interactive" | "complete"))
}

fn kind(url: &str) -> Kind {
    if address_is_here(url) { Kind::Here } else { Kind::Agent }
}

#[derive(Clone)]
struct Link {
    connection: ConnectionId,
    physical: String,
    engine: Option<Kind>,
    offset: u64,
}

#[derive(Clone)]
struct Page {
    link: Link,
    row: PageDescriptor,
    owner: Ownership,
    active: bool,
    leases: HashSet<String>,
    used: Instant,
    scripted: bool,
    running_scripts: usize,
    handing_over: bool,
}

impl Page {
    fn public_id(&self) -> &str {
        if self.browser().is_some() { &self.row.page_id } else { &self.link.physical }
    }

    fn update(&mut self, facts: PageFacts) {
        let old = &self.row.facts;
        // A change of history keeps the same scripts.
        if old.load_id.as_ref().unwrap_or(&old.document_id) != facts.load_id.as_ref().unwrap_or(&facts.document_id) {
            self.scripted = self.running_scripts != 0;
        }
        self.row.facts = facts;
    }

    fn facts(&self, facts: &mut PageFacts) -> bool {
        if facts.page_id != self.link.physical {
            return false;
        }
        if let Some(site) = self.shared() {
            shared::keep_site(facts, site);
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
    sharing: Sharing,
    next: u64,
    generation: u64,
    lost: HashSet<String>,
    turns: std::collections::HashMap<String, HashSet<String>>,
}

// Dropping the caller, including after the attach answered, must still close the physical page.
struct Opening {
    owner: Arc<AgentPages>,
    link: Option<Link>,
    facts: PageFacts,
}

impl Drop for Opening {
    fn drop(&mut self) {
        if let Some(link) = self.link.take() {
            self.owner.retire(link);
        }
    }
}

pub struct AgentPages {
    weak: Weak<Self>,
    run: mixdog_protocol::FeedEpoch,
    outgoing: Arc<Outgoing>,
    other: Arc<dyn HostChannel>,
    switch: Arc<dyn BrowserSwitch>,
    supervisor: OnceLock<Arc<EngineSupervisor>>,
    runner: OnceLock<Weak<BrowserEngine>>,
    leads: OnceLock<Arc<dyn MemoryCallers>>,
    directory: Mutex<Directory>,
    links: OnceLock<Weak<crate::browser_link::BrowserLink>>,
    stop: OnceLock<CancellationToken>,
    sharing: tokio::sync::Semaphore,
    openings: [tokio::sync::Semaphore; 2],
    changed: tokio::sync::Notify,
}

impl AgentPages {
    pub fn new(outgoing: Arc<Outgoing>, other: Arc<dyn HostChannel>, switch: Arc<dyn BrowserSwitch>, run: mixdog_protocol::FeedEpoch) -> Arc<Self> {
        Arc::new_cyclic(|weak| Self {
            weak: weak.clone(),
            run,
            outgoing,
            other,
            switch,
            supervisor: OnceLock::new(),
            runner: OnceLock::new(),
            leads: OnceLock::new(),
            directory: Mutex::default(),
            links: OnceLock::new(),
            stop: OnceLock::new(),
            sharing: tokio::sync::Semaphore::new(1),
            openings: std::array::from_fn(|_| tokio::sync::Semaphore::new(1)),
            changed: Default::default(),
        })
    }

    /// `leads` knows which conversation an agent works for.
    pub fn bind(self: &Arc<Self>, supervisor: Arc<EngineSupervisor>, runner: &Arc<BrowserEngine>, leads: Arc<dyn MemoryCallers>, stop: CancellationToken) {
        let _ = self.leads.set(leads);
        let _ = self.stop.set(stop.clone());
        runner.use_agent_pages();
        let _ = self.runner.set(Arc::downgrade(runner));
        let _ = supervisor.directory.set(Arc::downgrade(self));
        let _ = self.supervisor.set(supervisor);
        let pages = self.clone();
        mixdog_rt::spawn("agent-pages", TaskClass::Work, async move {
            loop {
                let occupied = {
                    let state = pages.state();
                    !state.pages.is_empty() || state.sharing.busy()
                };
                tokio::select! {
                    () = stop.cancelled() => break,
                    () = pages.switch.off(), if occupied => pages.close_all(),
                    () = sleep(Duration::from_secs(15)), if occupied => pages.expire(),
                    () = pages.changed.notified() => {
                        sleep(Duration::from_millis(250)).await;
                        pages.expire();
                        pages.outgoing.notify_desktops(Method("browser/agentPages/changed"), &pages.list());
                    }
                }
            }
        });
    }

    pub fn available(&self) -> bool {
        self.switch.enabled() && (self.has_engine() || self.links().is_some_and(|l| l.available()) || self.state().pages.iter().any(|p| p.browser().is_some()))
    }

    fn has_engine(&self) -> bool {
        self.outgoing.local_desktop_seen() && self.supervisor.get().is_some_and(|s| matches!(s.capability(), CapabilityState::Available))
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
                page_id: page.public_id().to_owned(),
                browser: page.browser(),
                engine: page.link.engine,
                thread_id: page.row.session_id.clone(),
                lead_thread_id: page.lead().to_owned(),
                url: page.row.facts.url.clone(),
                title: page.row.facts.title.clone(),
                active: page.active,
                working: !page.leases.is_empty(),
                shared: page.shared().map(|site| BrowserPageShare { origin: site.to_owned() }),
            })
            .collect();
        json!(BrowserAgentPages { pages })
    }

    pub(crate) async fn web_page(&self, session: &str, id: &str) -> bool {
        let lead = self.lead(session).await;
        self.state().pages.iter().any(|p| {
            p.visible(session, &lead) && p.row.page_id == id && (p.shared().is_some() || matches!(p.link.engine, Some(Kind::Agent | Kind::AgentGecko)))
        })
    }

    pub(crate) fn can_attach(&self, from: ConnectionId, params: &BrowserSurfaceAttachParams) -> bool {
        self.outgoing.local_desktop(from)
            && self.state().pages.iter().any(|p| p.link.engine == Some(params.engine) && Some(&p.link.physical) == params.page_id.as_ref())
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
        self.end_shares(|link, desktop| link.connection == from || desktop == Some(from));
        let mut state = self.state();
        let Directory { pages, lost, .. } = &mut *state;
        pages.retain(|page| {
            if page.link.connection != from {
                return true;
            }
            lost.insert(page.row.session_id.clone());
            self.forget(&page.row.page_id);
            false
        });
    }

    pub(crate) fn input(
        &self,
        from: ConnectionId,
        mut params: mixdog_app_protocol::v2::browser_engine::HostBrowserUserInputParams,
        sink: &dyn mixdog_browser_engine::EngineSink,
    ) {
        // Do not let a hold arrive between the swap and the release of the old page.
        let mut state = self.state();
        if let Some(page) = state.pages.iter_mut().find(|p| p.link.connection == from && p.link.physical == params.page_id) {
            if page.row.opened != Some(true) {
                page.used = Instant::now();
            }
            params.page_id.clone_from(&page.row.page_id);
            params.seq = params.seq.saturating_add(page.link.offset);
            sink.user_input(params);
        }
    }

    pub(crate) fn accept(&self, from: ConnectionId, params: &mut Value) -> bool {
        let mut state = self.state();
        if let (Some(id), Some(raw)) = (params["pageId"].as_str(), params.get("facts"))
            && !self.check_origin(&mut state, from, id, raw)
        {
            return false;
        }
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
            page.update(facts);
            self.changed.notify_one();
        }
        params["pageId"] = json!(page.row.page_id);
        if let Some(seq) = params["seq"].as_u64() {
            params["seq"] = json!(seq.saturating_add(page.link.offset));
        }
        true
    }

    async fn ask(&self, link: &Link, method: Method, params: Value) -> Result<Value, HostError> {
        let request = self.outgoing.ask_engine(link.connection, method, params);
        if method != CLOSE && method != SYNC {
            return request.await;
        }
        match timeout(Duration::from_secs(5), request).await {
            Ok(result) => result,
            Err(_) => {
                if let Some(supervisor) = self.supervisor.get() {
                    supervisor.unresponsive(link.connection);
                }
                Err(failed("The browser engine did not answer in time."))
            }
        }
    }

    fn retire(&self, link: Link) {
        if let Some(supervisor) = self.supervisor.get() {
            supervisor.release(link.connection, &link.physical);
        }
        if let Some(owner) = self.weak.upgrade() {
            mixdog_rt::spawn("agent-page-close", TaskClass::Work, async move {
                let _ = owner.ask(&link, CLOSE, json!({"pageId":link.physical,"reason":"agent"})).await;
            });
        }
    }

    fn remove(&self, predicate: impl Fn(&Page) -> bool) {
        let removed: Vec<_> = {
            let mut state = self.state();
            let removed: Vec<_> = state.pages.extract_if(.., |p| predicate(p)).collect();
            for page in &removed {
                if page.shared().is_some() {
                    self.unshare(&mut state, page.link.clone(), page.row.opened == Some(true));
                }
            }
            removed
        };
        for page in removed {
            self.forget(&page.row.page_id);
            if page.shared().is_none() {
                self.retire(page.link);
            }
        }
    }

    pub(crate) fn close_all(&self) {
        self.end_shares(|_, _| true);
        self.close_agents();
    }

    pub(crate) fn close_agents(&self) {
        let removed = {
            let mut state = self.state();
            state.generation += 1;
            state.lost.clear();
            state.pages.extract_if(.., |p| p.shared().is_none()).collect::<Vec<_>>()
        };
        for page in &removed {
            self.forget(&page.row.page_id);
        }
        self.outgoing.notify_desktops(Method("browser/agentPages/changed"), &self.list());
        if let Some(supervisor) = self.supervisor.get() {
            supervisor.end_agents();
        }
        for page in removed {
            if page.link.engine == Some(Kind::Here) {
                self.retire(page.link);
            }
        }
    }

    pub(crate) fn close(&self, physical: &str) {
        self.stop_outside(physical);
        self.surface_closed(physical);
        self.remove(|p| p.shared().is_none() && p.link.physical == physical);
    }

    fn idle(&self, p: &Page) -> bool {
        p.shared().is_none()
            && p.leases.is_empty()
            && !p.handing_over
            && !self.runner.get().and_then(Weak::upgrade).is_some_and(|r| r.taken_over(&p.row.session_id))
    }

    fn expire(&self) {
        self.expire_outside();
        self.remove(|p| self.idle(p) && p.used.elapsed() >= IDLE);
    }

    fn opening(&self, url: &str) -> &tokio::sync::Semaphore {
        &self.openings[usize::from(kind(url) == Kind::Here)]
    }

    // Both engines can finish at once. Make room and insert under the same directory lock.
    fn room(&self, state: &mut Directory, session: &str) -> Result<Option<Page>, HostError> {
        let own = state.pages.iter().filter(|p| p.shared().is_none());
        let full = own.clone().filter(|p| p.row.session_id == session).count() >= 8;
        if !full && own.count() < 24 {
            return Ok(None);
        }
        let (index, _) = state
            .pages
            .iter()
            .enumerate()
            .filter(|(_, p)| self.idle(p) && (!full || p.row.session_id == session))
            .min_by_key(|(_, p)| p.used)
            .ok_or_else(|| failed("All browser tabs are busy. Try again when one is free."))?;
        Ok(Some(state.pages.remove(index)))
    }

    async fn open(&self, url: &str) -> Result<Opening, HostError> {
        let owner = self.weak.upgrade().ok_or_else(gone)?;
        let engine = kind(url);
        let params = BrowserSurfaceAttachParams { url: url.into(), engine, page_id: None };
        mixdog_rt::spawn("agent-page-open", TaskClass::Work, async move {
            let supervisor = owner.supervisor.get().ok_or_else(gone)?;
            let (answer, connection) = supervisor.open(&params, None).await.map_err(CoreError::from)?;
            let link = Link { connection, physical: answer.page_id, engine: Some(engine), offset: 0 };
            if owner.state().pages.iter().any(|p| p.public_id() == link.physical) {
                return Err(failed("The browser returned an existing tab."));
            }
            let result = owner.ask(&link, SYNC, json!({"pageId":link.physical})).await;
            if let Ok(value) = &result
                && let Ok(facts) = serde_json::from_value::<PageFacts>(value["facts"].clone())
                && facts.page_id == link.physical
                && owner.available()
            {
                return Ok(Opening { owner, link: Some(link), facts });
            }
            owner.retire(link);
            Err(result.err().unwrap_or_else(gone))
        })
        .await
        .map_err(|_| gone())?
    }

    async fn resolve(&self, session: &str, lead: &str, params: Value) -> Result<Value, HostError> {
        let wanted: HostBrowserPagesResolveParams = serde_json::from_value(params).map_err(|_| gone())?;
        if let Some(open) = &wanted.open
            && open.own == Some(true)
        {
            let url = open.url.as_deref().ok_or_else(|| failed("open with own:true needs a URL."))?;
            self.can_open(session, lead).await?;
            let link = self.links().ok_or_else(gone)?;
            let id = link.open(session, lead, url).await?;
            return self.resolved(session, lead, id, true, wanted.lease);
        }
        let generation = self.state().generation;
        let tab = wanted.tab.and_then(|t| t.page_id);
        let existing = || {
            let state = self.state();
            let mut own = state.pages.iter().filter(|p| p.visible(session, lead));
            match tab.as_deref() {
                Some(name) => own.find(|p| p.row.tab_id == name || p.row.page_id == name),
                None => own.filter(|p| p.shared().is_none()).min_by_key(|p| (!p.active, std::cmp::Reverse(p.used))),
            }
            .map(|p| p.row.page_id.clone())
        };
        // A tab that is already open does not wait behind another engine's startup.
        let url = wanted.open.as_ref().and_then(|open| open.url.as_deref()).unwrap_or("about:blank");
        let mut guard = None;
        let found = if let Some(id) = existing() {
            Some(id)
        } else {
            guard = Some(self.opening(url).acquire().await.expect("semaphore is never closed"));
            if generation != self.state().generation || !self.switch.enabled() || !self.has_engine() {
                return Err(gone());
            }
            existing()
        };
        let created = found.is_none();
        let id = if let Some(id) = found {
            id
        } else {
            let numbered = tab.as_deref().is_some_and(shared::page_number);
            if let Some(name) = &tab
                && (wanted.open.is_none() || self.state().pages.iter().any(|p| p.row.page_id == *name || p.public_id() == *name))
            {
                return Err(gone());
            }

            let mut opened = self.open(url).await?;
            let mut state = self.state();
            if generation != state.generation || !self.switch.enabled() || !self.has_engine() {
                return Err(gone());
            }
            if state.pages.iter().any(|p| {
                tab.as_ref().is_some_and(|t| p.row.page_id == *t || p.public_id() == *t)
                    || (p.shared().is_none() && p.row.session_id == session && tab.as_ref().is_none_or(|t| p.row.tab_id == *t))
            }) {
                return Err(failed("Another command opened this tab. Try again."));
            }
            let removed = self.room(&mut state, session)?;
            state.next += 1;
            let id = format!("p{}", state.next);
            let link = opened.link.take().ok_or_else(gone)?;
            let mut facts = opened.facts.clone();
            facts.page_id.clone_from(&id);
            let background = wanted.background.unwrap_or(tab.is_some());
            facts.background = background;
            let row = PageDescriptor {
                session_id: session.into(),
                page_id: id.clone(),
                tab_id: if numbered { id.clone() } else { tab.unwrap_or_else(|| "v1".into()) },
                created: false,
                disposable: false,
                shared: None,
                outside: None,
                opened: None,
                background,
                facts,
            };
            state.pages.push(Page {
                link,
                row,
                owner: Ownership::Agent { lead: lead.to_owned() },
                scripted: false,
                running_scripts: 0,
                handing_over: false,
                active: false,
                used: Instant::now(),
                leases: HashSet::new(),
            });
            drop(state);
            if let Some(page) = removed {
                self.forget(&page.row.page_id);
                self.retire(page.link);
            }
            id
        };
        drop(guard);
        self.resolved(session, lead, id, created, wanted.lease)
    }

    fn resolved(
        &self,
        session: &str,
        lead: &str,
        id: String,
        created: bool,
        lease: Option<mixdog_app_protocol::v2::browser_engine::BrowserLeaseSpec>,
    ) -> Result<Value, HostError> {
        let mut state = self.state();
        let shared = state.pages.iter().any(|p| p.row.page_id == id && p.shared().is_some());
        for p in state.pages.iter_mut().filter(|p| p.visible(session, lead) && (!shared || p.shared().is_some())) {
            p.active = p.row.page_id == id;
        }
        let page = state.pages.iter_mut().find(|p| p.row.page_id == id).ok_or_else(gone)?;
        let lease = lease.map(|l| l.command_id);
        if let Some(key) = &lease {
            page.leases.insert(key.clone());
        }
        page.used = Instant::now();
        let mut row = page.row.clone();
        row.created = created;
        if row.opened == Some(true) {
            state.turns.entry(session.to_owned()).or_default().insert(id);
        }
        self.changed.notify_one();
        Ok(json!({"page":row,"leaseId":lease,"placement":"pending"}))
    }

    async fn move_page(&self, page: &Page, url: &str, params: &Value) -> Result<Value, HostError> {
        let _guard = self.opening(url).acquire().await.expect("semaphore is never closed");
        let check = |p: &Page| {
            if params["expect"]["documentId"] != p.row.facts.document_id {
                return Err(HostError::Rpc {
                    code: -32010,
                    message: "The document changed.".into(),
                    data: Some(json!({"reason":"document","facts":p.row.facts})),
                });
            }
            Ok(())
        };
        let same = |p: &Page| p.link.physical == page.link.physical && p.row.page_id == page.row.page_id;
        check(self.state().pages.iter().find(|p| same(p)).ok_or_else(gone)?)?;
        let mut opened = self.open(url).await?;
        let mut facts = opened.facts.clone();
        {
            let mut state = self.state();
            let current = state.pages.iter_mut().find(|p| same(p)).ok_or_else(gone)?;
            check(current)?;
            let mut link = opened.link.take().ok_or_else(gone)?;
            link.offset = current.row.facts.seq;
            current.link = link;
            current.facts(&mut facts);
            current.row.facts = facts.clone();
            current.scripted = false;
            current.running_scripts = 0;
            if let Some(runner) = self.runner.get().and_then(Weak::upgrade) {
                runner.page_moved(&current.row.page_id);
            }
        }
        self.changed.notify_one();
        self.retire(page.link.clone());
        Ok(json!({"facts":facts}))
    }

    fn end_handover(&self, id: &str) {
        if let Some(p) = self.state().pages.iter_mut().find(|p| p.row.page_id == id) {
            p.handing_over = false;
            p.used = Instant::now();
        }
    }

    async fn begin_handover(&self, session: &str, tab: &str) -> Result<Value, HostError> {
        let lead = self.lead(session).await;
        let page = {
            let mut state = self.state();
            let page = state
                .pages
                .iter_mut()
                .filter(|p| p.matches_tab(session, &lead, tab))
                .min_by_key(|p| (!p.active, std::cmp::Reverse(p.used)))
                .ok_or_else(gone)?;
            if page.handing_over || page.running_scripts != 0 || !page.leases.is_empty() {
                return Err(failed("The tab is busy."));
            }
            page.handing_over = true;
            page.clone()
        };
        let id = &page.row.page_id;
        // The caller may stop while the engine reloads. Only a delivered card keeps this hold.
        struct Pending<'a>(&'a AgentPages, Option<&'a str>);
        impl Drop for Pending<'_> {
            fn drop(&mut self) {
                if let Some(id) = self.1 {
                    self.0.end_handover(id);
                }
            }
        }
        let mut pending = Pending(self, Some(id));
        if page.scripted {
            // Waiting for quiet would strand a tab that updates continuously.
            timeout(Duration::from_secs(30), async {
                let params = json!({"pageId":page.link.physical,"kind":"reload","wait":false,"expect":{"documentId":page.row.facts.document_id}});
                let mut answer = self.ask(&page.link, Method("host/browser/page/navigate"), params).await?;
                loop {
                    let mut facts: PageFacts = serde_json::from_value(answer["facts"].clone()).map_err(|_| gone())?;
                    if !page.facts(&mut facts) || facts.fault.is_some() || facts.crashed || !facts.alive {
                        return Err(gone());
                    }
                    let read_document = {
                        let mut state = self.state();
                        let current = state.pages.iter_mut().find(|p| p.row.page_id == *id && p.link.physical == page.link.physical).ok_or_else(gone)?;
                        if facts.seq >= current.row.facts.seq {
                            current.update(facts);
                        }
                        let live = &current.row.facts;
                        if live.fault.is_some() || live.crashed || !live.alive {
                            return Err(gone());
                        }
                        let old = &page.row.facts;
                        let fresh = match (&old.load_id, &live.load_id) {
                            (Some(before), Some(now)) => before != now,
                            (None, None) => old.document_id != live.document_id,
                            (None, Some(now)) => now != &old.document_id,
                            (Some(_), None) => false,
                        };
                        let shown = document_is_showing(&answer, live);
                        if fresh && !current.scripted && (!live.main_frame_loading || shown) {
                            return Ok(());
                        }
                        fresh && live.main_frame_loading
                    };
                    sleep(Duration::from_millis(100)).await;
                    answer = if read_document {
                        self.ask(&page.link, Method("host/browser/page/read"), json!({"pageId":page.link.physical,"kind":"documents"})).await?
                    } else {
                        self.ask(&page.link, SYNC, json!({"pageId":page.link.physical})).await?
                    };
                }
            })
            .await
            .map_err(|_| failed("The page did not reload."))??;
            self.changed.notify_one();
        }
        pending.1 = None;
        Ok(json!({"pageId":id,"reloaded":page.scripted}))
    }

    async fn dispatch(&self, session: &str, method: Method, mut params: Value) -> Result<Value, HostError> {
        // An engine takes requests from the core that are none of an agent's, the person's sign-ins among them (ADR 0057).
        if !HOST_METHODS.contains(&method.as_str()) {
            return Err(gone());
        }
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
        let lead = self.lead(session).await;
        if let Some(id) = params["pageId"].as_str()
            && !self.state().pages.iter().any(|p| p.visible(session, &lead) && p.row.page_id == id)
        {
            return Err(gone());
        }
        match method.as_str() {
            "host/browser/pages/resolve" => return self.resolve(session, &lead, params).await,
            "host/browser/pages/list" => {
                let sites = self.own_sites(session, &lead).await;
                let state = self.state();
                let own = state.pages.iter().filter(|p| p.visible(session, &lead));
                let active = own.clone().find(|p| p.active && p.shared().is_none()).map(|p| &p.row.page_id);
                return Ok(json!({"pages":own.map(|p| &p.row).collect::<Vec<_>>(),"activePageId":active,"ownSites":sites}));
            }
            "host/browser/pages/surface" => {
                for p in self.state().pages.iter_mut().filter(|p| p.visible(session, &lead)) {
                    p.active = false;
                }
                self.changed.notify_one();
                return Ok(json!({}));
            }
            "host/browser/signIn" => return Ok(json!({})),
            _ => {}
        }
        let script = matches!(method.as_str(), "host/browser/page/eval" | "host/browser/ref/call") && !params["asset"].is_string();
        let page = {
            let mut state = self.state();
            let page = state.pages.iter_mut().find(|p| p.visible(session, &lead) && params["pageId"] == p.row.page_id).ok_or_else(gone)?;
            page.check(method, &params, script)?;
            if page.handing_over {
                return Err(failed("The person is using this page."));
            }
            // A script can install listeners even when it throws or its caller stops waiting.
            if script {
                page.running_scripts += 1;
                page.scripted = true;
            }
            page.clone()
        };
        if method == CLOSE {
            self.remove(|p| p.row.page_id == page.row.page_id);
            return Ok(json!({"closed":true}));
        }
        if method.as_str() == "host/browser/page/navigate"
            && let Some(url) = params["url"].as_str()
            && page.shared().is_none()
            && Some(kind(url)) != page.link.engine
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
        // A load notification can overtake the answer, including an error or cancellation.
        struct Script<'a>(&'a AgentPages, &'a Page);
        impl Drop for Script<'_> {
            fn drop(&mut self) {
                if let Some(current) = self.0.state().pages.iter_mut().find(|p| p.row.page_id == self.1.row.page_id && p.link.physical == self.1.link.physical)
                {
                    current.running_scripts -= 1;
                    current.scripted = true;
                }
            }
        }
        let _script = script.then(|| Script(self, &page));
        let mut result = self.ask(&page.link, method, params).await;
        // A lost connection can mean the input already ran, even if the disconnect removed the page first.
        if matches!(result, Err(HostError::Core(_))) {
            return result;
        }
        let missing = || if page.shared().is_some() { failed(NOT_OPEN) } else { gone() };
        let mut state = self.state();
        let index = state.pages.iter().position(|p| p.row.page_id == page.row.page_id && p.link.physical == page.link.physical).ok_or_else(missing)?;
        if page.shared().is_some() && (matches!(result, Err(HostError::Rpc { code: -32011, .. })) || !self.switch.enabled()) {
            self.end_shared(&mut state, index);
            // The runner replaces a page-gone code with advice for an agent tab.
            return Err(failed(NOT_OPEN));
        }
        if let Ok(answer) = &result
            && page.shared().is_some()
            && answer.get("facts").is_none()
        {
            return Err(missing());
        }
        let body = match &mut result {
            Ok(value) | Err(HostError::Rpc { data: Some(value), .. }) => value,
            _ => return result,
        };
        if let Some(raw) = body.get_mut("facts") {
            if !self.check_origin(&mut state, page.link.connection, &page.link.physical, raw) {
                return Err(missing());
            }
            let mut facts: PageFacts = serde_json::from_value(raw.clone()).map_err(|_| missing())?;
            if !page.facts(&mut facts) {
                return Err(missing());
            }
            *raw = json!(facts);
            let current = &mut state.pages[index];
            if facts.seq >= current.row.facts.seq && facts != current.row.facts {
                current.update(facts);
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
        if method.as_str() == "host/browser/page/context" {
            let session = params["sessionId"].as_str().ok_or_else(gone)?;
            let tab = params["tab"].as_str().unwrap_or_default();
            let lead = self.lead(session).await;
            let state = self.state();
            let page =
                state.pages.iter().filter(|p| p.matches_tab(session, &lead, tab)).min_by_key(|p| (!p.active, std::cmp::Reverse(p.used))).ok_or_else(gone)?;
            let mut context = json!({"title":page.row.facts.title,"url":page.row.facts.url});
            if page.shared().is_some() {
                context["shared"] = json!(true);
            }
            return Ok(context);
        }
        if method.as_str() == "host/browser/handover/begin" {
            if !self.available() {
                return Err(gone());
            }
            return self.begin_handover(params["sessionId"].as_str().ok_or_else(gone)?, params["tab"].as_str().unwrap_or_default()).await;
        }
        if method.as_str() == "host/browser/turn" {
            if matches!(params["op"].as_str(), Some("end" | "forget"))
                && let Some(session) = params["sessionId"].as_str()
            {
                self.turn_ended(session);
            }
            if params["op"] == "forget"
                && let Some(session) = params["sessionId"].as_str()
            {
                self.conversation_ended(session);
                for (index, lock) in self.openings.iter().enumerate() {
                    let _guard = lock.acquire().await.expect("semaphore is never closed");
                    self.remove(|p| p.shared().is_none() && p.row.session_id == session && usize::from(p.link.engine == Some(Kind::Here)) == index);
                }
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
        if method.as_str() == "host/browser/handover/end"
            && let Some(id) = params["pageId"].as_str()
        {
            self.end_handover(id);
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
