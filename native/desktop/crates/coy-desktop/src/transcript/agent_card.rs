//! The card of a sub-agent's work, in the look of a tool card: who has it, what it was asked or what it answered, how it stands
//! and how long it took. A click on what was asked opens the session the agent works in; a click on an answer opens the answer.

use coy_presentation::{Job, JobState};

use super::*;
use crate::strings::facts_of;

impl RowView {
    pub(super) fn agent_card(&mut self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let row = self.row.clone();
        let Row::ToolCall { card, verdict, .. } = row.as_ref() else { return div().into_any_element() };
        let Some((job, agent)) = card.job.as_ref().and_then(|job| Some((job, job.agent.as_ref()?))) else { return div().into_any_element() };
        self.keep_time(job, cx);
        let strings = cx.global::<I18n>().0;
        let state = rows::tool_state(card);
        let outcome = if verdict.is_some() { Some(vec![strings.t("Blocked").into_owned()]) } else { rows::job_outcome(&strings, job, now_ms()) };
        let has_body = rows::tool_has_body(card);
        let open = self.open && has_body;
        let named = if agent.name.is_empty() { agent.tag.clone() } else { agent.name.clone() };
        let named = if named.is_empty() { t(cx, "Agent") } else { named.into() };
        // An agent that has nothing to say has not replied.
        let replied = job.report && job.state == Some(JobState::Done);
        let named = if replied { t_with(cx, "Reply from {{agent}}", &[("agent", Arg::Str(&named))]) } else { named };
        let tag = Some(agent.tag.clone()).filter(|tag| !tag.is_empty() && !agent.name.is_empty());
        let icon = if job.report { Icon::new(gpui_kit::assets::IconName::MessageSquare) } else { Icon::new(IconName::Bot) };
        let fallback = job.fallback.clone().map(|model| {
            let why = t(cx, "The agent's own model could not be used, so its fallback model took over.");
            div()
                .id("fallback")
                .flex_none()
                .max_w(relative(0.35))
                .truncate()
                .text_color(app.text_muted)
                .child(t_with(cx, "Fallback model {{model}}", &[("model", Arg::Str(&model))]))
                .tooltip(move |window, cx| Tooltip::new(why.clone()).build(window, cx))
        });
        let session = agent.session.clone().map(|session| {
            let label = t(cx, "Open session");
            Button::new("open-session")
                .ghost()
                .with_size(px(14. / 0.75))
                .size(px(24.))
                .icon(Icon::new(gpui_kit::assets::IconName::ArrowUpRight).text_color(app.icon_muted))
                .tooltip(label.clone())
                .accessibility_label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.open_session(session.clone(), cx);
                }))
        });
        let whole = self.marks.shows(Part::Summary);
        let asked = self.marks.facts(Part::Summary, facts_of(&card.summary_text).into_iter().map(str::to_owned).collect(), app);
        let header = h_flex()
            .id("agent-header")
            .w_full()
            .min_h(px(34.))
            .when(whole, |line| line.py(px(6.)))
            .gap(px(6.))
            .pl(px(10.))
            .pr(px(6.))
            .bg(app.card_header)
            .text_size(app.font_code)
            .line_height(app.line_ui)
            .child(icon.size(px(14.)).text_color(app.icon_muted).flex_none())
            // In a narrow window the tag gives way first: who it is, what was asked and how it stands stay readable.
            .child(div().flex_none().max_w(relative(0.4)).truncate().font_weight(fonts::LABEL).text_color(app.text).child(named))
            .children(tag.map(|tag| {
                let mut tag = div().min_w_0().max_w(relative(0.25)).truncate().text_color(app.text_muted).child(tag);
                tag.style().flex_shrink = Some(100.);
                tag
            }))
            .child(
                div()
                    .min_w(px(if card.summary_text.is_empty() { 0. } else { 48. }))
                    .flex_1()
                    .text_color(app.text_soft)
                    .child(if whole { widgets::facts_in_lines(asked) } else { widgets::facts(asked) }),
            )
            .children(fallback)
            .children(outcome.map(|outcome| outcome_line(outcome, state, app)))
            .children(state_mark(state, app).map(|mark| div().flex_none().child(mark)))
            .children(session)
            .when(has_body, |line| line.child(fold_mark(open, app)))
            .when(has_body || agent.session.is_some(), |line| {
                let session = agent.session.clone().filter(|_| !has_body);
                line.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| match &session {
                    Some(session) => this.open_session(session.clone(), cx),
                    None => this.toggle(cx),
                }))
            });
        v_flex()
            .w_full()
            .overflow_hidden()
            .rounded(app.radius_lg)
            .border_1()
            .border_color(app.border_muted)
            .child(header)
            .children(verdict.as_ref().map(|verdict| crate::verdict::band(verdict, app, cx)))
            .when(open, |frame| {
                frame.child(
                    div()
                        .w_full()
                        .px(px(12.))
                        .py(px(10.))
                        .border_t_1()
                        .border_color(app.border_muted)
                        .text_color(app.text)
                        .text_size(app.font_ui)
                        .line_height(app.line_body)
                        .children(self.markdown.as_ref().map(|markdown| said(markdown, cx))),
                )
            })
            .into_any_element()
    }

    /// Draws the row again every second while its work goes on: only a rendered row schedules its next refresh, and replacing the
    /// row drops it.
    pub(super) fn keep_time(&mut self, job: &Job, cx: &mut Context<Self>) {
        if job.state == Some(JobState::Running) && job.started.is_some() {
            self.tick(cx);
        }
    }

    fn open_session(&self, session: String, cx: &mut Context<Self>) {
        let _ = self.transcript.update(cx, |_, cx| cx.emit(TranscriptEvent::OpenSession(session)));
    }
}
