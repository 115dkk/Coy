//! How the side chat looks: who answers at the top, the exchanges, and the field below them with what the next question sends. It is smaller and
//! flatter than the conversation, whose field has a shadow and a round button.

use coy_i18n::Arg;
use coy_presentation::reading::short_tokens;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::super::side::{self, band_button, reachable};
use super::menu::name_of;
use super::words::{Asked, NO_MODEL, words};
use super::{SideChatDocument, Trouble};
use crate::fonts;
use crate::shell;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, Weight};

/// The room at both sides, and how wide a text gets.
const SIDES: Pixels = px(16.);
const WIDEST: Pixels = px(760.);
/// Between two exchanges.
const APART: Pixels = px(14.);

/// In the middle of the pane, and no wider than a text is read.
fn column(content: impl IntoElement) -> Div {
    div().w_full().flex().justify_center().px(SIDES).child(div().w_full().min_w_0().max_w(WIDEST).child(content))
}

impl SideChatDocument {
    /// Who answers, and the button that takes all of it away.
    fn head(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let clear = (!self.drawn.is_empty() && self.reaches()).then(|| {
            let button = band_button("clear-side-chat", Lucide::Eraser, t(cx, "Clear"), app);
            button.on_click(cx.listener(|this, _, window, cx| this.clear(window, cx)))
        });
        let model = h_flex().flex_1().min_w_0().child(self.model_menu(app, cx));
        let line = h_flex().w_full().min_h(px(36.)).gap(px(4.)).child(model).children(clear);
        // The button's own room makes its words begin where the text does.
        column(line.ml(px(-8.)).mr(px(-6.))).flex_none()
    }

    /// Which conversation it is about, while another one is shown. A press goes there.
    fn about(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        if !self.is_of_another(cx) {
            return None;
        }
        let words = t_with(cx, "About “{{name}}”", &[("name", Arg::Str(&shell::conversation_title(&self.thread, cx)))]);
        let thread = self.thread.to_string();
        let line = reachable(h_flex().id("side-chat-session"), app).role(Role::Link).aria_label(words.clone());
        let line = line
            .w_full()
            .min_h(px(28.))
            .px(px(8.))
            .gap(px(8.))
            .rounded(app.radius_md)
            .bg(app.hover)
            .cursor_pointer()
            .hover(|style| style.bg(app.pressed))
            .text_size(app.font_meta)
            .text_color(app.text_soft)
            .child(Icon::new(Lucide::MessageSquare).size(px(14.)).flex_none().text_color(app.icon_muted))
            .child(div().min_w_0().truncate().child(words))
            .on_click(move |_, window, cx| shell::open_session(thread.clone(), window, cx));
        Some(column(line).flex_none().pb(px(6.)))
    }

    /// What stands there before the first question, or when there is nothing to show.
    fn instead(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let place = v_flex().size_full().items_center().justify_center().px(SIDES).pb(px(24.)).gap(px(6.));
        if let Some(trouble) = self.unread.as_ref() {
            let (said, detail) = words(trouble, Asked::Reading, cx);
            let again = widgets::button("read-again", t(cx, "Try again"), Look::Plain, true, app).role(Role::Button);
            let again = again.on_click(cx.listener(|this, _, _, cx| this.read(cx)));
            let detail = detail.map(|detail| widgets::muted(detail, app).max_w(px(320.)).text_center());
            let said = div().max_w(px(320.)).text_center().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_soft).child(said);
            return place.child(said).children(detail).child(div().pt(px(8.)).child(again)).into_any_element();
        }
        // Until the core has said that there is nothing, nothing is said.
        let Some(answers) = self.talk.answers.as_ref().filter(|_| self.talk.is_read) else { return place.into_any_element() };
        let who = t_with(cx, "{{model}} answers from the record of this conversation.", &[("model", Arg::Str(&name_of(answers, cx)))]);
        let title = div().text_center().text_size(app.font_body).line_height(app.line_body).font_weight(fonts::LABEL).text_color(app.text);
        let who = div().max_w(px(320.)).text_center().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_muted).child(who);
        let sign = super::icon().size(px(22.)).text_color(app.icon_muted).mb(px(4.));
        place.child(sign).child(title.child(t(cx, "Questions about the work"))).child(who).into_any_element()
    }

    fn exchanges(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        if self.rows.is_empty() {
            return self.instead(app, cx);
        }
        let rows = self.rows.clone();
        let last = rows.len() - 1;
        let id = SharedString::from(format!("side-chat-{}", self.thread));
        let list = MessageScroller::new(id, self.scroller.clone(), move |index, _, _| {
            column(rows[index].clone()).when(index < last, |row| row.pb(APART)).into_any_element()
        });
        let list = list
            .with_row_style(StyleRefinement::default().px(px(0.)).pb(px(0.)))
            .with_list_style(StyleRefinement::default().pt(px(10.)).pb(px(16.)))
            .with_jump_button_label(t(cx, "Jump to latest"))
            .with_bottom_fade(app.sheet)
            .size_full();
        // Another size of the text gives the rows other heights, which the list cannot know. Of another width it knows by itself.
        let (laid_out, scroller, size) = (self.laid_out.clone(), self.scroller.clone(), app.font_ui);
        let measure = move |_: Bounds<Pixels>, _: &mut Window, cx: &mut App| {
            if laid_out.replace(Some(size)).is_some_and(|before| before != size) {
                scroller.update(cx, |scroller, cx| scroller.remeasure(cx));
            }
        };
        div().relative().size_full().child(canvas(measure, |_, _, _, _| {}).absolute().size_full()).child(list).into_any_element()
    }

    /// What has gone wrong, or keeps anybody from answering.
    fn told(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        if let Some(Trouble { asked, trouble }) = &self.trouble {
            let (said, detail) = words(trouble, *asked, cx);
            let close = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
                this.trouble = None;
                cx.notify();
            });
            return Some(side::trouble(said, detail, None, close, app, cx));
        }
        if self.has_nobody() {
            let settings = widgets::button("to-providers", t(cx, "Open provider settings"), Look::Plain, true, app).role(Role::Button);
            let settings = h_flex().child(settings.on_click(|_, window, cx| shell::show_providers(window, cx))).into_any_element();
            return Some(div().w_full().child(widgets::notice("no-model", Weight::Warning, t(cx, NO_MODEL), [settings], app)));
        }
        // What was read before is still shown.
        let trouble = self.unread.as_ref().filter(|_| !self.rows.is_empty())?;
        let (said, detail) = words(trouble, Asked::Reading, cx);
        let again = widgets::button("read-again", t(cx, "Try again"), Look::Plain, true, app).role(Role::Button);
        let again = h_flex().py(px(4.)).child(again.on_click(cx.listener(|this, _, _, cx| this.read(cx)))).into_any_element();
        let close = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.read(cx));
        Some(side::trouble(said, detail, Some(again), close, app, cx))
    }

    /// The button at the end of the field: it sends, and while an answer comes it stops that.
    fn button(&self, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        if self.talk.is_answering() && self.reaches() {
            let label = t(cx, "Stop");
            let stop = div().id("stop-answer").role(Role::Button).aria_label(label.clone()).size(px(28.)).flex_none();
            let stop = stop.flex().items_center().justify_center().rounded(app.radius_md).cursor_pointer().hover(|style| style.bg(app.hover));
            let stop = reachable(stop.child(div().size(px(10.)).rounded(px(2.)).bg(app.text)), app);
            let stop = stop.tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx));
            return stop.on_click(cx.listener(|this, _, _, cx| this.stop(cx)));
        }
        let ready = self.may_ask() && !self.field.read(cx).value().trim().is_empty();
        let send = band_button("send-question", IconName::ArrowUp, t(cx, "Send"), app);
        if !ready {
            return send.opacity(0.5);
        }
        send.text_color(app.text).on_click(cx.listener(|this, _, window, cx| this.send_typed(window, cx)))
    }

    fn foot(&self, window: &Window, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let field = Textarea::new(&self.field).appearance(false).bordered(false).text_size(app.font_ui).line_height(app.line_ui);
        let focused = self.field.focus_handle(cx).is_focused(window);
        let state = self.field.clone();
        let plate = h_flex()
            .id("side-question")
            .w_full()
            .items_end()
            .gap(px(4.))
            .px(px(4.))
            .py(px(4.))
            .rounded(app.radius_lg)
            .bg(app.bg_base)
            .border_1()
            .border_color(if focused { app.border_strong } else { app.border })
            .cursor_text()
            .on_click(move |_, window, cx| state.update(cx, |state, cx| state.focus(window, cx)))
            .child(div().flex_1().min_w_0().child(field))
            // In the middle of the one line that the field has at first, and beside the last one of more.
            .child(self.button(app, cx).mb(px(4.)));
        let next = self.talk.next().map(|(tokens, cached)| {
            let key = if cached { "Next question: about {{tokens}} tokens, most of it cached" } else { "Next question: about {{tokens}} tokens" };
            t_with(cx, key, &[("tokens", Arg::Str(&short_tokens(tokens)))])
        });
        // Whoever has just written a question sees there why it cannot go.
        let next = if self.reaches() { next } else { Some(t(cx, "Not connected")) };
        // The line has its room also while it says nothing, so the field stays where it is.
        let next = widgets::quiet(div(), app).w_full().min_h(app.line_meta).px(px(15.)).children(next);
        let parts = v_flex().w_full().gap(px(6.)).children(self.told(app, cx)).child(plate).child(next);
        column(parts).flex_none().pt(px(4.)).pb(px(8.))
    }
}

impl Render for SideChatDocument {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let escape = cx.listener(|this, event: &KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() && this.talk.is_answering() {
                cx.stop_propagation();
                this.stop(cx);
            }
        });
        v_flex()
            .size_full()
            .bg(app.sheet)
            .on_key_down(escape)
            .child(self.head(&app, cx))
            .children(self.about(&app, cx))
            .child(div().flex_1().min_h_0().w_full().child(self.exchanges(&app, cx)))
            .child(self.foot(window, &app, cx))
    }
}
