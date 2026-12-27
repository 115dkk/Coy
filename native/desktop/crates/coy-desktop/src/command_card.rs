//! The card of a running command that asks the person something (ADR 0045): the last lines it wrote and its question, as a terminal has them,
//! and under them what can be answered. One that only may be asking is a line until the person opens it.

use std::sync::Arc;

use coy_presentation::asking::{CommandReply, ShellPrompt, ShellPromptAction, ShellPromptCertainty, ShellPromptKind, is_secret, yes_and_no};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::fonts::{self, CodeText};
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// A button of the card: its name, how it looks and what it says to the command. `None` sends what the field holds.
type Way = (&'static str, Look, Option<CommandReply>);

fn title(prompt: &ShellPrompt) -> &'static str {
    match prompt.kind {
        _ if prompt.certainty == ShellPromptCertainty::Maybe => "May be waiting for input",
        _ if !prompt.interactive => "Command waiting for input",
        ShellPromptKind::Password => "Enter the password",
        ShellPromptKind::Code => "Enter the verification code",
        ShellPromptKind::YesNo => "Answer yes or no",
        ShellPromptKind::Text | ShellPromptKind::Key => "Answer the command's question",
    }
}

/// Whether the answer is written. A question for a yes or a no that does not spell the two has nothing to put on buttons.
fn has_field(prompt: &ShellPrompt) -> bool {
    prompt.interactive
        && match prompt.kind {
            ShellPromptKind::Password | ShellPromptKind::Code | ShellPromptKind::Text => true,
            ShellPromptKind::YesNo => yes_and_no(&prompt.question).is_none(),
            ShellPromptKind::Key => false,
        }
}

/// The buttons from left to right. The command can be ended whatever it asks.
fn ways(prompt: &ShellPrompt) -> Vec<Way> {
    let answer = |text: &str| Some(CommandReply::Answer(text.to_owned()));
    let mut ways: Vec<Way> = vec![("Stop command", Look::Danger, Some(CommandReply::Act(ShellPromptAction::Stop)))];
    if has_field(prompt) {
        ways.push(("Enter", Look::Primary, None));
    } else if !prompt.interactive {
        let again = Some(CommandReply::Act(ShellPromptAction::RunInteractively));
        ways.extend(prompt.can_run_interactively.then_some(("Run again", Look::Primary, again)));
    } else if let Some((yes, no)) = yes_and_no(&prompt.question).filter(|_| prompt.kind == ShellPromptKind::YesNo) {
        ways.extend([("No", Look::Plain, answer(no)), ("Yes", Look::Primary, answer(yes))]);
    } else {
        ways.push(("Continue", Look::Primary, answer("")));
    }
    ways
}

/// What the agent says that the command does.
fn said(prompt: &ShellPrompt) -> Option<&str> {
    prompt.description.as_deref().map(str::trim).filter(|said| !said.is_empty())
}

pub struct CommandCard {
    prompt: Arc<ShellPrompt>,
    /// A line, not yet a card.
    folded: bool,
    /// What the command wrote before it asked, once that is read.
    before: Vec<String>,
    /// How many commands wait in the conversation, with this one.
    waiting: usize,
    field: Option<Entity<InputState>>,
    /// The person has the field hide an answer that nobody took for a secret.
    hidden: bool,
    /// It takes an answer: none is on its way, and the connection stands.
    open: bool,
    /// The last answer did not reach the command.
    failed: bool,
    _subscription: Option<Subscription>,
}

impl EventEmitter<CommandReply> for CommandCard {}

impl CommandCard {
    pub fn new(prompt: Arc<ShellPrompt>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = has_field(&prompt).then(|| {
            let placeholder = match prompt.kind {
                ShellPromptKind::Password => t(cx, "Password"),
                ShellPromptKind::Code => t(cx, "Verification code"),
                _ => t(cx, "Answer"),
            };
            cx.new(|cx| InputState::new(window, cx).masked(is_secret(prompt.kind)).placeholder(placeholder))
        });
        let subscription = field.as_ref().map(|field| {
            cx.subscribe_in(field, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.send(window, cx);
                }
            })
        });
        let folded = prompt.certainty == ShellPromptCertainty::Maybe;
        CommandCard { prompt, folded, before: Vec::new(), waiting: 1, field, hidden: false, open: true, failed: false, _subscription: subscription }
    }

    /// Whether it is about `prompt` as that stands now: what only may have been a question can turn out to ask for a password.
    pub fn is_of(&self, prompt: &ShellPrompt) -> bool {
        *self.prompt == *prompt
    }

    pub fn set_before(&mut self, before: Vec<String>, cx: &mut Context<Self>) {
        self.before = before;
        cx.notify();
    }

    pub fn set_open(&mut self, open: bool, waiting: usize, cx: &mut Context<Self>) {
        if (self.open, self.waiting) != (open, waiting) {
            (self.open, self.waiting) = (open, waiting);
            cx.notify();
        }
    }

    pub fn set_failed(&mut self, failed: bool, cx: &mut Context<Self>) {
        self.failed = failed;
        cx.notify();
    }

    pub fn takes_keys(&self) -> bool {
        !self.folded && self.field.is_some()
    }

    /// The keyboard goes to the field, when there is one.
    pub fn take_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.field.as_ref().filter(|_| !self.folded) {
            field.update(cx, |field, cx| field.focus(window, cx));
        }
    }

    fn unfold(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.folded = false;
        self.take_keys(window, cx);
        cx.notify();
    }

    /// What the field holds goes to the command, and stays nowhere here.
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.field.clone().filter(|_| self.open) else { return };
        let text = field.read(cx).value().to_string();
        // An empty password is a slip of the hand. An empty line may be the answer that stands in the question's brackets.
        if text.is_empty() && is_secret(self.prompt.kind) {
            return;
        }
        field.update(cx, |field, cx| field.set_value("", window, cx));
        cx.emit(if is_secret(self.prompt.kind) || self.hidden { CommandReply::Secret(text) } else { CommandReply::Answer(text) });
    }

    fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hidden = !self.hidden;
        if let Some(field) = &self.field {
            let hidden = self.hidden;
            field.update(cx, |field, cx| {
                field.set_masked(hidden, window, cx);
                field.focus(window, cx);
            });
        }
        cx.notify();
    }

    /// The command with its folder, what it wrote, and the question where its cursor stands.
    fn terminal(&self, app: &AppTheme, cx: &App) -> Div {
        let whole = SharedString::from(self.prompt.command.clone());
        let head = h_flex()
            .w_full()
            .min_h(px(28.))
            .gap(px(8.))
            .px(px(10.))
            .py(px(4.))
            .text_size(app.font_meta)
            .child(Icon::new(IconName::SquareTerminal).size(px(14.)).text_color(app.icon_muted).flex_none())
            .child(
                div()
                    .id("command")
                    .min_w_0()
                    .line_clamp(2)
                    .code_font(cx)
                    .child(whole.clone())
                    .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx)),
            )
            .child(div().min_w(px(80.)).flex_1().truncate().text_color(app.text_muted).child(self.prompt.cwd.clone()));
        let before = self.before.iter().map(|line| div().w_full().min_w_0().line_clamp(3).text_color(app.text_muted).child(line.clone()));
        v_flex().w_full().overflow_hidden().rounded(app.radius_lg).bg(app.surface_plate).border_1().border_color(app.border_muted).child(head).child(
            v_flex()
                .w_full()
                .px(px(10.))
                .py(px(6.))
                .gap(px(2.))
                .border_t_1()
                .border_color(app.border_muted)
                .code_font(cx)
                .text_size(app.font_code)
                .children(before)
                .child(div().w_full().min_w_0().line_clamp(6).child(self.prompt.question.clone())),
        )
    }

    fn closing(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let close = t(cx, "Close");
        let cross = div().id("close-command").size(px(24.)).flex_none().flex().items_center().justify_center().rounded(app.radius_md);
        let hover = app.hover;
        cross
            .child(Icon::new(IconName::Close).size(px(14.)).text_color(app.icon_muted))
            .when(self.open, |button| {
                let put_away = cx.listener(|_, _, _, cx| cx.emit(CommandReply::Act(ShellPromptAction::Dismiss)));
                button.cursor_pointer().hover(move |style| style.bg(hover)).on_click(put_away)
            })
            .tooltip(move |window, cx| Tooltip::new(close.clone()).build(window, cx))
    }

    /// What it says while nobody knows whether the command asks.
    fn line(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let view = widgets::button("view-command", t(cx, "View"), Look::Plain, true, app).flex_none();
        let words = said(&self.prompt).map_or_else(|| div().code_font(cx).child(self.prompt.command.clone()), |said| div().child(said.to_owned()));
        h_flex()
            .w_full()
            .gap(px(10.))
            .pl(px(14.))
            .pr(px(8.))
            .py(px(8.))
            .rounded(app.radius_lg)
            .bg(app.hover)
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .text_color(app.text)
            .child(Icon::new(IconName::SquareTerminal).size(px(16.)).text_color(app.icon_muted).flex_none())
            .child(div().flex_none().font_weight(fonts::LABEL).child(t(cx, title(&self.prompt))))
            .child(words.flex_1().min_w_0().truncate().text_color(app.text_muted))
            .child(view.on_click(cx.listener(|this, _, window, cx| this.unfold(window, cx))))
            .child(self.closing(app, cx))
    }

    fn answer_line(&self, field: &Entity<InputState>, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let secret = is_secret(self.prompt.kind);
        let input = Input::new(field).disabled(!self.open);
        let hide = (!secret).then(|| {
            let (icon, words) = (if self.hidden { IconName::EyeOff } else { IconName::Eye }, t(cx, "Private"));
            div()
                .id("hide-answer")
                .size(px(28.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(app.radius_md)
                .cursor_pointer()
                .hover(|style| style.bg(app.hover))
                .when(self.hidden, |button| button.bg(app.hover))
                .child(Icon::new(icon).size(px(14.)).text_color(app.icon_muted))
                .tooltip(move |window, cx| Tooltip::new(words.clone()).build(window, cx))
                .on_click(cx.listener(|this, _, window, cx| this.hide(window, cx)))
        });
        h_flex().w_full().gap(px(6.)).child(div().flex_1().min_w_0().child(if secret { input.mask_toggle() } else { input })).children(hide)
    }
}

impl Render for CommandCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let open = self.open;
        if self.folded {
            return self.line(&app, cx);
        }
        let note = (!self.prompt.interactive).then(|| {
            let mut words = t(cx, "It can't take an answer as it runs now.").to_string();
            if self.prompt.can_run_interactively {
                words = format!("{words} {}", t(cx, "Run again, and it asks here."));
            }
            div().text_color(app.text_muted).child(words)
        });
        let failed = self.failed.then(|| div().text_size(app.font_meta).text_color(app.danger).child(t(cx, "Input was not sent.")));
        let buttons: Vec<_> = ways(&self.prompt)
            .into_iter()
            .map(|(label, look, reply)| {
                widgets::button(label, t(cx, label), look, open, &app).when(open, |button| {
                    button.on_click(cx.listener(move |this, _, window, cx| match &reply {
                        Some(reply) => cx.emit(reply.clone()),
                        None => this.send(window, cx),
                    }))
                })
            })
            .collect();
        let field = self.field.clone().map(|field| self.answer_line(&field, &app, cx));
        v_flex()
            .w_full()
            .p(px(16.))
            .gap(px(12.))
            .rounded(app.radius_xl)
            .border_1()
            .border_color(app.border_muted)
            .bg(app.popup_bg)
            .shadow(vec![
                BoxShadow { color: hsla(0., 0., 0., 0.28), offset: point(px(0.), px(12.)), blur_radius: px(28.), spread_radius: px(0.), inset: false },
                BoxShadow { color: hsla(0., 0., 0., 0.16), offset: point(px(0.), px(2.)), blur_radius: px(6.), spread_radius: px(0.), inset: false },
            ])
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .text_color(app.text)
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(div().min_w_0().truncate().text_size(app.font_body).font_weight(fonts::TITLE).child(t(cx, title(&self.prompt))))
                    .children(
                        (self.waiting > 1).then(|| div().flex_none().text_size(app.font_meta).text_color(app.text_muted).child(format!("1/{}", self.waiting))),
                    )
                    .child(div().flex_1())
                    .child(self.closing(&app, cx)),
            )
            .children(said(&self.prompt).map(|said| div().w_full().line_clamp(3).text_color(app.text_muted).child(said.to_owned())))
            .child(self.terminal(&app, cx))
            .children(note)
            .children(field)
            .children(failed)
            .child(h_flex().w_full().justify_end().gap(px(8.)).children(buttons))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    // `gpui_kit` has a `test` of its own.
    use super::{CommandReply, ShellPrompt, has_field, said, title, ways};

    /// A command that may be asking, or may only work on in silence.
    fn may_ask(said: &str) -> ShellPrompt {
        let prompt = json!({ "promptId": "p", "threadId": "t", "taskId": "b1", "command": "make", "description": said, "cwd": "/w", "question": "Name:",
            "kind": "text", "certainty": "maybe", "interactive": true, "canRunInteractively": false, "askedAt": 1 });
        serde_json::from_value(prompt).unwrap()
    }

    fn asks(kind: &str, question: &str, interactive: bool, again: bool) -> ShellPrompt {
        serde_json::from_value(json!({ "promptId": "p", "threadId": "t", "taskId": "b1", "command": "apt install ripgrep", "cwd": "/w", "question": question,
            "kind": kind, "certainty": "asked", "interactive": interactive, "canRunInteractively": again, "askedAt": 1 }))
        .unwrap()
    }

    #[test]
    fn a_card_offers_what_its_question_can_be_answered_with() {
        let shown = |prompt: ShellPrompt| {
            let replies = ways(&prompt).into_iter().map(|(label, _, reply)| match reply {
                Some(CommandReply::Answer(text)) => format!("{label}={text}"),
                Some(_) => label.to_owned(),
                None => format!("{label}…"),
            });
            (has_field(&prompt), replies.collect::<Vec<_>>().join(", "))
        };
        let cases = [
            (asks("yesNo", "Do you want to continue? [Y/n]", true, false), false, "Stop command, No=n, Yes=Y"),
            (asks("yesNo", "Go on?", true, false), true, "Stop command, Enter…"),
            (asks("password", "Password:", true, false), true, "Stop command, Enter…"),
            (asks("text", "Name (y/n is one)?", true, false), true, "Stop command, Enter…"),
            (asks("key", "Press any key", true, false), false, "Stop command, Continue="),
            (asks("password", "Password:", false, true), false, "Stop command, Run again"),
            (asks("text", "Which?", false, false), false, "Stop command"),
        ];
        for (prompt, field, buttons) in cases {
            assert_eq!(shown(prompt.clone()), (field, buttons.to_owned()), "{}", prompt.question);
        }
    }

    #[test]
    fn what_only_may_be_a_question_is_not_called_one() {
        assert_eq!(title(&may_ask("")), "May be waiting for input");
        assert_eq!((said(&may_ask(" \n")), said(&may_ask("Builds it"))), (None, Some("Builds it")));
    }

    #[test]
    fn every_word_of_the_card_is_in_the_catalogs() {
        let kinds = ["yesNo", "text", "password", "code", "key"];
        let titles = kinds.map(|kind| title(&asks(kind, "?", true, false))).into_iter().chain([title(&asks("text", "?", false, false)), title(&may_ask(""))]);
        // "No" is Spanish and Italian as well.
        assert_eq!(crate::strings::tests::untranslated(titles.chain(["Stop command", "Enter", "Run again", "Yes", "Continue", "View", "Close"])), [""; 0]);
    }
}
