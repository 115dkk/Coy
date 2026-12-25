//! Settings, Instructions, Model instructions (ADR 0011, docs/prompt-layers.md): the person's own texts that follow Coy's instructions, for
//! every model or for some. Each is a Markdown file in the core's `prompt-layers` folder. The core reads, orders, saves and
//! matches them; this page shows what it answers.

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::ClientError;
use serde_json::{Value, json};

use coy_i18n::Arg;

use crate::account::error_text;
use crate::confirm::{Question, ask};
use crate::connection::Core;
use crate::fonts;
use crate::model_picker::{Models, Names, PickerEvent};
use crate::model_scope::{Scope, ScopeFields};
use crate::provider_model::Tone;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};

/// A text as the core lists it.
#[derive(Clone, Debug, PartialEq)]
struct Layer {
    id: String,
    enabled: bool,
    /// An empty list in it, which only a hand writes, applies to no model.
    scope: Scope,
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
            scope: Scope { families: list("families"), models: list("models"), providers: list("providers") },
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
            "families": self.scope.families,
            "models": self.scope.models,
            "providers": self.scope.providers,
            "body": self.body,
            "expectedRevision": previous.map(|layer| &layer.revision),
        })
    }
}

/// The text that is being written.
struct Editor {
    /// What it was; `None` for a new one.
    previous: Option<Layer>,
    name: Entity<InputState>,
    scope: Entity<ScopeFields>,
    body: Entity<TextareaState>,
    _subscriptions: Vec<Subscription>,
}

impl Editor {
    /// What the fields hold.
    fn layer(&self, cx: &App) -> Layer {
        let previous = self.previous.as_ref();
        Layer {
            id: self.name.read(cx).value().trim().to_owned(),
            enabled: previous.is_none_or(|layer| layer.enabled),
            scope: self.scope.read(cx).scope(cx),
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
    folder: Option<std::path::PathBuf>,
    models: (Models, Names),
    editor: Option<Editor>,
    saving: bool,
    error: Option<(SharedString, Option<SharedString>)>,
}

/// What the page asks of the window: the models, and the way to the providers.
impl EventEmitter<PickerEvent> for LayersPanel {}

impl LayersPanel {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let mut panel = LayersPanel { core: None, layers: None, folder: None, models: Default::default(), editor: None, saving: false, error: None };
        panel.set_core(core, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        if let Some(editor) = &self.editor {
            editor.scope.update(cx, |scope, cx| scope.set_core(self.core.clone(), cx));
        }
        self.read(cx);
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.scope.update(cx, |scope, cx| scope.set_models(models.clone(), names.clone(), cx));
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
        let asked = core.spawn(Core::prompt_layers(core.client.clone()));
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                match answer {
                    Some(Ok(answer)) => {
                        panel.layers = Some(answer["layers"].as_array().into_iter().flatten().filter_map(Layer::read).collect());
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
        let (name, body, scope) = layer.as_ref().map(|layer| (layer.id.clone(), layer.body.clone(), layer.scope.clone())).unwrap_or_default();
        let (named, content) = (t(cx, "Name"), t(cx, "Enter instructions to apply to this model."));
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name).placeholder(named));
        let scope = cx.new(|cx| ScopeFields::new(scope, self.core.clone(), self.models.clone(), window, cx));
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
            cx.observe(&scope, |_, _, cx| cx.notify()),
            cx.subscribe(&scope, |_, _, event: &PickerEvent, cx| match event {
                PickerEvent::Opened => cx.emit(PickerEvent::Opened),
                PickerEvent::Providers => cx.emit(PickerEvent::Providers),
                PickerEvent::Picked(_) | PickerEvent::Unset | PickerEvent::Default(_) => {}
            }),
        ];
        name.update(cx, |name, cx| name.focus(window, cx));
        self.error = None;
        self.editor = Some(Editor { previous: layer, name, scope, body, _subscriptions: subscriptions });
        // The list says which of the person's models the text is for.
        cx.emit(PickerEvent::Opened);
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        (self.editor, self.error) = (None, None);
        cx.notify();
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
        let about = t_with(cx, "Delete {{name}} permanently? This cannot be undone.", &[("name", Arg::Str(&layer.id))]);
        let delete = t(cx, "Delete");
        let panel = cx.entity().downgrade();
        ask(Question { title: delete.clone(), about, confirm: delete, look: ButtonVariant::Danger }, window, cx, move |_, cx| {
            let _ = panel.update(cx, |panel, cx| panel.delete(&layer, cx));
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
            // For what it is first, and as much of its text as there is room for.
            let first = Some(first).filter(|first| !first.is_empty()).map(|first| fact(first.to_owned()).gives_way());
            let meta = [fact(layer.scope.words(&cx.global::<I18n>().0))].into_iter().chain(first);
            widgets::row_with(layer.id.clone(), pills, meta, actions, at + 1 == layers.len(), app).into_any_element()
        });
        let rows = rows.collect();
        widgets::card(rows, app).into_any_element()
    }

    fn editor(&self, editor: &Editor, app: &AppTheme, cx: &App) -> AnyElement {
        let fields = vec![
            widgets::section(t(cx, "Name"), None, false, app).child(widgets::field(&editor.name, app)).into_any_element(),
            editor.scope.clone().into_any_element(),
            widgets::section(t(cx, "Instruction content"), None, true, app).child(widgets::text_plate("layer-body", &editor.body, app)).into_any_element(),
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
            "Your own text for the model, after the one Coy ships. A new conversation takes a change at once, an open one when it is compacted or changes its \
            model.",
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

    use super::{Layer, Scope};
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
        assert_eq!((layer.enabled, layer.problem.as_deref()), (true, None));
        let scope = Scope { models: listed("claude-opus-*\n"), ..layer.scope.clone() };
        let renamed = Layer { id: "10-claude".into(), scope, ..layer.clone() };
        assert_eq!(
            renamed.input(Some(&layer)),
            json!({ "id": "10-claude", "previousId": "20-claude", "enabled": true, "families": ["claude", "gpt"], "models": ["claude-opus-*"],
                "providers": null, "body": "Be brief.", "expectedRevision": "r1" })
        );
        let new = layer.input(None);
        assert!(new["previousId"].is_null() && new["expectedRevision"].is_null(), "a new text replaces none");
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
            "Your own text for the model, after the one Coy ships. A new conversation takes a change at once, an open one when it is compacted or changes its model.",
            "That name is already in use. Choose another name.",
            "The file changed elsewhere while this edit could not be saved. Discard the edit to load the current file.",
        ] {
            assert_ne!(ko.t(text), text);
        }
    }
}
