//! The composer (Composer.tsx, ComposerFooter.tsx, 15-composer.css): the project chip and what the running turn is doing
//! above, the Kit textarea with input-method composition, and the route and send button below. Enter sends and Shift+Enter
//! starts a new line, as in Mixdog. While a turn runs, the button stops it for as long as nothing is typed, and Escape
//! always does. While the connection is down it takes no input and says why.

use coy_i18n::Strings;
use coy_presentation::{Activity, Lane, Queued};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::strings::{I18n, elapsed, t};
use crate::theme::AppTheme;
use crate::working_mark::WorkingMark;

/// What an Enter press in the composer does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnterOutcome {
    /// Send this prompt and clear the field.
    Send(String),
    /// Leave it to the field: a new line (Shift+Enter), the input method's own Enter while it composes, or nothing to
    /// send.
    Keep,
}

/// Enter sends what was typed; Shift+Enter is a new line; Ctrl+Enter (the secondary Enter) sends too. An Enter while
/// the input method still composes a syllable belongs to the input method, and a field with only spaces sends nothing.
pub fn on_enter(shift: bool, secondary: bool, composing: bool, text: &str, can_send: bool) -> EnterOutcome {
    if composing || (shift && !secondary) || !can_send {
        return EnterOutcome::Keep;
    }
    let prompt = text.trim();
    if prompt.is_empty() { EnterOutcome::Keep } else { EnterOutcome::Send(prompt.to_owned()) }
}

/// What the open session's turn is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub activity: Activity,
    /// The turn waits for the person, and for what.
    pub waits_for: Option<Wait>,
    /// It was told to stop and has not ended yet.
    pub stopping: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Approval,
    Answer,
}

impl Wait {
    pub fn of(lane: &Lane) -> Option<Wait> {
        if lane.awaiting_question { Some(Wait::Answer) } else { lane.awaiting_approval.then_some(Wait::Approval) }
    }
}

impl Running {
    /// The catalog's words for it (activity-verbs.ts, `RETRY_STATUS` among them).
    fn phrase(&self) -> &'static str {
        if self.stopping {
            return "Stopping…";
        }
        match self.waits_for {
            Some(Wait::Approval) => return "Waiting for approval",
            Some(Wait::Answer) => return "Waiting for your answer",
            None => {}
        }
        match (self.activity.mode.as_str(), self.activity.retry.as_deref()) {
            ("reconnecting", Some("rate_limited")) => "Waiting on the provider’s request limit…",
            ("reconnecting", Some("overloaded")) => "Provider overloaded…",
            ("reconnecting", Some("server_error")) => "Provider server error…",
            ("reconnecting", Some("auth")) => "Provider rejected the sign-in…",
            ("reconnecting", Some("policy")) => "Safety filter refused the reply…",
            ("reconnecting", Some("first_response_timeout")) => "No response from the provider yet…",
            ("reconnecting", Some("stalled")) => "Provider stopped sending data…",
            ("reconnecting", Some(_)) => "Reconnecting…",
            ("compacting", _) => "Compacting conversation",
            ("tool-use" | "responding", _) if !self.activity.quiet => "Working",
            _ if self.activity.quiet => "Still thinking",
            _ => "Thinking",
        }
    }

    /// The status line: what it does, and for how long it has worked.
    pub fn line(&self, strings: &Strings, now_ms: i64) -> String {
        let phrase = strings.t(self.phrase());
        match elapsed(strings, self.activity.worked_ms(now_ms)) {
            time if time.is_empty() => phrase.into_owned(),
            time => format!("{phrase} \u{b7} {time}"),
        }
    }
}

/// The route a turn runs on, as the footer shows it: the model, then its effort.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteLabel {
    pub provider: Option<String>,
    pub model: String,
    pub effort: Option<String>,
}

impl RouteLabel {
    /// From a route value (`agent/getLeadHomeRoute`, a `ModelSelection`): `provider`, `model`, `effort`.
    pub fn from_value(value: &serde_json::Value) -> Option<RouteLabel> {
        let text = |key: &str| value[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        Some(RouteLabel { provider: text("provider"), model: text("model")?, effort: text("effort") })
    }

    /// The provider as a person reads it: a custom provider's id is not a name.
    pub fn provider_name(&self) -> Option<String> {
        let provider = self.provider.as_deref()?;
        if provider.starts_with("custom-") {
            return None;
        }
        Some(provider.trim_end_matches("-oauth").to_owned())
    }

    /// The effort's catalog key (`Effort: High`), which Mixdog shows as the effort's own word.
    pub fn effort_key(&self) -> Option<String> {
        let effort = self.effort.as_deref()?;
        let word = match effort.to_ascii_lowercase().as_str() {
            "none" => "None",
            "minimal" => "Minimal",
            "low" => "Low",
            "medium" => "Medium",
            "high" => "High",
            "xhigh" => "XHigh",
            "max" => "Max",
            _ => return None,
        };
        Some(format!("Effort: {word}"))
    }
}

pub enum ComposerEvent {
    Send(String),
    /// Stop the running turn.
    Stop,
    /// Take a queued prompt back into the field, by its id.
    Unqueue(String),
    PickFolder,
}

pub struct Composer {
    input: Entity<TextareaState>,
    /// Why it takes no input (the connection is down), or `None` when it does.
    blocked: Option<SharedString>,
    /// A new task's composer: the project chip picks the folder.
    draft: bool,
    folder: Option<String>,
    route: Option<RouteLabel>,
    running: Option<Running>,
    queued: Vec<Queued>,
    _subscription: Subscription,
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    pub fn new(draft: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(cx, "Ask anything…");
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8).submit_on_enter(true).placeholder(placeholder));
        let subscription = cx.subscribe_in(&input, window, |this, state, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { secondary, shift } = event {
                let composing = state.update(cx, |state, cx| state.marked_text_range(window, cx)).is_some();
                let text = state.read(cx).value().to_string();
                if let EnterOutcome::Send(prompt) = on_enter(*shift, *secondary, composing, &text, this.blocked.is_none()) {
                    this.send(prompt, window, cx);
                }
            }
        });
        Composer { input, blocked: None, draft, folder: None, route: None, running: None, queued: Vec::new(), _subscription: subscription }
    }

    /// Stops the running turn, once.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.blocked.is_none() && self.running.as_ref().is_some_and(|running| !running.stopping) {
            cx.emit(ComposerEvent::Stop);
        }
    }

    fn send(&mut self, prompt: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |state, cx| state.set_value("", window, cx));
        cx.emit(ComposerEvent::Send(prompt));
    }

    fn send_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        if let EnterOutcome::Send(prompt) = on_enter(false, false, false, &text, self.blocked.is_none()) {
            self.send(prompt, window, cx);
        }
    }

    /// Puts a prompt that a stop handed back into the field, unless something has been typed since.
    pub fn take_back(&mut self, prompt: String, window: &mut Window, cx: &mut Context<Self>) {
        if !prompt.is_empty() && self.is_empty(cx) {
            self.set_text(prompt, window, cx);
        }
    }

    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub fn set_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |state, cx| state.set_value(text, window, cx));
    }

    /// Nothing typed.
    pub fn is_empty(&self, cx: &App) -> bool {
        self.input.read(cx).value().trim().is_empty()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |state, cx| state.focus(window, cx));
    }

    pub fn set_blocked(&mut self, blocked: Option<SharedString>, cx: &mut Context<Self>) {
        if self.blocked != blocked {
            self.blocked = blocked;
            cx.notify();
        }
    }

    pub fn set_draft(&mut self, draft: bool, cx: &mut Context<Self>) {
        if self.draft != draft {
            self.draft = draft;
            cx.notify();
        }
    }

    pub fn set_folder(&mut self, folder: Option<String>, cx: &mut Context<Self>) {
        if self.folder != folder {
            self.folder = folder;
            cx.notify();
        }
    }

    pub fn set_route(&mut self, route: Option<RouteLabel>, cx: &mut Context<Self>) {
        if self.route != route {
            self.route = route;
            cx.notify();
        }
    }

    pub fn set_running(&mut self, running: Option<Running>, cx: &mut Context<Self>) {
        if self.running != running {
            self.running = running;
            cx.notify();
        }
    }

    pub fn set_queued(&mut self, queued: Vec<Queued>, cx: &mut Context<Self>) {
        if self.queued != queued {
            self.queued = queued;
            cx.notify();
        }
    }

    /// The prompts that wait for the running turn, a line each, above the field they can be taken back into.
    fn queue(&self, app: &AppTheme, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let (title, edit) = (t(cx, "Queued"), t(cx, "Edit"));
        let rows = self.queued.iter().enumerate().map(|(index, queued)| {
            let (id, edit) = (queued.id.clone(), edit.clone());
            let line = queued.text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default().trim().to_owned();
            h_flex()
                .id(("queued", index))
                .w_full()
                .h(px(28.))
                .gap(px(8.))
                .pl(px(8.))
                .text_size(app.font_meta)
                .text_color(app.text_muted)
                .child(div().flex_none().child(title.clone()))
                .child(div().min_w_0().flex_1().truncate().text_color(app.text_soft).child(line))
                .child(
                    div()
                        .id("unqueue")
                        .size(px(24.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(app.radius_md)
                        .cursor_pointer()
                        .hover(|style| style.bg(app.hover))
                        .child(Icon::new(gpui_kit::assets::IconName::Pencil).size(px(14.)).text_color(app.icon_muted))
                        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(edit.clone()).build(window, cx))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ComposerEvent::Unqueue(id.clone())))),
                )
        });
        rows.collect()
    }

    /// What the running turn is doing, beside the project chip. The mark's steps draw the time anew; a turn that waits for the
    /// person stands still.
    fn status(&self, app: &AppTheme, cx: &App) -> Option<Div> {
        let running = self.running.as_ref().filter(|_| self.blocked.is_none())?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let line = running.line(&cx.global::<I18n>().0, i64::try_from(now.as_millis()).unwrap_or(i64::MAX));
        let mark = match running.waits_for {
            Some(_) if !running.stopping => Icon::new(IconName::TriangleAlert).size(px(12.)).text_color(app.status_needs_you).into_any_element(),
            _ => WorkingMark::new(app.status_running).with_size(Size::XSmall).into_any_element(),
        };
        Some(h_flex().min_w_0().gap(px(6.)).text_size(app.font_meta).text_color(app.text_muted).child(mark).child(div().min_w_0().truncate().child(line)))
    }

    fn project_chip(&self, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let name = self
            .folder
            .as_deref()
            .and_then(|folder| std::path::Path::new(folder).file_name().map(|name| name.to_string_lossy().into_owned()))
            .map(SharedString::from)
            .unwrap_or_else(|| t(cx, "Project"));
        let draft = self.draft;
        h_flex()
            .id("project-chip")
            .h(px(28.))
            .gap(px(4.))
            .pl(px(8.))
            .pr(px(8.))
            .rounded(app.radius_md)
            .text_color(app.text)
            .text_size(app.font_ui)
            .child(Icon::new(IconName::Folder).size(px(14.)).text_color(app.icon_muted))
            .child(div().child(name))
            .when(draft, |chip| {
                chip.child(Icon::new(IconName::ChevronDown).size(px(14.)).text_color(app.text))
                    .cursor_pointer()
                    .hover(|style| style.bg(app.hover))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::PickFolder)))
            })
            .when_some(self.folder.clone().filter(|_| draft), |chip, folder| {
                chip.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(folder.clone()).build(window, cx))
            })
    }

    fn route_label(&self, app: &AppTheme, cx: &App) -> Option<impl IntoElement> {
        let route = self.route.as_ref()?;
        let effort = route.effort_key().map(|key| t(cx, &key));
        Some(
            h_flex()
                .h(px(28.))
                .gap(px(6.))
                .px(px(8.))
                .text_size(app.font_ui)
                .when_some(route.provider_name(), |line, provider| line.child(div().text_color(app.text_muted).child(provider)))
                .child(div().text_color(app.text).font_weight(FontWeight::SEMIBOLD).child(route.model.clone()))
                .when_some(effort, |line, effort| line.child(div().text_color(app.text_muted).child(effort))),
        )
    }
}

impl Render for Composer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let text = self.input.read(cx).value();
        let can_send = self.blocked.is_none() && !text.trim().is_empty();
        let stops = self.running.as_ref().filter(|_| self.blocked.is_none() && text.trim().is_empty());
        let can_stop = stops.is_some_and(|running| !running.stopping);
        let (mark, label) = if stops.is_some() {
            (div().size(px(10.)).rounded(px(2.)).bg(app.sheet).into_any_element(), t(cx, "Stop"))
        } else {
            (Icon::new(IconName::ArrowUp).size(px(16.)).text_color(app.sheet).into_any_element(), t(cx, "Send"))
        };
        let send = div()
            .id("send")
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(app.text)
            .child(mark)
            .map(|button| {
                if can_send || can_stop {
                    button.cursor_pointer().hover(|style| style.opacity(0.8)).on_click(cx.listener(move |this, _, window, cx| {
                        if can_stop {
                            this.stop(cx);
                        } else {
                            this.send_typed(window, cx);
                        }
                    }))
                } else {
                    button.opacity(0.6)
                }
            })
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx));
        let card = v_flex()
            .w_full()
            .rounded(app.radius_sheet)
            .bg(app.composer_surface)
            .border_1()
            .border_color(app.border_muted)
            .shadow(vec![BoxShadow {
                color: hsla(0., 0., 0., 0.16),
                offset: point(px(0.), px(12.)),
                blur_radius: px(24.),
                spread_radius: px(-4.),
                inset: false,
            }])
            .child(
                div().w_full().px(px(16.)).pt(px(10.)).pb(px(2.)).min_h(px(44.)).text_size(app.font_reply).line_height(app.line_body).child(
                    Textarea::new(&self.input)
                        .appearance(false)
                        .bordered(false)
                        .disabled(self.blocked.is_some())
                        .text_size(app.font_reply)
                        .line_height(app.line_body),
                ),
            )
            .child(h_flex().w_full().h(px(44.)).px(px(8.)).justify_between().child(h_flex().min_w_0().children(self.route_label(&app, cx))).child(send));
        let queue = self.queue(&app, cx);
        let band = h_flex().h(px(46.)).items_center().justify_between().gap(px(12.)).child(self.project_chip(&app, cx).flex_none());
        let escape = cx.listener(|this, event: &KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                this.stop(cx);
            }
        });
        v_flex().w_full().on_key_down(escape).child(band.children(self.status(&app, cx).map(|status| status.pr(px(8.))))).children(queue).child(card).child(
            h_flex()
                .min_h(px(12.))
                .px(px(16.))
                .py(px(6.))
                .text_size(app.font_meta)
                .text_color(app.text_muted)
                .when_some(self.blocked.clone(), |line, reason| line.child(reason)),
        )
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the Kit's glob brings GPUI's own `test` attribute, which would shadow Rust's.
    use coy_i18n::{Locale, Strings};
    use coy_presentation::Activity;

    use super::{EnterOutcome, RouteLabel, Running, Wait, on_enter};

    #[test]
    fn the_status_says_what_the_turn_does_and_for_how_long() {
        let activity = Activity { mode: "requesting".into(), since: 10_000, paused_since: None, quiet: false, retry: None };
        let running = |activity: Activity| Running { activity, waits_for: None, stopping: false };
        let line = |running: &Running| running.line(&Strings::new(Locale::En), 75_000);
        let with = |change: fn(&mut Activity)| {
            let mut changed = activity.clone();
            change(&mut changed);
            line(&running(changed))
        };
        assert_eq!(running(activity.clone()).line(&Strings::new(Locale::En), 10_900), "Thinking", "no time under a second");
        assert_eq!(with(|_| {}), "Thinking · 1m 05s");
        assert_eq!(with(|a| a.mode = "tool-use".into()), "Working · 1m 05s");
        assert_eq!(with(|a| (a.mode, a.quiet) = ("responding".into(), true)), "Still thinking · 1m 05s");
        assert_eq!(with(|a| a.mode = "compacting".into()), "Compacting conversation · 1m 05s");
        assert_eq!(with(|a| a.mode = "reconnecting".into()), "Thinking · 1m 05s", "the first retry is no news");
        assert_eq!(with(|a| (a.mode, a.retry) = ("reconnecting".into(), Some("overloaded".into()))), "Provider overloaded… · 1m 05s");
        assert_eq!(with(|a| (a.mode, a.retry) = ("reconnecting".into(), Some("other".into()))), "Reconnecting… · 1m 05s");
        // A wait on the person stops the time, and a stop is said before anything else.
        let waiting = Running { activity: Activity { paused_since: Some(22_000), ..activity }, waits_for: Some(Wait::Approval), stopping: false };
        assert_eq!(line(&waiting), "Waiting for approval · 12s");
        assert_eq!(line(&Running { waits_for: Some(Wait::Answer), ..waiting.clone() }), "Waiting for your answer · 12s");
        assert_eq!(line(&Running { stopping: true, ..waiting }), "Stopping… · 12s");
    }

    #[test]
    fn enter_sends_and_shift_enter_is_a_new_line() {
        assert_eq!(on_enter(false, false, false, "  make the build  ", true), EnterOutcome::Send("make the build".into()));
        assert_eq!(on_enter(true, false, false, "line one", true), EnterOutcome::Keep);
        assert_eq!(on_enter(true, true, false, "ctrl-shift-enter sends", true), EnterOutcome::Send("ctrl-shift-enter sends".into()));
        assert_eq!(on_enter(false, true, false, "ctrl-enter sends", true), EnterOutcome::Send("ctrl-enter sends".into()));
    }

    #[test]
    fn enter_never_sends_while_composing_when_empty_or_disconnected() {
        assert_eq!(on_enter(false, false, true, "안녕하세", true), EnterOutcome::Keep, "the input method owns an Enter while it composes");
        assert_eq!(on_enter(false, false, false, " \n\t", true), EnterOutcome::Keep);
        assert_eq!(on_enter(false, false, false, "hello", false), EnterOutcome::Keep);
        assert_eq!(on_enter(false, false, false, "줄 하나\n줄 둘", true), EnterOutcome::Send("줄 하나\n줄 둘".into()));
    }

    #[test]
    fn the_route_label_reads_like_mixdogs_footer() {
        let route = RouteLabel::from_value(&serde_json::json!({"provider":"custom-1111","model":"smoke","effort":"high"})).unwrap();
        assert_eq!(route.model, "smoke");
        assert_eq!(route.provider_name(), None);
        assert_eq!(route.effort_key().as_deref(), Some("Effort: High"));
        let named = RouteLabel::from_value(&serde_json::json!({"provider":"anthropic-oauth","model":"claude-opus-5-5"})).unwrap();
        assert_eq!(named.provider_name().as_deref(), Some("anthropic"));
        assert_eq!(named.effort_key(), None);
        assert_eq!(RouteLabel::from_value(&serde_json::json!({"provider":"p"})), None);
    }
}
