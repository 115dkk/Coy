//! The card of a call that sent files to a phone: the phone's name, and for each file how large it is, how it stands and what can be done
//! about it. The call is over at once, and the files go on for as long as it takes, a day when the phone is off. The card follows them
//! whenever the conversation is open, and says of one that the core has forgotten only that.

use coy_presentation::{SentFile, Standing, WaitsFor};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::Size;

use super::find::Part;
use super::*;
use crate::sent_words;
use crate::workbench::side::{reachable, small_button};

/// The mark of how a file stands. `reached`: the core answers, else nobody knows whether anything moves.
fn mark(standing: Standing, reached: bool, app: &AppTheme) -> AnyElement {
    let icon = |icon: Icon, ink: Hsla| icon.size(px(12.)).text_color(ink).into_any_element();
    let mark = match standing {
        _ if sent_words::trouble(standing) == Some(ToolState::Warned) => icon(Icon::new(IconName::TriangleAlert), app.warning),
        Standing::Moving if reached => WorkingMark::new(app.status_running).with_size(Size::XSmall).into_any_element(),
        Standing::There => icon(Icon::new(IconName::Check), app.text_muted),
        Standing::Paused => icon(Icon::new(Lucide::Pause), app.icon_muted),
        _ if sent_words::trouble(standing).is_some() => icon(Icon::new(IconName::CircleX), app.danger),
        Standing::NotSent(_) | Standing::Declined | Standing::Cancelled => icon(Icon::new(IconName::Close), app.text_muted),
        // Nobody knows how it went.
        Standing::Unsaid | Standing::Forgotten => icon(Icon::new(IconName::File), app.icon_muted),
        _ => div().size(px(7.)).rounded_full().border_1().border_color(app.icon_muted).into_any_element(),
    };
    div().size(px(14.)).flex_none().flex().items_center().justify_center().child(mark).into_any_element()
}

/// How much of a file is on the phone: in the colour of work while it moves.
fn bar(file: &SentFile, moves: bool, app: &AppTheme) -> Div {
    let ink = if moves { app.status_running } else { app.icon_muted };
    let done = div().h_full().w(relative(file.share())).rounded_full().bg(ink);
    div().w_full().h(px(3.)).mt(px(4.)).mb(px(2.)).rounded_full().overflow_hidden().bg(app.border_muted).child(done)
}

impl RowView {
    pub(super) fn sent_card(&mut self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let row = self.row.clone();
        let Some(card) = row.sent() else { return div().into_any_element() };
        self.file_keys.resize_with(card.files.len(), || cx.focus_handle().tab_index(0).tab_stop(true));
        let now = now_ms();
        let stands: Vec<_> = card.files.iter().map(|file| card.standing(file, now)).collect();
        // A phone that is there takes a file by itself. When it has not after a while, the card says why: no news comes for that.
        if stands.contains(&Standing::Waits(WaitsFor::Moment)) {
            self.tick(cx);
        }
        let reached = self.transcript.read_with(cx, |transcript, _| transcript.reached).unwrap_or_default();
        let overall = sent_words::overall(&stands).filter(|state| reached || *state != ToolState::Running);
        let header = h_flex()
            .w_full()
            .min_h(px(34.))
            .gap(px(6.))
            .px(px(10.))
            .bg(app.card_header)
            .text_size(app.font_code)
            .line_height(app.line_ui)
            .child(Icon::new(Lucide::Smartphone).size(px(14.)).text_color(app.icon_muted).flex_none())
            .child(div().flex_none().text_color(app.text_muted).child(t(cx, "Send to phone")))
            .child(div().min_w_0().flex_1().truncate().font_weight(fonts::LABEL).text_color(app.text).children(card.name().map(str::to_owned)))
            .children(overall.and_then(|state| state_mark(state, app)).map(|mark| div().flex_none().child(mark)));
        let files: Vec<_> =
            card.files.iter().zip(stands).enumerate().map(|(at, (file, standing))| self.sent_file(at, file, standing, reached, app, cx)).collect();
        let shut = card.shut().map(|door| {
            let words = div().min_w_0().flex_1().text_color(app.text).child(t(cx, sent_words::shut(door)));
            let settings = crate::widgets::button("phone-settings", t(cx, "Open settings"), Look::Plain, true, app)
                .on_click(cx.listener(|this, _, _, cx| this.emit(TranscriptEvent::ShowPhones, cx)));
            h_flex()
                .w_full()
                .gap(px(8.))
                .px(px(10.))
                .py(px(8.))
                .border_t_1()
                .border_color(app.border_muted)
                .text_size(app.font_ui)
                .line_height(app.line_ui)
                .child(Icon::new(IconName::TriangleAlert).size(px(14.)).flex_none().text_color(app.warning))
                .child(words)
                .child(settings)
        });
        v_flex()
            .w_full()
            .overflow_hidden()
            .rounded(app.radius_lg)
            .border_1()
            .border_color(app.border_muted)
            .child(header)
            .child(v_flex().w_full().px(px(10.)).py(px(4.)).border_t_1().border_color(app.border_muted).children(files))
            .children(shut)
            .into_any_element()
    }

    fn sent_file(&self, at: usize, file: &SentFile, standing: Standing, reached: bool, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let strings = cx.global::<I18n>().0;
        let name = div().min_w_0().truncate().text_size(app.font_code).line_height(app.line_ui).text_color(app.text_soft);
        let name = name.child(self.marks.text(Part::File(at), file.name.clone(), app));
        let line = sent_words::line(&strings, file, standing);
        // The room is there before the core has said anything, so that nothing moves when it does.
        let line = widgets::facts_in_lines(line.into_iter().map(fact)).min_h(app.line_meta).text_size(app.font_meta).line_height(app.line_meta);
        let bar = sent_words::has_bar(file, standing).then(|| bar(file, standing == Standing::Moving && reached, app));
        let failed = matches!(standing, Standing::Failed(_));
        let acts = [
            (FileAct::Pause, "pause-file", Icon::new(Lucide::Pause), "Pause"),
            (FileAct::Resume, "resume-file", Icon::new(if failed { Lucide::RefreshCw } else { Lucide::Play }), if failed { "Try again" } else { "Resume" }),
            (FileAct::Cancel, "cancel-file", Icon::new(IconName::Close), "Cancel"),
        ];
        let buttons = acts.into_iter().filter(|(act, ..)| file.may(*act)).filter_map(|(act, id, icon, label)| {
            let transfer = file.transfer()?.to_owned();
            let button = small_button((id, at), icon, t(cx, label), reached, app);
            Some(if reached {
                reachable(button, app)
                    // Pausing takes the button away and puts the one to go on in its place, for the next press of the same key.
                    .when(act != FileAct::Cancel, |button| button.track_focus(&self.file_keys[at]))
                    .on_click(cx.listener(move |this, _, _, cx| this.emit(TranscriptEvent::FileAct { transfer: transfer.clone(), act }, cx)))
                    .into_any_element()
            } else {
                button.into_any_element()
            })
        });
        h_flex()
            .w_full()
            .items_start()
            .gap(px(8.))
            .py(px(4.))
            .child(div().h(app.line_ui).flex().items_center().flex_none().child(mark(standing, reached, app)))
            .child(v_flex().min_w_0().flex_1().child(name).child(line.text_color(app.text_muted)).children(bar))
            // The last picture stands under the mark of the header.
            .child(h_flex().flex_none().gap(px(2.)).mr(px(-5.)).children(buttons))
    }
}
