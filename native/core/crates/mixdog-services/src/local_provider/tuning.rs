//! A measurement owns a request slot until the last trial server has exited and the winner is on disk.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use mixdog_protocol::{LocalSpeeds, LocalTuning};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use super::assets::probe;
use super::context::{settings_path, write_settings};
use super::fit::estimate;
use super::gguf::{Features, installed_features};
use super::hardware::{Gpu, Hardware, select_gpu};
use super::installations::{BeginCommit, Progress};
use super::provider::{LocalProvider, ProviderError};

/// When a trial is given up.
#[derive(Debug, PartialEq, Eq)]
enum Patience {
    InAll(Duration),
    Silent(Duration),
}

/// Nobody knows yet how long a trial takes here. A processor alone reads the text for minutes, and a large model comes from the disk for as
/// long, so only one that says nothing more is given up.
const FIRST_TRIAL: Patience = Patience::Silent(Duration::from_secs(600));

/// What takes longer than this has lost against a trial that took `fastest`.
fn limit(fastest: Duration) -> Patience {
    Patience::InAll(fastest * 2 + Duration::from_secs(30))
}

mod measurement;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Card {
    uuid: String,
    bytes: i64,
}

impl From<&Gpu> for Card {
    fn from(gpu: &Gpu) -> Self {
        Self { uuid: gpu.uuid.clone(), bytes: gpu.memory_bytes }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Target {
    version: String,
    card: Option<Card>,
    window: i64,
}

impl Target {
    pub(super) fn matches(&self, version: Option<&str>, card: Option<&Gpu>, window: i64) -> bool {
        Some(self.version.as_str()) == version && self.card == card.map(Card::from) && self.window == window
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Setting {
    LargeBatch,
    ExpertCache(u32),
    DraftMtp,
    NgramMod,
}

impl Setting {
    pub(super) fn append(self, args: &mut Vec<String>) {
        let pair = match self {
            Self::LargeBatch => ["--ubatch-size", "2048"],
            Self::ExpertCache(mib) => {
                args.extend(["--moe-cache-mib".into(), mib.to_string()]);
                ["--moe-cache-cpu-share", "0.5"]
            }
            Self::DraftMtp => ["--spec-type", "draft-mtp"],
            Self::NgramMod => ["--spec-type", "ngram-mod"],
        };
        args.extend(pair.map(String::from));
    }

    fn name(self) -> String {
        match self {
            Self::LargeBatch => "ubatch-2048".into(),
            Self::ExpertCache(mib) => format!("moe-cache-{mib}-MiB"),
            Self::DraftMtp => "draft-mtp".into(),
            Self::NgramMod => "ngram-mod".into(),
        }
    }

    fn add_to(self, best: &[Self]) -> Vec<Self> {
        let mut next = best.to_vec();
        if matches!(self, Self::ExpertCache(_)) {
            next.retain(|s| !matches!(s, Self::ExpertCache(_)));
        }
        next.push(self);
        next
    }
}

fn candidates(card: Option<&Gpu>, bytes: i64, features: Features) -> Vec<Setting> {
    let mut settings = Vec::new();
    if card.is_none_or(|gpu| gpu.free_memory_bytes < bytes) {
        settings.push(Setting::LargeBatch);
        if features.moe
            && let Some(gpu) = card
        {
            // Fit budgets the cache while placing experts. Explicit CPU overrides would prevent fitting.
            let free = gpu.free_memory_bytes >> 20;
            for mib in [free / 4, free / 2] {
                if mib > 0
                    && let Ok(size) = u32::try_from(mib)
                {
                    settings.push(Setting::ExpertCache(size));
                }
            }
        }
    }
    settings.push(if features.mtp { Setting::DraftMtp } else { Setting::NgramMod });
    settings
}

#[derive(Clone)]
pub(super) struct Trial {
    pub target: Target,
    pub hardware: Hardware,
    pub card: Option<Gpu>,
    pub settings: Vec<Setting>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Attempt {
    settings: Vec<Setting>,
    speeds: Option<LocalSpeeds>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Record {
    at: String,
    target: Target,
    pub settings: Vec<Setting>,
    before: LocalSpeeds,
    best: LocalSpeeds,
    attempts: Vec<Attempt>,
}

pub(super) fn path(data: &Path, id: &str) -> PathBuf {
    settings_path(id, data).with_extension("tuning.json")
}

fn step(speed: LocalSpeeds) -> f64 {
    4000.0 / speed.read_per_second + 400.0 / speed.write_per_second
}

impl Record {
    #[allow(clippy::disallowed_methods, reason = "read on the durability lane")]
    pub(super) fn read(data: &Path, id: &str) -> Option<Self> {
        let bytes = std::fs::read(path(data, id)).ok()?;
        let record: Self = serde_json::from_slice(&bytes).ok()?;
        (measurement::valid(record.before) && measurement::valid(record.best)).then_some(record)
    }

    pub(super) fn applies(&self, version: Option<&str>, card: Option<&Gpu>, window: i64) -> bool {
        self.target.matches(version, card, window)
    }

    pub(super) fn summary(&self, applies: bool) -> LocalTuning {
        LocalTuning {
            at: self.at.clone(),
            applies,
            read_per_second: self.best.read_per_second,
            write_per_second: self.best.write_per_second,
            before: self.before,
        }
    }

    fn consider(&mut self, settings: Vec<Setting>, speeds: Option<LocalSpeeds>) {
        if let Some(speed) = speeds
            && step(speed) <= 0.95 * step(self.best)
        {
            self.best = speed;
            self.settings.clone_from(&settings);
        }
        self.attempts.push(Attempt { settings, speeds });
    }

    /// `again` is a second run without settings. The better of the two is what the winner has to beat.
    fn defend(&mut self, again: Option<LocalSpeeds>) {
        self.attempts.push(Attempt { settings: Vec::new(), speeds: again });
        let Some(speed) = again.filter(|speed| step(*speed) < step(self.before)) else { return };
        self.before = speed;
        if step(self.best) > 0.95 * step(speed) {
            self.best = speed;
            self.settings.clear();
        }
    }
}

/// How far the job is, in trials and within the one that runs.
struct Steps {
    publish: Progress,
    total: usize,
    done: usize,
    percent: AtomicUsize,
}

impl Steps {
    fn begin(&mut self, done: usize, candidate: &str) {
        self.done = done;
        let percent = 100 * done / self.total;
        self.percent = AtomicUsize::new(percent);
        (self.publish)(serde_json::Map::from_iter([
            ("stage".into(), json!("tuning")),
            ("done".into(), json!(done)),
            ("total".into(), json!(self.total)),
            ("candidate".into(), json!(candidate)),
            ("percent".into(), json!(percent)),
        ]));
    }

    /// `part` of the trial is over. Every token says so, and people see whole percents.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "from 0 to 100")]
    fn hear(&self, part: f64) {
        let trials = self.done as f64 + part.clamp(0.0, 1.0);
        let percent = (100.0 * trials / self.total as f64) as usize;
        if self.percent.fetch_max(percent, Ordering::Relaxed) < percent {
            (self.publish)(serde_json::Map::from_iter([("percent".into(), json!(percent))]));
        }
    }
}

impl LocalProvider {
    pub(super) async fn tune(
        self: &Arc<Self>,
        entry: &Value,
        publish: Progress,
        cancel: CancellationToken,
        commit: BeginCommit,
    ) -> Result<Value, ProviderError> {
        self.ensure_startup_recovered().await;
        let id = entry["id"].as_str().unwrap_or_default();
        let window = self.context_settings(entry).await?["contextWindow"].as_i64().unwrap_or_default();
        let bytes = estimate(entry, window).bytes;
        let slot = self.read_runtime_state().await?.active.ok_or_else(|| ProviderError::Failed("[local-provider] runtime is not installed".into()))?;
        let weights = self.catalog.model_path(entry);
        let features = probe(self.catalog.lane(), move || installed_features(&weights)).await?.unwrap_or_default();
        self.server.stop().await.map_err(ProviderError::Failed)?;
        let hardware = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Failed("aborted".into())),
            hw = self.hardware().detect(true) => hw,
        };
        let card = select_gpu(&hardware, bytes).map_err(|e| ProviderError::Failed(e.to_string()))?;
        let target = Target { version: slot.version, card: card.as_ref().map(Card::from), window };
        let choices = candidates(card.as_ref(), bytes, features);
        let mut trial = Trial { target, hardware, card, settings: Vec::new() };
        let mut steps = Steps { publish, total: choices.len() + 2, done: 0, percent: AtomicUsize::new(0) };
        steps.begin(0, "default");
        let (before, mut fastest) = self.measure(id, &trial, &cancel, FIRST_TRIAL, &steps).await?;
        let before = before?;
        let mut record = Record {
            at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            target: trial.target.clone(),
            settings: Vec::new(),
            before,
            best: before,
            attempts: vec![Attempt { settings: Vec::new(), speeds: Some(before) }],
        };
        for setting in choices {
            steps.begin(record.attempts.len(), &setting.name());
            trial.settings = setting.add_to(&record.settings);
            let (speeds, took) = self.measure(id, &trial, &cancel, limit(fastest), &steps).await?;
            let speeds = speeds.ok();
            if speeds.is_some() {
                fastest = fastest.min(took);
            }
            record.consider(std::mem::take(&mut trial.settings), speeds);
        }
        // Other work on the computer slows one run and not the next: where only the first was slow, everything after it looks faster.
        if !record.settings.is_empty() {
            steps.begin(record.attempts.len(), "default");
            trial.settings.clear();
            let (again, _) = self.measure(id, &trial, &cancel, limit(fastest), &steps).await?;
            record.defend(again.ok());
        }
        if !self.model_installed(entry).await? {
            return Err(ProviderError::Failed("[local-provider] model files changed during tuning".into()));
        }
        if cancel.is_cancelled() || !commit() {
            return Err(ProviderError::Failed("aborted".into()));
        }
        let file = path(&self.catalog.data_dir, id);
        let bytes = serde_json::to_vec(&record).map_err(|e| ProviderError::Failed(e.to_string()))?;
        probe(self.catalog.lane(), move || write_settings(&file, &bytes)).await?.map_err(|e| ProviderError::Failed(e.to_string()))?;
        self.server.clear_last_error();
        (steps.publish)(serde_json::Map::from_iter([("done".into(), json!(steps.total))]));
        Ok(json!({"modelId": id, "tuning": record.summary(true)}))
    }

    // A failed trial loses. Failure to reap its child or cancellation ends the whole job.
    async fn measure(
        self: &Arc<Self>,
        id: &str,
        trial: &Trial,
        cancel: &CancellationToken,
        patience: Patience,
        steps: &Steps,
    ) -> Result<(Result<LocalSpeeds, ProviderError>, Duration), ProviderError> {
        let started = mixdog_rt::time::Instant::now();
        let news = Notify::new();
        let run = async {
            let ready = self.launch_model(id, Some(cancel.clone()), Some(trial.clone()), &|| {}).await?;
            let heard = |part| {
                news.notify_one();
                steps.hear(part);
            };
            measurement::run(&ready, &heard).await.map_err(ProviderError::Failed)
        };
        let over = async {
            match patience {
                Patience::InAll(limit) => mixdog_rt::time::sleep(limit).await,
                Patience::Silent(limit) => while mixdog_rt::time::timeout(limit, news.notified()).await.is_ok() {},
            }
        };
        let outcome = tokio::select! {
            _ = cancel.cancelled() => Err(ProviderError::Failed("aborted".into())),
            result = run => result,
            () = over => Err(ProviderError::Failed(format!("[local-provider] measurement given up: {patience:?}"))),
        };
        let took = started.elapsed();
        self.server.stop().await.map_err(ProviderError::Failed)?;
        if cancel.is_cancelled() {
            return Err(ProviderError::Failed("aborted".into()));
        }
        Ok((outcome, took))
    }
}
