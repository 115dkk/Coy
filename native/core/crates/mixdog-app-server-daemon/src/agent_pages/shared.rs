use super::*;
use crate::engine_process::NoPage;
use mixdog_app_protocol::v2::browser_surface::{BrowserSurfaceShareParams, BrowserSurfaceShareResult};
use mixdog_browser_engine::approval::classify::origin_of_url;

const SHARE: Method = Method("host/browser/page/share");
const UNSHARE: Method = Method("host/browser/page/unshare");

pub(super) fn origin(url: &str) -> Option<String> {
    let (scheme, _) = url.trim().split_once(':')?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let site = origin_of_url(url);
    (!site.is_empty()).then_some(site)
}

#[derive(Clone)]
pub(super) enum Ownership {
    Agent { lead: String },
    Shared { lead: String, origin: String, desktop: ConnectionId },
}

impl Page {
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
        if script {
            return Err(failed("This tab belongs to the person. Run scripts only in a tab of your own."));
        }
        match method.as_str() {
            "host/browser/pages/close" => return Err(failed("This tab belongs to the person. Only the person can close it.")),
            "host/browser/page/navigate" => {
                if (params["kind"] == "url" && !params["url"].is_string())
                    || [&params["url"], &params["mailLink"]["url"]].iter().filter_map(|url| url.as_str()).any(|url| origin(url).as_deref() != Some(site))
                {
                    return Err(failed(&format!("This tab belongs to the person. It is shared for {site} alone: open other addresses in a tab of your own.")));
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
    desktop: ConnectionId,
    lead: String,
    site: String,
}

#[derive(Default)]
pub(super) struct Sharing {
    pending: Option<Pending>,
    // A revocation can arrive while a desktop request waits for the lead lookup or another grant.
    revision: u64,
    // A new share must not be undone by an older unshare still on its way to this engine.
    returning: std::collections::HashMap<(ConnectionId, String), CancellationToken>,
}

impl Sharing {
    pub(super) fn invalidate(&mut self) {
        self.revision += 1;
    }

    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }
}

impl AgentPages {
    pub(crate) fn shared_tabs(&self, lead: &str) -> Vec<mixdog_core::run_host::turn_reminders::SharedTab> {
        self.state()
            .pages
            .iter()
            .filter(|page| page.lead() == lead)
            .filter_map(|page| {
                Some(mixdog_core::run_host::turn_reminders::SharedTab {
                    id: page.row.page_id.clone(),
                    title: page.row.facts.title.clone(),
                    origin: page.shared()?.to_owned(),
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

    pub(crate) async fn share(self: &Arc<Self>, desktop: ConnectionId, params: BrowserSurfaceShareParams) -> Result<Value, NoPage> {
        let refused = || NoPage::Refused("This tab is not available to share.".into());
        let supervisor = self.supervisor.get().ok_or_else(refused)?;
        let held = || supervisor.held(params.engine, &params.page_id, desktop).ok_or_else(refused);
        let revision = self.state().sharing.revision;
        let connection = held()?;
        let matches = |link: &Link| link.connection == connection && link.physical == params.page_id;
        if !params.on {
            self.end_shares(|link, _, _| matches(link));
            return Ok(json!(BrowserSurfaceShareResult { shared: false }));
        }
        // The person has agreed to the page that they saw. The engine shares no other.
        let site = params.origin.as_deref().and_then(origin).ok_or_else(refused)?;
        if params.thread_id.trim().is_empty() || !self.available() {
            return Err(refused());
        }
        let _guard = self.sharing.acquire().await.expect("semaphore is never closed");
        let lead = self.lead(&params.thread_id).await;
        let link = Link { connection, engine: params.engine, physical: params.page_id.clone(), offset: 0 };
        let key = (connection, link.physical.clone());
        let waiting = {
            let mut state = self.state();
            if revision != state.sharing.revision || held()? != connection || !self.available() {
                return Err(refused());
            }
            if let Some(page) = state.pages.iter().find(|p| matches(&p.link)) {
                if page.shared().is_none() {
                    return Err(refused());
                }
                if page.lead() == lead {
                    return Ok(json!(BrowserSurfaceShareResult { shared: true }));
                }
            }
            if state.pages.iter().filter(|p| p.shared().is_some() && p.lead() == lead).count() >= 4 {
                return Err(NoPage::Refused("This conversation already has four shared tabs.".into()));
            }
            if let Some(index) = state.pages.iter().position(|p| matches(&p.link)) {
                self.end_shared(&mut state, index);
            }
            state.sharing.pending = Some(Pending { link: link.clone(), desktop, lead: lead.clone(), site: site.clone() });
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
            .map_err(|_| NoPage::TimedOut)?
            .map_err(|_| refused())?;
        let mut facts: PageFacts = serde_json::from_value(answer["facts"].clone()).map_err(|_| refused())?;
        let mut state = self.state();
        if state.sharing.pending.is_none()
            || held()? != connection
            || !self.available()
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
        facts.page_id.clone_from(&id);
        let row = PageDescriptor {
            page_id: id.clone(),
            tab_id: id,
            session_id: lead.clone(),
            created: false,
            disposable: false,
            background: facts.background,
            shared: Some(true),
            facts,
        };
        state.pages.push(Page {
            link,
            row,
            owner: Ownership::Shared { lead, origin: site, desktop },
            active: false,
            leases: HashSet::new(),
            used: Instant::now(),
            scripted: false,
            running_scripts: 0,
            handing_over: false,
        });
        self.changed.notify_one();
        Ok(json!(BrowserSurfaceShareResult { shared: true }))
    }

    pub(super) fn unshare(&self, state: &mut Directory, link: Link) {
        let Some(owner) = self.weak.upgrade() else { return };
        let key = (link.connection, link.physical.clone());
        let done = CancellationToken::new();
        let previous = state.sharing.returning.insert(key.clone(), done.clone());
        mixdog_rt::spawn("agent-page-unshare", TaskClass::Work, async move {
            if let Some(previous) = previous {
                previous.cancelled().await;
            }
            let _ = timeout(Duration::from_secs(5), owner.ask(&link, UNSHARE, json!({"pageId":link.physical}))).await;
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
        self.unshare(state, page.link);
    }

    pub(super) fn end_pending(&self, state: &mut Directory) {
        if let Some(pending) = state.sharing.pending.take() {
            self.unshare(state, pending.link);
        }
    }

    pub(super) fn end_shares(&self, matches: impl Fn(&Link, ConnectionId, &str) -> bool) {
        let mut state = self.state();
        state.sharing.invalidate();
        if state.sharing.pending.as_ref().is_some_and(|p| matches(&p.link, p.desktop, &p.lead)) {
            self.end_pending(&mut state);
        }
        for index in (0..state.pages.len()).rev() {
            let page = &state.pages[index];
            if let Ownership::Shared { desktop, lead, .. } = &page.owner
                && matches(&page.link, *desktop, lead)
            {
                self.end_shared(&mut state, index);
            }
        }
    }

    pub(crate) fn surface_closed(&self, page: &str) {
        self.end_shares(|link, _, _| link.physical == page);
    }

    pub(crate) fn attached(&self, from: ConnectionId, page: &str, desktop: ConnectionId) {
        self.end_shares(|link, holder, _| link.physical == page && (link.connection != from || holder != desktop));
    }

    pub(crate) fn share_ended(&self, from: ConnectionId, page: &str) {
        self.end_shares(|link, _, _| link.physical == page && link.connection == from);
    }

    pub(crate) fn conversation_ended(&self, id: &str) {
        self.end_shares(|_, _, lead| lead == id);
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
