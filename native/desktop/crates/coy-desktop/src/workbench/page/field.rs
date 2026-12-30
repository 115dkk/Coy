//! The field that has the address. While nobody types in it, whose page it is stands out from the rest of the address: a long one may have any name
//! further on. The Kit writes a field in one colour, so the address is written once more over the field, whose own letters are not seen
//! meanwhile. Whoever reads the window aloud or tabs through it finds the field as it is.

use coy_page_link::{Side, side};
use gpui_kit::component::input::{Escape, Input};
use gpui_kit::component::{Icon, IconName, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use url::Url;

use super::leads::web_is_open;
use super::{Line, PageDocument, address, says};
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets;

/// How far from its edge the Kit's field writes.
const INSET: f32 = 10.;

/// Whether everybody on the way can read and change what the page and its server say to each other. On this computer nobody is on the way.
fn is_open_to_all(url: &Url) -> bool {
    url.scheme() == "http" && side(url) == Side::Web
}

impl PageDocument {
    pub(super) fn address_field(&self, app: &AppTheme, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let types = self.field.focus_handle(cx).is_focused(window);
        let written = self.field.read(cx).value();
        let whose = self.url.as_ref().filter(|_| web_is_open() && !types).and_then(|url| address::whose(url.as_str(), &written));
        let over = whose.map(|whose| {
            let stands_out = HighlightStyle { color: Some(app.text), ..HighlightStyle::default() };
            let words = StyledText::new(written).with_highlights([(whose, stands_out)]);
            let line = h_flex().absolute().inset_0().px(px(INSET)).overflow_hidden().whitespace_nowrap();
            line.text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_muted).child(words)
        });
        let input = Input::new(&self.field).aria_label(t(cx, "Address")).appearance(false).bordered(false);
        let input = widgets::typed_line(input, 26., app);
        let input = input.when(over.is_some(), |input| input.text_color(transparent_black()));
        // Before what is being typed it would be said of that.
        let insecure = self.url.as_ref().is_some_and(|url| !types && is_open_to_all(url)).then(|| {
            // In a narrow bar the words give way, and their sign does not.
            h_flex()
                .id("not-secure")
                .flex_shrink(1000.)
                .min_w(px(22.))
                .overflow_hidden()
                .gap(px(4.))
                .pl(px(8.))
                .text_size(app.font_meta)
                .text_color(app.warning)
                .child(Icon::new(IconName::TriangleAlert).size(px(14.)).flex_none())
                .child(div().min_w_0().truncate().child(t(cx, "Not secure")))
                .tooltip(says(t(cx, "The connection to this page is not encrypted.")))
        });
        h_flex()
            .id("address")
            .flex_1()
            .min_w(px(48.))
            .h(widgets::grown(28., app))
            .mx(px(4.))
            .rounded(app.radius_md)
            .bg(app.bg_base)
            .border_1()
            .border_color(app.border_muted)
            // The first click takes the whole address, and the next one a place in it.
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                if event.button == MouseButton::Left && !this.field.focus_handle(cx).is_focused(window) {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.type_address(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                // From a new tab there is nowhere to go back to.
                if this.url.is_some() {
                    this.line = this.line.take().filter(|line| !matches!(line, Line::NoAddress | Line::Elsewhere(_)));
                    this.focus_handle(cx).focus(window, cx);
                    cx.notify();
                }
            }))
            .children(insecure)
            .child(div().relative().flex_1().flex_basis(px(120.)).min_w_0().h_full().child(input).children(over))
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn only_a_page_of_the_web_can_be_read_on_the_way() {
        for (address, expected) in
            [("http://example.com/", true), ("https://example.com/", false), ("http://localhost:3000/", false), ("http://192.168.0.1/", false)]
        {
            assert_eq!(is_open_to_all(&Url::parse(address).unwrap()), expected, "{address}");
        }
    }
}
