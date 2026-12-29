use super::*;
use crate::agent_pages::failed;
use mixdog_core_api::HostError;
use mixdog_rt::time::timeout;
use std::path::PathBuf;
use tokio::sync::oneshot;

/// How long a page may take from the start of its browser, and how long one waits for its turn before that.
const LIMIT: Duration = Duration::from_secs(25);
/// A browser whose add-on has not answered is not started again for so long, or its windows would pile up.
const SILENCE: Duration = Duration::from_secs(1800);
/// A page that comes after its opening has been given up is closed for so long.
const LATE: Duration = Duration::from_secs(60);

pub(super) struct Request {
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
        let Some(r) = self.requests.iter_mut().find(|r| r.browser == browser && !r.revoked.is_cancelled()) else {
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
            let _ = tx.send(Err(format!("The site went to {site}, which the person has not allowed. They may be signed out.")));
            return None;
        }
        let key = (from, p.page_id);
        r.claimed = Some(key.clone());
        let _ = tx.send(Ok(key));
        None
    }

    /// The window of an opening that has failed. With two of them nobody knows which one is the person's own.
    fn stray(&mut self, browser: Browser) -> Option<(ConnectionId, String)> {
        let request = self.requests.iter_mut().find(|r| r.browser == browser)?;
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
        self.browsers.iter().filter(|b| b.found && b.on && b.browser != Browser::Firefox && !b.sites.is_empty())
    }

    fn description(&self) -> Option<String> {
        let sites = self.allowed().flat_map(|b| b.sites.iter().map(|s| format!("{s} ({:?})", b.browser))).collect::<Vec<_>>();
        (!sites.is_empty()).then(|| format!("Sites that you may open in the person's own browser with own:true: {}", sites.join(", ")))
    }

    fn choose(&self, site: &str) -> Result<Browser, HostError> {
        self.allowed().find(|b| b.sites.iter().any(|s| s == site)).map(|b| b.browser).ok_or_else(|| {
            let text = self.description().unwrap_or_else(|| "No sites are allowed.".into());
            failed(&format!("The person has not allowed this site. {text}"))
        })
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
        self.lock().allowed().next().is_some()
    }

    pub(crate) fn description(&self) -> Option<String> {
        self.lock().description()
    }

    pub(crate) fn conversation_ended(&self, lead: &str) {
        self.lock().cancel(|_, _, owner| owner == lead);
    }

    pub(crate) async fn open(&self, session: &str, lead: &str, raw: &str) -> Result<String, HostError> {
        let url = address(raw).ok_or_else(|| failed("Use an HTTP or HTTPS address without a username or password."))?;
        let site = origin(&url).expect("checked address");
        let browser = self.lock().choose(&site)?;
        if self.lock().silent.get(&browser).is_some_and(|at| at.elapsed() < SILENCE) {
            return Err(failed(&format!("The Coy extension in {browser:?} did not answer the last time. Ask the person to look whether it is switched on.")));
        }
        let stopped = || failed("The browser opening was cancelled.");
        let run = async {
            let gate = &self.openings[usize::from(browser == Browser::Edge)];
            let turn = timeout(LIMIT, gate.acquire()).await;
            let _permit = turn.map_err(|_| failed(&format!("{browser:?} is opening another page. Try again.")))?.expect("never closed");
            self.pages.can_open(session, lead).await?;
            let (tx, rx) = oneshot::channel();
            let revoked = CancellationToken::new();
            let program: PathBuf = {
                let mut state = self.lock();
                if state.choose(&site)? != browser {
                    return Err(stopped());
                }
                let program = state.programs.get(&browser).cloned().ok_or_else(stopped)?;
                state.requests.push(Request {
                    browser,
                    site: site.clone(),
                    lead: lead.to_owned(),
                    revoked: revoked.clone(),
                    answer: Some(tx),
                    claimed: None,
                    strays: vec![],
                });
                program
            };
            // The guard goes before the permit, even when the command future is dropped.
            struct Waiting<'a>(&'a BrowserLink, Browser, CancellationToken);
            impl Drop for Waiting<'_> {
                fn drop(&mut self) {
                    self.2.cancel();
                    self.0.lock().requests.retain(|r| r.browser != self.1);
                }
            }
            let _waiting = Waiting(self, browser, revoked.clone());
            let launch = self.launch.clone();
            let active = revoked.clone();
            let work = async {
                on_lane_wait(self.io, &revoked, move |_| !active.is_cancelled() && launch.start(&program, &format!("--app={url}")).is_ok())
                    .await
                    .ok()
                    .filter(|started| *started)
                    .ok_or_else(|| failed(&format!("{browser:?} could not be started.")))?;
                let answer = match timeout(LIMIT, rx).await {
                    Ok(answer) => answer.map_err(|_| stopped())?,
                    Err(_) => Err(String::new()),
                };
                let (from, page) = match answer {
                    Ok(page) => page,
                    Err(reason) => return Err(failed(&self.astray(browser, reason))),
                };
                self.pages.lend_opened(browser, from, page, site, session, &revoked).await
            };
            tokio::select! {
                biased;
                () = revoked.cancelled() => Err(stopped()),
                result = work => result,
            }
        };
        tokio::select! {
            biased;
            () = self.stop.cancelled() => Err(stopped()),
            result = run => result,
        }
    }

    /// Closes the window that has not led to the site, and says why there is no page.
    fn astray(&self, browser: Browser, reason: String) -> String {
        let stray = self.lock().stray(browser);
        let reason = match (&stray, reason.is_empty()) {
            (_, false) => reason,
            (Some(_), true) => "The site went to another address, which the person has not allowed. They may be signed out.".into(),
            (None, true) => format!("{browser:?} has started, but its Coy extension did not answer."),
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
