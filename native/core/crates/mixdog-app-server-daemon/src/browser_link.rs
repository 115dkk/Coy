//! The browser owns the process. Only the permission to join and the tabs offered here belong to the core.
mod registration;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use mixdog_app_protocol::v2::browser_link::*;
use mixdog_app_server::Outgoing;
use mixdog_core_api::call::{Caller, CoreRequest};
use mixdog_core_api::ids::{ConnectionId, HostId, Method};
use mixdog_core_api::service::Admit;
use mixdog_core_api::{CoreError, DomainService, Reply};
use mixdog_core_base::support::{decode, on_lane_wait, wrong_method};
use mixdog_core_config::config::Config;
use mixdog_protocol::Origin;
use mixdog_rt::time::{Instant, sleep_until};
use mixdog_rt::{CancellationToken, MaintenanceIo, TaskClass};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::agent_pages::{AgentPages, ShareRefusal, origin};
use crate::connection_close::ConnectionOwner;
use crate::engine_process::{CoreDoor, Door, WayIn};
use registration::System;

const JOIN: &str = "browser/link/join";
const SET: &str = "browser/link/set";
const LIST: &str = "browser/link/list";
const ANSWER: &str = "browser/link/answer";
const STOP: &str = "browser/link/stop";
const OFFER: &str = "host/browser/link/offer";
const WITHDRAW: &str = "host/browser/link/withdraw";
const LIFETIME: Duration = Duration::from_secs(30);

fn refused(code: &'static str) -> CoreError {
    CoreError::DomainError { domain: "browser/link".into(), code: Some(code.into()), message: None, detail: None }
}

struct Host {
    id: HostId,
    from: Option<ConnectionId>,
    browser: Browser,
    _version: String,
    expires: Instant,
    _way: WayIn,
}

#[derive(Clone)]
pub(crate) struct Offer {
    pub from: ConnectionId,
    pub page: String,
    pub row: BrowserLinkOffer,
    pub revoked: CancellationToken,
    answering: bool,
}

#[derive(Default)]
struct Registry {
    hosts: Vec<Host>,
    offers: Vec<Offer>,
    browsers: Vec<BrowserLinkStatus>,
}

impl Registry {
    fn enabled(&self, browser: Browser) -> bool {
        self.browsers.iter().any(|b| b.browser == browser && b.on && b.found)
    }

    fn list(&self) -> Value {
        let mut browsers = self.browsers.clone();
        for b in &mut browsers {
            b.joined = self.hosts.iter().filter(|h| h.browser == b.browser && h.from.is_some()).count() as u32;
        }
        let offers = self.offers.iter().filter(|o| !o.answering).map(|o| o.row.clone()).collect();
        json!(BrowserLinks { browsers, offers })
    }

    fn expire(&mut self) {
        self.hosts.retain(|h| h.from.is_some() || h.expires > Instant::now());
    }

    fn join(&mut self, door: &dyn Door, p: BrowserLinkJoinParams) -> Result<BrowserLinkJoinResult, CoreError> {
        if p.protocol != PROTOCOL || p.version.len() > 128 || semver::Version::parse(&p.version).is_err() {
            return Err(refused("outdated"));
        }
        self.expire();
        if !self.enabled(p.browser) || self.hosts.iter().filter(|h| h.from.is_none()).count() >= 8 {
            return Err(refused("off"));
        }
        let id = HostId::from(format!("{HOST_PREFIX}{:032x}", rand::random::<u128>()));
        let way = door.way_in(&id).ok_or_else(|| refused("off"))?;
        let result = BrowserLinkJoinResult { host_id: id.as_str().into(), endpoint: way.endpoint.clone(), token: way.token.clone() };
        self.hosts.push(Host { id, from: None, browser: p.browser, _version: p.version, expires: Instant::now() + LIFETIME, _way: way });
        Ok(result)
    }

    fn claim(&mut self, from: ConnectionId, id: &Value) -> bool {
        self.expire();
        let Some(host) = self.hosts.iter_mut().find(|h| h.from.is_none() && h.id.as_str() == id.as_str().unwrap_or_default()) else { return false };
        host.from = Some(from);
        true
    }

    fn remove(&mut self, from: ConnectionId, page: Option<&str>) -> bool {
        let mut changed = false;
        self.offers.retain(|o| {
            if o.from == from && page.is_none_or(|id| o.page == id) {
                o.revoked.cancel();
                changed = true;
                false
            } else {
                true
            }
        });
        if page.is_none() {
            self.hosts.retain(|h| {
                let keep = h.from != Some(from);
                changed |= !keep;
                keep
            });
        }
        changed
    }

    fn offer(&mut self, from: ConnectionId, p: HostBrowserLinkOfferParams) -> bool {
        let Some(host) = self.hosts.iter().find(|h| h.from == Some(from)) else { return false };
        if !self.enabled(host.browser)
            || p.page_id.len() != 32
            || !p.page_id.bytes().all(|b| b.is_ascii_hexdigit())
            || p.title.len() > 8192
            || p.url.len() > 65536
            || self.offers.len() >= 64
            || self.offers.iter().any(|o| o.from == from && o.page == p.page_id)
        {
            return false;
        }
        let Some(origin) = origin(&p.url) else { return false };
        let row = BrowserLinkOffer { offer_id: format!("{:032x}", rand::random::<u128>()), browser: host.browser, title: p.title, origin };
        self.offers.push(Offer { from, page: p.page_id, row, revoked: CancellationToken::new(), answering: false });
        true
    }
}

pub(crate) struct BrowserLink {
    state: Arc<Mutex<Registry>>,
    config: Config,
    door: Arc<CoreDoor>,
    outgoing: Arc<Outgoing>,
    pages: Arc<AgentPages>,
    system: System,
    io: MaintenanceIo,
    changing: Semaphore,
    weak: std::sync::Weak<Self>,
}

impl BrowserLink {
    pub(crate) fn new(config: Config, door: Arc<CoreDoor>, outgoing: Arc<Outgoing>, pages: Arc<AgentPages>, system: System, io: MaintenanceIo) -> Arc<Self> {
        Arc::new_cyclic(|weak| Self { state: Arc::default(), config, door, outgoing, pages, system, io, changing: Semaphore::new(1), weak: weak.clone() })
    }

    // Composing a core for a one-shot command must not touch the person's registrations.
    pub(crate) async fn start(&self) {
        let _ = self.refresh(None).await;
    }

    pub(crate) fn system(data: &Path, program: &Path) -> System {
        System::new(data, program)
    }

    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn changed(&self) {
        self.outgoing.notify_desktops(Method("browser/link/changed"), &self.lock().list());
    }

    async fn refresh(&self, edit: Option<BrowserLinkSetParams>) -> Result<Value, CoreError> {
        let _permit = self.changing.acquire().await.expect("not closed");
        if let Some(p) = &edit {
            let (browser, on) = (p.browser, p.on);
            self.config
                .update(move |doc| {
                    let mut switches = doc.get("browserLink").cloned().unwrap_or_default();
                    if !switches.is_object() {
                        switches = json!({});
                    }
                    for key in Browser::ALL {
                        if !switches[key.key()].is_boolean() {
                            switches[key.key()] = json!(false);
                        }
                    }
                    switches[browser.key()] = json!(on);
                    doc.insert("browserLink".into(), switches);
                    Ok(())
                })
                .await
                .map_err(|_| refused("registration"))?;
        }
        let config = self.config.get("browserLink").unwrap_or_default();
        if let Some(p) = &edit
            && !p.on
        {
            let mut state = self.lock();
            let closed: Vec<_> = state.hosts.iter().filter(|h| h.browser == p.browser).filter_map(|h| h.from).collect();
            for id in &closed {
                state.remove(*id, None);
            }
            state.hosts.retain(|h| h.browser != p.browser);
            for b in &mut state.browsers {
                if b.browser == p.browser {
                    b.on = false;
                }
            }
            drop(state);
            for id in closed {
                self.pages.disconnected(id);
            }
            self.changed();
        }
        let system = self.system.clone();
        let write = edit.as_ref().map(|p| p.browser);
        let (rows, failed) = on_lane_wait(self.io, &CancellationToken::new(), move |lane| registration::apply(&system, lane, &config, write)).await?;
        let mut state = self.lock();
        let changed = state.browsers != rows;
        state.browsers = rows;
        let closed: Vec<_> = state.hosts.iter().filter(|h| !state.enabled(h.browser)).filter_map(|h| h.from).collect();
        for id in &closed {
            state.remove(*id, None);
        }
        let Registry { hosts, browsers, .. } = &mut *state;
        hosts.retain(|h| browsers.iter().any(|b| b.browser == h.browser && b.on && b.found));
        let list = state.list();
        drop(state);
        for id in closed {
            self.pages.disconnected(id);
        }
        if changed {
            self.changed();
        }
        if failed {
            return Err(refused("registration"));
        }
        Ok(list)
    }

    fn join(&self, p: BrowserLinkJoinParams) -> Result<Value, CoreError> {
        let result = self.lock().join(&*self.door, p)?;
        let deadline = Instant::now() + LIFETIME;
        let state = Arc::downgrade(&self.state);
        mixdog_rt::spawn("browser-link-token", TaskClass::Work, async move {
            sleep_until(deadline).await;
            if let Some(state) = state.upgrade() {
                state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).expire();
            }
        });
        Ok(json!(result))
    }

    pub(crate) fn ended(&self, from: ConnectionId, page: &str) {
        if self.lock().remove(from, Some(page)) {
            self.changed();
        }
        self.pages.share_ended(from, page);
    }

    async fn answer(&self, p: BrowserLinkAnswerParams) -> Result<Value, CoreError> {
        let offer = {
            let mut state = self.lock();
            let offer = state.offers.iter_mut().find(|o| o.row.offer_id == p.offer_id && !o.answering).ok_or(ShareRefusal::Unavailable)?;
            offer.answering = true;
            offer.clone()
        };
        self.changed();
        struct Finish<'a>(&'a BrowserLink, &'a Offer);
        impl Drop for Finish<'_> {
            fn drop(&mut self) {
                self.0.lock().offers.retain(|o| o.row.offer_id != self.1.row.offer_id);
            }
        }
        let _finish = Finish(self, &offer);
        if let Some(thread) = p.thread_id {
            return self.pages.accept_offer(&offer, &thread).await.map_err(Into::into);
        }
        self.pages.decline(&offer);
        Ok(json!({"shared":false}))
    }
}

impl ConnectionOwner for BrowserLink {
    fn connection_closed(&self, from: ConnectionId) {
        if self.lock().remove(from, None) {
            self.changed();
        }
    }
}

#[async_trait]
impl DomainService for BrowserLink {
    fn methods(&self) -> &'static [&'static str] {
        &[JOIN, LIST, SET, ANSWER, STOP, OFFER, WITHDRAW]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        let method = req.method.as_str();
        match req.ctx.caller {
            Caller::Connection(id) if req.ctx.origin == Origin::Local && req.ctx.window.is_none() && (method == JOIN || self.pages.desktop(id)) => {}
            _ => return Err(CoreError::PermissionDenied { method: method.into(), origin: req.ctx.origin }),
        }
        let result = match method {
            JOIN => self.join(decode(&req)?)?,
            SET => {
                // Once a switch is saved, finish revoking connections even if the desktop drops its request.
                let edit = decode(&req)?;
                let link = self.weak.upgrade().ok_or_else(|| refused("registration"))?;
                mixdog_rt::spawn("browser-link-set", TaskClass::Work, async move { link.refresh(Some(edit)).await })
                    .await
                    .map_err(|_| refused("registration"))??
            }
            LIST => self.lock().list(),
            ANSWER => self.answer(decode(&req)?).await?,
            STOP => {
                let p: BrowserLinkStopParams = decode(&req)?;
                self.pages.stop_outside(&p.page_id);
                json!({})
            }
            _ => return Err(wrong_method("browser/link", method)),
        };
        Ok(Reply::Value(result))
    }

    fn notify(&self, method: Method, params: Value, from: ConnectionId) -> Admit {
        let changed = match method.as_str() {
            "browser/link/claimed" => self.lock().claim(from, &params),
            OFFER => serde_json::from_value(params)
                .is_ok_and(|p: HostBrowserLinkOfferParams| !self.pages.already_shared(from, &p.page_id) && self.lock().offer(from, p)),
            WITHDRAW => {
                let joined = self.lock().hosts.iter().any(|h| h.from == Some(from));
                if joined && let Ok(p) = serde_json::from_value::<HostBrowserLinkWithdrawParams>(params) {
                    self.ended(from, &p.page_id);
                }
                false
            }
            _ => false,
        };
        if changed {
            self.changed();
        }
        Admit::Accepted
    }
}
