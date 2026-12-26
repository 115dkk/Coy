//! The composer's model and effort pickers (ComposerFooter.tsx, model-controls.tsx): the connected providers as `model/list`
//! gives them, the models of the one that is chosen, a filter over all of them, and the efforts of the model in use. Beside
//! them is the switch for Daybreak where the model has it. A pick is the open session's, or the one new task's; the box under
//! the list makes it what new tasks start on.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use coy_i18n::Arg;
pub use coy_presentation::models::{Answers, ModelChoice, Models, Parameters, parameters};
use coy_presentation::models::{Card, DAYBREAK, Line, cards, daybreak_name, lines, provider_name, step};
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

const DAYBREAK_OFF: &str = "off";

pub fn matches_route(model: &ModelChoice, route: &RouteLabel) -> bool {
    model.id == route.model && route.provider.as_deref() == Some(model.provider.as_str())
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

/// The providers' names by their ids.
pub type Names = Rc<HashMap<String, String>>;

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
pub enum PickerEvent {
    /// A list was opened: read the models.
    Opened,
    Picked(RoutePick),
    /// The line that stands for no model was picked ([`ModelPicker::set_none`]).
    Unset,
    /// New tasks shall start on this one.
    Default(RoutePick),
    /// There is no model to pick: show where a provider is connected.
    Providers,
}

/// A model was picked in a list that was opened for a stopped turn ([`ModelPicker::open_to_go_on`]). The turn goes on in it at once.
pub struct GoesOnIn(pub RoutePick);

const LINE: f32 = 30.0;
/// The lines a list shows at once.
const SHOWN: usize = 11;

/// Whether a model cannot go on in place of the one that was stopped.
pub type LeftOut = Rc<dyn Fn(&ModelChoice) -> bool>;

/// The list that the arrow keys move in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Column {
    Providers,
    Models,
}

pub struct ModelPicker {
    models: Models,
    /// Those of them that the lists have.
    listed: Rc<Vec<ModelChoice>>,
    /// While the list is open for a stopped turn: what it leaves out.
    to_go_on: Option<LeftOut>,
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
    /// What the line over the models says that takes the model away, in a setting that can do without one.
    none: Option<&'static str>,
    /// Enter picks that line instead.
    on_none: bool,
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

impl EventEmitter<GoesOnIn> for ModelPicker {}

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
            listed: Rc::default(),
            to_go_on: None,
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
            none: None,
            on_none: false,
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

    /// Whether the setting can do without a model, and what that is called: on a line over the models, and on the button while there is none.
    pub fn set_none(&mut self, words: Option<&'static str>, cx: &mut Context<Self>) {
        if self.none != words {
            (self.none, self.on_none) = (words, false);
            cx.notify();
        }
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

    /// The route in use, for a call that has to name it.
    pub fn route_in_use(&self) -> Option<RoutePick> {
        RoutePick::in_use(self.route.as_ref()?)
    }

    pub fn route(&self) -> Option<&RouteLabel> {
        self.route.as_ref()
    }

    pub fn has_route(&self) -> bool {
        self.route.is_some()
    }

    /// Whether the connection takes a pick; an open list closes when it no longer does.
    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.models_closed(cx);
            }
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
            self.list_models();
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

    /// Has the lists hold the models that can be picked now.
    fn list_models(&mut self) {
        self.listed = match &self.to_go_on {
            Some(left_out) => Rc::new(self.models.known.iter().filter(|model| !left_out(model)).cloned().collect()),
            None => self.models.known.clone(),
        };
        self.cards = cards(&self.listed, &self.names);
    }

    fn model_at(&self, line: usize) -> Option<&ModelChoice> {
        match self.lines.get(line)? {
            Line::Model(at) => self.listed.get(*at),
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
        // The one in use may be the one that is left out.
        let card = card.or_else(|| self.cards.first().filter(|_| self.to_go_on.is_some()));
        self.provider = card.map(|card| card.id.clone());
        self.column = if self.provider.is_some() { Column::Models } else { Column::Providers };
    }

    fn typed(&self, cx: &App) -> bool {
        !self.filter.read(cx).value().trim().is_empty()
    }

    /// Whether the arrow keys are among the providers.
    fn among_providers(&self, cx: &App) -> bool {
        self.column == Column::Providers && self.cards.len() > 1 && !self.typed(cx) && !self.on_none
    }

    /// Whether the arrow up leads from here to the line that stands for no model.
    fn is_under_none(&self, cx: &App) -> bool {
        let first = match self.among_providers(cx) {
            true => self.cards.first().is_none_or(|card| self.provider.as_ref().is_none_or(|shown| *shown == card.id)),
            false => step(&self.lines, self.marked, false) == self.marked,
        };
        self.none.is_some() && !self.typed(cx) && first
    }

    /// Lists the models of `provider`.
    fn show_provider(&mut self, at: usize, column: Column, cx: &mut Context<Self>) {
        let Some(card) = self.cards.get(at) else { return };
        self.provider = Some(card.id.clone());
        (self.column, self.on_none) = (column, false);
        self.card_list.scroll_to_item(at);
        self.refilter(cx);
    }

    /// Lists the models of the provider, on the one in use; or what the filter leaves, on its first line.
    fn refilter(&mut self, cx: &mut Context<Self>) {
        let filter = self.filter.read(cx).value().to_string();
        self.lines = lines(&self.listed, &self.names, self.provider.as_deref(), &filter);
        let in_use = self.route.as_ref().filter(|_| filter.trim().is_empty());
        let in_use = in_use.and_then(|route| (0..self.lines.len()).find(|at| self.model_at(*at).is_some_and(|model| matches_route(model, route))));
        self.marked = in_use.or_else(|| step(&self.lines, None, true));
        self.on_none &= filter.trim().is_empty();
        if let Some(marked) = self.marked {
            self.list.scroll_to_item(marked, ScrollStrategy::Center);
        }
        cx.notify();
    }

    /// The model in use, once the list is known.
    pub fn in_use(&self) -> Option<&ModelChoice> {
        let route = self.route.as_ref()?;
        self.models.known.iter().find(|model| matches_route(model, route))
    }

    /// Opens the list for a stopped turn, without the models that `left_out` says cannot go on with it.
    pub fn open_to_go_on(&mut self, left_out: LeftOut, window: &mut Window, cx: &mut Context<Self>) {
        if self.enabled {
            self.to_go_on = Some(left_out);
            self.list_models();
            self.open_models(true, window, cx);
        }
    }

    /// The list is closed, or is about to be. The next one is for the composer again.
    fn models_closed(&mut self, cx: &mut Context<Self>) {
        self.models_open = false;
        if self.to_go_on.take().is_some() {
            self.list_models();
            self.start_on_provider();
            self.refilter(cx);
        }
    }

    pub fn open_models(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.models_open = open && self.enabled;
        if !self.models_open {
            self.models_closed(cx);
        } else {
            self.filter.update(cx, |filter, cx| filter.set_value("", window, cx));
            self.start_on_provider();
            self.on_none = self.none.is_some() && self.route.is_none();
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
        if self.on_none {
            self.pick_none(cx);
        } else if self.among_providers(cx) {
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
        if !down && (self.on_none || self.is_under_none(cx)) {
            self.on_none = true;
            cx.notify();
        } else if std::mem::take(&mut self.on_none) && !(self.among_providers(cx) && self.provider.is_none()) {
            // What was marked before is so again.
            cx.notify();
        } else if self.among_providers(cx) {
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
        if self.cards.len() > 1 && self.provider.is_some() && !self.typed(cx) && !self.on_none {
            self.column = column;
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn pick_line(&mut self, line: usize, cx: &mut Context<Self>) {
        let Some(model) = self.model_at(line) else { return };
        let same = self.route.as_ref().is_some_and(|route| matches_route(model, route));
        let pick = RoutePick::of(model, self.route.as_ref().and_then(|route| route.effort.as_deref()));
        let goes_on = self.to_go_on.is_some();
        self.models_closed(cx);
        if goes_on {
            cx.emit(GoesOnIn(pick));
        } else if !same {
            cx.emit(PickerEvent::Picked(pick));
        }
        cx.notify();
    }

    fn pick_none(&mut self, cx: &mut Context<Self>) {
        self.models_open = false;
        if self.route.is_some() {
            cx.emit(PickerEvent::Unset);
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
                let chosen = self.route.as_ref().is_some_and(|route| matches_route(model, route));
                let marked = self.marked == Some(at) && !self.among_providers(cx) && !self.on_none;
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
        let known = !self.listed.is_empty();
        let title = self.to_go_on.as_ref().map(|_| {
            let title = div().px(px(8.)).pt(px(2.)).text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text);
            title.child(t(cx, "Continue in another model"))
        });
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
        let none = self.none.filter(|_| !typed).map(|words| {
            self.row("no-model", t(cx, words), self.route.is_none(), self.on_none, app).on_click(cx.listener(|this, _, _, cx| this.pick_none(cx)))
        });
        v_flex()
            .w(px(if several { 520. } else { 320. }))
            .gap(px(6.))
            // Before the filter field, for which the arrows are its own.
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.step(true, cx)))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.step(false, cx)))
            .capture_action(cx.listener(|this, _: &MoveLeft, _, cx| this.turn(Column::Providers, cx)))
            .capture_action(cx.listener(|this, _: &MoveRight, _, cx| this.turn(Column::Models, cx)))
            .children(title)
            .child(Input::new(&self.filter).small().prefix(Icon::new(IconName::Search).size(px(14.)).text_color(app.icon_muted)))
            .children(none)
            .child(if known { body.into_any_element() } else { self.none_known(app, cx) })
            .when(known && self.models.reading, |body| body.child(self.note("Updating model catalog…", app, cx)))
            .children(self.default_box(app, cx))
    }

    /// Whether new tasks start on the route in use, and the way to have them do so.
    fn default_box(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        // A list for a stopped turn is about that turn alone.
        let route = self.route.as_ref().filter(|_| self.in_composer && self.to_go_on.is_none())?;
        let pick = RoutePick { parameters: self.parameters(), ..RoutePick::in_use(route)? };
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
                None => t(cx, self.none.unwrap_or(self.unset)),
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
    use serde_json::json;

    use super::{ModelChoice, RouteLabel, RoutePick, effort_key, matches_route};

    #[test]
    fn a_pick_keeps_the_effort_in_use_when_the_model_offers_it() {
        let models = ModelChoice::list(&json!([
            { "provider": "anthropic", "id": "claude-opus", "effortOptions": [{ "value": "low" }, { "value": "high" }], "resolvedEffort": "high" },
            { "provider": "openai", "id": "gpt-6", "effortOptions": [{ "value": "max" }], "savedEffort": "max" },
            { "provider": "anthropic", "id": "claude-haiku" },
        ]));
        assert_eq!(RoutePick::of(&models[0], Some("low")).effort.as_deref(), Some("low"));
        assert_eq!(RoutePick::of(&models[0], Some("minimal")).effort.as_deref(), Some("high"));
        let none = RoutePick::of(&models[2], Some("high"));
        assert_eq!(none.value(), json!({ "provider": "anthropic", "model": "claude-haiku", "modelParameters": {} }));
        let pick = RoutePick::of(&models[1], None);
        assert_eq!(pick.value(), json!({ "provider": "openai", "model": "gpt-6", "effort": "max", "modelParameters": {} }));
        assert!(matches_route(&models[1], &pick.label()) && !matches_route(&models[0], &pick.label()));
        assert_eq!(RoutePick::in_use(&pick.label()), Some(pick));
        assert_eq!(RoutePick::in_use(&RouteLabel { model: "m".into(), ..RouteLabel::default() }), None);
    }

    #[test]
    fn saved_parameters_go_with_the_pick() {
        let model = ModelChoice::list(&json!([{
            "provider": "openai-oauth", "id": "gpt-6", "savedModelParameters": { "daybreak": "on", "verbosity": "low", "odd": 1 }
        }]))
        .remove(0);
        let pick = RoutePick::of(&model, None);
        assert_eq!(pick.parameters, Some(super::Parameters::from([("daybreak".into(), "on".into()), ("verbosity".into(), "low".into())])));
        assert_eq!(pick.value()["modelParameters"], json!({ "daybreak": "on", "verbosity": "low" }));
        assert_eq!(RouteLabel::from_value(&pick.value()), Some(pick.label()), "the core's answer is read back");
        assert_eq!(RoutePick { parameters: None, ..pick }.value().get("modelParameters"), None, "what is not known is not cleared");
    }

    #[test]
    fn an_effort_is_named_by_the_catalog() {
        assert_eq!([effort_key("high"), effort_key("XHIGH"), effort_key("turbo")], [Some("Effort: High"), Some("Effort: XHigh"), None]);
    }
}
