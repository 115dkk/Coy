//! Settings, Model instructions (ADR 0011, docs/prompt-layers.md): the person's own texts that follow Coy's instructions, for
//! every model or for some. Each is a Markdown file in the core's `prompt-layers` folder. The core reads, orders, saves and
//! matches them; this page shows what it answers.

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, IconName, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::ClientError;
use serde_json::{Value, json};

use coy_i18n::{Arg, Strings};

use crate::account::error_text;
use crate::connection::Core;
use crate::fonts;
use crate::model_picker::{ModelPicker, Models, Names, PickerEvent};
use crate::provider_model::Tone;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// How many of the models that a text applies to are named.
const NAMED: usize = 4;

/// A text as the core lists it.
#[derive(Clone, Debug, PartialEq)]
struct Layer {
    id: String,
    enabled: bool,
    /// `None`: whatever the model is. An empty list, which only a hand writes, applies to none.
    families: Option<Vec<String>>,
    models: Option<Vec<String>>,
    providers: Option<Vec<String>>,
    body: String,
    revision: Value,
    /// Why the file cannot serve.
    problem: Option<String>,
}

impl Layer {
    fn read(value: &Value) -> Option<Layer> {
        let list = |key: &str| Some(value[key].as_array()?.iter().filter_map(Value::as_str).map(str::to_owned).collect());
        Some(Layer {
            id: value["id"].as_str()?.to_owned(),
            enabled: value["enabled"] != false,
            families: list("families"),
            models: list("models"),
            providers: list("providers"),
            body: value["body"].as_str().unwrap_or_default().to_owned(),
            revision: value["revision"].clone(),
            problem: value["problem"].as_str().map(str::to_owned),
        })
    }

    /// The `input` of `instructions/savePromptLayer`; `previous` is the text it replaces.
    fn input(&self, previous: Option<&Layer>) -> Value {
        json!({
            "id": self.id,
            "previousId": previous.map(|layer| &layer.id),
            "enabled": self.enabled,
            "families": self.families,
            "models": self.models,
            "providers": self.providers,
            "body": self.body,
            "expectedRevision": previous.map(|layer| &layer.revision),
        })
    }

    /// The models it applies to, as its keys say it.
    fn target(&self, strings: &Strings) -> String {
        let families = self.families.iter().flatten().map(|family| family_name(family));
        let keys: Vec<&str> = families.chain(self.models.iter().chain(&self.providers).flatten().map(String::as_str)).collect();
        let lists = [&self.families, &self.models, &self.providers];
        match () {
            _ if lists.into_iter().all(Option::is_none) => strings.t("All models").into_owned(),
            _ if lists.into_iter().flatten().any(Vec::is_empty) => strings.t("No configured model matches").into_owned(),
            _ => keys.join(", "),
        }
    }
}

/// A family as its vendor writes it.
fn family_name(family: &str) -> &str {
    match family {
        "claude" => "Claude",
        "gpt" => "GPT",
        "gemini" => "Gemini",
        "gemma" => "Gemma",
        "grok" => "Grok",
        "deepseek" => "DeepSeek",
        "qwen" => "Qwen",
        "glm" => "GLM",
        "kimi" => "Kimi",
        "mistral" => "Mistral",
        "llama" => "Llama",
        other => other,
    }
}

/// What a field of model names holds: one a line. `None` for none.
fn listed(text: &str) -> Option<Vec<String>> {
    let names: Vec<String> = text.split(['\n', ',']).map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned).collect();
    (!names.is_empty()).then_some(names)
}

/// Names of models, the first few and how many more there are.
fn named(names: &[&str]) -> String {
    let shown = names.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
    if names.len() > NAMED { format!("{shown} +{}", names.len() - NAMED) } else { shown }
}

/// The text that is being written.
struct Editor {
    /// What it was; `None` for a new one.
    previous: Option<Layer>,
    name: Entity<InputState>,
    /// `None` for every family. An empty list, which is for none, stays until a family is chosen.
    families: Option<Vec<String>>,
    models: Entity<TextareaState>,
    /// The file lists no model, and nothing was typed since.
    lists_no_model: bool,
    /// Only a hand writes them. The page keeps them, or drops them all.
    providers: Option<Vec<String>>,
    body: Entity<TextareaState>,
    /// The models of the person's own that it applies to, by their places in the list; `None` until the core has said.
    matches: Option<Vec<usize>>,
    /// Counts the questions, so that only the answer to the last one is shown.
    asked: usize,
    _subscriptions: Vec<Subscription>,
}

impl Editor {
    /// What the fields hold.
    fn layer(&self, cx: &App) -> Layer {
        let previous = self.previous.as_ref();
        Layer {
            id: self.name.read(cx).value().trim().to_owned(),
            enabled: previous.is_none_or(|layer| layer.enabled),
            families: self.families.clone(),
            models: listed(&self.models.read(cx).value()).or_else(|| self.lists_no_model.then(Vec::new)),
            providers: self.providers.clone(),
            body: self.body.read(cx).value().trim().to_owned(),
            revision: Value::Null,
            problem: None,
        }
    }
}

pub struct LayersPanel {
    core: Option<Core>,
    /// `None` until the core has listed them.
    layers: Option<Vec<Layer>>,
    families: Vec<String>,
    folder: Option<std::path::PathBuf>,
    models: Models,
    names: Names,
    /// Adds a model's name to the field.
    picker: Entity<ModelPicker>,
    editor: Option<Editor>,
    saving: bool,
    error: Option<(SharedString, Option<SharedString>)>,
    _subscription: Subscription,
}

/// What the page asks of the window: the models, and the way to the providers.
impl EventEmitter<PickerEvent> for LayersPanel {}

impl LayersPanel {
    pub fn new(core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let picker = cx.new(|cx| ModelPicker::for_settings(window, cx));
        let subscription = cx.subscribe_in(&picker, window, |this, _, event: &PickerEvent, window, cx| match event {
            PickerEvent::Picked(pick) => this.add_model(&pick.model, window, cx),
            PickerEvent::Opened => cx.emit(PickerEvent::Opened),
            PickerEvent::Providers => cx.emit(PickerEvent::Providers),
            PickerEvent::Default(_) => {}
        });
        let mut panel = LayersPanel {
            core: None,
            layers: None,
            families: Vec::new(),
            folder: None,
            models: Models::default(),
            names: Names::default(),
            picker,
            editor: None,
            saving: false,
            error: None,
            _subscription: subscription,
        };
        panel.set_core(core, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        self.picker.update(cx, |picker, cx| picker.set_enabled(self.core.is_some(), cx));
        self.read(cx);
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        (self.models, self.names) = (models.clone(), names.clone());
        self.picker.update(cx, |picker, cx| picker.set_models(models, names, cx));
        self.ask_matches(cx);
    }

    /// Reads the texts anew. The one that is being written stays as it is typed.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else {
            self.layers = None;
            return cx.notify();
        };
        let asked = core.spawn(Core::prompt_layers(core.client.clone()));
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                match answer {
                    Some(Ok(answer)) => {
                        panel.layers = Some(answer["layers"].as_array().into_iter().flatten().filter_map(Layer::read).collect());
                        panel.families = answer["families"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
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
            _ if text.contains("PROMPT_LAYER_EXISTS") => (t(cx, "That name is already in use. Choose another name."), None),
            _ if text.contains("INSTRUCTION_FILE_CONFLICT") => {
                (t(cx, "The file changed elsewhere while this edit could not be saved. Discard the edit to load the current file."), None)
            }
            _ => (t(cx, "The setting could not be saved."), Some(text.into())),
        });
    }

    fn edit(&mut self, layer: Option<Layer>, window: &mut Window, cx: &mut Context<Self>) {
        let (name, body, models) = layer.as_ref().map(|layer| (layer.id.clone(), layer.body.clone(), layer.models.clone())).unwrap_or_default();
        let (named, content) = (t(cx, "Name"), t(cx, "Enter instructions to apply to this model."));
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name).placeholder(named));
        let models = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(1, 6).placeholder("claude-opus-*");
            state.set_value(models.unwrap_or_default().join("\n"), window, cx);
            state
        });
        let body = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(6, 24).placeholder(content);
            state.set_value(body, window, cx);
            state
        });
        let subscriptions = vec![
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
            cx.subscribe(&models, |this, _, event: &InputEvent, cx| {
                if let (InputEvent::Change, Some(editor)) = (event, &mut this.editor) {
                    editor.lists_no_model = false;
                    this.ask_matches(cx)
                }
            }),
        ];
        name.update(cx, |name, cx| name.focus(window, cx));
        self.error = None;
        self.editor = Some(Editor {
            families: layer.as_ref().and_then(|layer| layer.families.clone()),
            lists_no_model: layer.as_ref().and_then(|layer| layer.models.as_ref()).is_some_and(Vec::is_empty),
            providers: layer.as_ref().and_then(|layer| layer.providers.clone()),
            previous: layer,
            name,
            models,
            body,
            matches: None,
            asked: 0,
            _subscriptions: subscriptions,
        });
        // The list says which of the person's models the text is for.
        cx.emit(PickerEvent::Opened);
        self.ask_matches(cx);
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        (self.editor, self.error) = (None, None);
        cx.notify();
    }

    fn add_model(&mut self, model: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        let mut models = listed(&editor.models.read(cx).value()).unwrap_or_default();
        if !models.iter().any(|name| name == model) {
            models.push(model.to_owned());
        }
        editor.models.update(cx, |state, cx| state.set_value(models.join("\n"), window, cx));
        self.ask_matches(cx);
    }

    fn toggle_family(&mut self, family: &str, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else { return };
        let mut families = editor.families.take().unwrap_or_default();
        match families.iter().position(|held| held == family) {
            Some(at) => drop(families.remove(at)),
            None => families.push(family.to_owned()),
        }
        editor.families = (!families.is_empty()).then_some(families);
        self.ask_matches(cx);
    }

    /// Asks the core which of the person's models the text is for, as it stands now.
    fn ask_matches(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let (Some(core), Some(editor)) = (self.core.clone(), &mut self.editor) else { return };
        editor.asked += 1;
        let (asked, known) = (editor.asked, self.models.known.clone());
        let layer = editor.layer(cx);
        let candidates: Vec<Value> = known.iter().map(|model| json!({ "provider": model.provider, "model": model.id })).collect();
        let question = json!({ "families": layer.families, "models": layer.models, "providers": layer.providers, "candidates": candidates });
        let answer = core.spawn(Core::match_prompt_layer(core.client.clone(), question));
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |panel, cx| {
                let Some(editor) = panel.editor.as_mut().filter(|editor| editor.asked == asked) else { return };
                editor.matches = match answer {
                    Some(Ok(matches)) => Some(matches.iter().enumerate().filter(|(_, matches)| **matches).map(|(at, _)| at).collect()),
                    Some(Err(error)) => {
                        log::warn!("which models a text is for: {error}");
                        None
                    }
                    None => None,
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Saves `layer` in place of `previous`, and closes the editor when it was written there.
    fn save(&mut self, layer: &Layer, previous: Option<&Layer>, from_editor: bool, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let writing = core.spawn(Core::save_prompt_layer(core.client.clone(), layer.input(previous)));
        self.changed_by(writing, from_editor, cx);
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
        let question = t_with(cx, "Delete {{name}} permanently? This cannot be undone.", &[("name", Arg::Str(&layer.id))]);
        let (title, cancel) = (t(cx, "Delete"), t(cx, "Cancel"));
        let panel = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (panel, layer) = (panel.clone(), layer.clone());
            alert
                .confirm()
                .title(title.clone())
                .description(question.clone())
                .ok_text(title.clone())
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(cancel.clone())
                .on_ok(move |_, _, cx| {
                    let _ = panel.update(cx, |panel, cx| panel.delete(&layer, cx));
                    true
                })
        });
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
                    pills.push(widgets::pill(t(cx, "Unavailable"), Tone::Warning, app).into_any_element());
                    let open = folder.clone().map(|folder| {
                        widgets::action(("open-layer", at), t(cx, "Open folder"), Look::Plain, true, app).on_click(move |_, _, cx| cx.reveal_path(&folder))
                    });
                    actions.extend(open.map(IntoElement::into_any_element));
                }
                (problem, _) => {
                    if problem.is_some() {
                        pills.push(widgets::pill(t(cx, "Unavailable"), Tone::Warning, app).into_any_element());
                    }
                    let edit = widgets::action(("edit-layer", at), t(cx, "Edit"), Look::Plain, connected, app)
                        .when(connected, |button| button.on_click(cx.listener(move |this, _, window, cx| this.edit(Some(edit.clone()), window, cx))));
                    actions.push(edit.into_any_element());
                }
            }
            if layer.problem.is_none() {
                let layer = layer.clone();
                let switch = Switch::new(("layer-on", at)).checked(layer.enabled).disabled(!connected).on_click(cx.listener(move |this, on: &bool, _, cx| {
                    let next = Layer { enabled: *on, ..layer.clone() };
                    this.save(&next, Some(&layer), false, cx);
                }));
                actions.push(switch.into_any_element());
            }
            let first = layer.body.lines().map(|line| line.trim_start_matches(['#', ' ', '-'])).find(|line| !line.trim().is_empty()).unwrap_or_default();
            let meta = [layer.target(&cx.global::<I18n>().0), first.to_owned()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
            widgets::row(layer.id.clone(), pills, Some(meta.into()), actions, at + 1 == layers.len(), app).into_any_element()
        });
        let rows = rows.collect();
        widgets::card(rows, app).into_any_element()
    }

    /// The families as plates to switch on. One that Coy does not know stays, for a hand wrote it.
    fn family_plates(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let chosen = editor.families.as_deref().unwrap_or_default();
        let unknown = chosen.iter().filter(|family| !self.families.contains(family));
        let plates = self.families.iter().chain(unknown).cloned().map(|family| {
            let look = if chosen.contains(&family) { Look::Primary } else { Look::Plain };
            let name = SharedString::from(family_name(&family).to_owned());
            widgets::action(SharedString::from(format!("family-{family}")), name, look, true, app)
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_family(&family, cx)))
        });
        let plates: Vec<_> = plates.collect();
        h_flex().flex_wrap().gap(px(6.)).children(plates)
    }

    /// Which of the person's models the text is for.
    fn reach(&self, editor: &Editor, app: &AppTheme, cx: &App) -> Option<Div> {
        let matches = editor.matches.as_ref().filter(|_| !self.models.known.is_empty())?;
        let names: Vec<&str> = matches.iter().filter_map(|at| self.models.known.get(*at)).map(|model| model.name.as_str()).collect();
        let line = h_flex().w_full().gap(px(8.)).text_size(app.font_meta).line_height(app.line_meta);
        Some(if names.is_empty() {
            line.text_color(app.warning).child(t(cx, "No configured model matches"))
        } else {
            line.child(div().flex_none().text_color(app.text_muted).child(t(cx, "Applies to"))).child(
                div().min_w_0().text_color(app.text).child(if names.len() == self.models.known.len() { t(cx, "All models") } else { named(&names).into() }),
            )
        })
    }

    fn editor(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let section = |title: SharedString, help: Option<SharedString>, last: bool| {
            let head = v_flex()
                .gap(px(4.))
                .child(div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(title))
                .children(help.map(|help| widgets::muted(help, app)));
            v_flex().w_full().py(px(14.)).gap(px(8.)).when(!last, |section| section.border_b_1().border_color(app.border_muted)).child(head)
        };
        let plate = |id: &'static str, state: &Entity<TextareaState>| {
            let field = Textarea::new(state).appearance(false).bordered(false).text_size(app.font_ui).line_height(app.line_ui);
            let state = state.clone();
            div()
                .id(id)
                .w_full()
                .px(px(10.))
                .py(px(6.))
                .rounded(app.radius_md)
                .bg(app.bg_base)
                .border_1()
                .border_color(app.border)
                .cursor_text()
                .on_click(move |_, window, cx| state.update(cx, |state, cx| state.focus(window, cx)))
                .child(field)
        };
        let providers = editor.providers.as_ref().map(|providers| {
            let label = SharedString::from(format!("{}: {}", t(cx, "Provider"), providers.join(", ")));
            let remove = div().id("drop-providers").cursor_pointer().child(Icon::new(IconName::Close).size(px(12.)).text_color(app.icon_muted)).on_click(
                cx.listener(|this, _, _, cx| {
                    if let Some(editor) = &mut this.editor {
                        editor.providers = None;
                    }
                    this.ask_matches(cx);
                }),
            );
            h_flex().gap(px(6.)).child(widgets::pill(label, Tone::Neutral, app)).child(remove)
        });
        let families_help = t(cx, "Choose none for every family.");
        let models_help = t(cx, "One model ID a line. A * stands for any characters, as in claude-opus-*. Leave it empty for every model.");
        let fields = vec![
            section(t(cx, "Name"), None, false).child(widgets::field(&editor.name, app)).into_any_element(),
            section(t(cx, "Model families"), Some(families_help), false).child(self.family_plates(editor, app, cx)).into_any_element(),
            section(t(cx, "Models"), Some(models_help), false)
                .child(plate("layer-models", &editor.models))
                .child(h_flex().gap(px(12.)).justify_between().child(div().min_w_0().flex_1().children(self.reach(editor, app, cx))).child(self.picker.clone()))
                .children(providers)
                .into_any_element(),
            section(t(cx, "Instruction content"), None, true).child(plate("layer-body", &editor.body)).into_any_element(),
        ];
        widgets::card(fields, app).into_any_element()
    }

    /// The title over the fields, with what can be done beside it: the fields may be longer than the window.
    fn editor_head(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let (layer, previous) = (editor.layer(cx), editor.previous.clone());
        let ready = self.core.is_some() && !self.saving && !layer.id.is_empty() && !layer.body.is_empty();
        let title = t(cx, if previous.is_some() { "Edit model instruction" } else { "Add model instruction" });
        let title = div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(title);
        let delete = previous.clone().map(|layer| {
            widgets::action("delete-layer", t(cx, "Delete"), Look::Danger, !self.saving, app)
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
        let about = t(
            cx,
            "Your own text for the model, after the one Coy ships. A new conversation takes a change at once, an open one when it is compacted or changes its model.",
        );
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

    use super::{Layer, family_name, listed, named};
    use crate::settings::Category;

    fn layer() -> Layer {
        Layer::read(&json!({ "id": "20-claude", "enabled": true, "families": ["claude", "gpt"], "models": null, "providers": null, "body": "Be brief.",
            "revision": "r1", "path": "/x/20-claude.md" }))
        .unwrap()
    }

    #[test]
    fn a_text_goes_back_as_it_came() {
        let layer = layer();
        assert_eq!((layer.enabled, layer.problem.as_deref()), (true, None));
        let renamed = Layer { id: "10-claude".into(), models: listed("claude-opus-*\n"), ..layer.clone() };
        assert_eq!(
            renamed.input(Some(&layer)),
            json!({ "id": "10-claude", "previousId": "20-claude", "enabled": true, "families": ["claude", "gpt"], "models": ["claude-opus-*"],
                "providers": null, "body": "Be brief.", "expectedRevision": "r1" })
        );
        let new = layer.input(None);
        assert!(new["previousId"].is_null() && new["expectedRevision"].is_null(), "a new text replaces none");
    }

    #[test]
    fn the_list_says_what_a_text_is_for() {
        let (ko, layer) = (Strings::new(Locale::Ko), layer());
        assert_eq!(layer.target(&ko), "Claude, GPT");
        let every = Layer { families: None, ..layer.clone() };
        assert_eq!(every.target(&ko), "모든 모델");
        let some = Layer { models: Some(vec!["claude-opus-*".into()]), providers: Some(vec!["anthropic".into()]), ..layer };
        assert_eq!(some.target(&ko), "Claude, GPT, claude-opus-*, anthropic");
        let none = Layer { models: Some(Vec::new()), ..some };
        assert_eq!(none.target(&ko), "현재 설정된 모델 중 맞는 게 없음", "an empty list is for no model");
        assert_eq!(family_name("their-own"), "their-own");
    }

    #[test]
    fn a_line_or_a_comma_ends_a_models_name() {
        assert_eq!(listed(" claude-opus-*\n\n gpt-5, o3 "), Some(vec!["claude-opus-*".into(), "gpt-5".into(), "o3".into()]));
        assert_eq!(listed(" \n,"), None);
        assert_eq!(named(&["a", "b"]), "a, b");
        assert_eq!(named(&["a", "b", "c", "d", "e", "f"]), "a, b, c, d +2");
    }

    #[test]
    fn the_page_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in [
            Category::Layers.label(),
            "Add model instruction",
            "Edit model instruction",
            "Instruction content",
            "Enter instructions to apply to this model.",
            "No instructions added yet.",
            "No configured model matches",
            "Applies to",
            "Model families",
            "Choose none for every family.",
            "One model ID a line. A * stands for any characters, as in claude-opus-*. Leave it empty for every model.",
            "Your own text for the model, after the one Coy ships. A new conversation takes a change at once, an open one when it is compacted or changes its model.",
            "That name is already in use. Choose another name.",
            "The file changed elsewhere while this edit could not be saved. Discard the edit to load the current file.",
        ] {
            assert_ne!(ko.t(text), text);
        }
    }
}
