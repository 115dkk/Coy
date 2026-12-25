//! Settings, Skills (SkillsPanel of extension-panels.tsx, skill-editor.tsx, skill-sources.ts): what the agent has instructions for. A
//! skill is a Markdown file, of the person's own, of a plugin's or of Coy's; the core finds them, and says of several with one name
//! which is in use. The list switches them on and off and is searched as one types; a skill is opened to be read, and one of the
//! person's own to be changed.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use coy_i18n::Arg;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::{Disableable, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::{ClientError, engine::Client};
use serde_json::{Value, json};

use crate::account::error_text;
use crate::confirm::{Question, ask};
use crate::extensions::{
    self, Answer, Extensions, Words, area, at_hand, button, call, fact, head, is_escape, line, opener, search_field, section, text, title,
};
use crate::fonts::CodeText;
use crate::plugins::Plugin;
use crate::provider_model::Tone;
use crate::settings::Place;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::transcript::markdown_text;
use crate::widgets::{self, Look};

/// The longest name, description and trigger that the core takes.
const NAME_LIMIT: usize = 64;
const TEXT_LIMIT: usize = 1024;

/// What Coy's own skills do, in Mixdog's words (skill-presentation.ts): their files say it in English, for the model.
const DESCRIPTIONS: [(&str, &str); 17] = [
    ("browser-use", "Browse websites and complete tasks using signed-in sessions."),
    ("computer-use", "Operate desktop apps with the mouse and keyboard."),
    ("docx", "Create, edit, and review Word documents."),
    ("pdf", "Read, create, and edit PDF documents."),
    ("xlsx", "Create and analyze spreadsheets and CSV data."),
    ("pptx", "Create, edit, and review slide presentations."),
    ("image", "Generate and edit still images."),
    ("video", "Generate, extend, and animate videos."),
    ("history-recall", "Find information from previous conversations."),
    ("memory-management", "Manage saved user preferences and constraints."),
    ("local-provider", "Download and run AI models on this device."),
    ("setup", "Configure models, tools, and application settings."),
    ("setup-guide", "Guide first setup and explain Coy concepts."),
    ("skill-creator", "Create, review, and improve reusable skills."),
    ("code-tidy", "Format, lint, and tidy code across languages."),
    ("test-suite", "Write, run, and maintain tests without overloading your machine."),
    ("visualize", "Show mockups, documents, and other results beside the chat."),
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
    fn read(key: &str) -> Source {
        match key.strip_prefix("plugin:") {
            Some(id) => Source::Plugin(id.to_owned()),
            None if key == "builtin" => Source::Coy,
            None => Source::Own,
        }
    }

    /// Its name: a plugin's title is in the list of plugins.
    fn title(&self, plugins: &[Plugin], cx: &App) -> SharedString {
        match self {
            Source::Own => t(cx, "My skills"),
            Source::Coy => t(cx, "Built-in"),
            Source::Plugin(id) => plugins.iter().find(|plugin| plugin.id == *id).map_or_else(|| id.into(), |plugin| SharedString::from(&plugin.title)),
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
    switchable: bool,
    /// The person's own, to be changed and deleted.
    editable: bool,
    /// It is in use in place of Coy's skill of that name.
    replaces: bool,
    /// The model does not see it; and whether its file says so.
    only_asked: bool,
    only_asked_by_file: bool,
    pub description: String,
    trigger: String,
    file: PathBuf,
    /// The tools that are loaded with it, and what is wrong with their list.
    tools: Vec<String>,
    issues: Vec<String>,
    /// The projects that it is only for.
    projects: Vec<String>,
}

impl Skill {
    fn read(row: &Value) -> Option<Skill> {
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

    fn is_on(&self) -> bool {
        !matches!(self.state, State::Off { .. })
    }

    /// What it is for, in the person's language where Coy has words for it.
    pub fn about(&self, cx: &App) -> SharedString {
        if self.source == Source::Coy { t(cx, &self.description) } else { SharedString::from(&self.description) }
    }

    /// Whether every word of `typed` is in what the list shows of it.
    fn matches(&self, typed: &str, about: &str, source: &str) -> bool {
        let shown = [&self.name, about, &self.trigger, source].map(str::to_lowercase);
        typed.to_lowercase().split_whitespace().all(|word| shown.iter().any(|text| text.contains(word)))
    }
}

/// The places of the skills in `skills` by where they come from: the person's own first, then as the core lists them.
fn by_source(skills: &[Skill]) -> Vec<(Source, Vec<usize>)> {
    let mut groups: Vec<(Source, Vec<usize>)> = vec![(Source::Own, Vec::new())];
    for (at, skill) in skills.iter().enumerate() {
        match groups.iter_mut().find(|(source, _)| *source == skill.source) {
            Some((_, group)) => group.push(at),
            None => groups.push((skill.source.clone(), vec![at])),
        }
    }
    groups
}

/// What the form holds.
#[derive(Clone, Debug, Default, PartialEq)]
struct Draft {
    name: String,
    description: String,
    trigger: String,
    text: String,
}

impl Draft {
    /// What the file of the skill `key` holds, by the answers of `skills/skillContent` and `skills/skillsStatus`; `None` when the
    /// skill is gone. The core's list may be a moment behind a file that another program has just written, the text is not.
    fn read(key: &str, content: &Value, status: &Value) -> Option<Draft> {
        let skill = Skill::list(status).into_iter().find(|skill| skill.key == key)?;
        Some(Draft { name: skill.name, description: skill.description, trigger: skill.trigger, text: body(content) })
    }

    async fn now(client: Arc<Client>, key: String) -> Result<Option<Draft>, ClientError> {
        let content = call(client.clone(), "skills/skillContent", json!({ "name": key })).await?;
        Ok(Draft::read(&key, &content, &call(client, "skills/skillsStatus", json!({})).await?))
    }

    /// The `input` of `skills/addSkill`, or of `skills/saveSkill` for the skill `key`. The core takes a trigger that is not named
    /// for one that goes, so it is always named.
    fn input(&self, key: Option<&str>) -> Value {
        let mut input = json!({ "name": self.name, "description": self.description, "whenToUse": self.trigger, "instructions": self.text });
        if let Some(key) = key {
            input["originalName"] = json!(key);
        }
        input
    }

    fn ready(&self) -> bool {
        nameable(&self.name) && !self.description.is_empty() && fits(&self.description) && fits(&self.trigger) && !self.text.trim().is_empty()
    }
}

/// The text in an answer of `skills/skillContent`.
fn body(content: &Value) -> String {
    content["content"].as_str().unwrap_or_default().trim_end().to_owned()
}

/// What keeps a change from being saved. `skills/saveSkill` writes over whatever is there, so the file must hold what the form
/// `began` with: the agent may write its skills too, and an editor has them open. `now` is what the file holds, `None` when it is gone.
fn in_the_way(began: &Draft, now: Option<&Draft>) -> Option<&'static str> {
    match now {
        Some(now) if now == began => None,
        Some(_) => Some("The file changed elsewhere while this edit could not be saved. Discard the edit to load the current file."),
        None => Some("The skill is no longer there."),
    }
}

/// The names that the core takes. It is also the name of the skill's folder.
fn nameable(name: &str) -> bool {
    let allowed = name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    allowed && (1..=NAME_LIMIT).contains(&name.len()) && name.split('-').all(|part| !part.is_empty())
}

/// The core counts as JavaScript does.
fn fits(text: &str) -> bool {
    text.encode_utf16().count() <= TEXT_LIMIT
}

/// The catalog key for why the core did not save the skill. A name that is taken by a skill in the list is told from one whose folder
/// is there and holds no skill that the core can read, which the list does not show.
fn refusal(message: &str, named: &str, skills: &[Skill]) -> Option<&'static str> {
    if message.starts_with("skill already exists") || message.starts_with("skill folder already exists") {
        let listed = skills.iter().any(|skill| skill.source == Source::Own && skill.name == named);
        return Some(match listed {
            true => "That name is already in use. Choose another name.",
            false => "A folder with that name is already there, but the SKILL.md in it is not a skill. Choose another name, or correct the file.",
        });
    }
    message.starts_with("skill not found").then_some("The skill is no longer there.")
}

/// What is open, and what was last read of it. An answer has the number of the read that asked for it, so that a late one does not show
/// the text of one skill under the name of another, or open the form of one that was left.
struct Opened<T> {
    key: String,
    /// The read that is on its way.
    asked: Option<usize>,
    held: Option<T>,
}

impl<T> Opened<T> {
    fn answered(&mut self, asked: usize) -> bool {
        self.asked.take_if(|waits| *waits == asked).is_some()
    }
}

/// The text of a skill that is open, or why there is none.
type Text = Result<(SharedString, Entity<TextViewState>), SharedString>;

struct Form {
    /// The skill that is changed; `None` for a new one.
    key: Option<String>,
    /// What the fields held at first.
    before: Draft,
    name: Entity<InputState>,
    description: Entity<TextareaState>,
    trigger: Entity<TextareaState>,
    text: Entity<TextareaState>,
    /// The field that has the keys at first.
    first: FocusHandle,
    saving: bool,
    problem: Option<Words>,
    _subscriptions: [Subscription; 4],
}

impl Form {
    fn draft(&self, cx: &App) -> Draft {
        let line = |field: &Entity<TextareaState>| field.read(cx).value().trim().to_owned();
        Draft {
            name: self.name.read(cx).value().trim().to_owned(),
            description: line(&self.description),
            trigger: line(&self.trigger),
            text: self.text.read(cx).value().to_string(),
        }
    }
}

enum View {
    List,
    Reading(Opened<Text>),
    Writing(Box<Form>),
}

pub struct SkillsPanel {
    lists: Entity<Extensions>,
    /// The number of the list that is shown.
    listed: usize,
    place: Place,
    /// Has the keys while a skill is read.
    focus: FocusHandle,
    /// It takes the keys once the view that has come is drawn.
    refocus: bool,
    filter: Entity<InputState>,
    view: View,
    /// The reads of a skill's file so far.
    reads: usize,
    _subscriptions: [Subscription; 2],
}

impl SkillsPanel {
    pub fn new(lists: Entity<Extensions>, place: Place, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(cx, "Search");
        let filter = cx.new(|cx| InputState::new(window, cx).clean_on_escape().placeholder(placeholder));
        SkillsPanel {
            _subscriptions: [
                cx.observe(&lists, |this, lists, cx| {
                    let shown = lists.read(cx).shown();
                    if std::mem::replace(&mut this.listed, shown) != shown {
                        this.read_again(cx);
                    }
                    cx.notify();
                }),
                cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }),
            ],
            lists,
            listed: 0,
            place,
            focus: cx.focus_handle(),
            refocus: false,
            filter,
            view: View::List,
            reads: 0,
        }
    }

    fn skill(&self, key: &str, cx: &App) -> Option<Skill> {
        self.lists.read(cx).skills.as_ref()?.iter().find(|skill| skill.key == key).cloned()
    }

    // ── from one view to another ──

    /// The panel comes on the screen: what is open has the keys. The list leaves them to the page, whose first control is above it.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        self.refocus = !matches!(self.view, View::List);
        cx.notify();
    }

    /// The view changes to `view`, and takes the keys.
    fn turn(&mut self, view: View, cx: &mut Context<Self>) {
        match (&self.view, &view) {
            (View::List, View::List) => {}
            (_, View::List) => self.place.close(),
            (View::List, _) => self.place.open(),
            _ => self.place.go_on(),
        }
        (self.view, self.refocus) = (view, true);
        self.lists.update(cx, |lists, cx| lists.clear_error(cx));
        cx.notify();
    }

    fn open(&mut self, key: &str, cx: &mut Context<Self>) {
        self.turn(View::Reading(Opened { key: key.to_owned(), asked: None, held: None }), cx);
        self.read_again(cx);
    }

    /// Asks for the text of the open skill, which another program or the agent may have changed since: the core does not tell. What is
    /// shown stays until there is another text.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        let View::Reading(reading) = &mut self.view else { return };
        let Some(core) = self.lists.read(cx).core().cloned().filter(|_| reading.asked.is_none()) else { return };
        self.reads += 1;
        let number = self.reads;
        reading.asked = Some(number);
        let answer = core.spawn(call(core.client.clone(), "skills/skillContent", json!({ "name": reading.key })));
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |panel, cx| {
                let View::Reading(reading) = &mut panel.view else { return };
                if !reading.answered(number) {
                    return;
                }
                let shown = reading.held.as_ref().and_then(|held| held.as_ref().ok()).map(|(text, _)| text.clone());
                match answer {
                    Some(Ok(answer)) => {
                        let text = body(&answer);
                        if shown.is_none_or(|shown| shown != text) {
                            reading.held = Some(Ok((SharedString::from(&text), cx.new(|cx| TextViewState::markdown(&text, cx)))));
                        }
                    }
                    Some(Err(error)) => {
                        log::warn!("reading a skill: {error}");
                        if shown.is_none() {
                            reading.held = Some(Err(error_text(&error).into()));
                        }
                    }
                    None if shown.is_none() => reading.held = Some(Err(t(cx, "Not connected"))),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Shows the form, with the skill `key` as `before` has it, or empty for a new one.
    fn write(&mut self, key: Option<String>, before: Draft, window: &mut Window, cx: &mut Context<Self>) {
        let (hint, optional) = (t(cx, "Describe how to use this skill."), t(cx, "Optional"));
        let name = cx.new(|cx| InputState::new(window, cx).default_value(before.name.clone()).placeholder("release-notes"));
        let mut field = |value: &str, lines: (usize, usize), hint: SharedString| {
            cx.new(|cx| {
                // Enter saves from the short fields, and is a new line in the text.
                let mut state = TextareaState::new(window, cx).auto_grow(lines.0, lines.1).submit_on_enter(lines.0 == 1).placeholder(hint);
                state.set_value(value.to_owned(), window, cx);
                state
            })
        };
        let (description, trigger) = (field(&before.description, (1, 6), "".into()), field(&before.trigger, (1, 6), optional));
        let text = field(&before.text, (10, 28), hint);
        fn watch<F: EventEmitter<InputEvent>>(field: &Entity<F>, enter: bool, window: &mut Window, cx: &mut Context<SkillsPanel>) -> Subscription {
            cx.subscribe_in(field, window, move |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { shift: false, .. } if enter => this.save(window, cx),
                _ => {}
            })
        }
        let _subscriptions =
            [watch(&name, true, window, cx), watch(&description, true, window, cx), watch(&trigger, true, window, cx), watch(&text, false, window, cx)];
        let first = if key.is_some() { text.focus_handle(cx) } else { name.focus_handle(cx) };
        let form = Form { key, before, name, description, trigger, text, first, saving: false, problem: None, _subscriptions };
        let here = at_hand(&self.focus, window, cx);
        self.turn(View::Writing(Box::new(form)), cx);
        self.refocus = here;
    }

    /// Opens the form of the skill that is read, with what its file holds now.
    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let View::Reading(reading) = &mut self.view else { return };
        let Some(core) = self.lists.read(cx).core().cloned() else { return };
        self.reads += 1;
        let (number, key) = (self.reads, reading.key.clone());
        reading.asked = Some(number);
        let now = core.spawn(Draft::now(core.client.clone(), key.clone()));
        cx.spawn_in(window, async move |this, cx| {
            let now = now.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                let View::Reading(reading) = &mut panel.view else { return };
                if !reading.answered(number) {
                    return;
                }
                match now {
                    Some(Ok(Some(now))) => return panel.write(Some(key), now, window, cx),
                    Some(Ok(None)) => reading.held = Some(Err(t(cx, "The skill is no longer there."))),
                    Some(Err(error)) => {
                        log::warn!("reading a skill: {error}");
                        reading.held = Some(Err(error_text(&error).into()));
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Leaves what is opened. What was typed and is not saved is asked for first.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.view {
            View::List => {}
            View::Reading(_) => self.turn(View::List, cx),
            View::Writing(form) if form.saving => {}
            View::Writing(form) if form.draft(cx) == form.before => self.leave_form(cx),
            View::Writing(_) => {
                let question = Question {
                    title: t(cx, "Unsaved changes"),
                    about: t(cx, "What you typed is not saved, and will be lost."),
                    confirm: t(cx, "Discard"),
                    look: ButtonVariant::Danger,
                };
                let panel = cx.entity().downgrade();
                ask(question, window, cx, move |_, cx| {
                    let _ = panel.update(cx, |panel, cx| panel.leave_form(cx));
                });
            }
        }
    }

    /// Back to the skill that was to be changed, or to the list.
    fn leave_form(&mut self, cx: &mut Context<Self>) {
        let View::Writing(form) = &self.view else { return };
        match form.key.clone() {
            Some(key) => self.open(&key, cx),
            None => self.turn(View::List, cx),
        }
    }

    // ── changes ──

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.lists.read(cx).core().cloned() else { return };
        let View::Writing(form) = &mut self.view else { return };
        let draft = form.draft(cx);
        if form.saving || !draft.ready() {
            return;
        }
        if draft == form.before {
            return self.leave_form(cx);
        }
        (form.saving, form.problem) = (true, None);
        cx.notify();
        let Some(key) = form.key.clone() else { return self.send(draft, None, window, cx) };
        let began = form.before.clone();
        let now = core.spawn(Draft::now(core.client.clone(), key.clone()));
        cx.spawn_in(window, async move |this, cx| {
            let now = now.await;
            let _ = this.update_in(cx, |panel, window, cx| match now {
                Some(Ok(now)) => match in_the_way(&began, now.as_ref()) {
                    None => panel.send(draft, Some(key), window, cx),
                    Some(words) => panel.not_saved(Some((t(cx, words), None)), cx),
                },
                Some(Err(error)) => panel.saved(&draft.name, Some(Err(error)), window, cx),
                None => panel.not_saved(None, cx),
            });
        })
        .detach();
    }

    /// Has the core write `draft`, over the skill `key` or as a new one.
    fn send(&mut self, draft: Draft, key: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let method = if key.is_some() { "skills/saveSkill" } else { "skills/addSkill" };
        let input = json!({ "input": draft.input(key.as_deref()) });
        let saved = format!("global:{}", draft.name);
        let asked = self.lists.update(cx, |lists, cx| lists.change(key.as_deref().unwrap_or(&saved), None, method, input, cx));
        cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            let _ = this.update_in(cx, |panel, window, cx| panel.saved(&draft.name, answer, window, cx));
        })
        .detach();
    }

    /// The form stays with what was typed.
    fn not_saved(&mut self, problem: Option<Words>, cx: &mut Context<Self>) {
        if let View::Writing(form) = &mut self.view {
            (form.saving, form.problem) = (false, problem);
        }
        cx.notify();
    }

    fn saved(&mut self, name: &str, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.view, View::Writing(_)) {
            return;
        }
        let problem = match answer {
            Some(Ok(_)) => {
                let here = at_hand(&self.focus, window, cx);
                self.open(&format!("global:{name}"), cx);
                self.refocus = here;
                return;
            }
            Some(Err(error)) => {
                let text = error_text(&error);
                let words = refusal(&text, name, self.lists.read(cx).skills.as_deref().unwrap_or_default());
                Some((t(cx, "Couldn't save the skill."), Some(words.map_or_else(|| text.into(), |words| t(cx, words)))))
            }
            None => None,
        };
        self.not_saved(problem, cx);
    }

    fn delete(&mut self, skill: &Skill, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: t(cx, "Delete skill?"),
            about: t_with(
                cx,
                "The folder of {{name}} and everything in it will be deleted from this computer. This cannot be undone.",
                &[("name", Arg::Str(&skill.name))],
            ),
            confirm: t(cx, "Delete"),
            look: ButtonVariant::Danger,
        };
        let (panel, skill) = (cx.entity().downgrade(), skill.clone());
        ask(question, window, cx, move |_, cx| {
            let _ = panel.update(cx, |panel, cx| panel.deleted(&skill, cx));
        });
    }

    fn deleted(&mut self, skill: &Skill, cx: &mut Context<Self>) {
        let input = json!({ "input": { "name": skill.key } });
        let asked = self.lists.update(cx, |lists, cx| lists.change(&skill.key, None, "skills/removeSkill", input, cx));
        let (skill, name) = (skill.key.clone(), skill.name.clone());
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| match answer {
                // Another may be open by now.
                Some(Ok(_)) if matches!(&panel.view, View::Reading(reading) if reading.key == skill) => panel.turn(View::List, cx),
                Some(Ok(_)) => {}
                Some(Err(error)) => {
                    let summary = t_with(cx, "Couldn't delete {{name}}.", &[("name", Arg::Str(&name))]);
                    panel.lists.update(cx, |lists, cx| lists.fail(summary, Some(error_text(&error).into()), cx));
                }
                None => {}
            });
        })
        .detach();
    }

    fn switch(&mut self, key: &str, on: bool, cx: &mut Context<Self>) {
        self.lists.update(cx, |lists, cx| lists.switch(key, on, "skills/setSkillEnabled", json!({ "key": key, "enabled": on }), cx));
    }

    /// Hides the skill from the model, or not. A choice that is also the file's own is not kept beside it.
    fn only_when_asked(&mut self, skill: &Skill, on: bool, cx: &mut Context<Self>) {
        let chosen = (on != skill.only_asked_by_file).then_some(on);
        let input = json!({ "input": { "originalName": skill.key, "userOnly": chosen } });
        self.lists.update(cx, |lists, cx| lists.switch(&asked_key(&skill.key), on, "skills/saveSkill", input, cx));
    }

    // ── what is drawn ──

    fn list(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let lists = self.lists.read(cx);
        let Some(skills) = lists.skills.clone() else {
            let waiting = if lists.core().is_some() { "Loading skills…" } else { "Not connected" };
            return widgets::card(vec![div().py(px(20.)).child(widgets::muted(t(cx, waiting), app)).into_any_element()], app).into_any_element();
        };
        let (plugins, connected) = (lists.plugins.clone().unwrap_or_default(), lists.core().is_some());
        let typed = self.filter.read(cx).value().trim().to_owned();
        let mut groups = Vec::new();
        for (source, places) in by_source(&skills) {
            let name = source.title(&plugins, cx);
            let found: Vec<&Skill> = places.iter().map(|at| &skills[*at]).filter(|skill| skill.matches(&typed, &skill.about(cx), &name)).collect();
            if found.is_empty() && (source != Source::Own || !typed.is_empty()) {
                continue;
            }
            let mut rows: Vec<_> = found.iter().enumerate().map(|(at, skill)| self.row(skill, &plugins, at + 1 == found.len(), app, cx)).collect();
            if rows.is_empty() {
                rows.push(div().py(px(16.)).child(widgets::muted(t(cx, "No skills."), app)).into_any_element());
            }
            let of = matches!(source, Source::Plugin(_)).then(|| widgets::muted(t(cx, "Plugin"), app));
            let heading = h_flex().w_full().gap(widgets::BETWEEN).child(widgets::heading(name, app).min_w_0().truncate()).children(of);
            groups.push(widgets::group_under(heading, rows, app).gap(px(10.)));
        }
        if groups.is_empty() {
            let none = div().py(px(20.)).child(widgets::muted(t(cx, "No matching skills."), app)).into_any_element();
            groups.push(widgets::card(vec![none], app));
        }
        let add = button("add-skill", t(cx, "Add skill"), Look::Primary, connected, app)
            .when(connected, |button| button.on_click(cx.listener(|this, _, window, cx| this.write(None, Draft::default(), window, cx))));
        let search = search_field(&self.filter, app).flex_1().min_w_0();
        let about = t(cx, "A skill tells the agent how to do one kind of work. The agent reads it when a task calls for it.");
        v_flex()
            .w_full()
            .gap(px(24.))
            .child(v_flex().w_full().gap(px(12.)).child(widgets::muted(about, app)).child(h_flex().w_full().gap(px(12.)).child(search).child(add)))
            .children(groups)
            .into_any_element()
    }

    /// What stands under a skill's name in the list and when it is open: which other one is in use, why it is off, whom it is for.
    fn notes(&self, skill: &Skill, plugins: &[Plugin], cx: &App) -> Vec<SharedString> {
        let mut notes = Vec::new();
        match &skill.state {
            State::Hidden(by) => notes.push(t_with(cx, "In use: {{source}}", &[("source", Arg::Str(&by.title(plugins, cx)))])),
            State::Off { for_feature: true } => notes.push(t(cx, "It needs a built-in feature that is off or not installed.")),
            State::InUse if skill.replaces => notes.push(t(cx, "Replaces the built-in skill")),
            _ => {}
        }
        if !skill.projects.is_empty() {
            notes.push(t_with(cx, "Only in: {{projects}}", &[("projects", Arg::Str(&skill.projects.join(", ")))]));
        }
        notes
    }

    fn pills(&self, skill: &Skill, app: &AppTheme, cx: &App) -> Vec<Div> {
        let mut pills = Vec::new();
        if matches!(skill.state, State::Hidden(_)) {
            pills.push(widgets::pill(t(cx, "Overridden"), Tone::Neutral, app));
        }
        if self.lists.read(cx).on(&asked_key(&skill.key), skill.only_asked) {
            pills.push(widgets::pill(t(cx, "Only when I ask"), Tone::Neutral, app));
        }
        pills
    }

    fn row(&self, skill: &Skill, plugins: &[Plugin], last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let on = self.lists.read(cx).on(&skill.key, skill.is_on());
        let name = title(&skill.name, app).min_w_0().truncate().when(!on, |name| name.text_color(app.text_muted));
        let key = skill.key.clone();
        let opens = opener(SharedString::from(format!("skill-{key}")), app)
            .child(h_flex().w_full().min_w_0().gap(px(8.)).child(name).children(self.pills(skill, app, cx)))
            .child(widgets::muted(skill.about(cx), app).truncate())
            .children(self.notes(skill, plugins, cx).into_iter().map(|note| widgets::muted(note, app)))
            .on_click(cx.listener(move |this, _, _, cx| this.open(&key, cx)));
        line(opens, Some(self.on_switch(skill, cx).into_any_element()), last, app).into_any_element()
    }

    fn on_switch(&self, skill: &Skill, cx: &mut Context<Self>) -> Switch {
        let lists = self.lists.read(cx);
        let idle = lists.core().is_some() && !lists.changing(&skill.key);
        let key = skill.key.clone();
        Switch::new(SharedString::from(format!("skill-on-{key}")))
            .checked(lists.on(&skill.key, skill.is_on()))
            .accessibility_label(&skill.name)
            .disabled(!idle || !skill.switchable)
            .when(!skill.switchable, |switch| switch.tooltip(t(cx, "It goes on and off with a built-in feature.")))
            .on_change(cx.listener(move |this, on: &bool, _, cx| this.switch(&key, *on, cx)))
    }

    /// The way back, the name of what is open, and what can be done with it.
    fn opened(&self, skill: &Skill, reading: &Opened<Text>, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let lists = self.lists.read(cx);
        let plugins = lists.plugins.clone().unwrap_or_default();
        let idle = lists.core().is_some() && !lists.changing(&skill.key);
        let mut actions = Vec::new();
        if skill.editable {
            let (read, delete) = (idle && matches!(reading.held, Some(Ok(_))), skill.clone());
            actions.push(
                button("edit-skill", t(cx, "Edit"), Look::Plain, read, app)
                    .when(read, |button| button.on_click(cx.listener(|this, _, window, cx| this.edit(window, cx)))),
            );
            actions.push(
                button("delete-skill", t(cx, "Delete"), Look::Danger, idle, app)
                    .when(idle, |button| button.on_click(cx.listener(move |this, _, window, cx| this.delete(&delete, window, cx)))),
            );
        }
        let top = h_flex()
            .w_full()
            .gap(px(8.))
            .child(back_button(cx.listener(|this, _, window, cx| this.back(window, cx)), app, cx))
            .child(h_flex().flex_1().min_w_0().gap(px(8.)).child(head(&skill.name, app)).children(self.pills(skill, app, cx)))
            .children(actions)
            .child(self.on_switch(skill, cx));
        let notes = self.notes(skill, &plugins, cx).into_iter().map(|note| widgets::muted(note, app));
        let mut facts = vec![fact(t(cx, "Description"), skill.about(cx), app)];
        if !skill.trigger.is_empty() {
            facts.push(fact(t(cx, "Trigger"), SharedString::from(&skill.trigger), app));
        }
        facts.push(fact(t(cx, "Source"), skill.source.title(&plugins, cx), app));
        if !skill.tools.is_empty() || !skill.issues.is_empty() {
            let issues = skill.issues.iter().map(|issue| div().text_size(app.font_meta).text_color(app.warning).child(issue.clone()));
            facts.push(fact(t(cx, "Required tools"), v_flex().gap(px(2.)).child(skill.tools.join(", ")).children(issues), app));
        }
        if skill.source != Source::Coy {
            let folder = skill.file.parent().unwrap_or(&skill.file);
            facts.push(fact(t(cx, "Folder"), folder_link("skill-folder", folder, skill.file.clone(), app, cx), app));
        }
        let asked = self.lists.read(cx).on(&asked_key(&skill.key), skill.only_asked);
        let only_asked = Switch::new("only-asked").checked(asked).disabled(!idle).on_change({
            let skill = skill.clone();
            cx.listener(move |this, on: &bool, _, cx| this.only_when_asked(&skill, *on, cx))
        });
        let about = t(cx, "The model does not see the skill. It is read only when you write $ and its name in a message.");
        let rows = vec![
            v_flex().w_full().py(px(16.)).gap(px(10.)).border_b_1().border_color(app.border_muted).children(facts).into_any_element(),
            widgets::setting(t(cx, "Only when I ask"), Some(about), only_asked, true, app),
        ];
        let text = match &reading.held {
            None => widgets::muted(t(cx, "Loading skills…"), app).into_any_element(),
            Some(Err(error)) => widgets::error_notice(t(cx, "The file could not be read."), Some(error.clone()), app).into_any_element(),
            Some(Ok((_, text))) => {
                div().w_full().text_size(app.font_ui).line_height(app.line_body).text_color(app.text).child(markdown_text(text, cx)).into_any_element()
            }
        };
        v_flex()
            .w_full()
            .gap(px(16.))
            .child(top)
            .children(notes)
            .child(widgets::card(rows, app))
            .child(widgets::group(t(cx, "Instructions"), None, vec![div().w_full().py(px(16.)).child(text).into_any_element()], app).gap(px(10.)))
            .into_any_element()
    }

    fn form(&self, form: &Form, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let draft = form.draft(cx);
        let ready = self.lists.read(cx).core().is_some() && !form.saving && draft.ready();
        let named = form.key.as_ref().map_or_else(|| t(cx, "Add skill"), |_| SharedString::from(&form.before.name));
        let top = h_flex()
            .w_full()
            .gap(px(8.))
            .child(head(named, app).flex_1())
            .child(
                button("cancel-skill", t(cx, "Cancel"), Look::Plain, !form.saving, app)
                    .when(!form.saving, |button| button.on_click(cx.listener(|this, _, window, cx| this.back(window, cx)))),
            )
            .child(
                button("save-skill", t(cx, if form.saving { "Saving…" } else { "Save" }), Look::Primary, ready, app)
                    .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.save(window, cx)))),
            );
        let (muted, danger) = (app.text_muted, app.danger);
        let name_ink = if draft.name.is_empty() || nameable(&draft.name) { muted } else { danger };
        let long = |text: &str| (!fits(text)).then(|| (t_with(cx, "At most {{max}} characters.", &[("max", Arg::Int(TEXT_LIMIT as i64))]), danger));
        let help = |key: &str| (t(cx, key), muted);
        let described = std::iter::once(help("One sentence on what this skill does. Shown in the skill list.")).chain(long(&draft.description)).collect();
        let triggered = [help("Phrases and situations that should call this skill, and what it should leave to others.")];
        let triggered = triggered.into_iter().chain(long(&draft.trigger)).collect();
        let (description, trigger, text) = (t(cx, "Description"), t(cx, "Trigger"), t(cx, "Instructions"));
        let fields = vec![
            section(t(cx, "Name"), vec![(t(cx, "Small letters a to z, digits and hyphens, at most 64."), name_ink)], false, app)
                .child(widgets::field(&form.name, app))
                .into_any_element(),
            section(description.clone(), described, false, app).child(area(description, &form.description, app)).into_any_element(),
            section(trigger.clone(), triggered, false, app).child(area(trigger, &form.trigger, app)).into_any_element(),
            section(text.clone(), vec![help("Instructions that define how this skill works.")], true, app)
                .child(area(text, &form.text, app))
                .into_any_element(),
        ];
        let problem = form.problem.clone().map(|(summary, detail)| widgets::error_notice(summary, detail, app));
        v_flex().w_full().gap(px(16.)).child(top).children(problem).child(widgets::card(fields, app)).into_any_element()
    }
}

/// The key of the change that hides a skill from the model, apart from that of its switch.
fn asked_key(key: &str) -> String {
    format!("{key} when asked")
}

pub fn back_button(back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, app: &AppTheme, cx: &App) -> Button {
    Button::new("back").ghost().size(px(28.)).icon(Icon::new(IconName::ChevronLeft).size(px(16.)).text_color(app.icon)).tooltip(t(cx, "Back")).on_click(back)
}

/// A folder, and the way to `reveals`, itself or a file in it, in the system's file manager.
pub fn folder_link(id: &'static str, folder: &Path, reveals: PathBuf, app: &AppTheme, cx: &App) -> Div {
    let shown = SharedString::from(folder.display().to_string());
    h_flex()
        .w_full()
        .flex_wrap()
        .gap_x(px(12.))
        .gap_y(px(6.))
        .child(div().max_w_full().text_size(app.font_code).code_font(cx).child(shown))
        .child(button(id, t(cx, "Open folder"), Look::Plain, true, app).on_click(move |_, _, cx| cx.reveal_path(&reveals)))
}

impl Render for SkillsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        // The skill that is open was deleted, or its plugin removed.
        if let View::Reading(reading) = &self.view
            && self.lists.read(cx).skills.is_some()
            && self.skill(&reading.key, cx).is_none()
        {
            self.place.close();
            (self.view, self.refocus) = (View::List, at_hand(&self.focus, window, cx));
        }
        self.place.drawn();
        if std::mem::take(&mut self.refocus) {
            let focus = if let View::Writing(form) = &self.view { form.first.clone() } else { self.focus.clone() };
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let shown = match &self.view {
            View::Writing(form) => self.form(form, &app, cx),
            View::Reading(reading) => match self.skill(&reading.key, cx) {
                Some(skill) => self.opened(&skill, reading, &app, cx),
                None => self.list(&app, cx),
            },
            View::List => self.list(&app, cx),
        };
        let error = self.lists.read(cx).error.clone().map(|(summary, detail)| widgets::error_notice(summary, detail, &app));
        let page = v_flex().w_full().gap(px(16.)).track_focus(&self.focus).on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if is_escape(event) && !matches!(this.view, View::List) {
                cx.stop_propagation();
                this.back(window, cx);
            }
        }));
        page.children(error).child(shown)
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::{Value, json};

    use super::{DESCRIPTIONS, Draft, Opened, Skill, Source, State, by_source, in_the_way, nameable, refusal};

    fn row(key: &str, more: Value) -> Value {
        let (source, name) = key.rsplit_once(':').unwrap();
        let mut row = json!({ "name": name, "key": key, "sourceKey": source, "state": "inUse", "hiddenBy": null, "offBy": null, "switchable": true,
            "replacesBuiltin": false, "userOnly": false, "userOnlyDefault": false, "description": "Writes notes.", "whenToUse": "", "filePath": "/s/SKILL.md",
            "editable": source == "global", "toolDependencies": [], "dependencyIssues": [], "scope": null, "inheritedScope": null });
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        row
    }

    fn skill(key: &str, more: Value) -> Skill {
        Skill::read(&row(key, more)).unwrap()
    }

    #[test]
    fn a_skill_says_where_it_comes_from_and_how_it_stands() {
        let own = skill("global:notes", json!({ "whenToUse": "릴리스할 때", "scope": ["/home/me/coy"] }));
        assert_eq!((own.source.clone(), own.state.clone(), own.editable, own.is_on()), (Source::Own, State::InUse, true, true));
        assert_eq!((own.trigger.as_str(), own.projects.as_slice()), ("릴리스할 때", ["coy".to_owned()].as_slice()));

        let hidden = skill("plugin:team-1a2b:notes", json!({ "state": "hidden", "hiddenBy": "global" }));
        assert_eq!((hidden.source.clone(), hidden.state.clone()), (Source::Plugin("team-1a2b".into()), State::Hidden(Source::Own)));
        assert!(hidden.is_on() && !hidden.editable, "one that gives way to another is not switched off");

        let off = skill(
            "builtin:pdf",
            json!({ "state": "off", "offBy": "feature", "switchable": false, "toolDependencies": [{ "type": "tool", "value": "office" }] }),
        );
        assert_eq!((off.source.clone(), off.state.clone(), off.is_on()), (Source::Coy, State::Off { for_feature: true }, false));
        assert_eq!((off.description.as_str(), off.tools.as_slice()), ("Read, create, and edit PDF documents.", ["office".to_owned()].as_slice()));
        let theirs = skill("global:pdf", json!({}));
        assert_eq!(theirs.description, "Writes notes.", "a skill of the person's own with the name of Coy's keeps its own words");
        assert!(!skill("global:a", json!({ "state": "off", "offBy": "name" })).is_on());
        let command = skill("plugin:team-1a2b:notes", json!({ "name": "team:db:migrate", "argumentHint": "[branch]", "userInvocable": true }));
        assert!(command.is_command() && !command.editable && !hidden.is_command(), "a skill of a plugin has its bare name");
        assert!(Skill::read(&json!({ "key": "global:", "sourceKey": "global", "name": "" })).is_none());
    }

    #[test]
    fn the_persons_own_skills_come_first_also_when_there_are_none() {
        let skills = [skill("plugin:a:x", json!({})), skill("builtin:pdf", json!({})), skill("global:notes", json!({})), skill("plugin:a:y", json!({}))];
        let groups = by_source(&skills);
        assert_eq!(groups, [(Source::Own, vec![2]), (Source::Plugin("a".into()), vec![0, 3]), (Source::Coy, vec![1])]);
        assert_eq!(by_source(&skills[..1])[0], (Source::Own, vec![]));
    }

    #[test]
    fn the_list_is_searched_by_every_word_that_is_typed() {
        let notes = skill("global:release-notes", json!({ "whenToUse": "Changelogs" }));
        for typed in ["", "RELEASE", "notes 배포", "changelog", "my skills release"] {
            assert!(notes.matches(typed, "배포 노트를 씁니다.", "My skills"), "{typed}");
        }
        assert!(!notes.matches("release report", "배포 노트를 씁니다.", "My skills"), "one word that is nowhere is enough");
    }

    #[test]
    fn a_change_names_the_trigger_also_when_it_is_empty() {
        let draft = Draft { name: "notes".into(), description: "d".into(), trigger: String::new(), text: "# T\n".into() };
        let input = draft.input(Some("global:release-notes"));
        assert_eq!(input, json!({ "originalName": "global:release-notes", "name": "notes", "description": "d", "whenToUse": "", "instructions": "# T\n" }));
        assert!(draft.input(None).get("originalName").is_none() && input.get("userOnly").is_none());
    }

    #[test]
    fn the_form_takes_what_the_core_takes() {
        for name in ["a", "release-notes", "2-b", &"a".repeat(64)] {
            assert!(nameable(name), "{name}");
        }
        for name in ["", "Notes", "노트", "a b", "-a", "a-", "a--b", "a_b", &"a".repeat(65)] {
            assert!(!nameable(name), "{name}");
        }
        let draft = Draft { name: "a".into(), description: "가".repeat(1024), trigger: String::new(), text: "x".into() };
        assert!(draft.ready());
        assert!(!Draft { description: "가".repeat(1025), ..draft.clone() }.ready());
        assert!(!Draft { description: "😀".repeat(513), ..draft.clone() }.ready(), "a character beyond the first plane counts twice");
        assert!(!Draft { text: " \n".into(), ..draft }.ready());
    }

    #[test]
    fn a_name_that_the_list_does_not_show_is_a_folder_without_a_skill() {
        let skills = [skill("global:notes", json!({})), skill("builtin:pdf", json!({}))];
        assert_eq!(refusal("skill already exists: notes", "notes", &skills), Some("That name is already in use. Choose another name."));
        for (message, named) in [("skill already exists: broken", "broken"), ("skill folder already exists: pdf", "pdf")] {
            assert!(refusal(message, named, &skills).unwrap().starts_with("A folder with that name"), "{message}");
        }
        assert_eq!(refusal("skill not found: global:x", "x", &skills), Some("The skill is no longer there."));
        assert_eq!(refusal("Permission denied (os error 13)", "x", &skills), None);
    }

    #[test]
    fn a_late_answer_is_not_taken_for_what_is_open_now() {
        // Asked for a, then for b; a's answer comes, then b's.
        let mut open = Opened::<()> { key: "global:b".into(), asked: Some(2), held: None };
        assert!(!open.answered(1), "it would show the text of a under the name of b");
        assert!(open.answered(2) && open.asked.is_none(), "and the next list has it read again");
        // The form was asked for while a text was on its way, and then another skill was opened.
        open.asked = Some(4);
        assert!(!open.answered(3), "the text does not end the wait for the form");
        open = Opened { key: "global:c".into(), asked: Some(5), held: None };
        assert!(!open.answered(4), "the form of b does not open over c");
    }

    #[test]
    fn a_change_is_not_saved_over_what_another_program_wrote() {
        let answers = |text: &str, description: &str| {
            let status =
                json!({ "skills": [row("global:notes", json!({ "description": description, "whenToUse": "릴리스할 때" })), row("builtin:pdf", json!({}))] });
            Draft::read("global:notes", &json!({ "content": text }), &status)
        };
        let began = answers("# One\n", "Writes notes.").unwrap();
        assert_eq!((began.name.as_str(), began.trigger.as_str(), began.text.as_str()), ("notes", "릴리스할 때", "# One"));
        assert_eq!(in_the_way(&began, answers("# One", "Writes notes.").as_ref()), None);
        let changed = "The file changed elsewhere while this edit could not be saved. Discard the edit to load the current file.";
        assert_eq!(in_the_way(&began, answers("# One\n\nThe agent added this.", "Writes notes.").as_ref()), Some(changed));
        assert_eq!(in_the_way(&began, answers("# One", "Writes release notes.").as_ref()), Some(changed));
        let gone = Draft::read("global:other", &json!({ "content": "" }), &json!({ "skills": [row("global:notes", json!({}))] }));
        assert_eq!(in_the_way(&began, gone.as_ref()), Some("The skill is no longer there."));
        let ko = Strings::new(Locale::Ko);
        assert_ne!(ko.t(changed), changed);
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let refused = [("skill already exists: x", "x"), ("skill not found: x", "x")].map(|(message, named)| refusal(message, named, &[]).unwrap());
        let taken = refusal("skill already exists: a", "a", &[skill("global:a", json!({}))]).unwrap();
        for text in DESCRIPTIONS.iter().map(|(_, words)| *words).chain(refused).chain([taken, "Loading skills…", "Not connected"]) {
            assert_ne!(ko.t(text), text);
        }
    }
}
