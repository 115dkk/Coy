//! What the core says of the local models (`toolModules`, `localProvider`), and what the page makes of it. It is read leniently: a state that is
//! not known here leaves its row quiet, and never the page empty.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

/// The backend that finds its cards only once it is installed, and that works without one too (docs/adr/0062).
const VULKAN: &str = "Vulkan";
/// That of Apple's chips, whose card and processor have one memory.
const METAL: &str = "Metal";
/// Of the computer's memory so much is left to everything else.
const LEFT_ALONE: u64 = 2 << 30;
/// Models that were found on Hugging Face have names of this kind. The others are Coy's proposals.
const FOUND: &str = "hf-";
/// The member with the speeds. They alone are no whole numbers.
const TUNING: &str = "tuning";

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Status {
    pub platform_supported: bool,
    /// Its models are among those that a conversation can use.
    pub enabled: bool,
    pub runtime: Runtime,
    pub hardware: Hardware,
    #[serde(deserialize_with = "each")]
    pub models: Vec<Model>,
    pub running: bool,
    pub starting: bool,
    pub active_model: Option<String>,
    pub idle_ttl_seconds: u32,
    #[serde(deserialize_with = "each")]
    pub installations: Vec<Job>,
    pub installation_command_error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Runtime {
    pub installed: bool,
    pub version: String,
    pub download_bytes: u64,
    pub backend: String,
    pub update: Option<Update>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Update {
    pub state: String,
    pub available: bool,
    pub latest_version: Option<String>,
    pub download_bytes: Option<u64>,
    pub last_error: Option<UpdateError>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdateError {
    /// What was being done: `check`, or one that changes it.
    pub operation: String,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Hardware {
    #[serde(deserialize_with = "each")]
    pub gpus: Vec<Card>,
    pub memory: Option<Memory>,
    pub checking: bool,
    pub checked_at: Option<i64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Card {
    pub name: String,
    pub memory_bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Memory {
    pub total_bytes: Option<u64>,
}

/// How a model runs on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fit {
    Gpu,
    Split,
    Cpu,
    TooLarge,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub size_bytes: u64,
    pub estimated_vram_bytes: Option<u64>,
    pub supports_function_calling: Option<bool>,
    pub recommended: bool,
    #[serde(deserialize_with = "known")]
    pub fit: Option<Fit>,
    pub compatible: Option<bool>,
    pub installed: bool,
    #[serde(deserialize_with = "known")]
    pub tuning: Option<Tuning>,
}

/// How fast a model was when its settings were last measured, in tokens per second (docs/adr/0064).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tuning {
    /// The card, the runtime and the context size are still those of the measurement.
    pub applies: bool,
    pub read_per_second: f64,
    pub write_per_second: f64,
}

impl Model {
    /// It was found on Hugging Face, and is in the list only since the person has wanted it.
    pub fn was_found(&self) -> bool {
        self.id.starts_with(FOUND)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Runtime,
    Model,
    /// The settings of an installed model are measured.
    Tune,
    /// An agent has a model checked or repaired.
    #[default]
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Running,
    /// It has been told to stop, and has not yet.
    Cancelling,
    Paused,
    Failed,
    /// It has ended well, or is something new.
    #[default]
    #[serde(other)]
    Over,
}

/// A download, and what comes after it, or a measurement.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Job {
    /// One that was found on the disk after a start has none.
    pub job_id: Option<String>,
    pub phase: Phase,
    pub model_id: Option<String>,
    pub state: State,
    pub stage: String,
    percent: Option<f64>,
    pub error: Option<String>,
    /// How much room there is on a disk that was too full to begin.
    pub free_bytes: Option<u64>,
    received_bytes: Option<u64>,
    total_bytes: Option<u64>,
}

impl Job {
    /// The model that it is about. That of the runtime is about none.
    pub fn model(&self) -> Option<&str> {
        self.model_id.as_deref().filter(|_| self.phase != Phase::Runtime)
    }

    /// What the core is told to throw away with it. Of a measurement that is no file.
    pub fn discards(&self) -> Value {
        match self.model() {
            Some(id) => json!({ "phase": self.phase, "modelId": id }),
            None => json!({ "phase": Phase::Runtime }),
        }
    }

    pub fn is_at_work(&self) -> bool {
        matches!(self.state, State::Running | State::Cancelling)
    }

    /// What has come, of how much.
    pub fn bytes(&self) -> Option<(u64, u64)> {
        let total = self.total_bytes.filter(|total| *total > 0)?;
        Some((self.received_bytes.unwrap_or_default().min(total), total))
    }

    pub fn percent(&self) -> Option<f64> {
        let of_bytes = || self.bytes().map(|(received, total)| received as f64 / total as f64 * 100.);
        self.percent.or_else(of_bytes).map(|percent| percent.clamp(0., 100.))
    }
}

/// How it stands with a model that is not installed, or with a measurement.
#[derive(Clone, Debug, PartialEq)]
pub enum Stands<'a> {
    Offered,
    TooLarge,
    /// It is wanted, and there is nothing yet to be seen of it.
    Waits,
    /// Its own job, or before it that of the runtime.
    Comes(&'a Job),
    Paused(&'a Job),
    Failed(&'a Job),
}

impl<'a> Stands<'a> {
    fn of(job: &'a Job) -> Option<Stands<'a>> {
        Some(match job.state {
            State::Running | State::Cancelling => Stands::Comes(job),
            State::Paused => Stands::Paused(job),
            State::Failed => Stands::Failed(job),
            State::Over => return None,
        })
    }
}

/// What is known of the graphics cards.
#[derive(Clone, Debug, PartialEq)]
pub enum Cards<'a> {
    There(&'a [Card]),
    None,
    /// The runtime finds them, and it is not installed.
    NotYet,
    Checking,
    Unread(&'a str),
}

impl Status {
    /// `None` as long as the core has not read its own list.
    pub fn read(section: &Value) -> Option<Status> {
        let local = section.get("localProvider").filter(|local| local["runtime"].is_object())?;
        Status::deserialize(plain(local)).inspect_err(|error| log::warn!("the local models do not read: {error}")).ok()
    }

    /// The processor can do all of the work, where there is no card.
    pub fn shares(&self) -> bool {
        self.runtime.backend == VULKAN
    }

    pub fn cards(&self) -> Cards<'_> {
        let hardware = &self.hardware;
        match &hardware.error {
            _ if !hardware.gpus.is_empty() => Cards::There(&hardware.gpus),
            _ if !self.runtime.installed && self.shares() => Cards::NotYet,
            // While it is looked at again, what was seen before holds.
            _ if hardware.checking && hardware.checked_at.is_none() => Cards::Checking,
            Some(error) => Cards::Unread(error),
            None => Cards::None,
        }
    }

    fn job(&self, phase: Phase, model: Option<&str>) -> Option<&Job> {
        self.installations.iter().find(|job| job.phase == phase && job.model_id.as_deref().filter(|id| !id.is_empty()) == model)
    }

    /// The download of the runtime, or of a newer one.
    pub fn runtime_stands(&self) -> Option<Stands<'_>> {
        self.job(Phase::Runtime, None).and_then(Stands::of)
    }

    /// How a model runs, by the core, or by the rule of docs/adr/0062 for one that is only looked at.
    pub fn fit(&self, model: &Model) -> Fit {
        model.fit.or_else(|| Some(if model.compatible? { Fit::Gpu } else { Fit::TooLarge })).unwrap_or_else(|| self.judge(model))
    }

    fn judge(&self, model: &Model) -> Fit {
        let card = self.hardware.gpus.iter().map(|card| card.memory_bytes).max();
        let needs = model.estimated_vram_bytes.unwrap_or_default();
        // What is not known is taken for enough.
        let spare = self.hardware.memory.and_then(|memory| memory.total_bytes).map_or(u64::MAX, |total| total.saturating_sub(LEFT_ALONE));
        let room = match card {
            // A card without memory of its own has the computer's, so the two are not added.
            _ if self.shares() => spare.max(card.unwrap_or_default()),
            Some(card) if self.runtime.backend == METAL => card,
            // NVIDIA's cards all have their own.
            Some(card) => spare.saturating_add(card),
            None => 0,
        };
        match card {
            _ if needs > room => Fit::TooLarge,
            Some(card) if needs <= card => Fit::Gpu,
            Some(_) => Fit::Split,
            None => Fit::Cpu,
        }
    }

    /// The same for the person. Before anybody knows whether there is a card, only that is said which holds without one.
    pub fn runs(&self, model: &Model) -> Option<Fit> {
        let fit = self.fit(model);
        let is_certain = match self.cards() {
            Cards::Checking => false,
            Cards::NotYet => fit != Fit::Cpu,
            _ => true,
        };
        is_certain.then_some(fit)
    }

    /// `wishes` wait for the runtime, whose download is shown with the first of them. `asked`: a call for this model is on its way.
    pub fn stands(&self, model: &Model, wishes: &[String], asked: bool) -> Stands<'_> {
        if let Some(stands) = self.job(Phase::Model, Some(&model.id)).and_then(Stands::of) {
            // Another try has begun, and the core has not said so yet.
            return if asked && matches!(stands, Stands::Failed(_) | Stands::Paused(_)) { Stands::Waits } else { stands };
        }
        match wishes.iter().position(|wish| *wish == model.id) {
            Some(0) if !asked => self.runtime_stands().unwrap_or(Stands::Waits),
            Some(_) => Stands::Waits,
            None if asked => Stands::Waits,
            None if self.fit(model) == Fit::TooLarge => Stands::TooLarge,
            None => Stands::Offered,
        }
    }

    /// The measurement of an installed model. Of one that was stopped nothing is kept, so there is nothing to go on with.
    pub fn tune_stands(&self, model: &Model) -> Option<Stands<'_>> {
        self.job(Phase::Tune, Some(&model.id)).and_then(Stands::of).filter(|stands| !matches!(stands, Stands::Paused(_)))
    }

    /// The model runs here, and so it can be measured.
    pub fn can_tune(&self, model: &Model) -> bool {
        self.runtime.installed && self.runs(model) != Some(Fit::TooLarge)
    }

    pub fn installed(&self) -> impl Iterator<Item = &Model> {
        self.models.iter().filter(|model| model.installed)
    }

    /// The models that can be installed: the one for this computer first, and those that it cannot hold last. `elsewhere` is shown in the search.
    pub fn proposed(&self, elsewhere: Option<&str>) -> Vec<&Model> {
        let mut proposed: Vec<_> = self.models.iter().filter(|model| !model.installed && Some(model.id.as_str()) != elsewhere).collect();
        proposed.sort_by_key(|model| (self.fit(model) == Fit::TooLarge, !model.recommended));
        proposed
    }

    /// The model whose Install the page leads with: the recommended one, while there is none and none is coming.
    pub fn leads(&self, wishes: &[String]) -> Option<&str> {
        let begun = !wishes.is_empty() || self.installations.iter().any(Job::is_at_work) || self.installed().next().is_some();
        self.models.iter().find(|model| model.recommended && !begun).map(|model| model.id.as_str())
    }

    /// `None`: it is not in the memory. Else whether it is there already.
    pub fn loaded(&self, model: &Model) -> Option<bool> {
        let active = self.active_model.as_deref() == Some(&model.id);
        (active && (self.running || self.starting)).then_some(self.running)
    }

    /// The models that have been installed since `before`.
    pub fn new_since(&self, before: &Status) -> Vec<String> {
        let was = |id: &str| before.models.iter().any(|model| model.installed && model.id == id);
        self.installed().filter(|model| !was(&model.id)).map(|model| model.id.clone()).collect()
    }
}

/// The value without what is not there, and with whole numbers, which all of these are but the speeds. One that is written in another way is not to
/// empty the page.
pub fn plain(value: &Value) -> Value {
    match value {
        Value::Object(members) => {
            let there = members.iter().filter(|(_, member)| !member.is_null());
            there.map(|(name, member)| (name.clone(), if name == TUNING { member.clone() } else { plain(member) })).collect()
        }
        Value::Array(all) => all.iter().map(plain).collect(),
        Value::Number(number) if !number.is_u64() => (number.as_f64().unwrap_or_default().max(0.).round() as u64).into(),
        other => other.clone(),
    }
}

/// What reads of a list.
fn each<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(from: D) -> Result<Vec<T>, D::Error> {
    let all = Option::<Vec<Value>>::deserialize(from)?.unwrap_or_default();
    Ok(all.into_iter().filter_map(|one| serde_json::from_value(one).ok()).collect())
}

/// A value that is known here.
fn known<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(from)?).ok())
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::{Value, json};

    use super::{Cards, Fit, Job, Model, Stands, Status, Tuning};

    const GB: u64 = 1 << 30;

    /// A computer with the runtime for any card. `card` and `memory` in GB.
    pub fn status(card: Option<u64>, memory: u64, more: Value) -> Status {
        let gpus: Vec<_> = card.iter().map(|card| json!({ "name": "Radeon", "vendor": "", "memoryBytes": card * GB })).collect();
        let mut local = json!({
            "platformSupported": true, "enabled": true, "runtime": { "installed": true, "version": "b12977", "downloadBytes": 37_000_000, "backend": "Vulkan" },
            "hardware": { "gpus": gpus, "memory": { "totalBytes": memory * GB, "availableBytes": null }, "checking": false, "checkedAt": 1, "error": null },
            "models": [model("small", 1), model("middle", 6), model("large", 23)], "installations": [], "idleTtlSeconds": 3600,
        });
        local.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        Status::read(&json!({ "localProvider": local })).unwrap()
    }

    pub fn model(id: &str, needs: u64) -> Value {
        json!({ "id": id, "name": id, "sizeBytes": needs * GB, "estimatedVramBytes": needs * GB, "description": null, "installed": false })
    }

    fn ids(models: Vec<&Model>) -> Vec<&str> {
        models.into_iter().map(|model| model.id.as_str()).collect()
    }

    #[test]
    fn a_list_that_the_core_has_not_read_is_none() {
        assert_eq!(Status::read(&json!({ "localProvider": { "enabled": false, "installed": false } })), None);
        assert_eq!(Status::read(&json!({})), None);
    }

    #[test]
    fn what_is_not_known_here_does_not_empty_the_page() {
        let jobs = json!({ "installations": [
            { "phase": "model", "modelId": "small", "state": "thinking" }, { "phase": "polish", "state": "running" }, "?"] });
        let status = status(Some(8), 16, jobs);
        assert_eq!((status.models.len(), status.installations.len()), (3, 2));
        assert_eq!(status.stands(&status.models[0], &[], false), Stands::Offered);
        let written = json!({ "hardware": { "gpus": null, "memory": { "totalBytes": 16750372454.4 } }, "idleTtlSeconds": -1, "runtime": { "version": null } });
        let read = self::status(None, 16, written);
        assert_eq!((read.hardware.memory.unwrap().total_bytes, read.idle_ttl_seconds, read.runtime.version.as_str()), (Some(16_750_372_454), 0, ""));
        let odd: Model = serde_json::from_value(json!({ "id": "x", "fit": "npu", "compatible": true })).unwrap();
        assert_eq!((odd.fit, status.fit(&odd)), (None, Fit::Gpu));
    }

    #[test]
    fn how_a_model_runs_is_said_by_the_core_and_judged_by_its_rule_only_for_one_that_it_does_not_have() {
        let fits = |card, memory| {
            let status = status(card, memory, json!({}));
            status.models.iter().map(|model| status.fit(model)).collect::<Vec<_>>()
        };
        assert_eq!(fits(None, 8), [Fit::Cpu, Fit::Cpu, Fit::TooLarge], "6 of 8 GB are for the model");
        assert_eq!(fits(None, 7), [Fit::Cpu, Fit::TooLarge, Fit::TooLarge]);
        assert_eq!(fits(Some(6), 32), [Fit::Gpu, Fit::Gpu, Fit::Split]);
        assert_eq!(fits(Some(23), 8), [Fit::Gpu; 3]);
        assert_eq!(fits(Some(16), 16), [Fit::Gpu, Fit::Gpu, Fit::TooLarge], "the two are not added");
        let with = |backend: &str, card, memory| {
            let status = status(card, memory, json!({ "runtime": { "installed": true, "backend": backend } }));
            status.models.iter().map(|model| status.fit(model)).collect::<Vec<_>>()
        };
        assert_eq!(with("CUDA 12.4", Some(16), 9), [Fit::Gpu, Fit::Gpu, Fit::Split], "such a card has its own memory, so the two are added");
        assert_eq!(with("CUDA 12.4", Some(16), 8), [Fit::Gpu, Fit::Gpu, Fit::TooLarge]);
        assert_eq!(with("CUDA 12.4", None, 64), [Fit::TooLarge; 3], "this runtime does nothing without a card");
        assert_eq!(with("Metal", Some(16), 64), [Fit::Gpu, Fit::Gpu, Fit::TooLarge], "the card's memory is the computer's");
        let nvidia = status(Some(16), 8, json!({ "runtime": { "installed": true, "backend": "CUDA 12.4" } }));
        let told: Model = serde_json::from_value(json!({ "id": "x", "fit": "split", "compatible": true, "estimatedVramBytes": 1 })).unwrap();
        assert_eq!(nvidia.fit(&told), Fit::Split);
    }

    #[test]
    fn nobody_says_that_there_is_no_card_before_the_runtime_has_looked() {
        let before = status(None, 16, json!({ "runtime": { "installed": false, "backend": "Vulkan" } }));
        assert_eq!((before.cards(), before.runs(&before.models[0])), (Cards::NotYet, None));
        assert_eq!(before.runs(&before.models[2]), Some(Fit::TooLarge));
        let after = status(None, 16, json!({}));
        assert_eq!((after.cards(), after.runs(&after.models[0])), (Cards::None, Some(Fit::Cpu)));
        let hardware =
            |checked: Value, error: Value| status(None, 16, json!({ "hardware": { "gpus": [], "checking": true, "checkedAt": checked, "error": error } }));
        let first = hardware(Value::Null, Value::Null);
        assert_eq!((first.cards(), first.runs(&first.models[2])), (Cards::Checking, None), "it may be for the card");
        assert_eq!(hardware(json!(1), Value::Null).cards(), Cards::None, "a second look does not take away what is shown");
        assert_eq!(hardware(json!(1), json!("no driver")).cards(), Cards::Unread("no driver"));
    }

    #[test]
    fn the_recommended_one_comes_first_and_what_is_too_large_last() {
        let mut models = [model("large", 40), model("small", 1), model("hf-1", 2), model("middle", 6), model("there", 1)];
        models[3]["recommended"] = json!(true);
        models[4]["installed"] = json!(true);
        let mut status = status(Some(8), 16, json!({ "models": models }));
        assert_eq!(ids(status.proposed(None)), ["middle", "small", "hf-1", "large"]);
        assert_eq!(ids(status.proposed(Some("hf-1"))), ["middle", "small", "large"], "what the search shows is not here as well");
        assert_eq!(status.leads(&[]), None, "one is installed");
        status.models[4].installed = false;
        assert_eq!(status.leads(&[]), Some("middle"));
        assert_eq!(status.leads(&["small".into()]), None);
    }

    #[test]
    fn a_download_stands_at_its_model_and_that_of_the_runtime_at_the_first_that_waits_for_it() {
        let job = |phase: &str, model: Value, state: &str| json!({ "jobId": "j", "phase": phase, "modelId": model, "state": state, "percent": null });
        let jobs = [job("runtime", Value::Null, "running"), job("model", json!("large"), "paused"), job("verify", json!("small"), "running")];
        let status = status(Some(8), 64, json!({ "installations": jobs }));
        let [small, middle, large] = [0, 1, 2].map(|at| &status.models[at]);
        assert_eq!(status.stands(small, &[], false), Stands::Offered, "a check by an agent is no download");
        assert_eq!(status.stands(large, &[], false), Stands::Paused(&status.installations[1]));
        assert_eq!(status.stands(large, &[], true), Stands::Waits, "the person has pressed Continue");
        let wishes = ["middle".to_owned(), "small".to_owned()];
        assert_eq!(status.stands(middle, &wishes, false), Stands::Comes(&status.installations[0]));
        assert_eq!(status.stands(small, &wishes, false), Stands::Waits);
        assert_eq!(status.runtime_stands(), Some(Stands::Comes(&status.installations[0])));
    }

    #[test]
    fn a_measurement_stands_at_its_installed_model() {
        let stands = |state: &str| {
            let done = json!({ "jobId": "d", "phase": "model", "modelId": "small", "state": "complete" });
            let job = json!({ "jobId": "j", "phase": "tune", "modelId": "small", "state": state, "stage": "tuning", "percent": 40 });
            status(Some(8), 64, json!({ "installations": [done, job] }))
        };
        let running = stands("running");
        assert_eq!(running.tune_stands(&running.models[0]), Some(Stands::Comes(&running.installations[1])));
        assert_eq!(running.tune_stands(&running.models[1]), None, "of another model");
        assert_eq!(running.stands(&running.models[0], &[], false), Stands::Offered, "it is no download");
        let failed = stands("failed");
        assert_eq!(failed.tune_stands(&failed.models[0]), Some(Stands::Failed(&failed.installations[1])));
        for over in ["paused", "complete"] {
            let over = stands(over);
            assert_eq!(over.tune_stands(&over.models[0]), None, "the core calls one paused that was stopped, and keeps nothing of it");
        }
    }

    #[test]
    fn what_is_thrown_away_is_named_by_its_own_phase() {
        let discards = |job: Value| serde_json::from_value::<Job>(job).unwrap().discards();
        let of = |phase: &str| json!({ "phase": phase, "modelId": "small" });
        assert_eq!(discards(of("tune")), of("tune"), "the files of the runtime stay");
        assert_eq!(discards(of("model")), of("model"));
        assert_eq!(discards(json!({ "phase": "runtime", "modelId": null })), json!({ "phase": "runtime" }));
    }

    #[test]
    fn a_model_is_measured_where_it_runs() {
        let status = status(Some(8), 16, json!({}));
        assert_eq!([0, 1, 2].map(|at| status.can_tune(&status.models[at])), [true, true, false], "the last one is too large");
        let none = self::status(Some(8), 16, json!({ "runtime": { "installed": false, "backend": "Vulkan" } }));
        assert!(!none.can_tune(&none.models[0]));
    }

    #[test]
    fn a_speed_keeps_its_fraction_and_one_that_does_not_read_leaves_the_model() {
        let read = |tuning: Value| {
            let mut small = model("small", 1);
            small["tuning"] = tuning;
            status(Some(8), 16, json!({ "models": [small] })).models[0].tuning
        };
        let before = json!({ "readPerSecond": 98.2, "writePerSecond": 7.1 });
        let whole = json!({ "at": "2027-01-01T09:00:00.000Z", "applies": true, "readPerSecond": 174.6, "writePerSecond": 8.46, "before": before });
        assert_eq!(read(whole), Some(Tuning { applies: true, read_per_second: 174.6, write_per_second: 8.46 }));
        assert_eq!([read(Value::Null), read(json!("fast")), read(json!({ "applies": true }))], [None; 3]);
    }

    #[test]
    fn how_far_a_download_is() {
        let far = |job: Value| {
            let status = status(None, 16, json!({ "installations": [job] }));
            (status.installations[0].percent().map(f64::round), status.installations[0].bytes())
        };
        assert_eq!(far(json!({ "phase": "model", "percent": 42, "receivedBytes": 42, "totalBytes": 100 })), (Some(42.), Some((42, 100))));
        assert_eq!(far(json!({ "phase": "model", "percent": null, "receivedBytes": 1, "totalBytes": 4 })), (Some(25.), Some((1, 4))));
        assert_eq!(far(json!({ "phase": "model", "percent": null })), (None, None));
    }

    #[test]
    fn a_model_is_new_once_it_was_seen_to_come() {
        let before = status(None, 16, json!({}));
        let mut after = before.clone();
        assert!(after.new_since(&before).is_empty());
        after.models[1].installed = true;
        assert_eq!(after.new_since(&before), ["middle"]);
        assert!(after.new_since(&after.clone()).is_empty());
    }
}
