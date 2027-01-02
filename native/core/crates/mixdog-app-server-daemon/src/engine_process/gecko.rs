//! The desktop asks for the download, but the core owns it. Only the last rename makes a program available for a start.

#[cfg(windows)]
mod labels;
mod unpack;
#[cfg(any(windows, test))]
mod walk;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use mixdog_ai::netproxy::clients::RoutedClients;
use mixdog_app_protocol::v2::browser_surface::{GeckoState, GeckoStatus};
use mixdog_app_server::Outgoing;
use mixdog_core_api::domain::ext::BROWSER_ENGINE_UNAVAILABLE;
use mixdog_core_api::ids::Method;
use mixdog_core_base::support::on_lane_wait;
use mixdog_fsio as fs;
use mixdog_rt::time::{Instant, sleep, timeout};
use mixdog_rt::{CancellationToken, CpuBulk, MaintenanceIo, TaskClass};
use mixdog_services::model_install::{fsio, sha256_file};
use serde::Deserialize;
use serde_json::json;

use super::{EngineSupervisor, Inner, NoPage, locked};

pub(super) const READ: &str = "browser/gecko/read";
pub(super) const INSTALL: &str = "browser/gecko/install";
pub(super) const CANCEL: &str = "browser/gecko/cancel";
pub(super) const REMOVE: &str = "browser/gecko/remove";
const UPDATED: Method = Method("browser/gecko/updated");
const MANIFEST: &str = include_str!("../../../../../coy-gecko/version.json");
const MOZILLA: &str = "https://ftp.mozilla.org/pub/firefox/releases";
const MARKER: &str = "coy.json";
/// How long the system may take to let go of Gecko's files after the engine has ended. One that does not close in time is ended with all its
/// processes, and Windows is still ending those when the first is gone.
const LET_GO: Duration = Duration::from_secs(10);
const PROGRAM: &str = if cfg!(windows) { "firefox.exe" } else { "firefox-bin" };

#[derive(Deserialize)]
struct Manifest {
    version: String,
    platforms: BTreeMap<String, Release>,
}

#[derive(Deserialize)]
struct Release {
    file: String,
    bytes: u64,
    sha256: String,
}

fn manifest() -> Manifest {
    serde_json::from_str(MANIFEST).expect("the Gecko version is checked at build time by the manifest test")
}

fn release() -> Option<Release> {
    manifest().platforms.remove(&format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH))
}

const ABSENT: &str = "Authoring from HTML needs the Gecko engine, which is not installed on this computer. \
    The person can install it in Coy's Settings → Skills and plugins → Documents. Build the document with native operations for now, and say so.";
const INSTALLING: &str = "Authoring from HTML needs the Gecko engine, which is being installed. \
    Try again in a moment, or build the document with native operations.";

/// The extension host comes first. A weak link keeps the browser from owning its own sender.
#[derive(Default)]
pub(crate) struct DocumentEngine(OnceLock<Weak<EngineSupervisor>>);

impl DocumentEngine {
    pub(crate) fn bind(&self, supervisor: &Arc<EngineSupervisor>, browser: mixdog_exthost::RenderBrowser) {
        supervisor.documents.get_or_init(|| browser);
        self.0.get_or_init(|| Arc::downgrade(supervisor));
    }
}

#[async_trait::async_trait]
impl mixdog_exthost::RenderEngine for DocumentEngine {
    async fn command(&self) -> Result<(PathBuf, Vec<OsString>), String> {
        let supervisor = self.0.get().and_then(Weak::upgrade).ok_or(BROWSER_ENGINE_UNAVAILABLE)?;
        let program = supervisor.gecko.launcher.find_gecko().await.ok_or(BROWSER_ENGINE_UNAVAILABLE)?;
        let installer = supervisor.installer.as_ref().ok_or(BROWSER_ENGINE_UNAVAILABLE)?;
        let folder = installer.document_folder().await?;
        Ok((program, vec!["--layout".into(), folder.into_os_string()]))
    }
}

/// All three users of the one program have to let go before it can be changed.
#[derive(Clone)]
pub(super) struct Engines {
    pages: Arc<Inner>,
    agents: Arc<Inner>,
    documents: Option<mixdog_exthost::RenderBrowser>,
}

impl Engines {
    pub(super) fn of(supervisor: &EngineSupervisor) -> Self {
        Self { pages: supervisor.gecko.clone(), agents: supervisor.agent_gecko.clone(), documents: supervisor.documents.get().cloned() }
    }

    async fn hold(&self) -> Result<(super::Hold<'_>, super::Hold<'_>, Option<mixdog_exthost::RenderPause>), NoPage> {
        let pages = self.pages.hold().await?;
        let agents = self.agents.hold().await?;
        let documents = match &self.documents {
            Some(browser) => Some(browser.pause().await),
            None => None,
        };
        Ok((pages, agents, documents))
    }
}

struct Transfer {
    cancel: CancellationToken,
    finished: CancellationToken,
}

struct Progress {
    status: GeckoStatus,
    transfer: Option<Transfer>,
}

pub(super) struct Installer {
    root: PathBuf,
    pin: Option<Release>,
    url: String,
    version: String,
    clients: Arc<RoutedClients>,
    outgoing: Arc<Outgoing>,
    writes: MaintenanceIo,
    bulk: CpuBulk,
    stop: CancellationToken,
    #[cfg(windows)]
    protection: tokio::sync::OnceCell<()>,
    // Serialize changes of mind, not the transfer itself. A reader never waits for the network or for an engine to end.
    change: tokio::sync::Semaphore,
    progress: Mutex<Progress>,
}

impl Installer {
    pub(super) async fn open(
        data: &Path,
        clients: Arc<RoutedClients>,
        outgoing: Arc<Outgoing>,
        writes: MaintenanceIo,
        bulk: CpuBulk,
        stop: &CancellationToken,
    ) -> Arc<Self> {
        let root = data.join("engine/gecko-program");
        let pin = release();
        let version = manifest().version;
        let url = pin.as_ref().map_or_else(String::new, |p| format!("{MOZILLA}/{version}/{}", p.file));
        let status = GeckoStatus {
            state: if pin.is_some() { GeckoState::Absent } else { GeckoState::Unsupported },
            version: version.clone(),
            bytes: pin.as_ref().map_or(0, |pin| pin.bytes as u32),
            received: None,
            error: None,
        };
        // A core owns this data folder exclusively. No engine has been started yet.
        {
            let root = root.clone();
            let profiles = data.join("render-browser");
            let version = version.clone();
            if let Err(error) = on_lane_wait(writes, stop, move |lane| {
                if let Err(error) = discard(lane, &profiles) {
                    tracing::warn!(%error, "could not remove previous document profiles");
                }
                collect(lane, &root, &version);
            })
            .await
            {
                tracing::warn!(%error, "could not clean up previous Gecko versions");
            }
        }
        let this = Arc::new(Self {
            root,
            pin,
            url,
            version,
            clients,
            outgoing,
            writes,
            bulk,
            stop: stop.child_token(),
            #[cfg(windows)]
            protection: tokio::sync::OnceCell::new(),
            change: tokio::sync::Semaphore::new(1),
            progress: Mutex::new(Progress { status, transfer: None }),
        });
        if this.ready().await {
            locked(&this.progress).status.state = GeckoState::Ready;
        }
        this
    }

    fn target(&self) -> PathBuf {
        self.root.join(&self.version)
    }

    fn marker(&self) -> String {
        json!({"version": self.version, "sha256": self.pin.as_ref().map(|p| &p.sha256)}).to_string()
    }

    async fn ready(&self) -> bool {
        let folder = self.target();
        let marker = self.marker();
        self.pin.is_some()
            && on_lane_wait(self.writes, &self.stop, move |lane| {
                !fs::is_symlink(lane, &folder)
                    && fs::is_file(lane, folder.join(PROGRAM))
                    && fs::read_to_string(lane, folder.join(MARKER)).is_ok_and(|found| found == marker)
            })
            .await
            .unwrap_or(false)
    }

    #[cfg(windows)]
    async fn protect(&self) -> Result<(), String> {
        self.protection
            .get_or_try_init(|| async {
                let data = self.root.ancestors().nth(2).ok_or("Missing data folder.")?.to_owned();
                on_lane_wait(self.writes, &self.stop, move |lane| labels::protect(lane, &data))
                    .await
                    .map_err(text)?
                    .map_err(|e| format!("Could not protect Coy's data folder: {e}"))
            })
            .await
            .copied()
    }

    pub(super) async fn folder(&self) -> Result<PathBuf, NoPage> {
        if !self.ready().await {
            return Err(NoPage::GeckoNotInstalled);
        }
        let folder = std::path::absolute(self.target()).map_err(|e| NoPage::FailedToStart(e.to_string()))?;
        #[cfg(windows)]
        {
            self.protect().await.map_err(NoPage::FailedToStart)?;
            let program = folder.clone();
            let engine = self.root.parent().ok_or(NoPage::GeckoNotInstalled)?.to_owned();
            on_lane_wait(self.writes, &self.stop, move |lane| labels::prepare(lane, &engine, &program))
                .await
                .map_err(|e| NoPage::FailedToStart(e.to_string()))?
                .map_err(|e| NoPage::FailedToStart(format!("Could not open Gecko's folders: {e}")))?;
        }
        Ok(folder)
    }

    async fn document_folder(&self) -> Result<PathBuf, String> {
        match locked(&self.progress).status.state {
            GeckoState::Downloading | GeckoState::Unpacking => return Err(INSTALLING.into()),
            GeckoState::Failed | GeckoState::Absent => return Err(ABSENT.into()),
            GeckoState::Unsupported => return Err(BROWSER_ENGINE_UNAVAILABLE.into()),
            GeckoState::Ready => {}
        }
        self.folder().await.map_err(|error| match error {
            NoPage::FailedToStart(reason) => reason,
            _ => ABSENT.into(),
        })
    }

    pub(super) fn supported(&self) -> bool {
        self.pin.is_some()
    }

    pub(super) fn stop(&self) {
        self.change.close();
        self.stop.cancel();
    }

    fn notify(&self, status: &GeckoStatus) {
        self.outgoing.notify_local_hosts(UPDATED, &json!(status));
    }

    fn set(&self, progress: &mut Progress, state: GeckoState, error: Option<String>) {
        let status = &mut progress.status;
        if status.state == state && status.error == error {
            return;
        }
        status.state = state;
        status.received = (state == GeckoState::Downloading).then_some(0);
        status.error = error;
        self.notify(status);
    }

    pub(super) async fn call(self: &Arc<Self>, method: &str, engines: &Engines) -> Result<GeckoStatus, NoPage> {
        {
            let progress = locked(&self.progress);
            if self.pin.is_none() || (method == READ && progress.status.state != GeckoState::Ready) {
                return Ok(progress.status.clone());
            }
        }
        let _change = self.change.acquire().await.map_err(|_| NoPage::NotServing)?;
        // A person may have removed the program outside Coy. Let the next install repair it without restarting the core.
        let was_ready = locked(&self.progress).status.state == GeckoState::Ready;
        if matches!(method, READ | INSTALL) && was_ready && !self.ready().await {
            self.set(&mut locked(&self.progress), GeckoState::Absent, None);
        }
        if method == READ {
            return Ok(locked(&self.progress).status.clone());
        }
        if method == INSTALL {
            let mut progress = locked(&self.progress);
            if progress.transfer.is_none() && progress.status.state != GeckoState::Ready {
                let cancel = self.stop.child_token();
                let finished = CancellationToken::new();
                progress.transfer = Some(Transfer { cancel: cancel.clone(), finished: finished.clone() });
                self.set(&mut progress, GeckoState::Downloading, None);
                let this = self.clone();
                let engines = engines.clone();
                mixdog_rt::spawn("gecko-install", TaskClass::Work, async move {
                    let outcome = this.install(&cancel, &engines).await;
                    let mut progress = locked(&this.progress);
                    progress.transfer = None;
                    match outcome {
                        Ok(()) => this.set(&mut progress, GeckoState::Ready, None),
                        Err(_) if cancel.is_cancelled() => this.set(&mut progress, GeckoState::Absent, None),
                        Err(error) => this.set(&mut progress, GeckoState::Failed, Some(error)),
                    }
                    finished.cancel();
                });
            }
            return Ok(progress.status.clone());
        }
        let waiting = locked(&self.progress).transfer.as_ref().map(|transfer| {
            transfer.cancel.cancel();
            transfer.finished.clone()
        });
        if let Some(done) = waiting {
            done.cancelled().await;
        }
        if method == REMOVE {
            let _hold = engines.hold().await?;
            let target = self.target();
            let removed = once_let_go(|| {
                let target = target.clone();
                async { on_lane_wait(self.writes, &self.stop, move |lane| discard(lane, &target)).await.map_err(io::Error::other)? }
            });
            removed.await.map_err(|e| NoPage::Failed(text(e)))?;
            self.set(&mut locked(&self.progress), GeckoState::Absent, None);
        }
        Ok(locked(&self.progress).status.clone())
    }

    async fn install(&self, cancel: &CancellationToken, engines: &Engines) -> Result<(), String> {
        #[cfg(windows)]
        self.protect().await?;
        let pin = self.pin.as_ref().ok_or("No Gecko for this system.")?;
        let scratch = self.root.join(format!(".install-{}", uuid::Uuid::now_v7()));
        let dir = scratch.clone();
        let root = self.root.clone();
        on_lane_wait(self.writes, cancel, move |lane| {
            fs::create_dir_all(lane, root)?;
            fs::create_dir(lane, dir)
        })
        .await
        .map_err(text)?
        .map_err(text)?;
        let result = self.fill(pin, &scratch, cancel, engines).await;
        let _ = fsio::remove_dir_all(self.writes, &scratch).await;
        result
    }

    async fn fill(&self, pin: &Release, scratch: &Path, cancel: &CancellationToken, engines: &Engines) -> Result<(), String> {
        let downloads = scratch.join("download");
        let stage = scratch.join("stage");
        fsio::create_dir_all(self.writes, &downloads).await.map_err(text)?;
        let archive = downloads.join(if cfg!(windows) { "setup.exe" } else { "firefox.tar.xz" });
        let mut last = Instant::now();
        let report = |received| {
            let now = Instant::now();
            if now.duration_since(last) >= Duration::from_millis(250) {
                last = now;
                let mut progress = locked(&self.progress);
                progress.status.received = Some(received);
                self.notify(&progress.status);
            }
        };
        tokio::select! {
            () = cancel.cancelled() => return Err("Cancelled".into()),
            result = download(fetch(&self.clients, &self.url, pin, self.bulk, &archive, report)) => result?,
        }
        if cancel.is_cancelled() {
            return Err("Cancelled".into());
        }
        self.set(&mut locked(&self.progress), GeckoState::Unpacking, None);
        fsio::create_dir_all(self.writes, &stage).await.map_err(text)?;
        let folder = unpack::extract(&archive, &stage, self.writes).await?;
        if cancel.is_cancelled() {
            return Err("Cancelled".into());
        }
        let marker = self.marker();
        let source = folder.clone();
        on_lane_wait(self.writes, cancel, move |lane| {
            if !fs::is_file(lane, folder.join(PROGRAM)) {
                return Err(io::Error::other("Gecko's program is missing."));
            }
            // Never follow an archive link when writing Coy's own marker.
            use std::io::Write;
            fs::File::create_new(lane, folder.join(MARKER))?.write_all(marker.as_bytes())?;
            Ok::<_, io::Error>(())
        })
        .await
        .map_err(text)?
        .map_err(text)?;
        let _hold = engines.hold().await.map_err(|_| "The core is stopping.")?;
        once_let_go(|| {
            let target = self.target();
            let folder = source.clone();
            async {
                on_lane_wait(self.writes, cancel, move |lane| {
                    discard(lane, &target)?;
                    fs::rename(lane, folder, target)
                })
                .await
                .map_err(io::Error::other)?
            }
        })
        .await
        .map_err(text)
    }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Does `work` again while the system refuses it because a program still has the files, for [`LET_GO`] at most.
async fn once_let_go<F: Future<Output = io::Result<()>>>(mut work: impl FnMut() -> F) -> io::Result<()> {
    // Windows denies the access to a program's file that is in use, as it does where a right is missing.
    let held = |error: &io::Error| fs::is_held_open(error) || cfg!(windows) && error.raw_os_error() == Some(5);
    let until = Instant::now() + LET_GO;
    loop {
        match work().await {
            Err(error) if held(&error) && Instant::now() < until => sleep(Duration::from_millis(200)).await,
            done => return done,
        }
    }
}

fn discard(lane: &impl fs::WriteProof, path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(lane, path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn collect(lane: &impl fs::WriteProof, root: &Path, version: &str) {
    let Ok(entries) = fs::read_dir(lane, root) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name != version
            && (name.starts_with(".install-") || name.ends_with("esr"))
            && entry.file_type(lane).is_ok_and(|kind| kind.is_dir())
            && let Err(error) = discard(lane, &entry.path())
        {
            tracing::warn!(%error, "could not remove a previous Gecko");
        }
    }
}

/// The two hours cover all attempts together. Each wait for headers or more bytes has its own shorter limit.
async fn download(work: impl Future<Output = Result<(), String>>) -> Result<(), String> {
    timeout(Duration::from_secs(2 * 60 * 60), work).await.map_err(|_| "The Gecko download timed out.")?
}

async fn next_data<T>(work: impl Future<Output = T>) -> Result<T, String> {
    timeout(Duration::from_secs(60), work).await.map_err(|_| "The Gecko download stopped for 60 seconds.".into())
}

/// The voice installer restarts a broken download. Use its lane writer and hash, but the routed client that follows no redirects.
async fn fetch(clients: &RoutedClients, url: &str, pin: &Release, bulk: CpuBulk, archive: &Path, mut report: impl FnMut(u32)) -> Result<(), String> {
    let mut left = 3;
    let mut previous = 0;
    loop {
        left -= 1;
        let request = async {
            let client = clients.client_for(url).await.map_err(text)?;
            Ok::<_, String>(client.get(url).header("Accept-Encoding", "identity").send().await)
        };
        let mut response = match next_data(request).await?? {
            Ok(response) => response,
            Err(error) if left == 0 => return Err(text(error)),
            Err(_) => {
                previous = 0;
                continue;
            }
        };
        if response.status() != reqwest::StatusCode::OK {
            return Err(format!("Gecko download: HTTP {}", response.status()));
        }
        if response.content_length().is_some_and(|n| n != pin.bytes) {
            return Err("The size Mozilla announced for Gecko does not match.".into());
        }
        let mut writer = fsio::LaneWriter::create(bulk, archive).await.map_err(text)?;
        let mut received = 0;
        let end = loop {
            let chunk = match next_data(response.chunk()).await? {
                Ok(Some(chunk)) => chunk,
                Ok(None) => break Ok(()),
                Err(e) => break Err(text(e)),
            };
            received += chunk.len() as u64;
            if received > pin.bytes {
                return Err("The Gecko download exceeds its expected size.".into());
            }
            writer.write(&chunk).await.map_err(text)?;
            report(received as u32);
        };
        if end.is_err() || received < pin.bytes {
            // An interrupted attempt that got further than the last does not cost a try.
            if received > previous {
                left += 1;
            }
            if left == 0 {
                end?;
                return Err(format!("Expected {} bytes of Gecko, received {received}.", pin.bytes));
            }
            previous = received;
            continue;
        }
        writer.finish().await.map_err(text)?;
        if sha256_file(bulk, archive).await.map_err(text)? != pin.sha256 {
            return Err("The Gecko download does not match its SHA-256 checksum.".into());
        }
        return Ok(());
    }
}

#[cfg(test)]
mod tests;
