//! Settings, Auto mode (ADR 0013, docs/auto-mode.md): the switch, the model that checks tool calls, what happens when it cannot,
//! and the rules the person writes. The core keeps them as the `autoMode` section of its configuration; what this page does not
//! show of it stays as it is.

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_protocol::SectionName;
use serde_json::{Value, json};

use crate::composer::RouteLabel;
use crate::connection::Core;
use crate::model_picker::{ModelPicker, Models, Names, PickerEvent, RoutePick};
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

const SECTION: &str = "autoMode";

/// The lists of rules: the section's key, the heading and what the list does.
const LISTS: [(&str, &str, &str); 4] = [
    ("environment", "What it should know", "Facts about your machines, repositories and services."),
    ("allow", "Allow", "It may let these through, and answer in your place where you would be asked."),
    ("softDeny", "Block unless I asked", "It blocks these unless your messages clearly asked for them."),
    ("hardDeny", "Always block", "It blocks these whatever the conversation says."),
];

/// The section, as the page changes it.
#[derive(Clone, Debug, PartialEq)]
struct AutoMode(Value);

impl AutoMode {
    fn read(section: Option<Value>) -> Self {
        AutoMode(section.filter(Value::is_object).unwrap_or_else(|| json!({})))
    }

    /// The section with `value` at `path`; what stands in the way of it and is no object is replaced.
    fn with(mut self, path: &[&str], value: Value) -> Self {
        let mut at = &mut self.0;
        for key in path {
            if !at.is_object() {
                *at = json!({});
            }
            at = &mut at[*key];
        }
        *at = value;
        self
    }

    fn enabled(&self) -> bool {
        self.0["enabled"] == true
    }

    fn judge(&self) -> Option<RouteLabel> {
        RouteLabel::from_value(&self.0["judge"])
    }

    fn with_judge(self, pick: &RoutePick) -> Self {
        let judge = [("provider", json!(pick.provider)), ("model", json!(pick.model)), ("effort", json!(pick.effort))];
        judge.into_iter().fold(self, |mode, (key, value)| mode.with(&["judge", key], value))
    }

    fn blocks_on_failure(&self) -> bool {
        self.0["onJudgeFailure"].as_str().is_some_and(|policy| policy.trim().eq_ignore_ascii_case("block"))
    }

    fn rules(&self, list: &str) -> Vec<&str> {
        self.0["rules"][list].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|rule| !rule.trim().is_empty()).collect()
    }
}

/// The rules of a field: one a line.
fn rules_of(text: &str) -> Vec<&str> {
    text.lines().map(str::trim).filter(|rule| !rule.is_empty()).collect()
}

pub struct AutoModePanel {
    core: Option<Core>,
    saved: AutoMode,
    picker: Entity<ModelPicker>,
    lists: [Entity<TextareaState>; 4],
    /// A write is on its way.
    saving: bool,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

/// What the page asks of the window: the models, and the way to the providers.
impl EventEmitter<PickerEvent> for AutoModePanel {}

impl AutoModePanel {
    pub fn new(core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let picker = cx.new(|cx| ModelPicker::for_settings(window, cx));
        let mut subscriptions = vec![cx.subscribe(&picker, |this, _, event: &PickerEvent, cx| match event {
            PickerEvent::Picked(pick) => this.write(this.saved.clone().with_judge(pick), cx),
            PickerEvent::Opened => cx.emit(PickerEvent::Opened),
            PickerEvent::Providers => cx.emit(PickerEvent::Providers),
            PickerEvent::Default(_) => {}
        })];
        let lists = LISTS.map(|_| cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 10)));
        subscriptions.extend(lists.iter().map(|list| {
            cx.subscribe(list, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        }));
        let mut panel = AutoModePanel { core: None, saved: AutoMode::read(None), picker, lists, saving: false, error: None, _subscriptions: subscriptions };
        panel.set_core(core, window, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        self.picker.update(cx, |picker, cx| picker.set_enabled(self.core.is_some(), cx));
        self.section_changed(window, cx);
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        self.picker.update(cx, |picker, cx| picker.set_models(models, names, cx));
    }

    /// Reads the section anew. A field that was typed in and not saved keeps its text.
    pub fn section_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        self.saved = AutoMode::read(self.core.as_ref().and_then(|core| core.section(SectionName::Config, Some(SECTION))));
        self.show_rules(|at| !typed[at], window, cx);
        let judge = self.saved.judge();
        self.picker.update(cx, |picker, cx| picker.set_routes(judge, None, cx));
    }

    /// Puts the section's rules into the fields that `which` names.
    fn show_rules(&mut self, which: impl Fn(usize) -> bool, window: &mut Window, cx: &mut Context<Self>) {
        for at in (0..LISTS.len()).filter(|at| which(*at)) {
            let text = self.saved.rules(LISTS[at].0).join("\n");
            self.lists[at].update(cx, |list, cx| list.set_value(text, window, cx));
        }
        cx.notify();
    }

    /// The fields that hold other rules than the section.
    fn typed(&self, cx: &App) -> [bool; 4] {
        std::array::from_fn(|at| rules_of(&self.lists[at].read(cx).value()) != self.saved.rules(LISTS[at].0))
    }

    /// Saves the fields that were typed in. The others may have been changed elsewhere since.
    fn save_rules(&mut self, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        let changed = (0..LISTS.len()).filter(|at| typed[*at]);
        let next = changed.fold(self.saved.clone(), |mode, at| mode.with(&["rules", LISTS[at].0], json!(rules_of(&self.lists[at].read(cx).value()))));
        self.write(next, cx);
    }

    fn write(&mut self, next: AutoMode, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let writing = core.spawn(Core::write_config(core.client.clone(), SECTION, next.0.clone()));
        self.saved = next;
        self.saving = true;
        self.error = None;
        let judge = self.saved.judge();
        self.picker.update(cx, |picker, cx| picker.set_routes(judge, None, cx));
        cx.spawn(async move |this, cx| {
            let answer = writing.await;
            let _ = this.update(cx, |panel, cx| {
                panel.saving = false;
                if let Some(Err(error)) = answer {
                    log::warn!("writing {SECTION} failed: {error}");
                    panel.error = Some(SharedString::from(crate::account::error_text(&error)));
                    panel.saved = AutoMode::read(core.section(SectionName::Config, Some(SECTION)));
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// What happens to a call when the check fails: one of the two is always on.
    fn failure_choice(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let blocks = self.saved.blocks_on_failure();
        let choice = |id: &'static str, label: SharedString, policy: &'static str, on: bool, cx: &mut Context<Self>| {
            let look = if on { Look::Primary } else { Look::Plain };
            widgets::action(id, label, look, self.core.is_some(), app)
                .on_click(cx.listener(move |this, _, _, cx| this.write(this.saved.clone().with(&["onJudgeFailure"], json!(policy)), cx)))
        };
        let (go_on, block) = (t(cx, "Go on as usual"), t(cx, "Block the call"));
        h_flex().gap(px(6.)).child(choice("failure-goes-on", go_on, "allow", !blocks, cx)).child(choice("failure-blocks", block, "block", blocks, cx))
    }

    fn setting(&self, title: SharedString, help: Option<SharedString>, control: impl IntoElement, last: bool, app: &AppTheme) -> AnyElement {
        h_flex()
            .w_full()
            .py(px(14.))
            .gap(px(24.))
            .justify_between()
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .gap(px(4.))
                    .child(div().text_size(app.font_ui).line_height(app.line_ui).font_weight(FontWeight::MEDIUM).text_color(app.text).child(title))
                    .children(help.map(|help| widgets::muted(help, app))),
            )
            .child(div().flex_none().child(control))
            .into_any_element()
    }

    fn list(&self, at: usize, app: &AppTheme, cx: &App) -> AnyElement {
        let (_, title, help) = LISTS[at];
        v_flex()
            .w_full()
            .py(px(14.))
            .gap(px(8.))
            .when(at + 1 < LISTS.len(), |list| list.border_b_1().border_color(app.border_muted))
            .child(
                v_flex()
                    .gap(px(4.))
                    .child(div().text_size(app.font_ui).line_height(app.line_ui).font_weight(FontWeight::MEDIUM).text_color(app.text).child(t(cx, title)))
                    .child(widgets::muted(t(cx, help), app)),
            )
            .child(div().w_full().px(px(10.)).py(px(6.)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(app.border).child(
                Textarea::new(&self.lists[at]).appearance(false).bordered(false).disabled(self.core.is_none()).text_size(app.font_ui).line_height(app.line_ui),
            ))
            .into_any_element()
    }
}

impl Render for AutoModePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let (connected, typed) = (self.core.is_some(), self.typed(cx).contains(&true));
        let switch = Switch::new("auto-mode")
            .checked(self.saved.enabled())
            .disabled(!connected)
            .on_click(cx.listener(|this, on: &bool, _, cx| this.write(this.saved.clone().with(&["enabled"], json!(on)), cx)));
        let about = t(
            cx,
            "A model of your choice reads each tool call and applies your rules. Each check is one more request to its provider, with the call's arguments and your latest messages.",
        );
        let fails = t(cx, "The model does not answer in time, refuses, or its quota is spent.");
        let settings = vec![
            self.setting(t(cx, "Check tool calls"), Some(about), switch, false, &app),
            self.setting(t(cx, "Model that checks"), None, self.picker.clone(), false, &app),
            self.setting(t(cx, "When a check fails"), Some(fails), self.failure_choice(&app, cx), true, &app),
        ];
        let no_judge = self.saved.enabled() && self.saved.judge().is_none();
        let save = typed.then(|| {
            let discard = widgets::action("discard-rules", t(cx, "Discard"), Look::Plain, true, &app)
                .on_click(cx.listener(|this, _, window, cx| this.show_rules(|_| true, window, cx)));
            let save = widgets::action("save-rules", t(cx, "Save"), Look::Primary, connected && !self.saving, &app)
                .when(connected && !self.saving, |button| button.on_click(cx.listener(|this, _, _, cx| this.save_rules(cx))));
            h_flex().gap(px(8.)).child(discard).child(save).into_any_element()
        });
        let lists = (0..LISTS.len()).map(|at| self.list(at, &app, cx)).collect();
        v_flex()
            .w_full()
            .gap(px(24.))
            .children(self.error.clone().map(|detail| widgets::error_notice(t(cx, "The setting could not be saved."), Some(detail), &app)))
            .child(v_flex().gap(px(8.)).child(widgets::card(settings, &app)).when(no_judge, |settings| {
                settings.child(
                    div()
                        .px(px(4.))
                        .text_size(app.font_meta)
                        .line_height(app.line_meta)
                        .text_color(app.warning)
                        .child(t(cx, "Choose a model: without one every check fails.")),
                )
            }))
            .child(
                v_flex()
                    .gap(px(12.))
                    .child(
                        h_flex()
                            .min_h(px(28.))
                            .gap(px(24.))
                            .justify_between()
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .text_size(app.font_body)
                                            .line_height(app.line_ui)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(app.text)
                                            .child(t(cx, "Rules")),
                                    )
                                    .child(widgets::muted(t(cx, "One rule a line, in your own words. A call that no rule covers goes on."), &app)),
                            )
                            .children(save),
                    )
                    .child(widgets::card(lists, &app)),
            )
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::json;

    use super::{AutoMode, LISTS, RoutePick, rules_of};
    use crate::settings::Category;

    #[test]
    fn the_lists_are_named_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in LISTS.iter().flat_map(|(_, title, help)| [*title, *help]).chain([Category::AutoMode.label()]) {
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

        let pick = RoutePick { provider: "q".into(), model: "n".into(), effort: None };
        let next = mode.with(&["enabled"], json!(false)).with_judge(&pick).with(&["rules", "softDeny"], json!(["post"]));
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
    fn a_line_is_a_rule() {
        assert_eq!(rules_of(" one \n\n  two\r\n"), ["one", "two"]);
        assert!(rules_of(" \n").is_empty());
    }
}
