//! The composer's model and effort pickers (ComposerFooter.tsx, model-controls.tsx): the models of the connected providers as
//! `model/list` gives them, by provider and with a filter, and the efforts of the model in use. A pick is the open session's,
//! or the one new task's; the box under the list makes it what new tasks start on.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::composer::RouteLabel;
use crate::fonts;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::working_mark::WorkingMark;

/// A model a task can run on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelChoice {
    pub provider: String,
    /// A custom provider's name; the others' come with the provider setup.
    pub provider_name: Option<String>,
    pub id: String,
    pub name: String,
    pub efforts: Vec<String>,
    /// The effort it starts on: the one last chosen for it, else the core's own for the model.
    pub effort: Option<String>,
}

impl ModelChoice {
    fn read(row: &Value) -> Option<ModelChoice> {
        if row["hidden"] == true {
            return None;
        }
        let text = |key: &str| row[key].as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        let efforts: Vec<String> =
            row["effortOptions"].as_array().into_iter().flatten().filter_map(|option| option["value"].as_str()).map(str::to_owned).collect();
        let offered = |key: &str| text(key).filter(|effort| efforts.contains(effort));
        let effort = offered("savedEffort").or_else(|| offered("resolvedEffort")).or_else(|| offered("defaultEffort"));
        let (provider, id) = (text("provider")?, text("id")?);
        Some(ModelChoice {
            provider_name: text("providerName"),
            name: text("display").or_else(|| text("name")).unwrap_or_else(|| id.clone()),
            provider,
            id,
            efforts,
            effort,
        })
    }

    /// The models of a `model/list` answer, in its order, without those the person hid.
    pub fn list(answer: &Value) -> Vec<ModelChoice> {
        answer.as_array().or_else(|| answer["models"].as_array()).into_iter().flatten().filter_map(Self::read).collect()
    }

    fn is(&self, route: &RouteLabel) -> bool {
        self.id == route.model && route.provider.as_deref() == Some(self.provider.as_str())
    }
}

/// What the person chose for a task to run on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutePick {
    pub provider: String,
    pub model: String,
    pub effort: Option<String>,
}

impl RoutePick {
    /// `model`, on the effort in use when it offers that one, else on its own.
    pub fn of(model: &ModelChoice, in_use: Option<&str>) -> RoutePick {
        let kept = in_use.filter(|effort| model.efforts.iter().any(|offered| offered == effort)).map(str::to_owned);
        RoutePick { provider: model.provider.clone(), model: model.id.clone(), effort: kept.or_else(|| model.effort.clone()) }
    }

    /// The route in use, for a call that has to name it; `None` while its provider is not known.
    pub fn in_use(route: &RouteLabel) -> Option<RoutePick> {
        Some(RoutePick { provider: route.provider.clone()?, model: route.model.clone(), effort: route.effort.clone() })
    }

    pub fn label(&self) -> RouteLabel {
        RouteLabel { provider: Some(self.provider.clone()), model: self.model.clone(), effort: self.effort.clone() }
    }

    /// The core's `ModelSelection`.
    pub fn value(&self) -> Value {
        let mut route = json!({ "provider": self.provider, "model": self.model });
        if let Some(effort) = &self.effort {
            route["effort"] = json!(effort);
        }
        route
    }
}

/// A line of the model list: a provider's name, or a model by its place among the known ones.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    Provider(String),
    Model(usize),
}

/// The providers' names by their ids.
pub type Names = Rc<HashMap<String, String>>;

/// The provider as a person reads it.
fn provider_name(model: &ModelChoice, names: &HashMap<String, String>) -> String {
    names.get(&model.provider).or(model.provider_name.as_ref()).unwrap_or(&model.provider).clone()
}

/// The models that hold every word of `filter`, under their providers in the order the core lists them.
fn lines(models: &[ModelChoice], names: &HashMap<String, String>, filter: &str) -> Vec<Line> {
    let words: Vec<String> = filter.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let mut groups: Vec<(&str, Vec<Line>)> = Vec::new();
    for (at, model) in models.iter().enumerate() {
        let provider = provider_name(model, names);
        let text = format!("{} {} {provider}", model.name, model.id).to_lowercase();
        if !words.iter().all(|word| text.contains(word)) {
            continue;
        }
        let group = match groups.iter().position(|(id, _)| *id == model.provider) {
            Some(group) => group,
            None => {
                groups.push((&model.provider, vec![Line::Provider(provider)]));
                groups.len() - 1
            }
        };
        groups[group].1.push(Line::Model(at));
    }
    groups.into_iter().flat_map(|(_, lines)| lines).collect()
}

/// The model line `steps` away from `from`, past the providers' names and not past either end.
fn step(lines: &[Line], from: Option<usize>, down: bool) -> Option<usize> {
    let is_model = |at: &usize| matches!(lines[*at], Line::Model(_));
    let next = match (from, down) {
        (None, _) => (0..lines.len()).find(is_model),
        (Some(from), true) => (from + 1..lines.len()).find(is_model),
        (Some(from), false) => (0..from.min(lines.len())).rev().find(is_model),
    };
    next.or(from).filter(|at| *at < lines.len())
}

/// The effort's catalog key (`Effort: High`), which Mixdog shows as the effort's own word; `None` for a value it does not name.
pub fn effort_key(effort: &str) -> Option<&'static str> {
    Some(match effort.to_ascii_lowercase().as_str() {
        "none" => "Effort: None",
        "minimal" => "Effort: Minimal",
        "low" => "Effort: Low",
        "medium" => "Effort: Medium",
        "high" => "Effort: High",
        "xhigh" => "Effort: XHigh",
        "max" => "Effort: Max",
        _ => return None,
    })
}

fn effort_word(effort: &str, cx: &App) -> SharedString {
    effort_key(effort).map_or_else(|| SharedString::from(effort.to_owned()), |key| t(cx, key))
}

/// The models as far as they are known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Models {
    pub known: Rc<Vec<ModelChoice>>,
    /// They are being read, and there may be more.
    pub reading: bool,
    /// The last read brought nothing.
    pub failed: bool,
}

impl Models {
    /// Takes the answer of a read, `None` when it failed. Answers whether that was the last one: a quick read is followed by a
    /// full one unless the core said that its rows are the whole catalog.
    pub fn read(&mut self, answer: Option<&Value>, quick: bool) -> bool {
        let rows = answer.and_then(Value::as_array);
        let complete = !quick || rows.is_some_and(|rows| !rows.is_empty() && rows.iter().all(|row| row["catalogComplete"] == true));
        if let Some(answer) = answer {
            let models = ModelChoice::list(answer);
            // The quick answer before any load names only the models already routed to: more may be known from before.
            if complete || models.len() >= self.known.len() {
                self.known = Rc::new(models);
            }
        }
        self.reading = !complete;
        self.failed = complete && answer.is_none();
        complete
    }
}

pub enum PickerEvent {
    /// A list was opened: read the models.
    Opened,
    Picked(RoutePick),
    /// New tasks shall start on this one.
    Default(RoutePick),
    /// There is no model to pick: show where a provider is connected.
    Providers,
}

const LINE: f32 = 30.0;

pub struct ModelPicker {
    models: Models,
    names: Names,
    route: Option<RouteLabel>,
    /// The route new tasks start on.
    default: Option<RouteLabel>,
    /// The connection takes a pick.
    enabled: bool,
    filter: Entity<InputState>,
    lines: Vec<Line>,
    /// The line Enter picks.
    marked: Option<usize>,
    list: UniformListScrollHandle,
    models_open: bool,
    efforts_open: bool,
    /// In the composer, whose lists open upwards and offer to make a route the default for new tasks.
    in_composer: bool,
    _subscription: Subscription,
}

impl EventEmitter<PickerEvent> for ModelPicker {}

impl ModelPicker {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(cx, "Search models…");
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscription = cx.subscribe_in(&filter, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::Change => this.refilter(cx),
            InputEvent::PressEnter { .. } => this.pick_marked(cx),
            _ => {}
        });
        ModelPicker {
            models: Models::default(),
            names: Names::default(),
            route: None,
            default: None,
            enabled: false,
            filter,
            lines: Vec::new(),
            marked: None,
            list: UniformListScrollHandle::new(),
            models_open: false,
            efforts_open: false,
            in_composer: true,
            _subscription: subscription,
        }
    }

    /// A picker on a settings page: the lists open below it, and a pick is that setting's alone.
    pub fn for_settings(window: &mut Window, cx: &mut Context<Self>) -> Self {
        ModelPicker { in_composer: false, ..Self::new(window, cx) }
    }

    fn anchor(&self) -> Anchor {
        if self.in_composer { Anchor::BottomLeft } else { Anchor::TopRight }
    }

    /// The route in use, and the one new tasks start on.
    pub fn set_routes(&mut self, route: Option<RouteLabel>, default: Option<RouteLabel>, cx: &mut Context<Self>) {
        if self.route != route || self.default != default {
            (self.route, self.default) = (route, default);
            cx.notify();
        }
    }

    pub fn has_route(&self) -> bool {
        self.route.is_some()
    }

    /// Whether the connection takes a pick; an open list closes when it no longer does.
    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.models_open &= enabled;
            self.efforts_open &= enabled;
            cx.notify();
        }
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        if self.models != models || self.names != names {
            let marked = self.marked.and_then(|at| self.model_at(at)).cloned();
            (self.models, self.names) = (models, names);
            self.refilter(cx);
            // A list that grows under the person's hand keeps the line they are on.
            let kept =
                marked.and_then(|model| (0..self.lines.len()).find(|at| self.model_at(*at).is_some_and(|m| m.id == model.id && m.provider == model.provider)));
            if let Some(kept) = kept {
                self.mark(kept, cx);
            }
        }
    }

    fn model_at(&self, line: usize) -> Option<&ModelChoice> {
        match self.lines.get(line)? {
            Line::Model(at) => self.models.known.get(*at),
            Line::Provider(_) => None,
        }
    }

    fn mark(&mut self, line: usize, cx: &mut Context<Self>) {
        self.marked = Some(line);
        self.list.scroll_to_item(line, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// Lists what the filter leaves, on the model in use, or on the first one while something is typed.
    fn refilter(&mut self, cx: &mut Context<Self>) {
        let filter = self.filter.read(cx).value().to_string();
        self.lines = lines(&self.models.known, &self.names, &filter);
        let in_use = self.route.as_ref().filter(|_| filter.trim().is_empty());
        let in_use = in_use.and_then(|route| (0..self.lines.len()).find(|at| self.model_at(*at).is_some_and(|model| model.is(route))));
        self.marked = in_use.or_else(|| step(&self.lines, None, true));
        if let Some(marked) = self.marked {
            self.list.scroll_to_item(marked, ScrollStrategy::Center);
        }
        cx.notify();
    }

    /// The model in use, once the list is known.
    fn in_use(&self) -> Option<&ModelChoice> {
        let route = self.route.as_ref()?;
        self.models.known.iter().find(|model| model.is(route))
    }

    pub fn open_models(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.models_open = open && self.enabled;
        if self.models_open {
            self.filter.update(cx, |filter, cx| filter.set_value("", window, cx));
            self.refilter(cx);
            cx.emit(PickerEvent::Opened);
        }
        cx.notify();
    }

    pub fn open_efforts(&mut self, open: bool, cx: &mut Context<Self>) {
        self.efforts_open = open && self.enabled;
        if self.efforts_open {
            cx.emit(PickerEvent::Opened);
        }
        cx.notify();
    }

    fn pick_marked(&mut self, cx: &mut Context<Self>) {
        if let Some(line) = self.marked {
            self.pick_line(line, cx);
        }
    }

    fn pick_line(&mut self, line: usize, cx: &mut Context<Self>) {
        let Some(model) = self.model_at(line) else { return };
        let same = self.route.as_ref().is_some_and(|route| model.is(route));
        let pick = RoutePick::of(model, self.route.as_ref().and_then(|route| route.effort.as_deref()));
        self.models_open = false;
        if !same {
            cx.emit(PickerEvent::Picked(pick));
        }
        cx.notify();
    }

    fn pick_effort(&mut self, effort: &str, cx: &mut Context<Self>) {
        self.efforts_open = false;
        let same = self.route.as_ref().is_some_and(|route| route.effort.as_deref() == Some(effort));
        if let Some(model) = self.in_use().filter(|_| !same) {
            let pick = RoutePick { effort: Some(effort.to_owned()), ..RoutePick::of(model, None) };
            cx.emit(PickerEvent::Picked(pick));
        }
        cx.notify();
    }

    fn row(&self, id: impl Into<ElementId>, words: SharedString, chosen: bool, marked: bool, app: &AppTheme) -> Stateful<Div> {
        h_flex()
            .id(id)
            .w_full()
            .h(px(LINE))
            .px(px(8.))
            .gap(px(8.))
            .rounded(app.radius_md)
            .cursor_pointer()
            .text_size(app.font_ui)
            .text_color(app.text)
            .when(marked, |row| row.bg(app.hover))
            .hover(|style| style.bg(app.hover))
            .child(div().min_w_0().flex_1().truncate().child(words))
            .when(chosen, |row| row.child(Icon::new(IconName::Check).size(px(14.)).flex_none().text_color(app.text_muted)))
    }

    /// A line that says how it stands with the list.
    fn note(&self, words: &str, app: &AppTheme, cx: &App) -> Div {
        h_flex()
            .h(px(LINE))
            .px(px(8.))
            .gap(px(8.))
            .text_size(app.font_meta)
            .text_color(app.text_muted)
            .when(self.models.reading, |line| line.child(WorkingMark::new(app.status_running).with_size(Size::XSmall)))
            .child(t(cx, words))
    }

    /// What stands in for the list while no model is known.
    fn none_known(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        match (self.models.reading, self.models.failed) {
            (true, _) => self.note("Loading models…", app, cx).into_any_element(),
            (_, true) => self.note("Couldn't load the model list. Try again.", app, cx).into_any_element(),
            _ => self
                .row("add-provider", t(cx, "Add a provider to load models"), false, false, app)
                .on_click(cx.listener(|this, _, _, cx| {
                    (this.models_open, this.efforts_open) = (false, false);
                    cx.emit(PickerEvent::Providers);
                    cx.notify();
                }))
                .into_any_element(),
        }
    }

    fn model_lines(&mut self, range: Range<usize>, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let rows = range.filter_map(|at| match self.lines.get(at)? {
            Line::Provider(name) => Some(
                h_flex()
                    .h(px(LINE))
                    .px(px(8.))
                    .pb(px(4.))
                    .items_end()
                    .text_size(app.font_meta)
                    .text_color(app.text_muted)
                    .child(div().truncate().child(name.clone()))
                    .into_any_element(),
            ),
            Line::Model(_) => {
                let model = self.model_at(at)?;
                let chosen = self.route.as_ref().is_some_and(|route| model.is(route));
                let row = self.row(("model", at), SharedString::from(model.name.clone()), chosen, self.marked == Some(at), app);
                Some(row.on_click(cx.listener(move |this, _, _, cx| this.pick_line(at, cx))).into_any_element())
            }
        });
        rows.collect()
    }

    fn model_list(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let known = !self.models.known.is_empty();
        let list = (!self.lines.is_empty()).then(|| {
            let theme = app.clone();
            uniform_list("models", self.lines.len(), cx.processor(move |this, range, _, cx| this.model_lines(range, &theme, cx)))
                .track_scroll(&self.list)
                .h(px(self.lines.len().min(11) as f32 * LINE))
        });
        let step_to = |down: bool| {
            move |this: &mut Self, cx: &mut Context<Self>| {
                if let Some(line) = step(&this.lines, this.marked, down) {
                    this.mark(line, cx);
                }
                cx.stop_propagation();
            }
        };
        let (down, up) = (step_to(true), step_to(false));
        v_flex()
            .w(px(320.))
            .gap(px(6.))
            // Before the filter field, for which the arrows are its own.
            .capture_action(cx.listener(move |this, _: &MoveDown, _, cx| down(this, cx)))
            .capture_action(cx.listener(move |this, _: &MoveUp, _, cx| up(this, cx)))
            .child(Input::new(&self.filter).small().prefix(Icon::new(IconName::Search).size(px(14.)).text_color(app.icon_muted)))
            .when(!known, |body| body.child(self.none_known(app, cx)))
            .when(known && list.is_none(), |body| body.child(self.note("No matching models.", app, cx)))
            .children(list)
            .when(known && self.models.reading, |body| body.child(self.note("Updating model catalog…", app, cx)))
            .children(self.default_box(app, cx))
    }

    /// Whether new tasks start on the route in use, and the way to have them do so.
    fn default_box(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let pick = RoutePick::in_use(self.route.as_ref().filter(|_| self.in_composer)?)?;
        let is_default = self.route == self.default;
        let take = cx.listener(move |_, _: &bool, _, cx| cx.emit(PickerEvent::Default(pick.clone())));
        let default = Checkbox::new("new-task-default").small().label(t(cx, "New task default")).checked(is_default).disabled(is_default).on_change(take);
        Some(div().px(px(8.)).pt(px(8.)).border_t_1().border_color(app.border_muted).text_size(app.font_ui).child(default))
    }

    fn trigger(&self, id: &'static str, words: impl IntoElement, app: &AppTheme) -> Button {
        Button::new(id).ghost().h(px(28.)).px(px(8.)).disabled(!self.enabled).child(
            h_flex()
                .min_w_0()
                .gap(px(6.))
                .text_size(app.font_ui)
                .child(words)
                .child(Icon::new(IconName::ChevronDown).size(px(12.)).flex_none().text_color(app.icon_muted)),
        )
    }

    fn model_button(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let known = self.in_use();
        let named = self.route.as_ref().and_then(|route| self.names.get(route.provider.as_ref()?).cloned().or_else(|| route.provider_name()));
        let provider = known.map(|model| provider_name(model, &self.names)).or(named);
        let model = known.map(|model| model.name.clone()).or_else(|| self.route.as_ref().map(|route| route.model.clone()));
        let words = h_flex()
            .min_w_0()
            .gap(px(6.))
            .when_some(provider.filter(|_| model.is_some()), |line, provider| line.child(div().flex_none().text_color(app.text_muted).child(provider)))
            .child(div().min_w_0().truncate().text_color(app.text).font_weight(fonts::TITLE).child(match model {
                Some(model) => SharedString::from(model),
                None => t(cx, "Select model"),
            }));
        Popover::new("model-popover")
            .anchor(self.anchor())
            .track_focus(&self.filter.focus_handle(cx))
            .open(self.models_open)
            .on_open_change(cx.listener(|this, open: &bool, window, cx| this.open_models(*open, window, cx)))
            .trigger(self.trigger("pick-model", words, app))
            .when(self.models_open, |popover| popover.child(self.model_list(app, cx)))
    }

    /// The effort in use and the others the model offers. A model without efforts has no button; until the list is known, there
    /// is one when the route names an effort.
    fn effort_button(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let in_use = self.route.as_ref()?.effort.clone();
        let efforts = self.in_use().map(|model| model.efforts.clone());
        if efforts.as_ref().map_or(in_use.is_none(), Vec::is_empty) {
            return None;
        }
        let word = in_use.as_deref().map_or_else(|| t(cx, "Effort"), |effort| effort_word(effort, cx));
        let popover = Popover::new("effort-popover")
            .anchor(self.anchor())
            .open(self.efforts_open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| this.open_efforts(*open, cx)))
            .trigger(self.trigger("pick-effort", div().text_color(app.text_muted).child(word), app));
        if !self.efforts_open {
            return Some(popover);
        }
        let body = v_flex().min_w(px(160.));
        Some(popover.child(match efforts {
            None => body.child(self.none_known(app, cx)),
            Some(efforts) => body.children(efforts.into_iter().enumerate().map(|(at, effort)| {
                let chosen = in_use.as_deref() == Some(effort.as_str());
                self.row(("effort", at), effort_word(&effort, cx), chosen, false, app)
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_effort(&effort, cx)))
            })),
        }))
    }
}

impl Render for ModelPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let model = self.model_button(&app, cx).into_any_element();
        h_flex().min_w_0().child(model).children(self.effort_button(&app, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;

    use super::{Line, ModelChoice, Models, RouteLabel, RoutePick, effort_key, lines, step};

    fn models() -> Vec<ModelChoice> {
        let efforts = json!([{ "value": "low" }, { "value": "high" }, { "value": "max" }]);
        ModelChoice::list(&json!({ "models": [
            { "provider": "anthropic", "providerName": "Anthropic", "id": "claude-opus", "display": "Claude Opus", "effortOptions": efforts, "resolvedEffort": "high" },
            { "provider": "openai", "providerName": "OpenAI", "id": "gpt-6", "display": "GPT-6", "effortOptions": efforts, "savedEffort": "max", "resolvedEffort": "high" },
            { "provider": "anthropic", "providerName": "Anthropic", "id": "claude-haiku", "display": "", "effortOptions": [], "defaultEffort": "high" },
            { "provider": "openai", "id": "old", "hidden": true },
            { "provider": "custom-1", "id": "local" },
            { "id": "no provider" },
        ] }))
    }

    fn words(models: &[ModelChoice], filter: &str) -> Vec<String> {
        let names = HashMap::from([("openai".to_owned(), "OpenAI API".to_owned())]);
        let word = |line| match line {
            Line::Provider(name) => format!("[{name}]"),
            Line::Model(at) => models[at].name.clone(),
        };
        lines(models, &names, filter).into_iter().map(word).collect()
    }

    #[test]
    fn the_list_is_read_as_the_core_gives_it_without_the_hidden_models() {
        let models = models();
        assert_eq!(models.iter().map(|model| model.id.as_str()).collect::<Vec<_>>(), ["claude-opus", "gpt-6", "claude-haiku", "local"]);
        assert_eq!((models[0].effort.as_deref(), models[1].effort.as_deref()), (Some("high"), Some("max")), "the one last chosen wins");
        assert_eq!((models[2].name.as_str(), models[2].effort.as_deref()), ("claude-haiku", None), "an effort the model does not offer is none");
        assert_eq!((models[0].provider_name.as_deref(), &models[3].provider_name), (Some("Anthropic"), &None));
        assert_eq!(ModelChoice::list(&json!([{ "provider": "p", "id": "m" }])).len(), 1, "a bare list");
        assert!(ModelChoice::list(&json!(null)).is_empty());
    }

    #[test]
    fn the_models_stand_under_their_providers_and_the_filter_takes_every_word() {
        let models = models();
        assert_eq!(words(&models, " "), ["[Anthropic]", "Claude Opus", "claude-haiku", "[OpenAI API]", "GPT-6", "[custom-1]", "local"]);
        assert_eq!(words(&models, "anthropic OPUS"), ["[Anthropic]", "Claude Opus"]);
        assert_eq!(words(&models, "api"), ["[OpenAI API]", "GPT-6"]);
        assert!(words(&models, "opus gpt").is_empty());
    }

    #[test]
    fn the_arrows_move_over_the_models_alone() {
        let lines = lines(&models(), &HashMap::new(), "");
        assert_eq!(step(&lines, None, true), Some(1));
        assert_eq!(step(&lines, Some(2), true), Some(4), "past the next provider's name");
        assert_eq!(step(&lines, Some(4), false), Some(2));
        assert_eq!((step(&lines, Some(1), false), step(&lines, Some(6), true)), (Some(1), Some(6)), "not past either end");
        assert_eq!((step(&[], None, true), step(&[], Some(3), true)), (None, None));
    }

    #[test]
    fn a_pick_keeps_the_effort_in_use_when_the_model_offers_it() {
        let models = models();
        assert_eq!(RoutePick::of(&models[0], Some("low")).effort.as_deref(), Some("low"));
        assert_eq!(RoutePick::of(&models[0], Some("minimal")).effort.as_deref(), Some("high"));
        let none = RoutePick::of(&models[2], Some("high"));
        assert_eq!(none.value(), json!({ "provider": "anthropic", "model": "claude-haiku" }));
        let pick = RoutePick::of(&models[1], None);
        assert_eq!(pick.value(), json!({ "provider": "openai", "model": "gpt-6", "effort": "max" }));
        assert!(models[1].is(&pick.label()) && !models[0].is(&pick.label()));
        assert_eq!(RoutePick::in_use(&pick.label()), Some(pick));
        assert_eq!(RoutePick::in_use(&RouteLabel { provider: None, model: "m".into(), effort: None }), None);
    }

    #[test]
    fn a_quick_read_is_followed_by_a_full_one_unless_it_was_all() {
        let rows = |ids: &[&str], all: bool| json!(ids.iter().map(|id| json!({ "provider": "p", "id": id, "catalogComplete": all })).collect::<Vec<_>>());
        let state = |models: &Models| (models.known.len(), models.reading, models.failed);
        let mut models = Models { reading: true, ..Models::default() };
        assert!(!models.read(Some(&rows(&[], true)), true), "an empty quick answer says nothing");
        assert!(!models.read(Some(&rows(&["a"], false)), true));
        assert_eq!(state(&models), (1, true, false));
        assert!(models.read(Some(&rows(&["a", "b"], false)), false));
        assert_eq!(state(&models), (2, false, false));

        models.reading = true;
        assert!(!models.read(Some(&rows(&["a"], false)), true));
        assert_eq!(state(&models), (2, true, false), "a quick answer with less takes nothing away");
        assert!(models.read(None, false));
        assert_eq!(state(&models), (2, false, true), "nor does a failed read");
        assert!(models.read(Some(&rows(&["a"], true)), true));
        assert_eq!(state(&models), (1, false, false));
    }

    #[test]
    fn an_effort_is_named_by_the_catalog() {
        assert_eq!([effort_key("high"), effort_key("XHIGH"), effort_key("turbo")], [Some("Effort: High"), Some("Effort: XHigh"), None]);
    }
}
