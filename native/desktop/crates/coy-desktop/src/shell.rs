//! The window (App.tsx, ActivityRail.tsx and the shell's CSS layers): the title bar, the 48px activity rail, the
//! Sessions panel, and the main panel with its tab strip, the connection banner and the transcript.

use std::collections::HashSet;

use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::ClientError;
use mixdog_protocol::ThreadSummary;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::bridge;
use crate::connection::{Attachment, Core, Link, LinkEvent, LinkStatus};
use crate::sessions::{self, SessionIndex};
use crate::strings::{t, t_with};
use crate::theme::{self, AppTheme};
use crate::transcript::TranscriptView;

/// The side panel's width (`DESKTOP_SIDEBAR_DEFAULT_WIDTH`).
const SIDE_PANEL_WIDTH: f32 = 280.0;
/// The panel title band, the same height as the tab strip and its edge (`--mx-rail-panel-band`).
const PANEL_BAND: f32 = 44.0;

struct Tab {
    /// The session, once the tab has one; a new task's tab has none until its first prompt starts it.
    thread_id: Option<String>,
    transcript: Option<Entity<TranscriptView>>,
    /// The model has had this tab's thread as a lane: a lane that goes later (archived, deleted, lost) takes the tab.
    opened: bool,
}

pub struct Shell {
    _link: Option<Link>,
    core: Option<Core>,
    status: LinkStatus,
    sessions: SessionIndex,
    tabs: Vec<Tab>,
    active: usize,
    /// The last failure of a request this window made, shown under the banner until the next one succeeds.
    notice: Option<SharedString>,
    mode: coy_theme::Mode,
    _tasks: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mode = theme::mode_for(window.appearance());
        theme::apply(mode, cx);
        let appearance = cx.observe_window_appearance(window, |this, window, cx| {
            let mode = theme::mode_for(window.appearance());
            if mode != this.mode {
                this.mode = mode;
                theme::apply(mode, cx);
            }
        });
        let mut shell = Shell {
            _link: None,
            core: None,
            status: LinkStatus::Connecting,
            sessions: SessionIndex::default(),
            tabs: Vec::new(),
            active: 0,
            notice: None,
            mode,
            _tasks: Vec::new(),
            _subscriptions: vec![appearance],
        };
        shell.new_task(window, cx);
        match Link::start() {
            Ok((link, events)) => {
                shell._link = Some(link);
                shell._tasks.push(Self::follow_link(events, window, cx));
            }
            Err(error) => shell.status = LinkStatus::Closed { reason: error.to_string() },
        }
        shell
    }

    fn follow_link(mut events: UnboundedReceiver<LinkEvent>, window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.recv().await {
                if this.update_in(cx, |shell, window, cx| shell.on_link(event, window, cx)).is_err() {
                    break;
                }
            }
        })
    }

    fn on_link(&mut self, event: LinkEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            LinkEvent::Status(status) => self.status = status,
            LinkEvent::Attached(Attachment { core, changes }) => {
                self.core = Some(core.clone());
                self._tasks.push(Self::follow_changes(changes, window, cx));
                self.relist(cx);
                // Tabs opened before the connection (none today) open their threads now.
                for thread in self.tabs.iter().filter_map(|tab| tab.thread_id.clone()).collect::<Vec<_>>() {
                    self.open_thread(thread, cx);
                }
            }
            LinkEvent::App(notification) => {
                if self.sessions.apply(&notification) {
                    cx.notify();
                }
            }
            LinkEvent::Relist => self.relist(cx),
        }
        cx.notify();
    }

    /// The bridge's foreground half: each wakeup drains what is queued, merges it, and updates the entities it names.
    fn follow_changes(mut changes: coy_presentation::ChangeReceiver, window: &Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(first) = changes.recv().await {
                let mut queued = vec![first];
                while let Some(more) = changes.try_recv() {
                    queued.push(more);
                }
                let batch = bridge::coalesce(queued);
                if this.update_in(cx, |shell, window, cx| shell.apply_batch(batch, window, cx)).is_err() {
                    break;
                }
            }
        })
    }

    fn apply_batch(&mut self, batch: bridge::Batch, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        for tab in &self.tabs {
            let (Some(thread), Some(transcript)) = (&tab.thread_id, &tab.transcript) else { continue };
            if let Some(delta) = batch.delta(thread) {
                transcript.update(cx, |view, cx| view.apply(&core.model, &delta, cx));
            }
        }
        // The tabs follow the model's lanes: a lane that went (archived, deleted, its subscription lost) takes its tab.
        if batch.lanes || batch.everything {
            let open: HashSet<String> = core.model.lanes().into_iter().map(|lane| lane.thread_id).collect();
            for tab in &mut self.tabs {
                tab.opened |= tab.thread_id.as_ref().is_some_and(|thread| open.contains(thread));
            }
            let retired: Vec<usize> =
                (0..self.tabs.len()).filter(|&i| self.tabs[i].opened && self.tabs[i].thread_id.as_ref().is_some_and(|thread| !open.contains(thread))).collect();
            for index in retired.into_iter().rev() {
                self.remove_tab(index, false, window, cx);
            }
        }
        if batch.lanes || batch.approvals {
            cx.notify();
        }
    }

    fn relist(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let listing = core.spawn(Core::list_threads(core.client.clone()));
        cx.spawn(async move |this, cx| {
            if let Some(Ok(threads)) = listing.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.sessions.replace(threads);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn make_tab(&mut self, thread_id: Option<String>, cx: &mut Context<Self>) -> Tab {
        let transcript = match (&thread_id, &self.core) {
            (Some(thread), Some(core)) => Some(cx.new(|cx| TranscriptView::new(thread.clone(), &core.model, cx))),
            _ => None,
        };
        Tab { thread_id, transcript, opened: false }
    }

    /// Opens a new task tab (the tab strip's `+` and the panel's New task).
    pub fn new_task(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.make_tab(None, cx);
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        cx.notify();
    }

    /// Shows a session: its tab when one is open, else a new tab subscribed to it.
    fn show_session(&mut self, thread: String, cx: &mut Context<Self>) {
        if let Some(index) = self.tabs.iter().position(|tab| tab.thread_id.as_deref() == Some(thread.as_str())) {
            self.active = index;
        } else {
            // A new task's tab gives its place to the session.
            let reuse = self.tabs.get(self.active).is_some_and(|tab| tab.thread_id.is_none());
            let tab = self.make_tab(Some(thread.clone()), cx);
            if reuse {
                self.tabs[self.active] = tab;
            } else {
                self.tabs.push(tab);
                self.active = self.tabs.len() - 1;
            }
            self.open_thread(thread, cx);
        }
        cx.notify();
    }

    fn open_thread(&mut self, thread: String, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let model = core.model.clone();
        let opened = thread.clone();
        let opening = core.spawn(async move { model.open(&thread).await });
        cx.spawn(async move |this, cx| {
            let result = opening.await;
            let _ = this.update(cx, |shell, cx| {
                if matches!(result, Some(Ok(()))) {
                    for tab in shell.tabs.iter_mut().filter(|tab| tab.thread_id.as_deref() == Some(opened.as_str())) {
                        tab.opened = true;
                    }
                }
                shell.report(result, cx);
            });
        })
        .detach();
    }

    /// Closing a tab ends its subscription (`PresentationModel::close`), not the session.
    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.remove_tab(index, true, window, cx);
    }

    fn remove_tab(&mut self, index: usize, unsubscribe: bool, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(index);
        if let (true, Some(thread), Some(core)) = (unsubscribe, tab.thread_id, self.core.clone()) {
            let model = core.model.clone();
            let closing = core.spawn(async move { model.close(&thread).await });
            cx.spawn(async move |this, cx| {
                let result = closing.await;
                let _ = this.update(cx, |shell, cx| shell.report(result, cx));
            })
            .detach();
        }
        if self.tabs.is_empty() {
            self.new_task(window, cx);
        } else if self.active > index {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len() - 1);
        cx.notify();
    }

    fn report(&mut self, result: Option<Result<(), ClientError>>, cx: &mut Context<Self>) {
        match result {
            Some(Err(error)) => {
                log::warn!("request failed: {error}");
                self.notice = Some(SharedString::from(error.to_string()));
            }
            _ => self.notice = None,
        }
        cx.notify();
    }

    fn active_thread(&self) -> Option<&str> {
        self.tabs.get(self.active)?.thread_id.as_deref()
    }

    fn title_of(&self, thread: &str, cx: &App) -> SharedString {
        let lane_title = self.core.as_ref().and_then(|core| core.model.lanes().into_iter().find(|lane| lane.thread_id == thread)).map(|lane| lane.title);
        let title = lane_title
            .filter(|title| !title.trim().is_empty())
            .or_else(|| self.sessions.get(thread).map(|summary| summary.title.clone()).filter(|title| !title.trim().is_empty()));
        title.map(SharedString::from).unwrap_or_else(|| t(cx, "Untitled session"))
    }

    // ── the frame ──

    fn title_bar(&self, app: &AppTheme) -> impl IntoElement {
        TitleBar::new().h(app.titlebar_height).bg(app.window_band).border_color(app.border_structure)
    }

    fn rail(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let cell = |id: &'static str| div().id(id).relative().w(px(47.)).h(px(44.)).flex().items_center().justify_center().flex_none();
        let sessions_label = t(cx, "Sessions");
        let settings_label = t(cx, "Settings");
        v_flex()
            .w(px(48.))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(app.border_structure)
            .bg(app.window_band)
            .text_color(app.rail_ink)
            .child(
                cell("rail-sessions")
                    .text_color(app.text)
                    .child(div().absolute().top(px(4.)).bottom(px(4.)).left(px(6.)).right(px(6.)).rounded(app.radius_md).bg(app.rail_tile_active))
                    .child(Icon::new(gpui_kit::assets::IconName::MessageSquare).size(px(20.)))
                    .tooltip(move |window, cx| Tooltip::new(sessions_label.clone()).build(window, cx)),
            )
            .child(div().flex_1())
            .child(
                cell("rail-settings")
                    .cursor_pointer()
                    .hover(|style| style.text_color(app.text))
                    .child(Icon::new(IconName::Settings).size(px(22.)))
                    .tooltip(move |window, cx| Tooltip::new(settings_label.clone()).build(window, cx)),
            )
    }

    fn side_panel(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let new_task = t(cx, "New task");
        let model = self.core.as_ref().map(|core| core.model.clone());
        let lanes = model.as_ref().map(|model| model.lanes()).unwrap_or_default();
        let approvals = model.as_ref().map(|model| model.approvals()).unwrap_or_default();
        let active = self.active_thread().map(str::to_owned);
        let listed: Vec<ThreadSummary> = self.sessions.listed().into_iter().cloned().collect();
        let empty = listed.is_empty();
        let rows = listed.into_iter().map(|summary| {
            let id = summary.id.0.clone();
            let lane = lanes.iter().find(|lane| lane.thread_id == id);
            let marks = sessions::marks(&summary, lane, &approvals);
            let selected = active.as_deref() == Some(id.as_str());
            let title = lane.map(|lane| lane.title.clone()).filter(|title| !title.trim().is_empty()).unwrap_or_else(|| summary.title.clone());
            let title = if title.trim().is_empty() { t(cx, "Untitled session") } else { SharedString::from(title) };
            let status = if marks.question {
                Some(Icon::new(gpui_kit::assets::IconName::MessageCircleQuestionMark).size(px(12.)).text_color(app.status_needs_you).into_any_element())
            } else if marks.approval {
                Some(Icon::new(IconName::TriangleAlert).size(px(12.)).text_color(app.status_needs_you).into_any_element())
            } else if marks.working {
                Some(Spinner::new().color(app.status_running).with_size(gpui_kit::component::Size::XSmall).into_any_element())
            } else {
                None
            };
            h_flex()
                .id(SharedString::from(format!("session-{id}")))
                .h(px(36.))
                .flex_none()
                .gap(px(8.))
                .px(px(12.))
                .rounded(app.radius_lg)
                .cursor_pointer()
                .text_size(app.font_ui)
                .text_color(if selected { app.row_title_active } else { app.row_title })
                .when(selected, |row| row.bg(app.row_selected))
                .when(!selected, |row| row.hover(|style| style.bg(app.row_hover).text_color(app.row_title_active)))
                .child(div().min_w_0().flex_1().truncate().child(title))
                .children(status)
                .on_click(cx.listener(move |this, _, _, cx| this.show_session(id.clone(), cx)))
        });
        v_flex()
            .w(px(SIDE_PANEL_WIDTH))
            .h_full()
            .flex_none()
            .px(px(8.))
            .pb(px(8.))
            .border_r_1()
            .border_color(app.border_structure)
            .bg(app.side_panel)
            .child(
                h_flex()
                    .h(px(PANEL_BAND))
                    .flex_none()
                    .gap(px(6.))
                    .pl(px(6.))
                    .pr(px(4.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(app.font_panel_title)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(app.text)
                            .child(t(cx, "Sessions")),
                    )
                    .child(
                        div()
                            .id("new-task")
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(app.radius_md)
                            .cursor_pointer()
                            .text_color(app.icon_muted)
                            .hover(|style| style.bg(app.hover).text_color(app.text))
                            .child(Icon::new(IconName::Plus).size(px(16.)))
                            .tooltip(move |window, cx| Tooltip::new(new_task.clone()).build(window, cx))
                            .on_click(cx.listener(|this, _, window, cx| this.new_task(window, cx))),
                    ),
            )
            .child(
                v_flex().id("session-list").flex_1().min_h_0().overflow_y_scroll().pt(px(4.)).gap(px(1.)).children(rows).when(empty, |list| {
                    list.child(div().px(px(12.)).py(px(8.)).text_size(app.font_meta).text_color(app.text_muted).child(t(cx, "No sessions.")))
                }),
            )
    }

    fn tab_strip(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.tabs.iter().enumerate().map(|(index, tab)| {
            let active = index == self.active;
            let title = match &tab.thread_id {
                Some(thread) => self.title_of(thread, cx),
                None => t(cx, "New task"),
            };
            let close = t(cx, "Close tab");
            let group = SharedString::from(format!("tab-{index}"));
            h_flex()
                .id(("tab", index))
                .group(group.clone())
                .relative()
                .h(px(43.))
                .max_w(px(240.))
                .min_w(px(56.))
                .px(px(12.))
                .gap(px(4.))
                .cursor_pointer()
                .text_size(app.font_ui)
                .text_color(if active { app.text } else { app.tab_idle_ink })
                .child(
                    div()
                        .absolute()
                        .top(px(7.))
                        .bottom(px(6.))
                        .left(px(3.))
                        .right(px(3.))
                        .rounded(app.radius_md)
                        .when(active, |plate| plate.bg(app.tab_plate))
                        .when(!active, |plate| plate.group_hover(group.clone(), |style| style.bg(app.hover))),
                )
                .child(Icon::new(gpui_kit::assets::IconName::MessageSquare).size(px(15.)).flex_none())
                .child(div().min_w_0().truncate().when(active, |label| label.font_weight(FontWeight::MEDIUM)).child(title))
                .child(
                    div()
                        .id(("tab-close", index))
                        .size(px(18.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(app.radius_sm)
                        .text_color(app.text_muted)
                        .when(!active, |button| button.invisible().group_hover(group.clone(), |style| style.visible()))
                        .hover(|style| style.bg(app.hover).text_color(app.text))
                        .child(Icon::new(IconName::Close).size(px(12.)))
                        .tooltip(move |window, cx| Tooltip::new(close.clone()).build(window, cx))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(index, window, cx);
                        })),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.active = index;
                    cx.notify();
                }))
        });
        let new_task = t(cx, "New task");
        // The strip has no closing hairline: the selected tab's plate carries the selection (04-workspace-tabs.css).
        h_flex().h(px(PANEL_BAND)).flex_none().pl(px(4.)).bg(app.sheet).children(tabs).child(
            div()
                .id("tab-new")
                .w(px(30.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(
                    div()
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(app.radius_md)
                        .text_color(app.text_soft)
                        .hover(|style| style.bg(app.hover).text_color(app.text))
                        .child(Icon::new(IconName::Plus).size(px(16.))),
                )
                .tooltip(move |window, cx| Tooltip::new(new_task.clone()).build(window, cx))
                .on_click(cx.listener(|this, _, window, cx| this.new_task(window, cx))),
        )
    }

    /// The core link's state (ConnectionStatusBanner.tsx): hidden while ready.
    fn banner(&self, app: &AppTheme, cx: &App) -> Option<impl IntoElement> {
        let (spinning, title, detail) = match &self.status {
            LinkStatus::Ready => return self.notice.clone().map(|notice| (false, notice, None)).map(|(s, t, d)| banner_pill(app, s, t, d)),
            LinkStatus::Connecting => (true, t(cx, "Connecting…"), None),
            LinkStatus::Reconnecting { attempt } => {
                let attempt = (*attempt as i64).max(1);
                (true, t_with(cx, "Reconnecting (attempt {{attempt}})", &[("attempt", coy_i18n::Arg::Int(attempt))]), Some(t(cx, "Trying now…")))
            }
            LinkStatus::Closed { reason } => (false, t(cx, "Connection lost"), Some(SharedString::from(reason.clone()))),
        };
        Some(banner_pill(app, spinning, title, detail))
    }

    fn conversation(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = &self.tabs[self.active];
        let transcript = tab.transcript.clone().filter(|view| !view.read(cx).is_empty());
        let empty_line = t(cx, "Start a fresh chat");
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .child(match transcript {
                Some(view) => div().flex_1().min_h_0().w_full().child(view).into_any_element(),
                None => v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .text_size(app.font_body)
                    .text_color(app.text_muted)
                    .child(empty_line)
                    .into_any_element(),
            })
            .children(self.banner(app, cx).map(|banner| div().absolute().top(px(12.)).left_0().right_0().flex().justify_center().child(banner)))
    }
}

fn banner_pill(app: &AppTheme, spinning: bool, title: SharedString, detail: Option<SharedString>) -> Div {
    h_flex()
        .max_w(px(560.))
        .gap(px(10.))
        .px(px(14.))
        .py(px(8.))
        .rounded(app.radius_xl)
        .border_1()
        .border_color(app.border_muted)
        .bg(app.popup_bg)
        .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.24), offset: point(px(0.), px(8.)), blur_radius: px(20.), spread_radius: px(0.), inset: false }])
        .text_size(app.font_meta)
        .child(if spinning {
            Spinner::new().color(app.status_running).with_size(gpui_kit::component::Size::Small).into_any_element()
        } else {
            Icon::new(IconName::TriangleAlert).size(px(14.)).text_color(app.warning).into_any_element()
        })
        .child(
            v_flex()
                .min_w_0()
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(app.text).child(title))
                .when_some(detail, |copy, detail| copy.child(div().text_color(app.text_muted).child(detail))),
        )
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        v_flex().size_full().bg(app.window_band).text_color(app.text).text_size(app.font_ui).child(self.title_bar(&app)).child(
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .items_start()
                .child(self.rail(&app, cx))
                .child(self.side_panel(&app, cx))
                .child(v_flex().flex_1().min_w_0().h_full().bg(app.sheet).child(self.tab_strip(&app, cx)).child(self.conversation(&app, cx))),
        )
    }
}
