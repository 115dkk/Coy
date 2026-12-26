//! The pull requests of the folder, in the side panel: that of the branch which is checked out first, then those that wait for the person's
//! review, their own, and the others. A click opens one beside the conversation.
//!
//! The list is read when the view is shown, when another branch is checked out, and now and then while checks run, less often
//! beside a request that is shown, which tells it what it reads. What was known stays to be seen meanwhile.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, VirtualListScrollHandle, h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::super::document::{DocumentKey, Open};
use super::super::folder::Folder;
use super::super::fs::GitStatus;
use super::super::side::{AnySideView, LINE, SideView, band, band_button, menu_by_key, says};
use super::super::watch::{self, Known};
use super::follow::list_again;
use super::known::{About, Branch, Requests, requests};
use super::model::{Entry, Group, Health, State, grouped, is_cut, one_line};
use super::setup::{Ready, Setup};
use super::{form, when};
use crate::connection::Core;
use crate::fonts;
use crate::strings::{self, I18n, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};
use crate::working_mark::WorkingMark;

actions!(pulls, [MarkUp, MarkDown, OpenMarked, ShowMenu, GiveUp]);

/// The keys of the list, and those of the view around it.
const LIST: &str = "PullsList";
const VIEW: &str = "PullsView";
/// How tall a request is, which has two lines.
const PULL: f32 = 46.;
/// The line of a group, but for the first one: with room over it.
const HEADING: f32 = 36.;
/// How often it is looked whether the list is too old, while it is shown and checks run.
const AGAIN: Duration = Duration::from_secs(30);
/// A list that was read so long ago is read anew when it is shown.
const FRESH: Duration = Duration::from_secs(20);

pub fn make(folder: &Folder, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnySideView {
    static BOUND: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if BOUND.set(()).is_ok() {
        cx.bind_keys([
            KeyBinding::new("up", MarkUp, Some(LIST)),
            KeyBinding::new("down", MarkDown, Some(LIST)),
            KeyBinding::new("enter", OpenMarked, Some(LIST)),
            KeyBinding::new("menu", ShowMenu, Some(LIST)),
            KeyBinding::new("shift-f10", ShowMenu, Some(LIST)),
            KeyBinding::new("escape", GiveUp, Some(VIEW)),
        ]);
    }
    AnySideView::new(cx.new(|cx| PullsView::new(folder.clone(), core, window, cx)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    /// With how many requests it has.
    Group(Group, usize),
    /// By its place in `entries`.
    Pull(usize),
    /// GitHub has more than the core asks for.
    More,
}

struct PullsView {
    folder: Folder,
    core: Option<Core>,
    /// While it is shown.
    held: Option<Held>,
    repository: Known,
    /// What was asked about since it is shown.
    asked: Option<About>,
    requests: Entity<Requests>,
    setup: Entity<Setup>,
    entries: Vec<Entry>,
    rows: Vec<Row>,
    sizes: Rc<Vec<Size<Pixels>>>,
    /// The request that is marked, by its number.
    marked: Option<u64>,
    /// The one on which a mouse button was pressed, until the pointer leaves it: a tooltip would lie over its menu.
    pressed: Option<u64>,
    scroll: VirtualListScrollHandle,
    focus: FocusHandle,
    _hears: Vec<Subscription>,
}

struct Held {
    _repository: Entity<watch::Repository>,
    _hears: Subscription,
    _again: Task<()>,
}

impl PullsView {
    fn new(folder: Folder, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> PullsView {
        let (requests, focus) = (requests(&folder, cx), cx.focus_handle().tab_stop(true));
        let setup = cx.new(|cx| Setup::new(folder.clone(), core.clone(), cx));
        let hears = vec![
            cx.observe(&requests, |this, _, cx| this.lay_out(cx)),
            cx.observe(&setup, |_, _, cx| cx.notify()),
            cx.subscribe(&setup, |this, _, _: &Ready, cx| this.read(cx)),
            // Without a mark nobody would see that the list has the keys.
            cx.on_focus(&focus, window, |this, _, cx| {
                if this.marked_at().is_none() {
                    this.marked = this.entries.first().map(|entry| entry.number);
                    cx.notify();
                }
            }),
        ];
        PullsView {
            folder,
            core,
            held: None,
            repository: Known::Reading,
            asked: None,
            requests,
            setup,
            entries: Vec::new(),
            rows: Vec::new(),
            sizes: Rc::default(),
            marked: None,
            pressed: None,
            scroll: VirtualListScrollHandle::new(),
            focus,
            _hears: hears,
        }
    }

    /// What is asked about, while it is shown.
    fn about(&self) -> Option<About> {
        let Known::Status(status) = &self.repository else { return None };
        self.held.is_some().then(|| About::of(status))
    }

    /// Reads all of it.
    fn read(&mut self, cx: &mut Context<Self>) {
        if let Some(about) = self.about() {
            self.requests.update(cx, |requests, cx| requests.read(about, true, cx));
        }
    }

    /// The same for a press. While the same is being asked, a second one does nothing.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.about().is_some_and(|about| !self.requests.read(cx).waits_for(&about)) {
            self.read(cx);
        }
    }

    fn read_if_older(&mut self, than: Duration, cx: &mut Context<Self>) {
        if let Some(about) = self.about() {
            self.requests.update(cx, |requests, cx| requests.read_if_older(than, about, cx));
        }
    }

    /// Git says something, or for the first time.
    fn hear(&mut self, known: Known, cx: &mut Context<Self>) {
        self.repository = known;
        // Every branch is asked about once; the files that change meanwhile are nothing to GitHub.
        if self.about().is_some_and(|about| self.asked.as_ref() != Some(&about)) {
            self.asked = self.about();
            self.read_if_older(FRESH, cx);
        }
        self.lay_out(cx);
    }

    fn lay_out(&mut self, cx: &mut Context<Self>) {
        let requests = self.requests.read(cx);
        let status = if let Known::Status(status) = &self.repository { Some(&**status) } else { None };
        let here = requests.of(status).entry();
        let (mut rows, mut entries) = (Vec::new(), Vec::new());
        if let Some(lists) = requests.lists() {
            for (group, its) in grouped(&lists.categories, here) {
                rows.push(Row::Group(group, its.len()));
                for entry in its {
                    rows.push(Row::Pull(entries.len()));
                    entries.push(entry.clone());
                }
            }
            rows.extend(is_cut(&lists.categories).then_some(Row::More));
        }
        let missing = requests.refused() == Some(&super::gh::Refusal::NoGh);
        let height = |(at, row): (usize, &Row)| match row {
            Row::Pull(_) => PULL,
            Row::Group(..) if at > 0 => HEADING,
            _ => LINE,
        };
        let sizes = rows.iter().enumerate().map(|row| size(px(0.), px(height(row)))).collect();
        (self.sizes, self.rows, self.entries) = (Rc::new(sizes), rows, entries);
        let shown = self.held.is_some();
        self.setup.update(cx, |setup, cx| setup.shown(shown, missing, cx));
        cx.notify();
    }

    fn marked_at(&self) -> Option<usize> {
        let marked = self.marked?;
        self.rows.iter().position(|row| matches!(row, Row::Pull(at) if self.entries[*at].number == marked))
    }

    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(at) = step(&self.rows, self.marked_at(), down) else { return };
        if let Row::Pull(entry) = self.rows[at] {
            self.marked = Some(self.entries[entry].number);
        }
        // The heading over the first one is to be seen as well.
        self.scroll.scroll_to_item(if at == 1 { 0 } else { at }, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn open_marked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(number) = self.marked.filter(|_| self.marked_at().is_some()) {
            self.open(number, true, window, cx);
        }
    }

    fn menu_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.marked_at() else { return };
        self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        let (list, sizes) = (self.scroll.clone(), self.sizes.clone());
        menu_by_key(window, move || {
            let above = sizes.get(..at)?.iter().fold(px(0.), |sum, size| sum + size.height);
            Some((list.bounds(), list.bounds().top() + list.offset().y + above + sizes.get(at)?.height * 0.5))
        });
        cx.notify();
    }

    fn open(&self, number: u64, keep: bool, window: &mut Window, cx: &mut App) {
        let key = DocumentKey::Pull { number };
        super::super::open(&self.folder, if keep { Open::keep(key) } else { Open::glance(key) }, window, cx);
    }

    fn row(&self, at: usize, marked: Option<usize>, focused: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(at).copied() else { return Empty.into_any_element() };
        match row {
            Row::Group(group, count) => {
                let alone = !self.rows.iter().any(|row| matches!(row, Row::Group(other, _) if *other != group));
                let words = div().min_w_0().truncate().font_weight(fonts::LABEL).text_color(app.text_soft).child(t(cx, group.label(alone)));
                let count = (group != Group::Here).then(|| div().flex_none().text_color(app.text_muted).child(count.to_string()));
                let line = h_flex().w_full().h(px(LINE)).px(px(6.)).gap(px(6.)).text_size(app.font_meta).child(words).children(count);
                div().w_full().h_full().flex().flex_col().justify_end().child(line).into_any_element()
            }
            Row::Pull(entry) => self.pull_row(at, entry, marked == Some(at), focused, app, cx),
            Row::More => {
                let page = self.requests.read(cx).lists().map(|lists| format!("{}/pulls", lists.repo.url)).unwrap_or_default();
                h_flex().h(px(LINE)).px(px(6.)).child(widgets::link("more-pulls", t(cx, "The others are on GitHub"), page, app)).into_any_element()
            }
        }
    }

    fn pull_row(&self, at: usize, entry: usize, marked: bool, focused: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(entry) = self.entries.get(entry) else { return Empty.into_any_element() };
        let (number, state) = (entry.number, entry.state());
        let health = entry.checks.health();
        let quiet = state != State::Open;
        let time = when(&entry.updated_at, cx);
        // One that is open says so by being here.
        let stands = quiet.then(|| fact(t(cx, state.label())).counts(app.text_muted));
        let facts = [fact(format!("#{number}")), fact(one_line(&entry.head)).gives_way()].into_iter().chain(time.as_ref().map(|(time, _)| fact(time.clone())));
        let about = widgets::facts(stands.into_iter().chain(facts));
        let title = one_line(&entry.title);
        let spoken = [title.clone(), format!("#{number}"), t(cx, health.label()).to_string()];
        let spoken = strings::listed(&cx.global::<I18n>().0, spoken);
        let whole = SharedString::from([title.clone(), one_line(&entry.head), entry.author.clone()].join("\n"));
        let words = v_flex()
            .id("words")
            .flex_1()
            .min_w_0()
            .child(div().truncate().line_height(app.line_ui).text_color(if quiet { app.text_muted } else { app.row_title }).child(title))
            .child(widgets::quiet(about, app))
            .when(self.pressed != Some(number), |words| words.tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx)));
        h_flex()
            .id(("pull", at))
            .role(Role::ListBoxOption)
            .aria_label(spoken)
            .aria_selected(marked)
            .w_full()
            .h(px(PULL))
            .px(px(6.))
            .py(px(4.))
            .gap(px(8.))
            .items_start()
            .rounded(app.radius_md)
            .text_size(app.font_ui)
            .cursor_pointer()
            .when(marked, |line| line.bg(if focused { app.row_selected } else { app.row_hover }))
            .hover(|style| style.bg(app.row_hover))
            .child(div().h(app.line_ui).flex().items_center().flex_none().child(health_mark(("health", at), health, app, cx)))
            .child(words)
            .on_any_mouse_down(cx.listener(move |this, _, _, cx| {
                this.pressed = Some(number);
                cx.notify();
            }))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if !over && this.pressed.take_if(|pressed| *pressed == number).is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.marked = Some(number);
                    this.focus.focus(window, cx);
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.open(number, event.click_count() > 1, window, cx)))
            .context_menu(self.menu(number, entry.url.clone(), cx))
            .into_any_element()
    }

    fn menu(&self, number: u64, url: String, cx: &mut Context<Self>) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let this = cx.weak_entity();
        move |menu, _, cx| {
            let (this, page, copied) = (this.clone(), url.clone(), url.clone());
            menu.item(PopupMenuItem::new(t(cx, "Open")).on_click(move |_, window, cx| {
                let _ = this.update(cx, |this, cx| this.open(number, true, window, cx));
            }))
            .item(PopupMenuItem::new(t(cx, "Copy link")).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))))
            .item(PopupMenuItem::new(t(cx, "Open on GitHub")).on_click(move |event, window, cx| {
                super::super::page::follow(&page, event.modifiers().control, window, cx);
            }))
        }
    }

    /// The button for a new request, with the branch that it is for; nothing where the branch has one or can have none.
    fn offer(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let Known::Status(status) = &self.repository else { return None };
        let Branch::Free(over) = self.requests.read(cx).of(Some(status)) else { return None };
        let look = if over.is_some() { Look::Plain } else { Look::Primary };
        let (folder, branch) = (self.folder.clone(), status.branch.clone());
        let name = h_flex()
            .min_w_0()
            .gap(px(6.))
            .text_size(app.font_meta)
            .text_color(app.text_muted)
            .child(Icon::new(Lucide::GitBranch).size(px(13.)).flex_none())
            .child(div().min_w_0().truncate().child(one_line(&branch)));
        let button = widgets::button("new-pull", t(cx, "Create pull request"), look, true, app).role(Role::Button);
        let button = button.on_click(move |_, window, cx| form::start(&folder, &branch, window, cx));
        Some(v_flex().flex_none().w_full().px(px(6.)).pb(px(10.)).gap(px(6.)).child(name).child(h_flex().child(button)))
    }

    /// What there is in place of the list, and what can be done about it.
    fn instead(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let loading = |words: &str, cx: &App| {
            let line = h_flex().px(px(6.)).py(px(12.)).gap(px(8.)).text_size(app.font_ui).text_color(app.text_muted);
            line.child(WorkingMark::new(app.status_running)).child(t(cx, words)).into_any_element()
        };
        if self.core.is_none() {
            return Some(says(t(cx, "Not connected"), None, app).into_any_element());
        }
        match &self.repository {
            Known::Reading => return Some(loading("Loading…", cx)),
            Known::None => return Some(says(t(cx, "This folder belongs to no repository on GitHub."), None, app).into_any_element()),
            Known::Failed(trouble) => return Some(says(trouble.words(cx), None, app).into_any_element()),
            Known::Status(_) => {}
        }
        let requests = self.requests.read(cx);
        if requests.lists().is_some() {
            return None;
        }
        match requests.refused().cloned() {
            Some(refusal) if refusal.is_of_setup() => Some(self.setup.update(cx, |setup, cx| setup.draw(&refusal, app, cx).into_any_element())),
            Some(refusal) if !requests.is_reading() => {
                let (words, detail) = refusal.words(cx);
                let again = widgets::button("read-again", t(cx, "Try again"), Look::Primary, true, app).role(Role::Button);
                let again = again.on_click(cx.listener(|this, _, _, cx| this.read(cx))).into_any_element();
                let detail = detail.map(|detail| div().px(px(6.)).child(widgets::muted(detail, app)));
                Some(v_flex().w_full().child(says(words, Some(again), app)).children(detail).into_any_element())
            }
            _ => Some(loading("Loading pull requests…", cx)),
        }
    }
}

/// The row above or below the marked one that has a request; the first or the last one when none is marked. At the ends it stays.
fn step(rows: &[Row], from: Option<usize>, down: bool) -> Option<usize> {
    let is_pull = |at: &usize| matches!(rows[*at], Row::Pull(_));
    match from {
        None if down => (0..rows.len()).find(is_pull),
        None => (0..rows.len()).rev().find(is_pull),
        Some(from) if down => (from + 1..rows.len()).find(is_pull).or(Some(from)),
        Some(from) => (0..from).rev().find(is_pull).or(Some(from)),
    }
}

/// How it stands with the checks, as a picture that its tooltip names.
pub(super) fn health_mark(id: impl Into<ElementId>, health: Health, app: &AppTheme, cx: &App) -> Stateful<Div> {
    let (icon, ink): (Icon, _) = match health {
        Health::Passed => (IconName::CircleCheck.into(), app.success),
        Health::Running => (Lucide::Clock.into(), app.warning),
        Health::Failed => (IconName::CircleX.into(), app.danger),
        Health::None => (Lucide::CircleDashed.into(), app.icon_muted),
    };
    let label = t(cx, health.label());
    div().id(id).flex_none().child(icon.size(px(15.)).text_color(ink)).tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
}

impl Focusable for PullsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SideView for PullsView {
    fn shown(&mut self, shown: bool, _: &mut Window, cx: &mut Context<Self>) {
        if !shown {
            (self.held, self.asked) = (None, None);
            self.setup.update(cx, |setup, cx| setup.shown(false, false, cx));
            return;
        }
        let repository = watch::repository(&self.folder, cx);
        let hears = cx.observe(&repository, |this, repository, cx| {
            let known = repository.read(cx).known().clone();
            this.hear(known, cx);
        });
        let again = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(AGAIN).await;
                let read = this.update(cx, |this: &mut Self, cx| {
                    if this.entries.iter().any(|entry| entry.checks.pending > 0) {
                        let beside = this.requests.read(cx).has_beside();
                        this.read_if_older(list_again(beside), cx);
                    }
                });
                if read.is_err() {
                    return;
                }
            }
        });
        let known = repository.read(cx).known().clone();
        self.held = Some(Held { _repository: repository, _hears: hears, _again: again });
        self.hear(known, cx);
    }

    fn set_core(&mut self, core: Option<Core>, _: &mut Window, cx: &mut Context<Self>) {
        self.core = core.clone();
        self.setup.update(cx, |setup, cx| setup.set_core(core, cx));
        if self.core.is_some() {
            self.read(cx);
        }
        cx.notify();
    }
}

impl Render for PullsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let title = t(cx, "Pull requests");
        let frame = v_flex().size_full().pb(px(8.)).key_context(VIEW).on_action(cx.listener(|this, _: &GiveUp, _, cx| {
            if !this.setup.update(cx, |setup, cx| setup.cancel(cx)) {
                cx.propagate();
            }
        }));
        let requests = self.requests.read(cx);
        let (reading, refused) = (requests.is_reading(), requests.refused().cloned());
        // Also while the list cannot come: what was in its way may be gone, as when somebody has added a remote.
        let reload = (self.core.is_some() && matches!(self.repository, Known::Status(_))).then(|| {
            let reload = band_button("reload-pulls", Lucide::RefreshCw, t(cx, "Refresh"), &app).when(reading, |button| button.opacity(0.5));
            reload.on_click(cx.listener(|this, _, _, cx| this.refresh(cx))).into_any_element()
        });
        if let Some(instead) = self.instead(&app, cx) {
            return frame.track_focus(&self.focus).child(band(title, reload, &app)).child(instead);
        }
        let stale = refused.map(|refusal| div().flex_none().w_full().pb(px(8.)).child(widgets::warning_notice(refusal.words(cx).0, &app)));
        let frame = frame.child(band(title, reload, &app)).children(stale).children(self.offer(&app, cx));
        if self.rows.is_empty() {
            return frame.track_focus(&self.focus).child(div().px(px(6.)).child(widgets::muted(t(cx, "No open pull requests"), &app)));
        }
        let theme = app.clone();
        let focused = self.focus.is_focused(window);
        let list = v_virtual_list(cx.entity(), "pulls", self.sizes.clone(), move |this, range: Range<usize>, _, cx| {
            let marked = this.marked_at();
            range.map(|at| this.row(at, marked, focused, &theme, cx)).collect::<Vec<_>>()
        });
        let list = div()
            .id("pulls-list")
            .role(Role::ListBox)
            .aria_label(t(cx, "Pull requests"))
            .flex_1()
            .min_h_0()
            .w_full()
            .key_context(LIST)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &MarkUp, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &MarkDown, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &OpenMarked, window, cx| this.open_marked(window, cx)))
            .on_action(cx.listener(|this, _: &ShowMenu, window, cx| this.menu_by_key(window, cx)))
            .child(list.track_scroll(&self.scroll));
        frame.child(list)
    }
}

/// So old may be what the view of the changes knows of the requests: it is not there for them.
const OLD: Duration = Duration::from_secs(5 * 60);

/// Has GitHub asked for the request of the branch that is checked out, for [`beside_changes`]. A folder whose remote is another place is none of
/// its business.
pub fn look_beside_changes(folder: &Folder, status: &GitStatus, cx: &mut App) {
    let host = status.remote_url.split("://").last().unwrap_or_default().split(['/', ':']).next().unwrap_or_default().to_lowercase();
    if host.contains("github") && !status.detached && !status.unborn {
        requests(folder, cx).update(cx, |requests, cx| requests.read_if_older(OLD, About::of(status), cx));
    }
}

/// What the view of the changes says of the requests of the branch: the one that it has, or the button for a new one.
pub fn beside_changes(folder: &Folder, status: &GitStatus, app: &AppTheme, cx: &mut App) -> Option<AnyElement> {
    let requests = requests(folder, cx);
    let (label, number) = match requests.read(cx).of(Some(status)) {
        Branch::Has(entry) => (t_with(cx, "Pull Request #{{number}}", &[("number", Arg::Str(&entry.number.to_string()))]), Some(entry.number)),
        Branch::Free(_) => (t(cx, "Create pull request"), None),
        _ => return None,
    };
    let (folder, branch) = (folder.clone(), status.branch.clone());
    let icon = if number.is_some() { Lucide::GitPullRequest } else { Lucide::GitPullRequestCreate };
    let button = band_button("pull-of-branch", icon, label, app).on_click(move |_, window, cx| match number {
        Some(number) => super::super::open(&folder, Open::keep(DocumentKey::Pull { number }), window, cx),
        None => form::start(&folder, &branch, window, cx),
    });
    Some(button.into_any_element())
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn the_keys_go_from_request_to_request() {
        let rows = [Row::Group(Group::Here, 1), Row::Pull(0), Row::Group(Group::Rest, 2), Row::Pull(1), Row::Pull(2), Row::More];
        assert_eq!([step(&rows, None, true), step(&rows, None, false)], [Some(1), Some(4)]);
        assert_eq!([step(&rows, Some(1), true), step(&rows, Some(3), false)], [Some(3), Some(1)], "over a heading");
        assert_eq!([step(&rows, Some(4), true), step(&rows, Some(1), false)], [Some(4), Some(1)], "the ends");
        assert_eq!(step(&[], None, true), None);
    }
}
