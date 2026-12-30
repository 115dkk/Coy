//! Over a message that an agent of another session sent: that session's name, which opens it.

use super::*;

impl RowView {
    pub(super) fn other_session(&self, session: String, title: Option<String>, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let what = t(cx, "Another session");
        let (name, what) = match title {
            Some(title) => (SharedString::from(title), Some(what)),
            None => (what, None),
        };
        let words = h_flex()
            .min_w_0()
            .gap(px(6.))
            .text_size(app.font_meta)
            .text_color(app.text_soft)
            .child(Icon::new(gpui_kit::assets::IconName::MessageSquare).size(px(13.)).flex_none().text_color(app.icon_muted))
            .child(div().min_w_0().truncate().child(name));
        let opens = t(cx, "Open session");
        let name = Button::new("from-session")
            .ghost()
            .h(px(24.))
            .px(px(6.))
            .min_w_0()
            .tooltip(opens.clone())
            .accessibility_label(opens)
            .child(words)
            .on_click(cx.listener(move |this, _, _, cx| this.emit(TranscriptEvent::OpenSession(session.clone()), cx)));
        let what = what.map(|what| div().flex_none().pr(px(6.)).text_size(app.font_meta).text_color(app.text_muted).child(what));
        h_flex().w_full().justify_end().pb(px(2.)).child(name).children(what)
    }
}
