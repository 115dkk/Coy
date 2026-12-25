//! Settings, Agents: who goes on when a safeguard of a provider has stopped an answer (docs/adr/0037): a model that the provider picks, one
//! that the person picks, or nobody. One choice holds for the head and for every agent. The core keeps it, and asks about a picked model when
//! it is chosen, for its absence would only show once an answer has stopped. What it refuses is told, and the choice before it holds on.

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use coy_i18n::Arg;
use gpui_kit::component::{Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_protocol::v2::stopped::{StoppedBy, StoppedRoute, WhenStoppedChange, WhenStoppedSettings};
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClientExt};
use mixdog_protocol::SectionName;
use serde_json::json;

use crate::account::error_text;
use crate::agents::{AGENT_PROVIDER, told_group};
use crate::composer::RouteLabel;
use crate::connection::Core;
use crate::extensions::title;
use crate::model_picker::{ModelChoice, ModelPicker, Models, Names, PickerEvent, RoutePick, matches_route};
use crate::prompt_cache::is_missing;
use crate::provider_model::ProviderPage;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::working_mark::WorkingMark;

/// The section of the core's configuration that the choice is in.
pub const SECTION: &str = "agent";

const TITLE: &str = "When a safeguard stops an answer";
const ABOUT: &str = "This holds for all conversations and agents.";
const WHO: &str = "Who goes on";
/// Each choice with what its button says and what it does. What a picked model does stands beside that model.
const CHOICES: [(StoppedBy, &str, &str); 3] = [
    (
        StoppedBy::Provider,
        "The provider's pick",
        "Where Claude is stopped, another Claude model that Anthropic picks goes on. Other providers have no such model, and the answer ends.",
    ),
    (StoppedBy::Model, "A model that I pick", ""),
    (StoppedBy::Nobody, "Nobody", "The answer ends, and the conversation says why."),
];
/// What there is to know before a model is picked.
const PICKED: [&str; 2] = [
    "It finishes that one answer, and your next message goes to the conversation's own model again.",
    "It reads the whole conversation anew, which uses more. It does not take over harmful requests, nor those for the model's thinking.",
];
const PICK_FIRST: &str = "This holds once you have picked a model.";
const CHECKING: &str = "Checking the model…";
const UNREAD: &str = "The saved choice could not be read, so the provider's pick holds. Choose again.";
const REFUSED: &str = "{{name}} cannot go on in place of another model.";

/// What the core's refusals have in them, and what to tell of each.
const REASONS: [(&str, &str); 3] = [
    ("in a program of its own", "It runs in a program of its own, which cannot take over in the middle of an answer."),
    ("unknown provider", "Its provider is not connected."),
    ("or needs a sign-in first", "The provider does not offer it, or needs a sign-in. Check the provider in the settings."),
];

/// Why the core did not take a model, for a person; `None` where it says something else.
fn reason(message: &str) -> Option<&'static str> {
    REASONS.iter().find(|(part, _)| message.contains(part)).map(|(_, words)| *words)
}

/// The models that can go on. A program with models of its own takes no turn over in the middle, and the core refuses a provider that is not
/// connected, whose models it lists all the same. While it is not known which are `connected`, the core has the say.
fn offered(known: &[ModelChoice], connected: Option<&[(String, usize)]>) -> Vec<ModelChoice> {
    let can = |provider: &str| !provider.starts_with(AGENT_PROVIDER) && connected.is_none_or(|all| all.iter().any(|(id, _)| id == provider));
    known.iter().filter(|model| can(&model.provider)).cloned().collect()
}

/// The choice as it will be once `change` is saved. With any choice a saved one that could not be read is gone.
fn with(settings: &WhenStoppedSettings, change: &WhenStoppedChange) -> WhenStoppedSettings {
    WhenStoppedSettings { by: change.by.unwrap_or(settings.by), unread: false, route: change.route.clone().or_else(|| settings.route.clone()) }
}

/// What the core takes of a pick: it has no parameters of the model.
fn route_of(pick: &RoutePick) -> StoppedRoute {
    StoppedRoute { provider: pick.provider.clone(), model: pick.model.clone(), effort: pick.effort.clone() }
}

fn label_of(route: &StoppedRoute) -> RouteLabel {
    RouteLabel { provider: Some(route.provider.clone()), model: route.model.clone(), effort: route.effort.clone(), parameters: None }
}

impl Core {
    /// `config/getWhenStopped`; an error of the kind [`is_missing`] from an older core.
    async fn when_stopped(client: Arc<Client>) -> Result<WhenStoppedSettings, ClientError> {
        client.call_typed("config/getWhenStopped", &json!({}), CallOptions::default()).await
    }

    /// `config/setWhenStopped`: what holds after the change.
    async fn set_when_stopped(client: Arc<Client>, change: WhenStoppedChange) -> Result<WhenStoppedSettings, ClientError> {
        client.call_typed("config/setWhenStopped", &json!({ "input": change }), CallOptions::default()).await
    }
}

/// Why something did not work, and the core's words or Coy's for it.
type Trouble = (SharedString, Option<SharedString>);

pub struct StoppedGroup {
    core: Option<Core>,
    /// As the core last said it. `None` until it was read, and for a core that has none of this; then there is no group.
    held: Option<WhenStoppedSettings>,
    /// The changes that are not saved yet. One is saved after the other, so that the last one made is the one that holds.
    waiting: VecDeque<WhenStoppedChange>,
    /// It was to be read while a change was being saved, whose answer may be older than the reason to read it.
    owed: bool,
    /// The person wants to pick a model, and has none yet or one that was refused: what held before holds until there is one.
    picking: bool,
    picker: Entity<ModelPicker>,
    models: (Models, Names),
    trouble: Option<Trouble>,
    /// The call that is on its way. A new read or a change takes the place of a read.
    asking: Option<Task<()>>,
    _subscription: Subscription,
}

/// What the picker asks of the window: the models, and the way to the providers.
impl EventEmitter<PickerEvent> for StoppedGroup {}

impl StoppedGroup {
    pub fn new(core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let picker = cx.new(|cx| ModelPicker::for_settings(window, cx));
        let subscription = cx.subscribe(&picker, |this, _, event: &PickerEvent, cx| match event {
            PickerEvent::Picked(pick) => this.pick(pick, cx),
            PickerEvent::Opened => cx.emit(PickerEvent::Opened),
            PickerEvent::Providers => cx.emit(PickerEvent::Providers),
            PickerEvent::Unset | PickerEvent::Default(_) => {}
        });
        let mut group = StoppedGroup {
            core: None,
            held: None,
            waiting: VecDeque::new(),
            owed: false,
            picking: false,
            picker,
            models: Default::default(),
            trouble: None,
            asking: None,
            _subscription: subscription,
        };
        group.set_core(core, cx);
        group
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        self.waiting.clear();
        (self.asking, self.trouble, self.picking) = (None, None, false);
        self.offer(cx);
        self.read(cx);
        self.show(cx);
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        self.models = (models, names);
        self.offer(cx);
    }

    /// Hands the picker the models that can go on. The window reads its models anew when other providers are connected than before.
    fn offer(&mut self, cx: &mut Context<Self>) {
        let setup = self.core.as_ref().and_then(|core| core.section(SectionName::ProviderSetup, None));
        let connected = setup.as_ref().and_then(ProviderPage::from_setup).map(|page| page.connected());
        let (models, names) = self.models.clone();
        let models = Models { known: Rc::new(offered(&models.known, connected.as_deref())), ..models };
        self.picker.update(cx, |picker, cx| picker.set_models(models, names, cx));
        cx.notify();
    }

    /// Whether there is nothing to show: it was not read yet, or the core is an older one.
    pub fn is_empty(&self) -> bool {
        self.held.is_none() && self.trouble.is_none()
    }

    /// The page comes on the screen again. What went wrong was seen.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        (self.trouble, self.picking) = (None, false);
        self.read(cx);
        self.show(cx);
    }

    /// Reads the choice anew, once every change is saved.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.owed = !self.waiting.is_empty();
        let Some(core) = self.core.as_ref().filter(|_| !self.owed) else { return };
        let asked = core.spawn(Core::when_stopped(core.client.clone()));
        self.asking = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |group, cx| {
                match answer {
                    Some(Ok(settings)) => {
                        // Somebody else has chosen, which has overtaken what went wrong here.
                        if group.held.as_ref() != Some(&settings) {
                            (group.trouble, group.picking) = (None, false);
                        }
                        group.held = Some(settings);
                    }
                    Some(Err(error)) if is_missing(&error) => group.held = None,
                    Some(Err(error)) => {
                        log::warn!("config/getWhenStopped: {error}");
                        group.trouble = Some((t(cx, "Couldn't load settings."), Some(error_text(&error).into())));
                    }
                    None => {}
                }
                group.show(cx);
            });
        }));
    }

    /// As it will stand once every change is saved.
    fn shows(&self) -> Option<WhenStoppedSettings> {
        Some(self.waiting.iter().fold(self.held.clone()?, |settings, change| with(&settings, change)))
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        let route = self.shows().and_then(|settings| settings.route).as_ref().map(label_of);
        let connected = self.core.is_some();
        self.picker.update(cx, |picker, cx| {
            picker.set_routes(route, None, cx);
            picker.set_enabled(connected, cx);
        });
        cx.notify();
    }

    fn choose(&mut self, by: StoppedBy, window: &mut Window, cx: &mut Context<Self>) {
        let without_model = self.shows().is_some_and(|settings| settings.route.is_none());
        self.picking = by == StoppedBy::Model && without_model;
        if self.picking {
            self.trouble = None;
            self.picker.update(cx, |picker, cx| picker.open_models(true, window, cx));
            return cx.notify();
        }
        self.change(WhenStoppedChange { by: Some(by), route: None }, cx);
    }

    fn pick(&mut self, pick: &RoutePick, cx: &mut Context<Self>) {
        self.picking = false;
        self.change(WhenStoppedChange { by: Some(StoppedBy::Model), route: Some(route_of(pick)) }, cx);
    }

    /// Shows the change at once and saves it.
    fn change(&mut self, change: WhenStoppedChange, cx: &mut Context<Self>) {
        self.trouble = None;
        self.waiting.push_back(change);
        if self.waiting.len() == 1 {
            self.save_next(cx);
        }
        self.show(cx);
    }

    fn save_next(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(change)) = (&self.core, self.waiting.front().cloned()) else { return };
        let saving = core.spawn(Core::set_when_stopped(core.client.clone(), change));
        self.asking = Some(cx.spawn(async move |this, cx| {
            let answer = saving.await;
            let _ = this.update(cx, |group, cx| {
                // What was asked for: a model that comes back with another choice is asked about as well.
                let asked = group.shows_first();
                group.waiting.pop_front();
                match answer {
                    Some(Ok(settings)) => group.held = Some(settings),
                    Some(Err(error)) => {
                        log::warn!("config/setWhenStopped: {error}: {}", error_text(&error));
                        // A later choice makes up for it.
                        if group.waiting.is_empty() {
                            group.trouble = Some(group.refused(&error_text(&error), asked.as_ref(), cx));
                            // Else there would be no way to another model: the one picked last would be asked about again and again. Where a
                            // model holds already, its picker is there.
                            group.picking = asked.is_some() && group.held.as_ref().is_some_and(|held| held.by != StoppedBy::Model);
                        }
                    }
                    None => {}
                }
                if !group.waiting.is_empty() {
                    group.save_next(cx);
                } else if std::mem::take(&mut group.owed) {
                    group.read(cx);
                }
                group.show(cx);
            });
        }));
    }

    /// The model that the change on its way is about.
    fn shows_first(&self) -> Option<StoppedRoute> {
        let change = self.waiting.front().filter(|change| change.by == Some(StoppedBy::Model))?;
        with(self.held.as_ref()?, change).route
    }

    fn refused(&self, message: &str, asked: Option<&StoppedRoute>, cx: &App) -> Trouble {
        let Some((why, route)) = reason(message).zip(asked) else { return (t(cx, "The setting could not be saved."), Some(message.to_owned().into())) };
        let known = self.models.0.known.iter().find(|model| matches_route(model, &label_of(route)));
        let name = known.map_or(route.model.as_str(), |model| model.name.as_str());
        (t_with(cx, REFUSED, &[("name", Arg::Str(name))]), Some(t(cx, why)))
    }

    /// The group; `None` while there is nothing to show.
    fn group(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let settings = self.shows()?;
        let (ready, picks) = (self.core.is_some(), self.picking || settings.by == StoppedBy::Model);
        let mut buttons = h_flex().flex_wrap().gap(px(6.));
        for (at, (by, words, _)) in CHOICES.into_iter().enumerate() {
            let on = by == settings.by;
            // The one that holds is pressed as well: to leave the picking, and to settle what could not be read.
            let pressed = ready && (!on || self.picking || settings.unread);
            let button = widgets::button(("when-stopped", at), t(cx, words), if on { Look::Primary } else { Look::Plain }, ready, app);
            buttons = buttons.child(button.when(pressed, |button| button.on_click(cx.listener(move |this, _, window, cx| this.choose(by, window, cx)))));
        }
        let does = CHOICES.iter().find(|(by, _, does)| *by == settings.by && !does.is_empty()).map(|(.., does)| widgets::muted(t(cx, does), app));
        let unread = settings.unread.then(|| widgets::muted(t(cx, UNREAD), app).text_color(app.warning));
        let help = does.into_iter().chain(unread);
        // The buttons are on the line of the name, and what the choice does is below both. That has another number of lines for each choice, and
        // buttons beside or below it would move from under the pointer.
        let name = h_flex().w_full().flex_wrap().justify_between().gap_x(px(24.)).gap_y(px(8.)).child(title(t(cx, WHO), app)).child(buttons.max_w_full());
        let who = v_flex().w_full().py(px(14.)).gap(px(4.)).child(name).children(help);
        let who = who.when(picks, |row| row.border_b_1().border_color(app.border_muted)).into_any_element();
        let model = picks.then(|| {
            let first = self.picking.then(|| widgets::muted(t(cx, PICK_FIRST), app));
            let checks = self.waiting.iter().any(|change| change.by == Some(StoppedBy::Model)).then(|| {
                let mark = WorkingMark::new(app.status_running).with_size(Size::Size(px(12.)));
                h_flex().flex_none().gap(px(6.)).child(mark).child(widgets::muted(t(cx, CHECKING), app))
            });
            let name = h_flex().gap(px(12.)).child(title(t(cx, "Model"), app)).children(checks);
            let help = PICKED.map(|words| widgets::muted(t(cx, words), app)).into_iter().chain(first);
            let words = v_flex().flex_grow(1.).flex_shrink(1.).flex_basis(px(420.)).min_w_0().gap(px(4.)).child(name).children(help);
            // The picker opens by itself, below its button: what there is to know before a model is picked stays in sight above it.
            let row = h_flex().w_full().flex_wrap().items_end().justify_end().py(px(14.)).gap_x(px(24.)).gap_y(px(8.)).child(words);
            row.child(div().max_w_full().min_w_0().child(self.picker.clone())).into_any_element()
        });
        Some(told_group(t(cx, TITLE), t(cx, ABOUT), None, [who].into_iter().chain(model).collect(), app))
    }
}

impl Render for StoppedGroup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let trouble = self.trouble.clone().map(|(what, why)| widgets::error_notice(what, why, &app));
        v_flex().w_full().gap(px(12.)).children(self.group(&app, cx)).children(trouble)
    }
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use mixdog_app_protocol::v2::stopped::{StoppedBy, StoppedRoute, WhenStoppedChange, WhenStoppedSettings};
    use serde_json::json;

    use super::{ABOUT, CHECKING, CHOICES, PICK_FIRST, PICKED, REASONS, REFUSED, TITLE, UNREAD, WHO, label_of, offered, reason, route_of, with};
    use crate::model_picker::{ModelChoice, Parameters, RoutePick};
    use crate::strings::tests::untranslated;

    fn route(model: &str) -> StoppedRoute {
        StoppedRoute { provider: "p".into(), model: model.into(), effort: None }
    }

    #[test]
    fn a_choice_keeps_the_model_that_was_picked_last() {
        let held = WhenStoppedSettings { by: StoppedBy::Model, unread: false, route: Some(route("one")) };
        let nobody = with(&held, &WhenStoppedChange { by: Some(StoppedBy::Nobody), route: None });
        assert_eq!((nobody.by, nobody.route.clone()), (StoppedBy::Nobody, Some(route("one"))));
        assert_eq!(with(&nobody, &WhenStoppedChange { by: Some(StoppedBy::Model), route: None }), held, "and it comes back with the choice of it");
        let unread = WhenStoppedSettings { by: StoppedBy::Provider, unread: true, route: None };
        let settled = with(&unread, &WhenStoppedChange { by: Some(StoppedBy::Provider), route: None });
        assert_eq!((settled.by, settled.unread), (StoppedBy::Provider, false), "to choose what holds already settles it too");
    }

    #[test]
    fn only_models_that_can_go_on_are_offered() {
        let known = [("anthropic", "opus"), ("acp-antigravity", "neon"), ("custom-1", "x")].map(|(provider, id)| ModelChoice::plain(provider, id, None));
        let ids = |connected: Option<&[(String, usize)]>| offered(&known, connected).into_iter().map(|model| model.id).collect::<Vec<_>>();
        assert_eq!(ids(None), ["opus", "x"], "a program with models of its own never");
        let connected = [("custom-1", 1), ("acp-antigravity", 1)].map(|(id, models)| (id.to_owned(), models));
        assert_eq!(ids(Some(&connected)), ["x"], "of the others those that are connected");
    }

    #[test]
    fn the_core_is_sent_only_what_it_takes_of_a_pick() {
        let parameters = Some(Parameters::from([("verbosity".to_owned(), "low".to_owned())]));
        let pick = RoutePick { provider: "p".into(), model: "m".into(), effort: Some("high".into()), parameters };
        let change = WhenStoppedChange { by: Some(StoppedBy::Model), route: Some(route_of(&pick)) };
        assert_eq!(json!(change), json!({ "by": "model", "route": { "provider": "p", "model": "m", "effort": "high" } }));
        let label = label_of(&route_of(&pick));
        assert_eq!((label.provider.as_deref(), label.model.as_str(), label.effort.as_deref()), (Some("p"), "m", Some("high")));
        assert_eq!(json!(WhenStoppedChange { by: Some(StoppedBy::Nobody), route: None }), json!({ "by": "nobody" }), "a model that is not named stays");
    }

    /// The sentences are the core's, and change there without a word to the desktop.
    #[test]
    fn a_refusal_is_told_in_plain_words_and_the_core_still_says_it() {
        let words = |message: &str| reason(message).unwrap_or_default();
        assert!(
            words("acp-x runs its models in a program of its own, which cannot take over in the middle of a turn: pick another model").starts_with("It runs")
        );
        assert!(words("unknown provider \"nowhere\"").contains("not connected"));
        assert!(words("provider \"openai\" has no model \"gpt\", or needs a sign-in first").contains("sign-in"));
        assert_eq!(reason("atomic lock contended"), None);
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../core/crates/mixdog-core-config/src/workflow/when_stopped.rs");
        // An archive of the desktop alone is without the core's sources.
        let Ok(source) = std::fs::read_to_string(source) else { return };
        let gone: Vec<_> = REASONS.iter().filter(|(part, _)| !source.contains(part)).collect();
        assert!(gone.is_empty(), "{gone:?}");
    }

    #[test]
    fn its_words_are_in_the_catalogs() {
        let choices = CHOICES.into_iter().flat_map(|(_, words, does)| [words, does]).chain(PICKED).filter(|words| !words.is_empty());
        let reasons = REASONS.into_iter().map(|(_, words)| words);
        let others = [TITLE, ABOUT, WHO, PICK_FIRST, CHECKING, UNREAD, REFUSED, "Model"];
        assert_eq!(untranslated(choices.chain(reasons).chain(others)), [] as [String; 0]);
    }
}
