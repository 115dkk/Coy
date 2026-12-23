//! Settings, Ultracode (ADR 0022, docs/ultracode.md): whether new tasks start with it and whether its name in a message turns it on,
//! how many agents a run may have, and the texts for the model that writes the scripts: the guide, which stands in for Coy's own, and
//! the person's directives. The core keeps all of it as the `ultracode` section of its configuration. A change is made to what the
//! core has at that moment, so what the page does not show, and what was changed elsewhere meanwhile, stays.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use coy_i18n::Arg;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState, NumberInput, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient};
use mixdog_protocol::ultracode::GUIDE;
use serde_json::{Value, json};

use crate::account::error_text;
use crate::confirm::{Question, ask};
use crate::connection::Core;
use crate::fonts;
use crate::model_picker::{Models, Names, PickerEvent};
use crate::model_scope::{Scope, ScopeFields, listed};
use crate::provider_model::Tone;
use crate::rewind::Told;
use crate::settings::Place;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

pub const SECTION: &str = "ultracode";

const UNREAD: &str = "Couldn't load settings.";

/// A number is saved once the person has not changed it for this long, or has left the field.
const RESTS: Duration = Duration::from_millis(700);

/// A switch of the section: its key, whether it is on when nothing is stored, its title and what it does.
const SWITCHES: [(&str, bool, &str, &str); 2] = [
    ("newTasks", false, "New tasks start with ultracode", "You can still turn it on or off for each task with the switch beside the model."),
    ("word", true, "Turn on with the word", "A message that contains “ultracode” or “울트라코드” turns it on for the rest of the task."),
];

/// A bound of a run. The core takes the default for a value that is not from 1 to `most`.
struct Bound {
    key: &'static str,
    most: u64,
    default: u64,
    title: &'static str,
    help: &'static str,
}

const BOUNDS: [Bound; 2] = [
    Bound { key: "atOnce", most: 16, default: 8, title: "Agents at once", help: "How many work at the same time, up to {{most}}. The others wait." },
    Bound { key: "agents", most: 1_000, default: 1_000, title: "Agents per run", help: "How many a run may start in all, up to {{most}}." },
];

impl Bound {
    /// The number that holds, as the core reads the section.
    fn of(&self, section: &Value) -> u64 {
        section[self.key].as_u64().filter(|n| (1..=self.most).contains(n)).unwrap_or(self.default)
    }

    /// What was typed, as a number that the core takes.
    fn typed(&self, text: &str) -> Option<u64> {
        text.trim().parse::<u64>().ok().map(|n| n.clamp(1, self.most))
    }
}

fn is_on(section: &Value, (key, default, ..): &(&str, bool, &str, &str)) -> bool {
    section[*key].as_bool().unwrap_or(*default)
}

/// The person's own guide.
fn guide(section: &Value) -> Option<&str> {
    section["guide"].as_str().map(str::trim).filter(|text| !text.is_empty())
}

/// What `text` stands for in the section. Coy's own is none of the person's: a later version may word it better.
fn guide_value(text: &str) -> Value {
    Some(text.trim()).filter(|text| !text.is_empty() && *text != GUIDE.trim()).map_or(Value::Null, |text| json!(text))
}

/// A text of the person's for the model that writes the scripts.
#[derive(Clone, Debug, Default, PartialEq)]
struct Directive {
    text: String,
    enabled: bool,
    scope: Scope,
    /// The core leaves it out, for something in it does not read. A hand wrote it.
    broken: bool,
    /// Models were chosen, and which ones cannot be told. Without them it would be for every model.
    unclear: bool,
}

/// The names in a choice of models. A hand may have written one of them without a list, or something else among them.
fn names(choice: &Value) -> Option<Vec<String>> {
    if let Some(text) = choice.as_str() {
        return listed(text);
    }
    let names = choice.as_array()?.iter().filter_map(Value::as_str).map(str::trim).filter(|name| !name.is_empty());
    // Unlike the list of an instruction for models, an empty one is for every model.
    Some(names.map(str::to_owned).collect::<Vec<_>>()).filter(|names| !names.is_empty())
}

impl Directive {
    fn read(entry: &Value) -> Directive {
        let text = entry["text"].as_str().unwrap_or_default().trim().to_owned();
        let switch = entry["enabled"].is_null() || entry["enabled"].is_boolean();
        let choices = [&entry["families"], &entry["models"]];
        let reads = |choice: &Value| choice.is_null() || choice.as_array().is_some_and(|names| names.iter().all(Value::is_string));
        Directive {
            // What cannot be read turns nothing on.
            enabled: entry["enabled"].is_null() || entry["enabled"] == true,
            scope: Scope { families: names(choices[0]), models: names(choices[1]), providers: None },
            broken: text.is_empty() || !switch || !choices.into_iter().all(reads),
            unclear: choices.into_iter().any(|choice| !reads(choice) && names(choice).is_none()),
            text,
        }
    }

    /// The person has yet to say which models it is for: `scope` is no more than what could be read.
    fn asks(&self, scope: &Scope) -> bool {
        self.unclear && *scope == self.scope
    }

    /// The entry with this in it, and with `id` when it has none. What else stands in it stays.
    fn write(&self, entry: Option<&Value>, id: &str) -> Value {
        let mut entry = entry.filter(|entry| entry.is_object()).cloned().unwrap_or_else(|| json!({}));
        if id_of(&entry).is_none() {
            entry["id"] = json!(id);
        }
        entry["text"] = json!(self.text);
        entry["enabled"] = json!(self.enabled);
        entry["families"] = json!(self.scope.families.clone().unwrap_or_default());
        entry["models"] = json!(self.scope.models.clone().unwrap_or_default());
        entry
    }
}

fn id_of(entry: &Value) -> Option<&str> {
    entry["id"].as_str().filter(|id| !id.is_empty())
}

/// Where an entry stands now. Another window may have changed it since: then its id tells, and one without is known by all that it says.
fn place_of(entry: &Value, entries: &[Value]) -> Option<usize> {
    let by_id = || entries.iter().position(|held| id_of(held).is_some() && id_of(held) == id_of(entry));
    entries.iter().position(|held| held == entry).or_else(by_id)
}

/// An id for a directive that has none.
fn new_id() -> String {
    format!("d{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis())
}

fn directives(section: &Value) -> &[Value] {
    section["directives"].as_array().map(Vec::as_slice).unwrap_or_default()
}

/// What the person changes on the page.
#[derive(Clone, Debug, PartialEq)]
enum Change {
    Set(&'static str, Value),
    /// A directive in the place of the one it was, or a new one after the others.
    Keep {
        was: Option<Value>,
        now: Value,
    },
    Delete(Value),
}

impl Change {
    /// The section with the change.
    fn on(&self, mut section: Value) -> Value {
        if !section.is_object() {
            section = json!({});
        }
        let mut entries = directives(&section).to_vec();
        match self {
            Change::Set(key, value) => {
                section[*key] = value.clone();
                return section;
            }
            // It may be there although the answer to the first try was lost: then it is known by its own id.
            Change::Keep { was, now } => match was.as_ref().and_then(|was| place_of(was, &entries)).or_else(|| place_of(now, &entries)) {
                Some(at) => entries[at] = now.clone(),
                None => entries.push(now.clone()),
            },
            Change::Delete(was) => {
                if let Some(at) = place_of(was, &entries) {
                    entries.remove(at);
                }
            }
        }
        section["directives"] = json!(entries);
        section
    }

    /// Saved, it brings Coy's guide back, and the field was left empty for it.
    fn refills(&self, field: &str) -> bool {
        *self == Change::Set("guide", Value::Null) && field.trim().is_empty()
    }
}

/// What the page knows of the section, and by it which of its fields hold something that is not saved.
#[derive(Default)]
struct Known {
    /// The section as the core had it last; `None` until it was read. It outlives the link to the core: a field that differs from it
    /// was typed in, whether a core is there or not.
    held: Option<Value>,
    /// What was changed and is not saved yet, and whether the form of a directive closes when it is. One is saved after the other.
    waiting: VecDeque<(Change, bool)>,
}

impl Known {
    /// The link to the core is another one, or gone, and what was on its way with it.
    fn relink(&mut self) {
        self.waiting.clear();
    }

    /// The section with what is on its way to it.
    fn section(&self) -> Option<Value> {
        let held = self.held.clone()?;
        Some(self.waiting.iter().fold(held, |section, (change, _)| change.on(section)))
    }

    /// The guide that holds. Nothing before the section was read.
    fn guide(&self) -> String {
        self.section().map(|section| guide(&section).unwrap_or(GUIDE.trim()).to_owned()).unwrap_or_default()
    }

    /// Whether the field of the guide holds another. An empty one does too: whoever empties it is about to write.
    fn guide_typed(&self, field: &str) -> bool {
        field.trim() != self.guide()
    }

    fn number(&self, at: usize) -> Option<u64> {
        self.section().map(|section| BOUNDS[at].of(&section))
    }

    fn number_typed(&self, at: usize, field: &str) -> bool {
        BOUNDS[at].typed(field) != self.number(at)
    }

    /// Takes the section as the core has it now. The answer is which fields keep what they hold, for it is not saved: that of the
    /// guide, and those of the numbers.
    fn take(&mut self, section: Value, guide: &str, numbers: [&str; 2]) -> (bool, [bool; 2]) {
        let typed = (self.guide_typed(guide), [0, 1].map(|at| self.number_typed(at, numbers[at])));
        self.held = Some(section);
        typed
    }
}

impl Core {
    /// `config/read` of the section, an empty one while nothing is stored. The feed has it too, but not one that is very long: that
    /// looks like one that holds nothing, and what is written takes the place of all of it.
    async fn ultracode_settings(client: Arc<Client>) -> Result<Value, ClientError> {
        let answer = client.call_raw("config/read", json!({ "keys": [SECTION] }), CallOptions::default()).await?;
        Ok(Some(answer["config"][SECTION].clone()).filter(Value::is_object).unwrap_or_else(|| json!({})))
    }

    /// Makes the change to what is stored now. The answer is the section with it.
    async fn change_ultracode(client: Arc<Client>, change: Change) -> Result<Value, ClientError> {
        let section = change.on(Self::ultracode_settings(client.clone()).await?);
        Self::write_config(client, SECTION, section.clone()).await?;
        Ok(section)
    }
}

/// The directive that is being written.
struct Editor {
    /// The entry that it was; `None` for a new one.
    was: Option<Value>,
    /// The id that it gets when it has none: the same at each try to save it.
    id: String,
    text: Entity<TextareaState>,
    scope: Entity<ScopeFields>,
    /// The person has said that a choice of models that could not be read is meant as the form shows it.
    confirmed: bool,
    /// It is on its way to the core.
    saving: bool,
    _subscriptions: [Subscription; 3],
}

impl Editor {
    fn draft(&self, cx: &App) -> Directive {
        let enabled = self.was.as_ref().is_none_or(|was| Directive::read(was).enabled);
        Directive { text: self.text.read(cx).value().trim().to_owned(), enabled, scope: self.scope.read(cx).scope(cx), ..Directive::default() }
    }

    /// The person has to say first which models it is for.
    fn asks(&self, cx: &App) -> bool {
        !self.confirmed && self.was.as_ref().is_some_and(|was| Directive::read(was).asks(&self.scope.read(cx).scope(cx)))
    }

    /// Something was typed or chosen that is not saved.
    fn typed(&self, cx: &App) -> bool {
        let (draft, was) = (self.draft(cx), self.was.as_ref().map(Directive::read).unwrap_or_default());
        (draft.text, draft.scope) != (was.text, was.scope)
    }
}

pub struct UltracodePanel {
    core: Option<Core>,
    known: Known,
    /// What runs for the page. A new read takes the place of the old one, and another core ends both.
    saving: Option<Task<()>>,
    reading: Option<Task<()>>,
    bounds: [Entity<InputState>; 2],
    /// Numbers that are saved when the hand rests.
    resting: [Option<Task<()>>; 2],
    guide: Entity<TextareaState>,
    guide_open: bool,
    editor: Option<Editor>,
    models: (Models, Names),
    place: Place,
    /// The page was opened again since the section was read.
    shown: bool,
    /// Where Tab starts. Without it, nothing has the focus once the button that was pressed is gone, and the keys go nowhere.
    focus: FocusHandle,
    /// Another part of the page is on the screen: the focus goes back to its start.
    refocus: bool,
    /// What went wrong, and the core's words for it.
    error: Option<(&'static str, SharedString)>,
    _subscriptions: Vec<Subscription>,
}

/// What the page asks of the window: the models, and the way to the providers.
impl EventEmitter<PickerEvent> for UltracodePanel {}

impl UltracodePanel {
    pub fn new(core: Option<Core>, place: Place, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let bounds = BOUNDS.map(|bound| cx.new(|cx| InputState::new(window, cx).min(1.).max(bound.most as f64).step(1.)));
        let guide = cx.new(|cx| TextareaState::new(window, cx).auto_grow(8, 24));
        let mut subscriptions = vec![cx.subscribe(&guide, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })];
        subscriptions.extend(bounds.iter().enumerate().map(|(at, field)| {
            cx.subscribe_in(field, window, move |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.number_typed(at, window, cx),
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_number(at, true, window, cx),
                InputEvent::Focus => {}
            })
        }));
        let mut panel = UltracodePanel {
            core: None,
            known: Known::default(),
            saving: None,
            reading: None,
            bounds,
            resting: [None, None],
            guide,
            guide_open: false,
            editor: None,
            models: Default::default(),
            place,
            shown: false,
            focus: cx.focus_handle(),
            refocus: true,
            error: None,
            _subscriptions: subscriptions,
        };
        panel.set_core(core, window, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        (self.saving, self.reading, self.resting) = (None, None, [None, None]);
        self.known.relink();
        if let Some(editor) = &mut self.editor {
            editor.saving = false;
            editor.scope.update(cx, |scope, cx| scope.set_core(self.core.clone(), cx));
        }
        self.read(window, cx);
        cx.notify();
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.scope.update(cx, |scope, cx| scope.set_models(models.clone(), names.clone(), cx));
        }
        self.models = (models, names);
    }

    /// The page is shown again. A read that failed is tried anew.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        (self.shown, self.refocus) = (true, true);
        cx.notify();
    }

    /// Reads the section anew. While a change is being saved, its answer says how it stands.
    pub fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.as_ref().filter(|_| self.known.waiting.is_empty()) else { return };
        let asked = core.spawn(Core::ultracode_settings(core.client.clone()));
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                match answer {
                    Some(Ok(section)) => {
                        panel.error.take_if(|(what, _)| *what == UNREAD);
                        panel.take(section, window, cx);
                    }
                    Some(Err(error)) => {
                        log::warn!("reading the settings of ultracode: {error}");
                        panel.error = Some((UNREAD, error_text(&error).into()));
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    /// Takes the section as the core has it now. What was typed and not saved stays in its field.
    fn take(&mut self, section: Value, window: &mut Window, cx: &mut Context<Self>) {
        let (guide, numbers) = (self.guide.read(cx).value(), self.bounds.each_ref().map(|field| field.read(cx).value()));
        let (guide, numbers) = self.known.take(section, &guide, numbers.each_ref().map(|number| number.as_ref()));
        if !guide {
            self.show_guide(window, cx);
        }
        for at in [0, 1] {
            if !numbers[at] {
                self.show_number(at, window, cx);
            } else if self.resting[at].is_none() {
                // The hand rested while there was no core to save it.
                self.number_typed(at, window, cx);
            }
        }
    }

    fn change(&mut self, change: Change, closes: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready() {
            return;
        }
        (self.reading, self.error) = (None, None);
        self.known.waiting.push_back((change, closes));
        if self.known.waiting.len() == 1 {
            self.save_next(window, cx);
        }
        cx.notify();
    }

    fn save_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some((change, closes))) = (&self.core, self.known.waiting.front().cloned()) else { return };
        let writing = core.spawn(Core::change_ultracode(core.client.clone(), change));
        self.saving = Some(cx.spawn_in(window, async move |this, cx| {
            let Some(answer) = writing.await else { return };
            let _ = this.update_in(cx, |panel, window, cx| {
                if let Some(editor) = panel.editor.as_mut().filter(|_| closes) {
                    editor.saving = false;
                }
                match answer {
                    Ok(section) => {
                        let saved = panel.known.waiting.pop_front();
                        panel.take(section, window, cx);
                        if saved.is_some_and(|(change, _)| change.refills(&panel.guide.read(cx).value())) {
                            panel.show_guide(window, cx);
                        }
                        if closes {
                            panel.leave();
                        }
                    }
                    Err(error) => {
                        log::warn!("writing the settings of ultracode: {error}");
                        panel.error = Some(("The setting could not be saved.", error_text(&error).into()));
                        // A number goes back to what holds. A text stays as it was typed, to be saved again.
                        let number = panel.known.waiting.pop_front().and_then(|(change, _)| match change {
                            Change::Set(key, _) => BOUNDS.iter().position(|bound| bound.key == key),
                            _ => None,
                        });
                        if let Some(at) = number {
                            panel.show_number(at, window, cx);
                        }
                    }
                }
                panel.save_next(window, cx);
                if panel.known.waiting.is_empty() {
                    panel.read(window, cx);
                }
                cx.notify();
            });
        }));
    }

    // ── the numbers ──

    /// The field holds another number than the section.
    fn number_unsaved(&self, at: usize, cx: &App) -> bool {
        self.known.number_typed(at, &self.bounds[at].read(cx).value())
    }

    fn show_number(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(number) = self.known.number(at).map(|number| number.to_string()) else { return };
        self.bounds[at].update(cx, |field, cx| {
            if field.value() != number.as_str() {
                field.set_value(number, window, cx);
            }
        });
    }

    fn number_typed(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.resting[at] = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(RESTS).await;
            let _ = this.update_in(cx, |panel, window, cx| panel.save_number(at, false, window, cx));
        }));
    }

    /// Saves what the field holds. When the person is `done` with it, it shows the number that holds.
    fn save_number(&mut self, at: usize, done: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.resting[at] = None;
        let number = BOUNDS[at].typed(&self.bounds[at].read(cx).value());
        if let Some(number) = number.filter(|_| self.number_unsaved(at, cx)) {
            if !self.ready() {
                // It stays in its field until there is a core again.
                return;
            }
            self.change(Change::Set(BOUNDS[at].key, json!(number)), false, window, cx);
        }
        if done {
            self.show_number(at, window, cx);
        }
    }

    // ── the guide ──

    fn guide_typed(&self, cx: &App) -> bool {
        self.known.guide_typed(&self.guide.read(cx).value())
    }

    /// Puts the guide that holds into its field.
    fn show_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.known.guide();
        self.guide.update(cx, |field, cx| {
            if field.value() != text.as_str() {
                field.set_value(text, window, cx);
            }
        });
        cx.notify();
    }

    fn save_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = guide_value(&self.guide.read(cx).value());
        self.change(Change::Set("guide", value), false, window, cx);
    }

    fn ask_reset_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: t(cx, "Reset to default?"),
            about: t(cx, "Your guide is deleted, and Coy's own takes its place."),
            confirm: t(cx, "Reset"),
            look: ButtonVariant::Danger,
        };
        let panel = cx.entity().downgrade();
        ask(question, window, cx, move |window, cx| {
            let _ = panel.update(cx, |panel, cx| {
                panel.change(Change::Set("guide", Value::Null), false, window, cx);
                panel.show_guide(window, cx);
            });
        });
    }

    // ── a directive ──

    fn open(&mut self, was: Option<Value>, window: &mut Window, cx: &mut Context<Self>) {
        let directive = was.as_ref().map(Directive::read).unwrap_or_default();
        let hint = t(cx, "For example: have a second agent check every finding.");
        let text = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(5, 24).placeholder(hint);
            state.set_value(directive.text, window, cx);
            state
        });
        let scope = cx.new(|cx| ScopeFields::new(directive.scope, self.core.clone(), self.models.clone(), window, cx).last());
        let subscriptions = [
            cx.subscribe(&text, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.observe(&scope, |_, _, cx| cx.notify()),
            cx.subscribe(&scope, |_, _, event: &PickerEvent, cx| match event {
                PickerEvent::Opened => cx.emit(PickerEvent::Opened),
                PickerEvent::Providers => cx.emit(PickerEvent::Providers),
                PickerEvent::Picked(_) | PickerEvent::Default(_) => {}
            }),
        ];
        text.update(cx, |text, cx| text.focus(window, cx));
        self.error = None;
        self.place.open();
        self.editor = Some(Editor { was, id: new_id(), text, scope, confirmed: false, saving: false, _subscriptions: subscriptions });
        // The form says which of the person's models the text is for.
        cx.emit(PickerEvent::Opened);
        cx.notify();
    }

    /// Back to the list, where it was.
    fn leave(&mut self) {
        if self.editor.take().is_some() {
            self.place.close();
            self.refocus = true;
        }
    }

    /// Goes back to the list, and asks first when something typed would be lost.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_ref().filter(|editor| !editor.saving) else { return };
        let close = |panel: &mut Self, cx: &mut Context<Self>| {
            panel.leave();
            panel.error = None;
            cx.notify();
        };
        if !editor.typed(cx) {
            return close(self, cx);
        }
        let about = t(cx, "What you typed is not saved, and will be lost.");
        let question = Question { title: t(cx, "Discard your changes?"), about, confirm: t(cx, "Discard"), look: ButtonVariant::Danger };
        let panel = cx.entity().downgrade();
        ask(question, window, cx, move |_, cx| {
            let _ = panel.update(cx, close);
        });
    }

    fn save_directive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_mut().filter(|editor| !editor.saving) else { return };
        editor.saving = true;
        let (was, now) = (editor.was.clone(), editor.draft(cx).write(editor.was.as_ref(), &editor.id));
        self.change(Change::Keep { was, now }, true, window, cx);
    }

    fn ask_delete(&mut self, was: Value, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: t(cx, "Delete directive?"),
            about: t(cx, "The model no longer gets this text. You cannot bring it back."),
            confirm: t(cx, "Delete"),
            look: ButtonVariant::Danger,
        };
        let panel = cx.entity().downgrade();
        ask(question, window, cx, move |window, cx| {
            let _ = panel.update(cx, |panel, cx| {
                if let Some(editor) = panel.editor.as_mut().filter(|editor| !editor.saving) {
                    editor.saving = true;
                    panel.change(Change::Delete(was), true, window, cx);
                }
            });
        });
    }

    // ── what is on the page ──

    fn ready(&self) -> bool {
        self.core.is_some() && self.known.held.is_some()
    }

    fn switches(&self, section: &Value, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let rows = SWITCHES.iter().enumerate().map(|(at, setting)| {
            let (key, _, title, help) = *setting;
            let switch = Switch::new(key).checked(is_on(section, setting)).disabled(!self.ready());
            let switch = switch.on_click(cx.listener(move |this, on: &bool, window, cx| this.change(Change::Set(key, json!(on)), false, window, cx)));
            widgets::setting(t(cx, title), Some(t(cx, help)), switch, at + 1 == SWITCHES.len(), app)
        });
        let rows = rows.collect();
        widgets::card(rows, app)
    }

    fn limits(&self, app: &AppTheme, cx: &App) -> Div {
        let rows = BOUNDS.iter().enumerate().map(|(at, bound)| {
            let help = t_with(cx, bound.help, &[("most", Arg::Int(bound.most as i64))]);
            let field = NumberInput::new(&self.bounds[at]).small().h(px(28.)).disabled(!self.ready()).accessibility_label(t(cx, bound.title));
            widgets::setting(t(cx, bound.title), Some(help), h_flex().w(px(128.)).child(field), at + 1 == BOUNDS.len(), app)
        });
        let rows = rows.collect();
        widgets::group(t(cx, "Limits"), None, rows, app)
    }

    /// The title of a group with a line under it, and what can be done at its right.
    fn head(&self, title: SharedString, help: SharedString, more: Vec<AnyElement>, app: &AppTheme) -> Div {
        let title = div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(title);
        let copy = v_flex().flex_1().min_w_0().gap(px(4.)).child(title).child(widgets::muted(help, app));
        h_flex().w_full().min_h(px(28.)).gap(px(24.)).child(copy).child(h_flex().flex_none().gap(px(8.)).children(more))
    }

    /// The guide, folded away: few will ever change it.
    fn guide(&self, section: &Value, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let (typed, own) = (self.guide_typed(cx), guide(section).is_some());
        // A text that was typed and not saved is not folded away.
        let open = self.guide_open || typed;
        let ring = app.border_strong;
        let title = h_flex()
            .id("guide-fold")
            .px(px(4.))
            .ml(px(-5.))
            .gap(px(6.))
            .h(px(24.))
            .rounded(app.radius_md)
            .border_1()
            .border_color(transparent_black())
            .tab_index(0)
            .focus_visible(move |style| style.border_color(ring))
            .cursor_pointer()
            .text_size(app.font_body)
            .line_height(app.line_ui)
            .font_weight(fonts::TITLE)
            .text_color(app.text)
            .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(px(14.)).text_color(app.icon_muted))
            .child(t(cx, "Guide"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.guide_open = !open;
                cx.notify();
            }));
        let modified = own.then(|| widgets::pill(t(cx, "Modified"), Tone::Neutral, app));
        let help = t(cx, "Teaches the model how to write these scripts. Claude models know it already and do not get this text.");
        let buttons = typed.then(|| {
            let discard = widgets::button("discard-guide", t(cx, "Discard"), Look::Plain, true, app)
                .on_click(cx.listener(|this, _, window, cx| this.show_guide(window, cx)));
            let ready = self.ready();
            let save = widgets::button("save-guide", t(cx, "Save"), Look::Primary, ready, app)
                .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.save_guide(window, cx))));
            h_flex().flex_none().gap(px(8.)).child(discard).child(save)
        });
        let copy = v_flex().flex_1().min_w_0().gap(px(4.)).child(h_flex().gap(px(8.)).child(title).children(modified)).child(widgets::muted(help, app));
        let head = h_flex().w_full().min_h(px(28.)).gap(px(24.)).child(copy).children(buttons);
        let text = open.then(|| {
            // Below the text: beside the title it would come up under the pointer that has just pressed Save.
            let ready = self.ready();
            let reset = own.then(|| {
                let reset = widgets::button("reset-guide", t(cx, "Reset to defaults"), Look::Plain, ready, app);
                h_flex().child(reset.when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.ask_reset_guide(window, cx)))))
            });
            let plate = widgets::text_plate("guide", &self.guide, app).bg(app.bg_layer_1).rounded(app.radius_lg).border_color(app.border_muted).py(px(10.));
            v_flex().w_full().gap(px(12.)).child(plate).children(reset)
        });
        v_flex().w_full().gap(px(12.)).child(head).children(text)
    }

    fn directives(&self, section: &Value, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let ready = self.ready();
        let add = widgets::button("add-directive", t(cx, "Add directive"), Look::Primary, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.open(None, window, cx))));
        let help = t(cx, "Your own instructions for the model that writes the scripts. The agents of a script do not get them.");
        let head = self.head(t(cx, "Directives"), help, vec![add.into_any_element()], app);
        let entries = directives(section);
        let none = match (ready, self.core.is_some()) {
            (true, _) => "No directives added yet.",
            (false, true) => "Loading…",
            (false, false) => "Not connected",
        };
        let rows = if entries.is_empty() {
            vec![div().w_full().py(px(20.)).child(widgets::muted(t(cx, none), app)).into_any_element()]
        } else {
            entries.iter().enumerate().map(|(at, entry)| self.row(at, entry, at + 1 == entries.len(), app, cx)).collect()
        };
        let when = t(cx, "A change to the guide or a directive applies from the next message.");
        v_flex().w_full().gap(px(12.)).child(head).child(widgets::card(rows, app)).child(widgets::muted(when, app).px(px(4.)))
    }

    /// A directive: the start of its text, whom it is for, and its switch.
    fn row(&self, at: usize, entry: &Value, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let directive = Directive::read(entry);
        let start = directive.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let text = div().w_full().text_size(app.font_ui).line_height(app.line_ui).line_clamp(2).text_ellipsis();
        let text = text.text_color(if directive.enabled { app.text } else { app.text_muted }).child(start);
        let broken = directive.broken.then(|| widgets::pill(t(cx, "Unavailable"), Tone::Warning, app));
        let whom = (!directive.broken).then(|| widgets::muted(directive.scope.words(&cx.global::<I18n>().0), app).min_w_0().truncate());
        let ready = self.ready();
        let was = entry.clone();
        let edit = widgets::button(("edit-directive", at), t(cx, "Edit"), Look::Plain, ready, app)
            .when(ready, |button| button.on_click(cx.listener(move |this, _, window, cx| this.open(Some(was.clone()), window, cx))));
        let was = entry.clone();
        let switch = (!directive.broken).then(|| {
            Switch::new(("directive-on", at)).checked(directive.enabled).disabled(!ready).on_click(cx.listener(move |this, on: &bool, window, cx| {
                let now = Directive { enabled: *on, ..directive.clone() }.write(Some(&was), &new_id());
                this.change(Change::Keep { was: Some(was.clone()), now }, false, window, cx);
            }))
        });
        h_flex()
            .w_full()
            .items_start()
            .py(px(12.))
            .gap(px(16.))
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(v_flex().flex_1().min_w_0().pt(px(4.)).gap(px(4.)).child(text).child(h_flex().min_w_0().gap(px(8.)).children(broken).children(whom)))
            .child(h_flex().flex_none().min_h(px(28.)).gap(px(12.)).child(edit).children(switch))
            .into_any_element()
    }

    /// The title over the fields, with what can be done beside it: the fields may be longer than the window.
    fn editor_head(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let idle = !editor.saving;
        let ready = idle && self.ready();
        let can_save = ready && !editor.draft(cx).text.is_empty() && !editor.asks(cx);
        let title = t(cx, if editor.was.is_some() { "Edit directive" } else { "Add directive" });
        let title = div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(title);
        let delete = editor.was.clone().map(|was| {
            widgets::button("delete-directive", t(cx, "Delete"), Look::Danger, ready, app)
                .when(ready, |button| button.on_click(cx.listener(move |this, _, window, cx| this.ask_delete(was.clone(), window, cx))))
        });
        let cancel = widgets::button("cancel-directive", t(cx, "Cancel"), Look::Plain, idle, app)
            .when(idle, |button| button.on_click(cx.listener(|this, _, window, cx| this.back(window, cx))));
        let save = widgets::button("save-directive", t(cx, "Save"), Look::Primary, can_save, app)
            .when(can_save, |button| button.on_click(cx.listener(|this, _, window, cx| this.save_directive(window, cx))));
        h_flex().w_full().gap(px(8.)).child(title.flex_1()).children(delete).child(cancel).child(save)
    }

    /// Says that the choice of models could not be read, over the fields that ask for it. The button takes it as the fields show it.
    fn unclear(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        // Of two choices one may have been read. The button names no models: they stand below it, and may be many.
        let all = editor.scope.read(cx).scope(cx) == Scope::default();
        let take = t(cx, if all { "Apply to all models" } else { "Confirm" });
        let take = widgets::button("take-scope", take, Look::Plain, true, app).on_click(cx.listener(|this, _, _, cx| {
            if let Some(editor) = &mut this.editor {
                (editor.confirmed, this.refocus) = (true, true);
            }
            cx.notify();
        }));
        let told = Told { line: t(cx, "The models this directive is for cannot be read. Choose them again below.").into(), ..Told::default() };
        widgets::told(&told, app).items_center().py(px(10.)).border_b_1().border_color(app.border_muted).child(take)
    }

    fn editor(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let text = widgets::section(t(cx, "Text"), None, false, app).child(widgets::text_plate("directive-text", &editor.text, app));
        let unclear = editor.asks(cx).then(|| self.unclear(editor, app, cx).into_any_element());
        let scope = editor.scope.clone().into_any_element();
        widgets::card([Some(text.into_any_element()), unclear, Some(scope)].into_iter().flatten().collect(), app)
    }
}

impl Render for UltracodePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.shown) {
            self.read(window, cx);
        }
        self.place.drawn();
        if std::mem::take(&mut self.refocus) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let app = AppTheme::global(cx).clone();
        let error = self.error.clone().map(|(what, detail)| widgets::error_notice(t(cx, what), Some(detail), &app));
        let page = v_flex().track_focus(&self.focus).w_full().gap(px(16.)).on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if this.editor.is_some() && event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                cx.stop_propagation();
                this.back(window, cx);
            }
        }));
        if let Some(editor) = &self.editor {
            return page.child(self.editor_head(editor, &app, cx)).children(error).child(self.editor(editor, &app, cx));
        }
        let section = self.known.section().unwrap_or_default();
        let about = t(cx, "With ultracode the model can hand a large task to many agents that work at the same time: it writes a script, and Coy runs it.");
        let cost = t(cx, "Every agent uses tokens. A run with a hundred agents costs about as much as a hundred tasks.");
        let intro = v_flex().w_full().gap(px(6.)).child(widgets::muted(about, &app)).child(widgets::muted(cost, &app).text_color(app.text_soft));
        page.gap(px(24.))
            .child(intro)
            .children(error)
            .child(self.switches(&section, &app, cx))
            .child(self.limits(&app, cx))
            .child(self.guide(&section, &app, cx))
            .child(self.directives(&section, &app, cx))
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use mixdog_protocol::ultracode::GUIDE;
    use serde_json::{Value, json};

    use super::{BOUNDS, Change, Directive, Known, SWITCHES, UNREAD, directives, guide, guide_value, is_on};
    use crate::model_scope::Scope;
    use crate::settings::Category;

    #[test]
    fn a_section_reads_as_the_core_reads_it() {
        for nothing in [json!({}), json!({ "newTasks": "yes", "word": 1, "atOnce": 17, "agents": 0, "guide": " ", "directives": "none" })] {
            assert_eq!(SWITCHES.map(|switch| is_on(&nothing, &switch)), [false, true]);
            assert_eq!(BOUNDS.map(|bound| bound.of(&nothing)), [8, 1_000]);
            assert_eq!(guide(&nothing), None);
            assert!(directives(&nothing).is_empty());
        }
        let some = json!({ "newTasks": true, "word": false, "atOnce": 16, "agents": 40, "guide": " Mine. " });
        assert_eq!(SWITCHES.map(|switch| is_on(&some, &switch)), [true, false]);
        assert_eq!((BOUNDS.map(|bound| bound.of(&some)), guide(&some)), ([16, 40], Some("Mine.")));
    }

    #[test]
    fn a_number_that_is_typed_becomes_one_that_the_core_takes() {
        let [at_once, agents] = BOUNDS;
        assert_eq!([at_once.typed("4"), at_once.typed(" 17 "), at_once.typed("0")], [Some(4), Some(16), Some(1)]);
        assert_eq!([agents.typed("5000"), agents.typed(""), agents.typed("-3"), agents.typed("many")], [Some(1_000), None, None, None]);
    }

    #[test]
    fn coys_guide_is_shown_and_not_stored() {
        assert_eq!(guide_value(GUIDE), Value::Null);
        assert_eq!(guide_value(&format!("\n{}\n", GUIDE.trim())), Value::Null);
        assert_eq!(guide_value("  \n"), Value::Null, "an empty one brings Coy's back");
        assert_eq!(guide_value(" Write short scripts. "), json!("Write short scripts."));
    }

    #[test]
    fn a_change_leaves_the_rest_of_the_section_as_it_is() {
        let section = json!({ "newTasks": true, "later": { "x": 1 }, "directives": [{ "id": "d1", "text": "One" }, 7] });
        let next = Change::Set("atOnce", json!(4)).on(section);
        assert_eq!(next, json!({ "newTasks": true, "atOnce": 4, "later": { "x": 1 }, "directives": [{ "id": "d1", "text": "One" }, 7] }));
        assert_eq!(Change::Set("word", json!(false)).on(Value::Null), json!({ "word": false }));
    }

    #[test]
    fn a_directive_is_known_by_its_id_and_without_one_by_what_it_says() {
        let entry = |id: &str, text: &str| json!({ "id": id, "text": text });
        let bare = json!({ "text": "By hand" });
        let section = json!({ "directives": [entry("d1", "One"), bare, entry("d4", "Four")] });
        // It was changed elsewhere since the page read it.
        let next = Change::Keep { was: Some(entry("d1", "Old")), now: entry("d1", "New") }.on(section.clone());
        assert_eq!(next["directives"][0], entry("d1", "New"));
        let next = Change::Keep { was: Some(bare.clone()), now: entry("d2", "Changed") }.on(section.clone());
        assert_eq!(next["directives"][1], entry("d2", "Changed"), "it has an id from now on");
        // The core has saved it, and its answer was lost: the second try makes no second one.
        for was in [None, Some(bare.clone())] {
            let first = Change::Keep { was: was.clone(), now: entry("d5", "Another") }.on(section.clone());
            let again = Change::Keep { was, now: entry("d5", "Another, better") }.on(first.clone());
            assert_eq!(directives(&again).len(), directives(&first).len());
            assert!(directives(&again).contains(&entry("d5", "Another, better")));
        }
        // It was deleted elsewhere: what the person has written is not lost.
        let next = Change::Keep { was: Some(entry("d9", "Gone")), now: entry("d9", "Kept") }.on(section.clone());
        assert_eq!(directives(&next).len(), 4);
        let next = Change::Delete(bare).on(section.clone());
        assert_eq!(next["directives"], json!([entry("d1", "One"), entry("d4", "Four")]));
        assert_eq!(Change::Delete(entry("d9", "Gone")).on(section.clone()), section);
        assert_eq!(Change::Delete(json!({ "text": "Not there" })).on(section.clone()), section, "two without an id are not the same");
    }

    #[test]
    fn a_directive_goes_back_with_what_the_page_does_not_know() {
        let entry = json!({ "id": "d1", "text": " Check twice. ", "enabled": true, "families": ["gpt", " "], "models": [], "note": "x" });
        let directive = Directive::read(&entry);
        assert_eq!((directive.text.as_str(), directive.enabled, directive.broken), ("Check twice.", true, false));
        assert_eq!(directive.scope, Scope { families: Some(vec!["gpt".into()]), ..Scope::default() }, "an empty list is for every model");
        let off = Directive { enabled: false, ..directive }.write(Some(&entry), "d2");
        assert_eq!(off, json!({ "id": "d1", "text": "Check twice.", "enabled": false, "families": ["gpt"], "models": [], "note": "x" }));
        let new = Directive { text: "New".into(), enabled: true, ..Directive::default() }.write(None, "d2");
        assert_eq!(new, json!({ "id": "d2", "text": "New", "enabled": true, "families": [], "models": [] }));
        assert!(Directive::read(&json!({ "text": "Only a text" })).enabled);
    }

    #[test]
    fn a_directive_that_the_core_leaves_out_is_shown_as_such() {
        let saved = |entry: &Value| Directive { text: "a".into(), ..Directive::read(entry) }.write(Some(entry), "d2");
        for entry in [json!(7), json!({ "text": " " }), json!({ "text": "a", "enabled": "no" }), json!({ "text": "a", "families": "gpt" })] {
            assert!(Directive::read(&entry).broken, "{entry}");
            assert!(!Directive::read(&saved(&entry)).broken, "saved, it is well: {entry}");
        }
        assert_eq!(saved(&json!({ "text": "a", "families": "gpt" }))["families"], json!(["gpt"]));
        assert_eq!(saved(&json!({ "text": "a", "enabled": "no" }))["enabled"], false, "saving it does not turn on what the core left out");
    }

    /// The core leaves such a directive out. Saved without its choice of models, it would go to every one.
    #[test]
    fn a_choice_of_models_that_does_not_read_is_never_taken_for_all_of_them() {
        let read = |families: Value, models: Value| Directive::read(&json!({ "text": "a", "families": families, "models": models }));
        let names = |names: &[&str]| Some(names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>());
        // What can be read of it is taken.
        for (families, models, scope) in [
            (json!("gpt"), Value::Null, Scope { families: names(&["gpt"]), ..Scope::default() }),
            (json!("gpt, claude"), json!([]), Scope { families: names(&["gpt", "claude"]), ..Scope::default() }),
            (Value::Null, json!([1, "gpt-5*", null]), Scope { models: names(&["gpt-5*"]), ..Scope::default() }),
        ] {
            let directive = read(families, models);
            assert!(directive.broken && !directive.asks(&directive.scope), "{directive:?}");
            assert_eq!(directive.scope, scope);
        }
        // Else the person is asked, until the form holds another choice.
        for (families, models) in [(json!(7), Value::Null), (json!({ "gpt": true }), json!(["gpt-5*"])), (json!([]), json!([1])), (json!(""), Value::Null)] {
            let directive = read(families, models);
            assert!(directive.broken && directive.asks(&directive.scope), "{directive:?}");
            assert!(!directive.asks(&Scope { families: names(&["gpt"]), ..directive.scope.clone() }));
        }
        // An empty list is a choice too: that of every model.
        for (families, models) in [(Value::Null, Value::Null), (json!([]), json!([" "])), (json!(["gpt"]), json!([]))] {
            let directive = read(families, models);
            assert!(!directive.broken && !directive.asks(&directive.scope), "{directive:?}");
        }
    }

    #[test]
    fn what_was_typed_outlives_the_link_to_the_core() {
        let mut known = Known::default();
        let coys = GUIDE.trim();
        assert_eq!(known.take(json!({}), "", ["", ""]), (false, [false; 2]), "nothing was typed yet, and the fields are filled");
        assert!(!known.guide_typed(coys) && known.guide_typed("Mine"));
        // The core ends, the person connects again, and the section is read anew.
        known.relink();
        assert!(known.guide_typed("Mine"), "it can still be discarded");
        known.relink();
        assert_eq!(known.take(json!({ "atOnce": 4 }), "Mine", ["12", "1000"]), (true, [true, false]));
        assert_eq!((known.number(0), known.guide_typed("Mine")), (Some(4), true));
        // What was not typed in follows the core.
        known.relink();
        assert_eq!(known.take(json!({ "guide": "Another's" }), coys, ["4", "1000"]), (false, [false; 2]));
        assert_eq!(known.guide(), "Another's");
        // A text that was written before anything could be read is one as well.
        assert!(Known::default().guide_typed("Mine") && !Known::default().guide_typed(""));
    }

    #[test]
    fn an_emptied_guide_stays_empty_until_it_is_saved() {
        let mut known = Known::default();
        known.take(json!({}), "", ["", ""]);
        assert!(known.guide_typed(""), "it can be discarded");
        let switched = Change::Set("newTasks", json!(true));
        assert!(!switched.refills(""));
        assert!(known.take(switched.on(json!({})), "", ["8", "1000"]).0, "a change of something else leaves it alone");
        // Saved without a text, it is Coy's again. What was typed since stays.
        let saved = Change::Set("guide", guide_value(" "));
        assert!(saved.refills("\n") && !saved.refills("Mine"));
        // One was saved, and another is being written when the answer comes.
        let first = Change::Set("guide", guide_value("First"));
        known.waiting.push_back((first.clone(), false));
        assert!(!known.guide_typed("First") && known.guide_typed("Second"));
        known.waiting.pop_front();
        assert!(known.take(first.on(json!({})), "Second", ["8", "1000"]).0 && !first.refills("Second"));
        assert!(!known.guide_typed("First") && known.guide_typed("Second"));
    }

    #[test]
    fn the_page_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let tables = SWITCHES.iter().flat_map(|(_, _, title, help)| [*title, *help]).chain(BOUNDS.iter().flat_map(|bound| [bound.title, bound.help]));
        let rest = [
            Category::Ultracode.label(),
            "No directives added yet.",
            "Loading…",
            "Not connected",
            "Add directive",
            "Edit directive",
            "The models this directive is for cannot be read. Choose them again below.",
            "Apply to all models",
            "Confirm",
            UNREAD,
            "The setting could not be saved.",
        ];
        for text in tables.chain(rest) {
            assert_ne!(ko.t(text), text);
        }
    }
}
