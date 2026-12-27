//! The Sessions panel: the sessions, or the archived ones, newest first, and what can be done with each, here and on the tab of
//! an open one.

use super::*;
use crate::confirm::{Question, ask, ask_name};
use crate::found::{self, Needle};
use crate::goes_on;
use crate::session_search::SessionSearch;
use crate::step_ring::StepRing;
use crate::steps_strip;
use crate::strings::now_ms;
use crate::task_folder::Own;
use coy_presentation::HowFar;
use gpui_kit::assets::IconName as Lucide;

mod said;

/// A row and the 1px between it and the next: every line of the list has this height.
const LINE: f32 = 37.0;

/// How many titles are seen at once while what was said stands below them.
const TITLES: usize = 5;

type Act = fn(&mut Shell, String, SharedString, &mut Window, &mut Context<Shell>);

/// What a session's menu offers: a label, what it does, and whether it can be done now.
struct Offer {
    label: SharedString,
    act: Act,
    enabled: bool,
}

/// A session's menu: `offers`, and below them to delete it where that can be done.
fn session_menu(
    shell: WeakEntity<Shell>,
    thread: String,
    title: SharedString,
    offers: Vec<Offer>,
    delete: Option<SharedString>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, _, _| {
        let item = |label: &SharedString, act: Act| {
            let (shell, thread, title) = (shell.clone(), thread.clone(), title.clone());
            PopupMenuItem::new(label.clone()).on_click(move |_, window, cx| {
                let _ = shell.update(cx, |shell, cx| act(shell, thread.clone(), title.clone(), window, cx));
            })
        };
        let menu = offers.iter().fold(menu, |menu, offer| menu.item(item(&offer.label, offer.act).disabled(!offer.enabled)));
        match &delete {
            Some(delete) => menu.separator().item(item(delete, Shell::delete_session).danger()),
            None => menu,
        }
    }
}

/// A session's title: that of its open lane is fresher.
fn title_in(summary: &ThreadSummary, lanes: &[Lane], cx: &App) -> SharedString {
    let lane = lanes.iter().find(|lane| lane.thread_id == summary.id.as_str()).map(|lane| &lane.title).filter(|title| !title.trim().is_empty());
    let title = lane.unwrap_or(&summary.title);
    if title.trim().is_empty() { t(cx, "Untitled session") } else { SharedString::from(title.clone()) }
}

/// What can be done with a session that is not archived. That of an automation is deleted with it: without its session it could not run, and in
/// the archive it would run unseen.
fn offers(working: bool, of_automation: bool, cx: &App) -> Vec<Offer> {
    if of_automation {
        return vec![Offer { label: t(cx, "Go to the automation"), act: Shell::show_automation_of, enabled: true }];
    }
    vec![
        Offer { label: t(cx, "Rename…"), act: Shell::rename_session, enabled: true },
        // An archived session's turn would go on where nobody sees it.
        Offer { label: t(cx, "Archive"), act: Shell::archive_session, enabled: !working },
    ]
}

impl Shell {
    pub(super) fn side_panel(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let search = SessionSearch::of(cx);
        search.update(cx, |search, _| search.in_archive = self.in_archive);
        let typed = !search.read(cx).needles().is_empty();
        let listed: Rc<Vec<String>> = Rc::new(self.panel_sessions(cx).into_iter().map(|session| session.id.0.clone()).collect());
        let list = if self.in_archive { "archived-sessions" } else { "session-list" };
        let (theme, count) = (app.clone(), listed.len());
        let none = if typed { "No matching sessions" } else { "No sessions." };
        // What was said stands below the titles, which then take no more room than they need.
        let said = typed.then(|| self.said(&search, count, app, cx));
        let beside = search.read(cx).answered().is_some() || search.read(cx).is_asking();
        let sessions = match count {
            0 => div().px(px(12.)).py(px(12.)).text_size(app.font_meta).text_color(app.text_muted).child(t(cx, none)).into_any_element(),
            _ => uniform_list(list, count, cx.processor(move |this, range, _, cx| this.session_lines(&listed, range, &theme, cx)))
                .map(|list| if beside { list.h(px(LINE * count.min(TITLES) as f32 + 4.)).flex_none() } else { list.flex_1().min_h_0() })
                .track_scroll(&search.read(cx).titles)
                .pt(px(4.))
                .into_any_element(),
        };
        v_flex().size_full().child(self.panel_band(app, cx)).child(div().w_full().flex_none().pb(px(4.)).child(search)).child(sessions).children(said)
    }

    fn panel_band(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let title =
            |text: SharedString| div().flex_1().min_w_0().truncate().text_size(app.font_panel_title).font_weight(fonts::LABEL).text_color(app.text).child(text);
        let show = |archived: bool| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                this.in_archive = archived;
                cx.notify();
            })
        };
        let band = h_flex().h(px(BAND)).flex_none().pr(px(4.));
        if self.in_archive {
            let back = band_button("leave-archive", IconName::ArrowLeft, t(cx, "Back"), app).on_click(show(false));
            return band.gap(px(4.)).child(back).child(title(t(cx, "Archived sessions")));
        }
        let archive = band_button("show-archive", Lucide::Archive, t(cx, "Archived sessions"), app).on_click(show(true));
        let new_task = band_button("new-task", IconName::Plus, t(cx, "New task"), app).on_click(cx.listener(|this, _, window, cx| this.new_task(window, cx)));
        band.pl(px(6.)).child(title(t(cx, "Sessions"))).child(archive).child(new_task)
    }

    /// The sessions that the panel lists now: those whose title has what is looked for, the archived ones after the others.
    fn panel_sessions(&self, cx: &mut Context<Self>) -> Vec<&ThreadSummary> {
        let search = SessionSearch::of(cx);
        let search = search.read(cx);
        let mut sessions = if self.in_archive { self.sessions.archived() } else { self.sessions.listed() };
        if search.needles().is_empty() {
            return sessions;
        }
        if search.with_archived() && !self.in_archive {
            sessions.extend(self.sessions.archived());
        }
        let lanes = self.core.as_ref().map(|core| core.model.lanes()).unwrap_or_default();
        sessions.retain(|summary| found::has_all(&title_in(summary, &lanes, cx), search.needles()));
        sessions
    }

    fn session_lines(&self, listed: &[String], range: std::ops::Range<usize>, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let model = self.core.as_ref().map(|core| core.model.clone());
        let lanes = model.as_ref().map(|model| model.lanes()).unwrap_or_default();
        let approvals = model.as_ref().map(|model| model.approvals()).unwrap_or_default();
        let asking = model.as_ref().map(|model| model.asking()).unwrap_or_default();
        let search = SessionSearch::of(cx);
        let (needles, marked) = (search.read(cx).needles().to_vec(), search.read(cx).marked);
        let listed: Vec<_> = listed.iter().filter_map(|id| self.sessions.get(id)).collect();
        // While all of them work in one place, its name on every line would tell nothing.
        let named = project::differ(listed.iter().copied());
        let shown = listed.get(range.start..range.end.min(listed.len())).unwrap_or_default();
        shown
            .iter()
            .zip(range)
            .map(|(summary, at)| {
                let lane = lanes.iter().find(|lane| lane.thread_id == summary.id.as_str());
                let project = self.place_of(summary, cx).folder().filter(|_| named).map(project::name);
                let line = self.session_line(
                    summary,
                    project,
                    lane,
                    listing::marks(summary, lane, &approvals).and_commands(summary.id.as_str(), &asking),
                    &needles,
                    app,
                    cx,
                );
                // The open session has the wash of a chosen line, so the mark of the arrows is a ring.
                let ring = || div().absolute().top_0().left_0().right_0().bottom(px(1.)).rounded(app.radius_lg).border_1().border_color(app.border_strong);
                div().relative().w_full().child(line).children((marked == Some(at)).then(ring)).into_any_element()
            })
            .collect()
    }

    /// A session with the name of its `project`, when that is to be told.
    #[expect(clippy::too_many_arguments, reason = "what a line shows is read once for all lines")]
    fn session_line(
        &self,
        summary: &ThreadSummary,
        project: Option<String>,
        lane: Option<&Lane>,
        marks: listing::Marks,
        needles: &[Needle],
        app: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = summary.id.0.clone();
        let selected = self.active_thread() == Some(id.as_str());
        let archived = self.sessions.is_archived(&id);
        let title = title_in(summary, lane.map(std::slice::from_ref).unwrap_or_default(), cx);
        // Nothing works in it while it waits for a limit to start anew, whatever its agents do beside it.
        let busy = self.core.as_ref().is_some_and(|core| core.model.activity(&id).is_some());
        let waits_until = summary.quota_resume_at.filter(|_| !busy);
        let working = marks.working && waits_until.is_none();
        // The list of an open session is newer than what its summary says of it.
        let steps = || self.core.as_ref().and_then(|core| core.model.steps(&id)).map(|steps| steps.how_far());
        let far = working.then(|| steps().or_else(|| HowFar::of(summary))).flatten();
        let status = if marks.question {
            Some(Icon::new(Lucide::MessageCircleQuestionMark).size(px(12.)).text_color(app.status_needs_you).into_any_element())
        } else if marks.approval {
            Some(Icon::new(IconName::TriangleAlert).size(px(12.)).text_color(app.status_needs_you).into_any_element())
        } else if waits_until.is_some() {
            Some(Icon::new(Lucide::Clock).size(px(12.)).text_color(app.icon_muted).into_any_element())
        } else if let Some(far) = far.as_ref().filter(|far| far.count.done < far.count.of) {
            Some(StepRing::new(far.count.part(), app.status_running, px(12.)).moves(true).into_any_element())
        } else if working {
            Some(WorkingMark::new(app.status_running).with_size(gpui_kit::component::Size::XSmall).into_any_element())
        } else {
            None
        };
        let goes_on = waits_until.and_then(|at| goes_on::sentence(&cx.global::<I18n>().0, at, now_ms()));
        let far = far.map(|far| steps_strip::figure(far.count).ml(px(4.)).text_size(app.font_meta).text_color(app.text_soft));
        let automation = self.automation_of(summary, cx).is_some();
        let offers = match archived {
            true => vec![Offer { label: t(cx, "Restore"), act: Self::restore_session, enabled: true }],
            false => offers(marks.working, automation, cx),
        };
        let delete = (!automation).then(|| t(cx, "Delete…"));
        let clock = automation.then(|| Icon::new(Lucide::CalendarClock).size(px(14.)).flex_none().text_color(app.icon_muted));
        let place = self.place_of(summary, cx).folder().map_or_else(|| t(cx, "No project"), |folder| SharedString::from(folder.to_owned()));
        let own = Own::of(summary).map(|own| chip::words(&own, cx));
        let restore = archived.then(|| {
            let (thread, title) = (id.clone(), title.clone());
            band_button("restore", Lucide::ArchiveRestore, t(cx, "Restore"), app).on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.restore_session(thread.clone(), title.clone(), window, cx);
            }))
        });
        let row = h_flex()
            .id(SharedString::from(format!("session-{id}")))
            .h(px(LINE - 1.))
            .gap(px(8.))
            .pl(px(12.))
            .pr(px(if archived { 4. } else { 12. }))
            .rounded(app.radius_lg)
            .cursor_pointer()
            .text_size(app.font_ui)
            .text_color(if selected { app.row_title_active } else { app.row_title })
            .when(selected, |row| row.bg(app.row_selected))
            // The open one has this too: a line without it forgets to look whether the pointer has left, and stays bright.
            .hover(|style| style.bg(if selected { app.row_selected } else { app.row_hover }).text_color(app.row_title_active))
            .children(clock)
            .child(div().min_w_0().flex_1().truncate().child(said::marked(title.clone(), needles, app)))
            .children(own.as_ref().map(|_| chip::mark(app)))
            .children(project.map(|project| div().max_w(px(88.)).flex_none().truncate().text_size(app.font_meta).text_color(app.text_muted).child(project)))
            .children(status.map(|status| h_flex().flex_none().gap(px(6.)).children(far).child(status)))
            .children(restore)
            // The whole of what the line cuts off.
            .when(self.pressed.as_ref() != Some(&id), |row| {
                let title = title.clone();
                row.tooltip(move |window, cx| {
                    let (title, place, own, goes_on) = (title.clone(), place.clone(), own.clone(), goes_on.clone());
                    Tooltip::element(move |_, cx| {
                        let app = AppTheme::global(cx);
                        let more = [own.clone(), goes_on.clone().map(SharedString::from)].into_iter().flatten();
                        let lines = v_flex().text_size(app.font_meta).text_color(app.text_muted).child(place.clone()).children(more);
                        v_flex().max_w(px(360.)).child(title.clone()).child(lines)
                    })
                    .build(window, cx)
                })
            })
            .on_any_mouse_down(cx.listener({
                let id = id.clone();
                move |this, _, _, cx| {
                    this.pressed = Some(id.clone());
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered && this.pressed.take().is_some() {
                    cx.notify();
                }
            }))
            .on_click(cx.listener({
                let id = id.clone();
                move |this, _, window, cx| {
                    this.show_session(id.clone(), window, cx);
                    // As a click on its tab does. A shortcut needs that something has the keys.
                    this.focus_message(window, cx);
                }
            }))
            .context_menu(session_menu(cx.entity().downgrade(), id, title, offers, delete));
        div().h(px(LINE)).w_full().child(row)
    }

    /// The menu of an open session's tab: what its line in the list offers.
    pub(super) fn tab_menu(
        &self,
        thread: &str,
        title: SharedString,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let lanes = self.core.as_ref().map(|core| core.model.lanes()).unwrap_or_default();
        let lane = lanes.iter().find(|lane| lane.thread_id == thread);
        let working = self.sessions.get(thread).is_some_and(|summary| listing::marks(summary, lane, &[]).working);
        let automation = self.sessions.get(thread).and_then(|summary| self.automation_of(summary, cx)).is_some();
        let delete = (!automation).then(|| t(cx, "Delete…"));
        session_menu(cx.entity().downgrade(), thread.to_owned(), title, offers(working, automation, cx), delete)
    }

    fn archive_session(&mut self, thread: String, title: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if self.archive_with_folder(&thread, &title, window, cx) {
            return;
        }
        self.part_from(thread, |client, thread| Core::archive(client, thread, true), cx);
    }

    fn restore_session(&mut self, thread: String, _: SharedString, _: &mut Window, cx: &mut Context<Self>) {
        self.change_session(|client| Core::archive(client, thread, false), cx);
    }

    /// Takes a session out of the archive and shows it: one that is opened is in use again.
    pub(super) fn reopen_session(&mut self, thread: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let restoring = core.spawn(Core::archive(core.client.clone(), thread.clone(), false));
        cx.spawn_in(window, async move |this, cx| {
            let result = restoring.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if matches!(result, Some(Ok(()))) {
                    // The core's own word of it may come later than its answer.
                    shell.sessions.set_archived(&thread, false);
                    shell.in_archive = false;
                    shell.show_session(thread, window, cx);
                }
                shell.report(result, cx);
            });
        })
        .detach();
    }

    /// Asks for a session's name. A blank one changes nothing.
    pub(super) fn rename_session(&mut self, thread: String, title: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let shell = cx.entity().downgrade();
        ask_name(t(cx, "Rename session"), title, window, cx, move |name, _, cx| {
            let thread = thread.clone();
            let _ = shell.update(cx, |shell, cx| shell.change_session(|client| Core::rename(client, thread, name), cx));
        });
    }

    fn delete_session(&mut self, thread: String, title: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if self.delete_with_folder(&thread, &title, window, cx) {
            return;
        }
        let about = t_with(cx, "Delete {{name}} permanently? This cannot be undone.", &[("name", Arg::Str(&title))]);
        let delete = t(cx, "Delete");
        let shell = cx.entity().downgrade();
        ask(Question { title: delete.clone(), about, confirm: delete, look: ButtonVariant::Danger }, window, cx, move |_, cx| {
            let _ = shell.update(cx, |shell, cx| shell.part_from(thread, Core::delete, cx));
        });
    }
}
