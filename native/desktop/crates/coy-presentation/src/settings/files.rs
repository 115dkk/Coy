use super::layers::Layer;
use super::words;
use serde_json::{Value, json};
/// A text of Coy's: its group and id in the core, what a person calls it, and what it governs. The name that the core has for it is a
/// heading for the model.
pub type Known = (&'static str, &'static str, &'static str);

pub const LEAD: &str = "role/lead";
pub const AGENT: &str = "role/agent";
/// The output style, one text with several kinds of default.
pub const STYLE: &str = "outputStyle/chosen";

/// In the order of the page: what a person is most likely to look for comes first.
pub const KNOWN: [Known; 24] = [
    (STYLE, words::OUTPUT_STYLE, words::OUTPUT_STYLE_ABOUT),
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

/// A default of the output style, or one of the person's.
#[derive(Clone, Debug, PartialEq)]
pub struct Kind {
    pub id: String,
    pub label: String,
    pub description: String,
    pub body: String,
    /// The person wrote it.
    pub own: bool,
}

/// The output style as the core answers it (`instructions/getOutputStyle`).
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    /// What is sent of it.
    pub text: Text,
    /// The id of the kind that holds.
    pub kind: String,
    pub kinds: Vec<Kind>,
}

impl Style {
    pub fn read(state: &Value) -> Option<Style> {
        let word = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_owned();
        let kinds = state["kinds"].as_array()?.iter().filter_map(|kind| {
            let id = kind["id"].as_str()?.to_owned();
            Some(Kind { id, label: word(kind, "label"), description: word(kind, "description"), body: word(kind, "body"), own: kind["own"] == true })
        });
        Some(Style { text: Text::read(state)?, kind: word(state, "kind"), kinds: kinds.collect() })
    }

    pub fn chosen(&self) -> Option<&Kind> {
        self.kinds.iter().find(|kind| kind.id == self.kind)
    }

    /// The call that chooses a kind.
    pub fn choosing(id: &str) -> (&'static str, Value) {
        ("thread/setOutputStyle", json!({ "value": id }))
    }

    /// The call that saves what the person made of it, and chooses that.
    pub fn saving(&self, body: &str) -> (&'static str, Value) {
        ("instructions/saveOutputStyle", json!({ "input": { "body": body, "expectedRevision": self.text.revision } }))
    }
}

/// A base instruction that some models can get or not, whatever holds for the others.
#[derive(Clone, Debug, PartialEq)]
pub struct Base {
    pub key: String,
    /// Of one of Coy's a key of the catalogs, of one of the person's own its name.
    pub title: String,
    /// What one of Coy's governs.
    pub about: Option<&'static str>,
    /// How it stands for every model.
    pub on: bool,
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
    /// `None` from an older core.
    pub style: Option<Style>,
    /// The layers that are for every model, in their order.
    pub general: Vec<Layer>,
}

impl Held {
    /// From the answers for the shared texts, the roles, the introduction and the switches.
    pub fn read(shared: &Value, roles: &Value, introduction: &Value, switches: &Value) -> Held {
        let mut texts: Vec<Text> = [shared, roles].into_iter().filter_map(Value::as_array).flatten().filter_map(Text::read).collect();
        let place = |text: &Text| if text.own { 0 } else { 1 + KNOWN.iter().position(|(key, ..)| *key == text.key).unwrap_or(KNOWN.len()) };
        texts.sort_by_key(place);
        Held { texts, off: off(switches), introduction: introduction["body"].as_str().unwrap_or_default().trim().to_owned(), ..Held::default() }
    }

    pub fn text(&self, key: &str) -> Option<&Text> {
        self.style.iter().map(|style| &style.text).chain(&self.texts).find(|text| text.key == key)
    }

    /// Whether every model gets it. That of a layer stands in its file.
    pub fn is_on(&self, key: &str) -> bool {
        match self.general.iter().find(|layer| layer.key() == key) {
            Some(layer) => layer.enabled,
            None => !self.off.iter().any(|off| off == key),
        }
    }

    /// What can be switched for some models, in the groups of the page: the person's own, the way of working, and what is for single tools.
    pub fn base(&self) -> [Vec<Base>; 3] {
        let base = |text: &Text| {
            let known = text.known();
            let title = known.map_or(text.title.as_str(), |(_, title, _)| title).to_owned();
            Base { key: text.key.clone(), title, about: known.map(|(.., about)| *about), on: self.is_on(&text.key) }
        };
        let general = self.general.iter().filter(|layer| layer.problem.is_none());
        let general = general.map(|layer| Base { key: layer.key(), title: layer.id.clone(), about: None, on: layer.enabled });
        let texts = |belongs: fn(&Text) -> bool| self.texts.iter().filter(move |text| belongs(text)).map(base);
        [
            general.chain(texts(|text| text.own)).collect(),
            self.style.iter().map(|style| base(&style.text)).chain(texts(|text| !text.own && !text.tools)).collect(),
            texts(|text| !text.own && text.tools).collect(),
        ]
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

#[cfg(test)]
mod tests {
    use super::*;

    fn text(group: &str, id: &str, more: Value) -> Value {
        let mut value = json!({ "group": group, "id": id, "label": "Heading", "body": "- Do it.", "revision": "r1" });
        value.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        value
    }

    fn style() -> Style {
        let kinds = json!([{ "id": "simple", "label": "Simple", "description": "Short.", "body": "Be short.", "own": false },
            { "id": "own", "label": "Own text", "body": "Mine.", "own": true }]);
        Style::read(&text("outputStyle", "chosen", json!({ "label": "Output style", "body": "Mine.", "kind": "own", "kinds": kinds }))).unwrap()
    }

    #[test]
    fn the_output_style_is_one_text_with_kinds_to_choose_from() {
        let style = style();
        assert_eq!((style.text.key.as_str(), style.text.known().map(|known| known.1)), (STYLE, Some(words::OUTPUT_STYLE)));
        assert!(style.chosen().unwrap().own);
        assert_eq!(Style::choosing("simple"), ("thread/setOutputStyle", json!({ "value": "simple" })));
        assert_eq!(style.saving("New."), ("instructions/saveOutputStyle", json!({ "input": { "body": "New.", "expectedRevision": "r1" } })));
        assert_eq!(Style::read(&json!({ "group": "outputStyle", "id": "chosen" })), None);
    }

    #[test]
    fn what_can_be_switched_for_some_models_stands_in_the_groups_of_the_page() {
        let shared = json!([
            text("shared", "25-editing", json!({})),
            text("shared", "50-skills", json!({ "tools": ["Skill"] })),
            text("shared", "user-mine", json!({ "custom": true, "label": "Mine" }))
        ]);
        let roles = json!([text("role", "lead", json!({}))]);
        let layer = |more: Value| {
            let mut value = json!({ "id": "everyone", "enabled": false, "body": "Be kind.", "revision": "r" });
            value.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            Layer::read(&value).unwrap()
        };
        let general = vec![layer(json!({})), layer(json!({ "id": "broken", "problem": "encoding" }))];
        let held = Held::read(&shared, &roles, &Value::Null, &json!({ "disabledBlocks": ["shared/50-skills", STYLE] }));
        let held = Held { style: Some(style()), general, ..held };
        let groups = held.base().map(|group| group.into_iter().map(|base| (base.key, base.title, base.about.is_some(), base.on)).collect::<Vec<_>>());
        let line = |key: &str, title: &str, known, on| (key.to_owned(), title.to_owned(), known, on);
        assert_eq!(groups[0], [line("layer/everyone", "everyone", false, false), line("shared/user-mine", "Mine", false, true)]);
        assert_eq!(
            groups[1],
            [
                line(STYLE, words::OUTPUT_STYLE, true, false),
                line(LEAD, words::TALKING_WITH_YOU, true, true),
                line("shared/25-editing", words::EDITING_FILES, true, true)
            ]
        );
        assert_eq!(groups[2], [line("shared/50-skills", words::SKILLS, true, false)]);
        assert!(held.text(STYLE).is_some() && !held.is_on("layer/everyone"));
    }
}
