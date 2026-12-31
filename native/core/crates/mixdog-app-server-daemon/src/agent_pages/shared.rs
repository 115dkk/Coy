use super::*;
use mixdog_app_protocol::v2::browser_surface::{BrowserSurfaceShareParams, BrowserSurfaceShareResult};
use mixdog_browser_engine::approval::classify::origin_of_url;
use mixdog_browser_engine::approval::requester::own_bot_of_session;
use mixdog_tools::policy::{SessionGrantRegistry, SessionGrants};

const SHARE: Method = Method("host/browser/page/share");
const UNSHARE: Method = Method("host/browser/page/unshare");

/// How long a tab may take to become the agent's. It waits for the shares of other sessions too.
const LENDING: Duration = Duration::from_secs(20);

pub(super) fn page_number(name: &str) -> bool {
    name.strip_prefix(['p', 'P']).is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

pub(crate) fn origin(url: &str) -> Option<String> {
    let (scheme, _) = url.trim().split_once(':')?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let site = origin_of_url(url);
    (!site.is_empty()).then_some(site)
}

// Only the top document has been checked. The ledger also reads addresses of failed requests and frames.
pub(super) fn keep_site(facts: &mut PageFacts, site: &str) {
    for address in facts.refused_requests.iter_mut().flatten().map(|r| &mut r.url).chain(facts.child_sessions.iter_mut().map(|c| &mut c.url)) {
        if origin(address).as_deref() != Some(site) {
            address.clear();
        }
    }
    if facts.favicon.as_deref().is_some_and(|url| !url.starts_with("data:") && origin(url).as_deref() != Some(site)) {
        facts.favicon = None;
    }
}

pub(crate) enum ShareRefusal {
    Full,
    Automation,
    Unavailable,
}

impl From<ShareRefusal> for CoreError {
    fn from(reason: ShareRefusal) -> Self {
        let code = match reason {
            ShareRefusal::Full => "full",
            ShareRefusal::Automation => "automation",
            ShareRefusal::Unavailable => "unavailable",
        };
        CoreError::DomainError { domain: "browser/surface/share".into(), code: Some(code.into()), message: None, detail: None }
    }
}

#[derive(Clone)]
pub(super) enum Ownership {
    Agent { lead: String },
    Shared { lead: String, origin: String, holder: Holder, grants: Arc<SessionGrantRegistry> },
}

#[derive(Clone, Copy)]
pub(super) enum Holder {
    Desktop(ConnectionId),
    Browser(Browser),
    Opened(Browser),
}

impl Holder {
    fn desktop(self) -> Option<ConnectionId> {
        match self {
            Self::Desktop(id) => Some(id),
            Self::Browser(_) | Self::Opened(_) => None,
        }
    }
}

impl Page {
    pub(super) fn browser(&self) -> Option<Browser> {
        match self.owner {
            Ownership::Shared { holder: Holder::Browser(browser) | Holder::Opened(browser), .. } => Some(browser),
            _ => None,
        }
    }

    pub(super) fn lead(&self) -> &str {
        match &self.owner {
            Ownership::Agent { lead } | Ownership::Shared { lead, .. } => lead,
        }
    }

    pub(super) fn shared(&self) -> Option<&str> {
        match &self.owner {
            Ownership::Shared { origin, .. } => Some(origin),
            Ownership::Agent { .. } => None,
        }
    }

    pub(super) fn visible(&self, session: &str, lead: &str) -> bool {
        match &self.owner {
            Ownership::Agent { .. } => self.row.session_id == session,
            Ownership::Shared { lead: owner, .. } => owner == lead,
        }
    }

    pub(super) fn matches_tab(&self, session: &str, lead: &str, name: &str) -> bool {
        self.visible(session, lead) && (if name.is_empty() { self.shared().is_none() } else { self.row.page_id == name || self.row.tab_id == name })
    }

    pub(super) fn check(&self, method: Method, params: &Value, script: bool) -> Result<(), HostError> {
        let Some(site) = self.shared() else { return Ok(()) };
        if self.browser().is_some() {
            let opened = self.row.opened == Some(true);
            if method == CLOSE && opened {
                return Ok(());
            }
            let navigate = method.as_str() == "host/browser/page/navigate";
            if script
                || !mixdog_app_protocol::v2::browser_link::REQUESTS.contains(&method.as_str())
                || (navigate && (!opened || params["kind"] != "url" || params["url"].as_str().and_then(crate::browser_link::address).is_none()))
            {
                return Err(HostError::Rpc { code: -32601, message: mixdog_browser_engine::runner::runner::OUTSIDE_TAB.into(), data: None });
            }
        }
        if script {
            return Err(failed("This tab belongs to the person. Run scripts only in a tab of your own."));
        }
        match method.as_str() {
            "host/browser/pages/close" => return Err(failed("This tab belongs to the person. Only the person can close it.")),
            "host/browser/page/navigate" => {
                if matches!(params["kind"].as_str(), Some("back" | "forward")) {
                    return Err(failed("Go to an address of this site instead."));
                }
                if (params["kind"] == "url" && !params["url"].is_string())
                    || [&params["url"], &params["mailLink"]["url"]].iter().filter_map(|url| url.as_str()).any(|url| origin(url).as_deref() != Some(site))
                {
                    return Err(failed("This tab belongs to the person. Open other addresses in a tab of your own."));
                }
            }
            "host/browser/page/stop"
            | "host/browser/page/eval"
            | "host/browser/page/read"
            | "host/browser/page/domQuiet"
            | "host/browser/page/renderCheckpoint"
            | "host/browser/page/dialog/answer"
            | "host/browser/page/sync"
            | "host/browser/snapshot"
            | "host/browser/revision"
            | "host/browser/ref/call"
            | "host/browser/ref/mint"
            | "host/browser/input/batch"
            | "host/browser/screenshot"
            | "host/browser/signIn" => {}
            _ => return Err(failed("This tab belongs to the person. Use a tab of your own for this action.")),
        }
        Ok(())
    }
}

// The engine can tell us the page left before the answer to share is polled.
struct Pending {
    link: Link,
    holder: Holder,
    lead: String,
    site: String,
}

#[derive(Default)]
pub(super) struct Sharing {
    pending: Option<Pending>,
    // Before the lead lookup finishes, remember which conversations ended during it.
    waiting: std::collections::HashMap<u64, Waiting>,
    next: u64,
    // A new share must not be undone by an older unshare still on its way to this engine.
    returning: std::collections::HashMap<(ConnectionId, String), CancellationToken>,
}

struct Waiting {
    link: Link,
    holder: Holder,
    ended: HashSet<String>,
}

struct Ticket<'a>(&'a AgentPages, u64);

impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        self.0.state().sharing.waiting.remove(&self.1);
    }
}

impl Sharing {
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some() || !self.waiting.is_empty()
    }
}

impl AgentPages {
    // The directory owns a grant registry per share. A late card can only write to the retired registry.
    pub(crate) fn shared_page(&self, id: &str) -> Option<SessionGrants> {
        let state = self.state();
        let page = state.pages.iter().find(|p| p.row.page_id == id)?;
        let Ownership::Shared { grants, .. } = &page.owner else { return None };
        Some(SessionGrants::of(grants.clone(), format!("{}:{id}", self.run.as_str())))
    }

    pub(crate) fn shared_tabs(&self, lead: &str) -> Vec<mixdog_core::run_host::turn_reminders::SharedTab> {
        self.state()
            .pages
            .iter()
            .filter(|page| page.lead() == lead)
            .filter_map(|page| {
                let site = page.shared()?;
                Some(mixdog_core::run_host::turn_reminders::SharedTab {
                    id: page.row.page_id.clone(),
                    run: self.run.as_str().to_owned(),
                    title: mixdog_browser_policy::redaction::redact_browser_text(&page.row.facts.title),
                    origin: site.to_owned(),
                })
            })
            .collect()
    }

    pub(super) async fn lead(&self, session: &str) -> String {
        match self.leads.get() {
            Some(leads) => leads.runtime_owner(&ThreadId::from(session)).await,
            None => session.to_owned(),
        }
    }

    pub(crate) async fn share(self: &Arc<Self>, desktop: ConnectionId, params: BrowserSurfaceShareParams) -> Result<Value, ShareRefusal> {
        let refused = || ShareRefusal::Unavailable;
        let supervisor = self.supervisor.get().ok_or_else(refused)?;
        let held = || supervisor.held(params.engine, &params.page_id, desktop).ok_or_else(refused);
        if !params.on {
            let connection = held()?;
            self.end_shares(|link, _| link.connection == connection && link.physical == params.page_id);
            return Ok(json!(BrowserSurfaceShareResult { shared: false }));
        }
        // The person has agreed to the page that they saw. The engine shares no other.
        let site = params.origin.as_deref().and_then(origin).ok_or_else(refused)?;
        let link = Link { connection: held()?, engine: Some(params.engine), physical: params.page_id.clone(), offset: 0 };
        let link_connection = link.connection;
        self.lend_tab(Holder::Desktop(desktop), link, site, &params.thread_id, || held().ok() == Some(link_connection)).await?;
        Ok(json!(BrowserSurfaceShareResult { shared: true }))
    }

    pub(crate) async fn accept_offer(self: &Arc<Self>, offer: &crate::browser_link::Offer, thread: &str) -> Result<Value, ShareRefusal> {
        self.lend_offered(offer, thread).await?;
        Ok(json!(BrowserSurfaceShareResult { shared: true }))
    }

    async fn lend_offered(self: &Arc<Self>, offer: &crate::browser_link::Offer, thread: &str) -> Result<String, ShareRefusal> {
        let link = Link { connection: offer.from, engine: None, physical: offer.page.clone(), offset: 0 };
        self.lend_tab(Holder::Browser(offer.row.browser), link, offer.row.origin.clone(), thread, || !offer.revoked.is_cancelled()).await
    }

    /// The tab that an agent has asked for, once the person has agreed.
    pub(crate) async fn lend_front(self: &Arc<Self>, offer: &crate::browser_link::Offer, session: &str) -> Result<String, HostError> {
        timeout(LENDING, self.lend_offered(offer, session)).await.map_err(|_| gone())?.map_err(Self::open_refusal)
    }

    pub(crate) fn already_shared(&self, from: ConnectionId, id: &str) -> bool {
        self.state().pages.iter().any(|p| p.link.connection == from && p.link.physical == id)
    }

    pub(crate) fn decline(&self, offer: &crate::browser_link::Offer) {
        let link = Link { connection: offer.from, engine: None, physical: offer.page.clone(), offset: 0 };
        self.unshare(&mut self.state(), link, false);
    }

    pub(crate) fn stop_outside(&self, id: &str) {
        let mut state = self.state();
        if let Some(index) = state.pages.iter().position(|p| p.browser().is_some() && p.row.page_id == id) {
            self.end_shared(&mut state, index);
        }
    }

    pub(super) async fn human(&self, thread: &str, lead: &str) -> Result<(), ShareRefusal> {
        // The caller scope already includes unattended runs. Read it before locking the directory.
        let callers = self.leads.get().ok_or(ShareRefusal::Unavailable)?;
        if !own_bot_of_session(thread).is_empty() || !own_bot_of_session(lead).is_empty() {
            return Err(ShareRefusal::Automation);
        }
        let caller = callers.memory_caller(&ThreadId::from(lead)).await;
        match caller["kind"].as_str() {
            Some("human") => {}
            Some("agent" | "room-member") => return Err(ShareRefusal::Automation),
            Some("headless") if caller["agentId"].as_str().is_some_and(|id| !id.is_empty()) => return Err(ShareRefusal::Automation),
            _ => return Err(ShareRefusal::Unavailable),
        }
        Ok(())
    }

    pub(crate) async fn lend_opened(
        self: &Arc<Self>,
        browser: Browser,
        from: ConnectionId,
        page: String,
        site: String,
        session: &str,
        revoked: &CancellationToken,
    ) -> Result<String, HostError> {
        let link = Link { connection: from, engine: None, physical: page, offset: 0 };
        // It waits for shares of other sessions too. Dropping it closes the window.
        let lent = self.lend_tab(Holder::Opened(browser), link, site, session, || !revoked.is_cancelled());
        timeout(LENDING, lent).await.map_err(|_| gone())?.map_err(Self::open_refusal)
    }

    async fn lend_tab(
        self: &Arc<Self>,
        holder: Holder,
        link: Link,
        site: String,
        thread: &str,
        held: impl Fn() -> bool + Send + Sync,
    ) -> Result<String, ShareRefusal> {
        let refused = || ShareRefusal::Unavailable;
        let available = || self.switch.enabled() && (link.engine.is_none() || self.has_engine()) && held();
        if thread.trim().is_empty() || !available() {
            return Err(refused());
        }
        let ticket = {
            let mut state = self.state();
            if !available() {
                return Err(refused());
            }
            state.sharing.next += 1;
            let id = state.sharing.next;
            state.sharing.waiting.insert(id, Waiting { link: link.clone(), holder, ended: HashSet::new() });
            Ticket(self, id)
        };
        self.changed.notify_one();
        let connection = link.connection;
        let matches = |other: &Link| other.connection == connection && other.physical == link.physical;
        let _guard = self.sharing.acquire().await.expect("semaphore is never closed");
        let lead = self.lead(thread).await;
        self.human(thread, &lead).await?;
        let key = (connection, link.physical.clone());
        let waiting = {
            let mut state = self.state();
            let request = state.sharing.waiting.remove(&ticket.1).ok_or_else(refused)?;
            if request.ended.contains(&lead) || !available() {
                return Err(refused());
            }
            if let Some(page) = state.pages.iter().find(|p| matches(&p.link)) {
                if page.shared().is_none() || link.engine.is_none() {
                    return Err(refused());
                }
                if page.lead() == lead {
                    return Ok(page.row.page_id.clone());
                }
            }
            if state.pages.iter().filter(|p| p.shared().is_some() && p.lead() == lead).count() >= 4 {
                return Err(ShareRefusal::Full);
            }
            if let Some(index) = state.pages.iter().position(|p| matches(&p.link)) {
                self.end_shared(&mut state, index);
            }
            state.sharing.pending = Some(Pending { link: link.clone(), holder, lead: lead.clone(), site: site.clone() });
            state.sharing.returning.get(&key).cloned()
        };
        self.changed.notify_one();
        // Cancellation of the desktop request must not leave a grant in the engine.
        struct Grant<'a>(&'a AgentPages);
        impl Drop for Grant<'_> {
            fn drop(&mut self) {
                self.0.end_pending(&mut self.0.state());
            }
        }
        let _grant = Grant(self);
        if let Some(done) = waiting {
            done.cancelled().await;
        }
        if self.state().sharing.pending.is_none() {
            return Err(refused());
        }
        let answer = timeout(Duration::from_secs(5), self.ask(&link, SHARE, json!({"pageId":link.physical,"origin":site})))
            .await
            .map_err(|_| refused())?
            .map_err(|_| refused())?;
        let mut facts: PageFacts = serde_json::from_value(answer["facts"].clone()).map_err(|_| refused())?;
        let mut state = self.state();
        if state.sharing.pending.is_none()
            || !available()
            || facts.page_id != link.physical
            || origin(&facts.url).as_deref() != Some(&site)
            || !facts.alive
            || facts.crashed
        {
            return Err(refused());
        }
        state.sharing.pending = None;
        state.next += 1;
        let id = format!("p{}", state.next);
        keep_site(&mut facts, &site);
        facts.page_id.clone_from(&id);
        let row = PageDescriptor {
            page_id: id.clone(),
            tab_id: id.clone(),
            session_id: lead.clone(),
            created: false,
            disposable: false,
            background: facts.background,
            shared: Some(true),
            outside: link.engine.is_none().then_some(true),
            opened: matches!(holder, Holder::Opened(_)).then_some(true),
            facts,
        };
        state.pages.push(Page {
            link,
            row,
            owner: Ownership::Shared { lead, origin: site, holder, grants: SessionGrantRegistry::new() },
            active: false,
            leases: HashSet::new(),
            used: Instant::now(),
            scripted: false,
            running_scripts: 0,
            handing_over: false,
        });
        self.changed.notify_one();
        Ok(id)
    }

    pub(super) fn unshare(&self, state: &mut Directory, link: Link, opened: bool) {
        let Some(owner) = self.weak.upgrade() else { return };
        let key = (link.connection, link.physical.clone());
        let done = CancellationToken::new();
        let previous = state.sharing.returning.insert(key.clone(), done.clone());
        mixdog_rt::spawn("agent-page-unshare", TaskClass::Work, async move {
            if let Some(previous) = previous {
                previous.cancelled().await;
            }
            let method = if opened { Method("host/browser/link/close") } else { UNSHARE };
            let _ = timeout(Duration::from_secs(5), owner.ask(&link, method, json!({"pageId":link.physical}))).await;
            done.cancel();
            let mut state = owner.state();
            if state.sharing.returning.get(&key).is_some_and(CancellationToken::is_cancelled) {
                state.sharing.returning.remove(&key);
            }
        });
    }

    pub(super) fn end_shared(&self, state: &mut Directory, index: usize) {
        let page = state.pages.remove(index);
        self.forget(&page.row.page_id);
        self.unshare(state, page.link, page.row.opened == Some(true));
    }

    pub(super) fn end_pending(&self, state: &mut Directory) {
        if let Some(pending) = state.sharing.pending.take() {
            self.unshare(state, pending.link, matches!(pending.holder, Holder::Opened(_)));
        }
    }

    pub(super) fn end_shares(&self, matches: impl Fn(&Link, Option<ConnectionId>) -> bool) {
        let mut state = self.state();
        state.sharing.waiting.retain(|_, w| !matches(&w.link, w.holder.desktop()));
        self.end_matching(&mut state, |link, desktop, _| matches(link, desktop));
    }

    fn end_matching(&self, state: &mut Directory, matches: impl Fn(&Link, Option<ConnectionId>, &str) -> bool) {
        if state.sharing.pending.as_ref().is_some_and(|p| matches(&p.link, p.holder.desktop(), &p.lead)) {
            self.end_pending(state);
        }
        for index in (0..state.pages.len()).rev() {
            let page = &state.pages[index];
            if let Ownership::Shared { holder, lead, .. } = &page.owner
                && matches(&page.link, holder.desktop(), lead)
            {
                self.end_shared(state, index);
            }
        }
    }

    pub(crate) async fn end_site(&self, browser: Browser, site: Option<&str>) {
        let done = {
            let mut state = self.state();
            let mut returning = Vec::new();
            for index in (0..state.pages.len()).rev() {
                let page = &state.pages[index];
                if page.browser() == Some(browser) && site.is_none_or(|s| page.shared() == Some(s)) {
                    let key = (page.link.connection, page.link.physical.clone());
                    self.end_shared(&mut state, index);
                    if let Some(done) = state.sharing.returning.get(&key) {
                        returning.push(done.clone());
                    }
                }
            }
            returning
        };
        for token in done {
            token.cancelled().await;
        }
    }

    pub(crate) fn surface_closed(&self, page: &str) {
        self.end_shares(|link, _| link.engine.is_some() && link.physical == page);
    }

    pub(crate) fn attached(&self, from: ConnectionId, page: &str, desktop: ConnectionId) {
        self.end_shares(|link, holder| link.engine.is_some() && link.physical == page && (link.connection != from || holder != Some(desktop)));
    }

    pub(crate) fn share_ended(&self, from: ConnectionId, page: &str) {
        self.end_shares(|link, _| link.physical == page && link.connection == from);
    }

    pub(crate) fn conversation_ended(&self, id: &str) {
        if let Some(link) = self.links() {
            link.conversation_ended(id);
        }
        let mut state = self.state();
        for waiting in state.sharing.waiting.values_mut() {
            waiting.ended.insert(id.to_owned());
        }
        self.end_matching(&mut state, |_, _, lead| lead == id);
    }

    pub(super) fn check_origin(&self, state: &mut Directory, from: ConnectionId, id: &str, facts: &Value) -> bool {
        let matches = |link: &Link| link.physical == id && link.connection == from;
        let valid = |site: &str| facts["url"].as_str().and_then(origin).as_deref() == Some(site) && facts["pageId"] == id;
        if let Some(pending) = &state.sharing.pending
            && matches(&pending.link)
            && !valid(&pending.site)
        {
            self.end_pending(state);
            return false;
        }
        if let Some(index) = state.pages.iter().position(|p| matches(&p.link) && p.shared().is_some_and(|site| !valid(site))) {
            self.end_shared(state, index);
            return false;
        }
        true
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use mixdog_browser_engine::fake::page_facts;

    struct On;
    #[async_trait]
    impl BrowserSwitch for On {
        fn enabled(&self) -> bool {
            true
        }
        async fn off(&self) {
            std::future::pending().await
        }
    }

    pub(crate) fn directory() -> Arc<AgentPages> {
        directory_of(Outgoing::new())
    }

    pub(crate) fn directory_of(outgoing: Arc<Outgoing>) -> Arc<AgentPages> {
        AgentPages::new(outgoing.clone(), outgoing, Arc::new(On), "test-run".into())
    }

    pub(crate) fn lend(pages: &AgentPages, id: &str, lead: &str) {
        let row = serde_json::from_value(json!({"pageId":id,"tabId":id,"sessionId":lead,"background":false,
            "shared":true,"facts":page_facts(id,1)}))
        .unwrap();
        pages.state().pages.push(Page {
            link: Link { connection: ConnectionId(99), engine: Some(Kind::Web), physical: id.into(), offset: 0 },
            row,
            owner: Ownership::Shared {
                lead: lead.into(),
                origin: "https://a.test".into(),
                holder: Holder::Desktop(ConnectionId(98)),
                grants: SessionGrantRegistry::new(),
            },
            active: false,
            leases: HashSet::new(),
            used: Instant::now(),
            scripted: false,
            running_scripts: 0,
            handing_over: false,
        });
    }

    #[tokio::test]
    async fn shared_tab_approval_recognizes_the_persons_web_page_only_in_its_conversation() {
        let pages = directory();
        lend(&pages, "p1", "a");
        assert!(pages.web_page("a", "p1").await);
        assert!(!pages.web_page("b", "p1").await);
        let _tokens = mixdog_rt::testing::tokens();
        let grants = pages.shared_page("p1").unwrap();
        let key = mixdog_tools::policy::GrantKey::Tool("browser".into());
        assert!(grants.grant("a", &key, "life"));
        assert!(pages.shared_page("p1").unwrap().has("a", &key, "life"));
        pages.conversation_ended("a");
        assert!(pages.shared_page("p1").is_none());
        assert!(!pages.web_page("a", "p1").await);
        lend(&pages, "p1", "a");
        assert!(!pages.shared_page("p1").unwrap().has("a", &key, "life"));
    }

    #[tokio::test]
    async fn shared_tab_history_does_not_reach_the_engine_in_either_direction() {
        let pages = directory();
        lend(&pages, "p1", "a");
        let state = pages.state();
        for kind in ["back", "forward"] {
            let error = state.pages[0].check(Method("host/browser/page/navigate"), &json!({"kind":kind}), false).unwrap_err();
            assert!(matches!(error, HostError::Rpc {code:-32000,message,..} if message == "Go to an address of this site instead."));
        }
    }

    /// The engines answer more than an agent may ask. What the runner's own interface does not name does not even reach a page that is the agent's.
    #[tokio::test]
    async fn an_agent_cannot_put_a_sign_in_or_take_one_away() {
        let pages = directory();
        lend(&pages, "p1", "a");
        lend(&pages, "p2", "a");
        {
            let mut state = pages.state();
            state.pages[0].owner = Ownership::Agent { lead: "a".into() };
            // One that a browser has shared makes the tool available without an engine.
            let Ownership::Shared { holder, .. } = &mut state.pages[1].owner else { unreachable!() };
            *holder = Holder::Browser(Browser::Firefox);
        }
        let ask = |method| pages.dispatch("a", Method(method), json!({"pageId":"p1", "site":"a.test", "cookies":[]}));
        for method in ["host/browser/signIns/put", "host/browser/signIns/forget", "browser/signIns/take"] {
            assert!(!HOST_METHODS.contains(&method));
            assert!(matches!(ask(method).await, Err(HostError::Rpc { code: -32011, .. })), "{method}");
        }
        // The page itself is there: another request goes on to its engine, which this test does not have.
        assert!(matches!(ask("host/browser/revision").await, Err(HostError::Core(_))));
    }

    #[test]
    fn shared_tab_facts_omit_other_sites_before_the_ledger() {
        let pages = directory();
        lend(&pages, "p1", "a");
        let mut facts = page_facts("p1", 2);
        facts["refusedRequests"] = json!([{"url":"https://else.test/private","reason":"left"},{"url":"https://a.test/ok","reason":"blocked"}]);
        facts["childSessions"] = json!([{"sessionId":"child","frameId":"frame","url":"https://else.test/private"}]);
        facts["favicon"] = json!("https://else.test/private");
        let mut params = json!({"pageId":"p1","seq":2,"facts":facts});
        assert!(pages.accept(ConnectionId(99), &mut params));
        assert_eq!(params["facts"]["refusedRequests"][0], json!({"url":"","reason":"left"}));
        assert_eq!(params["facts"]["refusedRequests"][1]["url"], "https://a.test/ok");
        assert!(!params.to_string().contains("private"));
    }

    #[test]
    fn shared_tab_title_in_the_reminder_is_redacted() {
        let pages = directory();
        lend(&pages, "p1", "a");
        let mut facts = page_facts("p1", 2);
        facts["title"] = json!("Inbox ?token=private");
        assert!(pages.accept(ConnectionId(99), &mut json!({"pageId":"p1","seq":2,"facts":facts})));
        assert_eq!(pages.shared_tabs("a")[0].title, "Inbox ?token=[REDACTED]");
    }
    #[tokio::test]
    async fn another_host_cannot_change_or_end_the_tab_and_the_accepting_desktop_can_leave() {
        mixdog_rt::testing::tokens();
        let pages = directory();
        lend(&pages, "p1", "lead");
        {
            let mut state = pages.state();
            let page = &mut state.pages[0];
            page.link.engine = None;
            page.link.physical = "same".into();
            let Ownership::Shared { holder, .. } = &mut page.owner else { unreachable!() };
            *holder = Holder::Browser(Browser::Edge);
        }
        let mut params = json!({"pageId":"same","facts":page_facts("same",2)});
        params["facts"]["url"] = json!("https://another.test");
        assert!(!pages.accept(ConnectionId(100), &mut params));
        pages.share_ended(ConnectionId(100), "same");
        pages.disconnected(ConnectionId(98));
        pages.surface_closed("same");
        let row = &pages.list()["pages"][0];
        assert_eq!(row["browser"], "edge");
        assert!(row.get("engine").is_none());
        assert_eq!(row["pageId"], "p1");
        assert!(pages.available());
        pages.stop_outside("p1");
        assert!(!pages.available());
    }

    #[tokio::test]
    async fn leaving_the_origin_during_acceptance_voids_even_a_later_same_origin_answer() {
        mixdog_rt::testing::tokens();
        let pages = directory();
        let from = ConnectionId(99);
        pages.state().sharing.pending = Some(Pending {
            link: Link { connection: from, engine: None, physical: "page".into(), offset: 0 },
            holder: Holder::Browser(Browser::Chrome),
            lead: "lead".into(),
            site: "https://a.test".into(),
        });
        for url in ["https://a.test:8443", "https://a.test"] {
            let mut facts = page_facts("page", 1);
            facts["url"] = json!(url);
            assert!(!pages.accept(from, &mut json!({"pageId":"page","facts":facts})));
            assert!(pages.state().sharing.pending.is_none());
        }
    }
}
