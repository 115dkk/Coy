//! What changed in the folder, in the side panel: the branch with the way to the remote, the message of a commit, and below them one list of
//! the conflicts, what is staged, what is not, the new files, the stashes and the last commits. A click opens a diff beside the conversation.
//!
//! - `model.rs` says which lines there are and what they say, without a window.
//! - `git.rs` does what is done, call by call, and knows why it was not.
//! - `staged.rs` stages again what a stash brings back unstaged.
//! - `branches.rs` is the list behind the name of the branch.
//! - `take_over.rs` brings the work of a task with a folder of its own into the project.
//!
//! What Git says comes from the watch of the folder. After something that was done here it is asked for at once, for the watch hears of it a
//! second later. One thing is done at a time: Git locks its index, and a person sees what follows from what.
//!
//! The list changes while somebody looks at it, for agents work in the same folder. What a button, a menu or a question is about is kept by
//! its name and not by its place.

use std::collections::BTreeSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, Size as KitSize, VirtualListScrollHandle, h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::json;

use super::became::Became;
use super::diff::conflicts;
use super::document::{DiffOf, DocumentKey, Open};
use super::folder::{FilePath, Folder};
use super::fs::{Content, Disk, GitFile, GitStatus, Trouble};
use super::side::{AnySideView, LINE, SideView, band, menu_by_key, reachable, says, small_button, trouble};
use super::watch::{self, Known};
use super::{BenchPrefs, DraggedFile, ForPrompt, to_prompt};
use crate::confirm::{self, Choice, Question};
use crate::connection::Core;
use crate::fonts;
use crate::strings::{self, I18n, LocalTime, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};
use crate::working_mark::WorkingMark;
use branches::{BranchEvent, BranchList};
use git::{Act, Git, Refusal, Which};
use model::{Commit, Group, Log, Offer, PAGE, Parts, Row, RowId, Stash, ThisStash};

pub mod branches;
pub mod git;
pub mod model;
mod staged;
mod take_over;

/// What an entry of a menu does to the view.
type Does = Rc<dyn Fn(&mut ChangesView, &mut Window, &mut Context<ChangesView>)>;
/// What is done with a file of a group, at its place in the list as it is then.
type OnFile = fn(&mut ChangesView, Group, usize, &mut Window, &mut Context<ChangesView>);

actions!(
    changes,
    [
        MarkUp,
        MarkDown,
        /// Opens or closes the marked group, keeps the diff of the marked file, or applies the marked stash.
        Take,
        /// Stages the marked file or group, or takes it out of what is staged.
        TurnStage,
        /// Asks to discard the marked file or group, or to delete the marked stash.
        DiscardMarked,
        /// Opens the menu of the marked line.
        ShowMenu
    ]
);

/// How tall the line of a commit is, which has two.
const COMMIT: f32 = 44.;
/// The keys of the list.
const LIST: &str = "ChangesList";
/// The message is kept when nothing was typed for so long, or it would be written with every key.
const PAUSE: Duration = Duration::from_millis(300);

pub fn make(folder: &Folder, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnySideView {
    bind(cx);
    AnySideView::new(cx.new(|cx| ChangesView::new(folder.clone(), core, window, cx)))
}

/// The keys that hold in the list alone, so they are in no table.
fn bind(cx: &mut App) {
    static BOUND: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if BOUND.set(()).is_ok() {
        cx.bind_keys([
            KeyBinding::new("up", MarkUp, Some(LIST)),
            KeyBinding::new("down", MarkDown, Some(LIST)),
            KeyBinding::new("enter", Take, Some(LIST)),
            KeyBinding::new("space", TurnStage, Some(LIST)),
            KeyBinding::new("delete", DiscardMarked, Some(LIST)),
            KeyBinding::new("menu", ShowMenu, Some(LIST)),
            KeyBinding::new("shift-f10", ShowMenu, Some(LIST)),
        ]);
        cx.bind_keys(branches::keys());
    }
}

/// Something that is under way.
struct Doing {
    words: &'static str,
    far: bool,
    _task: Task<()>,
}

struct ChangesView {
    folder: Folder,
    core: Option<Core>,
    /// While it is shown.
    held: Option<(Entity<watch::Repository>, Subscription)>,
    known: Known,
    /// There is no Git on this computer: the core says of every folder then that it is no repository.
    without_git: bool,
    stashes: Option<Vec<Stash>>,
    log: Option<Log>,
    all_branches: bool,
    closed: BTreeSet<Group>,
    rows: Vec<Row>,
    sizes: Rc<Vec<Size<Pixels>>>,
    marked: Option<RowId>,
    /// What is marked when the marked file has left its group, so that the keys go on from where they were.
    marked_next: Option<RowId>,
    /// The row on which a mouse button was pressed, until the pointer leaves it: a tooltip would lie over its menu.
    pressed: Option<Row>,
    scroll: VirtualListScrollHandle,
    message: Entity<TextareaState>,
    keeping: Option<Task<()>>,
    /// Whether what is unsaved would be in the commit at all.
    asking: Option<Task<()>>,
    branches: Entity<BranchList>,
    doing: Option<Doing>,
    trouble: Option<Refusal>,
    /// Whose name stands at the commits, when Git asks for it: the name and the address.
    who: Option<Who>,
    /// The folder is that of a task, whose work goes into the project from here.
    over: Option<take_over::TakeOver>,
    reading: Option<Task<()>>,
    reading_stashes: Option<Task<()>>,
    reading_log: Option<Task<()>>,
    focus: FocusHandle,
    _hears: Vec<Subscription>,
}

impl ChangesView {
    fn new(folder: Folder, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> ChangesView {
        let hint = t(cx, "What changed? Ctrl+Enter commits.");
        let kept = BenchPrefs::get(cx).commit_messages.get(folder.path()).cloned().unwrap_or_default();
        let message = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx).auto_grow(2, 8).placeholder(hint);
            field.set_value(kept, window, cx);
            field
        });
        let branches = cx.new(|cx| BranchList::new(folder.clone(), core.clone(), window, cx));
        let focus = cx.focus_handle().tab_stop(true);
        let pulls = super::pulls::known::requests(&folder, cx);
        let hears = vec![
            cx.subscribe_in(&message, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.keeping = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(PAUSE).await;
                        let _ = this.update(cx, |this, cx| this.keep_message(cx));
                    }));
                    cx.notify();
                }
                InputEvent::PressEnter { secondary: true, .. } => this.commit(false, window, cx),
                InputEvent::Blur => this.keep_message(cx),
                _ => {}
            }),
            cx.subscribe_in(&branches, window, |this, _, event: &BranchEvent, window, cx| match event {
                BranchEvent::Do(act) => this.act(act.clone(), window, cx),
                BranchEvent::Closed => this.focus.focus(window, cx),
            }),
            cx.observe(&branches, |_, _, cx| cx.notify()),
            // The button at the top leads to the pull request of the branch, or opens a new one.
            cx.observe(&pulls, |_, _, cx| cx.notify()),
            // What was typed in the last moment before the window or the program ends.
            cx.on_release(Self::keep_message),
            cx.on_app_quit(|this, cx| {
                this.keep_message(cx);
                std::future::ready(())
            }),
            // Without a mark nobody would see that the list has the keys.
            cx.on_focus(&focus, window, |this, _, cx| {
                if this.marked_at().is_none() {
                    this.marked = model::step(&this.rows, None, true).and_then(|at| this.row_id(at));
                    cx.notify();
                }
            }),
        ];
        let over = take_over::TakeOver::of(&folder);
        ChangesView {
            folder,
            core,
            held: None,
            known: Known::Reading,
            without_git: false,
            stashes: None,
            log: None,
            all_branches: false,
            closed: [Group::Stashes, Group::History].into(),
            rows: Vec::new(),
            sizes: Rc::default(),
            marked: None,
            marked_next: None,
            pressed: None,
            scroll: VirtualListScrollHandle::new(),
            message,
            keeping: None,
            asking: None,
            branches,
            doing: None,
            trouble: None,
            who: None,
            over,
            reading: None,
            reading_stashes: None,
            reading_log: None,
            focus,
            _hears: hears,
        }
    }

    fn status(&self) -> Option<&Arc<GitStatus>> {
        if let Known::Status(status) = &self.known { Some(status) } else { None }
    }

    fn git(&self) -> Option<Git> {
        Some(Git::new(self.core.clone()?, self.folder.clone()))
    }

    /// Git says something else, or for the first time.
    fn hear(&mut self, known: Known, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.known, known);
        let head = |known: &Known| match known {
            // A commit takes files out of the list, wherever it was made.
            Known::Status(status) => Some((status.branch.clone(), status.ahead, status.behind, status.unborn, status.files.len())),
            _ => None,
        };
        let (was, is) = (head(&before), head(&self.known));
        let moved = match (&was, &is) {
            (Some(was), Some(is)) => (&was.0, was.1, was.2, was.3) != (&is.0, is.1, is.2, is.3) || is.4 < was.4,
            (was, is) => was.is_some() != is.is_some(),
        };
        match &self.known {
            Known::None => self.look_for_git(cx),
            Known::Status(status) => {
                self.without_git = false;
                // They can be resolved in the diff or by another program, and then this is no longer true.
                if self.trouble.as_ref().is_some_and(Refusal::is_of_conflicts) && !status.files.iter().any(|file| file.conflicted) {
                    self.trouble = None;
                }
            }
            _ => {}
        }
        if let Some(status) = self.status().filter(|_| self.held.is_some()).cloned() {
            super::pulls::look_beside_changes(&self.folder, &status, cx);
        }
        if moved || self.stashes.is_none() {
            self.read_stashes(cx);
        }
        if moved && !self.closed.contains(&Group::History) {
            self.read_log(false, cx);
        }
        self.read_brought(cx);
        self.lay_out(cx);
    }

    fn look_for_git(&mut self, cx: &mut Context<Self>) {
        let Some(git) = self.git() else { return };
        let asking = git.ask("git/cliStatus", json!({}));
        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = asking.await;
            let _ = this.update(cx, |this, cx| {
                this.without_git = answer.is_ok_and(|answer| answer["installed"] == false);
                cx.notify();
            });
        }));
    }

    fn read_stashes(&mut self, cx: &mut Context<Self>) {
        let (Some(git), true) = (self.git(), self.status().is_some()) else { return };
        let asking = git.ask("git/stashList", json!({}));
        self.reading_stashes = Some(cx.spawn(async move |this, cx| {
            let Ok(stashes) = asking.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.stashes = Some(serde_json::from_value(stashes).unwrap_or_default());
                this.lay_out(cx);
            });
        }));
    }

    /// Reads the commits anew, as many as there are now, or some more.
    fn read_log(&mut self, more: bool, cx: &mut Context<Self>) {
        let Some(git) = self.git() else { return };
        let had = self.log.as_ref().map_or(0, Log::next);
        let mut log = if more { self.log.clone().unwrap_or_default() } else { Log::default() };
        let wanted = if more { had + PAGE } else { had.max(PAGE) };
        let (all, seen) = (self.all_branches, log.shown(self.all_branches).count());
        self.reading_log = Some(cx.spawn(async move |this, cx| {
            let (mut parts, mut refused) = (0, None);
            while log.wants(wanted, seen, all, parts) {
                let skip = log.next();
                match git.ask("git/log", json!({ "skip": skip, "limit": PAGE })).await {
                    Ok(part) => {
                        let part = cx.background_spawn(async move { serde_json::from_value::<Vec<Commit>>(part).unwrap_or_default() }).await;
                        log.add(skip, part);
                        parts += 1;
                    }
                    Err(refusal) => {
                        refused = Some(refusal);
                        break;
                    }
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.reading_log = None;
                match refused {
                    None => this.log = Some(log),
                    // The view says by itself that there is no connection, and reads again when there is one.
                    Some(Refusal::Other(Trouble::Unreachable)) => {}
                    Some(refusal) => this.trouble = Some(refusal),
                }
                this.lay_out(cx);
            });
        }));
        cx.notify();
    }

    fn parts(&self) -> Option<Parts<'_>> {
        let status = self.status()?;
        Some(Parts { status, stashes: self.stashes.as_deref(), log: self.log.as_ref(), all_branches: self.all_branches, closed: &self.closed })
    }

    fn lay_out(&mut self, cx: &mut Context<Self>) {
        self.rows = self.parts().map(|parts| parts.rows()).unwrap_or_default();
        let height = |row: &Row| size(px(0.), px(if matches!(row, Row::Commit(_)) { COMMIT } else { LINE }));
        self.sizes = Rc::new(self.rows.iter().map(height).collect());
        if self.marked_next.is_some() && self.marked_at().is_none() {
            self.marked = self.marked_next.take();
        }
        cx.notify();
    }

    fn marked_at(&self) -> Option<usize> {
        let (parts, marked) = (self.parts()?, self.marked.as_ref()?);
        self.rows.iter().position(|row| parts.id(*row).as_ref() == Some(marked))
    }

    fn row_id(&self, at: usize) -> Option<RowId> {
        self.parts()?.id(*self.rows.get(at)?)
    }

    fn step(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = model::step(&self.rows, self.marked_at(), down) else { return };
        self.marked = self.row_id(at);
        self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        // As with a click, one looks at what one comes past.
        if let Row::File(..) | Row::Commit(_) | Row::Stash(_) = self.rows[at] {
            self.open_row(self.rows[at], false, window, cx);
        }
        cx.notify();
    }

    fn take_marked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.marked_at() else { return };
        match self.rows[at] {
            Row::Group(group, _) => self.turn_group(group, cx),
            Row::More => self.read_log(true, cx),
            row => self.open_row(row, true, window, cx),
        }
    }

    fn turn_marked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.marked_at() else { return };
        match self.rows[at] {
            Row::File(group, file) => {
                self.marked_next = model::beside(&self.rows, at).and_then(|at| self.row_id(at));
                self.turn_file(group, file, window, cx);
            }
            Row::Group(group @ (Group::Staged | Group::Changes | Group::New), _) => self.turn_files(group, window, cx),
            _ => {}
        }
    }

    fn discard_marked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.marked_at() else { return };
        match self.rows[at] {
            Row::File(Group::Changes | Group::New, file) => {
                self.marked_next = model::beside(&self.rows, at).and_then(|at| self.row_id(at));
                self.discard(vec![file], false, window, cx);
            }
            Row::Group(group @ (Group::Changes | Group::New), _) => self.discard_group(group, window, cx),
            Row::Stash(at) => {
                if let Some(stash) = self.stashes.as_ref().and_then(|stashes| ThisStash::of(stashes, at)) {
                    self.drop_stash(stash, window, cx);
                }
            }
            _ => {}
        }
    }

    /// Opens the menu of the marked line, as a press on it with the right button does.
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

    fn turn_group(&mut self, group: Group, cx: &mut Context<Self>) {
        if !self.closed.remove(&group) {
            self.closed.insert(group);
        } else if group == Group::History {
            self.read_log(false, cx);
        } else if group == Group::Stashes {
            // Nobody tells of one that another program made.
            self.read_stashes(cx);
        }
        self.lay_out(cx);
    }

    fn path_of(&self, file: &GitFile, cx: &App) -> FilePath {
        match &self.held {
            Some((repository, _)) => repository.read(cx).path(&file.path),
            None => FilePath::new(&self.folder, &file.path),
        }
    }

    fn file(&self, at: usize) -> Option<&GitFile> {
        self.status()?.files.get(at)
    }

    /// What the diff of a line is of.
    fn diff_of(&self, row: Row, cx: &App) -> Option<DiffOf> {
        match row {
            Row::File(group, at) => self.file(at).map(|file| DiffOf::File { path: self.path_of(file, cx), staged: group == Group::Staged }),
            Row::Commit(at) => self.log.as_ref().and_then(|log| Some(DiffOf::Commit { hash: log.commits().get(at)?.hash.clone().into() })),
            Row::Stash(at) => ThisStash::of(self.stashes.as_ref()?, at).map(|stash| DiffOf::Stash { stash }),
            _ => None,
        }
    }

    fn open_row(&self, row: Row, keep: bool, window: &mut Window, cx: &mut App) {
        if let Some(of) = self.diff_of(row, cx) {
            self.open_diff(of, keep, window, cx);
        }
    }

    fn open_diff(&self, of: DiffOf, keep: bool, window: &mut Window, cx: &mut App) {
        let key = DocumentKey::Diff { of };
        super::open(&self.folder, if keep { Open::keep(key) } else { Open::glance(key) }, window, cx);
    }

    fn open_all(&self, staged: bool, window: &mut Window, cx: &mut App) {
        super::open(&self.folder, Open::keep(DocumentKey::Diff { of: DiffOf::All { staged } }), window, cx);
    }

    /// Does it, and says why when it was not done.
    fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some((git, core)) = self.git().zip(self.core.clone()).filter(|_| self.doing.is_none()) else { return };
        let disk = Disk::new(core, self.folder.clone());
        let had_conflicts = self.status().is_some_and(|status| status.files.iter().any(|file| file.conflicted));
        (self.trouble, self.who) = (None, None);
        let (words, far) = (act.doing(), act.is_far());
        let doing = git.act(act.clone());
        let task = cx.spawn_in(window, async move |this, cx| {
            let outcome = doing.await;
            let status = disk.git_status().await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.doing = None;
                let conflicts = status.as_ref().is_ok_and(|status| status.files.iter().any(|file| file.conflicted));
                if let Ok(status) = status
                    && status.repository
                {
                    this.hear(Known::Status(Arc::new(status)), cx);
                }
                // What was typed since then is of the next commit, or a second thought on this one.
                let committed = act.committed(outcome.done).is_some() && outcome.refused.is_none();
                if act.committed(outcome.done).is_some_and(|message| this.typed(cx) == message) {
                    this.message.update(cx, |message, cx| message.set_value("", window, cx));
                    this.keep_message(cx);
                }
                let refused = match outcome.refused {
                    // Git has another word for it than those that are known here.
                    Some(Refusal::Other(Trouble::Git(_))) if conflicts && !had_conflicts => {
                        Some(if matches!(act, Act::StashApply(_)) { Refusal::StashConflicts } else { Refusal::Conflicts })
                    }
                    refused => refused,
                };
                match refused {
                    None => this.done(&act, cx),
                    Some(refusal) => this.refuse(act, refusal, window, cx),
                }
                if !this.closed.contains(&Group::History) {
                    this.read_log(false, cx);
                }
                this.read_stashes(cx);
                this.go_on_over(committed, window, cx);
                cx.notify();
            });
        });
        self.doing = Some(Doing { words, far, _task: task });
        cx.notify();
    }

    fn done(&mut self, act: &Act, cx: &mut Context<Self>) {
        // What was put away is to be found again.
        if matches!(act, Act::Stash(_) | Act::Switch { stash: true, .. }) {
            self.closed.remove(&Group::Stashes);
            self.lay_out(cx);
        }
    }

    fn refuse(&mut self, act: Act, refusal: Refusal, window: &mut Window, cx: &mut Context<Self>) {
        match (act, refusal) {
            // A branch from here has the same commit, so what is changed goes along, as with Git itself.
            (Act::NewBranch { name, at: None, carry: false }, Refusal::Dirty(_)) => self.act(Act::NewBranch { name, at: None, carry: true }, window, cx),
            (Act::NewBranch { name, at, carry: false }, Refusal::Dirty(files)) => {
                let about = "These changes are not committed. They can move to the new branch with you.";
                self.ask_about(files, about, "Take them along", Act::NewBranch { name, at, carry: true }, window, cx);
            }
            (Act::Switch { branch, remote, stash: false }, Refusal::Dirty(files)) => {
                let about = "These changes are not committed, so the branch cannot be switched. They can be kept in a stash, including new files.";
                self.ask_about(files, about, "Stash and switch", Act::Switch { branch, remote, stash: true }, window, cx);
            }
            (Act::DeleteBranch { branch, force: false }, Refusal::Unmerged) => {
                let title = t_with(cx, "Delete \"{{branch}}\" and its commits?", &[("branch", Arg::Str(&branch))]);
                let about = Refusal::Unmerged.words(cx).0;
                self.ask_first(title, about, "Delete anyway", Act::DeleteBranch { branch, force: true }, window, cx);
            }
            (act, Refusal::WhoAreYou) => {
                let fields = ["Name", "Email address"].map(|hint| {
                    let hint = t(cx, hint);
                    cx.new(|cx| InputState::new(window, cx).placeholder(hint))
                });
                let hears = fields.each_ref().map(|field| {
                    cx.subscribe_in(field, window, |this, _, event: &InputEvent, window, cx| match event {
                        InputEvent::PressEnter { .. } => this.introduce(window, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    })
                });
                self.who = Some(Who { fields, act, _hears: hears });
                self.trouble = Some(Refusal::WhoAreYou);
            }
            (_, refusal) => {
                // It says that the changes are there, so there they are to be seen.
                if refusal == Refusal::LeftInStash {
                    self.closed.remove(&Group::Stashes);
                    self.lay_out(cx);
                }
                self.trouble = Some(refusal);
            }
        }
    }

    fn ask_about(&mut self, files: Vec<String>, about: &str, way: &str, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        const NAMED: usize = 8;
        let more = move |cx: &mut App| {
            let app = AppTheme::global(cx).clone();
            let rest = files.len().saturating_sub(NAMED);
            let rest = (rest > 0).then(|| t_with(cx, "and {{n}} more", &[("n", Arg::Int(rest as i64))]));
            let line = |words: SharedString| div().w_full().truncate().text_size(app.font_meta).line_height(app.line_ui).text_color(app.text_soft).child(words);
            v_flex().w_full().children(files.iter().take(NAMED).map(|file| line(file.clone().into()))).children(rest.map(line)).into_any_element()
        };
        let choice = Choice {
            title: t(cx, "There are uncommitted changes"),
            about: t(cx, about),
            more: Some(Rc::new(more)),
            ways: vec![(t(cx, way), ButtonVariant::Primary)],
        };
        let this = cx.weak_entity();
        confirm::ask_which(choice, window, cx, move |_, window, cx| {
            let _ = this.update(cx, |this, cx| this.act(act, window, cx));
        });
    }

    fn ask_then(&mut self, title: &str, about: SharedString, way: &str, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_first(t(cx, title), about, way, act, window, cx);
    }

    fn ask_first(&mut self, title: SharedString, about: SharedString, way: &str, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let look = if act.loses() { ButtonVariant::Danger } else { ButtonVariant::Primary };
        let this = cx.weak_entity();
        confirm::ask(Question { title, about, confirm: t(cx, way), look }, window, cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| this.act(act, window, cx));
        });
    }

    fn typed(&self, cx: &App) -> String {
        self.message.read(cx).value().trim().to_owned()
    }

    /// The message outlives the window, for somebody thought about it.
    fn keep_message(&mut self, cx: &mut App) {
        self.keeping = None;
        let typed = self.message.read(cx).value().to_string();
        let kept = BenchPrefs::get(cx).commit_messages.get(self.folder.path());
        if kept.map_or("", String::as_str) != typed {
            let folder = self.folder.path().to_owned();
            BenchPrefs::update(cx, |prefs| match typed.trim().is_empty() {
                true => drop(prefs.commit_messages.remove(&folder)),
                false => drop(prefs.commit_messages.insert(folder, typed)),
            });
        }
    }

    fn commit(&mut self, push: bool, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.typed(cx);
        let Some(status) = self.status() else { return };
        let all = match Offer::of(status, &message) {
            Offer::Staged => false,
            Offer::All => true,
            Offer::Not(_) => return,
        };
        self.make_commit(Act::Commit { message, all, push }, window, cx);
    }

    /// Commits, after a question when everything is meant and some of it is only in an editor yet.
    fn make_commit(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let everything = matches!(act, Act::Commit { all: true, .. });
        let unsaved: Vec<_> = super::unsaved_files(&self.folder, cx).into_iter().filter(|path| everything && !path.is_elsewhere()).collect();
        let Some(core) = self.core.clone().filter(|_| !unsaved.is_empty()) else { return self.act(act, window, cx) };
        // A file that Git ignores would not be in the commit either way.
        let disk = Disk::new(core, self.folder.clone());
        let ignored = disk.ignored(&FilePath::new(&self.folder, ""), unsaved.iter().map(|path| path.as_str().to_owned()).collect());
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let ignored = ignored.await.unwrap_or_default();
            let unsaved = unsaved.into_iter().filter(|path| !ignored.contains(path.as_str())).collect();
            let _ = this.update_in(cx, |this, window, cx| {
                this.asking = None;
                this.commit_without(unsaved, act, window, cx);
            });
        }));
    }

    /// Asks about what is only in an editor yet, unless that is nothing.
    fn commit_without(&mut self, unsaved: Vec<FilePath>, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let about = match &unsaved[..] {
            [] => return self.act(act, window, cx),
            [path] => t_with(cx, "{{name}} has unsaved changes, which would not be in the commit.", &[("name", Arg::Str(path.name()))]),
            many => t_with(cx, "{{count}} files have unsaved changes, which would not be in the commit.", &[("count", Arg::Int(many.len() as i64))]),
        };
        let choice = Choice {
            title: t(cx, "Save your changes first?"),
            about,
            more: None,
            ways: vec![(t(cx, "Commit without them"), ButtonVariant::Default), (t(cx, "Save and commit"), ButtonVariant::Primary)],
        };
        let this = cx.weak_entity();
        confirm::ask_which(choice, window, cx, move |way, window, cx| {
            let _ = this.update(cx, |this, cx| if way == 0 { this.act(act, window, cx) } else { this.save_and_commit(unsaved, act, window, cx) });
        });
    }

    fn save_and_commit(&mut self, unsaved: Vec<FilePath>, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        if self.doing.is_some() {
            return;
        }
        let saving = super::save_files(&self.folder, &unsaved, window, cx);
        (self.trouble, self.who) = (None, None);
        let task = cx.spawn_in(window, async move |this, cx| {
            let saved = saving.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.doing = None;
                if saved {
                    this.act(act, window, cx);
                } else {
                    this.trouble = Some(Refusal::NotSaved);
                    cx.notify();
                }
            });
        });
        self.doing = Some(Doing { words: "Committing…", far: false, _task: task });
        cx.notify();
    }

    fn amend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let act = Act::Amend(self.typed(cx));
        let pushed = self.status().is_some_and(|status| status.upstream && status.ahead == 0);
        if !pushed {
            return self.act(act, window, cx);
        }
        let about = t(cx, "The last commit is already on the remote. If you change it here, the remote will refuse the next push until you pull.");
        self.ask_then("Amend the last commit?", about, "Amend", act, window, cx);
    }

    fn turn_file(&mut self, group: Group, file: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.file(file) else { return };
        if group == Group::Conflicts {
            return self.settle(file.clone(), window, cx);
        }
        let act = if group == Group::Staged { Act::Unstage(Which::staged([file])) } else { Act::Stage(Which::unstaged([file])) };
        self.act(act, window, cx);
    }

    fn turn_files(&mut self, group: Group, window: &mut Window, cx: &mut Context<Self>) {
        let Some(status) = self.status() else { return };
        let act = match group {
            Group::Staged => Act::Unstage(Which::All),
            // The core leaves some new files out of the list, and they are meant too.
            Group::New if status.untracked_omitted > 0 && Group::New.files(status).count() == status.files.len() => Act::Stage(Which::All),
            group => Act::Stage(Which::unstaged(group.files(status))),
        };
        self.act(act, window, cx);
    }

    fn drop_stash(&mut self, stash: ThisStash, window: &mut Window, cx: &mut Context<Self>) {
        let about = t_with(cx, "The changes in \"{{name}}\" are lost.", &[("name", Arg::Str(stash.words()))]);
        self.ask_then("Delete the stash?", about, "Delete", Act::StashDrop(stash), window, cx);
    }

    /// Tells Git that the conflicts of a file are resolved, when they are: to Git staging is enough, also while the marks of a conflict are
    /// still in it, and they would be committed. Such a file is shown instead.
    fn settle(&mut self, file: GitFile, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.doing.is_none()) else { return };
        let path = self.path_of(&file, cx);
        let reading = Disk::new(core, self.folder.clone()).read(&path);
        (self.trouble, self.who) = (None, None);
        let task = cx.spawn_in(window, async move |this, cx| {
            let refusal = match reading.await {
                Ok(Content::Text(text)) => {
                    let resolved = cx.background_spawn(async move { conflicts(&text.text).is_empty() }).await;
                    (!resolved).then_some(Refusal::Conflicts)
                }
                // What is no text has no marks in it, and what one side deleted may be gone.
                Ok(Content::Binary | Content::TooLarge) | Err(Trouble::Missing | Trouble::NotAFile) => None,
                Err(trouble) => Some(Refusal::Other(trouble)),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.doing = None;
                let Some(refusal) = refusal else { return this.act(Act::Stage(Which::unstaged([&file])), window, cx) };
                // Not when the person has gone elsewhere meanwhile.
                if refusal == Refusal::Conflicts && this.held.is_some() {
                    super::open(&this.folder, Open::glance(DocumentKey::Diff { of: DiffOf::File { path, staged: false } }), window, cx);
                }
                this.trouble = Some(refusal);
                cx.notify();
            });
        });
        self.doing = Some(Doing { words: "Working…", far: false, _task: task });
        cx.notify();
    }

    fn discard(&mut self, files: Vec<usize>, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let files: Vec<_> = files.into_iter().filter_map(|at| self.file(at)).map(|file| (file.clone(), self.path_of(file, cx))).collect();
        let this = cx.weak_entity();
        ask_to_discard(files, all, window, cx, move |act, window, cx| {
            let _ = this.update(cx, |this, cx| this.act(act, window, cx));
        });
    }

    fn discard_group(&mut self, group: Group, window: &mut Window, cx: &mut Context<Self>) {
        let Some(status) = self.status() else { return };
        let files: Vec<usize> = (0..status.files.len()).filter(|at| group.has(&status.files[*at])).collect();
        // With conflicts Git takes nothing back for the whole folder at once.
        let all = group == Group::Changes && !status.files.iter().any(|file| file.conflicted);
        self.discard(files, all, window, cx);
    }

    fn introduce(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((git, who)) = self.git().zip(self.who.as_ref()).filter(|_| self.doing.is_none()) else { return };
        let Some([name, email]) = who.said(cx) else { return };
        // What the person had asked for.
        let act = who.act.clone();
        let telling = git.introduce(name, email);
        let task = cx.spawn_in(window, async move |this, cx| {
            let answer = telling.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.doing = None;
                match answer {
                    Ok(()) => this.act(act, window, cx),
                    Err(refusal) => this.trouble = Some(refusal),
                }
                cx.notify();
            });
        });
        self.doing = Some(Doing { words: "Working…", far: false, _task: task });
        cx.notify();
    }
}

/// Asks whose commits these are, and what is done as soon as Git knows.
struct Who {
    /// The name and the email address.
    fields: [Entity<InputState>; 2],
    act: Act,
    _hears: [Subscription; 2],
}

impl Who {
    /// Both, when both are there.
    fn said(&self, cx: &App) -> Option<[String; 2]> {
        let said = self.fields.each_ref().map(|field| field.read(cx).value().trim().to_owned());
        said.iter().all(|said| !said.is_empty()).then_some(said)
    }
}

/// Asks before changes are thrown away, and gives the act that does it. `whole` says that they are all there are of files that Git follows.
pub(super) fn ask_to_discard(
    files: Vec<(GitFile, FilePath)>,
    whole: bool,
    window: &mut Window,
    cx: &mut App,
    act: impl FnOnce(Act, &mut Window, &mut App) + 'static,
) {
    if files.is_empty() {
        return;
    }
    let (new, followed): (Vec<_>, Vec<_>) = files.into_iter().partition(|(file, _)| file.untracked);
    let named = |files: &[(GitFile, FilePath)], one: &str, many: &str| match files {
        [] => None,
        [(_, path)] => Some(t_with(cx, one, &[("file", Arg::Str(path.name()))])),
        files => Some(t_with(cx, many, &[("count", Arg::Int(files.len() as i64))])),
    };
    let lost = named(
        &followed,
        "\"{{file}}\" goes back to its staged or last committed version. The changes made since are lost.",
        "{{count}} files go back to their staged or last committed version. The changes made since are lost.",
    );
    let binned = named(&new, "The new file \"{{file}}\" goes to the trash of your system.", "{{count}} new files go to the trash of your system.");
    let about = lost.into_iter().chain(binned).map(|words| words.to_string()).collect::<Vec<_>>().join(" ");
    let whole = whole && !followed.is_empty();
    let followed = git::names(followed.iter().map(|(file, _)| file), |file| file.worktree == "R");
    let act_on = Act::Discard { followed, whole, new: new.into_iter().map(|(_, path)| path).collect() };
    let question = Question { title: t(cx, "Discard changes?"), about: about.into(), confirm: t(cx, "Discard"), look: ButtonVariant::Danger };
    confirm::ask(question, window, cx, move |window, cx| act(act_on, window, cx));
}

/// How many lines came and went.
pub(super) fn counts((added, removed): (u64, u64), app: &AppTheme) -> Div {
    let count = |sign: &str, lines: u64, ink: Hsla| (lines > 0).then(|| div().text_color(ink).child(format!("{sign}{lines}")));
    h_flex().flex_none().gap(px(5.)).text_size(app.font_meta).children(count("+", added, app.success)).children(count("\u{2212}", removed, app.danger))
}

/// The time that Git writes at a commit, on this computer's clock.
pub(super) fn when(written: &str, cx: &App) -> Option<LocalTime> {
    let strings = &cx.global::<I18n>().0;
    let at = chrono::DateTime::parse_from_rfc3339(written).ok()?.timestamp_millis();
    let (at, now) = (strings::local_time(strings, at)?, strings::local_time(strings, chrono::Utc::now().timestamp_millis())?);
    Some(LocalTime { time: short_time(&at, &now), full: at.full })
}

/// The time of day for today, the day for this year, the date for another.
fn short_time(at: &LocalTime, now: &LocalTime) -> String {
    let day = |time: &LocalTime| time.full.get(..10).unwrap_or_default().to_owned();
    let (at_day, today) = (day(at), day(now));
    match () {
        _ if at_day == today => at.time.clone(),
        _ if at_day.get(..4) == today.get(..4) => at_day.get(5..).unwrap_or_default().to_owned(),
        _ => at_day,
    }
}

impl Focusable for ChangesView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SideView for ChangesView {
    fn shown(&mut self, shown: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.follow_project(shown, cx);
        if !shown {
            self.keep_message(cx);
            self.held = None;
            return;
        }
        let repository = watch::repository(&self.folder, cx);
        let hears = cx.observe(&repository, |this, repository, cx| {
            let known = repository.read(cx).known().clone();
            this.hear(known, cx);
        });
        let known = repository.read(cx).known().clone();
        self.held = Some((repository, hears));
        self.hear(known, cx);
    }

    fn set_core(&mut self, core: Option<Core>, _: &mut Window, cx: &mut Context<Self>) {
        self.branches.update(cx, |branches, _| branches.set_core(core.clone()));
        // Its answer will not come any more.
        (self.core, self.doing) = (core, None);
        // Whatever happened meanwhile, the watch tells of the files alone.
        if self.core.is_some() && self.held.is_some() {
            self.read_stashes(cx);
            if !self.closed.contains(&Group::History) {
                self.read_log(false, cx);
            }
        }
        cx.notify();
    }
}

impl ChangesView {
    fn menu_of_remote(&self, status: &GitStatus, cx: &mut Context<Self>) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let this = cx.weak_entity();
        let (busy, any) = (self.doing.is_some() || !status.operation.is_empty(), !status.files.is_empty());
        let (staged, unborn, detached) = (Group::Staged.files(status).next().is_some(), status.unborn, status.detached);
        // For Git a conflict that is staged is resolved.
        let stage = match status.files.iter().any(|file| file.conflicted) {
            true => Which::unstaged(status.files.iter().filter(|file| !file.conflicted && file.is_unstaged())),
            false => Which::All,
        };
        move |menu, _, cx| {
            let item = |label: &str, enabled: bool, act: Act| {
                let this = this.clone();
                PopupMenuItem::new(t(cx, label)).disabled(!enabled).on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.act(act.clone(), window, cx));
                })
            };
            let show = |label: &str, staged: bool, enabled: bool| {
                let this = this.clone();
                PopupMenuItem::new(t(cx, label)).disabled(!enabled).on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.open_all(staged, window, cx));
                })
            };
            menu.item(item("Git remote: Fetch", !busy, Act::Fetch))
                .item(item("Pull", !busy && !unborn && !detached, Act::Pull))
                .item(item("Push", !busy && !unborn && !detached, Act::Push))
                .item(item("Pull and push", !busy && !unborn && !detached, Act::Sync))
                .separator()
                .item(show("Show all changes", false, any))
                .item(show("Show all that is staged", true, staged))
                .separator()
                .item(item("Stage All", !busy && any, Act::Stage(stage.clone())))
                .item(item("Unstage All", !busy && staged, Act::Unstage(Which::All)))
                .item(item("Stash Changes", !busy && any && !unborn, Act::Stash(String::new())))
        }
    }

    /// The branch, how far it is from the remote, and what else can be done.
    fn branch_line(&self, status: &GitStatus, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let free = self.doing.is_none();
        let branch = self.branches.update(cx, |branches, cx| branches.button(status, free, app, cx).into_any_element());
        // The core learns of a new remote only after a minute. Until then the menu has the way to push.
        let quiet = status.operation.is_empty() && !status.detached && !status.unborn && (status.upstream || status.remote);
        let far = quiet.then(|| {
            let part = |icon: IconName, count: u64| (count > 0).then(|| h_flex().gap(px(1.)).child(Icon::new(icon).size(px(12.))).child(count.to_string()));
            let (label, act) = if status.upstream { ("Pull and push", Act::Sync) } else { ("Push this branch for the first time", Act::Push) };
            let label = t(cx, label);
            let even = status.ahead + status.behind == 0;
            let button = h_flex().id("sync");
            if free { reachable(button, app) } else { button }
                .h(px(28.))
                .min_w(px(28.))
                .px(px(6.))
                .gap(px(6.))
                .flex_none()
                .justify_center()
                .rounded(app.radius_md)
                .text_size(app.font_meta)
                .text_color(app.text_muted)
                .children(part(IconName::ArrowDown, status.behind))
                .children(part(IconName::ArrowUp, status.ahead))
                .when(even, |button| button.child(Icon::new(if status.upstream { IconName::RefreshCw } else { IconName::ArrowUp }).size(px(14.))))
                .map(|button| if free { button.cursor_pointer().hover(|style| style.bg(app.hover).text_color(app.text)) } else { button.opacity(0.5) })
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .when(free, |button| button.on_click(cx.listener(move |this, _, window, cx| this.act(act.clone(), window, cx))))
        });
        h_flex().w_full().flex_none().h(px(32.)).gap(px(2.)).child(h_flex().flex_1().min_w_0().child(branch)).children(far)
    }

    /// What is under way in the repository, and the two ways out of it.
    fn operation(&self, status: &GitStatus, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        if status.operation.is_empty() {
            return None;
        }
        let conflicts = Group::Conflicts.files(status).count();
        let free = self.doing.is_none();
        let rest = match conflicts {
            0 => t(cx, "All conflicts resolved"),
            1 => t(cx, "1 unresolved conflict"),
            count => t_with(cx, "{{count}} unresolved conflicts", &[("count", Arg::Int(count as i64))]),
        };
        let ready = free && conflicts == 0;
        let go_on = widgets::button("continue", t(cx, "Continue"), Look::Primary, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.act(Act::Continue, window, cx))));
        let abort = widgets::button("abort", t(cx, "Abort"), Look::Danger, free, app).when(free, |button| {
            button.on_click(cx.listener(|this, _, window, cx| {
                let about = t(cx, "The files go back to how they were before it began. The conflicts you resolved are lost.");
                this.ask_then("Abort the operation?", about, "Abort the operation", Act::Abort, window, cx);
            }))
        });
        let words = div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(t(cx, model::under_way(&status.operation)));
        let card = v_flex().flex_none().w_full().p(px(10.)).gap(px(8.)).rounded(app.radius_lg).bg(app.warning_wash);
        Some(card.child(v_flex().child(words).child(widgets::muted(rest, app))).child(h_flex().gap(px(6.)).child(go_on).child(abort)))
    }

    /// The message and the button for the commit, with the other ways to make one behind an arrow.
    fn commit_form(&self, status: &GitStatus, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let offer = Offer::of(status, &self.typed(cx));
        let busy = self.doing.as_ref().is_some_and(|doing| doing.words == "Committing…");
        let ready = self.doing.is_none() && !matches!(offer, Offer::Not(_));
        let label = match offer {
            _ if busy => t(cx, "Committing…"),
            Offer::All => t(cx, "Commit all"),
            _ if Group::Staged.files(status).next().is_none() && !status.files.is_empty() => t(cx, "Commit all"),
            _ => t(cx, "Commit"),
        };
        let about = match offer {
            Offer::Not(why) => t(cx, why),
            Offer::Staged => t(cx, "Commits what is staged."),
            Offer::All => t(cx, "Nothing is staged, so all changes are committed, including new files."),
        };
        let button = widgets::button("commit", label, Look::Primary, ready, app)
            .flex_1()
            .rounded_r(px(0.))
            .tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
            .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.commit(false, window, cx))));
        let this = cx.weak_entity();
        let (free, unborn) = (self.doing.is_none() && status.operation.is_empty(), status.unborn);
        let (message, clean) = (self.typed(cx), !status.files.iter().any(|file| file.conflicted));
        let (any, staged) = (!status.files.is_empty(), Group::Staged.files(status).next().is_some());
        let more = Button::new("more-commits")
            .primary()
            .h(px(28.))
            .w(px(28.))
            .rounded_l(px(0.))
            .icon(Icon::new(IconName::ChevronDown).size(px(12.)))
            .tooltip(t(cx, "More actions"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                let item = |label: &str, enabled: bool, act: Act| {
                    let this = this.clone();
                    PopupMenuItem::new(t(cx, label)).disabled(!enabled).on_click(move |_, window, cx| {
                        let _ = this.update(cx, |this, cx| this.make_commit(act.clone(), window, cx));
                    })
                };
                let commit = |all: bool, push: bool| Act::Commit { message: message.clone(), all, push };
                let can = free && clean && any && !message.is_empty();
                let amends = this.clone();
                menu.item(item("Commit and push", can, commit(!staged, true)))
                    .item(item("Commit all", can, commit(true, false)))
                    .item(item("Commit all and push", can, commit(true, true)))
                    .separator()
                    .item(PopupMenuItem::new(t(cx, "Amend the last commit")).disabled(!free || !clean || unborn).on_click(move |_, window, cx| {
                        let _ = amends.update(cx, |this, cx| this.amend(window, cx));
                    }))
            });
        let field = Textarea::new(&self.message).appearance(false).bordered(false).text_size(app.font_ui).line_height(app.line_ui);
        let plate = div().w_full().px(px(8.)).py(px(4.)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(app.border).child(field);
        v_flex().w_full().flex_none().gap(px(6.)).child(plate).child(h_flex().w_full().gap(px(1.)).child(button).child(more))
    }

    /// Why something was not done, in words and in Git's.
    fn told(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let (words, detail) = self.trouble.as_ref()?.words(cx);
        let close = cx.listener(|this, _: &ClickEvent, _, cx| {
            (this.trouble, this.who) = (None, None);
            cx.notify();
        });
        let who = self.who.as_ref().map(|who| {
            let ready = self.doing.is_none() && who.said(cx).is_some();
            let save = widgets::button("introduce", t(cx, "Save and commit"), Look::Primary, ready, app)
                .on_click(cx.listener(|this, _, window, cx| this.introduce(window, cx)));
            let [name, email] = &who.fields;
            let form = v_flex().py(px(6.)).gap(px(6.)).child(Input::new(name).small()).child(Input::new(email).small());
            form.child(h_flex().child(save)).into_any_element()
        });
        Some(trouble(words, detail, who, close, app, cx))
    }

    /// What is being done, when it takes long and no button says it.
    fn working(&self, app: &AppTheme, cx: &App) -> Option<Div> {
        let doing = self.doing.as_ref().filter(|doing| doing.far || doing.words.starts_with("Switching"))?;
        let line = h_flex().flex_none().h(px(24.)).px(px(6.)).gap(px(8.)).text_size(app.font_meta).text_color(app.text_muted);
        Some(line.child(WorkingMark::new(app.status_running).with_size(KitSize::XSmall)).child(t(cx, doing.words)))
    }

    fn row(&self, at: usize, marked: Option<usize>, focused: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(at).copied() else { return Empty.into_any_element() };
        let line = h_flex()
            .id(("row", at))
            .group("row")
            .relative()
            .w_full()
            .h(px(LINE))
            .px(px(6.))
            .gap(px(6.))
            .rounded(app.radius_md)
            .text_size(app.font_ui)
            .when(marked == Some(at), |line| line.bg(if focused { app.row_selected } else { app.row_hover }))
            .hover(|style| style.bg(app.row_hover))
            .on_any_mouse_down(cx.listener(move |this, _, _, cx| {
                this.pressed = Some(row);
                cx.notify();
            }))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if !over && this.pressed.take_if(|pressed| *pressed == row).is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.marked = this.row_id(at);
                    this.focus.focus(window, cx);
                    cx.notify();
                }),
            );
        match row {
            Row::Group(group, count) => self.group_row(line, group, count, app, cx),
            Row::File(group, file) => self.file_row(line, row, group, file, app, cx),
            Row::Stash(stash) => self.stash_row(line, row, stash, app, cx),
            Row::Commit(commit) => self.commit_row(line, row, commit, app, cx),
            Row::More => {
                let words = if self.reading_log.is_some() { t(cx, "Loading…") } else { t(cx, "Show more") };
                line.pl(px(24.))
                    .text_color(app.text_muted)
                    .cursor_pointer()
                    .child(words)
                    .on_click(cx.listener(|this, _, _, cx| this.read_log(true, cx)))
                    .into_any_element()
            }
            Row::Omitted(count) => {
                let words = t_with(cx, "{{count}} more new files", &[("count", Arg::Int(count as i64))]);
                line.pl(px(24.)).text_color(app.text_muted).child(words).into_any_element()
            }
            Row::Says(words) => line.text_color(app.text_muted).child(div().truncate().child(t(cx, words))).into_any_element(),
        }
    }

    fn group_row(&self, line: Stateful<Div>, group: Group, count: usize, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let open = !self.closed.contains(&group);
        let free = self.doing.is_none();
        let button = |id: &'static str, icon: Icon, label: &str, act: fn(&mut Self, Group, &mut Window, &mut Context<Self>)| {
            small_button((id, group as usize), icon, t(cx, label), free, app).when(free, |button| {
                button.on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    act(this, group, window, cx);
                }))
            })
        };
        let show = |staged: bool| {
            small_button(("show", group as usize), Lucide::FileDiff, t(cx, "Show all changes"), true, app).on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_all(staged, window, cx);
            }))
        };
        let tools: Vec<Stateful<Div>> = match group {
            Group::Staged => vec![show(true), button("turn", IconName::Minus.into(), "Unstage All", Self::turn_files)],
            Group::Changes => vec![
                show(false),
                button("discard", Lucide::Undo2.into(), "Discard All", Self::discard_group),
                button("turn", IconName::Plus.into(), "Stage All", Self::turn_files),
            ],
            Group::New => vec![
                button("discard", IconName::Delete.into(), "Move all to trash", Self::discard_group),
                button("turn", IconName::Plus.into(), "Stage All", Self::turn_files),
            ],
            Group::History if open => {
                let label = if self.all_branches { "Show this branch alone" } else { "Show all branches" };
                let turn = small_button("branches", Lucide::GitBranch, t(cx, label), true, app).when(self.all_branches, |button| button.bg(app.pressed));
                vec![turn.on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.all_branches = !this.all_branches;
                    this.lay_out(cx);
                }))]
            }
            _ => Vec::new(),
        };
        let mark = Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(px(12.)).flex_none().text_color(app.icon_muted);
        line.cursor_pointer()
            .child(mark)
            .child(div().min_w_0().truncate().font_weight(fonts::LABEL).text_color(app.text).child(t(cx, group.label())))
            .when(count > 0, |line| line.child(div().text_size(app.font_meta).text_color(app.text_muted).child(count.to_string())))
            .child(div().flex_1())
            .child(h_flex().flex_none().invisible().group_hover("row", |style| style.visible()).children(tools))
            .on_click(cx.listener(move |this, _, _, cx| this.turn_group(group, cx)))
            .into_any_element()
    }

    fn file_row(&self, line: Stateful<Div>, row: Row, group: Group, at: usize, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(file) = self.file(at) else { return Empty.into_any_element() };
        let path = self.path_of(file, cx);
        let free = self.doing.is_none();
        let name = SharedString::from(file.path.clone());
        let tool = |id: &'static str, icon: Icon, label: &str, act: OnFile| {
            let name = name.clone();
            small_button((id, at), icon, t(cx, label), free, app).when(free, |button| {
                button.on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.with_file(group, &name, act, window, cx);
                }))
            })
        };
        let discard: OnFile = Self::discard_file;
        let tools: Vec<Stateful<Div>> = match group {
            Group::Staged => vec![tool("turn", IconName::Minus.into(), "Unstage", Self::turn_file)],
            Group::Conflicts => vec![tool("turn", IconName::Check.into(), "Mark as resolved", Self::turn_file)],
            Group::New => {
                vec![tool("discard", IconName::Delete.into(), "Move to trash", discard), tool("turn", IconName::Plus.into(), "Stage", Self::turn_file)]
            }
            _ => vec![tool("discard", Lucide::Undo2.into(), "Discard changes…", discard), tool("turn", IconName::Plus.into(), "Stage", Self::turn_file)],
        };
        // The folder gives way before the name.
        let mut folder = div().min_w_0().truncate().text_size(app.font_meta).text_color(app.text_muted).child(path.parent().to_owned());
        folder.style().flex_shrink = Some(100.);
        let whole = SharedString::from(path.as_str().to_owned());
        let became = model::became(file, group);
        line.pl(px(24.))
            .cursor_pointer()
            .child(
                h_flex()
                    .id("name")
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(app.row_title)
                            .when(became == Became::Deleted, |name| name.line_through())
                            .child(path.name().to_owned()),
                    )
                    .child(folder)
                    .when(self.pressed != Some(row), |name| name.tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))),
            )
            .child(counts(model::counts(file, group), app).group_hover("row", |style| style.invisible()))
            .child(became.mark("became", app, cx))
            .child(
                h_flex()
                    .absolute()
                    .right(px(24.))
                    .top(px(1.))
                    .invisible()
                    .group_hover("row", |style| style.visible())
                    .rounded(app.radius_md)
                    .bg(app.row_hover)
                    .children(tools),
            )
            .on_drag(DraggedFile { folder: self.folder.id(), path: path.clone() }, |file, _, _, cx| cx.new(|_| file.clone()))
            .on_click(self.opens(row, cx))
            .context_menu(self.file_menu(row, group, name, became, path, cx))
            .into_any_element()
    }

    /// A click on the line opens its diff, and a second one keeps it.
    fn opens(&self, row: Row, cx: &mut Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let of = self.diff_of(row, cx);
        cx.listener(move |this, event: &ClickEvent, window, cx| {
            if let Some(of) = of.clone() {
                this.open_diff(of, event.click_count() > 1, window, cx);
            }
        })
    }

    /// Does it with the file of this name, wherever it stands by now. When it has left the group, there is nothing to do any more.
    fn with_file(&mut self, group: Group, name: &str, act: OnFile, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(at) = self.status().and_then(|status| group.find(status, name)) {
            act(self, group, at, window, cx);
        }
    }

    fn discard_file(&mut self, _: Group, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.discard(vec![at], false, window, cx);
    }

    fn ignore_file(&mut self, _: Group, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.file(at).map(|file| file.path.clone()) {
            self.act(Act::Ignore(name), window, cx);
        }
    }

    fn file_menu(
        &self,
        row: Row,
        group: Group,
        name: SharedString,
        became: Became,
        path: FilePath,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let (this, folder, free, of) = (cx.weak_entity(), self.folder.clone(), self.doing.is_none(), self.diff_of(row, cx));
        move |menu, _, cx| {
            let item = |label: &str, enabled: bool, act: Does| {
                let this = this.clone();
                PopupMenuItem::new(t(cx, label)).disabled(!enabled).on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| act(this, window, cx));
                })
            };
            let on_file = |label: &str, act: OnFile| {
                let name = name.clone();
                item(label, free, Rc::new(move |this, window, cx| this.with_file(group, &name, act, window, cx)))
            };
            let copy = |label: &str, words: String| {
                PopupMenuItem::new(t(cx, label)).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(words.clone())))
            };
            let turn = match group {
                Group::Staged => "Unstage",
                Group::Conflicts => "Mark as resolved",
                _ => "Stage",
            };
            let (file, spoken, of) = (path.clone(), path.clone(), of.clone());
            let menu = menu
                .item(item("Open changes", true, Rc::new(move |this, window, cx| of.iter().for_each(|of| this.open_diff(of.clone(), true, window, cx)))))
                .item(item("Open file", became != Became::Deleted, {
                    let folder = folder.clone();
                    Rc::new(move |_, window, cx| super::open(&folder, Open::keep(DocumentKey::file(file.clone())), window, cx))
                }))
                .separator()
                .item(on_file(turn, Self::turn_file));
            let menu = match group {
                Group::Changes => menu.item(on_file("Discard changes…", Self::discard_file)),
                Group::New => menu.item(on_file("Move to trash", Self::discard_file)).item(on_file("Ignore file (add to .gitignore)", Self::ignore_file)),
                _ => menu,
            };
            menu.separator().item(copy("Copy path", path.on_disk(&folder))).item(copy("Copy relative path", path.as_str().to_owned())).item(item(
                "Put into the message",
                true,
                Rc::new(move |_, window, cx| to_prompt(ForPrompt::Files(vec![spoken.clone()]), window, cx)),
            ))
        }
    }

    fn stash_row(&self, line: Stateful<Div>, row: Row, at: usize, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(stash) = self.stashes.as_ref().and_then(|stashes| stashes.get(at)) else { return Empty.into_any_element() };
        let free = self.doing.is_none();
        // Which one it is, and not its place: an agent can make another one while a menu is open.
        let Some(this_one) = self.stashes.as_ref().and_then(|stashes| ThisStash::of(stashes, at)) else { return Empty.into_any_element() };
        let to_drop = this_one.clone();
        let apply = small_button(("apply", at), Lucide::ArchiveRestore, t(cx, "Apply the stash"), free, app).when(free, |button| {
            button.on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.act(Act::StashApply(this_one.clone()), window, cx);
            }))
        });
        let drop = small_button(("drop", at), IconName::Delete, t(cx, "Delete the stash…"), free, app).when(free, |button| {
            button.on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.drop_stash(to_drop.clone(), window, cx);
            }))
        });
        let words = SharedString::from(stash.words().to_owned());
        let whole = words.clone();
        let name = div().id("words").flex_1().min_w_0().truncate().text_color(app.row_title).child(words);
        let name = name.when(self.pressed != Some(row), |name| name.tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx)));
        line.pl(px(24.))
            .cursor_pointer()
            .child(name)
            .child(h_flex().flex_none().child(apply).child(drop))
            .on_click(self.opens(row, cx))
            .context_menu(self.stash_menu(row, at, cx))
            .into_any_element()
    }

    fn stash_menu(&self, row: Row, at: usize, cx: &mut Context<Self>) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let (this, free, of) = (cx.weak_entity(), self.doing.is_none(), self.diff_of(row, cx));
        let stash = self.stashes.as_ref().and_then(|stashes| ThisStash::of(stashes, at));
        move |menu, _, cx| {
            let item = |label: &str, enabled: bool, act: Does| {
                let this = this.clone();
                PopupMenuItem::new(t(cx, label)).disabled(!enabled).on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| act(this, window, cx));
                })
            };
            let of = of.clone();
            let open: Does = Rc::new(move |this, window, cx| of.iter().for_each(|of| this.open_diff(of.clone(), true, window, cx)));
            let menu = menu.item(item("Open changes", true, open));
            let Some((apply, drop)) = stash.clone().map(|stash| (stash.clone(), stash)) else { return menu };
            menu.separator()
                .item(item("Apply the stash", free, Rc::new(move |this, window, cx| this.act(Act::StashApply(apply.clone()), window, cx))))
                .item(item("Delete the stash…", free, Rc::new(move |this, window, cx| this.drop_stash(drop.clone(), window, cx))))
        }
    }

    fn commit_row(&self, line: Stateful<Div>, row: Row, at: usize, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some((commit, log)) = self.log.as_ref().and_then(|log| Some((log.commits().get(at)?, log))) else { return Empty.into_any_element() };
        let of_branch = log.is_of_branch(commit);
        let time = when(&commit.authored_at, cx);
        let about = widgets::facts([fact(commit.author.clone()).gives_way()].into_iter().chain(time.as_ref().map(|time| fact(time.time.clone()))));
        let whole = [Some(commit.subject.clone()), Some(commit.short_hash.clone()), time.map(|time| time.full)];
        let whole = SharedString::from(whole.into_iter().flatten().collect::<Vec<_>>().join("\n"));
        let local = (of_branch && !commit.pushed && self.status().is_some_and(|status| status.upstream)).then(|| {
            let label = t(cx, "This commit has not been pushed");
            let mark = div().id("local").flex_none().child(Icon::new(IconName::ArrowUp).size(px(12.)).text_color(app.icon_muted));
            mark.tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
        });
        let words = v_flex()
            .id("commit")
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .line_height(app.line_ui)
                    .text_color(if of_branch { app.row_title } else { app.text_muted })
                    .when(commit.is_head, |subject| subject.font_weight(fonts::TITLE))
                    .child(commit.subject.clone()),
            )
            .child(widgets::quiet(about, app))
            .when(self.pressed != Some(row), |line| line.tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx)));
        line.h(px(COMMIT))
            .pl(px(24.))
            .cursor_pointer()
            .child(words)
            .children(local)
            .on_click(self.opens(row, cx))
            .context_menu(self.commit_menu(commit.clone(), of_branch, cx))
            .into_any_element()
    }

    fn commit_menu(
        &self,
        commit: Commit,
        of_branch: bool,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let this = cx.weak_entity();
        let free = self.doing.is_none() && self.status().is_some_and(|status| status.operation.is_empty());
        move |menu, _, cx| {
            let item = |label: &str, enabled: bool, act: Does| {
                let this = this.clone();
                PopupMenuItem::new(t(cx, label)).disabled(!enabled).on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| act(this, window, cx));
                })
            };
            let (hash, subject) = (commit.hash.clone(), SharedString::from(commit.subject.clone()));
            let (reverted, picked, from) = (hash.clone(), hash.clone(), commit.clone());
            let ask = move |title: &'static str, about: &'static str, way: &'static str, act: Act| -> Does {
                let subject = subject.clone();
                Rc::new(move |this, window, cx| {
                    let about = format!("{}\n{}", subject, t(cx, about)).into();
                    this.ask_then(title, about, way, act.clone(), window, cx);
                })
            };
            let of = DiffOf::Commit { hash: hash.clone().into() };
            menu.item(item("Open changes", true, Rc::new(move |this, window, cx| this.open_diff(of.clone(), true, window, cx))))
                .item(PopupMenuItem::new(t(cx, "Copy hash")).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(hash.clone()))))
                .separator()
                .item(item("New branch from here…", free, {
                    Rc::new(move |this, window, cx| this.branches.update(cx, |branches, cx| branches.name_new(Some(from.clone()), window, cx)))
                }))
                .item(item(
                    "Revert the commit…",
                    free && of_branch,
                    ask("Revert the commit?", "A new commit undoes its changes. The commit itself stays in the history.", "Revert", Act::Revert(reverted)),
                ))
                .item(item(
                    "Cherry-pick commit…",
                    free && !of_branch,
                    ask("Cherry-pick the commit?", "Its changes are added to the current branch as a new commit.", "Cherry-pick", Act::CherryPick(picked)),
                ))
        }
    }

    /// What there is in place of the list, and what can be done about it.
    fn instead(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (words, button) = match &self.known {
            _ if self.core.is_none() => (t(cx, "Not connected"), None),
            Known::Status(_) => return None,
            Known::Reading => (t(cx, "Loading…"), None),
            // To make a repository in its place would help nobody.
            Known::None if self.is_gone() => (t(cx, "The folder of this task is not there any more."), None),
            Known::None if self.without_git => {
                let button = widgets::button("get-git", t(cx, "Get Git"), Look::Plain, true, app);
                (Trouble::NoGit.words(cx), Some(button.on_click(|_, _, cx| cx.open_url("https://git-scm.com/downloads")).into_any_element()))
            }
            Known::None => {
                let make = widgets::button("make-repository", t(cx, "Make a repository"), Look::Primary, self.doing.is_none(), app);
                let make = make.on_click(cx.listener(|this, _, window, cx| this.act(Act::Init, window, cx)));
                (t(cx, "This folder is not a Git repository. With one, Git keeps earlier versions of the files here."), Some(make.into_any_element()))
            }
            Known::Failed(trouble) => (trouble.words(cx), None),
        };
        Some(v_flex().w_full().child(says(words, button, app)).children(self.told(app, cx)).into_any_element())
    }
}

impl Render for ChangesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let frame = v_flex().size_full().pb(px(8.));
        if let Some(instead) = self.instead(&app, cx) {
            return frame.track_focus(&self.focus).child(band(t(cx, "Changes"), [], &app)).child(instead);
        }
        let Some(status) = self.status().cloned() else { return frame };
        let menu = self.menu_of_remote(&status, cx);
        let more = Button::new("more-git")
            .ghost()
            .size(px(28.))
            .icon(Icon::new(IconName::Ellipsis).size(px(16.)).text_color(app.icon_muted))
            .tooltip(t(cx, "More actions"))
            .dropdown_menu_with_anchor(Anchor::TopRight, menu);
        let stands = model::stands(&status)
            .filter(|_| !(status.unborn && self.over.is_some()))
            .map(|words| div().px(px(6.)).pb(px(4.)).child(widgets::muted(t(cx, words), &app)));
        let top = v_flex()
            .w_full()
            .flex_none()
            .gap(px(6.))
            .pb(px(8.))
            .child(self.branch_line(&status, &app, cx))
            .children(stands)
            .children(self.working(&app, cx))
            .children(self.operation(&status, &app, cx))
            .children(self.over_card(&status, &app, cx))
            .when(status.operation.is_empty() || status.operation == "merge", |top| top.child(self.commit_form(&status, &app, cx)))
            .children(self.told(&app, cx));
        let theme = app.clone();
        let focused = self.focus.is_focused(window);
        let list = v_virtual_list(cx.entity(), "changes", self.sizes.clone(), move |this, range: Range<usize>, _, cx| {
            let marked = this.marked_at();
            range.map(|at| this.row(at, marked, focused, &theme, cx)).collect::<Vec<_>>()
        });
        let list = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .key_context(LIST)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &MarkUp, window, cx| this.step(false, window, cx)))
            .on_action(cx.listener(|this, _: &MarkDown, window, cx| this.step(true, window, cx)))
            .on_action(cx.listener(|this, _: &Take, window, cx| this.take_marked(window, cx)))
            .on_action(cx.listener(|this, _: &TurnStage, window, cx| this.turn_marked(window, cx)))
            .on_action(cx.listener(|this, _: &DiscardMarked, window, cx| this.discard_marked(window, cx)))
            .on_action(cx.listener(|this, _: &ShowMenu, window, cx| this.menu_by_key(window, cx)))
            .child(list.track_scroll(&self.scroll));
        let pull = super::pulls::beside_changes(&self.folder, &status, &app, cx);
        frame.child(band(t(cx, "Changes"), pull.into_iter().chain([more.into_any_element()]), &app)).child(top).child(list)
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_commit_says_the_time_today_and_else_the_day() {
        let time = |full: &str, time: &str| LocalTime { time: time.into(), full: full.into() };
        let now = time("2026-12-23 오후 1:32", "오후 1:32");
        assert_eq!(short_time(&time("2026-12-23 오전 9:05", "오전 9:05"), &now), "오전 9:05");
        assert_eq!(short_time(&time("2026-12-22 오전 9:05", "오전 9:05"), &now), "12-22");
        assert_eq!(short_time(&time("2025-12-23 오전 9:05", "오전 9:05"), &now), "2025-12-23");
    }

    /// They are chosen by what they stand for, so the look through the sources does not find them.
    #[test]
    fn the_words_that_are_chosen_are_in_the_catalogs() {
        let strings = coy_i18n::Strings::new(coy_i18n::Locale::Ko);
        let keys = [
            "Git remote: Fetch",
            "Pull",
            "Push",
            "Pull and push",
            "Push this branch for the first time",
            "Show all changes",
            "Show all that is staged",
            "Stage All",
            "Unstage All",
            "Discard All",
            "Move all to trash",
            "Move to trash",
            "Stash Changes",
            "Commit and push",
            "Commit all",
            "Commit all and push",
            "Amend the last commit?",
            "Amend",
            "Mark as resolved",
            "Discard changes…",
            "Open changes",
            "Open file",
            "Ignore file (add to .gitignore)",
            "Copy path",
            "Copy relative path",
            "Put into the message",
            "Apply the stash",
            "Delete the stash…",
            "Delete the stash?",
            "Delete",
            "Delete anyway",
            "New branch from here…",
            "Revert the commit…",
            "Revert the commit?",
            "A new commit undoes its changes. The commit itself stays in the history.",
            "Revert",
            "Cherry-pick commit…",
            "Cherry-pick the commit?",
            "Its changes are added to the current branch as a new commit.",
            "Cherry-pick",
            "Abort the operation?",
            "Abort the operation",
            "Abort",
            "Show this branch alone",
            "Show all branches",
            "These changes are not committed. They can move to the new branch with you.",
            "Take them along",
            "These changes are not committed, so the branch cannot be switched. They can be kept in a stash, including new files.",
            "Stash and switch",
            "\"{{file}}\" goes back to its staged or last committed version. The changes made since are lost.",
            "{{count}} files go back to their staged or last committed version. The changes made since are lost.",
            "The new file \"{{file}}\" goes to the trash of your system.",
            "{{count}} new files go to the trash of your system.",
            "Create",
            "Rename",
            "Remote",
            "New branch name",
            "Filter branches",
        ];
        let english: Vec<_> = keys.iter().filter(|key| strings.t(key) == **key).collect();
        assert!(english.is_empty(), "{english:#?}");
    }
}
