//! What a person set in the workbench and finds again the next time, in the desktop's preferences (`desktop.json`, key `workbench`). A part
//! that has a switch adds a field here; each is written only when it is not what it is by itself.

use gpui_kit::App;
use serde::{Deserialize, Serialize};

use crate::prefs::Prefs;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BenchPrefs {
    /// How wide the side panel is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side_width: Option<f32>,
    /// The share of the work pane in the room that it has with the conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane_share: Option<f32>,
    /// The tree shows hidden and ignored files.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden_files: bool,
    /// A long line of a file goes on in the next one.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub soft_wrap: bool,
    /// A diff stands in one column, also where there is room for two.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub diff_in_one: bool,
    /// Messages for a commit that was not made yet, by the folder.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub commit_messages: std::collections::BTreeMap<String, String>,
    /// The way that a pull request was merged last, by the repository with its host.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub merge_ways: std::collections::BTreeMap<String, super::pulls::Way>,
    /// Whether the last task of a project had a folder of its own, by the project's folder.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub task_folders: std::collections::BTreeMap<String, bool>,
    /// Keys this version does not know, kept across saves.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

impl BenchPrefs {
    pub fn is_plain(&self) -> bool {
        *self == BenchPrefs::default()
    }

    pub fn get(cx: &App) -> &BenchPrefs {
        &Prefs::get(cx).workbench
    }

    pub fn update(cx: &mut App, change: impl FnOnce(&mut BenchPrefs)) {
        Prefs::update(cx, |prefs| change(&mut prefs.workbench));
    }
}

#[cfg(test)]
mod tests {
    use crate::import_gate::DesktopPrefs;

    #[test]
    fn only_what_was_set_is_written_and_a_newer_key_stays() {
        let plain = serde_json::to_value(DesktopPrefs::default()).unwrap();
        assert_eq!(plain.get("workbench"), None, "{plain}");
        let stored = serde_json::json!({ "appearance": "dark", "workbench": { "sideWidth": 300.0, "later": 1 } });
        let prefs: DesktopPrefs = serde_json::from_value(stored.clone()).unwrap();
        assert_eq!((prefs.workbench.side_width, prefs.workbench.pane_share), (Some(300.), None));
        assert_eq!(serde_json::to_value(&prefs).unwrap()["workbench"], stored["workbench"]);
    }
}
