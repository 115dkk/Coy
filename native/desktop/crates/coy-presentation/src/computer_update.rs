//! What the Coy on a computer tells a phone of its versions (ADR 0058).

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputerUpdate {
    pub running: String,
    pub stand: Stand,
    pub version: Option<String>,
    pub percent: Option<u8>,
    /// It restarts by itself once the download is there and nothing is in the way.
    pub restarts: bool,
    pub waits_for: Option<WaitsFor>,
    /// What a restart now would stop.
    pub tasks: u32,
    pub commands: u32,
    /// When GitHub last answered, in milliseconds since the Unix epoch.
    pub checked_at: Option<i64>,
    pub trouble: Option<Trouble>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stand {
    Newest,
    Unchecked,
    Off,
    Looking,
    Offered,
    Downloading,
    Installing,
    Ready,
    NeedsRights,
    ByHand,
    Unproven,
    NoRelease,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WaitsFor {
    Core,
    Tasks,
    Answer,
    Commands,
    Keys,
    Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trouble {
    Offline,
    NoRoom,
    Refused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Act {
    Check,
    Update,
    Restart,
    RestartNow,
    Stop,
}

impl<'de> Deserialize<'de> for ComputerUpdate {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        // A field from a newer computer that does not fit must not hide the ones that do.
        let state = serde_json::Map::deserialize(from)?;
        let part = |key: &str| state.get(key).unwrap_or(&Value::Null);
        Ok(Self {
            running: part("running").as_str().unwrap_or_default().to_owned(),
            stand: Stand::deserialize(part("stand")).unwrap_or_default(),
            version: part("version").as_str().map(str::to_owned),
            percent: u8::deserialize(part("percent")).ok().filter(|p| *p <= 100),
            restarts: part("restarts").as_bool().unwrap_or_default(),
            waits_for: WaitsFor::deserialize(part("waitsFor")).ok(),
            tasks: u32::deserialize(part("tasks")).unwrap_or_default(),
            commands: u32::deserialize(part("commands")).unwrap_or_default(),
            checked_at: part("checkedAt").as_i64(),
            trouble: Trouble::deserialize(part("trouble")).ok(),
        })
    }
}

impl ComputerUpdate {
    pub fn acts(&self) -> Vec<Act> {
        if self.restarts {
            return match self.waits_for {
                Some(WaitsFor::Tasks | WaitsFor::Answer | WaitsFor::Commands) => vec![Act::Stop, Act::RestartNow],
                _ => vec![Act::Stop],
            };
        }
        match self.stand {
            Stand::Offered => vec![Act::Update, Act::Check],
            Stand::Ready => vec![Act::Restart],
            Stand::Downloading | Stand::Installing => vec![Act::Stop],
            Stand::Newest | Stand::Unchecked => vec![Act::Check],
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_unknown_word_does_not_hide_the_rest() {
        let state: ComputerUpdate = serde_json::from_value(json!({
            "running":"2.3.4", "stand":"paused", "waitsFor":"power", "trouble":"disk", "version":3,
            "tasks":-1, "commands":2, "percent":101, "checkedAt":15, "restarts":"no"
        }))
        .unwrap();
        assert_eq!(state.stand, Stand::Unknown);
        assert!(state.acts().is_empty());
        assert_eq!((state.trouble, state.waits_for, state.version, state.percent), (None, None, None, None));
        assert_eq!((state.running.as_str(), state.tasks, state.commands, state.checked_at), ("2.3.4", 0, 2, Some(15)));
    }

    #[test]
    fn what_the_phone_can_ask_for() {
        use Act::*;
        use Stand::*;
        let mut state: ComputerUpdate = serde_json::from_value(json!({})).unwrap();
        for (stand, acts) in [
            (Newest, vec![Check]),
            (Unchecked, vec![Check]),
            (Offered, vec![Update, Check]),
            (Ready, vec![Restart]),
            (Downloading, vec![Stop]),
            (Installing, vec![Stop]),
            (Off, vec![]),
            (Looking, vec![]),
            (NeedsRights, vec![]),
            (ByHand, vec![]),
            (Unproven, vec![]),
            (NoRelease, vec![]),
            (Unknown, vec![]),
        ] {
            state.stand = stand;
            assert_eq!(state.acts(), acts);
        }
        state.stand = Ready;
        state.restarts = true;
        assert_eq!(state.acts(), [Stop]);
        for wait in [WaitsFor::Tasks, WaitsFor::Answer, WaitsFor::Commands] {
            state.waits_for = Some(wait);
            assert_eq!(state.acts(), [Stop, RestartNow]);
        }
        for wait in [WaitsFor::Files, WaitsFor::Core, WaitsFor::Keys] {
            state.waits_for = Some(wait);
            assert_eq!(state.acts(), [Stop]);
        }
        let wire = serde_json::to_value(&state).unwrap();
        assert_eq!(wire["waitsFor"], "keys");
        assert_eq!(serde_json::from_value::<ComputerUpdate>(wire).unwrap(), state);
    }
}
