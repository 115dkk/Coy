//! Settings, Auto mode (ADR 0013, ADR 0021, docs/auto-mode.md): the switch, and under it, folded away while it is off, who
//! judges the tool calls, what the judges are told and the rules the person writes. One judge decides on every call, or a first
//! judge lets the plain ones through and only what it flags reaches the second. The first may be a decision model, which
//! answers with a probability: the person chooses up to which one a call goes through. The core keeps all of it as the
//! `autoMode` section of its configuration; what this page does not show of it stays as it is.

use coy_presentation::settings::words as settings_words;
use std::rc::Rc;
use std::sync::Arc;

use coy_i18n::Arg;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient};
use mixdog_protocol::SectionName;
use mixdog_protocol::auto_mode::PASS_UP_TO_PERCENT;
use serde_json::{Value, json};

use crate::composer::RouteLabel;
use crate::connection::Core;
use crate::fonts;
use crate::model_picker::{Answers, ModelChoice, ModelPicker, Models, Names, PickerEvent, RoutePick};
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

pub use coy_presentation::settings::auto_mode::*;

impl Core {
    /// `autoMode/models`: the connected providers' models that answer with a probability.
    async fn decision_models(client: Arc<Client>) -> Result<Value, ClientError> {
        client.call_raw("autoMode/models", json!({}), CallOptions::default()).await
    }
}

/// A button of a pair: its id, its words, whether it is the one that holds, and what a click makes of the section.
type Choice = (&'static str, SharedString, bool, fn(AutoMode) -> AutoMode);

pub struct AutoModePanel {
    core: Option<Core>,
    saved: AutoMode,
    /// The model of the judge that decides.
    judge: Entity<ModelPicker>,
    first: Entity<ModelPicker>,
    pass: Entity<SliderState>,
    /// The share the slider stands on. The section has it when the slider is let go, and gives it back when that failed.
    passing: u8,
    fields: [Entity<TextareaState>; 6],
    /// Whether the person unfolded or folded what is under the switch; `None` leaves it to the switch.
    unfolded: Option<bool>,
    models: (Models, Names),
    decisions: Rc<Vec<ModelChoice>>,
    /// The providers that did not say which decision models they have.
    unlisted: Vec<String>,
    /// The decision models were asked for since the core was connected.
    asked: bool,
    /// A write is on its way.
    saving: bool,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

/// What the page asks of the window: the models, and the way to the providers.
impl EventEmitter<PickerEvent> for AutoModePanel {}

impl AutoModePanel {
    pub fn new(core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let judge = cx.new(|cx| ModelPicker::for_settings(window, cx));
        let first = cx.new(|cx| ModelPicker::for_settings(window, cx).while_unset("Same as the second judge"));
        let pass = cx.new(|_| SliderState::new().min(0.).max(100.).step(1.).default_value(f32::from(PASS_UP_TO_PERCENT)));
        let mut subscriptions = vec![
            cx.subscribe(&judge, |this, _, event: &PickerEvent, cx| match event {
                PickerEvent::Picked(pick) => this.write(this.saved.clone().with_route("judge", Some(pick)), cx),
                _ => Self::ask_window(event, cx),
            }),
            cx.subscribe(&first, |this, _, event: &PickerEvent, cx| match event {
                PickerEvent::Picked(pick) => this.pick_first(pick, cx),
                _ => Self::ask_window(event, cx),
            }),
            cx.subscribe(&pass, |this, _, event: &SliderEvent, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                this.passing = value.end().round().clamp(0., 100.) as u8;
                if matches!(event, SliderEvent::Release(_)) && this.passing != this.saved.pass_up_to() {
                    this.write(this.saved.clone().with(&["firstJudge", "passUpToPercent"], json!(this.passing)), cx);
                }
                cx.notify();
            }),
        ];
        let fields = FIELDS.map(|_| cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 10)));
        subscriptions.extend(fields.iter().map(|field| {
            cx.subscribe(field, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        }));
        let mut panel = AutoModePanel {
            core: None,
            saved: AutoMode::read(None),
            judge,
            first,
            pass,
            passing: PASS_UP_TO_PERCENT,
            fields,
            unfolded: None,
            models: Default::default(),
            decisions: Rc::default(),
            unlisted: Vec::new(),
            asked: false,
            saving: false,
            error: None,
            _subscriptions: subscriptions,
        };
        panel.set_core(core, window, cx);
        panel
    }

    fn ask_window(event: &PickerEvent, cx: &mut Context<Self>) {
        match event {
            PickerEvent::Opened => cx.emit(PickerEvent::Opened),
            PickerEvent::Providers => cx.emit(PickerEvent::Providers),
            PickerEvent::Picked(_) | PickerEvent::Unset | PickerEvent::Default(_) => {}
        }
    }

    pub fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        self.asked = false;
        for picker in [&self.judge, &self.first] {
            picker.update(cx, |picker, cx| picker.set_enabled(self.core.is_some(), cx));
        }
        self.section_changed(window, cx);
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        self.judge.update(cx, |picker, cx| picker.set_models(models.clone(), names.clone(), cx));
        self.models = (models, names);
        self.show_first_choices(cx);
    }

    fn show_first_choices(&mut self, cx: &mut Context<Self>) {
        let (models, names) = self.models.clone();
        let models = Models { known: Rc::new(first_choices(&models.known, &self.decisions)), ..models };
        self.first.update(cx, |picker, cx| picker.set_models(models, names, cx));
    }

    /// Reads which decision models there are, once for a connection. Only a page with a first judge needs them, and the core asks
    /// the providers for them only then.
    fn ask_decision_models(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| !self.asked) else { return };
        self.asked = true;
        let asking = core.spawn(Core::decision_models(core.client.clone()));
        cx.spawn(async move |this, cx| {
            let answer = asking.await;
            let _ = this.update(cx, |panel, cx| {
                match answer {
                    Some(Ok(answer)) => {
                        let (decisions, unlisted) = decision_models(&answer);
                        (panel.decisions, panel.unlisted) = (Rc::new(decisions), unlisted);
                        panel.show_first_choices(cx);
                    }
                    Some(Err(error)) => log::warn!("autoMode/models: {error}"),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The model of the list that `route` names, as the first judge.
    fn first_choice(&self, route: &RouteLabel) -> Option<&ModelChoice> {
        let known = self.decisions.iter().chain(self.models.0.known.iter());
        known.filter(|model| Some(&model.provider) == route.provider.as_ref()).find(|model| model.id == route.model)
    }

    /// The first judge has a model of its own, and answers as that model can.
    fn pick_first(&mut self, pick: &RoutePick, cx: &mut Context<Self>) {
        let answers = self.first_choice(&pick.label()).map(|model| model.answers).unwrap_or_default();
        let answer = if answers == Answers::Words { WORDS } else { PROBABILITY };
        self.write(self.saved.clone().with_route("firstJudge", Some(pick)).with(&["firstJudge", "answer"], json!(answer)), cx);
    }

    /// Reads the section anew. A field that was typed in and not saved keeps its text.
    pub fn section_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        self.saved = AutoMode::read(self.core.as_ref().and_then(|core| core.section(SectionName::Config, Some(SECTION))));
        self.show_texts(|at| !typed[at], window, cx);
        self.show_routes(cx);
        self.passing = self.saved.pass_up_to();
    }

    fn show_routes(&mut self, cx: &mut Context<Self>) {
        for (picker, route) in [(&self.judge, self.saved.judge()), (&self.first, self.saved.first())] {
            picker.update(cx, |picker, cx| picker.set_routes(route, None, cx));
        }
        if self.saved.two_judges() {
            self.ask_decision_models(cx);
        }
    }

    /// Puts the section's texts into the fields that `which` names.
    fn show_texts(&mut self, which: impl Fn(usize) -> bool, window: &mut Window, cx: &mut Context<Self>) {
        for at in (0..FIELDS.len()).filter(|at| which(*at)) {
            let text = self.saved.text(&FIELDS[at]);
            self.fields[at].update(cx, |field, cx| field.set_value(text, window, cx));
        }
        cx.notify();
    }

    /// The value of the field that is on the page.
    fn value(&self, at: usize, cx: &App) -> Value {
        FIELDS[at].value(&self.fields[at].read(cx).value())
    }

    /// The fields that hold something else than the section.
    fn typed(&self, cx: &App) -> [bool; 6] {
        std::array::from_fn(|at| self.value(at, cx) != FIELDS[at].value(&self.saved.text(&FIELDS[at])))
    }

    /// Saves the fields that were typed in. The others may have been changed elsewhere since.
    fn save_texts(&mut self, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        let changed = (0..FIELDS.len()).filter(|at| typed[*at]);
        let next = changed.fold(self.saved.clone(), |mode, at| mode.with(&FIELDS[at].path, self.value(at, cx)));
        self.write(next, cx);
    }

    fn write(&mut self, next: AutoMode, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let writing = core.spawn(Core::write_config(core.client.clone(), SECTION, next.0.clone()));
        self.saved = next;
        self.saving = true;
        self.error = None;
        self.show_routes(cx);
        cx.spawn(async move |this, cx| {
            let answer = writing.await;
            let _ = this.update(cx, |panel, cx| {
                panel.saving = false;
                if let Some(Err(error)) = answer {
                    log::warn!("writing {SECTION} failed: {error}");
                    panel.error = Some(SharedString::from(crate::account::error_text(&error)));
                    panel.saved = AutoMode::read(core.section(SectionName::Config, Some(SECTION)));
                    panel.passing = panel.saved.pass_up_to();
                    panel.show_routes(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Two buttons of which one is always on; a click has the section become what `change` makes of it.
    fn either(&self, choices: [Choice; 2], app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let connected = self.core.is_some();
        h_flex().gap(px(6.)).children(choices.map(|(id, label, on, change)| {
            let look = if on { Look::Primary } else { Look::Plain };
            widgets::action(id, label, look, connected, app)
                .when(connected && !on, |button| button.on_click(cx.listener(move |this, _, _, cx| this.write(change(this.saved.clone()), cx))))
        }))
    }

    fn text_field(&self, at: usize, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let field = &FIELDS[at];
        let probability = self.saved.probability();
        // The person's own text goes away and the core's stands again, once it is saved like any other change.
        let reset = field.own(probability).filter(|_| !self.value(at, cx).is_null()).map(|own| {
            div()
                .id(("reset-text", at))
                .flex_none()
                .cursor_pointer()
                .text_size(app.font_meta)
                .line_height(app.line_meta)
                .text_color(app.text_muted)
                .hover(|style| style.text_color(app.text))
                .child(t(cx, "Reset to default"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.fields[at].update(cx, |field, cx| field.set_value(own, window, cx));
                    cx.notify();
                }))
        });
        v_flex()
            .w_full()
            .py(px(14.))
            .gap(px(8.))
            .when(!last, |list| list.border_b_1().border_color(app.border_muted))
            .child(
                h_flex()
                    .gap(px(16.))
                    .items_end()
                    .justify_between()
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap(px(4.))
                            .child(
                                div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(t(cx, field.title)),
                            )
                            .child(widgets::muted(t(cx, field.help(probability)), app)),
                    )
                    .children(reset),
            )
            .child(div().w_full().px(px(10.)).py(px(6.)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(app.border).child(
                Textarea::new(&self.fields[at]).appearance(false).bordered(false).disabled(self.core.is_none()).text_size(app.font_ui).line_height(app.line_ui),
            ))
            .into_any_element()
    }

    /// How likely a hit may be for the call to go through: the part of the line up to the knob is what passes.
    fn pass_slider(&self, app: &AppTheme, cx: &App) -> Div {
        let share = SharedString::from(format!("{}%", self.passing));
        let end = |words: &'static str| div().text_size(app.font_micro).text_color(app.text_muted).child(t(cx, words));
        let line = Slider::new(&self.pass).disabled(self.core.is_none()).bg(app.success).accessibility_label(t(cx, settings_words::LET_THROUGH_UP_TO));
        v_flex()
            .w(px(280.))
            .gap(px(2.))
            .child(
                h_flex()
                    .gap(px(12.))
                    .child(div().flex_1().px(px(8.)).child(line))
                    .child(div().w(px(40.)).flex_none().text_right().text_size(app.font_ui).font_weight(fonts::LABEL).text_color(app.text).child(share)),
            )
            .child(h_flex().pl(px(8.)).pr(px(60.)).justify_between().child(end("Goes through")).child(end(settings_words::SECOND_JUDGE)))
    }

    fn first_judge(&self, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let route = self.saved.first();
        let judge = self.saved.judge();
        let asked = route.as_ref().or(judge.as_ref());
        let answers = asked.and_then(|route| self.first_choice(route)).map(|model| model.answers);
        let own_endpoint = asked.and_then(|route| route.provider.as_deref()).is_some_and(|provider| provider.starts_with("custom-"));
        let connected = self.core.is_some();
        let same =
            route.is_some().then(|| {
                widgets::action("first-same", t(cx, settings_words::USE_THE_SECOND_JUDGE_S), Look::Plain, connected, app).when(connected, |button| {
                    button.on_click(cx.listener(|this, _, _, cx| {
                        this.write(this.saved.clone().with_route("firstJudge", None).with(&["firstJudge", "answer"], json!(WORDS)), cx)
                    }))
                })
            });
        let model = h_flex().gap(px(6.)).children(same).child(self.first.clone());
        let unlisted = (!self.unlisted.is_empty()).then(|| {
            let names: Vec<&str> = self.unlisted.iter().map(|id| self.models.1.get(id).unwrap_or(id).as_str()).collect();
            t_with(cx, settings_words::NO_LIST_OF_DECISION_MODELS_FROM_PROVIDERS, &[("providers", Arg::Str(&names.join(", ")))])
        });
        let mut rows = vec![widgets::setting(t(cx, settings_words::MODEL), unlisted, model, false, app)];
        let probability = self.saved.probability();
        if asks_how_it_answers(answers, own_endpoint, probability) {
            let choices: [Choice; 2] = [
                ("answers-words", t(cx, settings_words::YES_OR_NO), !probability, |mode| mode.with(&["firstJudge", "answer"], json!(WORDS))),
                ("answers-probability", t(cx, settings_words::PROBABILITY), probability, |mode| mode.with(&["firstJudge", "answer"], json!(PROBABILITY))),
            ];
            let help = t(cx, settings_words::DECISION_MODELS_SUCH_AS_JEV_ANSWER_WITH);
            rows.push(widgets::setting(t(cx, settings_words::HOW_IT_ANSWERS), Some(help), self.either(choices, app, cx), false, app));
        }
        if probability {
            let help = if self.passing == 100 { settings_words::AT_100_EVERY_CALL_GOES_THROUGH_AND } else { settings_words::HOW_LIKELY_IT_MAY_BE_THAT_A };
            let help = t(cx, help);
            rows.push(widgets::setting(t(cx, settings_words::LET_THROUGH_UP_TO), Some(help), self.pass_slider(app, cx), false, app));
        }
        rows.push(self.text_field(CRITERIA, true, app, cx));
        rows
    }

    /// A group with its heading, the line under it, and the buttons for what was typed in it.
    fn group(
        &self,
        title: SharedString,
        help: Option<SharedString>,
        fields: std::ops::Range<usize>,
        rows: Vec<AnyElement>,
        app: &AppTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let typed = self.typed(cx)[fields.clone()].contains(&true);
        let ready = self.core.is_some() && !self.saving;
        let buttons = typed.then(|| {
            let discard = widgets::action(("discard-texts", fields.start), t(cx, "Discard"), Look::Plain, true, app)
                .on_click(cx.listener(move |this, _, window, cx| this.show_texts(|at| fields.contains(&at), window, cx)));
            let save = widgets::action(("save-texts", rows.len()), t(cx, "Save"), Look::Primary, ready, app)
                .when(ready, |button| button.on_click(cx.listener(|this, _, _, cx| this.save_texts(cx))));
            h_flex().flex_none().gap(px(8.)).child(discard).child(save)
        });
        let heading = v_flex()
            .min_w_0()
            .gap(px(4.))
            .child(div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(title))
            .children(help.map(|help| widgets::muted(help, app)));
        v_flex()
            .pt(px(8.))
            .gap(px(12.))
            .child(h_flex().min_h(px(28.)).gap(px(24.)).justify_between().child(heading).children(buttons))
            .child(widgets::card(rows, app))
    }
}

impl Render for AutoModePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let passing = f32::from(self.passing);
        if self.pass.read(cx).value().end().round() != passing {
            self.pass.update(cx, |pass, cx| pass.set_value(passing, window, cx));
        }
        let (connected, typed) = (self.core.is_some(), self.typed(cx).contains(&true));
        let switch = Switch::new("auto-mode").checked(self.saved.enabled()).disabled(!connected).on_click(cx.listener(|this, on: &bool, _, cx| {
            this.unfolded = None;
            this.write(this.saved.clone().with(&["enabled"], json!(on)), cx);
        }));
        // Texts that were typed and not saved are not folded away with the switch.
        let open = self.unfolded.unwrap_or(self.saved.enabled() || typed);
        let fold = h_flex()
            .id("auto-mode-fold")
            .gap(px(6.))
            .px(px(4.))
            .cursor_pointer()
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .text_color(app.text_muted)
            .hover(|style| style.text_color(app.text))
            .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(px(14.)))
            .child(t(cx, settings_words::JUDGES_AND_RULES))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.unfolded = Some(!open);
                cx.notify();
            }));
        let about = t(cx, settings_words::EACH_CHECK_IS_ONE_MORE_REQUEST_TO_THE);
        let switch = widgets::setting(t(cx, settings_words::AUTO_MODE), Some(about), switch, true, &app);
        let page = v_flex()
            .w_full()
            .gap(px(16.))
            .children(self.error.clone().map(|detail| widgets::error_notice(t(cx, settings_words::THE_SETTING_COULD_NOT_BE_SAVED), Some(detail), &app)))
            .child(widgets::card(vec![switch], &app))
            .child(h_flex().child(fold));
        if !open {
            return page;
        }
        let two = self.saved.two_judges();
        let stages: [Choice; 2] = [
            ("one-judge", t(cx, settings_words::ONE_JUDGE), !two, |mode| mode.with(&["stages"], json!(1))),
            ("two-judges", t(cx, settings_words::TWO_JUDGES), two, |mode| mode.with(&["stages"], json!(2))),
        ];
        let help = if two { settings_words::THE_FIRST_JUDGE_LETS_PLAIN_CALLS_THROUGH } else { settings_words::ONE_JUDGE_READS_EVERY_CALL_AND_DECIDES };
        let stages = widgets::setting(t(cx, settings_words::HOW_CALLS_ARE_JUDGED), Some(t(cx, help)), self.either(stages, &app, cx), true, &app);
        let first = two.then(|| {
            let rows = self.first_judge(&app, cx);
            let help = t(cx, settings_words::ITS_PROVIDER_RECEIVES_THE_CALL_S_ARGUMENTS);
            self.group(t(cx, settings_words::FIRST_JUDGE), Some(help), CRITERIA..CRITERIA + 1, rows, &app, cx)
        });
        let blocks = self.saved.blocks_on_failure();
        let failure: [Choice; 2] = [
            ("failure-goes-on", t(cx, settings_words::GO_ON_AS_USUAL), !blocks, |mode| mode.with(&["onJudgeFailure"], json!("allow"))),
            ("failure-blocks", t(cx, settings_words::BLOCK_THE_CALL), blocks, |mode| mode.with(&["onJudgeFailure"], json!("block"))),
        ];
        let fails = t(cx, settings_words::THE_MODEL_DOES_NOT_ANSWER_IN_TIME);
        let judge = vec![
            widgets::setting(t(cx, settings_words::MODEL), None, self.judge.clone(), false, &app),
            widgets::setting(t(cx, settings_words::WHEN_A_CHECK_FAILS), Some(fails), self.either(failure, &app, cx), false, &app),
            self.text_field(DENIAL, true, &app, cx),
        ];
        let title = t(cx, if two { settings_words::SECOND_JUDGE } else { settings_words::JUDGE });
        let judge = self.group(title, None, DENIAL..DENIAL + 1, judge, &app, cx);
        let no_judge = (self.saved.enabled() && self.saved.judge().is_none()).then(|| {
            div()
                .px(px(4.))
                .text_size(app.font_meta)
                .line_height(app.line_meta)
                .text_color(app.warning)
                .child(t(cx, settings_words::CHOOSE_A_MODEL_WITHOUT_ONE_EVERY_CHECK))
        });
        let rules = (0..RULES).map(|at| self.text_field(at, at + 1 == RULES, &app, cx)).collect();
        let help = t(cx, settings_words::ONE_RULE_A_LINE_IN_YOUR_OWN);
        let rules = self.group(t(cx, settings_words::RULES), Some(help), 0..RULES, rules, &app, cx);
        page.child(widgets::card(vec![stages], &app)).children(first).child(v_flex().gap(px(8.)).child(judge).children(no_judge)).child(rules)
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::json;

    use super::{AutoMode, CRITERIA, DENIAL, FIELDS, RoutePick, asks_how_it_answers, decision_models, first_choices, rules_of};
    use crate::model_picker::{Answers, ModelChoice};
    use crate::settings::Category;

    #[test]
    fn the_fields_are_named_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in FIELDS.iter().flat_map(|field| [field.title, field.help(false), field.help(true)]).chain([Category::AutoMode.label(), "Judges and rules"]) {
            assert_ne!(ko.t(text), text);
        }
    }

    #[test]
    fn the_page_changes_what_it_shows_and_nothing_else() {
        let section = json!({ "enabled": true, "judge": { "provider": "p", "model": "m", "effort": "high", "timeoutMs": 1234 }, "onJudgeFailure": " Block ",
            "rules": { "allow": ["build", " ", 3], "later": ["x"] }, "future": 1 });
        let mode = AutoMode::read(Some(section));
        assert!(mode.enabled() && mode.blocks_on_failure());
        assert_eq!(mode.judge().map(|judge| (judge.model, judge.effort)), Some(("m".into(), Some("high".into()))));
        assert_eq!((mode.rules("allow"), mode.rules("softDeny")), (vec!["build"], vec![]));

        let pick = RoutePick { provider: "q".into(), model: "n".into(), effort: None, parameters: None };
        let next = mode.with(&["enabled"], json!(false)).with_route("judge", Some(&pick)).with(&["rules", "softDeny"], json!(["post"]));
        assert_eq!(
            next.0,
            json!({ "enabled": false, "judge": { "provider": "q", "model": "n", "effort": null, "timeoutMs": 1234 }, "onJudgeFailure": " Block ",
            "rules": { "allow": ["build", " ", 3], "later": ["x"], "softDeny": ["post"] }, "future": 1 })
        );
    }

    #[test]
    fn a_missing_or_broken_section_is_auto_mode_off() {
        for section in [None, Some(json!(null)), Some(json!("on"))] {
            let mode = AutoMode::read(section);
            assert!(!mode.enabled() && !mode.blocks_on_failure() && mode.judge().is_none());
            assert_eq!(mode.with(&["rules", "allow"], json!(["a"])).0, json!({ "rules": { "allow": ["a"] } }));
        }
        let broken = AutoMode::read(Some(json!({ "judge": "claude", "rules": 3 })));
        assert_eq!(broken.with(&["rules", "allow"], json!(["a"])).0, json!({ "judge": "claude", "rules": { "allow": ["a"] } }));
    }

    #[test]
    fn the_first_judge_is_the_second_ones_model_until_it_has_its_own() {
        let mode = AutoMode::read(Some(json!({ "stages": 2, "judge": { "provider": "p", "model": "m" }, "firstJudge": { "timeoutMs": 5 } })));
        assert!(mode.two_judges() && mode.first().is_none() && !mode.probability());
        assert_eq!(mode.pass_up_to(), 20);
        let pick = RoutePick { provider: "openrouter".into(), model: "typesafe/jev-1.16".into(), effort: None, parameters: None };
        let own = mode.clone().with_route("firstJudge", Some(&pick)).with(&["firstJudge", "answer"], json!("probability"));
        assert_eq!(own.first().map(|route| route.model), Some("typesafe/jev-1.16".into()));
        assert!(own.probability());
        let back = own.with_route("firstJudge", None);
        assert!(back.first().is_none());
        assert_eq!(back.0["firstJudge"]["timeoutMs"], 5, "what the page does not show stays");
        for stages in [json!(1), json!("2"), json!(null)] {
            assert!(!AutoMode::read(Some(json!({ "stages": stages }))).two_judges());
        }
        for share in [json!(101), json!(-1), json!("5"), json!(0.5)] {
            assert_eq!(AutoMode::read(Some(json!({ "firstJudge": { "passUpToPercent": share } }))).pass_up_to(), 20, "as the core reads it");
        }
    }

    /// The core's own text is shown and can be changed, and is never written down as if the person had written it.
    #[test]
    fn the_cores_own_texts_are_shown_and_not_stored() {
        for at in [CRITERIA, DENIAL] {
            let field = &FIELDS[at];
            let own = AutoMode::read(None).text(field);
            assert_eq!(field.value(&own), json!(null));
            assert_eq!(field.value("  \n"), json!(null));
            let changed = AutoMode::read(None).with(&field.path, field.value(" In Korean. "));
            assert_eq!(changed.text(field), "In Korean.");
        }
    }

    /// A judge that answers with a probability is asked another question and explained in other words. What the person wrote
    /// stays through a change of the way to answer.
    #[test]
    fn the_first_judges_field_follows_how_it_answers() {
        let field = &FIELDS[CRITERIA];
        let answering = |answer: &str| AutoMode::read(Some(json!({ "firstJudge": { "answer": answer } })));
        let (words, probability) = (answering("text"), answering("probability"));
        assert_ne!(words.text(field), probability.text(field));
        assert_ne!(field.help(false), field.help(true));
        assert!(!probability.text(field).to_lowercase().contains("answer"), "it is asked, not told how to answer");
        for mode in [&words, &probability] {
            assert_eq!(field.value(&mode.text(field)), json!(null), "neither is the person's");
            assert_eq!(mode.clone().with(&field.path, json!("Mine?")).text(field), "Mine?");
        }
        assert_eq!(FIELDS[DENIAL].help(true), FIELDS[DENIAL].help(false));
    }

    #[test]
    fn a_decision_model_is_offered_as_the_first_judge_once() {
        let answer = json!({ "models": [
            { "provider": "openai", "id": "gpt-6-luna", "name": "GPT-6 Luna", "alsoChat": true },
            { "provider": "openrouter", "id": "typesafe/jev-1.16", "name": "Jev 1.16", "alsoChat": false },
            { "id": "no provider" },
        ], "failed": [{ "provider": "gemini", "message": "…" }] });
        let (decisions, unlisted) = decision_models(&answer);
        assert_eq!(unlisted, ["gemini"]);
        let chat = [ModelChoice::plain("openai", "gpt-6-luna", None), ModelChoice::plain("anthropic", "claude", Some("Claude"))];
        let all = first_choices(&chat, &decisions);
        let answers: Vec<_> = all.iter().map(|model| (model.id.as_str(), model.answers)).collect();
        assert_eq!(answers, [("gpt-6-luna", Answers::Either), ("claude", Answers::Words), ("typesafe/jev-1.16", Answers::Probability)]);
    }

    #[test]
    fn a_way_to_answer_is_offered_only_where_it_can_work() {
        for (answers, own_endpoint, probability, asks) in [
            (Some(Answers::Words), false, false, false),
            (Some(Answers::Words), true, false, true),
            (Some(Answers::Either), false, false, true),
            (Some(Answers::Probability), true, true, false),
            (None, false, false, true),
            // A choice that cannot work is there to be taken back.
            (Some(Answers::Words), false, true, true),
            (Some(Answers::Probability), false, false, true),
        ] {
            assert_eq!(asks_how_it_answers(answers, own_endpoint, probability), asks, "{answers:?} {own_endpoint} {probability}");
        }
    }

    #[test]
    fn a_line_is_a_rule() {
        assert_eq!(rules_of(" one \n\n  two\r\n"), ["one", "two"]);
        assert!(rules_of(" \n").is_empty());
    }
}
