//! The composer's model and effort pickers (ComposerFooter.tsx, model-controls.tsx): the connected providers as `model/list`
//! gives them, the models of the one that is chosen, a filter over all of them, and the efforts of the model in use. Beside
//! them is the switch for Daybreak where the model has it. A pick is the open session's, or the one new task's; the box under
//! the list makes it what new tasks start on.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;

use coy_i18n::Arg;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, MoveDown, MoveLeft, MoveRight, MoveUp};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::composer::RouteLabel;
use crate::fonts;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::working_mark::WorkingMark;

/// What is chosen for a model beside its effort, by the parameter's id.
pub type Parameters = BTreeMap<String, String>;

/// A `modelParameters` value; `None` when there is none.
pub fn parameters(value: &Value) -> Option<Parameters> {
    let entries = value.as_object()?.iter();
    Some(entries.filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned()))).collect())
}

/// The parameter that has every request ask OpenAI for an access program. The core offers it on the models for which the
/// signed-in account has one.
const DAYBREAK: &str = "daybreak";
const DAYBREAK_OFF: &str = "off";

/// The access program that a value of [`DAYBREAK`] asks for, by OpenAI's name.
fn daybreak_name(value: &str) -> Option<&'static str> {
    match value {
        "on" => Some("Daybreak Blue"),
        "red" => Some("Daybreak Red"),
        _ => None,
    }
}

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
    /// What was last chosen for it beside the effort.
    pub parameters: Parameters,
    /// The values of [`DAYBREAK`] that turn it on.
    pub daybreak: Vec<String>,
    pub answers: Answers,
}

/// What a model answers with. A task runs on one that writes; auto mode's first judge may be one that only gives a probability.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Answers {
    #[default]
    Words,
    Probability,
    Either,
}

impl ModelChoice {
    /// A model of which no more is known than its names.
    pub fn plain(provider: &str, id: &str, name: Option<&str>) -> ModelChoice {
        ModelChoice {
            provider: provider.to_owned(),
            provider_name: None,
            id: id.to_owned(),
            name: name.unwrap_or(id).to_owned(),
            efforts: Vec::new(),
            effort: None,
            parameters: Parameters::default(),
            daybreak: Vec::new(),
            answers: Answers::Words,
        }
    }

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
        let daybreak = row["modelParameterOptions"].as_array().into_iter().flatten().filter(|parameter| parameter["id"] == DAYBREAK);
        let daybreak = daybreak.flat_map(|parameter| parameter["options"].as_array().into_iter().flatten());
        Some(ModelChoice {
            provider_name: text("providerName"),
            name: text("display").or_else(|| text("name")).unwrap_or_else(|| id.clone()),
            provider,
            id,
            efforts,
            effort,
            parameters: parameters(&row["savedModelParameters"]).unwrap_or_default(),
            daybreak: daybreak.filter_map(|option| option["value"].as_str()).filter(|value| daybreak_name(value).is_some()).map(str::to_owned).collect(),
            answers: Answers::Words,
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
    /// `None` leaves them to the core, which takes those last chosen for the model.
    pub parameters: Option<Parameters>,
}

impl RoutePick {
    /// `model`, on the effort in use when it offers that one, else on its own, with the parameters last chosen for it.
    pub fn of(model: &ModelChoice, in_use: Option<&str>) -> RoutePick {
        let kept = in_use.filter(|effort| model.efforts.iter().any(|offered| offered == effort)).map(str::to_owned);
        let effort = kept.or_else(|| model.effort.clone());
        RoutePick { provider: model.provider.clone(), model: model.id.clone(), effort, parameters: Some(model.parameters.clone()) }
    }

    /// The route in use, for a call that has to name it; `None` while its provider is not known.
    pub fn in_use(route: &RouteLabel) -> Option<RoutePick> {
        Some(RoutePick { provider: route.provider.clone()?, model: route.model.clone(), effort: route.effort.clone(), parameters: route.parameters.clone() })
    }

    pub fn label(&self) -> RouteLabel {
        RouteLabel { provider: Some(self.provider.clone()), model: self.model.clone(), effort: self.effort.clone(), parameters: self.parameters.clone() }
    }

    /// The core's `ModelSelection`.
    pub fn value(&self) -> Value {
        let mut route = json!({ "provider": self.provider, "model": self.model });
        if let Some(effort) = &self.effort {
            route["effort"] = json!(effort);
        }
        // An empty set too: without one the core would take those that another session chose for the model.
        if let Some(parameters) = &self.parameters {
            route["modelParameters"] = json!(parameters);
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

/// A provider that has models.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Card {
    id: String,
    name: String,
    models: usize,
}

/// The providers, in the order the core lists them.
fn cards(models: &[ModelChoice], names: &HashMap<String, String>) -> Vec<Card> {
    let mut cards: Vec<Card> = Vec::new();
    for model in models {
        match cards.iter_mut().find(|card| card.id == model.provider) {
            Some(card) => card.models += 1,
            None => cards.push(Card { id: model.provider.clone(), name: provider_name(model, names), models: 1 }),
        }
    }
    cards
}

/// The models of `provider`; while something is typed, those of every provider that hold each word of it, under their
/// providers' names.
fn lines(models: &[ModelChoice], names: &HashMap<String, String>, provider: Option<&str>, filter: &str) -> Vec<Line> {
    let words: Vec<String> = filter.to_lowercase().split_whitespace().map(str::to_owned).collect();
    if words.is_empty() {
        return (0..models.len()).filter(|at| Some(models[*at].provider.as_str()) == provider).map(Line::Model).collect();
    }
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
/// The lines a list shows at once.
const SHOWN: usize = 11;

/// The list that the arrow keys move in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Column {
    Providers,
    Models,
}

pub struct ModelPicker {
    models: Models,
    names: Names,
    route: Option<RouteLabel>,
    /// The route new tasks start on.
    default: Option<RouteLabel>,
    /// The connection takes a pick.
    enabled: bool,
    filter: Entity<InputState>,
    cards: Vec<Card>,
    /// The provider whose models are listed.
    provider: Option<String>,
    column: Column,
    lines: Vec<Line>,
    /// The line Enter picks.
    marked: Option<usize>,
    list: UniformListScrollHandle,
    card_list: ScrollHandle,
    models_open: bool,
    efforts_open: bool,
    daybreak_open: bool,
    /// In the composer, whose lists open upwards and offer to make a route the default for new tasks.
    in_composer: bool,
    /// The composer has no room for more than the model's name and the pictures.
    narrow: bool,
    /// What the button says while no model is chosen.
    unset: &'static str,
    _subscription: Subscription,
}

impl EventEmitter<PickerEvent> for ModelPicker {}

impl ModelPicker {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(cx, "Search models…");
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscription = cx.subscribe_in(&filter, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::Change => this.refilter(cx),
            InputEvent::PressEnter { .. } => this.enter(cx),
            _ => {}
        });
        ModelPicker {
            models: Models::default(),
            names: Names::default(),
            route: None,
            default: None,
            enabled: false,
            filter,
            cards: Vec::new(),
            provider: None,
            column: Column::Models,
            lines: Vec::new(),
            marked: None,
            list: UniformListScrollHandle::new(),
            card_list: ScrollHandle::new(),
            models_open: false,
            efforts_open: false,
            daybreak_open: false,
            in_composer: true,
            narrow: false,
            unset: "Select model",
            _subscription: subscription,
        }
    }

    /// A picker on a settings page: the lists open below it, and a pick is that setting's alone.
    pub fn for_settings(window: &mut Window, cx: &mut Context<Self>) -> Self {
        ModelPicker { in_composer: false, ..Self::new(window, cx) }
    }

    /// `words` stand on the button while no model is chosen, for a setting that then means something.
    pub fn while_unset(self, words: &'static str) -> Self {
        ModelPicker { unset: words, ..self }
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
            self.daybreak_open &= enabled;
            cx.notify();
        }
    }

    pub fn set_narrow(&mut self, narrow: bool, cx: &mut Context<Self>) {
        if self.narrow != narrow {
            self.narrow = narrow;
            cx.notify();
        }
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        if self.models != models || self.names != names {
            let marked = self.marked.and_then(|at| self.model_at(at)).cloned();
            (self.models, self.names) = (models, names);
            self.cards = cards(&self.models.known, &self.names);
            if !self.cards.iter().any(|card| self.provider.as_ref() == Some(&card.id)) {
                self.start_on_provider();
            }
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

    /// Has the list begin with the provider in use, or with the only one. Otherwise a provider is to be chosen first.
    fn start_on_provider(&mut self) {
        let in_use = self.route.as_ref().and_then(|route| route.provider.as_ref());
        let card = self.cards.iter().find(|card| self.cards.len() == 1 || in_use == Some(&card.id));
        self.provider = card.map(|card| card.id.clone());
        self.column = if self.provider.is_some() { Column::Models } else { Column::Providers };
    }

    fn typed(&self, cx: &App) -> bool {
        !self.filter.read(cx).value().trim().is_empty()
    }

    /// Whether the arrow keys are among the providers.
    fn among_providers(&self, cx: &App) -> bool {
        self.column == Column::Providers && self.cards.len() > 1 && !self.typed(cx)
    }

    /// Lists the models of `provider`.
    fn show_provider(&mut self, at: usize, column: Column, cx: &mut Context<Self>) {
        let Some(card) = self.cards.get(at) else { return };
        self.provider = Some(card.id.clone());
        self.column = column;
        self.card_list.scroll_to_item(at);
        self.refilter(cx);
    }

    /// Lists the models of the provider, on the one in use; or what the filter leaves, on its first line.
    fn refilter(&mut self, cx: &mut Context<Self>) {
        let filter = self.filter.read(cx).value().to_string();
        self.lines = lines(&self.models.known, &self.names, self.provider.as_deref(), &filter);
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
            self.start_on_provider();
            if let Some(at) = self.cards.iter().position(|card| self.provider.as_ref() == Some(&card.id)) {
                self.card_list.scroll_to_item(at);
            }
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

    /// Enter goes from a provider to its models, and takes the marked one of them.
    fn enter(&mut self, cx: &mut Context<Self>) {
        if self.among_providers(cx) {
            if self.provider.is_some() {
                self.column = Column::Models;
                cx.notify();
            }
        } else if let Some(line) = self.marked {
            self.pick_line(line, cx);
        }
    }

    /// The arrow up or down: another provider, or another model.
    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        if self.among_providers(cx) {
            let last = self.cards.len() - 1;
            let at = match self.cards.iter().position(|card| self.provider.as_ref() == Some(&card.id)) {
                None => 0,
                Some(at) if down => (at + 1).min(last),
                Some(at) => at.saturating_sub(1),
            };
            self.show_provider(at, Column::Providers, cx);
        } else if let Some(line) = step(&self.lines, self.marked, down) {
            self.mark(line, cx);
        }
        cx.stop_propagation();
    }

    /// The arrow left or right goes between the providers and the models, unless there is a text for it to move in.
    fn turn(&mut self, column: Column, cx: &mut Context<Self>) {
        if self.cards.len() > 1 && self.provider.is_some() && !self.typed(cx) {
            self.column = column;
            cx.stop_propagation();
            cx.notify();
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
            let pick = RoutePick { effort: Some(effort.to_owned()), parameters: self.parameters(), ..RoutePick::of(model, None) };
            cx.emit(PickerEvent::Picked(pick));
        }
        cx.notify();
    }

    /// The parameters of the route in use, as far as they are known.
    fn parameters(&self) -> Option<Parameters> {
        let named = self.route.as_ref().and_then(|route| route.parameters.clone());
        named.or_else(|| Some(self.in_use()?.parameters.clone()))
    }

    /// Whether the model in use can ask for Daybreak.
    pub fn offers_daybreak(&self) -> bool {
        self.in_use().is_some_and(|model| !model.daybreak.is_empty())
    }

    /// The value of [`DAYBREAK`] in use, `None` while it is off.
    fn daybreak_in_use(&self) -> Option<String> {
        let chosen = self.parameters()?.remove(DAYBREAK)?;
        self.in_use()?.daybreak.contains(&chosen).then_some(chosen)
    }

    /// The program that the model in use has while Daybreak is off; `Daybreak` where it has both.
    pub fn daybreak_to_offer(&self) -> Option<&'static str> {
        match self.in_use().filter(|_| self.daybreak_in_use().is_none())?.daybreak.as_slice() {
            [] => None,
            [only] => daybreak_name(only),
            _ => Some("Daybreak"),
        }
    }

    /// Turns Daybreak on or off; where the account has both programs, shows them.
    pub fn switch_daybreak(&mut self, cx: &mut Context<Self>) {
        let Some(offered) = self.in_use().map(|model| model.daybreak.clone()).filter(|_| self.enabled) else { return };
        match offered.as_slice() {
            [] => {}
            [only] => {
                let value = if self.daybreak_in_use().is_some() { DAYBREAK_OFF } else { only };
                self.set_daybreak(value, cx);
            }
            _ => {
                self.daybreak_open = true;
                cx.notify();
            }
        }
    }

    fn set_daybreak(&mut self, value: &str, cx: &mut Context<Self>) {
        self.daybreak_open = false;
        if let Some(route) = self.route.as_ref().and_then(RoutePick::in_use) {
            let mut parameters = self.parameters().unwrap_or_default();
            parameters.insert(DAYBREAK.to_owned(), value.to_owned());
            cx.emit(PickerEvent::Picked(RoutePick { parameters: Some(parameters), ..route }));
        }
        cx.notify();
    }

    fn row(&self, id: impl Into<ElementId>, words: SharedString, chosen: bool, marked: bool, app: &AppTheme) -> Stateful<Div> {
        self.row_with(id, words, None, chosen, marked, app)
    }

    /// A line of a list, with `more` about it before the mark of the chosen one.
    fn row_with(&self, id: impl Into<ElementId>, words: SharedString, more: Option<Div>, chosen: bool, marked: bool, app: &AppTheme) -> Stateful<Div> {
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
            .children(more)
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
                let marked = self.marked == Some(at) && !self.among_providers(cx);
                let more = match model.answers {
                    Answers::Words => (!model.daybreak.is_empty()).then(|| SharedString::new_static("Daybreak")),
                    Answers::Probability | Answers::Either => Some(t(cx, "Probability")),
                };
                let more = more.map(|words| div().flex_none().text_size(app.font_micro).text_color(app.text_muted).child(words));
                let row = self.row_with(("model", at), SharedString::from(model.name.clone()), more, chosen, marked, app);
                Some(row.on_click(cx.listener(move |this, _, _, cx| this.pick_line(at, cx))).into_any_element())
            }
        });
        rows.collect()
    }

    /// The providers, one of which has its models beside them.
    fn provider_list(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let among = self.among_providers(cx);
        let in_use = self.route.as_ref().and_then(|route| route.provider.as_ref());
        let cards = self.cards.iter().enumerate().map(|(at, card)| {
            let shown = self.provider.as_ref() == Some(&card.id);
            let count = t_with(cx, "Models: {{total}}", &[("total", Arg::Int(card.models as i64))]);
            let words = v_flex()
                .min_w_0()
                .flex_1()
                .child(
                    div().w_full().truncate().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(SharedString::from(card.name.clone())),
                )
                .child(div().text_size(app.font_micro).line_height(app.line_meta).text_color(app.text_muted).child(count));
            h_flex()
                .id(("provider", at))
                .w_full()
                .flex_none()
                .px(px(10.))
                .py(px(6.))
                .gap(px(8.))
                .rounded(app.radius_md)
                .border_1()
                .border_color(if shown && among { app.accent_bg } else { app.border_muted })
                .cursor_pointer()
                .when(shown, |row| row.bg(app.pressed))
                .hover(|style| style.bg(app.hover))
                .child(words)
                .when(in_use == Some(&card.id), |row| row.child(Icon::new(IconName::Check).size(px(14.)).flex_none().text_color(app.text_muted)))
                .child(Icon::new(IconName::ChevronRight).size(px(12.)).flex_none().text_color(app.icon_muted))
                .on_click(cx.listener(move |this, _, _, cx| this.show_provider(at, Column::Models, cx)))
        });
        v_flex().id("providers").w(px(208.)).h_full().flex_none().gap(px(4.)).overflow_y_scroll().track_scroll(&self.card_list).children(cards)
    }

    fn model_list(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let known = !self.models.known.is_empty();
        let (typed, several) = (self.typed(cx), self.cards.len() > 1);
        let list = (!self.lines.is_empty()).then(|| {
            let theme = app.clone();
            uniform_list("models", self.lines.len(), cx.processor(move |this, range, _, cx| this.model_lines(range, &theme, cx)))
                .track_scroll(&self.list)
                .h(px(if several { SHOWN } else { self.lines.len().min(SHOWN) } as f32 * LINE))
        });
        let empty = list.is_none().then(|| self.note(if typed { "No matching models." } else { "Pick provider" }, app, cx));
        let models = v_flex().min_w_0().flex_1().children(list).children(empty);
        let body = h_flex().items_start().gap(px(8.)).when(several, |body| body.h(px(SHOWN as f32 * LINE)));
        let body = body.when(several && !typed, |body| body.child(self.provider_list(app, cx))).child(models);
        v_flex()
            .w(px(if several { 520. } else { 320. }))
            .gap(px(6.))
            // Before the filter field, for which the arrows are its own.
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.step(true, cx)))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.step(false, cx)))
            .capture_action(cx.listener(|this, _: &MoveLeft, _, cx| this.turn(Column::Providers, cx)))
            .capture_action(cx.listener(|this, _: &MoveRight, _, cx| this.turn(Column::Models, cx)))
            .child(Input::new(&self.filter).small().prefix(Icon::new(IconName::Search).size(px(14.)).text_color(app.icon_muted)))
            .child(if known { body.into_any_element() } else { self.none_known(app, cx) })
            .when(known && self.models.reading, |body| body.child(self.note("Updating model catalog…", app, cx)))
            .children(self.default_box(app, cx))
    }

    /// Whether new tasks start on the route in use, and the way to have them do so.
    fn default_box(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let pick = RoutePick { parameters: self.parameters(), ..RoutePick::in_use(self.route.as_ref().filter(|_| self.in_composer)?)? };
        // Parameters that the default does not name are those last chosen for its model, which are the ones in use.
        let default = self.default.clone().map(|route| RouteLabel { parameters: route.parameters.or_else(|| self.parameters()), ..route });
        let is_default = default == Some(pick.label());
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
            .when_some(provider.filter(|_| model.is_some() && !self.narrow), |line, provider| {
                line.child(div().flex_none().text_color(app.text_muted).child(provider))
            })
            .child(div().min_w_0().truncate().text_color(app.text).font_weight(fonts::TITLE).child(match model {
                Some(model) => SharedString::from(model),
                None => t(cx, self.unset),
            }));
        // Where the row is too narrow, the model's name gives way and what stands beside it does not.
        Popover::new("model-popover")
            .trigger_style(StyleRefinement::default().min_w_0())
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
            .trigger_style(StyleRefinement::default().flex_none())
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

impl ModelPicker {
    /// The switch for Daybreak, in the composer, on a model that has it. Where the account has one program a click turns it on or
    /// off, else there is a list.
    fn daybreak_button(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let offered = self.in_use().filter(|_| self.in_composer)?.daybreak.clone();
        let in_use = self.daybreak_in_use();
        let ink = if in_use.is_some() { app.accent_ink } else { app.text_muted };
        let words = h_flex()
            .gap(px(6.))
            .text_size(app.font_ui)
            .text_color(ink)
            .child(Icon::new(AssetIcon::Sunrise).size(px(14.)).flex_none().text_color(ink))
            .when(!self.narrow, |words| words.child(in_use.as_deref().and_then(daybreak_name).unwrap_or("Daybreak")))
            .when(offered.len() > 1, |words| words.child(Icon::new(IconName::ChevronDown).size(px(12.)).flex_none().text_color(app.icon_muted)));
        let tooltip = t(cx, "Broader access for defensive cybersecurity work");
        let button = Button::new("daybreak").ghost().h(px(28.)).px(px(8.)).disabled(!self.enabled).child(words).tooltip(tooltip);
        match offered.len() {
            0 => None,
            1 => Some(button.on_click(cx.listener(|this, _, _, cx| this.switch_daybreak(cx))).into_any_element()),
            _ => {
                let popover = Popover::new("daybreak-popover")
                    .trigger_style(StyleRefinement::default().flex_none())
                    .anchor(self.anchor())
                    .open(self.daybreak_open)
                    .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                        this.daybreak_open = *open && this.enabled;
                        cx.notify();
                    }))
                    .trigger(button);
                let rows = [DAYBREAK_OFF.to_owned()].into_iter().chain(offered).enumerate().map(|(at, value)| {
                    let chosen = in_use.as_deref().unwrap_or(DAYBREAK_OFF) == value;
                    let word = daybreak_name(&value).map_or_else(|| t(cx, "Off"), SharedString::from);
                    self.row(("daybreak", at), word, chosen, false, app).on_click(cx.listener(move |this, _, _, cx| this.set_daybreak(&value, cx)))
                });
                let rows: Vec<_> = rows.collect();
                Some(popover.when(self.daybreak_open, |popover| popover.child(v_flex().min_w(px(180.)).children(rows))).into_any_element())
            }
        }
    }
}

impl Render for ModelPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let model = self.model_button(&app, cx).into_any_element();
        h_flex().min_w_0().child(model).children(self.effort_button(&app, cx)).children(self.daybreak_button(&app, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;

    use super::{Line, ModelChoice, Models, Parameters, RouteLabel, RoutePick, cards, effort_key, lines, step};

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
        lines(models, &names, Some("anthropic"), filter).into_iter().map(word).collect()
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
    fn a_provider_has_its_models_and_the_filter_takes_every_word_of_all_of_them() {
        let models = models();
        let names = HashMap::from([("openai".to_owned(), "OpenAI API".to_owned())]);
        let providers = cards(&models, &names);
        assert_eq!(
            providers.iter().map(|card| (card.id.as_str(), card.name.as_str(), card.models)).collect::<Vec<_>>(),
            [("anthropic", "Anthropic", 2), ("openai", "OpenAI API", 1), ("custom-1", "custom-1", 1)]
        );
        assert_eq!(words(&models, " "), ["Claude Opus", "claude-haiku"]);
        assert!(lines(&models, &names, None, "").is_empty(), "a provider is chosen first");
        assert_eq!(words(&models, "a"), ["[Anthropic]", "Claude Opus", "claude-haiku", "[OpenAI API]", "GPT-6", "[custom-1]", "local"]);
        assert_eq!(words(&models, "anthropic OPUS"), ["[Anthropic]", "Claude Opus"]);
        assert_eq!(words(&models, "api"), ["[OpenAI API]", "GPT-6"]);
        assert!(words(&models, "opus gpt").is_empty());
    }

    #[test]
    fn the_arrows_move_over_the_models_alone() {
        let lines = lines(&models(), &HashMap::new(), None, "a");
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
        assert_eq!(none.value(), json!({ "provider": "anthropic", "model": "claude-haiku", "modelParameters": {} }));
        let pick = RoutePick::of(&models[1], None);
        assert_eq!(pick.value(), json!({ "provider": "openai", "model": "gpt-6", "effort": "max", "modelParameters": {} }));
        assert!(models[1].is(&pick.label()) && !models[0].is(&pick.label()));
        assert_eq!(RoutePick::in_use(&pick.label()), Some(pick));
        assert_eq!(RoutePick::in_use(&RouteLabel { model: "m".into(), ..RouteLabel::default() }), None);
    }

    #[test]
    fn daybreak_is_offered_as_the_core_lists_it_and_goes_with_the_pick() {
        let row = |values: &[&str], saved: serde_json::Value| {
            let options: Vec<_> = values.iter().map(|value| json!({ "value": value, "label": value })).collect();
            json!([{ "provider": "openai-oauth", "id": "gpt-6", "savedModelParameters": saved,
                "modelParameterOptions": [{ "id": "verbosity", "options": [{ "value": "on" }] }, { "id": "daybreak", "options": options }] }])
        };
        let read = |values: &[&str], saved| ModelChoice::list(&row(values, saved)).remove(0);
        assert_eq!(read(&["off", "on"], json!({})).daybreak, ["on"]);
        assert_eq!(read(&["off", "on", "red", "later"], json!({})).daybreak, ["on", "red"], "a program without a name is left out");
        assert!(models().iter().all(|model| model.daybreak.is_empty()));

        let model = read(&["off", "on"], json!({ "daybreak": "on", "verbosity": "low", "odd": 1 }));
        let pick = RoutePick::of(&model, None);
        assert_eq!(pick.parameters, Some(Parameters::from([("daybreak".into(), "on".into()), ("verbosity".into(), "low".into())])));
        assert_eq!(pick.value()["modelParameters"], json!({ "daybreak": "on", "verbosity": "low" }));
        assert_eq!(RouteLabel::from_value(&pick.value()), Some(pick.label()), "the core's answer is read back");
        assert_eq!(RoutePick { parameters: None, ..pick }.value().get("modelParameters"), None, "what is not known is not cleared");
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
