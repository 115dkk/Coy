//! How a list of the page looks, and the keys in it. It is as high as the window has room and scrolls by itself, so that the button that deletes
//! stays in sight however many rows there are. Only those on the screen are made, so the list has the keys as one, and they go from row to row.

use std::ops::Range;

use coy_i18n::Arg;
use gpui_kit::accesskit::Toggled;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::listing::{Share, can_go};
use super::words::{deletion, facts, list_label, name, spoken, whole};
use super::{NOTHING, Open, StoragePanel, UNREAD, View};
use crate::extensions::{head, title};
use crate::fonts;
use crate::skills::back_button;
use crate::strings::{I18n, now_ms, size, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};
use crate::workbench::side::reachable;

/// What stands beside a list in the window: the two rails, and the edges of the page.
const BESIDE: Pixels = px(368.);

/// Whether a name and what is to be known of it have room in one line, in the size of letters that is set. Else it stands below the name.
fn is_roomy(window: &Window, app: &AppTheme) -> bool {
    window.viewport_size().width - BESIDE >= app.font_ui * 36.
}

/// The lines of a row, with the space around them.
fn row_height(roomy: bool, app: &AppTheme) -> Pixels {
    if roomy { app.line_ui + px(16.) } else { app.line_ui + app.line_meta + px(18.) }
}

/// The line over the rows.
fn head_height(app: &AppTheme) -> Pixels {
    app.line_ui + px(20.)
}

/// Above the first row and below the last.
const AROUND: Pixels = px(4.);

/// The box of a choice, in the look of the Kit's own.
fn tick(share: Share, app: &AppTheme) -> Div {
    let side = app.font_ui;
    let tick = div().size(side).flex_none().flex().items_center().justify_center().rounded(px(4.)).border_1();
    let sign = |icon: IconName| Icon::new(icon).size(side * 0.75).text_color(app.accent_fg);
    match share {
        Share::None => tick.border_color(app.text_muted),
        Share::Some => tick.border_color(app.accent_bg).bg(app.accent_bg).child(sign(IconName::Minus)),
        Share::All => tick.border_color(app.accent_bg).bg(app.accent_bg).child(sign(IconName::Check)),
    }
}

impl StoragePanel {
    pub(super) fn list(&self, open: &Open, app: &AppTheme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let listing = &open.listing;
        let run = self.known.at_work().map(|run| Self::at_work(run, app, cx));
        let view = v_flex().w_full().flex_1().min_h_0().gap(px(16.)).child(self.list_head(open, app, cx)).children(run);
        let error = open.error.clone().map(|detail| {
            let again = widgets::button("read-list", t(cx, "Retry"), Look::Plain, true, app).role(Role::Button);
            let again = again.on_click(cx.listener(|this, _, _, cx| this.renew(cx)));
            h_flex().w_full().flex_none().items_start().gap(px(12.)).child(widgets::error_notice(t(cx, UNREAD), Some(detail), app).flex_1()).child(again)
        });
        let failed = error.is_some();
        let view = view.children(error);
        if listing.items().is_empty() {
            let words = match (listing.ready, listing.measuring) {
                (false, _) if failed => return view.into_any_element(),
                (false, _) => "Loading…",
                (true, true) => "Measuring…",
                (true, false) => NOTHING,
            };
            let none = div().py(px(20.)).child(widgets::muted(t(cx, words), app)).into_any_element();
            return view.child(widgets::card(vec![none], app).flex_none()).into_any_element();
        }
        // No higher than its rows, with the space around them and the edges of the card. In a very low window the page scrolls as well, and some
        // rows stay to be seen.
        let (row, rest) = (row_height(is_roomy(window, app), app), head_height(app) + AROUND * 2. + px(2.));
        let rows = row * listing.items().len() as f32;
        let card = v_flex().w_full().flex_1().min_h(rows.min(row * 3.) + rest).max_h(rows + rest).overflow_hidden();
        let card = card.rounded(app.radius_lg).bg(app.bg_layer_1).border_1().border_color(app.border_muted);
        view.child(card.child(self.all(open, app, cx)).child(self.rows(open, app, window, cx))).into_any_element()
    }

    /// The way back, what the list has, and the button that deletes.
    fn list_head(&self, open: &Open, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let (count, bytes, beyond) = open.listing.sum();
        let ready = self.is_free() && open.listing.is_settled() && count > 0;
        let label = match count {
            _ if self.looking.is_some() => t(cx, "Checking…"),
            0 => t(cx, "Delete"),
            _ => deletion(count, bytes, &cx.global::<I18n>().0).into(),
        };
        let delete = widgets::button("delete-chosen", label, Look::Danger, ready, app).role(Role::Button).font_features(fonts::figures());
        let delete = delete.when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))));
        let beyond = (beyond > 0).then(|| widgets::muted(t_with(cx, "{{count}} more items", &[("count", Arg::Int(beyond as i64))]), app).flex_none());
        // The arrow, not the button around it, stands on the page's edge.
        let back = div().ml(px(-6.)).flex_none().child(back_button(cx.listener(|this, _, _, cx| this.back(cx)), app, cx));
        let name = head(t(cx, list_label(open.listing.of)), app).flex_1();
        h_flex().w_full().flex_none().min_h(px(28.)).gap(px(8.)).child(back).child(name).children(beyond).child(delete)
    }

    /// The line over the rows: the choice of all of them, how many there are and what they take.
    fn all(&self, open: &Open, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let (share, label) = (open.listing.share(), t(cx, "Select all"));
        let toggled = match share {
            Share::None => Toggled::False,
            Share::Some => Toggled::Mixed,
            Share::All => Toggled::True,
        };
        let all = reachable(h_flex().id("choose-all"), app).role(Role::CheckBox).aria_label(label.clone()).aria_toggled(toggled);
        let all = all
            .ml(px(-5.))
            .px(px(4.))
            .py(px(3.))
            .gap(px(12.))
            .rounded(app.radius_md)
            .cursor_pointer()
            .child(tick(share, app))
            .child(title(label, app))
            .on_click(cx.listener(move |this, _, _, cx| this.choose_all(share != Share::All, cx)));
        let ((count, bytes), reading) = (open.listing.total, !open.listing.is_settled());
        let count = fact(t_with(cx, "{{count}} items", &[("count", Arg::Int(count.into()))]));
        let measuring = (reading || open.listing.measuring).then(|| fact(t(cx, if reading { "Loading…" } else { "Measuring…" })));
        let total = widgets::facts_at_end(measuring.into_iter().chain([count, fact(size(bytes))]));
        let line = h_flex().w_full().flex_none().h(head_height(app)).px(px(17.)).gap(px(16.));
        let line = line.border_b_1().border_color(app.border_muted).child(div().flex_none().child(all));
        line.child(widgets::quiet(total, app).flex_1().min_w_0().justify_end()).into_any_element()
    }

    fn rows(&self, open: &Open, app: &AppTheme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (theme, label) = (app.clone(), t(cx, list_label(open.listing.of)));
        // The mark of the row is for whoever goes by the keys.
        let by_keys = self.rows_focus.is_focused(window) && window.last_input_was_keyboard();
        let roomy = is_roomy(window, app);
        let make = cx.processor(move |this: &mut Self, range: Range<usize>, _, cx| {
            this.drawn(range.end, cx);
            let View::List(open) = &this.view else { return Vec::new() };
            let now = now_ms();
            range.filter_map(|at| Self::row(open, at, by_keys, roomy, now, &theme, cx)).collect()
        });
        let rows = uniform_list("rows", open.listing.items().len(), make).track_scroll(&open.scroll).size_full().py(AROUND);
        div()
            .id("storage-rows")
            .role(Role::ListBox)
            .aria_label(label)
            .track_focus(&self.rows_focus)
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .child(rows)
            .vertical_scrollbar(&open.scroll)
            .into_any_element()
    }

    fn row(open: &Open, at: usize, by_keys: bool, roomy: bool, now: i64, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let item = open.listing.items().get(at)?;
        let (strings, of) = (cx.global::<I18n>().0, open.listing.of);
        let (chosen, free, marked) = (open.listing.is_chosen(item), can_go(item), by_keys && open.listing.at == at);
        let says = SharedString::from(whole(item, &strings));
        let name = div().w_full().truncate().text_color(if free { app.text } else { app.text_muted }).child(name(item, &strings));
        let about = facts(item, of, now, &strings).into_iter().map(fact);
        let words = match roomy {
            true => {
                let about = widgets::quiet(widgets::facts_at_end(about), app).flex_none().max_w(relative(0.5));
                h_flex().gap(px(16.)).child(div().flex_1().min_w_0().child(name)).child(about)
            }
            false => v_flex().gap(px(2.)).child(name).child(widgets::quiet(widgets::facts(about), app)),
        };
        let bytes = div().w(app.font_ui * 5.).flex_none().text_right().whitespace_nowrap().font_features(fonts::figures()).child(size(item.bytes));
        let line = h_flex()
            .id(SharedString::from(format!("item-{}", item.subject)))
            .role(Role::ListBoxOption)
            .aria_label(spoken(item, of, now, &strings))
            .aria_selected(chosen)
            .aria_position_in_set(at + 1)
            .w_full()
            .h(row_height(roomy, app))
            .px(px(16.))
            .gap(px(12.))
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .border_1()
            .border_color(if marked { app.border_strong } else { transparent_black() })
            .when(marked, |line| line.bg(app.hover).aria_active_descendant())
            .child(tick(if chosen { Share::All } else { Share::None }, app).when(!free, |tick| tick.opacity(0.4)))
            .child(words.flex_1().min_w_0())
            .child(bytes.text_color(if free { app.text } else { app.text_muted }))
            .tooltip(move |window, cx| Tooltip::new(says.clone()).build(window, cx));
        // One that cannot go takes the keys too: the arrows go on from there.
        let line = line.on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.press(at, event.modifiers().shift, window, cx)));
        Some(line.when(free, |line| line.cursor_pointer().hover(|style| style.bg(app.hover))).into_any_element())
    }

    /// The rows up to `end` are on the screen. The next ones are asked for once this is drawn.
    fn drawn(&mut self, end: usize, cx: &mut Context<Self>) {
        let View::List(open) = &mut self.view else { return };
        open.drawn_to = end;
        if open.reading.is_none() && open.error.is_none() && open.listing.wants(end).is_some() {
            let this = cx.weak_entity();
            cx.defer(move |cx| drop(this.update(cx, |panel, cx| panel.read_on(cx))));
        }
    }

    // ── the choice ──

    fn choose_all(&mut self, on: bool, cx: &mut Context<Self>) {
        if let View::List(open) = &mut self.view {
            open.listing.choose_all(on);
        }
        self.read_on(cx);
        cx.notify();
    }

    /// A click on a row. With Shift it chooses all from the row before on.
    fn press(&mut self, at: usize, to_here: bool, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.rows_focus, cx);
        let View::List(open) = &mut self.view else { return };
        let from = std::mem::replace(&mut open.listing.at, at);
        if to_here {
            open.listing.choose(from.min(at)..=from.max(at), true)
        } else {
            open.listing.toggle(at)
        }
        cx.notify();
    }

    /// A key while a list is open.
    pub(super) fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, modifiers) = (event.keystroke.key.as_str(), event.keystroke.modifiers);
        if key == "a" && modifiers.secondary(cx) && !modifiers.shift && !modifiers.alt {
            cx.stop_propagation();
            return self.choose_all(true, cx);
        }
        let app = AppTheme::global(cx);
        let View::List(open) = &mut self.view else { return };
        // The list has just come: the keys go into it.
        let (in_rows, comes) = (self.rows_focus.is_focused(window), self.focus.is_focused(window));
        if modifiers.modified() || !(in_rows || comes) {
            return;
        }
        let page = (open.scroll.0.borrow().base_handle.bounds().size.height / row_height(is_roomy(window, app), app)).max(1.) as usize;
        match open.listing.step(key, page) {
            Some(at) => {
                // The first key only shows where they are.
                open.listing.at = if comes && key == "down" { open.listing.at } else { at };
                open.scroll.scroll_to_item(open.listing.at, ScrollStrategy::Nearest);
                window.focus(&self.rows_focus, cx);
            }
            None if in_rows && (key == "space" || key == "enter") => open.listing.toggle(open.listing.at),
            None => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}
