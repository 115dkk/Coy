//! The models of a period, one below the other: who has provided them, what they have used and what that cost.

use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::figures::{Column, Used};
use super::{UsedPanel, model_name, provider_name, words};
use crate::fonts;
use crate::strings::{I18n, t};
use crate::theme::AppTheme;

/// The columns with numbers, and how wide each is in a wide window and in a narrow one, where the names need the room.
const NUMBERS: [(Column, f32, f32); 5] =
    [(Column::Requests, 84., 56.), (Column::Input, 72., 64.), (Column::Output, 68., 56.), (Column::Cache, 60., 44.), (Column::Cost, 96., 88.)];

pub(super) fn heading(column: Column) -> &'static str {
    match column {
        Column::Model => "Model",
        Column::Provider => "Provider",
        Column::Requests => "Calls",
        Column::Input => "Input",
        Column::Output => "Output",
        Column::Cache => "Cache",
        Column::Cost => "Cost",
    }
}

impl UsedPanel {
    /// The name of a column, which sorts by it.
    fn heading(&self, column: Column, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let sorts = self.order.by == column;
        let names = matches!(column, Column::Model | Column::Provider);
        // Names go from A downwards, numbers from the largest.
        let arrow = if names == self.order.turned { IconName::ArrowDown } else { IconName::ArrowUp };
        let ring = app.border_strong;
        h_flex()
            .id(heading(column))
            .h(px(24.))
            .gap(px(2.))
            .min_w_0()
            .rounded(app.radius_sm)
            .border_1()
            .border_color(transparent_black())
            .tab_index(0)
            .focus_visible(move |style| style.border_color(ring))
            .cursor_pointer()
            .hover(|style| style.text_color(app.text))
            .when(sorts, |heading| heading.text_color(app.text))
            .when(sorts, |heading| heading.child(Icon::new(arrow).size(px(12.)).flex_none()))
            .child(div().min_w_0().truncate().child(t(cx, heading(column))))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.order = this.order.press(column);
                cx.notify();
            }))
    }

    pub(super) fn table(&self, used: &Used, wide: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let lines = self.order.sort(used.lines.clone(), |line| (model_name(&line.model, cx).to_string(), provider_name(&line.provider, cx).to_string()));
        let row = || h_flex().w_full().gap(px(8.)).font_features(fonts::figures());
        let number = |(_, room, tight): (Column, f32, f32)| div().w(px(if wide { room } else { tight })).flex_none().flex().justify_end();
        let names = h_flex().flex_1().min_w_0().gap(px(12.)).child(self.heading(Column::Model, app, cx)).child(self.heading(Column::Provider, app, cx));
        let numbers = NUMBERS.map(|column| number(column).child(self.heading(column.0, app, cx)));
        let head = row().py(px(8.)).text_size(app.font_meta).text_color(app.text_muted).child(names).children(numbers);
        let rows = lines.iter().map(|line| {
            let name = div().w_full().truncate().text_color(app.text).font_weight(fonts::LABEL).child(model_name(&line.model, cx));
            let provider = div().w_full().truncate().text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted);
            let names = v_flex().flex_1().min_w_0().gap(px(2.)).child(name).child(provider.child(provider_name(&line.provider, cx)));
            let names = h_flex().flex_1().min_w_0().items_start().gap(px(8.)).child(div().pt(px(5.)).child(self.swatch(&line.model, app))).child(names);
            let numbers = NUMBERS.map(|column| {
                let words = match column.0 {
                    Column::Requests => coy_presentation::limits::grouped(line.used.requests),
                    Column::Input => words::input(&line.used),
                    Column::Output => words::tokens(line.used.output),
                    Column::Cache => words::percent(line.used.cached()),
                    _ => words::cost(line, &cx.global::<I18n>().0),
                };
                number(column).child(div().min_w_0().text_right().child(words))
            });
            row()
                .py(px(10.))
                .border_t_1()
                .border_color(app.border_muted)
                .text_size(app.font_ui)
                .line_height(app.line_ui)
                .text_color(app.text_soft)
                .child(names)
                .children(numbers)
        });
        v_flex().w_full().child(head).children(rows).into_any_element()
    }
}
