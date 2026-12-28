//! A question and its answer. The question is a quiet line, and the answer below it is what is read: no bubbles, and smaller than the
//! conversation, which this is not to be taken for.

use std::sync::Arc;

use coy_presentation::side_chat::{SideExchange, SideState, SideTrouble};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::text::{TextViewState, TextViewStyle};
use gpui_kit::component::{Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::super::{links, page};
use super::SideChatDocument;
use super::words::{Asked, words};
use crate::copy_button::{self, CopyButton};
use crate::shell;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::transcript::markdown_in;
use crate::widgets::{self, Look};
use crate::working_mark::WorkingMark;

/// Between the parts of an exchange.
const GAP: Pixels = px(6.);
/// So much of a provider's own words is shown.
const DETAIL: usize = 600;

pub(super) struct ExchangeView {
    exchange: Arc<SideExchange>,
    document: WeakEntity<SideChatDocument>,
    /// There is one as soon as there is something to read.
    markdown: Option<Entity<TextViewState>>,
    /// The buttons under the answer, which are seen while one of them has the focus.
    buttons: FocusHandle,
}

/// The Markdown of an answer. While it comes it stays as it is, so that what is added need not be read from the start.
fn markdown_of(exchange: &SideExchange, cx: &App) -> String {
    match exchange.state {
        SideState::Running => exchange.answer.clone(),
        _ => links::linked(&exchange.answer, page::is_offered(cx)).into_owned(),
    }
}

impl ExchangeView {
    pub(super) fn new(exchange: Arc<SideExchange>, document: WeakEntity<SideChatDocument>, cx: &mut Context<Self>) -> ExchangeView {
        let mut view = ExchangeView { exchange: exchange.clone(), document, markdown: None, buttons: cx.focus_handle() };
        view.set(exchange, cx);
        view
    }

    pub(super) fn set(&mut self, exchange: Arc<SideExchange>, cx: &mut Context<Self>) {
        let text = markdown_of(&exchange, cx);
        match &self.markdown {
            Some(markdown) => markdown.update(cx, |state, cx| state.set_text(&text, cx)),
            None if text.trim().is_empty() => {}
            None => self.markdown = Some(cx.new(|cx| TextViewState::markdown(&text, cx))),
        }
        self.exchange = exchange;
        cx.notify();
    }

    fn question(&self, is_heard: bool, app: &AppTheme) -> Div {
        // The mark has a place of its own beside the first line, so nothing moves when the answer grows or ends.
        let runs = is_heard && self.exchange.state == SideState::Running;
        let mark = div().w(px(16.)).h(app.line_ui).flex_none().flex().items_center().justify_end();
        let mark = mark.children(runs.then(|| WorkingMark::new(app.status_running).with_size(Size::XSmall)));
        let words = div().flex_1().min_w_0().text_color(app.text_muted).child(self.exchange.asked.trim().to_owned());
        h_flex().w_full().items_start().gap(px(8.)).text_size(app.font_ui).line_height(app.line_ui).child(words).child(mark)
    }

    fn answer(&self, app: &AppTheme, cx: &App) -> Option<Div> {
        let markdown = self.markdown.as_ref().filter(|_| !self.exchange.answer.trim().is_empty())?;
        let (first, others) = (app.font_body, app.font_ui);
        let style = TextViewStyle::default().heading_font_size(move |level, _| if level == 1 { first } else { others });
        let text = markdown_in(style, markdown, cx).on_link_click(|url, event, window, cx| links::follow(url, event, window, cx));
        Some(div().w_full().text_size(app.font_ui).line_height(app.line_body).text_color(app.text).child(text))
    }

    /// Why there is no more of it.
    fn end(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sign = |icon: IconName, ink: Hsla| div().h(app.line_ui).flex().items_center().flex_none().child(Icon::new(icon).size(px(14.)).text_color(ink));
        let line = h_flex().w_full().items_start().gap(px(8.)).text_size(app.font_ui).line_height(app.line_ui);
        if self.exchange.state == SideState::Stopped {
            return Some(line.text_color(app.text_muted).child(sign(IconName::Close, app.text_muted)).child(t(cx, "Stopped")).into_any_element());
        }
        let (said, detail) = words(&SideTrouble::in_exchange(&self.exchange)?, Asked::Answer, cx);
        let detail = detail.map(|detail| {
            let shown = detail.chars().take(DETAIL).collect::<String>();
            div().w_full().text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted).child(shown)
        });
        let ready = self.document.read_with(cx, |document, _| document.may_ask()).unwrap_or_default();
        let again = widgets::button("ask-again", t(cx, "Try again"), Look::Plain, ready, app).role(Role::Button).when(ready, |button| {
            button.on_click(cx.listener(|this, _, window, cx| {
                let question = this.exchange.asked.clone();
                let _ = this.document.update(cx, |document, cx| document.ask(question, window, cx));
            }))
        });
        let said = v_flex().flex_1().min_w_0().gap(px(4.)).child(div().text_color(app.text).child(said)).children(detail);
        let said = said.child(h_flex().pt(px(4.)).child(again));
        Some(line.child(sign(IconName::CircleX, app.danger)).child(said).into_any_element())
    }

    /// What can be done with an answer. The line is always laid out: the rows keep their distances, and Tab does not find what is hidden.
    fn acts(&self, window: &Window, app: &AppTheme, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if self.exchange.state == SideState::Running || self.exchange.answer.trim().is_empty() {
            return None;
        }
        let answer = self.exchange.answer.trim().to_owned();
        let thread = self.document.read_with(cx, |document, _| document.thread.clone()).ok()?;
        let copy = {
            let answer = answer.clone();
            CopyButton::new("copy-answer", t(cx, "Copy"), move |_| Some(answer.clone())).says_nothing()
        };
        let label = h_flex()
            .min_w_0()
            .gap(px(6.))
            .text_size(app.font_meta)
            .text_color(app.text_muted)
            .child(Icon::new(Lucide::TextCursorInput).size(px(14.)).flex_none())
            .child(div().min_w_0().truncate().child(t(cx, "Put into the message")));
        let put = Button::new("put-into-message").ghost().min_w_0().h(copy_button::SIDE).px(px(8.)).child(label);
        let put = put.on_click(move |_, window, cx| shell::put_into_message(thread.to_string(), answer.clone(), window, cx));
        let focused = self.buttons.contains_focused(window, cx);
        let line = h_flex().id("answer-buttons").track_focus(&self.buttons).w_full().min_w_0().gap(px(2.)).ml(px(-6.));
        Some(line.opacity(if focused { 1. } else { 0. }).group_hover(GROUP, |line| line.opacity(1.)).child(copy).child(put))
    }
}

/// An exchange and its buttons, for the pointer.
const GROUP: &str = "exchange";

impl Render for ExchangeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let is_heard = self.document.read_with(cx, |document, _| document.reaches()).unwrap_or_default();
        let acts = self.acts(window, &app, cx);
        // While the answer comes its buttons have their room already, so nothing moves when it has come.
        let room = match self.exchange.state {
            _ if acts.is_some() => px(0.),
            SideState::Running => copy_button::SIDE + GAP,
            _ => px(14.),
        };
        v_flex()
            .group(GROUP)
            .w_full()
            .gap(GAP)
            .pb(room)
            .child(self.question(is_heard, &app))
            .children(self.answer(&app, cx))
            .children(self.end(&app, cx))
            .children(acts)
    }
}
