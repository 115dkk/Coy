use super::words;
use serde_json::{Value, json};
/// A text of Coy's: its group and id in the core, what a person calls it, and what it governs. The name that the core has for it is a
/// heading for the model.
pub type Known = (&'static str, &'static str, &'static str);

pub const LEAD: &str = "role/lead";
pub const AGENT: &str = "role/agent";

/// In the order of the page: what a person is most likely to look for comes first.
pub const KNOWN: [Known; 23] = [
    (LEAD, words::TALKING_WITH_YOU, words::WHEN_THE_MODEL_WRITES_TO_YOU_DURING),
    ("shared/30-destructive", words::WHAT_CANNOT_BE_UNDONE, words::WHAT_IS_DONE_ONLY_WHEN_YOU_ASK),
    ("shared/10-tool-workflow", words::FINISHING_AND_REPORTING, words::WHEN_A_TASK_IS_DONE_HOW_PROBLEMS),
    ("shared/15-exploration", words::READING_THE_PROJECT, words::HOW_THE_MODEL_FINDS_ITS_WAY_IN),
    ("shared/20-implementation", words::WRITING_CODE, words::HOW_LARGE_A_CHANGE_MAY_BE_AND),
    ("shared/25-editing", words::EDITING_FILES, words::HOW_TEXT_IN_A_FILE_IS_REPLACED),
    ("shared/40-verification", words::CHECKING_THE_RESULT, words::WHAT_IS_CHECKED_BEFORE_WORK_IS_CALLED),
    ("shared/45-delivery", words::HANDING_OVER_FILES, words::WHICH_FILES_ARE_MADE_FOR_YOU_AND),
    ("shared/05-tool-calls", words::CALLING_SEVERAL_TOOLS, words::WHICH_TOOLS_ARE_CALLED_TOGETHER_AND_WHICH),
    ("shared/35-execution", words::SERVICES_AND_WINDOWS, words::WHICH_TOOL_IS_USED_FOR_A_SERVICE),
    (AGENT, words::SUB_AGENTS, words::WHAT_EVERY_SUB_AGENT_IS_TOLD_ABOUT),
    ("shared/60-agents", words::HANDING_OUT_WORK, words::HOW_WORK_IS_DESCRIBED_FOR_A_SUB),
    ("shared/52-plan", words::LIST_OF_STEPS, words::WHEN_THE_MODEL_KEEPS_A_LIST_OF),
    ("shared/50-skills", words::SKILLS, words::WHEN_A_SKILL_IS_LOADED_AND_HOW),
    ("shared/54-research", words::WEB_SEARCH, words::WHEN_THE_MODEL_LOOKS_SOMETHING_UP_BEFORE),
    ("shared/58-explore-scope", words::WHAT_EXPLORE_IS_FOR, words::WHICH_SEARCHES_GO_TO_THE_AGENT_EXPLORE),
    ("shared/56-explore-calls", words::CALLING_EXPLORE, words::EXPLORE_IS_CALLED_ALONE_WITH_ALL_QUESTIONS),
    ("shared/66-worktrees", words::WORKTREES, words::WHEN_WORK_ON_ANOTHER_BRANCH_GETS_A),
    ("shared/72-memory", words::MEMORY, words::WHAT_IS_REMEMBERED_FOR_LATER_CONVERSATIONS_AND),
    ("shared/70-recall", words::EARLIER_CONVERSATIONS, words::WHEN_THE_MODEL_LOOKS_INTO_EARLIER_CONVERSATIONS),
    ("shared/68-showing-visuals", words::SHOWING_PICTURES, words::WHO_SHOWS_A_FINISHED_PICTURE_OR_DIAGRAM),
    ("shared/62-edit-authoring", words::WRITING_FILES_WITH_EDIT, words::THE_TOOL_BY_WHICH_MOST_MODELS_WRITE),
    ("shared/64-patch-authoring", words::WRITING_FILES_WITH_APPLY_PATCH, words::THE_TOOL_BY_WHICH_GPT_MODELS_WRITE),
];

/// A text of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    /// Its group and id, as the core also names it among those that are switched off.
    pub key: String,
    /// The title of one of the person's own; the core's heading for one of Coy's.
    pub title: String,
    pub body: String,
    pub usual: Option<String>,
    pub revision: Value,
    /// The person wrote it.
    pub own: bool,
    /// It does not say what Coy's says.
    pub changed: bool,
    /// There is a file of the person's for one of Coy's.
    pub copied: bool,
    /// The person's file cannot be used, and Coy's text holds.
    pub broken: bool,
    /// A conversation gets it only while it has one of these tools.
    pub tools: bool,
}

impl Text {
    /// `None` for one that is written for bots.
    pub fn read(state: &Value) -> Option<Text> {
        if state["for"].as_array().is_some_and(|sessions| !sessions.is_empty()) {
            return None;
        }
        Some(Text {
            key: format!("{}/{}", state["group"].as_str()?, state["id"].as_str()?),
            title: state["label"].as_str().unwrap_or_default().to_owned(),
            usual: state["defaultBody"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
            body: state["body"].as_str().unwrap_or_default().to_owned(),
            revision: state["revision"].clone(),
            own: state["custom"] == true,
            changed: state["modified"] == true,
            copied: state["userOverride"] == true,
            broken: state["problem"].is_string(),
            tools: state["tools"].is_array(),
        })
    }

    pub fn known(&self) -> Option<&'static Known> {
        KNOWN.iter().find(|(key, ..)| *key == self.key)
    }

    pub fn group_and_id(&self) -> (&str, &str) {
        self.key.split_once('/').unwrap_or_default()
    }

    /// The call that saves `title` and `body` in its place. Without the revision the last to write would win.
    pub fn saving(&self, title: &str, body: &str) -> (&'static str, Value) {
        let (group, id) = self.group_and_id();
        if self.own {
            return ("instructions/saveSystemRule", json!({ "input": { "id": id, "label": title, "body": body, "expectedRevision": self.revision } }));
        }
        ("instructions/saveInstructionFile", json!({ "input": { "group": group, "id": id, "body": body, "expectedRevision": self.revision } }))
    }

    /// The call by which one of Coy's says again what Coy ships, and one of the person's own is gone.
    pub fn removing(&self) -> (&'static str, Value) {
        let (group, id) = self.group_and_id();
        if self.own {
            return ("instructions/deleteSystemRule", json!({ "id": id, "expectedRevision": self.revision }));
        }
        ("instructions/resetInstructionFile", json!({ "group": group, "id": id, "expectedRevision": self.revision }))
    }
}

/// The first line that says something, without the marks of a heading or a list.
pub fn first_line(text: &str) -> &str {
    text.lines().map(|line| line.trim_start_matches(['#', ' ', '-'])).find(|line| !line.trim().is_empty()).unwrap_or_default()
}

/// What the page shows of the core.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Held {
    /// The person's own first, then Coy's in the order of [`KNOWN`]. One that Coy ships and this page does not know comes last.
    pub texts: Vec<Text>,
    /// The keys of those that are switched off.
    pub off: Vec<String>,
    /// The line by which the model knows that it is Coy.
    pub introduction: String,
    /// Which of [`FILE_KINDS`] go along with them.
    pub files: [bool; 2],
}

impl Held {
    /// From the answers for the shared texts, the roles, the introduction and the switches.
    pub fn read(shared: &Value, roles: &Value, introduction: &Value, switches: &Value) -> Held {
        let mut texts: Vec<Text> = [shared, roles].into_iter().filter_map(Value::as_array).flatten().filter_map(Text::read).collect();
        let place = |text: &Text| if text.own { 0 } else { 1 + KNOWN.iter().position(|(key, ..)| *key == text.key).unwrap_or(KNOWN.len()) };
        texts.sort_by_key(place);
        Held { texts, off: off(switches), introduction: introduction["body"].as_str().unwrap_or_default().trim().to_owned(), files: [false; 2] }
    }

    pub fn text(&self, key: &str) -> Option<&Text> {
        self.texts.iter().find(|text| text.key == key)
    }

    pub fn is_on(&self, key: &str) -> bool {
        !self.off.iter().any(|off| off == key)
    }
}

/// The files that people write for agents: the core's word for each kind, their name, and where they are looked for.
pub const FILE_KINDS: [(&str, &str, &str); 2] =
    [("agents", "AGENTS.md", words::IN_THE_PROJECT_S_FOLDERS_AND_IN_CODEX), ("claude", "CLAUDE.md", words::IN_THE_PROJECT_S_FOLDERS_AND_IN_CLAUDE)];

/// Which of them go along with the instructions, from `config/getToolModuleSettings` or the answer to a change.
pub fn files_read(settings: &Value) -> [bool; 2] {
    let mode = settings["instructionFiles"].as_str().unwrap_or_default();
    FILE_KINDS.map(|(kind, ..)| mode == kind || mode == "all")
}

/// The call that sets them.
pub fn reading(files: [bool; 2]) -> (&'static str, Value) {
    let mode = match files {
        [true, true] => "all",
        [true, false] => "agents",
        [false, true] => "claude",
        [false, false] => "off",
    };
    ("instructions/setInstructionFiles", json!({ "mode": mode }))
}

/// The keys that the core's `harness.json` has as switched off.
pub fn off(switches: &Value) -> Vec<String> {
    switches["disabledBlocks"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Those keys once `key` is switched. The core keeps the switches of other pages in the same list, and takes it as a whole.
pub fn switched(mut off: Vec<String>, key: &str, on: bool) -> Vec<String> {
    off.retain(|held| held != key);
    if !on {
        off.push(key.to_owned());
    }
    off
}
