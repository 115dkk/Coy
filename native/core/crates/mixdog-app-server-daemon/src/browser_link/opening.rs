use super::*;
use crate::agent_pages::failed;
use mixdog_core_api::HostError;
use mixdog_rt::time::timeout;
use mixdog_tools::desktop::own_browser::{Allowed, Wanted, ask_person};
use std::path::PathBuf;
use tokio::sync::oneshot;

/// How long a page may take from the start of its browser, and how long one waits for its turn before that.
const LIMIT: Duration = Duration::from_secs(25);
/// Firefox brings back all that the person had open before its add-ons run.
const START: Duration = Duration::from_secs(60);
/// How long the add-on in Firefox waits for a page. It is to answer within [`LIMIT`].
const PAGE: Duration = Duration::from_secs(20);
/// A browser whose add-on has not answered is not started again for so long, or its windows would pile up.
const SILENCE: Duration = Duration::from_secs(1800);
/// A page that comes after its opening has been given up is closed for so long.
const LATE: Duration = Duration::from_secs(60);

const NO_ANSWER: &str = "Firefox did not answer as expected. Try again, or use a tab of your own.";

type Answer = oneshot::Receiver<Result<(ConnectionId, String), String>>;

fn stopped() -> HostError {
    failed("The browser opening was cancelled.")
}

fn gone_to(site: &str) -> String {
    format!("The site went to {site}, which the person has not allowed. They may be signed out.")
}

/// Takes the request away again, also when the command is dropped. The guard goes before the permit.
struct Waiting<'a>(&'a BrowserLink, u64, CancellationToken);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.2.cancel();
        self.0.lock().requests.retain(|r| r.id != self.1);
    }
}

pub(super) struct Request {
    id: u64,
    browser: Browser,
    site: String,
    lead: String,
    revoked: CancellationToken,
    answer: Option<oneshot::Sender<Result<(ConnectionId, String), String>>>,
    claimed: Option<(ConnectionId, String)>,
    /// Windows that have come up meanwhile and show something else.
    strays: Vec<(ConnectionId, String)>,
}

impl Registry {
    fn expect(&mut self, browser: Browser, site: &str, lead: &str, revoked: &CancellationToken) -> u64 {
        self.asked += 1;
        let (site, lead, revoked) = (site.to_owned(), lead.to_owned(), revoked.clone());
        self.requests.push(Request { id: self.asked, browser, site, lead, revoked, answer: None, claimed: None, strays: vec![] });
        self.asked
    }

    fn request(&mut self, id: u64) -> Option<&mut Request> {
        self.requests.iter_mut().find(|r| r.id == id)
    }

    /// The person can have more than one Firefox. The one that came last is the one they are at, as far as anybody can tell.
    fn newest(&self, browser: Browser) -> Option<ConnectionId> {
        self.hosts.iter().rev().filter(|h| h.browser == browser).find_map(|h| h.from)
    }

    fn check_silence(&self, browser: Browser) -> Result<(), HostError> {
        if self.silent.get(&browser).is_some_and(|at| at.elapsed() < SILENCE) {
            return Err(failed(&format!("The Coy extension in {browser:?} did not answer the last time. Ask the person to look whether it is switched on.")));
        }
        Ok(())
    }

    fn keeps(&self, browser: Browser, site: &str) -> bool {
        self.allowed().any(|b| b.browser == browser && b.sites.iter().any(|s| s == site))
    }

    pub(super) fn cancel(&mut self, matches: impl Fn(Browser, &str, &str) -> bool) {
        for r in &self.requests {
            if matches(r.browser, &r.site, &r.lead) {
                r.revoked.cancel();
            }
        }
    }

    pub(super) fn reserved(&self, from: ConnectionId, page: &str) -> bool {
        self.requests.iter().any(|r| r.claimed.as_ref().is_some_and(|(id, name)| *id == from && name == page))
    }

    pub(super) fn withdrawn(&self, from: ConnectionId, page: Option<&str>) {
        for r in &self.requests {
            if r.claimed.as_ref().is_some_and(|(id, name)| *id == from && page.is_none_or(|p| p == name)) {
                r.revoked.cancel();
            }
        }
    }

    /// The window that nobody waits for any more, to be closed.
    pub(super) fn opened(&mut self, from: ConnectionId, p: HostBrowserLinkOpenedParams) -> Option<(ConnectionId, String)> {
        let host = self.hosts.iter().find(|h| h.from == Some(from))?;
        if !self.enabled(host.browser) || !self.fresh(from, &p.page_id, &p.url, &p.title) {
            return None;
        }
        let browser = host.browser;
        self.late.retain(|(_, _, at)| at.elapsed() < LATE);
        let Some(r) = self.requests.iter_mut().find(|r| r.browser == browser && r.answer.is_some() && !r.revoked.is_cancelled()) else {
            let site = origin(&p.url)?;
            let index = self.late.iter().position(|(b, s, _)| *b == browser && *s == site)?;
            self.late.remove(index);
            return Some((from, p.page_id));
        };
        // No address: the add-on may not see it. The site may still come, for example after a sign-in that needs nobody.
        if p.url.is_empty() {
            r.strays.push((from, p.page_id));
            return None;
        }
        let site = origin(&p.url)?;
        let tx = r.answer.take()?;
        if site != r.site {
            r.strays = vec![(from, p.page_id)];
            let _ = tx.send(Err(gone_to(&site)));
            return None;
        }
        let key = (from, p.page_id);
        r.claimed = Some(key.clone());
        let _ = tx.send(Ok(key));
        None
    }

    /// The window of an opening that has failed. With two of them nobody knows which one is the person's own.
    fn stray(&mut self, id: u64) -> Option<(ConnectionId, String)> {
        let request = self.requests.iter_mut().find(|r| r.id == id)?;
        let browser = request.browser;
        let strays = std::mem::take(&mut request.strays);
        if strays.is_empty() {
            self.late.push((browser, request.site.clone(), Instant::now()));
        }
        if strays.is_empty() && !self.hosts.iter().any(|h| h.browser == browser && h.from.is_some()) {
            self.silent.insert(browser, Instant::now());
        }
        <[_; 1]>::try_from(strays).ok().map(|[one]| one)
    }

    fn allowed(&self) -> impl Iterator<Item = &BrowserLinkStatus> {
        self.browsers.iter().filter(|b| b.found && b.on && !b.sites.is_empty())
    }

    fn description(&self) -> Option<String> {
        let sites = self.allowed().flat_map(|b| b.sites.iter().map(|s| format!("{s} ({:?})", b.browser))).collect::<Vec<_>>();
        let sites = (!sites.is_empty()).then(|| format!("Sites that you may open in the person's own browser with own:true: {}", sites.join(", ")));
        let asks = self.enabled(Browser::Firefox).then(|| {
            "With own:true you may ask for any other site in the person's Firefox by its url, also when Firefox is closed, and without a url for the tab in front there. Coy asks the person first.".to_owned()
        });
        let lines = sites.into_iter().chain(asks).collect::<Vec<_>>();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// The browser for a site, and whether the person has to be asked about it.
    fn choose(&self, site: &str) -> Result<(Browser, bool), HostError> {
        if let Some(b) = self.allowed().find(|b| b.sites.iter().any(|s| s == site)) {
            return Ok((b.browser, false));
        }
        // The add-on in Chrome and Edge sees only sites that the person has allowed there.
        if self.enabled(Browser::Firefox) {
            return Ok((Browser::Firefox, true));
        }
        let text = self.description().unwrap_or_else(|| "No sites are allowed.".into());
        Err(failed(&format!("The person has not allowed this site. {text}")))
    }
}

pub(crate) fn address(raw: &str) -> Option<String> {
    let site = origin(raw)?;
    let parsed = reqwest::Url::parse(raw).ok()?;
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.origin().ascii_serialization() != site {
        return None;
    }
    let url = parsed.to_string();
    (url.starts_with("https://") || url.starts_with("http://")).then_some(url)
}

impl BrowserLink {
    pub(crate) fn available(&self) -> bool {
        let state = self.lock();
        state.enabled(Browser::Firefox) || state.allowed().next().is_some()
    }

    pub(crate) fn description(&self) -> Option<String> {
        self.lock().description()
    }

    pub(crate) fn conversation_ended(&self, lead: &str) {
        self.lock().cancel(|_, _, owner| owner == lead);
    }

    /// Opens an address, or takes the tab in front where there is none. The person is asked first unless they have allowed the site for good.
    pub(crate) async fn open(&self, session: &str, lead: &str, raw: Option<&str>) -> Result<String, HostError> {
        let run = async {
            match raw {
                Some(raw) => self.open_site(session, lead, raw).await,
                None => self.front_tab(session, lead).await,
            }
        };
        tokio::select! {
            biased;
            () = self.stop.cancelled() => Err(stopped()),
            result = run => result,
        }
    }

    async fn open_site(&self, session: &str, lead: &str, raw: &str) -> Result<String, HostError> {
        let url = address(raw).ok_or_else(|| failed("Use an HTTP or HTTPS address without a username or password."))?;
        let site = origin(&url).expect("checked address");
        let revoked = CancellationToken::new();
        let (browser, asks, registration) = {
            let mut state = self.lock();
            let (browser, asks) = state.choose(&site)?;
            state.check_silence(browser)?;
            // A switch or a forgotten site must also reach an answered question waiting for its turn.
            let id = state.expect(browser, &site, lead, &revoked);
            (browser, asks, Waiting(self, id, revoked.clone()))
        };
        if asks {
            self.pages.can_open(session, lead).await?;
            self.ask_for(browser, &site, session, &url, &registration).await?;
        }
        let turn = tokio::select! {
            biased;
            () = revoked.cancelled() => return Err(stopped()),
            turn = timeout(LIMIT, self.openings[browser as usize].acquire()) => turn,
        };
        let _permit = turn.map_err(|_| failed(&format!("{browser:?} is opening another page. Try again.")))?.expect("never closed");
        let waiting = registration;
        self.pages.can_open(session, lead).await?;
        let (tx, answer) = oneshot::channel();
        let program = {
            let mut state = self.lock();
            if revoked.is_cancelled() || !state.enabled(browser) || (!asks && !state.keeps(browser, &site)) {
                return Err(stopped());
            }
            state.check_silence(browser)?;
            let program = state.programs.get(&browser).cloned().ok_or_else(stopped)?;
            state.request(waiting.1).ok_or_else(stopped)?.answer = Some(tx);
            program
        };
        let work = async {
            let (from, page) = match browser {
                Browser::Firefox => self.tab_in_firefox(program, &url, &site, &waiting).await?,
                Browser::Chrome | Browser::Edge => self.window_of(browser, program, &url, answer, &waiting).await?,
            };
            self.pages.lend_opened(browser, from, page, site, session, &revoked).await
        };
        tokio::select! {
            biased;
            () = revoked.cancelled() => Err(stopped()),
            result = work => result,
        }
    }

    async fn question(&self, session: &str, browser: Browser, wanted: Wanted<'_>, id: u64) -> Result<Allowed, HostError> {
        let _hold = crate::compose_browser_engine::hold_card(&self.access.cards, &format!("own-browser-{id}"), &session.into());
        self.access.cards.drained().await;
        ask_person(browser.key(), wanted).await.map_err(|why| failed(&why))
    }

    async fn ask_for(&self, browser: Browser, site: &str, session: &str, url: &str, waiting: &Waiting<'_>) -> Result<(), HostError> {
        let keep = self.room_for(browser, site);
        let allowed = tokio::select! {
            biased;
            () = waiting.2.cancelled() => return Err(stopped()),
            answer = self.question(session, browser, Wanted::Site { url, keep }, waiting.1) => answer?,
        };
        if allowed == Allowed::Always {
            let _permit = self.changing.acquire().await.expect("not closed");
            if waiting.2.is_cancelled() {
                return Err(stopped());
            }
            // Where it cannot be kept the answer holds for this once, and the next opening asks again.
            let _ = self.save_site(browser, site, true).await;
        }
        Ok(())
    }

    /// Chrome and Edge show the address in a window of its own, and the add-on tells of it.
    async fn window_of(
        &self,
        browser: Browser,
        program: PathBuf,
        url: &str,
        answer: Answer,
        waiting: &Waiting<'_>,
    ) -> Result<(ConnectionId, String), HostError> {
        let (launch, active, argument) = (self.launch.clone(), waiting.2.clone(), format!("--app={url}"));
        on_lane_wait(self.io, &waiting.2, move |_| !active.is_cancelled() && launch.start(&program, Some(&argument)).is_ok())
            .await
            .ok()
            .filter(|started| *started)
            .ok_or_else(|| failed(&format!("{browser:?} could not be started.")))?;
        let answer = match timeout(LIMIT, answer).await {
            Ok(answer) => answer.map_err(|_| stopped())?,
            Err(_) => Err(String::new()),
        };
        answer.map_err(|reason| failed(&self.astray(waiting.1, reason)))
    }

    async fn tab_in_firefox(&self, program: PathBuf, url: &str, site: &str, waiting: &Waiting<'_>) -> Result<(ConnectionId, String), HostError> {
        let from = self.firefox(program, waiting).await?;
        let params = HostBrowserLinkOpenParams { url: url.to_owned(), timeout_ms: PAGE.as_millis() as u32 };
        let opened: HostBrowserLinkOpenResult = self.ask_firefox(from, "host/browser/link/open", json!(params)).await?;
        let Some(page) = opened.page_id.filter(|_| opened.origin == site) else {
            let site = origin(&opened.origin).unwrap_or_else(|| "another address".into());
            return Err(failed(&gone_to(&site)));
        };
        let mut state = self.lock();
        if !state.fresh(from, &page, &opened.origin, &opened.title) {
            return Err(failed(NO_ANSWER));
        }
        state.request(waiting.1).ok_or_else(stopped)?.claimed = Some((from, page.clone()));
        Ok((from, page))
    }

    /// The Firefox whose add-on is connected. One that is off is started as the person starts it, with their own tabs, and stays on afterwards: ended
    /// by Coy it would put its few tabs in the place of those that the person can still restore.
    async fn firefox(&self, program: PathBuf, waiting: &Waiting<'_>) -> Result<ConnectionId, HostError> {
        let mut joined = std::pin::pin!(self.joined.notified());
        joined.as_mut().enable();
        if let Some(from) = self.lock().newest(Browser::Firefox) {
            return Ok(from);
        }
        let (launch, active) = (self.launch.clone(), waiting.2.clone());
        // A second start brings up a window that nobody has asked for.
        let runs = on_lane_wait(self.io, &waiting.2, move |_| {
            let runs = launch.runs(&program);
            (runs || !active.is_cancelled() && launch.start(&program, None).is_ok()).then_some(runs)
        });
        let runs = runs.await.ok().flatten().ok_or_else(|| failed("Firefox could not be started."))?;
        let end = Instant::now() + if runs { LIMIT } else { START };
        loop {
            if let Some(from) = self.lock().newest(Browser::Firefox) {
                return Ok(from);
            }
            tokio::select! {
                () = joined.as_mut() => {
                    joined.set(self.joined.notified());
                    joined.as_mut().enable();
                }
                () = sleep_until(end) => break,
            }
        }
        self.lock().silent.insert(Browser::Firefox, Instant::now());
        Err(failed(if runs {
            "Firefox is running, but its Coy extension is not connected. Ask the person to look whether it is there and switched on."
        } else {
            "Firefox has started, but its Coy extension did not answer. One that was loaded as a temporary add-on is gone after a restart of Firefox. Tell the person."
        }))
    }

    async fn ask_firefox<T: serde::de::DeserializeOwned>(&self, from: ConnectionId, method: &'static str, params: Value) -> Result<T, HostError> {
        let answer = match timeout(LIMIT, self.outgoing.ask_engine(from, Method(method), params)).await {
            Ok(Ok(answer)) => answer,
            // An add-on or a `coy` of an older version, which the browser has loaded before the update.
            Ok(Err(HostError::Rpc { code: -32601, .. } | HostError::Core(_))) => {
                return Err(failed(
                    "The Coy extension in Firefox does not know this yet, or is no longer connected. Ask the person to load it again or to restart Firefox.",
                ));
            }
            Ok(Err(HostError::Rpc { message, .. })) => return Err(failed(&message)),
            Err(_) => return Err(failed(NO_ANSWER)),
        };
        serde_json::from_value(answer).map_err(|_| failed(NO_ANSWER))
    }

    /// The tab that the person has in front. They learn of it by its address and title, and until they agree the agent learns nothing.
    async fn front_tab(&self, session: &str, lead: &str) -> Result<String, HostError> {
        let browser = Browser::Firefox;
        self.pages.can_open(session, lead).await?;
        if !self.lock().enabled(browser) {
            return Err(failed("Coy may not use Firefox. The person switches it on in Coy, in Settings under General."));
        }
        let from = self.lock().newest(browser);
        let from = from.ok_or_else(|| failed("Firefox is not running, or its Coy extension is not connected. Give a url to open a page there."))?;
        let params = HostBrowserLinkCurrentParams { timeout_ms: PAGE.as_millis() as u32 };
        let tab: HostBrowserLinkCurrentResult = self.ask_firefox(from, "host/browser/link/current", json!(params)).await?;
        let revoked = CancellationToken::new();
        let row = BrowserLinkOffer { always: false, offer_id: String::new(), browser, title: tab.title, origin: tab.origin };
        let offer = Offer { from, page: tab.page_id, row, revoked: revoked.clone(), answering: true };
        // The add-on holds the tab for as long as the question stands, and lets go of it unless it is lent.
        struct Held<'a>(&'a BrowserLink, &'a Offer, bool);
        impl Drop for Held<'_> {
            fn drop(&mut self) {
                if !self.2 {
                    self.0.pages.decline(self.1);
                }
            }
        }
        let mut held = Held(self, &offer, false);
        let waiting = {
            let mut state = self.lock();
            let (site, title) = (&offer.row.origin, &offer.row.title);
            if !state.enabled(browser) || origin(site).as_ref() != Some(site) || !state.fresh(from, &offer.page, site, title) {
                return Err(failed(NO_ANSWER));
            }
            let id = state.expect(browser, site, lead, &revoked);
            state.request(id).expect("just made").claimed = Some((from, offer.page.clone()));
            Waiting(self, id, revoked.clone())
        };
        let work = async {
            let wanted = Wanted::Tab { origin: &offer.row.origin, title: &offer.row.title };
            mixdog_browser_policy::url_policy::normalize_agent_url(&offer.row.origin, &self.access.urls, None, 0).map_err(|why| failed(&why.reason))?;
            self.question(session, browser, wanted, waiting.1).await?;
            self.pages.lend_front(&offer, session).await
        };
        let page = tokio::select! {
            biased;
            () = revoked.cancelled() => Err(failed("The tab was closed or went to another site before the person had answered.")),
            result = work => result,
        }?;
        held.2 = true;
        Ok(page)
    }

    /// Closes the window that has not led to the site, and says why there is no page.
    fn astray(&self, id: u64, reason: String) -> String {
        let (stray, browser) = {
            let mut state = self.lock();
            let browser = state.request(id).map(|r| r.browser);
            (state.stray(id), browser)
        };
        let reason = match (&stray, reason.is_empty()) {
            (_, false) => reason,
            (Some(_), true) => "The site went to another address, which the person has not allowed. They may be signed out.".into(),
            (None, true) => format!("{} has started, but its Coy extension did not answer.", browser.map_or("The browser".into(), |b| format!("{b:?}"))),
        };
        self.close(stray);
        reason
    }

    /// The add-on leaves a window alone that the person is at.
    pub(super) fn close(&self, window: Option<(ConnectionId, String)>) {
        let (Some((from, page)), Some(link)) = (window, self.weak.upgrade()) else { return };
        mixdog_rt::spawn("browser-link-stray", TaskClass::Work, async move {
            let close = link.outgoing.ask_engine(from, Method("host/browser/link/close"), json!({"pageId":page}));
            let _ = timeout(Duration::from_secs(5), close).await;
        });
    }
}
