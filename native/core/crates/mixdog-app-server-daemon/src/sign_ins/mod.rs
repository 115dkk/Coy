//! A person takes the sign-in of one site they name over from their own Firefox into Coy's engines (ADR 0057).
//!
//! The person types the site, and Firefox is asked for that one alone. No list of its sites is made, for that would be what the person
//! visits. The values go to the engines of the web over their own connections and are nowhere else: not in an answer, an event, an error or
//! the log. Only the desktop's window on this computer asks for any of this.
//!
//! What was taken over is noted in a file of its own and not in the settings, which others read. The note says which engine has which site.
//! It is made when the engine has kept the cookies, and where one failed that may have them all the same: what an engine knows can always
//! be seen here and taken away again.

pub mod firefox;
mod record;
pub(crate) mod site;

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::Weak;
use std::time::Duration;

use async_trait::async_trait;
use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignInTarget;
use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignIns;
use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignInsForgetParams;
use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignInsTakeParams;
use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignInsTakeResult;
use mixdog_app_protocol::v2::browser_sign_ins::HostBrowserSignInsPutParams;
use mixdog_app_protocol::v2::browser_sign_ins::HostBrowserSignInsPutResult;
use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceEngine;
use mixdog_app_server::Outgoing;
use mixdog_core_api::CoreError;
use mixdog_core_api::DomainService;
use mixdog_core_api::Reply;
use mixdog_core_api::call::Caller;
use mixdog_core_api::call::CoreRequest;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::Method;
use mixdog_core_api::service::Admit;
use mixdog_core_base::support::decode;
use mixdog_core_base::support::invalid;
use mixdog_core_base::support::on_lane_wait;
use mixdog_core_base::support::wrong_method;
use mixdog_protocol::Origin;
use mixdog_rt::CancellationToken;
use mixdog_rt::MaintenanceIo;
use mixdog_rt::TaskClass;
use mixdog_rt::time::now_ms;
use mixdog_rt::time::timeout;
use serde_json::Value;
use serde_json::json;
use tokio::sync::OwnedSemaphorePermit;
use tokio::sync::Semaphore;
use tokio::sync::watch;

use crate::engine_process::EngineSupervisor;
use crate::engine_process::errand::Disk;
use crate::engine_process::errand::Ending;
use crate::engine_process::errand::FORGET;
use crate::engine_process::errand::PUT;
use crate::engine_process::errand::is_gecko;
use firefox::Cookie;
use firefox::Places;
use record::Record;

const READ: &str = "browser/signIns/read";
const TAKE: &str = "browser/signIns/take";
const FORGET_SITE: &str = "browser/signIns/forget";
/// Below the core's data folder: the note, and for as long as it is read a copy of Firefox's cookies.
const FOLDER: &str = "sign-ins";
const NOTE: &str = "taken.json";
/// The longest the core's own end waits for the note.
const SETTLES: Duration = Duration::from_secs(1);

/// Why nothing was taken over. The desktop has the words for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// No Firefox here has kept a cookie, or its store cannot be read.
    NoFirefox,
    BadSite(site::NoSite),
    /// Firefox has no cookie of the site that lasts. Whoever is signed in there all the same is so only until Firefox is closed.
    Nothing,
    /// Another one is being taken over.
    Busy,
    /// An engine did not take it, or did not end well, so that nothing is on the disk.
    Engine,
}

impl From<Refused> for CoreError {
    fn from(why: Refused) -> Self {
        let (code, message) = match why {
            Refused::NoFirefox => ("noFirefox", None),
            Refused::BadSite(why) => ("badSite", Some(why.word().into())),
            Refused::Nothing => ("nothing", None),
            Refused::Busy => ("busy", None),
            Refused::Engine => ("engine", None),
        };
        CoreError::DomainError { domain: "browser/signIns".into(), code: Some(code.into()), message, detail: None }
    }
}

/// Held by one who changes what the engines know of sites: a single one at a time.
pub(crate) struct Alone(#[allow(dead_code, reason = "it counts for as long as it is held")] OwnedSemaphorePermit);

pub struct SignIns {
    weak: Weak<Self>,
    outgoing: Arc<Outgoing>,
    engines: Arc<EngineSupervisor>,
    places: Places,
    folder: PathBuf,
    io: MaintenanceIo,
    changing: Arc<Semaphore>,
    /// The file is written by one at a time, in the order of the changes.
    writing: Semaphore,
    record: Mutex<Record>,
    /// The site that is being taken over. A program that starts for it is not told to forget it.
    taking: Mutex<Option<String>>,
    /// How many wait for an engine's end to note what it has written.
    waiting: watch::Sender<usize>,
}

/// One of them.
struct Waits(Arc<SignIns>);

impl Drop for Waits {
    fn drop(&mut self) {
        self.0.waiting.send_modify(|waiting| *waiting -= 1);
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SignIns {
    pub async fn open(data: &Path, outgoing: Arc<Outgoing>, engines: Arc<EngineSupervisor>, places: Places, io: MaintenanceIo) -> Arc<Self> {
        let folder = data.join(FOLDER);
        let room = folder.clone();
        let to_the_end = CancellationToken::new();
        let read = on_lane_wait(io, &to_the_end, move |lane| {
            record::sweep(lane, &room);
            Record::read(lane, &room.join(NOTE))
        });
        let record = read.await.unwrap_or_default();
        let this = Arc::new_cyclic(|weak| Self {
            weak: weak.clone(),
            outgoing,
            engines: engines.clone(),
            places,
            folder,
            io,
            changing: Arc::new(Semaphore::new(1)),
            writing: Semaphore::new(1),
            record: Mutex::new(record),
            taking: Mutex::default(),
            waiting: watch::Sender::new(0),
        });
        let _ = engines.sign_ins.set(Arc::downgrade(&this));
        this
    }

    /// What this engine still has to forget before anybody sees a page of it.
    pub(crate) fn to_forget(&self, engine: BrowserSurfaceEngine) -> Vec<String> {
        let taking = locked(&self.taking).clone();
        locked(&self.record).to_forget(engine).filter(|site| Some(*site) != taking.as_deref()).map(str::to_owned).collect()
    }

    fn waits(&self) -> Option<Waits> {
        let this = self.weak.upgrade()?;
        this.waiting.send_modify(|waiting| *waiting += 1);
        Some(Waits(this))
    }

    /// All engines have ended with the core: returns when what they have written is noted, and after [`SETTLES`] at the latest.
    pub(crate) async fn settled(&self) {
        let _ = timeout(SETTLES, self.waiting.subscribe().wait_for(|waiting| *waiting == 0)).await;
    }

    /// The engine has forgotten these. It lasts once `ending` says so.
    pub(crate) fn told(&self, engine: BrowserSurfaceEngine, sites: Vec<String>, ending: Ending) {
        let Some(this) = self.waits() else { return };
        mixdog_rt::spawn("sign-ins-forgotten", TaskClass::Work, async move {
            if is_gecko(engine) || ending.wrote().await {
                let _ = this.0.change(|record| sites.iter().for_each(|site| record.forgotten(site, engine))).await;
            }
        });
    }

    /// Waits until nobody else changes what the engines know of sites.
    pub(crate) async fn alone(&self) -> Alone {
        Alone(self.changing.clone().acquire_owned().await.expect("the semaphore is never closed"))
    }

    /// The profiles of these engines are gone, and what they knew with them. Called by one who is [`Alone`].
    pub(crate) async fn cleared(&self, target: BrowserSignInTarget) {
        let _ = self.change(|record| record.clear(target)).await;
    }

    /// Changes the note. A change that could not be written counts in this core all the same.
    async fn change(&self, change: impl FnOnce(&mut Record)) -> Result<(), CoreError> {
        let _next = self.writing.acquire().await.expect("the semaphore is never closed");
        let record = {
            let mut record = locked(&self.record);
            let before = record.clone();
            change(&mut record);
            if *record == before {
                return Ok(());
            }
            record.clone()
        };
        let file = self.folder.join(NOTE);
        let written = on_lane_wait(self.io, &CancellationToken::new(), move |lane| record.write(lane, &file)).await;
        written.ok().and_then(Result::ok).ok_or_else(|| {
            tracing::warn!("the note of the sign-ins could not be written");
            Refused::Engine.into()
        })
    }

    pub(crate) async fn read(&self) -> Result<BrowserSignIns, CoreError> {
        let places = self.places.clone();
        let firefox = on_lane_wait(self.io, &CancellationToken::new(), move |lane| places.profile(lane).is_some()).await?;
        Ok(BrowserSignIns { firefox, taken: locked(&self.record).rows() })
    }

    async fn cookies(&self, site: &str) -> Result<Vec<Cookie>, CoreError> {
        let (places, room, site, now) = (self.places.clone(), self.folder.clone(), site.to_owned(), now_ms());
        let to_the_end = CancellationToken::new();
        let read = on_lane_wait(self.io, &to_the_end, move |lane| {
            let profile = places.profile(lane).ok_or(Refused::NoFirefox)?;
            firefox::cookies(lane, &profile, &room, &site, now).map_err(|error| {
                tracing::warn!("Firefox's cookies could not be read: {error}");
                Refused::NoFirefox
            })
        });
        let cookies = read.await??;
        if cookies.is_empty() { Err(Refused::Nothing.into()) } else { Ok(cookies) }
    }

    /// Once it has begun it goes on to the end, whoever waits: an engine that has the cookies is noted.
    pub(crate) async fn take(self: &Arc<Self>, wanted: BrowserSignInsTakeParams) -> Result<BrowserSignInsTakeResult, CoreError> {
        let site = site::named(&wanted.site).map_err(Refused::BadSite)?;
        let targets: Vec<_> = record::TARGETS.into_iter().filter(|target| wanted.targets.contains(target)).collect();
        if targets.is_empty() {
            return Err(invalid("targets", "agents, person or both"));
        }
        let alone = Alone(self.changing.clone().try_acquire_owned().map_err(|_| Refused::Busy)?);
        let this = self.clone();
        let taken = mixdog_rt::spawn("sign-ins-take", TaskClass::Work, async move {
            let _alone = alone;
            *locked(&this.taking) = Some(site.clone());
            let cookies = this.put(&site, &targets).await;
            *locked(&this.taking) = None;
            cookies.map(|cookies| BrowserSignInsTakeResult { site, cookies, targets })
        });
        taken.await.unwrap_or_else(|_| Err(Refused::Engine.into()))
    }

    /// Gives the cookies to one engine after the other, and stops at the first that fails.
    async fn put(&self, site: &str, targets: &[BrowserSignInTarget]) -> Result<u32, CoreError> {
        let cookies = self.cookies(site).await?;
        let mut lowest = u32::MAX;
        for target in targets {
            for engine in self.engines.engines_of(*target).await {
                let params = HostBrowserSignInsPutParams { cookies: cookies.iter().map(Cookie::wire).collect() };
                let params = serde_json::to_value(params).map_err(|_| Refused::Engine)?;
                let errand = self.engines.errand(engine, PUT, params).await;
                let count = errand.answer.and_then(|answer| serde_json::from_value::<HostBrowserSignInsPutResult>(answer).ok()).map(|has| has.put);
                let at = now_ms();
                let kept = matches!(errand.disk, Disk::Yes | Disk::AtTheEnd(_));
                // One that did not answer as it should may have them all the same.
                let mut noted = Ok(());
                if !matches!(errand.disk, Disk::No) && count != Some(0) {
                    let written = !matches!(errand.disk, Disk::AtTheEnd(_));
                    noted = self.change(|record| record.took(site, engine, at, written)).await;
                }
                if let Disk::AtTheEnd(ending) = errand.disk {
                    self.when_written(ending, site.to_owned(), engine, at);
                }
                noted?;
                let Some(count) = count.filter(|count| *count > 0 && kept) else {
                    tracing::warn!(?engine, "a browser engine did not keep a sign-in that was taken over");
                    return Err(Refused::Engine.into());
                };
                lowest = lowest.min(count);
            }
        }
        Ok(lowest)
    }

    fn when_written(&self, ending: Ending, site: String, engine: BrowserSurfaceEngine, at: i64) {
        let Some(this) = self.waits() else { return };
        mixdog_rt::spawn("sign-ins-written", TaskClass::Work, async move {
            if ending.wrote().await {
                let _ = this.0.change(|record| record.wrote(&site, engine, at)).await;
            }
        });
    }

    /// The engines that are there forget the site now. One that cannot, or whose memory is all that has changed, is told again before its next
    /// page. So nobody who has pressed the cross meets the sign-in again.
    pub(crate) async fn forget(self: &Arc<Self>, wanted: BrowserSignInsForgetParams) -> Result<(), CoreError> {
        let site = site::named(&wanted.site).map_err(Refused::BadSite)?;
        let this = self.clone();
        let forgotten = mixdog_rt::spawn("sign-ins-forget", TaskClass::Work, async move {
            let _alone = this.alone().await;
            let there = this.engines.engines_of(wanted.target).await;
            // An engine is told even if the note cannot be written.
            let mut noted = this.change(|record| record.forget(&site, wanted.target, &there)).await;
            for engine in there {
                let errand = this.engines.errand(engine, FORGET, json!({ "site": site })).await;
                match (errand.answer, errand.disk) {
                    (Some(_), Disk::Yes) => noted = this.change(|record| record.forgotten(&site, engine)).await,
                    (Some(_), Disk::AtTheEnd(ending)) => this.told(engine, vec![site.clone()], ending),
                    _ => {}
                }
            }
            noted
        });
        forgotten.await.unwrap_or_else(|_| Err(Refused::Engine.into()))
    }
}

#[async_trait]
impl DomainService for SignIns {
    fn methods(&self) -> &'static [&'static str] {
        &[READ, TAKE, FORGET_SITE]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        let method = req.method.as_str();
        // The method table lets nobody else come this far. This is the second line: no agent's tool, no phone and no window of another
        // computer, and of the programs here only the desktop.
        match req.ctx.caller {
            Caller::Connection(id) if req.ctx.origin == Origin::Local && req.ctx.window.is_none() && self.outgoing.local_desktop(id) => {}
            _ => return Err(CoreError::PermissionDenied { method: method.into(), origin: req.ctx.origin }),
        }
        let this = self.weak.upgrade().ok_or(Refused::Engine)?;
        let answer = match method {
            READ => json!(this.read().await?),
            TAKE => json!(this.take(decode(&req)?).await?),
            FORGET_SITE => {
                this.forget(decode(&req)?).await?;
                json!({})
            }
            _ => return Err(wrong_method("browser/signIns", method)),
        };
        Ok(Reply::Value(answer))
    }

    fn notify(&self, _: Method, _: Value, _: ConnectionId) -> Admit {
        Admit::Accepted
    }
}
