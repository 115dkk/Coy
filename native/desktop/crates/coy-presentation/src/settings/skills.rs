use super::extensions::{self, text};
use super::words;
use serde_json::Value;
use std::path::PathBuf;
/// What Coy's own skills do, in Mixdog's words (skill-presentation.ts): their files say it in English, for the model.
pub const DESCRIPTIONS: [(&str, &str); 18] = [
    ("browser-use", words::BROWSE_WEBSITES_AND_COMPLETE_TASKS_USING_SIGNED),
    ("computer-use", words::OPERATE_DESKTOP_APPS_WITH_THE_MOUSE_AND),
    ("docx", words::CREATE_EDIT_AND_REVIEW_WORD_DOCUMENTS),
    ("hwp", words::READ_FILL_AND_EDIT_HANGUL_DOCUMENTS),
    ("pdf", words::READ_CREATE_AND_EDIT_PDF_DOCUMENTS),
    ("xlsx", words::CREATE_AND_ANALYZE_SPREADSHEETS_AND_CSV_DATA),
    ("pptx", words::CREATE_EDIT_AND_REVIEW_SLIDE_PRESENTATIONS),
    ("image", words::GENERATE_AND_EDIT_STILL_IMAGES),
    ("video", words::GENERATE_EXTEND_AND_ANIMATE_VIDEOS),
    ("history-recall", words::FIND_INFORMATION_FROM_PREVIOUS_CONVERSATIONS),
    ("memory-management", words::MANAGE_SAVED_USER_PREFERENCES_AND_CONSTRAINTS),
    ("local-provider", words::DOWNLOAD_AND_RUN_AI_MODELS_ON_THIS),
    ("setup", words::CONFIGURE_MODELS_TOOLS_AND_APPLICATION_SETTINGS),
    ("setup-guide", words::GUIDE_FIRST_SETUP_AND_EXPLAIN_COY_CONCEPTS),
    ("skill-creator", words::CREATE_REVIEW_AND_IMPROVE_REUSABLE_SKILLS),
    ("code-tidy", words::FORMAT_LINT_AND_TIDY_CODE_AND_CLEAR_OUT),
    ("test-suite", words::WRITE_RUN_AND_TROUBLESHOOT_THE_TESTS_A),
    ("visualize", words::SHOW_MOCKUPS_DOCUMENTS_AND_OTHER_RESULTS_BESIDE),
];

/// Where a skill comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Own,
    /// The plugin's id.
    Plugin(String),
    Coy,
}

impl Source {
    pub fn read(key: &str) -> Source {
        match key.strip_prefix("plugin:") {
            Some(id) => Source::Plugin(id.to_owned()),
            None if key == "builtin" => Source::Coy,
            None => Source::Own,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    InUse,
    /// `for_feature`: a built-in feature that it needs is off or not installed, and no switch of its own changes that.
    Off {
        for_feature: bool,
    },
    /// The skill of the same name from there is in use instead.
    Hidden(Source),
}

/// A skill as the core lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    pub name: String,
    /// Its source and its name, by which the core knows it among others of the same name.
    pub key: String,
    pub source: Source,
    pub state: State,
    /// It can be switched. One that goes with a built-in feature cannot.
    pub switchable: bool,
    /// The person's own, to be changed and deleted.
    pub editable: bool,
    /// It is in use in place of Coy's skill of that name.
    pub replaces: bool,
    /// The model does not see it; and whether its file says so.
    pub only_asked: bool,
    pub only_asked_by_file: bool,
    pub description: String,
    pub trigger: String,
    pub file: PathBuf,
    /// The tools that are loaded with it, and what is wrong with their list.
    pub tools: Vec<String>,
    pub issues: Vec<String>,
    /// The projects that it is only for.
    pub projects: Vec<String>,
}

impl Skill {
    pub fn read(row: &Value) -> Option<Skill> {
        let name = text(row, "name");
        let own = text(row, "description");
        let source = Source::read(row["sourceKey"].as_str()?);
        Some(Skill {
            key: row["key"].as_str().filter(|_| !name.is_empty())?.to_owned(),
            state: match row["state"].as_str() {
                Some("off") => State::Off { for_feature: row["offBy"] == "feature" },
                Some("hidden") => State::Hidden(Source::read(row["hiddenBy"].as_str().unwrap_or_default())),
                _ => State::InUse,
            },
            switchable: row["switchable"] == true,
            editable: row["editable"] == true,
            replaces: row["replacesBuiltin"] == true,
            only_asked: row["userOnly"] == true,
            only_asked_by_file: row["userOnlyDefault"] == true,
            // The key of a catalog, which stands for it in English too.
            description: DESCRIPTIONS.iter().find(|(skill, _)| source == Source::Coy && *skill == name).map_or(own, |(_, words)| (*words).to_owned()),
            trigger: text(row, "whenToUse"),
            file: text(row, "filePath").into(),
            tools: row["toolDependencies"].as_array().into_iter().flatten().map(|tool| text(tool, "value")).filter(|tool| !tool.is_empty()).collect(),
            issues: row["dependencyIssues"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
            projects: extensions::projects(row),
            source,
            name,
        })
    }

    pub fn list(answer: &Value) -> Vec<Skill> {
        answer["skills"].as_array().into_iter().flatten().filter_map(Skill::read).collect()
    }

    /// A command that a plugin brings. The core lists it among the skills, by the plugin's name and its own.
    pub fn is_command(&self) -> bool {
        matches!(self.source, Source::Plugin(_)) && self.name.contains(':')
    }

    pub fn is_on(&self) -> bool {
        !matches!(self.state, State::Off { .. })
    }
}
/// The places of the skills in `skills` by where they come from: the person's own first, then as the core lists them.
pub fn by_source(skills: &[Skill]) -> Vec<(Source, Vec<usize>)> {
    let mut groups: Vec<(Source, Vec<usize>)> = vec![(Source::Own, Vec::new())];
    for (at, skill) in skills.iter().enumerate() {
        match groups.iter_mut().find(|(source, _)| *source == skill.source) {
            Some((_, group)) => group.push(at),
            None => groups.push((skill.source.clone(), vec![at])),
        }
    }
    groups
}

/// The text in an answer of `skills/skillContent`.
pub fn body(content: &Value) -> String {
    content["content"].as_str().unwrap_or_default().trim_end().to_owned()
}
