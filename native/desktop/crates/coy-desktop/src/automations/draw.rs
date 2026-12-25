//! What the page of the automations shows: the list, a card for each with how it stands and what can be done about it, or the form.

use chrono::Utc;
use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::editor::{NEEDS, icon};
use super::row::{Row, Stands};
use super::when::{When, day_and_time};
use super::{AutomationsEvent, AutomationsView};
use crate::fonts::{self, CodeText};
use crate::project;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::side::{BAND, band_button, reachable, small_button};
use crate::working_mark::WorkingMark;

/// Phrases that say several things of one time, kept apart by space alone.
pub(super) fn apart(words: Vec<String>) -> Div {
    h_flex().flex_wrap().gap_x(px(12.)).children(words.into_iter().map(|words| div().flex_none().child(words)))
}

impl AutomationsView {
    /// What it stands under, and what somebody can do about that.
    fn state(&self, row: &Row, stands: Stands, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let strings = cx.global::<I18n>().0;
        let mark = match stands {
            Stands::Runs => WorkingMark::new(app.status_running).with_size(gpui_kit::component::Size::XSmall).into_any_element(),
            Stands::Asks => icon(IconName::TriangleAlert, app.status_needs_you).into_any_element(),
            Stands::Alone | Stands::GaveUp(_) | Stands::Missed(_) => icon(IconName::TriangleAlert, app.warning).into_any_element(),
            Stands::Failed(_) => icon(IconName::CircleX, app.danger).into_any_element(),
            Stands::Ran(_) | Stands::Over(_) => icon(IconName::Check, app.icon_muted).into_any_element(),
            Stands::Off | Stands::New | Stands::Skipped { .. } => icon(IconName::Info, app.icon_muted).into_any_element(),
        };
        let why = matches!(stands, Stands::Failed(_) | Stands::GaveUp(_)).then(|| self.reason(row)).flatten();
        let words = div().min_w_0().child(stands.words(&strings, Utc::now(), row.zone));
        let words = words.text_color(if stands.is_trouble() { app.text } else { app.text_muted });
        let idle = self.core.is_some() && !self.changing.contains(&row.name);
        let remedy = match stands {
            Stands::Asks => {
                let session = row.session();
                let answer = widgets::button("answer", t(cx, "Answer"), Look::Primary, true, app);
                Some(answer.on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(AutomationsEvent::Open(session.clone()));
                })))
            }
            Stands::GaveUp(_) => {
                let name = row.name.clone();
                let again = widgets::button("turn-on-again", t(cx, "Turn on again"), Look::Plain, idle, app);
                Some(again.when(idle, |button| {
                    button.on_click(cx.listener(move |view, _, _, cx| {
                        cx.stop_propagation();
                        view.switch(&name, true, cx);
                    }))
                }))
            }
            _ => None,
        };
        let line = h_flex().w_full().items_start().gap(px(6.)).text_size(app.font_meta).line_height(app.line_meta);
        let mark = div().h(app.line_meta).flex().items_center().flex_none().child(mark);
        let why = why.map(|why| div().w_full().min_w_0().line_clamp(3).text_ellipsis().text_color(app.text_muted).child(why));
        line.child(mark).child(v_flex().flex_1().min_w_0().items_start().gap(px(2.)).child(words).children(why).children(remedy.map(|it| it.mt(px(4.)))))
    }

    fn card(&self, at: usize, row: &Row, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let now = Utc::now();
        let stands = self.stands(row, cx);
        let idle = self.core.is_some() && !self.changing.contains(&row.name);
        let title = div().min_w_0().truncate().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::LABEL).child(row.name.clone());
        let title = title.text_color(if row.on { app.text } else { app.text_muted });
        let when = match (row.when.words(&strings, now, row.zone), &row.when) {
            (Some(words), _) => apart(words),
            (None, When::Line(line)) => div().code_font(cx).child(line.clone()),
            (None, _) => div(),
        };
        let folder = row.folder.as_deref().map(|folder| {
            let name = div().min_w_0().truncate().child(project::name(folder));
            h_flex().min_w_0().gap(px(4.)).child(icon(IconName::Folder, app.icon_muted)).child(name)
        });
        let about = h_flex().w_full().flex_wrap().gap_x(px(12.)).gap_y(px(2.)).text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_soft);
        let about = about.child(h_flex().flex_none().gap(px(4.)).child(Icon::new(Lucide::CalendarClock).size(px(13.)).text_color(app.icon_muted)).child(when));
        let next = row.next().filter(|_| !matches!(row.when, When::Once(_))).map(|next| {
            let next = day_and_time(&strings, next, now, row.zone);
            div().flex_none().text_color(app.text_muted).child(t_with(cx, "Next: {{times}}", &[("times", Arg::Str(&next))]))
        });
        let (name, session) = (row.name.clone(), row.session());
        let runs = small_button("runs", Lucide::MessageSquare, t(cx, "Show the runs"), true, app);
        let runs = reachable(runs, app).on_click(cx.listener(move |_, _, _, cx| {
            cx.stop_propagation();
            cx.emit(AutomationsEvent::Open(session.clone()));
        }));
        let can_run = idle && !row.alone && !matches!(stands, Stands::Runs | Stands::Asks);
        let run = small_button("run", Lucide::Play, t(cx, "Run now"), can_run, app).when(can_run, |button| {
            let name = name.clone();
            reachable(button, app).on_click(cx.listener(move |view, _, _, cx| {
                cx.stop_propagation();
                view.run_now(&name, cx);
            }))
        });
        let switch = (!row.is_over()).then(|| {
            let name = name.clone();
            let switch = Switch::new("on").checked(row.on && !row.alone).disabled(!idle || row.alone).accessibility_label(t(cx, "Turn automation on or off"));
            // A press on it is none on the card.
            let switch = switch.on_click(cx.listener(move |view, on: &bool, _, cx| view.switch(&name, *on, cx)));
            div().id("switch").on_click(|_, _, cx| cx.stop_propagation()).child(switch)
        });
        let ring = app.border_strong;
        // A run has been, or its session would be empty.
        let has_run = row.ended.is_some() || row.failed.is_some() || matches!(stands, Stands::Runs | Stands::Asks);
        h_flex()
            .id(("automation", at))
            .w_full()
            .items_start()
            .gap(px(12.))
            .px(px(16.))
            .py(px(12.))
            .rounded(app.radius_lg)
            .border_1()
            .border_color(app.border_muted)
            .bg(app.bg_layer_1)
            .tab_index(0)
            .focus_visible(move |style| style.border_color(ring))
            .cursor_pointer()
            .hover(|style| style.bg(app.hover))
            .on_click(cx.listener(move |view, _, window, cx| view.edit(Some(&name), window, cx)))
            .child(v_flex().flex_1().min_w_0().gap(px(4.)).child(title).child(about.children(folder).children(next)).child(self.state(row, stands, app, cx)))
            .child(h_flex().flex_none().gap(px(6.)).children(has_run.then_some(runs)).children((!row.is_over()).then_some(run)).children(switch))
            .into_any_element()
    }

    fn list(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let about = format!("{} {}", t(cx, "An automation is a task that begins by itself."), t(cx, NEEDS));
        let page = v_flex().w_full().gap(px(12.)).child(widgets::muted(about, app));
        let page = page.children(self.error.clone().map(|(what, detail)| widgets::error_notice(what, detail, app)));
        let Some(rows) = &self.rows else {
            let waits = t(cx, if self.core.is_some() { "Loading…" } else { "Not connected" });
            return page.children(self.error.is_none().then(|| widgets::muted(waits, app)));
        };
        if rows.is_empty() {
            let new = widgets::button("first-automation", t(cx, "New automation"), Look::Primary, self.core.is_some(), app)
                .on_click(cx.listener(|view, _, window, cx| view.edit(None, window, cx)));
            let example = t(cx, "For example: every weekday at 8:30, look through the new issues and say which of them matter.");
            let words = div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_muted).text_center().max_w(px(420.)).child(example);
            return page.child(v_flex().w_full().items_center().gap(px(16.)).py(px(48.)).child(words).child(new));
        }
        page.children(rows.iter().enumerate().map(|(at, row)| self.card(at, row, app, cx)).collect::<Vec<_>>())
    }
}

impl Render for AutomationsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let band = h_flex().h(px(BAND)).w_full().flex_none().pl(px(12.)).pr(px(12.)).gap(px(6.));
        let title = |words: SharedString| {
            div().flex_1().min_w_0().truncate().text_size(app.font_panel_title).font_weight(fonts::LABEL).text_color(app.text).child(words)
        };
        let (band, body) = match &self.editor {
            Some(editor) => {
                let back = band_button("leave-form", IconName::ArrowLeft, t(cx, "Back"), &app);
                let back = back.on_click(cx.listener(|view, _, window, cx| view.close_editor(window, cx)));
                let runs = self.form_row(editor).filter(|row| row.ended.is_some() || row.failed.is_some()).map(|row| {
                    let session = row.session();
                    widgets::button("form-runs", t(cx, "Show the runs"), Look::Plain, true, &app)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(AutomationsEvent::Open(session.clone()))))
                });
                (band.pl(px(6.)).child(back).child(title(self.form_title(editor, cx))).children(runs), self.form(editor, &app, cx))
            }
            None => {
                let new = widgets::button("new-automation", t(cx, "New automation"), Look::Plain, self.core.is_some(), &app);
                let new = new.when(self.core.is_some(), |button| button.on_click(cx.listener(|view, _, window, cx| view.edit(None, window, cx))));
                let any = self.rows.as_ref().is_some_and(|rows| !rows.is_empty());
                (band.child(title(t(cx, "Automations"))).children(any.then_some(new)), self.list(&app, cx))
            }
        };
        let column = v_flex().w_full().max_w(px(808.)).px(px(24.)).pt(px(8.)).pb(px(40.)).child(body);
        let page = div().id("automations").track_focus(&self.focus).flex_1().min_h_0().w_full().overflow_y_scroll().track_scroll(&self.scroll);
        v_flex().size_full().bg(app.sheet).child(band).child(page.child(h_flex().w_full().items_start().justify_center().child(column)))
    }
}
