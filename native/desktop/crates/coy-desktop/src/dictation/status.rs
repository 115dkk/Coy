//! What the core says of dictation on this computer (`voice/getVoiceStatus`): the two models, what is here of them, and how far a download is.
//! What can be done then is decided here, for the button at the message field and for Settings.

use serde::Deserialize;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Status {
    /// The core takes recordings.
    pub enabled: bool,
    /// The chosen model is here, and everything that it runs with.
    pub installed: bool,
    pub busy: bool,
    pub can_cancel: bool,
    pub progress: Option<Progress>,
    /// Why the last installation has failed, in the core's words.
    pub error: Option<String>,
    pub disk_bytes: u64,
    pub model_id: String,
    pub recommended_model_id: String,
    /// It does not know this computer yet, and may recommend the other one in a moment.
    pub checking_hardware: bool,
    pub models: Vec<Model>,
    pub components: Components,
    pub vocabulary: Vocabulary,
}

/// How far the part is that comes now. `total` is 0 where nobody has said how large it is.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub downloaded: u64,
    pub total: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Model {
    pub model_id: String,
    /// The name of its file, with how it was made smaller.
    pub id: String,
    pub bytes: u64,
    pub installed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Components {
    pub whisper: bool,
    pub ffmpeg: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Vocabulary {
    pub terms: Vec<String>,
    /// Those for which there was no room.
    pub dropped: Vec<String>,
}

/// How it stands with a model that somebody has chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// It comes, and this part of its download is done, from 0 to 1. `None` where nobody knows.
    Comes {
        part: Option<f32>,
        can_stop: bool,
    },
    /// It did not come, and why.
    Failed(&'static str),
    /// It is not here.
    Missing,
    /// It is here, and another one is used.
    Unused,
    Ready,
}

pub const NO_ROOM: &str = "There is not enough space on the disk.";
pub const OFFLINE: &str = "Check the internet connection, then try again.";
pub const IN_USE: &str = "Dictation is in use. Try again in a moment.";
pub const NOT_INSTALLED: &str = "Voice transcription installation did not complete.";

/// What the core's words for a change that failed mean. `None` when the person has stopped it.
pub fn why(raw: &str) -> Option<&'static str> {
    let raw = raw.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|words| raw.contains(words));
    // A server that answers is there, whatever it says.
    let answered = raw.split("http ").skip(1).any(|rest| rest.starts_with(|first: char| first.is_ascii_digit()));
    Some(match () {
        () if says(&["cancelled", "canceled"]) => return None,
        () if says(&["no space", "os error 28", "os error 112", "enospc", "disk full", "disk is full"]) => NO_ROOM,
        () if says(&["in use", "is busy"]) => IN_USE,
        () if !answered && says(&["fetch", "sending request", "connect", "network", "offline", "timed out", "timeout", "dns", "stalled"]) => OFFLINE,
        () => NOT_INSTALLED,
    })
}

impl Model {
    /// `large-v3-turbo-q8_0` is `Whisper large-v3-turbo`.
    pub fn name(&self) -> String {
        let smaller = |end: &str| end.starts_with('q') && end[1..].starts_with(|first: char| first.is_ascii_digit());
        let name = self.id.rsplit_once('-').filter(|(_, end)| smaller(end)).map_or(self.id.as_str(), |(name, _)| name);
        format!("Whisper {name}")
    }
}

impl Progress {
    fn part(&self) -> Option<f32> {
        (self.total > 0).then(|| (self.downloaded as f64 / self.total as f64).clamp(0., 1.) as f32)
    }
}

impl Status {
    /// The model that the choice stands on: what the person has picked, or what is chosen already. Where there is none yet, the one that the core
    /// recommends.
    pub fn stands_on<'a>(&'a self, picked: Option<&'a str>) -> &'a str {
        let is_new = !self.busy && self.models.iter().all(|model| !model.installed);
        picked.unwrap_or(if is_new { &self.recommended_model_id } else { &self.model_id })
    }

    /// How it stands with `model`. `asked`: its download was asked for, and the core has not said so yet.
    pub fn way(&self, model: &str, asked: bool) -> Way {
        let is_chosen = self.model_id == model;
        if asked || (self.busy && is_chosen && !self.installed) {
            let can_stop = self.busy && self.can_cancel;
            return Way::Comes { part: self.progress.as_ref().filter(|_| self.busy).and_then(Progress::part), can_stop };
        }
        let is_here = self.models.iter().any(|known| known.model_id == model && known.installed) && self.components.whisper && self.components.ffmpeg;
        match self.error.as_deref().filter(|_| is_chosen && !self.installed).and_then(why) {
            Some(why) => Way::Failed(why),
            None if is_chosen && self.installed => Way::Ready,
            None if is_here => Way::Unused,
            None => Way::Missing,
        }
    }

    /// The core will say something else soon.
    pub fn goes_on(&self) -> bool {
        self.busy || self.checking_hardware
    }
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::{Value, json};

    use super::{IN_USE, NO_ROOM, NOT_INSTALLED, OFFLINE, Status, Way, why};

    /// The core's own answer on a new computer, with `changes`.
    pub fn status(changes: Value) -> Status {
        let mut status = json!({
            "enabled": false, "installed": false, "busy": false, "canCancel": false, "progress": null, "error": null, "diskBytes": 0,
            "modelId": "standard", "recommendedModelId": "light", "checkingHardware": false,
            "models": [
                { "modelId": "standard", "id": "large-v3-turbo-q8_0", "bytes": 874_188_075, "installed": false },
                { "modelId": "light", "id": "small-q5_1", "bytes": 190_085_487, "installed": false },
            ],
            "components": { "whisper": false, "model": false, "ffmpeg": false },
            "info": { "engine": "whisper.cpp", "runtimeVersion": "" },
            "vocabulary": { "terms": [], "used": [], "dropped": [] },
        });
        for (key, value) in changes.as_object().unwrap() {
            status[key] = value.clone();
        }
        serde_json::from_value(status).unwrap()
    }

    /// With the light model here and in use.
    pub fn ready() -> Value {
        json!({
            "enabled": true, "installed": true, "diskBytes": 240_000_000, "modelId": "light",
            "models": [
                { "modelId": "standard", "id": "large-v3-turbo-q8_0", "bytes": 874_188_075, "installed": false },
                { "modelId": "light", "id": "small-q5_1", "bytes": 190_085_487, "installed": true },
            ],
            "components": { "whisper": true, "model": true, "ffmpeg": true },
        })
    }

    #[test]
    fn on_a_new_computer_the_choice_stands_on_what_is_recommended() {
        let new = status(json!({}));
        assert_eq!((new.stands_on(None), new.stands_on(Some("standard"))), ("light", "standard"));
        assert_eq!(new.way("light", false), Way::Missing);
        assert_eq!(new.models.iter().map(super::Model::name).collect::<Vec<_>>(), ["Whisper large-v3-turbo", "Whisper small"]);
        let ready = status(ready());
        assert_eq!((ready.stands_on(None), ready.way("light", false), ready.way("standard", false)), ("light", Way::Ready, Way::Missing));
    }

    #[test]
    fn a_download_says_how_far_it_is() {
        let coming = |progress: Value| status(json!({ "modelId": "light", "busy": true, "canCancel": true, "progress": progress }));
        let way = |progress: Value| coming(progress).way("light", false);
        assert_eq!(way(json!({ "part": "model", "downloaded": 50, "total": 200 })), Way::Comes { part: Some(0.25), can_stop: true });
        assert_eq!(way(json!({ "part": "runtime", "downloaded": 50, "total": 0 })), Way::Comes { part: None, can_stop: true });
        assert_eq!(way(Value::Null), Way::Comes { part: None, can_stop: true });
        assert_eq!(coming(Value::Null).stands_on(None), "light", "nothing is here yet, and this one comes");
        assert_eq!(status(json!({})).way("light", true), Way::Comes { part: None, can_stop: false }, "it was asked for this moment");
    }

    #[test]
    fn one_that_did_not_come_says_why_and_a_stop_is_no_failure() {
        let failed = |error: &str| status(json!({ "modelId": "light", "error": error })).way("light", false);
        assert_eq!(failed("Voice setup failed: fetch failed"), Way::Failed(OFFLINE));
        assert_eq!(failed("Voice setup failed: cancelled"), Way::Missing);
        assert_eq!(status(json!({ "modelId": "light", "error": "x" })).way("standard", false), Way::Missing, "that was the other one");
        assert_eq!(why("model HTTP 503 — https://host/connect"), Some(NOT_INSTALLED));
        assert_eq!(why("write failed: No space left on device (os error 28)"), Some(NO_ROOM));
        assert_eq!([why("Voice is in use"), why("Voice setup is busy")], [Some(IN_USE); 2]);
        assert_eq!(why("[voice-runtime] sha256 mismatch for a: expected b, got c"), Some(NOT_INSTALLED));
    }

    #[test]
    fn a_model_that_is_here_and_not_in_use_needs_no_download() {
        let mut both = ready();
        both["models"][0]["installed"] = json!(true);
        assert_eq!(status(both.clone()).way("standard", false), Way::Unused);
        both["components"]["ffmpeg"] = json!(false);
        assert_eq!(status(both).way("standard", false), Way::Missing, "without the rest it does not run");
    }
}
