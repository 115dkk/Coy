//! What a script of a page asks (`alert`, `confirm`, `prompt`). It stands over the page and inside its tab, under the name of the page's
//! address: the words are the page's own, and nobody is to take them for Coy's. The bar and the tab stay free, so a page that asks and
//! asks can always be left.

use coy_frame_channel::InputEvent as Wire;
use coy_i18n::Arg;
use coy_page_link::{Dialog, DialogKind, ToEngine};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{PageDocument, State, address};
use crate::fonts;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// A dialog that waits for the person.
pub(super) struct Asked {
    dialog: Dialog,
    /// Where a prompt is answered.
    field: Option<Entity<InputState>>,
    /// The button that says yes.
    yes: FocusHandle,
    _hears: Option<Subscription>,
}

impl Asked {
    pub fn id(&self) -> u64 {
        self.dialog.id
    }

    pub fn keys(&self, cx: &App) -> FocusHandle {
        self.field.as_ref().map_or_else(|| self.yes.clone(), |field| field.focus_handle(cx))
    }
}

impl PageDocument {
    pub(super) fn ask(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        let field = (dialog.kind == DialogKind::Prompt).then(|| {
            let field = cx.new(|cx| InputState::new(window, cx).default_value(dialog.value.clone().unwrap_or_default()));
            field.update(cx, |field, cx| field.select_all(window, cx));
            field
        });
        self.leave_open(window, cx);
        let id = dialog.id;
        let _hears = field.as_ref().map(|field| {
            cx.subscribe_in(field, window, move |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.answer(id, true, window, cx),
                // In a page of an agent the engine then leaves the answer to the person. It hears nothing of the text.
                InputEvent::Change => this.put(Wire::dialog_edit(id)),
                _ => {}
            })
        });
        self.asked.push(Asked { dialog, field, yes: cx.focus_handle().tab_index(0).tab_stop(true), _hears });
        // Whoever writes in the conversation goes on with that.
        if self.focus.is_focused(window) {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    /// The person goes away from the page, and what it has asked goes with it. Its script waits for an answer all the same, and that is no.
    pub(super) fn leaves(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_open(window, cx);
        if let Some(id) = self.picking.take() {
            self.say(ToEngine::Leave { id });
        }
        while let Some(id) = self.asked.first().map(Asked::id) {
            self.answer(id, false, window, cx);
        }
    }

    /// What stands over the page: the one that asked first. Where the page cannot be seen, as when nobody answers at the next address, a
    /// question of the one before has nothing to stand over. It waits until the person goes back to that page or it is gone.
    pub(super) fn asking(&self) -> Option<&Asked> {
        self.asked.first().filter(|_| matches!(self.state, State::There | State::Comes { .. }))
    }

    fn answer(&mut self, id: u64, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.asked.iter().find(|asked| asked.id() == id) else { return };
        let text = asked.field.as_ref().filter(|_| accept).map(|field| field.read(cx).value().to_string());
        if let Some(link) = &self.link {
            link.pipe.say(ToEngine::Answer { id, accept, text });
        }
        self.done_asking(id, window, cx);
    }

    /// It was answered, or nobody waits for the answer any more.
    pub(super) fn done_asking(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let had_keys = self.dialog_keys.contains_focused(window, cx);
        self.asked.retain(|asked| asked.id() != id);
        if had_keys {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    /// The one that is to be answered, over the page.
    pub(super) fn dialog(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Asked { dialog, field, yes, .. } = self.asking()?;
        let id = dialog.id;
        let who = address::host(&self.facts.url).unwrap_or_else(|| address::shown(&self.facts.url));
        let button = |name: &'static str, label: SharedString, look: Look, accept: bool| {
            let button = widgets::button((name, id as usize), label, look, true, app).min_w(px(72.));
            button.on_click(cx.listener(move |this, _, window, cx| this.answer(id, accept, window, cx)))
        };
        let no = (dialog.kind != DialogKind::Alert).then(|| button("no", t(cx, "Cancel"), Look::Plain, false));
        let plate = v_flex()
            .id(("dialog", id as usize))
            .track_focus(&self.dialog_keys)
            .role(Role::AlertDialog)
            .w_full()
            .max_w(px(420.))
            .max_h_full()
            .gap(px(10.))
            .p(px(16.))
            .rounded(app.radius_lg)
            .bg(app.popup_bg)
            .border_1()
            .border_color(app.border)
            .shadow_lg()
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .on_action(cx.listener(move |this, _: &Escape, window, cx| this.answer(id, false, window, cx)))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    this.answer(id, false, window, cx);
                }
            }))
            .child(div().flex_none().truncate().font_weight(fonts::LABEL).text_color(app.text).child(t_with(
                cx,
                "{{address}} says",
                &[("address", Arg::Str(&who))],
            )))
            .when(!dialog.message.trim().is_empty(), |plate| {
                plate.child(div().id("message").min_h_0().overflow_y_scroll().text_color(app.text_soft).child(dialog.message.clone()))
            })
            .children(field.as_ref().map(|field| {
                let input = widgets::typed_line(Input::new(field).appearance(false).bordered(false), 30., app);
                div().flex_none().w_full().h(widgets::grown(32., app)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(app.border).child(input)
            }))
            .child(h_flex().flex_none().justify_end().gap(px(8.)).children(no).child(button("yes", t(cx, "OK"), Look::Primary, true).track_focus(yes)));
        let over = v_flex().id("over-the-page").absolute().inset_0().items_center().px(px(16.)).py(px(24.)).bg(app.scrim).occlude();
        Some(over.child(plate).into_any_element())
    }
}
