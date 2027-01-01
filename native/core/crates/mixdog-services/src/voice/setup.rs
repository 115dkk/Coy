//! Voice status and the on/off toggle. Turning voice on installs only the missing runtime
//! components, then persists `voice.enabled`; turning it off never waits for an install.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::local_provider::hardware::{Gpu, HardwareProbe};

use super::pipeline::{VoiceError, VoicePipeline};
use super::prompt::fit_vocabulary;
use crate::model_install::{Progress, ProgressSink};

/// The shared probe also reports software Vulkan devices, whose memory is system RAM.
fn recommend_standard(gpus: &[Gpu]) -> bool {
    gpus.iter().any(|gpu| {
        let name = gpu.name.to_ascii_lowercase();
        gpu.memory_bytes >= (4_i64 << 30) && !name.contains("llvmpipe") && !name.contains("swiftshader") && !name.contains("lavapipe")
    })
}

/// Which managed components an install must fetch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Missing {
    pub whisper: bool,
    pub model: bool,
    pub ffmpeg: bool,
}

/// Fetches and verifies runtime components. Installing nothing that is already present.
#[async_trait]
pub trait VoiceInstaller: Send + Sync {
    /// `progress` is the byte progress of each download (`label`: `runtime`, `extra`, `model`,
    /// `ffmpeg`); `None` when the caller shows none.
    async fn install(&self, missing: Missing, model: &str, progress: Option<ProgressSink>, cancel: CancellationToken) -> Result<(), String>;
    /// Fetches the voice-activity weight the server cuts non-speech with. Optional: transcription
    /// runs without it, so callers log a failure instead of failing.
    async fn install_vad(&self) -> Result<(), String> {
        Ok(())
    }
}

/// The input hint line of the client that asked (Node's `setProgressHint`).
#[async_trait]
pub trait ProgressHint: Send + Sync {
    /// `setProgressHint(text, 'info', percent)`: a sticky hint that replaces the one before.
    fn show(&self, text: String, percent: Option<u8>);
    /// `setProgressHint('')`: removes the hint; resolves once the removal is published.
    async fn clear(&self);
}

const HINT_INTERVAL: Duration = Duration::from_millis(500);
const BAR_CELLS: usize = 6;

fn phase_label(phase: &str) -> &'static str {
    match phase {
        "model" => "model",
        "ffmpeg" => "ffmpeg",
        "extra" => "extra data",
        _ => "whisper runtime",
    }
}

/// `renderProgressBarText` and the percent `setProgressHint` gets (`voice-setup.mjs`).
fn render_hint(progress: &Progress) -> (String, Option<u8>) {
    let label = phase_label(&progress.label);
    if progress.total == 0 {
        return (format!("⬇ Voice {label} …"), None);
    }
    let ratio = (progress.downloaded as f64 / progress.total as f64).clamp(0.0, 1.0);
    let filled = (ratio * BAR_CELLS as f64).round() as usize;
    let percent = (ratio * 100.0).round() as u8;
    (format!("⬇ Voice {label} {}{} {percent}%", "▓".repeat(filled), "░".repeat(BAR_CELLS - filled)), Some(percent))
}

/// `makeThrottledProgressNotice`: at most one hint per 500 ms, the first one at once.
pub(super) fn throttled_hint(hint: Arc<dyn ProgressHint>) -> ProgressSink {
    let last: Mutex<Option<Instant>> = Mutex::new(None);
    Arc::new(move |progress: Progress| {
        let now = Instant::now();
        let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
        if last.is_some_and(|at| now.duration_since(at) < HINT_INTERVAL) {
            return;
        }
        *last = Some(now);
        let (text, percent) = render_hint(&progress);
        hint.show(text, percent);
    })
}

/// Persists `voice.enabled` under the config lock.
#[async_trait]
pub trait VoiceEnabledStore: Send + Sync {
    /// Select without installing. A weight not yet present switches dictation off in the same write.
    async fn write_model(&self, _model: String, _installed: bool) -> Result<(), String> {
        Err("Voice model selection unavailable".into())
    }
    /// Writes `enabled` unless `proceed` (evaluated inside the lock) says the write was
    /// superseded. Returns whether it wrote.
    async fn write_enabled(&self, enabled: bool, proceed: &(dyn Fn() -> bool + Send + Sync)) -> Result<bool, String>;
}

/// Persists `voice.vocabulary`.
#[async_trait]
pub trait VoiceVocabularyStore: Send + Sync {
    async fn write_vocabulary(&self, terms: Vec<String>) -> Result<(), String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToggleResult {
    Enabled(bool),
    Failed(String),
    /// Persisting `enabled: false` failed; the reply carries the bare message, the notice adds a lead-in.
    OffFailed(String),
    /// An install is already running.
    Busy,
}

impl ToggleResult {
    /// The `result` member of the toggle reply.
    pub fn to_json(&self) -> Value {
        match self {
            Self::Enabled(enabled) => json!({"ok": true, "enabled": enabled}),
            Self::Failed(error) | Self::OffFailed(error) => json!({"ok": false, "error": error}),
            Self::Busy => json!({"ok": false}),
        }
    }

    /// The last `warn`/`error` notice the toggle pushed (what `setVoiceEnabled` reports as `error`).
    pub fn notice_error(&self) -> Option<String> {
        match self {
            Self::Enabled(_) => None,
            Self::Failed(error) => Some(error.clone()),
            Self::OffFailed(error) => Some(format!("Voice OFF failed: {error}")),
            Self::Busy => Some("Voice install is already running".to_owned()),
        }
    }
}

pub struct VoiceSetup {
    pipeline: Arc<VoicePipeline>,
    store: Arc<dyn VoiceEnabledStore>,
    installer: Arc<dyn VoiceInstaller>,
    changes: Mutex<Changes>,
    hardware: Option<Arc<HardwareProbe>>,
    /// Bumped by every accepted OFF; an install that started earlier must not enable voice once
    /// a later OFF superseded it.
    off_generation: Arc<AtomicU64>,
    /// A background fetch of the VAD weight is running.
    vad_fetching: Arc<AtomicBool>,
}

#[derive(Default)]
struct Changes {
    busy: bool,
    cancel: Option<CancellationToken>,
    progress: Arc<Mutex<Option<Progress>>>,
    error: Option<String>,
}

struct BusyGuard<'a>(&'a Mutex<Changes>);

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock().unwrap();
        state.busy = false;
        state.cancel = None;
        state.progress = Arc::default();
    }
}

impl VoiceSetup {
    pub fn new(pipeline: Arc<VoicePipeline>, store: Arc<dyn VoiceEnabledStore>, installer: Arc<dyn VoiceInstaller>) -> Self {
        Self { pipeline, store, installer, changes: Mutex::default(), hardware: None, off_generation: Arc::default(), vad_fetching: Arc::default() }
    }

    pub fn with_hardware(mut self, hardware: Arc<HardwareProbe>) -> Self {
        self.hardware = Some(hardware);
        self
    }

    fn begin(&self, cancel: Option<CancellationToken>) -> Result<BusyGuard<'_>, String> {
        let mut state = self.changes.lock().unwrap();
        if state.busy {
            return Err("Voice setup is busy".into());
        }
        state.busy = true;
        state.cancel = cancel;
        state.error = None;
        Ok(BusyGuard(&self.changes))
    }

    pub(super) fn cancel_installation(&self) -> bool {
        let cancel = self.changes.lock().unwrap().cancel.take();
        if let Some(cancel) = cancel {
            cancel.cancel();
            return true;
        }
        false
    }

    pub(super) async fn choose(&self, model: &str) -> Result<(), String> {
        let _change = self.begin(None)?;
        let _files = self.pipeline.changing().await?;
        let installed = self.pipeline.model_installed(model).await?;
        self.store.write_model(model.to_owned(), installed).await
    }

    pub(super) async fn remove(&self, target: &str) -> Result<(), String> {
        let _change = self.begin(None)?;
        let _files = self.pipeline.changing().await?;
        if self.vad_fetching.load(Ordering::SeqCst) {
            return Err("Voice setup is busy".into());
        }
        if matches!(target, "runtime" | "all") || self.pipeline.manifest().model_key == target {
            self.off_generation.fetch_add(1, Ordering::SeqCst);
            self.store.write_enabled(false, &|| true).await?;
        }
        self.pipeline.remove(target).await
    }

    /// An install without a VAD weight that matches its pin (one from before the weight, or a corrupt or
    /// truncated file) fetches it in the background; takes meanwhile, and while the fetch fails (offline),
    /// are decoded without it. Returns the fetch, if one was started.
    pub(super) async fn fetch_missing_vad(&self) -> Option<tokio::task::JoinHandle<()>> {
        let _files = self.pipeline.reading().ok()?;
        let runtime = self.pipeline.runtime().await.ok()?;
        if !runtime.installed || self.pipeline.manifest().vad.is_none() || self.pipeline.verified_vad(&runtime).await.is_some() {
            return None;
        }
        if self.vad_fetching.swap(true, Ordering::SeqCst) {
            return None;
        }
        let (installer, fetching) = (self.installer.clone(), self.vad_fetching.clone());
        Some(mixdog_rt::spawn("services.voice.vad-fetch", mixdog_rt::TaskClass::Work, async move {
            if let Err(error) = installer.install_vad().await {
                tracing::warn!("mixdog voice: the VAD weight could not be fetched, takes are decoded without it: {error}");
            }
            fetching.store(false, Ordering::SeqCst);
        }))
    }

    /// Reads the managed runtime state without installing or cleaning up anything.
    pub async fn status(&self) -> Result<Value, VoiceError> {
        let runtime = self.pipeline.runtime().await?;
        let settings = self.pipeline.settings();
        let fit = fit_vocabulary(&settings.vocabulary);
        let (models, disk_bytes) = self.pipeline.inventory().await.map_err(|e| VoiceError::transcription_failed(e.to_string()))?;
        let mut recommended = "light";
        let mut checking = false;
        if let Some(probe) = &self.hardware {
            probe.start_refresh();
            let hardware = probe.status();
            checking = hardware.checking;
            if recommend_standard(&hardware.gpus) {
                recommended = "standard";
            }
        }
        if models.len() == 1 {
            recommended = "standard";
        }
        let info = self.pipeline.runtime_info(&runtime).await;
        let state = self.changes.lock().unwrap();
        let progress = state.progress.lock().unwrap().as_ref().map(|p| json!({"part": p.label, "downloaded": p.downloaded, "total": p.total}));
        Ok(json!({
            "enabled": settings.enabled,
            "vocabulary": { "terms": settings.vocabulary, "used": fit.used, "dropped": fit.dropped },
            "busy": state.busy,
            "canCancel": state.cancel.is_some(),
            "progress": progress,
            "error": state.error,
            "models": models,
            "recommendedModelId": recommended,
            "checkingHardware": checking,
            "diskBytes": disk_bytes,
            "installed": runtime.installed,
            "modelId": runtime.model_id,
            "info": info,
            "components": {
                "whisper": runtime.binary && runtime.server_cmd.is_some(),
                "model": runtime.model,
                "ffmpeg": runtime.ffmpeg,
            },
        }))
    }

    pub(super) fn is_enabled(&self) -> bool {
        self.pipeline.settings().enabled
    }

    pub(super) fn off_generation(&self) -> u64 {
        self.off_generation.load(Ordering::SeqCst)
    }

    /// `enabled: None` flips the current state. Shows no install progress (the setup path).
    pub async fn toggle(&self, enabled: Option<bool>) -> ToggleResult {
        self.run_toggle(enabled, None).await
    }

    /// The toggle of a client that shows the install's progress on its hint line, cleared when the
    /// install ends, whatever its outcome.
    pub async fn toggle_with_hint(&self, enabled: Option<bool>, hint: Arc<dyn ProgressHint>) -> ToggleResult {
        self.run_toggle(enabled, Some(hint)).await
    }

    async fn install_missing(&self, progress: ProgressSink, cancel: CancellationToken) -> Result<(), String> {
        // Do not treat an unreadable state as an empty installation.
        let runtime = self.pipeline.runtime().await.map_err(|e| e.detail)?;
        if runtime.installed && !runtime.stale {
            return Ok(());
        }
        let missing = Missing { whisper: !runtime.binary || runtime.server_cmd.is_none() || runtime.stale, model: !runtime.model, ffmpeg: !runtime.ffmpeg };
        self.installer.install(missing, &runtime.model_id, Some(progress), cancel).await?;
        if !self.pipeline.runtime().await.map_err(|e| e.detail)?.installed {
            return Err("voice runtime install did not complete (still missing a required component)".into());
        }
        Ok(())
    }

    async fn run_toggle(&self, enabled: Option<bool>, hint: Option<Arc<dyn ProgressHint>>) -> ToggleResult {
        let requested_at = self.off_generation.load(Ordering::SeqCst);
        let current = self.pipeline.settings().enabled;
        let target = enabled.unwrap_or(!current);
        if !target {
            self.off_generation.fetch_add(1, Ordering::SeqCst);
            self.cancel_installation();
            self.changes.lock().unwrap().error = None;
            return match self.store.write_enabled(false, &|| true).await {
                Ok(_) => ToggleResult::Enabled(false),
                Err(error) => ToggleResult::OffFailed(error),
            };
        }
        let cancel = CancellationToken::new();
        let Ok(_change) = self.begin(Some(cancel.clone())) else { return ToggleResult::Busy };
        let shown = hint.clone().map(throttled_hint);
        let latest = self.changes.lock().unwrap().progress.clone();
        let progress: ProgressSink = Arc::new(move |p| {
            *latest.lock().unwrap() = Some(p.clone());
            if let Some(show) = &shown {
                show(p);
            }
        });
        let outcome = self.install_missing(progress, cancel.clone()).await;
        // Claim the final write before checking cancellation: no later cancel may promise
        // to stop an enable that has already entered the config store.
        let accepted = self.changes.lock().unwrap().cancel.take().is_some();
        let result = if !accepted || cancel.is_cancelled() || self.off_generation() != requested_at {
            ToggleResult::Enabled(false)
        } else if let Err(error) = outcome {
            ToggleResult::Failed(format!("Voice setup failed: {error}"))
        } else if current {
            self.fetch_missing_vad().await;
            ToggleResult::Enabled(true)
        } else {
            let generation = self.off_generation.clone();
            let proceed = move || generation.load(Ordering::SeqCst) == requested_at;
            match self.store.write_enabled(true, &proceed).await {
                Ok(wrote) => {
                    if wrote {
                        self.fetch_missing_vad().await;
                    }
                    ToggleResult::Enabled(wrote)
                }
                Err(error) => ToggleResult::Failed(format!("Voice setup failed: {error}")),
            }
        };
        self.changes.lock().unwrap().error = result.notice_error();
        if let Some(hint) = &hint {
            hint.clear().await;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::super::pipeline::tests::{FakeEngine, FakeTools, Fixed, install, manifest};
    use super::*;

    #[test]
    fn recommendation_skips_software_devices_and_uses_total_memory() {
        let card =
            |name: &str, mib: i64| Gpu { index: 0, uuid: "Vulkan0".into(), vendor: "", name: name.into(), memory_bytes: mib << 20, free_memory_bytes: 0 };
        assert!(!recommend_standard(&[]));
        assert!(!recommend_standard(&[card("llvmpipe (LLVM)", 8192), card("card", 4095)]));
        assert!(recommend_standard(&[card("card", 4096)]));
    }

    struct Store(Mutex<Vec<bool>>);
    #[async_trait]
    impl VoiceEnabledStore for Store {
        async fn write_enabled(&self, enabled: bool, proceed: &(dyn Fn() -> bool + Send + Sync)) -> Result<bool, String> {
            if !proceed() {
                return Ok(false);
            }
            self.0.lock().unwrap().push(enabled);
            Ok(true)
        }
    }

    struct Installer {
        dir: std::path::PathBuf,
        seen: Mutex<Vec<Missing>>,
        off_during: Option<Arc<VoiceSetupSlot>>,
    }
    type VoiceSetupSlot = Mutex<Option<Arc<VoiceSetup>>>;

    #[async_trait]
    impl VoiceInstaller for Installer {
        async fn install(&self, missing: Missing, _: &str, _: Option<ProgressSink>, _: CancellationToken) -> Result<(), String> {
            self.seen.lock().unwrap().push(missing);
            install(&self.dir);
            if let Some(slot) = &self.off_during {
                let setup = slot.lock().unwrap().clone().unwrap();
                setup.toggle(Some(false)).await;
            }
            Ok(())
        }
    }

    fn setup(dir: &std::path::Path, off_during: Option<Arc<VoiceSetupSlot>>) -> (Arc<VoiceSetup>, Arc<Store>, Arc<Installer>) {
        let pipeline = Arc::new(VoicePipeline::new(
            dir.to_owned(),
            manifest(),
            Arc::new(Fixed(json!({}))),
            Arc::new(FakeEngine::default()),
            Arc::new(FakeTools::default()),
            mixdog_rt::testing::tokens().durability_io,
        ));
        let store = Arc::new(Store(Mutex::default()));
        let installer = Arc::new(Installer { dir: dir.to_owned(), seen: Mutex::default(), off_during });
        (Arc::new(VoiceSetup::new(pipeline, store.clone(), installer.clone())), store, installer)
    }

    #[tokio::test]
    async fn turning_on_installs_only_what_is_missing_then_persists() {
        let dir = tempfile::tempdir().unwrap();
        let (setup, store, installer) = setup(dir.path(), None);
        assert_eq!(setup.status().await.unwrap()["installed"], false);
        assert_eq!(setup.toggle(Some(true)).await, ToggleResult::Enabled(true));
        assert_eq!(*installer.seen.lock().unwrap(), vec![Missing { whisper: true, model: true, ffmpeg: true }]);
        assert_eq!(*store.0.lock().unwrap(), vec![true]);
        assert_eq!(setup.status().await.unwrap()["components"], json!({"whisper": true, "model": true, "ffmpeg": true}));
    }

    #[tokio::test]
    async fn turning_on_what_is_already_on_replaces_a_runtime_older_than_the_manifest() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let mut newer = manifest();
        newer.version = "9.9.9".into();
        let pipeline = Arc::new(VoicePipeline::new(
            dir.path().to_owned(),
            newer,
            Arc::new(Fixed(json!({ "enabled": true }))),
            Arc::new(FakeEngine::default()),
            Arc::new(FakeTools::default()),
            mixdog_rt::testing::tokens().durability_io,
        ));
        let installer = Arc::new(Installer { dir: dir.path().to_owned(), seen: Mutex::default(), off_during: None });
        let setup = VoiceSetup::new(pipeline, Arc::new(Store(Mutex::default())), installer.clone());
        assert_eq!(setup.status().await.unwrap()["installed"], true);
        assert_eq!(setup.toggle(Some(true)).await, ToggleResult::Enabled(true));
        assert_eq!(*installer.seen.lock().unwrap(), vec![Missing { whisper: true, model: false, ffmpeg: false }]);
    }

    #[tokio::test]
    async fn an_off_accepted_during_install_wins() {
        let dir = tempfile::tempdir().unwrap();
        let slot: Arc<VoiceSetupSlot> = Arc::default();
        let (setup, store, _) = setup(dir.path(), Some(slot.clone()));
        *slot.lock().unwrap() = Some(setup.clone());
        // The nested OFF runs inside the install; the ON write must then be skipped.
        assert_eq!(setup.toggle(Some(true)).await, ToggleResult::Enabled(false));
        assert_eq!(*store.0.lock().unwrap(), vec![false]);
        assert_eq!(setup.status().await.unwrap()["busy"], false);
    }

    #[tokio::test]
    async fn a_runtime_read_that_never_ran_installs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (setup, store, installer) = setup(dir.path(), None);
        let _refused = mixdog_rt::testing::refuse_jobs_on_this_thread();
        assert!(matches!(setup.toggle(Some(true)).await, ToggleResult::Failed(_)));
        assert!(installer.seen.lock().unwrap().is_empty());
        assert!(store.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_client_without_a_thread_can_watch_cancel_and_retry() {
        struct Waiting(tokio::sync::Notify);
        #[async_trait]
        impl VoiceInstaller for Waiting {
            async fn install(&self, _: Missing, key: &str, progress: Option<ProgressSink>, cancel: CancellationToken) -> Result<(), String> {
                assert_eq!(key, "standard");
                progress.unwrap()(Progress { label: "model".into(), downloaded: 25, total: 50 });
                self.0.notify_one();
                cancel.cancelled().await;
                Err("cancelled".into())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let (base, store, _) = setup(dir.path(), None);
        let waiting = Arc::new(Waiting(tokio::sync::Notify::new()));
        let setup = VoiceSetup::new(base.pipeline.clone(), store.clone(), waiting.clone());
        let (result, ()) = tokio::join!(setup.toggle(Some(true)), async {
            waiting.0.notified().await;
            let status = setup.status().await.unwrap();
            assert_eq!(status["busy"], true);
            assert_eq!(status["progress"], json!({"part":"model", "downloaded":25, "total":50}));
            assert_eq!(setup.toggle(Some(true)).await, ToggleResult::Busy);
            assert!(setup.remove("all").await.is_err());
            assert!(setup.cancel_installation());
        });
        assert_eq!(result, ToggleResult::Enabled(false));
        assert!(store.0.lock().unwrap().is_empty());
        let status = setup.status().await.unwrap();
        assert_eq!(status["busy"], false);
        assert!(status["progress"].is_null() && status["error"].is_null());
        install(dir.path());
        assert_eq!(setup.toggle(Some(true)).await, ToggleResult::Enabled(true));
    }

    #[tokio::test]
    async fn choosing_does_not_download_and_removing_one_weight_keeps_the_other() {
        #[derive(Default)]
        struct Preferences(Mutex<Value>);
        impl crate::voice::VoiceSettingsSource for Preferences {
            fn voice_section(&self) -> Value {
                self.0.lock().unwrap().clone()
            }
        }
        #[async_trait]
        impl VoiceEnabledStore for Preferences {
            async fn write_enabled(&self, enabled: bool, _: &(dyn Fn() -> bool + Send + Sync)) -> Result<bool, String> {
                self.0.lock().unwrap()["enabled"] = json!(enabled);
                Ok(true)
            }
            async fn write_model(&self, model: String, installed: bool) -> Result<(), String> {
                let mut doc = self.0.lock().unwrap();
                doc["transcription"]["modelId"] = json!(model);
                if !installed {
                    doc["enabled"] = json!(false);
                }
                Ok(())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let settings = Arc::new(Preferences(Mutex::new(json!({"enabled":true}))));
        let mut light = manifest();
        light.vad = None;
        light.model_key = "light".into();
        light.model_filename = "small.bin".into();
        let mut standard = manifest();
        standard.vad = None;
        let pipeline = VoicePipeline::new(
            dir.path().to_owned(),
            standard,
            settings.clone(),
            Arc::new(FakeEngine::default()),
            Arc::new(FakeTools::default()),
            mixdog_rt::testing::tokens().durability_io,
        )
        .with_light(Some(light));
        let installer = Arc::new(Installer { dir: dir.path().to_owned(), seen: Mutex::default(), off_during: None });
        let setup = VoiceSetup::new(Arc::new(pipeline), settings, installer.clone());
        let before = setup.status().await.unwrap();
        assert_eq!(before["modelId"], "standard");
        assert_eq!(before["recommendedModelId"], "light");
        assert_eq!(before["models"][0]["installed"], true);
        assert_eq!(before["models"][1]["installed"], false);
        assert_eq!(setup.toggle(Some(true)).await, ToggleResult::Enabled(true));
        setup.choose("light").await.unwrap();
        assert_eq!(setup.status().await.unwrap()["enabled"], false);
        assert!(installer.seen.lock().unwrap().is_empty());
        std::fs::write(dir.path().join("voice/models/small.bin"), b"light").unwrap();
        assert_eq!(setup.toggle(Some(true)).await, ToggleResult::Enabled(true));
        setup.remove("standard").await.unwrap();
        let status = setup.status().await.unwrap();
        assert_eq!(status["enabled"], true);
        assert_eq!(status["installed"], true);
        assert_eq!(status["modelId"], "light");
        assert_eq!(status["diskBytes"], before["diskBytes"]);
        setup.remove("runtime").await.unwrap();
        assert_eq!(setup.status().await.unwrap()["diskBytes"], 5);
        setup.remove("all").await.unwrap();
        assert_eq!(setup.status().await.unwrap()["diskBytes"], 0);
    }

    #[tokio::test]
    async fn failed_install_keeps_the_detail_until_the_next_try() {
        struct Offline;
        #[async_trait]
        impl VoiceInstaller for Offline {
            async fn install(&self, _: Missing, _: &str, _: Option<ProgressSink>, _: CancellationToken) -> Result<(), String> {
                Err("offline".into())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let (base, store, _) = setup(dir.path(), None);
        let setup = VoiceSetup::new(base.pipeline.clone(), store, Arc::new(Offline));
        assert!(matches!(setup.toggle(Some(true)).await, ToggleResult::Failed(_)));
        let failed = setup.status().await.unwrap();
        assert_eq!(failed["busy"], false);
        assert_eq!(failed["error"], "Voice setup failed: offline");
        assert!(failed["progress"].is_null());
        install(dir.path());
        assert_eq!(setup.toggle(Some(true)).await, ToggleResult::Enabled(true));
        assert!(setup.status().await.unwrap()["error"].is_null());
    }

    fn status_service(dir: &std::path::Path, installed: bool) -> super::super::service::VoiceService {
        use mixdog_core_api::ids::ThreadId;

        struct NoHints;
        impl super::super::service::ProgressHints for NoHints {
            fn hint_for(&self, _: &ThreadId) -> Arc<dyn ProgressHint> {
                struct Silent;
                #[async_trait]
                impl ProgressHint for Silent {
                    fn show(&self, _: String, _: Option<u8>) {}
                    async fn clear(&self) {}
                }
                Arc::new(Silent)
            }
        }

        if installed {
            install(dir);
        }
        let pipeline = Arc::new(VoicePipeline::new(
            dir.to_owned(),
            manifest(),
            Arc::new(Fixed(json!({ "enabled": installed }))),
            Arc::new(FakeEngine::default()),
            Arc::new(FakeTools::default()),
            mixdog_rt::testing::tokens().durability_io,
        ));
        let setup = Arc::new(VoiceSetup::new(
            pipeline.clone(),
            Arc::new(Store(Mutex::default())),
            Arc::new(Installer { dir: dir.to_owned(), seen: Mutex::default(), off_during: None }),
        ));
        super::super::service::VoiceService::new(pipeline, setup, Arc::new(NoHints))
    }

    fn get_voice_status_request() -> mixdog_core_api::CoreRequest {
        use mixdog_core_api::ids::{ConnectionId, Method};
        use mixdog_core_api::{CallContext, CoreRequest};
        use mixdog_protocol::Origin;
        use tokio_util::sync::CancellationToken;

        CoreRequest {
            method: Method("voice/getVoiceStatus"),
            params: json!({}),
            op: None,
            ctx: CallContext::connection(ConnectionId(1), Origin::Local, CancellationToken::new()),
        }
    }

    /// Defect caught: distinguishing read errors from an absent runtime must keep `installed: false`
    /// as a successful `voice/getVoiceStatus` reply when the runtime is genuinely missing on disk.
    #[tokio::test]
    async fn status_reports_not_installed_when_runtime_is_absent() {
        use mixdog_core_api::{DomainService, Reply};

        let dir = tempfile::tempdir().unwrap();
        let service = status_service(dir.path(), false);
        let Reply::Value(status) = service.call(get_voice_status_request()).await.unwrap() else {
            panic!("expected value reply");
        };
        assert_eq!(status["installed"], false);
        assert_eq!(status["components"], json!({"whisper": false, "model": false, "ffmpeg": false}));
    }

    /// Defect caught: `voice/getVoiceStatus` turned a runtime-read error into a successful
    /// `installed: false` reply, making the desktop hide the mic and end a running dictation take.
    #[tokio::test]
    async fn status_errors_instead_of_reporting_uninstalled_when_runtime_read_fails() {
        use mixdog_core_api::{CoreError, DomainService};

        let dir = tempfile::tempdir().unwrap();
        let service = status_service(dir.path(), true);
        let _refused = mixdog_rt::testing::refuse_jobs_on_this_thread();
        let err = service.call(get_voice_status_request()).await.unwrap_err();
        match err {
            CoreError::DomainError { domain, code, message, .. } => {
                assert_eq!(&*domain, "voice");
                assert_eq!(code, None);
                assert!(message.as_deref().is_some_and(|m| m.contains("voice runtime state could not be read")), "{message:?}");
            }
            other => panic!("expected voice DomainError, got {other:?}"),
        }
    }
}
