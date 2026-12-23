//! The Sessions panel: the sessions, or the archived ones, newest first, and what can be done with each, here and on the tab of
//! an open one.

use super::*;
use crate::confirm::{Question, ask};
use crate::sessions;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogFooter;

/// A row and the 1px between it and the next: every line of the list has this height.
const LINE: f32 = 37.0;

type Act = fn(&mut Shell, String, SharedString, &mut Window, &mut Context<Shell>);

/// What a session's menu offers: a label, what it does, and whether it can be done now.
struct Offer {
    label: SharedString,
    act: Act,
    enabled: bool,
}

/// A session's menu: `offers`, and below them to delete it.
fn session_menu(
    shell: WeakEntity<Shell>,
    thread: String,
    title: SharedString,
    offers: Vec<Offer>,
    delete: SharedString,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, _, _| {
        let item = |label: &SharedString, act: Act| {
            let (shell, thread, title) = (shell.clone(), thread.clone(), title.clone());
            PopupMenuItem::new(label.clone()).on_click(move |_, window, cx| {
                let _ = shell.update(cx, |shell, cx| act(shell, thread.clone(), title.clone(), window, cx));
            })
        };
        let menu = offers.iter().fold(menu, |menu, offer| menu.item(item(&offer.label, offer.act).disabled(!offer.enabled)));
        menu.separator().item(item(&delete, Shell::delete_session).danger())
    }
}

/// What can be done with a session that is not archived.
fn offers(working: bool, cx: &App) -> Vec<Offer> {
    vec![
        Offer { label: t(cx, "Rename…"), act: Shell::rename_session, enabled: true },
        // An archived session's turn would go on where nobody sees it.
        Offer { label: t(cx, "Archive"), act: Shell::archive_session, enabled: !working },
    ]
}

/// A 28px button of the panel's title band.
fn band_button(id: &'static str, icon: impl Into<Icon>, label: SharedString, app: &AppTheme) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(app.radius_md)
        .cursor_pointer()
        .text_color(app.icon_muted)
        .hover(|style| style.bg(app.hover).text_color(app.text))
        .child(icon.into().size(px(16.)))
        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
}

impl Shell {
    pub(super) fn side_panel(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.panel_sessions().len();
        let list = if self.in_archive { "archived-sessions" } else { "session-list" };
        let theme = app.clone();
        v_flex()
            .w(px(SIDE_PANEL_WIDTH))
            .h_full()
            .flex_none()
            .px(px(8.))
            .pb(px(8.))
            .border_r_1()
            .border_color(app.border_structure)
            .bg(app.side_panel)
            .child(self.panel_band(app, cx))
            .child(match count {
                0 => div().px(px(12.)).py(px(12.)).text_size(app.font_meta).text_color(app.text_muted).child(t(cx, "No sessions.")).into_any_element(),
                _ => uniform_list(list, count, cx.processor(move |this, range, _, cx| this.session_lines(range, &theme, cx)))
                    .flex_1()
                    .min_h_0()
                    .pt(px(4.))
                    .into_any_element(),
            })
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
        let band = h_flex().h(px(PANEL_BAND)).flex_none().pr(px(4.));
        if self.in_archive {
            let back = band_button("leave-archive", IconName::ArrowLeft, t(cx, "Back"), app).on_click(show(false));
            return band.gap(px(4.)).child(back).child(title(t(cx, "Archived sessions")));
        }
        let archive = band_button("show-archive", Lucide::Archive, t(cx, "Archived sessions"), app).on_click(show(true));
        let new_task = band_button("new-task", IconName::Plus, t(cx, "New task"), app).on_click(cx.listener(|this, _, window, cx| this.new_task(window, cx)));
        band.pl(px(6.)).child(title(t(cx, "Sessions"))).child(archive).child(new_task)
    }

    /// The sessions that the panel lists now.
    fn panel_sessions(&self) -> Vec<&ThreadSummary> {
        if self.in_archive { self.sessions.archived() } else { self.sessions.listed() }
    }

    fn session_lines(&self, range: std::ops::Range<usize>, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let model = self.core.as_ref().map(|core| core.model.clone());
        let lanes = model.as_ref().map(|model| model.lanes()).unwrap_or_default();
        let approvals = model.as_ref().map(|model| model.approvals()).unwrap_or_default();
        let listed = self.panel_sessions();
        // While all of them work in one place, its name on every line would tell nothing.
        let named = project::differ(listed.iter().copied());
        let shown = listed.get(range.start..range.end.min(listed.len())).unwrap_or_default();
        shown
            .iter()
            .map(|summary| {
                let lane = lanes.iter().find(|lane| lane.thread_id == summary.id.as_str());
                let project = project::folder_of(summary).filter(|_| named).map(project::name);
                self.session_line(summary, project, lane, sessions::marks(summary, lane, &approvals), app, cx).into_any_element()
            })
            .collect()
    }

    /// A session with the name of its `project`, when that is to be told.
    fn session_line(
        &self,
        summary: &ThreadSummary,
        project: Option<String>,
        lane: Option<&Lane>,
        marks: sessions::Marks,
        app: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = summary.id.0.clone();
        let selected = self.active_thread() == Some(id.as_str());
        let title = lane.map(|lane| lane.title.clone()).filter(|title| !title.trim().is_empty()).unwrap_or_else(|| summary.title.clone());
        let title = if title.trim().is_empty() { t(cx, "Untitled session") } else { SharedString::from(title) };
        let status = if marks.question {
            Some(Icon::new(Lucide::MessageCircleQuestionMark).size(px(12.)).text_color(app.status_needs_you).into_any_element())
        } else if marks.approval {
            Some(Icon::new(IconName::TriangleAlert).size(px(12.)).text_color(app.status_needs_you).into_any_element())
        } else if marks.working {
            Some(WorkingMark::new(app.status_running).with_size(gpui_kit::component::Size::XSmall).into_any_element())
        } else {
            None
        };
        let offers =
            if self.in_archive { vec![Offer { label: t(cx, "Restore"), act: Self::restore_session, enabled: true }] } else { offers(marks.working, cx) };
        let place = project::folder_of(summary).map_or_else(|| t(cx, "No project"), |folder| SharedString::from(folder.to_owned()));
        let restore = self.in_archive.then(|| {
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
            .pr(px(if self.in_archive { 4. } else { 12. }))
            .rounded(app.radius_lg)
            .cursor_pointer()
            .text_size(app.font_ui)
            .text_color(if selected { app.row_title_active } else { app.row_title })
            .when(selected, |row| row.bg(app.row_selected))
            // The open one has this too: a line without it forgets to look whether the pointer has left, and stays bright.
            .hover(|style| style.bg(if selected { app.row_selected } else { app.row_hover }).text_color(app.row_title_active))
            .child(div().min_w_0().flex_1().truncate().child(title.clone()))
            .children(project.map(|project| div().max_w(px(88.)).flex_none().truncate().text_size(app.font_meta).text_color(app.text_muted).child(project)))
            .children(status)
            .children(restore)
            // The whole of what the line cuts off.
            .when(self.pressed.as_ref() != Some(&id), |row| {
                let title = title.clone();
                row.tooltip(move |window, cx| {
                    let (title, place) = (title.clone(), place.clone());
                    Tooltip::element(move |_, cx| {
                        let app = AppTheme::global(cx);
                        v_flex().max_w(px(360.)).child(title.clone()).child(div().text_size(app.font_meta).text_color(app.text_muted).child(place.clone()))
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
                move |this, _, window, cx| this.show_session(id.clone(), window, cx)
            }))
            .context_menu(session_menu(cx.entity().downgrade(), id, title, offers, t(cx, "Delete…")));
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
        let working = self.sessions.get(thread).is_some_and(|summary| sessions::marks(summary, lane, &[]).working);
        session_menu(cx.entity().downgrade(), thread.to_owned(), title, offers(working, cx), t(cx, "Delete…"))
    }

    fn archive_session(&mut self, thread: String, _: SharedString, _: &mut Window, cx: &mut Context<Self>) {
        self.change_session(|client| Core::archive(client, thread, true), cx);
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
        let name = cx.new(|cx| InputState::new(window, cx).default_value(title));
        name.update(cx, |name, cx| {
            name.select_all(window, cx);
            name.focus(window, cx);
        });
        let (title, ok, cancel) = (t(cx, "Rename session"), t(cx, "Rename"), t(cx, "Cancel"));
        let shell = cx.entity().downgrade();
        let field = name.clone();
        let rename: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            let name = field.read(cx).value().trim().to_owned();
            if !name.is_empty() {
                let thread = thread.clone();
                let _ = shell.update(cx, |shell, cx| shell.change_session(|client| Core::rename(client, thread, name), cx));
            }
        });
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (pressed, entered, field) = (rename.clone(), rename.clone(), name.clone());
            let buttons = DialogFooter::new().child(Button::new("cancel").label(cancel.clone()).on_click(|_, window, cx| window.close_dialog(cx))).child(
                Button::new("rename").label(ok.clone()).primary().on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    pressed(cx);
                }),
            );
            // The dialog takes Enter before the buttons see it. Only in the name field does it rename; else it goes on to the button.
            alert.title(title.clone()).child(Input::new(&name)).footer(buttons).on_ok(move |_, window, cx| {
                if field.focus_handle(cx).is_focused(window) {
                    entered(cx);
                    return true;
                }
                cx.propagate();
                false
            })
        });
    }

    fn delete_session(&mut self, thread: String, title: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let about = t_with(cx, "Delete {{name}} permanently? This cannot be undone.", &[("name", Arg::Str(&title))]);
        let delete = t(cx, "Delete");
        let shell = cx.entity().downgrade();
        ask(Question { title: delete.clone(), about, confirm: delete, look: ButtonVariant::Danger }, window, cx, move |_, cx| {
            let _ = shell.update(cx, |shell, cx| shell.change_session(|client| Core::delete(client, thread), cx));
        });
    }
}
