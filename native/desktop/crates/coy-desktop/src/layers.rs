//! Settings, Instructions, Model instructions (ADR 0011, docs/prompt-layers.md): the person's own texts that follow Coy's instructions, for
//! some models. Each is a Markdown file in the core's `prompt-layers` folder. The core reads, orders, saves and
//! matches them; this page shows what it answers. A skill can stand in the place of the text, plugins can be for these models alone
//! (ADR 0046), and Coy's own instructions can be switched for them. A text that names no model is for every one: it stands among the
//! global instructions (`base_instructions.rs`), which has a panel of its own for these.

use coy_presentation::settings::words as settings_words;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::ClientError;
use serde_json::{Value, json};

use coy_i18n::Arg;

use crate::account::error_text;
use crate::allotment::{FROM_WHEN, Line};
use crate::confirm::{Question, ask};
use crate::connection::Core;
use crate::extensions::call;
use crate::fonts;
use crate::model_picker::{Models, Names, PickerEvent};
use crate::model_scope::{ScopeFields, ScopeWords};
use crate::plugins::Plugin;
use crate::provider_model::Tone;
use crate::skills::{Skill, SkillWords, SourceTitle};
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};

use coy_presentation::settings::files::{Base, Held};
use coy_presentation::settings::layers::Layer;

/// The skills and the plugins that there are.
#[derive(Default)]
struct There {
    skills: Vec<Skill>,
    plugins: Vec<Plugin>,
}

impl There {
    fn skill(&self, key: &str) -> Option<&Skill> {
        // A hand may have written the name alone.
        self.skills.iter().find(|skill| skill.key == key).or_else(|| self.skills.iter().find(|skill| skill.name == key))
    }

    fn plugin(&self, id: &str) -> Option<&Plugin> {
        self.plugins.iter().find(|plugin| plugin.id == id)
    }
}

/// A skill in the list to choose from, with where it comes from.
#[derive(Clone)]
struct Offered {
    key: String,
    name: SharedString,
    from: SharedString,
}

impl SelectItem for Offered {
    type Value = String;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let app = AppTheme::global(cx);
        let from = div().min_w_0().truncate().text_size(app.font_meta).text_color(app.text_muted).child(self.from.clone());
        h_flex().w_full().min_w_0().gap(px(10.)).child(div().flex_none().child(self.name.clone())).child(from)
    }

    fn value(&self) -> &String {
        &self.key
    }

    fn matches(&self, typed: &str) -> bool {
        let typed = typed.trim().to_lowercase();
        [&self.name, &self.from].iter().any(|text| text.to_lowercase().contains(&typed))
    }
}

/// The text that is being written.
struct Editor {
    /// What it was; `None` for a new one.
    previous: Option<Layer>,
    name: Entity<InputState>,
    /// `None` for one that every model gets.
    scope: Option<Entity<ScopeFields>>,
    body: Entity<TextareaState>,
    /// A skill stands in the place of the text, and which one.
    is_skill: bool,
    skill: Option<String>,
    choice: Entity<SelectState<SearchableVec<Offered>>>,
    /// The ids of the plugins that are for these models alone.
    plugins: Vec<String>,
    /// The base instructions that are switched for these models, on and off.
    switched: [Vec<String>; 2],
    /// The switches of the base instructions are on the page.
    unfolded: bool,
    _subscriptions: Vec<Subscription>,
}

impl Editor {
    /// What the fields hold.
    fn layer(&self, cx: &App) -> Layer {
        let previous = self.previous.as_ref();
        Layer {
            id: self.name.read(cx).value().trim().to_owned(),
            enabled: previous.is_none_or(|layer| layer.enabled),
            scope: self.scope.as_ref().map(|scope| scope.read(cx).scope(cx)).unwrap_or_default(),
            body: self.body.read(cx).value().trim().to_owned(),
            skill: self.skill.clone().filter(|_| self.is_skill),
            plugins: self.plugins.clone(),
            can_bring: true,
            base_on: self.switched[0].clone(),
            base_off: self.switched[1].clone(),
            can_switch: true,
            revision: Value::Null,
            problem: None,
        }
    }

    /// Something was typed or chosen that is not saved.
    fn changed(&self, cx: &App) -> bool {
        let now = self.layer(cx);
        match &self.previous {
            Some(held) => now.input(None) != held.input(None),
            None => !now.id.is_empty() || now.has_content(),
        }
    }
}

fn count_changed(count: usize, cx: &App) -> SharedString {
    t_with(cx, settings_words::COUNT_CHANGED, &[("count", Arg::Int(count as i64))])
}

pub struct LayersPanel {
    core: Option<Core>,
    /// It has the texts that every model gets, and its list stands among the global instructions.
    general: bool,
    /// `None` until the core has listed them.
    layers: Option<Vec<Layer>>,
    /// Coy's instructions and the person's own that every model gets, in the groups of their page.
    base: [Vec<Base>; 3],
    folder: Option<std::path::PathBuf>,
    models: (Models, Names),
    /// `None` until the core has listed them.
    there: Option<There>,
    editor: Option<Editor>,
    saving: bool,
    error: Option<(SharedString, Option<SharedString>)>,
}

/// What the page asks of the window: the models, and the way to the providers.
impl EventEmitter<PickerEvent> for LayersPanel {}

impl LayersPanel {
    pub fn new(core: Option<Core>, general: bool, cx: &mut Context<Self>) -> Self {
        let mut panel = LayersPanel {
            core: None,
            general,
            layers: None,
            base: Default::default(),
            folder: None,
            models: Default::default(),
            there: None,
            editor: None,
            saving: false,
            error: None,
        };
        panel.set_core(core, cx);
        panel
    }

    pub fn layers(&self) -> &[Layer] {
        self.layers.as_deref().unwrap_or_default()
    }

    pub fn is_editing(&self) -> bool {
        self.editor.is_some()
    }

    /// The open text holds something that is not saved.
    pub fn typed(&self, cx: &App) -> bool {
        self.editor.as_ref().is_some_and(|editor| editor.changed(cx))
    }

    /// A change can be made now.
    pub fn is_ready(&self) -> bool {
        self.core.is_some() && !self.saving
    }

    /// What went wrong with the last change, and the core's words for it.
    pub fn error(&self) -> Option<&(SharedString, Option<SharedString>)> {
        self.error.as_ref()
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        if let Some(scope) = self.editor.as_ref().and_then(|editor| editor.scope.as_ref()) {
            scope.update(cx, |scope, cx| scope.set_core(self.core.clone(), cx));
        }
        self.read(cx);
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        if let Some(scope) = self.editor.as_ref().and_then(|editor| editor.scope.as_ref()) {
            scope.update(cx, |scope, cx| scope.set_models(models.clone(), names.clone(), cx));
        }
        self.models = (models, names);
        cx.notify();
    }

    /// Reads the texts anew. The one that is being written stays as it is typed.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else {
            self.layers = None;
            return cx.notify();
        };
        let client = core.client.clone();
        let general = self.general;
        let asked = core.spawn(async move {
            let layers = Core::prompt_layers(client.clone()).await;
            // They can be switched for some models only.
            let base = if general { None } else { Some(Core::base_instructions(client.clone()).await) };
            let skills = call(client.clone(), "skills/skillsStatus", json!({})).await;
            let plugins = call(client, "plugins/pluginsStatus", json!({})).await;
            // Without them the page still has the texts.
            let there = skills.and_then(|skills| Ok(There { skills: Skill::list(&skills), plugins: Plugin::list(&plugins?) }));
            (layers, (there, base))
        });
        cx.spawn(async move |this, cx| {
            let (answer, more) = asked.await.unzip();
            let (there, base) = more.unzip();
            let _ = this.update(cx, |panel, cx| {
                match there {
                    Some(Ok(there)) => panel.there = Some(there),
                    Some(Err(error)) => log::warn!("reading the skills and plugins: {error}"),
                    None => {}
                }
                match answer {
                    Some(Ok(answer)) => {
                        let read = answer["layers"].as_array().into_iter().flatten().filter_map(Layer::read);
                        let (general, some) = read.partition::<Vec<_>, _>(Layer::is_general);
                        match base.flatten() {
                            Some(Ok(held)) => panel.base = Held { general: general.clone(), ..held }.base(),
                            Some(Err(error)) => log::warn!("reading the base instructions: {error}"),
                            None => {}
                        }
                        panel.layers = Some(if panel.general { general } else { some });
                        panel.folder = answer["folder"].as_str().map(Into::into);
                    }
                    Some(Err(error)) => {
                        log::warn!("reading the instructions: {error}");
                        panel.error = Some((error_text(&error).into(), None));
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Says what went wrong: in Coy's words where the core gives a code for it, else in the core's.
    fn failed(&mut self, error: &ClientError, cx: &App) {
        log::warn!("saving the instructions: {error}");
        let text = error_text(error);
        self.error = Some(match () {
            _ if text.contains("PROMPT_LAYER_EXISTS") => (t(cx, settings_words::THAT_NAME_IS_ALREADY_IN_USE_CHOOSE), None),
            _ if text.contains("INSTRUCTION_FILE_CONFLICT") => (t(cx, settings_words::THE_FILE_CHANGED_ELSEWHERE_WHILE_THIS_EDIT), None),
            _ => (t(cx, settings_words::THE_SETTING_COULD_NOT_BE_SAVED), Some(text.into())),
        });
    }

    pub fn edit(&mut self, layer: Option<Layer>, window: &mut Window, cx: &mut Context<Self>) {
        let (name, body, scope) = layer.as_ref().map(|layer| (layer.id.clone(), layer.body.clone(), layer.scope.clone())).unwrap_or_default();
        let content = if self.general { settings_words::ENTER_INSTRUCTIONS } else { settings_words::ENTER_INSTRUCTIONS_TO_APPLY_TO_THIS_MODEL };
        let (named, content) = (t(cx, settings_words::NAME), t(cx, content));
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name).placeholder(named));
        let scope = (!self.general).then(|| cx.new(|cx| ScopeFields::new(scope, self.core.clone(), self.models.clone(), window, cx).for_some()));
        let body = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(6, 24).placeholder(content);
            state.set_value(body, window, cx);
            state
        });
        let (skill, plugins) = layer.as_ref().map(|layer| (layer.skill.clone(), layer.plugins.clone())).unwrap_or_default();
        let switched = layer.as_ref().map(|layer| [layer.base_on.clone(), layer.base_off.clone()]).unwrap_or_default();
        // A name that a hand wrote is chosen by the key it stands for.
        let skill = skill.map(|held| self.there.as_ref().and_then(|there| there.skill(&held)).map_or(held.clone(), |skill| skill.key.clone()));
        let offered = self.offered(cx);
        let choice = cx.new(|cx| {
            let mut state = SelectState::new(SearchableVec::new(offered), None, window, cx).searchable(true);
            if let Some(key) = &skill {
                state.set_selected_value(key, window, cx);
            }
            state
        });
        let mut subscriptions = vec![
            cx.subscribe(&choice, |panel, _, event: &SelectEvent<SearchableVec<Offered>>, cx| {
                if let (SelectEvent::Confirm(Some(key)), Some(editor)) = (event, &mut panel.editor) {
                    editor.skill = Some(key.clone());
                    cx.notify();
                }
            }),
            cx.subscribe(&name, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify()
                }
            }),
            cx.subscribe(&body, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify()
                }
            }),
        ];
        if let Some(scope) = &scope {
            subscriptions.push(cx.observe(scope, |_, _, cx| cx.notify()));
            subscriptions.push(cx.subscribe(scope, |_, _, event: &PickerEvent, cx| match event {
                PickerEvent::Opened => cx.emit(PickerEvent::Opened),
                PickerEvent::Providers => cx.emit(PickerEvent::Providers),
                PickerEvent::Picked(_) | PickerEvent::Unset | PickerEvent::Default(_) => {}
            }));
            // The list says which of the person's models the text is for.
            cx.emit(PickerEvent::Opened);
        }
        name.update(cx, |name, cx| name.focus(window, cx));
        self.error = None;
        self.editor = Some(Editor {
            previous: layer,
            name,
            scope,
            body,
            is_skill: skill.is_some(),
            skill,
            choice,
            plugins,
            switched,
            unfolded: false,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    /// The skills that can stand in the place of a text. The commands of a plugin are for the person to call.
    fn offered(&self, cx: &App) -> Vec<Offered> {
        let Some(there) = &self.there else { return Vec::new() };
        let skills = there.skills.iter().filter(|skill| !skill.is_command());
        skills.map(|skill| Offered { key: skill.key.clone(), name: skill.name.clone().into(), from: skill.source.title(&there.plugins, cx) }).collect()
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        (self.editor, self.error) = (None, None);
        cx.notify();
    }

    /// Saves `layer` in place of `previous`, and closes the editor when it was written there.
    fn save(&mut self, layer: &Layer, previous: Option<&Layer>, from_editor: bool, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let writing = core.spawn(Core::save_prompt_layer(core.client.clone(), layer.input(previous)));
        self.changed_by(writing, from_editor, cx);
    }

    /// Switches `layer` as a whole.
    pub fn turn(&mut self, layer: &Layer, on: bool, cx: &mut Context<Self>) {
        self.save(&Layer { enabled: on, ..layer.clone() }, Some(layer), false, cx);
    }

    fn delete(&mut self, layer: &Layer, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let deleting = core.spawn(Core::delete_prompt_layer(core.client.clone(), layer.id.clone(), layer.revision.clone()));
        self.changed_by(deleting, true, cx);
    }

    /// Waits for a change and reads the texts anew: a name decides the order, and another program may have written too.
    fn changed_by(&mut self, change: impl Future<Output = Option<Result<(), ClientError>>> + 'static, close: bool, cx: &mut Context<Self>) {
        (self.saving, self.error) = (true, None);
        cx.spawn(async move |this, cx| {
            let answer = change.await;
            let _ = this.update(cx, |panel, cx| {
                panel.saving = false;
                match answer {
                    Some(Err(error)) => panel.failed(&error, cx),
                    Some(Ok(())) if close => panel.editor = None,
                    _ => {}
                }
                panel.read(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn confirm_delete(&mut self, layer: Layer, window: &mut Window, cx: &mut Context<Self>) {
        let about = t_with(cx, settings_words::DELETE_NAME_PERMANENTLY_THIS_CANNOT_BE_UNDONE, &[("name", Arg::Str(&layer.id))]);
        let delete = t(cx, settings_words::DELETE);
        let panel = cx.entity().downgrade();
        ask(Question { title: delete.clone(), about, confirm: delete, look: ButtonVariant::Danger }, window, cx, move |_, cx| {
            let _ = panel.update(cx, |panel, cx| panel.delete(&layer, cx));
        });
    }

    /// The name of the skill that stands in the place of the text.
    pub fn skill_words(&self, layer: &Layer, cx: &App) -> Option<String> {
        let key = layer.skill.as_ref()?;
        let name = self.there.as_ref().and_then(|there| there.skill(key)).map_or(key, |skill| &skill.name);
        Some(format!("{} {name}", t(cx, settings_words::SKILL)))
    }

    /// Its skill is not there any more, so that nothing is sent.
    pub fn lacks_skill(&self, layer: &Layer) -> bool {
        let there = self.there.as_ref().zip(layer.skill.as_ref()).filter(|_| layer.problem.is_none());
        there.is_some_and(|(there, key)| there.skill(key).is_none())
    }

    pub fn folder(&self) -> Option<&std::path::PathBuf> {
        self.folder.as_ref()
    }

    fn list(&self, layers: &[Layer], app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        if layers.is_empty() {
            let empty = div().w_full().py(px(20.)).child(widgets::muted(t(cx, "No instructions added yet."), app)).into_any_element();
            return widgets::card(vec![empty], app).into_any_element();
        }
        let connected = self.core.is_some() && !self.saving;
        let rows = layers.iter().enumerate().map(|(at, layer)| {
            let mut actions = Vec::new();
            let mut pills = Vec::new();
            let edit = layer.clone();
            match (&layer.problem, &self.folder) {
                // A block that never ends is written anew when the text is saved; other files are for another program to correct.
                (Some(problem), folder) if problem != "unclosed" => {
                    pills.push(widgets::pill(t(cx, settings_words::UNAVAILABLE), Tone::Warning, app).into_any_element());
                    let open = folder.clone().map(|folder| {
                        widgets::action(("open-layer", at), t(cx, "Open folder"), Look::Plain, true, app).on_click(move |_, _, cx| cx.reveal_path(&folder))
                    });
                    actions.extend(open.map(IntoElement::into_any_element));
                }
                (problem, _) => {
                    if problem.is_some() {
                        pills.push(widgets::pill(t(cx, settings_words::UNAVAILABLE), Tone::Warning, app).into_any_element());
                    }
                    let edit = widgets::action(("edit-layer", at), t(cx, "Edit"), Look::Plain, connected, app)
                        .when(connected, |button| button.on_click(cx.listener(move |this, _, window, cx| this.edit(Some(edit.clone()), window, cx))));
                    actions.push(edit.into_any_element());
                }
            }
            if layer.problem.is_none() {
                let layer = layer.clone();
                let switch = Switch::new(("layer-on", at))
                    .checked(layer.enabled)
                    .disabled(!connected)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| this.turn(&layer, *on, cx)));
                actions.push(switch.into_any_element());
            }
            let there = self.there.as_ref();
            // The skill in the place of its text, then what it brings.
            let skill = self.skill_words(layer, cx).map(fact);
            if self.lacks_skill(layer) {
                pills.push(widgets::pill(t(cx, "Skill not found"), Tone::Warning, app).into_any_element());
            }
            let titles: Vec<&str> =
                layer.plugins.iter().map(|id| there.and_then(|there| there.plugin(id)).map_or(id.as_str(), |plugin| plugin.title.as_str())).collect();
            let plugins = (!titles.is_empty()).then(|| fact(format!("{} {}", t(cx, settings_words::PLUGINS), titles.join(", "))));
            let changes = layer.changes(self.base.iter().flatten());
            let changes = (changes > 0).then(|| fact(format!("{} {}", t(cx, "Base instructions"), count_changed(changes, cx))));
            let first = layer.body.lines().map(|line| line.trim_start_matches(['#', ' ', '-'])).find(|line| !line.trim().is_empty()).unwrap_or_default();
            // For what it is first, and as much of its text as there is room for.
            let first = Some(first).filter(|first| !first.is_empty() && skill.is_none()).map(|first| fact(first.to_owned()).gives_way());
            let meta = [fact(layer.scope.words(&cx.global::<I18n>().0))].into_iter().chain(skill).chain(plugins).chain(changes).chain(first);
            widgets::row_with(layer.id.clone(), pills, meta, actions, at + 1 == layers.len(), app).into_any_element()
        });
        let rows = rows.collect();
        widgets::card(rows, app).into_any_element()
    }

    /// The text of the instructions: the person's own, or that of a skill.
    fn content(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let tabs = TabBar::new("layer-content")
            .segmented()
            .selected_index(editor.is_skill.into())
            .on_click(cx.listener(|panel, index: &usize, _, cx| {
                if let Some(editor) = &mut panel.editor {
                    editor.is_skill = *index == 1;
                }
                cx.notify();
            }))
            .children([Tab::new().label(t(cx, settings_words::OWN_TEXT)), Tab::new().label(t(cx, settings_words::SKILL))]);
        let last = self.general && editor.previous.as_ref().is_none_or(|layer| layer.plugins.is_empty());
        let section = widgets::section(t(cx, settings_words::INSTRUCTION_CONTENT), None, last, app).child(h_flex().child(tabs));
        if !editor.is_skill {
            return section.child(widgets::text_plate("layer-body", &editor.body, app));
        }
        let select = Select::new(&editor.choice)
            .id("layer-skill")
            .accessibility_label(t(cx, settings_words::SKILL))
            .placeholder(t(cx, "Choose a skill"))
            .search_placeholder(t(cx, "Filter skills"));
        let chosen = editor.skill.as_ref().zip(self.there.as_ref()).map(|(key, there)| match there.skill(key) {
            Some(skill) => widgets::muted(skill.about(cx), app).line_clamp(3),
            None => widgets::muted(t(cx, settings_words::THIS_SKILL_IS_NOT_THERE_CHOOSE_ANOTHER), app).text_color(app.warning),
        });
        section.child(div().w(px(360.)).max_w_full().child(select)).children(chosen)
    }

    /// The plugins, with a tick for each that is for these models alone.
    fn plugin_lines(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let help = (!self.general).then(|| t(cx, settings_words::SKILLS_MCP_SERVERS_AND_HOOKS_OF_THE));
        let section = widgets::section(t(cx, settings_words::PLUGINS), help, self.general, app);
        let Some(there) = &self.there else { return section };
        // One that is not installed any more stays until the person takes it out.
        let gone = editor.plugins.iter().filter(|id| there.plugin(id).is_none()).map(|id| (id.clone(), id.clone(), Some("Not found"), String::new()));
        let named = editor.previous.as_ref().map(|layer| layer.plugins.as_slice()).unwrap_or_default();
        let known = there.plugins.iter().filter(|plugin| !self.general || named.contains(&plugin.id)).map(|plugin| {
            let beside = (!plugin.enabled).then_some(settings_words::OFF);
            (plugin.id.clone(), plugin.title.clone(), beside, plugin.description.clone())
        });
        let lines: Vec<_> = known
            .chain(gone)
            .map(|(id, title, beside, about)| {
                let line = Line {
                    id: format!("layer-plugin-{id}").into(),
                    name: title.into(),
                    beside: beside.map(|word| t(cx, word)),
                    about: about.into(),
                    sign: None,
                    on: editor.plugins.contains(&id),
                    partly: false,
                    enabled: true,
                    within: false,
                };
                line.draw(
                    app,
                    cx.listener(move |panel, on: &bool, _, cx| {
                        if let Some(editor) = &mut panel.editor {
                            editor.plugins.retain(|held| *held != id);
                            editor.plugins.extend(on.then(|| id.clone()));
                        }
                        cx.notify();
                    }),
                )
            })
            .collect();
        if lines.is_empty() {
            return section.child(widgets::muted(t(cx, "No plugins yet"), app));
        }
        section.child(v_flex().w_full().gap(px(2.)).children(lines)).child(widgets::muted(t(cx, FROM_WHEN), app))
    }

    /// Coy's instructions and the person's own that every model gets, folded away, with a tick for each that these models get.
    fn base_lines(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let (layer, open) = (editor.layer(cx), editor.unfolded);
        let name = t(cx, settings_words::CHANGE_BASE_INSTRUCTIONS);
        let fold = widgets::fold("layer-base", name.clone(), open, app).role(Role::Button).aria_label(name).aria_expanded(open);
        let fold = fold.text_size(app.font_ui).font_weight(fonts::LABEL).on_click(cx.listener(move |panel, _, _, cx| {
            if let Some(editor) = &mut panel.editor {
                editor.unfolded = !open;
            }
            cx.notify();
        }));
        let changes = layer.changes(self.base.iter().flatten());
        let changes = (changes > 0).then(|| widgets::muted(count_changed(changes, cx), app));
        let part = v_flex().w_full().py(px(14.)).gap(px(12.)).child(h_flex().gap(px(8.)).child(fold).children(changes));
        if !open {
            return part;
        }
        let names = [settings_words::YOUR_OWN, settings_words::WAY_OF_WORKING, settings_words::FOR_SINGLE_TOOLS];
        let groups = names.into_iter().zip(&self.base).filter(|(_, group)| !group.is_empty()).map(|(name, group)| {
            let lines = group.iter().map(|base| {
                let on = layer.stands(&base.key, base.on);
                let (key, everywhere) = (base.key.clone(), base.on);
                let line = Line {
                    id: format!("layer-base-{key}").into(),
                    name: if base.about.is_some() { t(cx, &base.title) } else { base.title.clone().into() },
                    beside: (on != everywhere).then(|| t(cx, "Changed")),
                    about: base.about.map(|about| t(cx, about)).unwrap_or_default(),
                    sign: None,
                    on,
                    partly: false,
                    enabled: true,
                    within: false,
                };
                line.draw(app, cx.listener(move |panel, on: &bool, _, cx| panel.switch_base(&key, *on, everywhere, cx)))
            });
            let lines: Vec<_> = lines.collect();
            v_flex().w_full().gap(px(2.)).child(widgets::muted(t(cx, name), app)).children(lines)
        });
        let groups: Vec<_> = groups.collect();
        part.child(v_flex().w_full().gap(px(16.)).children(groups))
    }

    fn switch_base(&mut self, key: &str, on: bool, everywhere: bool, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else { return };
        let mut layer = editor.layer(cx);
        layer.switch(key, on, everywhere);
        editor.switched = [layer.base_on, layer.base_off];
        cx.notify();
    }

    fn editor(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let name = widgets::section(t(cx, settings_words::NAME), None, false, app).child(widgets::field(&editor.name, app));
        let mut fields = vec![name.into_any_element()];
        fields.extend(editor.scope.clone().map(IntoElement::into_any_element));
        fields.push(self.content(editor, app, cx).into_any_element());
        // One for every model ties no plugin to some. A plugin that an older one names rests while it is off, and can be taken out.
        let names = editor.previous.as_ref().is_some_and(|layer| !layer.plugins.is_empty());
        if !self.general || names {
            fields.push(self.plugin_lines(editor, app, cx).into_any_element());
        }
        if !self.general {
            fields.push(self.base_lines(editor, app, cx).into_any_element());
        }
        widgets::card(fields, app).into_any_element()
    }

    /// The title over the fields, with what can be done beside it: the fields may be longer than the window.
    fn editor_head(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let (layer, previous) = (editor.layer(cx), editor.previous.clone());
        let said = !layer.id.is_empty() && layer.has_content() && (!editor.is_skill || layer.skill.is_some());
        let ready = self.is_ready() && said && layer.is_general() == self.general;
        let title = match (&previous, self.general) {
            (Some(layer), true) => layer.id.clone().into(),
            (None, true) => t(cx, "New instruction"),
            (Some(_), false) => t(cx, "Edit model instruction"),
            (None, false) => t(cx, "Add model instruction"),
        };
        let title = div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(title);
        let delete = previous.clone().map(|layer| {
            widgets::action("delete-layer", t(cx, settings_words::DELETE), Look::Danger, !self.saving, app)
                .on_click(cx.listener(move |this, _, window, cx| this.confirm_delete(layer.clone(), window, cx)))
        });
        let cancel = widgets::action("cancel-layer", t(cx, "Cancel"), Look::Plain, true, app).on_click(cx.listener(|this, _, _, cx| this.close(cx)));
        let save = widgets::action("save-layer", t(cx, "Save"), Look::Primary, ready, app)
            .when(ready, |button| button.on_click(cx.listener(move |this, _, _, cx| this.save(&layer, previous.as_ref(), true, cx))));
        h_flex().w_full().gap(px(8.)).child(title.flex_1()).children(delete).child(cancel).child(save)
    }
}

impl Render for LayersPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let error = self.error.clone().map(|(summary, detail)| widgets::error_notice(summary, detail, &app));
        let page = v_flex().w_full().gap(px(16.));
        if let Some(editor) = &self.editor {
            return page.child(self.editor_head(editor, &app, cx)).children(error).child(self.editor(editor, &app, cx));
        }
        let about = t(cx, settings_words::A_NEW_CONVERSATION_TAKES_A_CHANGE_AT_ONCE);
        let connected = self.core.is_some();
        let add = widgets::action("add-layer", t(cx, "Add model instruction"), Look::Primary, connected, &app)
            .when(connected, |button| button.on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx))));
        let head = h_flex().w_full().gap(px(24.)).justify_between().child(widgets::muted(about, &app).min_w_0().flex_1()).child(add);
        page.child(head).children(error).children(self.layers.clone().map(|layers| self.list(&layers, &app, cx)))
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::json;

    use super::Layer;
    use crate::model_scope::Scope;
    use crate::model_scope::listed;
    use crate::settings::Category;

    fn layer() -> Layer {
        Layer::read(&json!({ "id": "20-claude", "enabled": true, "families": ["claude", "gpt"], "models": null, "providers": null, "body": "Be brief.",
            "revision": "r1", "path": "/x/20-claude.md" }))
        .unwrap()
    }

    #[test]
    fn a_text_goes_back_as_it_came() {
        let layer = layer();
        let scope = Scope { models: listed("claude-opus-*"), ..layer.scope.clone() };
        let renamed = Layer { id: "10-claude".into(), scope, ..layer.clone() };
        let sent = json!({ "id": "10-claude", "previousId": "20-claude", "enabled": true, "families": ["claude", "gpt"], "models": ["claude-opus-*"],
            "providers": null, "body": "Be brief.", "expectedRevision": "r1" });
        assert_eq!(renamed.input(Some(&layer)), sent, "an older core refuses what it does not know");
        let new = layer.input(None);
        assert!(new["previousId"].is_null() && new["expectedRevision"].is_null(), "a new text replaces none");
    }

    #[test]
    fn a_skill_and_plugins_go_back_as_they_came() {
        let row = json!({ "id": "claude", "families": ["claude"], "body": "", "skill": "plugin:korean-1a:style", "plugins": ["korean-1a"], "revision": "r" });
        let layer = Layer::read(&row).unwrap();
        assert!(layer.has_content());
        let sent = layer.input(Some(&layer));
        assert_eq!((&sent["skill"], &sent["plugins"]), (&row["skill"], &row["plugins"]));
        let bare = Layer { skill: None, plugins: Vec::new(), ..layer };
        assert!(!bare.has_content());
        let sent = bare.input(None);
        assert!(sent["skill"].is_null() && sent["plugins"].is_null() && sent.as_object().unwrap().contains_key("plugins"), "null takes them out");
    }

    #[test]
    fn the_page_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in [
            Category::Instructions.label(),
            "Model instructions",
            "Add model instruction",
            "Edit model instruction",
            "Instruction content",
            "Enter instructions to apply to this model.",
            "No instructions added yet.",
            "A new conversation takes a change at once, an open one when it is compacted or changes its model.",
            "Own text",
            "Global instructions",
            "Base instructions",
            "Change base instructions",
            "{{count}} changed",
            "Changed",
            "Choose a model family or a model.",
            "Choose a skill",
            "Filter skills",
            "Skill not found",
            "This skill is not there. Choose another one or write your own text.",
            "Skills, MCP servers and hooks of the chosen plugins work with these models only.",
            "That name is already in use. Choose another name.",
            "The file changed elsewhere while this edit could not be saved. Discard the edit to load the current file.",
        ] {
            assert_ne!(ko.t(text), text);
        }
    }
}
