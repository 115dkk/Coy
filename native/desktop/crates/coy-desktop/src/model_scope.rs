//! Which models a text of the person's is for, as Model instructions and Ultracode ask it: families to switch on, the names of models
//! one a line, and which of the person's own models that comes to. The core says the last, for it alone knows the family of a model.

use std::sync::Arc;

use coy_i18n::Strings;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::*;
use mixdog_app_server_client::ClientError;
use mixdog_app_server_client::engine::Client;
use serde_json::{Value, json};

use crate::connection::Core;
use crate::model_picker::{ModelPicker, Models, Names, PickerEvent};
use crate::provider_model::Tone;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// How many of the models that a text applies to are named.
const NAMED: usize = 4;

/// What a text names its models by. `None`: whatever the model is. An empty list is for none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scope {
    pub families: Option<Vec<String>>,
    pub models: Option<Vec<String>>,
    /// Only a hand writes them.
    pub providers: Option<Vec<String>>,
}

impl Scope {
    /// The models it is for, as its keys say it.
    pub fn words(&self, strings: &Strings) -> String {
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
pub fn listed(text: &str) -> Option<Vec<String>> {
    let names: Vec<String> = text.split(['\n', ',']).map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned).collect();
    (!names.is_empty()).then_some(names)
}

/// Names of models, the first few and how many more there are.
fn named(names: &[&str]) -> String {
    let shown = names.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
    if names.len() > NAMED { format!("{shown} +{}", names.len() - NAMED) } else { shown }
}

/// The families that the core knows, of its answer to `instructions/listPromptLayers`.
pub fn families_of(answer: &Value) -> Vec<String> {
    answer["families"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

impl Core {
    async fn families(client: Arc<Client>) -> Result<Vec<String>, ClientError> {
        Core::prompt_layers(client).await.map(|answer| families_of(&answer))
    }
}

/// The two parts of a form that ask for it. A page makes one for each text that is opened.
pub struct ScopeFields {
    core: Option<Core>,
    /// The families that Coy knows.
    families: Vec<String>,
    known: Models,
    /// Adds a model's name to the field.
    picker: Entity<ModelPicker>,
    /// `None` for every family. An empty list, which is for none, stays until a family is chosen.
    chosen: Option<Vec<String>>,
    names: Entity<TextareaState>,
    /// The text lists no model, and nothing was typed since.
    lists_no_model: bool,
    /// The page keeps them, or drops them all.
    providers: Option<Vec<String>>,
    /// The models of the person's own that it applies to, by their places in the list; `None` until the core has said.
    matches: Option<Vec<usize>>,
    /// Counts the questions, so that only the answer to the last one is shown.
    asked: usize,
    /// Nothing follows on the card.
    last: bool,
    _subscriptions: [Subscription; 2],
}

/// What it asks of the window: the models, and the way to the providers.
impl EventEmitter<PickerEvent> for ScopeFields {}

impl ScopeFields {
    pub fn new(scope: Scope, core: Option<Core>, models: (Models, Names), window: &mut Window, cx: &mut Context<Self>) -> Self {
        let picker = cx.new(|cx| ModelPicker::for_settings(window, cx));
        let names = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(1, 6).placeholder("claude-opus-*");
            state.set_value(scope.models.iter().flatten().cloned().collect::<Vec<_>>().join("\n"), window, cx);
            state
        });
        let subscriptions = [
            cx.subscribe_in(&picker, window, |this, _, event: &PickerEvent, window, cx| match event {
                PickerEvent::Picked(pick) => this.add_model(&pick.model, window, cx),
                PickerEvent::Opened => cx.emit(PickerEvent::Opened),
                PickerEvent::Providers => cx.emit(PickerEvent::Providers),
                PickerEvent::Unset | PickerEvent::Default(_) => {}
            }),
            cx.subscribe(&names, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.lists_no_model = false;
                    this.ask_matches(cx);
                }
            }),
        ];
        let mut fields = ScopeFields {
            core: None,
            families: Vec::new(),
            known: Models::default(),
            picker,
            lists_no_model: scope.models.as_ref().is_some_and(Vec::is_empty),
            chosen: scope.families,
            names,
            providers: scope.providers,
            matches: None,
            asked: 0,
            last: false,
            _subscriptions: subscriptions,
        };
        fields.set_core(core, cx);
        fields.set_models(models.0, models.1, cx);
        fields
    }

    /// They end the card they stand on.
    pub fn last(self) -> Self {
        ScopeFields { last: true, ..self }
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        self.picker.update(cx, |picker, cx| picker.set_enabled(self.core.is_some(), cx));
        self.read_families(cx);
        self.ask_matches(cx);
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        let others = self.known != models;
        self.known = models.clone();
        self.picker.update(cx, |picker, cx| picker.set_models(models, names, cx));
        if others {
            self.ask_matches(cx);
        }
    }

    fn read_families(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let reading = core.spawn(Core::families(core.client.clone()));
        cx.spawn(async move |this, cx| {
            let answer = reading.await;
            let _ = this.update(cx, |fields, cx| {
                match answer {
                    Some(Ok(families)) => fields.families = families,
                    Some(Err(error)) => log::warn!("reading the families of models: {error}"),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What the fields hold.
    pub fn scope(&self, cx: &App) -> Scope {
        Scope {
            families: self.chosen.clone(),
            models: listed(&self.names.read(cx).value()).or_else(|| self.lists_no_model.then(Vec::new)),
            providers: self.providers.clone(),
        }
    }

    fn add_model(&mut self, model: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut models = listed(&self.names.read(cx).value()).unwrap_or_default();
        if !models.iter().any(|name| name == model) {
            models.push(model.to_owned());
        }
        self.names.update(cx, |state, cx| state.set_value(models.join("\n"), window, cx));
        self.lists_no_model = false;
        self.ask_matches(cx);
    }

    fn toggle_family(&mut self, family: &str, cx: &mut Context<Self>) {
        let mut families = self.chosen.take().unwrap_or_default();
        match families.iter().position(|held| held == family) {
            Some(at) => drop(families.remove(at)),
            None => families.push(family.to_owned()),
        }
        self.chosen = (!families.is_empty()).then_some(families);
        self.ask_matches(cx);
    }

    /// Asks the core which of the person's models the text is for, as it stands now.
    fn ask_matches(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(core) = self.core.clone() else { return };
        self.asked += 1;
        let (asked, scope) = (self.asked, self.scope(cx));
        let candidates: Vec<Value> = self.known.known.iter().map(|model| json!({ "provider": model.provider, "model": model.id })).collect();
        let question = json!({ "families": scope.families, "models": scope.models, "providers": scope.providers, "candidates": candidates });
        let answer = core.spawn(Core::match_prompt_layer(core.client.clone(), question));
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |fields, cx| {
                if fields.asked != asked {
                    return;
                }
                fields.matches = match answer {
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

    /// The families as plates to switch on. One that Coy does not know stays, for a hand wrote it.
    fn family_plates(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let chosen = self.chosen.as_deref().unwrap_or_default();
        let unknown = chosen.iter().filter(|family| !self.families.contains(family));
        let plates = self.families.iter().chain(unknown).cloned().map(|family| {
            let look = if chosen.contains(&family) { Look::Primary } else { Look::Plain };
            let name = SharedString::from(family_name(&family).to_owned());
            widgets::button(SharedString::from(format!("family-{family}")), name, look, true, app)
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_family(&family, cx)))
        });
        let plates: Vec<_> = plates.collect();
        h_flex().flex_wrap().gap(px(6.)).children(plates)
    }

    /// Which of the person's models the text is for.
    fn reach(&self, app: &AppTheme, cx: &App) -> Option<Div> {
        let known = &self.known.known;
        let matches = self.matches.as_ref().filter(|_| !known.is_empty())?;
        let names: Vec<&str> = matches.iter().filter_map(|at| known.get(*at)).map(|model| model.name.as_str()).collect();
        let line = h_flex().w_full().gap(px(8.)).text_size(app.font_meta).line_height(app.line_meta);
        Some(if names.is_empty() {
            line.text_color(app.warning).child(t(cx, "No configured model matches"))
        } else {
            line.child(div().flex_none().text_color(app.text_muted).child(t(cx, "Applies to")))
                .child(div().min_w_0().text_color(app.text).child(if names.len() == known.len() { t(cx, "All models") } else { named(&names).into() }))
        })
    }
}

impl Render for ScopeFields {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let providers = self.providers.as_ref().map(|providers| {
            let label = SharedString::from(format!("{}: {}", t(cx, "Provider"), providers.join(", ")));
            let remove = div().id("drop-providers").cursor_pointer().child(Icon::new(IconName::Close).size(px(12.)).text_color(app.icon_muted)).on_click(
                cx.listener(|this, _, _, cx| {
                    this.providers = None;
                    this.ask_matches(cx);
                }),
            );
            h_flex().gap(px(6.)).child(widgets::pill(label, Tone::Neutral, &app)).child(remove)
        });
        let families_help = t(cx, "Choose none for every family.");
        let models_help = t(cx, "One model ID a line. A * stands for any characters, as in claude-opus-*. Leave it empty for every model.");
        v_flex().w_full().child(widgets::section(t(cx, "Model families"), Some(families_help), false, &app).child(self.family_plates(&app, cx))).child(
            widgets::section(t(cx, "Models"), Some(models_help), self.last, &app)
                .child(widgets::text_plate("scope-models", &self.names, &app))
                .child(h_flex().gap(px(12.)).justify_between().child(div().min_w_0().flex_1().children(self.reach(&app, cx))).child(self.picker.clone()))
                .children(providers),
        )
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    use super::{Scope, family_name, listed, named};

    #[test]
    fn a_list_says_what_a_text_is_for() {
        let ko = Strings::new(Locale::Ko);
        let two = Scope { families: Some(vec!["claude".into(), "gpt".into()]), ..Scope::default() };
        assert_eq!(two.words(&ko), "Claude, GPT");
        assert_eq!(Scope::default().words(&ko), "모든 모델");
        let some = Scope { models: Some(vec!["claude-opus-*".into()]), providers: Some(vec!["anthropic".into()]), ..two };
        assert_eq!(some.words(&ko), "Claude, GPT, claude-opus-*, anthropic");
        let none = Scope { models: Some(Vec::new()), ..some };
        assert_eq!(none.words(&ko), "현재 설정된 모델 중 맞는 게 없음", "an empty list is for no model");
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
    fn the_fields_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in [
            "No configured model matches",
            "Applies to",
            "Model families",
            "Choose none for every family.",
            "One model ID a line. A * stands for any characters, as in claude-opus-*. Leave it empty for every model.",
        ] {
            assert_ne!(ko.t(text), text);
        }
    }
}
