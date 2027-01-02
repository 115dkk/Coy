use super::extensions::{self, text};
use super::words;
use serde_json::{Value, json};
use std::path::PathBuf;
/// What Coy's own skills do, mostly in Mixdog's words (skill-presentation.ts): their files say it in English, for the model.
pub const DESCRIPTIONS: [(&str, &str); 18] = [
    ("browser-use", words::OPEN_AND_OPERATE_WEB_PAGES_IN_A),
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
/// A built-in feature that the person switches, and every skill of Coy's that needs it with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Documents,
    Pictures,
    Tidy,
}

impl Feature {
    const ALL: [Feature; 3] = [Feature::Documents, Feature::Pictures, Feature::Tidy];
    /// Those that several skills go with, each a list of its own with one switch.
    pub const SHARED: [Feature; 2] = [Feature::Documents, Feature::Pictures];

    /// What the core calls it, and its tool.
    pub fn id(self) -> &'static str {
        match self {
            Feature::Documents => "office",
            Feature::Pictures => "media",
            Feature::Tidy => "tidy",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Feature::Documents => words::DOCUMENTS,
            Feature::Pictures => words::IMAGES_AND_VIDEO,
            Feature::Tidy => words::FORMAT_LINT_AND_TIDY_CODE_AND_CLEAR_OUT,
        }
    }

    pub fn is_shared(self) -> bool {
        Feature::SHARED.contains(&self)
    }

    /// How the core turns it on or off. Documents and the tidying of code are fetched first, which the core does only when it is asked to.
    pub fn switch(self, on: bool) -> (&'static str, Value) {
        match self {
            Feature::Documents | Feature::Tidy if on => ("config/installBuiltinFeature", json!({ "name": self.id() })),
            _ => ("config/setBuiltinToolEnabled", json!({ "name": self.id(), "enabled": on })),
        }
    }
}

/// LibreOffice on this computer, by which a document's pages are seen where there is no Microsoft Office.
#[derive(Clone, Debug, PartialEq)]
pub enum LibreOffice {
    Missing,
    /// With its version, where it says one.
    Installed(Option<String>),
}

impl LibreOffice {
    /// From an answer of `document/libreOfficeStatus` or `document/installLibreOffice`.
    pub fn read(status: &Value) -> LibreOffice {
        match status["installed"] == true {
            true => LibreOffice::Installed(status["version"].as_str().map(str::to_owned)),
            false => LibreOffice::Missing,
        }
    }
}

/// Skills for what Coy does not have yet: no switch anywhere brings them.
const NOT_YET: [&str; 2] = ["computer-use", "visualize"];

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
    /// The feature that it goes with, where that has a switch.
    pub feature: Option<Feature>,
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
        let switchable = row["switchable"] == true;
        let tools: Vec<String> =
            row["toolDependencies"].as_array().into_iter().flatten().map(|tool| text(tool, "value")).filter(|tool| !tool.is_empty()).collect();
        let needs = |feature: &Feature| tools.iter().any(|tool| tool == feature.id());
        Some(Skill {
            feature: Feature::ALL.into_iter().find(needs).filter(|_| source == Source::Coy && !switchable),
            key: row["key"].as_str().filter(|_| !name.is_empty())?.to_owned(),
            state: match row["state"].as_str() {
                Some("off") => State::Off { for_feature: row["offBy"] == "feature" },
                Some("hidden") => State::Hidden(Source::read(row["hiddenBy"].as_str().unwrap_or_default())),
                _ => State::InUse,
            },
            switchable,
            editable: row["editable"] == true,
            replaces: row["replacesBuiltin"] == true,
            only_asked: row["userOnly"] == true,
            only_asked_by_file: row["userOnlyDefault"] == true,
            // The key of a catalog, which stands for it in English too.
            description: DESCRIPTIONS.iter().find(|(skill, _)| source == Source::Coy && *skill == name).map_or(own, |(_, words)| (*words).to_owned()),
            trigger: text(row, "whenToUse"),
            file: text(row, "filePath").into(),
            tools,
            issues: row["dependencyIssues"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
            projects: extensions::projects(row),
            source,
            name,
        })
    }

    pub fn list(answer: &Value) -> Vec<Skill> {
        answer["skills"].as_array().into_iter().flatten().filter_map(Skill::read).filter(|skill| !skill.is_not_yet()).collect()
    }

    /// A command that a plugin brings. The core lists it among the skills, by the plugin's name and its own.
    pub fn is_command(&self) -> bool {
        matches!(self.source, Source::Plugin(_)) && self.name.contains(':')
    }

    fn is_not_yet(&self) -> bool {
        self.source == Source::Coy && self.state == State::Off { for_feature: true } && NOT_YET.contains(&self.name.as_str())
    }

    pub fn is_on(&self) -> bool {
        !matches!(self.state, State::Off { .. })
    }
}
/// A folder that looks like a skill's and is none, because of what is in its SKILL.md.
#[derive(Clone, Debug, PartialEq)]
pub struct Unreadable {
    pub folder: String,
    pub source: Source,
    pub file: PathBuf,
    /// The core's code for it.
    pub why: String,
    /// The words of the parser.
    pub detail: Option<String>,
}

impl Unreadable {
    fn read(row: &Value) -> Option<Unreadable> {
        let source = match row["source"].as_str() {
            Some("plugin") => Source::Plugin(text(row, "plugin")),
            Some("builtin") => Source::Coy,
            _ => Source::Own,
        };
        let detail = Some(text(row, "detail")).filter(|detail| !detail.is_empty());
        Some(Unreadable { folder: text(row, "folder"), source, file: row["path"].as_str()?.into(), why: text(row, "why"), detail })
    }

    /// Those in an answer of `skills/skillsStatus`; none from a core that does not name them.
    pub fn list(answer: &Value) -> Vec<Unreadable> {
        answer["unreadable"].as_array().into_iter().flatten().filter_map(Unreadable::read).collect()
    }

    /// The catalog key for the reason, whose `{{max}}` is that of [`Unreadable::limit`].
    pub fn reason(&self) -> &'static str {
        FAULTS.iter().find(|(why, ..)| *why == self.why).map_or(words::THE_FILE_COULD_NOT_BE_READ, |(_, words, _)| words)
    }

    pub fn limit(&self) -> usize {
        FAULTS.iter().find(|(why, ..)| *why == self.why).map_or(0, |(.., limit)| *limit)
    }
}

/// What the core says is wrong with a skill's file, the words for it, and the limit that they name.
pub const FAULTS: [(&str, &str, usize); 10] = [
    ("noFrontmatter", "SKILL.md has no front matter at its top.", 0),
    ("invalidYaml", "The front matter of SKILL.md is not valid YAML.", 0),
    ("notMapping", "The front matter of SKILL.md has no fields.", 0),
    ("nameMissing", "The front matter of SKILL.md has no name.", 0),
    ("nameInvalid", "The name may only have small letters a to z, digits and hyphens, at most {{max}}.", 64),
    ("descriptionMissing", "The front matter of SKILL.md has no description.", 0),
    ("descriptionTooLong", "The description is longer than {{max}} characters.", 1024),
    ("whenToUseInvalid", "The when_to_use of SKILL.md is not text.", 0),
    ("whenToUseTooLong", "The when_to_use of SKILL.md is longer than {{max}} characters.", 1024),
    ("nameDiffers", "The name in SKILL.md differs from that of its folder.", 0),
];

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
