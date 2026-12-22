//! The card of an agent's questions (QuestionCard.tsx, question-card-logic.ts): one question at a time with its options, an
//! answer in the person's own words, and one button that skips, goes on, sends or closes, as the answers stand.

use std::collections::BTreeSet;

use coy_presentation::Question;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_protocol::{QuestionAnswer, ToolApprovalDecision};
use serde_json::json;

use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// The most the core takes as an answer in the person's own words (`ASK_USER_MAX_TEXT`), in UTF-16 units.
pub const LONGEST_ANSWER: usize = 4000;

/// One question's answer as far as it is given: picked options, or a text. One takes the place of the other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Draft {
    picked: BTreeSet<usize>,
    text: String,
}

impl Draft {
    fn answered(&self) -> bool {
        !self.picked.is_empty() || !self.text.trim().is_empty()
    }
}

/// What the card's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Skip,
    Next,
    Send,
    /// The last question, and none has an answer.
    Close,
}

/// The answers, and the question that is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Answers {
    drafts: Vec<Draft>,
    at: usize,
}

impl Answers {
    fn new(questions: usize) -> Self {
        Answers { drafts: vec![Draft::default(); questions], at: 0 }
    }

    fn pick(&mut self, option: usize, multi: bool) {
        let draft = &mut self.drafts[self.at];
        draft.text.clear();
        if !multi {
            draft.picked = BTreeSet::from([option]);
        } else if !draft.picked.remove(&option) {
            draft.picked.insert(option);
        }
    }

    fn write(&mut self, text: &str) {
        let draft = &mut self.drafts[self.at];
        if !text.trim().is_empty() {
            draft.picked.clear();
        }
        draft.text = text.to_owned();
    }

    fn step(&self) -> Step {
        let last = self.at + 1 >= self.drafts.len();
        match (self.drafts[self.at].answered(), last) {
            (true, false) => Step::Next,
            (false, false) => Step::Skip,
            (_, true) if self.drafts.iter().any(Draft::answered) => Step::Send,
            _ => Step::Close,
        }
    }

    /// The answers as the core takes them, one a question; `None` for one that was skipped.
    fn given(&self, questions: &[Question]) -> Vec<Option<QuestionAnswer>> {
        let answer = |(question, draft): (&Question, &Draft)| {
            let text = draft.text.trim();
            let selected = draft.picked.iter().filter_map(|option| Some(question.options.get(*option)?.label.clone())).collect();
            draft.answered().then(|| QuestionAnswer { selected, text: (!text.is_empty()).then(|| text.to_owned()) })
        };
        questions.iter().zip(&self.drafts).map(answer).collect()
    }
}

fn decision(value: serde_json::Value) -> ToolApprovalDecision {
    serde_json::from_value(value).expect("a ToolApprovalDecision")
}

/// A message in the composer that answers the questions, with what was already picked on the card.
pub fn replied(text: &str, picked: Vec<Option<QuestionAnswer>>) -> ToolApprovalDecision {
    let mut value = json!({ "approved": true, "reply": text });
    if picked.iter().any(Option::is_some) {
        value["answers"] = json!(picked);
    }
    decision(value)
}

/// The questions closed without an answer: the agent goes on by its own judgment.
pub fn dismissed() -> ToolApprovalDecision {
    decision(json!({ "approved": false, "reason": "dismissed by user" }))
}

pub struct QuestionCard {
    questions: Vec<Question>,
    answers: Answers,
    /// The answer in the person's own words to the question that is shown.
    words: Entity<InputState>,
    /// It takes an answer: none is on its way, and the connection stands.
    open: bool,
    _subscription: Subscription,
}

/// The person's decision on the whole request.
impl EventEmitter<ToolApprovalDecision> for QuestionCard {}

impl QuestionCard {
    pub fn new(questions: Vec<Question>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(cx, "Type your own answer");
        let words = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscription = cx.subscribe_in(&words, window, |this, words, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                this.answers.write(&words.read(cx).value());
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.advance(window, cx),
            _ => {}
        });
        QuestionCard { answers: Answers::new(questions.len()), questions, words, open: true, _subscription: subscription }
    }

    pub fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.open != open {
            self.open = open;
            cx.notify();
        }
    }

    pub fn given(&self) -> Vec<Option<QuestionAnswer>> {
        self.answers.given(&self.questions)
    }

    fn show(&mut self, question: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.answers.at = question;
        let text = self.answers.drafts[question].text.clone();
        self.words.update(cx, |words, cx| words.set_value(text, window, cx));
        cx.notify();
    }

    fn advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        match self.answers.step() {
            Step::Skip | Step::Next => self.show(self.answers.at + 1, window, cx),
            Step::Send => cx.emit(decision(json!({ "approved": true, "answers": self.given() }))),
            Step::Close => cx.emit(dismissed()),
        }
    }

    fn pick(&mut self, option: usize, window: &mut Window, cx: &mut Context<Self>) {
        let multi = self.questions[self.answers.at].multi_select;
        self.answers.pick(option, multi);
        self.show(self.answers.at, window, cx);
        // The one option of a question is its whole answer.
        if !multi {
            self.advance(window, cx);
        }
    }

    fn option(&self, at: usize, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let question = &self.questions[self.answers.at];
        let option = &question.options[at];
        let picked = self.answers.drafts[self.answers.at].picked.contains(&at);
        let mark = div()
            .size(px(16.))
            .mt(px(2.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .map(|mark| if question.multi_select { mark.rounded(px(4.)) } else { mark.rounded_full() })
            .border_1()
            .map(|mark| if picked { mark.border_color(app.accent_bg).bg(app.accent_bg) } else { mark.border_color(app.icon_muted) })
            .when(picked && question.multi_select, |mark| mark.child(Icon::new(IconName::Check).size(px(12.)).text_color(app.accent_fg)))
            .when(picked && !question.multi_select, |mark| mark.child(div().size(px(6.)).rounded_full().bg(app.accent_fg)));
        let recommended = question.recommended == Some(at);
        h_flex()
            .id(("option", at))
            .w_full()
            .items_start()
            .gap(px(10.))
            .px(px(10.))
            .py(px(7.))
            .rounded(app.radius_lg)
            .when(picked, |row| row.bg(app.hover))
            .map(|row| {
                if self.open {
                    row.cursor_pointer().hover(|style| style.bg(app.hover)).on_click(cx.listener(move |this, _, window, cx| this.pick(at, window, cx)))
                } else {
                    row.opacity(0.6)
                }
            })
            .child(mark)
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .child(div().min_w_0().child(option.label.clone()))
                            .when(recommended, |line| line.child(widgets::pill(t(cx, "Recommended"), crate::provider_model::Tone::Neutral, app))),
                    )
                    .when_some(option.description.clone().filter(|text| !text.trim().is_empty()), |copy, description| {
                        copy.child(div().text_size(app.font_meta).text_color(app.text_muted).child(description))
                    }),
            )
    }
}

impl Render for QuestionCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let (at, total) = (self.answers.at, self.questions.len());
        let question = self.questions[at].clone();
        let step = self.answers.step();
        let label = match step {
            Step::Skip => t(cx, "Skip"),
            Step::Next => t(cx, "Next"),
            Step::Send => t(cx, "Send"),
            Step::Close => t(cx, "Close"),
        };
        let look = if matches!(step, Step::Next | Step::Send) { Look::Primary } else { Look::Plain };
        let picked = self.answers.drafts[at].picked.len();
        let mut about = Vec::new();
        if total > 1 {
            about.push(SharedString::from(format!("{}/{total}", at + 1)));
        }
        if question.multi_select {
            about.push(if picked > 0 { t_with(cx, "{{count}} selected", &[("count", coy_i18n::Arg::Int(picked as i64))]) } else { t(cx, "Multiple") });
        }
        let options: Vec<_> = (0..question.options.len()).map(|option| self.option(option, &app, cx)).collect();
        let open = self.open;
        let close = t(cx, "Close question");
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
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if this.open && event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    cx.emit(dismissed());
                }
            }))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(app.font_body)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(question.header.clone().unwrap_or_default()),
                    )
                    .children(about.into_iter().map(|word| div().flex_none().text_size(app.font_meta).text_color(app.text_muted).child(word)))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("close-question")
                            .size(px(24.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(app.radius_md)
                            .child(Icon::new(IconName::Close).size(px(14.)).text_color(app.icon_muted))
                            .when(open, |button| {
                                button.cursor_pointer().hover(|style| style.bg(app.hover)).on_click(cx.listener(|_, _, _, cx| cx.emit(dismissed())))
                            })
                            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(close.clone()).build(window, cx)),
                    ),
            )
            .child(div().text_size(app.font_body).line_height(px(22.)).child(question.question))
            .child(v_flex().gap(px(2.)).children(options))
            .child(Input::new(&self.words).disabled(!open))
            .child(
                h_flex()
                    .justify_end()
                    .gap(px(8.))
                    .when(at > 0, |line| {
                        line.child(
                            widgets::action("previous-question", t(cx, "Previous"), Look::Plain, open, &app)
                                .when(open, |button| button.on_click(cx.listener(move |this, _, window, cx| this.show(at - 1, window, cx)))),
                        )
                    })
                    .child(
                        widgets::action("answer-question", label, look, open, &app)
                            .when(open, |button| button.on_click(cx.listener(|this, _, window, cx| this.advance(window, cx)))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use coy_presentation::{Approval, ApprovalKind, Question};
    use serde_json::json;

    use super::{Answers, Step, dismissed, replied};

    /// The questions of a request as the core sends it: the arguments of the agent's own call.
    fn questions() -> Vec<Question> {
        let request = json!({ "method": "item/tool/requestUserInput", "id": "2", "params": { "threadId": "t", "order": 1, "requestedAt": 1, "questions": [
            { "question": "Which colour?", "header": "Colour", "recommended": 1, "options": [{ "label": "Blue", "description": "It is calm." }, { "label": "Red" }] },
            { "question": "Where to?", "header": "Release", "multi_select": true, "options": [{ "label": "Windows" }, { "label": "Linux" }, { "label": "macOS" }] },
        ] } });
        let approval = Approval::from_request(&serde_json::from_value(request).unwrap()).unwrap();
        let ApprovalKind::Question(questions) = approval.kind else { panic!("questions") };
        questions
    }

    #[test]
    fn a_request_is_read_in_the_words_of_the_tool() {
        let questions = questions();
        assert_eq!(questions.iter().map(|q| (q.multi_select, q.recommended, q.options.len())).collect::<Vec<_>>(), [(false, Some(1), 2), (true, None, 3)]);
        assert_eq!(questions[0].options[0].description.as_deref(), Some("It is calm."));
    }

    #[test]
    fn the_button_skips_goes_on_sends_or_closes_as_the_answers_stand() {
        let mut answers = Answers::new(2);
        assert_eq!(answers.step(), Step::Skip);
        answers.pick(1, false);
        assert_eq!(answers.step(), Step::Next);
        answers.at = 1;
        assert_eq!(answers.step(), Step::Send, "the first one has an answer");
        assert_eq!(Answers { at: 1, ..Answers::new(2) }.step(), Step::Close);
        assert_eq!(Answers::new(1).step(), Step::Close);
    }

    #[test]
    fn options_and_words_take_each_others_place() {
        let questions = questions();
        let mut answers = Answers::new(2);
        answers.pick(0, false);
        answers.pick(1, false);
        assert_eq!(json!(answers.given(&questions)), json!([{ "selected": ["Red"] }, null]));
        answers.write(" Green ");
        assert_eq!(json!(answers.given(&questions)), json!([{ "selected": [], "text": "Green" }, null]));
        answers.pick(0, false);
        assert_eq!(json!(answers.given(&questions)), json!([{ "selected": ["Blue"] }, null]));
        answers.write("  ");
        assert_eq!(json!(answers.given(&questions)), json!([{ "selected": ["Blue"] }, null]), "blanks are no answer");

        answers.at = 1;
        for option in [2, 0, 1, 0] {
            answers.pick(option, true);
        }
        assert_eq!(json!(answers.given(&questions)), json!([{ "selected": ["Blue"] }, { "selected": ["Linux", "macOS"] }]));
    }

    #[test]
    fn a_message_answers_with_what_was_picked_before_it() {
        let questions = questions();
        let mut answers = Answers::new(2);
        assert_eq!(json!(replied("later", answers.given(&questions))), json!({ "approved": true, "reply": "later" }));
        answers.pick(1, false);
        let reply = json!(replied("the rest later", answers.given(&questions)));
        assert_eq!(reply, json!({ "approved": true, "reply": "the rest later", "answers": [{ "selected": ["Red"] }, null] }));
        assert_eq!(json!(dismissed()), json!({ "approved": false, "reason": "dismissed by user" }));
    }
}
