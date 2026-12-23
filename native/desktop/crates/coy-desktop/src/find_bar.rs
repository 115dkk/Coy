//! The bar to find with in a conversation (ConversationFindBar.tsx), at its top right: the field, how many places there are and which of
//! them is shown, and the ways to the next and the one before. It only asks and tells; `transcript/find.rs` looks through the rows.

use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::search_field::{FieldEvent, SearchField, plate};
use crate::strings::t;
use crate::theme::AppTheme;
use crate::workbench::side::band_button;

pub enum BarEvent {
    Typed,
    /// To the next place, or to the one before.
    Step(isize),
    Close,
}

/// Which place is shown, counted from 1, and how many there are; `None` while nothing is looked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub current: Option<usize>,
    pub total: usize,
}

pub struct FindBar {
    field: Entity<SearchField>,
    count: Option<Count>,
    /// The conversation goes further back than what is looked through.
    earlier: bool,
    /// What had the keys before the bar took them.
    back: Option<WeakFocusHandle>,
    _typing: Subscription,
}

impl EventEmitter<BarEvent> for FindBar {}

impl FindBar {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> FindBar {
        let placeholder = t(cx, "Find in conversation");
        let field = cx.new(|cx| SearchField::new(placeholder, window, cx));
        let _typing = cx.subscribe(&field, |_, _, event: &FieldEvent, cx| match event {
            FieldEvent::Typed => cx.emit(BarEvent::Typed),
            FieldEvent::Enter { shift, .. } => cx.emit(BarEvent::Step(if *shift { -1 } else { 1 })),
            FieldEvent::Move(by) => cx.emit(BarEvent::Step(by.signum())),
            FieldEvent::Escape => cx.emit(BarEvent::Close),
        });
        FindBar { field, count: None, earlier: false, back: None, _typing }
    }

    pub fn typed(&self, cx: &App) -> SharedString {
        self.field.read(cx).text().clone()
    }

    /// Gives it the keys. What was looked for last is selected.
    pub fn take_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.field.clone();
        if !field.read(cx).has_keys(window, cx) {
            self.back = window.focused(cx).map(|focus| focus.downgrade());
        }
        field.update(cx, |field, cx| field.take_keys(window, cx));
    }

    /// Gives the keys back to where they came from.
    pub fn give_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.back.take().and_then(|focus| focus.upgrade()) {
            window.focus(&focus, cx);
        }
    }

    pub fn tell(&mut self, count: Option<Count>, cx: &mut Context<Self>) {
        if self.count != count {
            self.count = count;
            cx.notify();
        }
    }

    pub fn tell_earlier(&mut self, earlier: bool, cx: &mut Context<Self>) {
        if self.earlier != earlier {
            self.earlier = earlier;
            cx.notify();
        }
    }
}

/// `3/12`, or how many there are while none of them is shown yet.
fn words(count: Count) -> String {
    count.current.map_or_else(|| count.total.to_string(), |current| format!("{current}/{}", count.total))
}

impl Render for FindBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let none = self.count.is_some_and(|count| count.total == 0);
        let count = self.count.map(|count| if none { t(cx, "No matching messages") } else { words(count).into() });
        let some = self.count.is_some_and(|count| count.total > 0);
        let way = |id, icon, label: SharedString, by: isize, cx: &mut Context<Self>| {
            let button = band_button(id, icon, label, &app);
            button.when(!some, |button| button.opacity(0.35)).on_click(cx.listener(move |_, _, _, cx| cx.emit(BarEvent::Step(by))))
        };
        let (previous, next) = (t(cx, "Previous match (Shift+Enter)"), t(cx, "Next match (Enter)"));
        let bar = h_flex()
            .h(px(40.))
            .pl(px(5.))
            .pr(px(5.))
            .gap(px(2.))
            .child(
                div()
                    .w(px(200.))
                    .min_w(px(96.))
                    .flex_shrink(1.)
                    .child(plate(&self.field, None, [], &app).h(px(28.)).when(none, |plate| plate.border_color(app.danger))),
            )
            .child(
                div()
                    .id("find-count")
                    .role(Role::Status)
                    .min_w(px(64.))
                    .flex_none()
                    .px(px(6.))
                    .text_center()
                    .text_size(app.font_meta)
                    .text_color(if none { app.danger } else { app.text_muted })
                    .children(count),
            )
            .child(way("find-previous", IconName::ChevronUp, previous, -1, cx))
            .child(way("find-next", IconName::ChevronDown, next, 1, cx))
            .child(band_button("find-close", Icon::new(IconName::Close), t(cx, "Close"), &app).on_click(cx.listener(|_, _, _, cx| cx.emit(BarEvent::Close))));
        v_flex()
            .occlude()
            .max_w_full()
            .rounded(app.radius_lg)
            .border_1()
            .border_color(app.border)
            .bg(app.popup_bg)
            .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.24), offset: point(px(0.), px(8.)), blur_radius: px(20.), spread_radius: px(0.), inset: false }])
            .child(bar)
            .children(self.earlier.then(|| {
                let line = div().px(px(10.)).py(px(6.)).border_t_1().border_color(app.border_muted);
                line.text_size(app.font_meta)
                    .line_height(app.line_meta)
                    .text_color(app.text_muted)
                    .child(t(cx, "Only the latest part of the conversation is searched."))
            }))
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn the_bar_says_which_place_is_shown_once_one_is() {
        assert_eq!(words(Count { current: None, total: 12 }), "12");
        assert_eq!(words(Count { current: Some(3), total: 12 }), "3/12");
    }
}
