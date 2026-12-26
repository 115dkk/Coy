//! A pull request as a document: how it stands and the button that merges it at the top, and below that the checks, the description, the files
//! and what was said, in one list of which only what is seen is drawn.
//!
//! It is read when it is shown and with its button, and looked at every half minute while checks run and somebody looks (`follow.rs`). What comes
//! then changes the lines that say something else and no other: what is open stays open, the place stays where it is, and what is typed stays
//! typed.
//!
//! What is merged is the commit that all of what is shown is about (`gh.rs`), and only when it is still what the question has named
//! (`agreed.rs`). A commit that comes after the person has seen another one is told of until they have looked at its files.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use coy_i18n::Arg;
use gpui_kit::component::Icon;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;

use super::super::document::{AnyDocument, Closing, DiffOf, Document, DocumentEvent, DocumentKey, Open, PullFile};
use super::super::folder::Folder;
use super::super::{BenchPrefs, ForPrompt, page, place, to_prompt, watch};
use super::agreed::{Lost, May, Named, Now, Seen, is_news};
use super::follow::{self, Follow, Steps};
use super::gh::{Act, Answer, GitHub, Looked, Refusal, followed};
use super::known::{About, Requests, Turn, requests};
use super::model::{Check, Entry, Failure, File, Piece, Repo, Said, Stand, State, Way, beginning, end_of_log, identifier, one_line, pieces, stand, to_fix};
use super::source::page_of;
use crate::confirm::{self, Choice, Question};
use crate::connection::Core;
use crate::strings::{I18n, t, t_with};

actions!(
    pull,
    [
        ScrollUp,
        ScrollDown,
        PageUp,
        PageDown,
        ToTop,
        ToEnd,
        Reload,
        /// From file to file, while one has the keys.
        NextFile,
        PreviousFile,
        OpenFile
    ]
);

/// The key context of the document, and that of a line of its files.
pub(super) const PULL: &str = "PullRequest";
pub(super) const FILE: &str = "PullFile";

pub fn open(folder: &Folder, number: u64, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnyDocument {
    static BOUND: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if BOUND.set(()).is_ok() {
        let here = Some("PullRequest && !Input");
        cx.bind_keys([
            KeyBinding::new("up", ScrollUp, here),
            KeyBinding::new("down", ScrollDown, here),
            KeyBinding::new("pageup", PageUp, here),
            KeyBinding::new("pagedown", PageDown, here),
            KeyBinding::new("home", ToTop, here),
            KeyBinding::new("end", ToEnd, here),
            KeyBinding::new("f5", Reload, Some(PULL)),
            KeyBinding::new("up", PreviousFile, Some(FILE)),
            KeyBinding::new("down", NextFile, Some(FILE)),
            KeyBinding::new("enter", OpenFile, Some(FILE)),
        ]);
    }
    AnyDocument::new(cx.new(|cx| PullDocument::new(folder.clone(), number, core, window, cx)))
}

/// A line of the document, by what it is and not by where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Row {
    Heading(Part),
    /// A check that failed, with what helps.
    Failed(u64),
    /// One that still runs.
    Going(u64),
    /// All that passed.
    Passed,
    /// One of them, while they are open.
    Fine(u64),
    /// Some are only in GitHub's numbers.
    Elsewhere,
    /// There are none.
    NoChecks,
    /// A piece of the description.
    Text(usize),
    /// The rest of a piece that is too long is to be read on GitHub.
    Rest(usize),
    NoText,
    File(usize),
    /// The rest of the files comes, or cannot be had.
    MoreFiles,
    Said(usize),
    /// The field for a comment.
    Write,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Part {
    Checks,
    Text,
    Files,
    Said,
}

/// The lines for what is known. `text` says of each piece of the description whether it is cut.
pub(super) fn rows(looked: &Looked, text: &[bool], files: usize, passed_open: bool) -> Vec<Row> {
    let (detail, checks) = (&looked.detail, &looked.checks);
    let mut rows = vec![Row::Heading(Part::Checks)];
    rows.extend(checks.iter().filter(|check| check.went.has_failed()).map(|check| Row::Failed(check.id)));
    rows.extend(checks.iter().filter(|check| check.went.goes_on()).map(|check| Row::Going(check.id)));
    let fine: Vec<Row> = checks.iter().filter(|check| !check.went.has_failed() && !check.went.goes_on()).map(|check| Row::Fine(check.id)).collect();
    rows.extend((!fine.is_empty()).then_some(Row::Passed));
    rows.extend(fine.into_iter().filter(|_| passed_open));
    rows.extend(match elsewhere(looked) {
        0 if checks.is_empty() => Some(Row::NoChecks),
        0 => None,
        _ => Some(Row::Elsewhere),
    });
    rows.push(Row::Heading(Part::Text));
    rows.extend(text.iter().enumerate().flat_map(|(at, is_cut)| [Some(Row::Text(at)), is_cut.then_some(Row::Rest(at))]).flatten());
    rows.extend(text.is_empty().then_some(Row::NoText));
    rows.push(Row::Heading(Part::Files));
    rows.extend((0..files).map(Row::File));
    rows.extend(((files as u64) < detail.changed_files).then_some(Row::MoreFiles));
    rows.push(Row::Heading(Part::Said));
    rows.extend((0..detail.timeline.len()).map(Row::Said));
    rows.push(Row::Write);
    rows
}

/// So many checks were in GitHub's numbers and not in its list, when that was read.
pub(super) fn elsewhere(looked: &Looked) -> u64 {
    looked.listed.total.saturating_sub(looked.checks.len() as u64)
}

/// What to put in the place of which lines to get from `before` to `after`, the last first, so that each range still holds when it is its turn.
fn changes(before: &[Row], after: &[Row]) -> Vec<(Range<usize>, Range<usize>)> {
    let ops = similar::capture_diff_slices(similar::Algorithm::Myers, before, after);
    ops.into_iter().filter(|op| op.tag() != similar::DiffTag::Equal).map(|op| (op.old_range(), op.new_range())).rev().collect()
}

/// What is under way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Doing {
    Merging,
    Closing,
    CheckingOut,
    Sending,
}

/// Why something was not done, and whether the changes in the folder are the reason.
pub(super) struct Trouble {
    pub words: SharedString,
    pub detail: Option<SharedString>,
    pub is_in_the_way: bool,
    /// It is about a message that was not written, and goes once one is.
    is_of_message: bool,
}

/// What there is of the files beyond those that are listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Others {
    /// They come, if there are any.
    #[default]
    Come,
    /// They could not be read, which can be tried again.
    Failed,
    /// GitHub lists no more of them.
    OnGitHub,
}

#[derive(Default)]
struct Comments {
    /// The repository whose text is in the field. The number belongs to the tab.
    here: Option<String>,
    kept: HashMap<String, String>,
}

impl Comments {
    fn turn_to(&mut self, repo: Option<String>, typed: String) -> String {
        if let Some(before) = self.here.take().filter(|_| !typed.is_empty()) {
            self.kept.insert(before, typed);
        }
        self.here = repo;
        self.here.as_ref().and_then(|key| self.kept.remove(key)).unwrap_or_default()
    }
}

/// What was on the screen when the person asked for help. A new list may arrive before the log.
struct ToFix {
    entry: Entry,
    check: Check,
    steps: Vec<String>,
}

pub(super) struct PullDocument {
    pub folder: Folder,
    pub number: u64,
    core: Option<Core>,
    requests: Entity<Requests>,
    pub looked: Option<Looked>,
    pub refused: Option<Refusal>,
    /// The last commit that the person has seen, as far as they have said so.
    seen: Option<Seen>,
    turn: Turn,
    /// What is being read, and whether that is all of it.
    reading: Option<(bool, Task<()>)>,
    /// Looks at it again after a while.
    again: Option<Task<()>>,
    follow: Arc<Mutex<Follow>>,
    /// While it is shown.
    held: Option<(Entity<watch::Repository>, Subscription)>,
    /// The branch that is checked out in the folder, and its remote; `None` until Git has said it.
    about: Option<About>,
    pub files: Vec<File>,
    /// The commit whose files these are, and the branch that they are held against.
    files_of: (String, String),
    pub others: Others,
    reading_files: Option<Task<()>>,
    /// The steps of the jobs that failed.
    pub steps: Steps,
    reading_steps: HashMap<u64, Task<()>>,
    pub passed_open: bool,
    /// The pieces of the description, each with its text once it was drawn.
    pub text: Vec<(Piece, Option<Entity<TextViewState>>)>,
    /// The comments that were drawn: what each says, whether that is cut, and its text.
    pub said: HashMap<usize, (String, bool, Entity<TextViewState>)>,
    pub rows: Vec<Row>,
    pub list: ListState,
    pub comment: Entity<TextareaState>,
    comments: Comments,
    /// The way to merge that was chosen here.
    way: Option<Way>,
    /// What is on its way, and what is to be known if the answer is lost.
    pub doing: Option<(Doing, Lost, Task<()>)>,
    /// A change of which nobody knows whether it was made.
    lost: Option<Lost>,
    pub trouble: Option<Trouble>,
    /// The check whose log is read for the message.
    pub fixing: Option<(u64, Task<()>)>,
    /// The end of the logs that were read, by the job; empty for one that could not be.
    logs: HashMap<u64, Vec<String>>,
    pub marked_file: usize,
    pub file_keys: FocusHandle,
    pub focus: FocusHandle,
    window: AnyWindowHandle,
    _hears: [Subscription; 2],
}

impl PullDocument {
    fn new(folder: Folder, number: u64, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> PullDocument {
        let hint = t(cx, "Write a comment. Ctrl+Enter sends it.");
        let comment = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 10).placeholder(hint));
        let hears = cx.subscribe_in(&comment, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                if !this.typed(cx).is_empty() {
                    cx.emit(DocumentEvent::Kept);
                }
                cx.emit(DocumentEvent::Changed);
                cx.notify();
            }
            InputEvent::PressEnter { secondary: true, .. } => this.send(window, cx),
            _ => {}
        });
        let requests = requests(&folder, cx);
        cx.on_release(|this, cx| {
            if this.held.is_some() {
                this.requests.update(cx, |requests, _| requests.set_beside(false));
            }
        })
        .detach();
        // Which request is that of the branch here is known there.
        let hears = [hears, cx.observe(&requests, |_, _, cx| cx.notify())];
        PullDocument {
            requests,
            folder,
            number,
            core,
            looked: None,
            refused: None,
            seen: None,
            turn: Turn::default(),
            reading: None,
            again: None,
            follow: Arc::new(Mutex::new(Follow::new(Instant::now()))),
            held: None,
            about: None,
            files: Vec::new(),
            files_of: Default::default(),
            others: Others::default(),
            reading_files: None,
            steps: Steps::default(),
            reading_steps: HashMap::new(),
            passed_open: false,
            text: Vec::new(),
            said: HashMap::new(),
            rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(300.)),
            comment,
            comments: Comments::default(),
            way: None,
            doing: None,
            lost: None,
            trouble: None,
            fixing: None,
            logs: HashMap::new(),
            marked_file: 0,
            file_keys: cx.focus_handle().tab_stop(true),
            focus: cx.focus_handle(),
            window: window.window_handle(),
            _hears: hears,
        }
    }

    fn github(&self) -> Option<GitHub> {
        Some(GitHub::new(self.core.clone()?, self.folder.clone()))
    }

    pub fn is_reading(&self) -> bool {
        self.turn.waits()
    }

    pub fn is_connected(&self) -> bool {
        self.core.is_some()
    }

    pub fn check(&self, id: u64) -> Option<&Check> {
        self.looked.as_ref()?.checks.iter().find(|check| check.id == id)
    }

    pub fn stand(&self) -> Option<Stand> {
        let looked = self.looked.as_ref()?;
        Some(stand(&looked.detail, looked.repo.may_write))
    }

    /// Its branch is the one that is checked out here. One of somebody's copy may only be called the same, unless GitHub's program says it is.
    pub fn is_here(&self, cx: &App) -> bool {
        let Some((looked, branch)) = self.looked.as_ref().zip(self.about.as_ref().and_then(|about| about.branch.as_ref())) else { return false };
        let entry = &looked.detail.entry;
        let of_branch = self.requests.read(cx).lists().and_then(|lists| lists.of_branch.as_ref());
        let is_told = of_branch.is_some_and(|of| of.number == entry.number);
        entry.head == *branch && (is_told || !entry.is_cross_repository && looked.repo.default_branch != entry.head)
    }

    /// What can be done with it now. The buttons, the keys and the menu go by this.
    pub fn may(&self, cx: &App) -> May {
        May::of(&Now {
            looked: self.looked.as_ref(),
            connected: self.is_connected(),
            busy: self.doing.is_some(),
            lost: self.lost.is_some(),
            here: self.is_here(cx),
            typed: self.looked.as_ref().is_some_and(|looked| self.comments.here.as_ref() == Some(&looked.repo.key())) && !self.typed(cx).is_empty(),
        })
    }

    /// A commit has come since the person has seen another one.
    pub fn has_new_commit(&self) -> bool {
        self.looked.as_ref().is_some_and(|looked| is_news(self.seen.as_ref(), looked))
    }

    /// Leads to the files of the new commit, which is seen then.
    pub fn see_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.seen = self.looked.as_ref().map(Seen::of);
        if let Some(at) = self.rows.iter().position(|row| *row == Row::Heading(Part::Files)) {
            self.list.scroll_to(ListOffset { item_ix: at, offset_in_item: px(0.) });
        }
        if self.files.is_empty() { &self.focus } else { &self.file_keys }.focus(window, cx);
        cx.notify();
    }

    /// Reads all of it.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let of_list = || Some(self.requests.read(cx).lists()?.repo.clone());
        let known = self.looked.as_ref().map(|looked| looked.repo.clone()).or_else(of_list);
        self.read_all(known, cx);
    }

    /// The same for somebody who has asked for it: with the repository, whose rules may be others by now. One press does as much as two.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !(self.is_reading() && matches!(self.reading, Some((true, _)))) {
            self.read_all(None, cx);
        }
    }

    fn read_all(&mut self, known: Option<Repo>, cx: &mut Context<Self>) {
        if let Some(github) = self.github() {
            self.wait_for(true, github.look(self.number, known), cx);
        }
    }

    /// Looks what has changed since.
    fn look(&mut self, cx: &mut Context<Self>) {
        match (self.github(), self.looked.clone()) {
            (Some(github), Some(looked)) => self.wait_for(false, github.again(looked, self.follow.clone()), cx),
            _ => self.read(cx),
        }
    }

    fn wait_for(&mut self, all: bool, asking: impl Future<Output = Answer<Looked>> + 'static, cx: &mut Context<Self>) {
        if self.held.is_none() {
            return;
        }
        let question = self.turn.begin();
        let task = cx.spawn(async move |this, cx| {
            let answer = asking.await;
            let _ = this.update(cx, |this, cx| {
                if this.turn.takes(question) {
                    this.take(answer, all, cx);
                }
            });
        });
        (self.reading, self.again) = (Some((all, task)), None);
        cx.notify();
    }

    fn take(&mut self, answer: Answer<Looked>, all: bool, cx: &mut Context<Self>) {
        let now = Instant::now();
        match answer {
            Ok(looked) => {
                // The folder has another remote, which Git had not told yet. The list is of the old one as well.
                if self.looked.as_ref().is_some_and(|before| !before.repo.is(&looked.repo.host, &looked.repo.name)) {
                    self.forget(cx);
                    self.read_list(true, cx);
                }
                if all {
                    followed(&self.follow).has_listed(now);
                }
                if looked.all {
                    self.steps.read_all();
                }
                self.seen = Some(Seen::or_first(self.seen.take(), &looked));
                self.take_text(&looked);
                self.take_files(&looked);
                let entry = looked.detail.entry.clone();
                (self.looked, self.refused) = (Some(looked), None);
                self.show_comment(cx);
                self.settle_lost(cx);
                self.lay_out(cx);
                self.read_files(cx);
                self.read_steps(!all, cx);
                self.requests.update(cx, |requests, cx| requests.hear(&entry, cx));
                cx.emit(DocumentEvent::Changed);
            }
            Err(refusal) => self.refused = Some(refusal),
        }
        let wait = followed(&self.follow).wait(self.looked.as_ref(), self.refused.as_ref(), now);
        self.again = wait.filter(|_| self.held.is_some()).map(|wait| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |this, cx| this.look(cx));
            })
        });
        cx.notify();
    }

    /// Git and the request can both tell of another repository before the window is free.
    fn show_comment(&self, cx: &mut Context<Self>) {
        if self.comments.here == self.looked.as_ref().map(|looked| looked.repo.key()) {
            return;
        }
        let (this, window) = (cx.weak_entity(), self.window);
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    let repo = this.looked.as_ref().map(|looked| looked.repo.key());
                    if this.comments.here != repo {
                        let typed = this.comment.read(cx).value().to_string();
                        let text = this.comments.turn_to(repo, typed);
                        this.comment.update(cx, |field, cx| field.set_value(text, window, cx));
                        cx.notify();
                    }
                });
            });
        });
    }

    /// The state can show a merge but not who merged or how.
    fn settle_lost(&mut self, cx: &mut Context<Self>) {
        let Some(lost) = self.lost.take() else { return };
        if self.looked.as_ref().is_some_and(|looked| lost.repo == looked.repo.key() && lost.was_made(looked)) {
            self.trouble = None;
            match lost.act {
                Act::Merge { .. } | Act::Close => self.read_list(false, cx),
                Act::Comment(text) => {
                    let (this, window) = (cx.weak_entity(), self.window);
                    cx.defer(move |cx| {
                        let _ = window.update(cx, |_, window, cx| this.update(cx, |this, cx| this.sent_comment(&lost.repo, &text, window, cx)));
                    });
                }
                Act::Checkout => {}
            }
        }
    }

    /// Texts that say the same as before stay what they are, with what is selected in them.
    fn take_text(&mut self, looked: &Looked) {
        if self.looked.as_ref().is_none_or(|before| before.detail.body != looked.detail.body) {
            let mut before = std::mem::take(&mut self.text).into_iter();
            let same = |piece: Piece| match before.next() {
                Some((text, view)) if text == piece => (text, view),
                _ => (piece, None),
            };
            self.text = pieces(&looked.detail.body).into_iter().map(same).collect();
        }
        self.said.retain(|at, (text, ..)| looked.detail.timeline.get(*at).is_some_and(|said| said.body == *text));
    }

    /// The files are those of a commit against a branch. Those that could not be read are tried again when all of the request is read.
    fn take_files(&mut self, looked: &Looked) {
        let of = (looked.sha.clone(), looked.detail.entry.base.clone());
        if self.files_of != of {
            (self.files_of, self.others, self.reading_files) = (of, Others::Come, None);
            self.files = looked.detail.files.clone();
            self.marked_file = 0;
        } else if looked.all && self.others == Others::Failed {
            self.others = Others::Come;
        }
    }

    /// The folder has another remote, so the request of this number is another one. What was typed stays.
    fn forget(&mut self, cx: &mut Context<Self>) {
        self.turn.end();
        (self.looked, self.refused, self.trouble, self.lost) = (None, None, None, None);
        (self.reading, self.again, self.reading_files, self.fixing, self.way) = (None, None, None, None, None);
        (self.files, self.files_of, self.others, self.marked_file) = Default::default();
        (self.steps, self.logs) = Default::default();
        self.reading_steps.clear();
        self.text.clear();
        self.said.clear();
        self.rows.clear();
        self.list.reset(0);
        self.show_comment(cx);
        cx.emit(DocumentEvent::Changed);
    }

    /// Git says something of the folder.
    fn hear(&mut self, repository: &Entity<watch::Repository>, cx: &mut Context<Self>) {
        let Some(about) = repository.read(cx).status().map(|status| About::of(status)) else { return };
        let before = self.about.replace(about.clone());
        if before.as_ref().is_some_and(|before| before.remote != about.remote) {
            self.forget(cx);
            self.read_all(None, cx);
        }
        if before != Some(about) {
            cx.notify();
        }
    }

    /// Makes the lines anew. Those that are still there keep their height, and the one at the top keeps its place.
    pub fn lay_out(&mut self, cx: &mut Context<Self>) {
        let Some(looked) = &self.looked else { return };
        let cut: Vec<bool> = self.text.iter().map(|(piece, _)| piece.is_cut).collect();
        let after = rows(looked, &cut, self.files.len(), self.passed_open);
        let write = self.comment.focus_handle(cx);
        let keys = |row: &Row| (*row == Row::Write).then(|| write.clone());
        let top = self.list.logical_scroll_top();
        let first = self.rows.get(top.item_ix).copied();
        for (old, new) in changes(&self.rows, &after) {
            self.list.splice_focusable(old, after[new].iter().map(keys));
        }
        // The text of a line that stays may be another one.
        self.list.remeasure();
        self.rows = after;
        if let Some(at) = first.and_then(|first| self.rows.iter().position(|row| *row == first)) {
            self.list.scroll_to(ListOffset { item_ix: at, offset_in_item: top.offset_in_item });
        }
        cx.notify();
    }

    /// The list that came with the request ends at the hundredth.
    fn read_files(&mut self, cx: &mut Context<Self>) {
        let Some((github, looked)) = self.github().zip(self.looked.as_ref()) else { return };
        let wanted = looked.detail.changed_files as usize;
        if self.files.len() >= wanted || self.others != Others::Come || self.reading_files.is_some() {
            return;
        }
        // Only whole pages are gone on from.
        let page = self.files.len() / super::gh::PAGE + 1;
        let asking = github.files(self.number, looked.repo.clone(), page, looked.sha.clone());
        self.reading_files = Some(cx.spawn(async move |this, cx| {
            let answer = asking.await;
            let _ = this.update(cx, |this, cx| {
                this.reading_files = None;
                match answer {
                    Ok(files) => {
                        if !files.is_empty() {
                            this.files.truncate((page - 1) * super::gh::PAGE);
                            this.files.extend(files);
                        }
                        if this.files.len() < wanted {
                            this.others = Others::OnGitHub;
                        }
                    }
                    Err(Refusal::Moved) => return this.read(cx),
                    Err(_) => this.others = Others::Failed,
                }
                this.lay_out(cx);
            });
        }));
    }

    /// Tries once more to read the files that could not be read.
    pub fn read_others(&mut self, cx: &mut Context<Self>) {
        self.others = Others::Come;
        self.read_files(cx);
        cx.notify();
    }

    /// Asks for the steps of what has failed, a few runs at a time. While checks run, what is asked `by_itself` has a limit in the hour.
    fn read_steps(&mut self, by_itself: bool, cx: &mut Context<Self>) {
        let Some((github, looked)) = self.github().zip(self.looked.as_ref()) else { return };
        let has_limit = by_itself && follow::runs(looked);
        while let Some(run) = self.steps.next(&looked.checks) {
            if has_limit && !followed(&self.follow).may_ask(Instant::now()) {
                return;
            }
            self.steps.begin(run, &looked.checks);
            let asking = github.steps(run, looked.repo.clone());
            let task = cx.spawn(async move |this, cx| {
                let answer = asking.await;
                let _ = this.update(cx, |this, cx| {
                    match answer {
                        Ok(steps) => this.steps.end(run, steps),
                        Err(_) => this.steps.failed(run),
                    }
                    this.reading_steps.remove(&run);
                    this.read_steps(by_itself, cx);
                    this.list.remeasure();
                    cx.notify();
                });
            });
            self.reading_steps.insert(run, task);
        }
    }

    pub fn way(&self, cx: &App) -> Way {
        let Some(looked) = &self.looked else { return Way::default() };
        looked.repo.way(self.way.or_else(|| BenchPrefs::get(cx).merge_ways.get(&looked.repo.key()).copied()))
    }

    pub fn choose_way(&mut self, way: Way, cx: &mut Context<Self>) {
        self.way = Some(way);
        cx.notify();
    }

    /// Asks whether it is to be merged, and merges what the question has named: that commit into that branch in that way, or nothing.
    pub fn merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(looked) = self.looked.as_ref().filter(|_| self.may(cx).merge) else { return };
        let named = Named::of(looked, self.way(cx));
        let title = t_with(cx, "Merge pull request #{{number}}", &[("number", Arg::Str(&self.number.to_string()))]);
        let about = super::draw::about_merge(looked, named.way, self.has_new_commit());
        let choice = Choice { title, about: SharedString::default(), more: Some(about), ways: vec![(t(cx, named.way.does()), ButtonVariant::Primary)] };
        let this = cx.weak_entity();
        confirm::ask_which(choice, window, cx, move |_, window, cx| {
            let _ = this.update(cx, |this, cx| match named.refused(this.looked.as_ref(), this.way(cx), this.may(cx)) {
                None => this.act(Doing::Merging, named.act(), window, cx),
                Some(refusal) => {
                    this.refuse(&refusal, cx);
                    this.read(cx);
                }
            });
        });
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(looked) = self.looked.as_ref().filter(|_| self.may(cx).close) else { return };
        let named = Named::of(looked, self.way(cx));
        let entry = &looked.detail.entry;
        let repo = identifier(&looked.repo.name);
        let branches = format!("{} → {}", identifier(&entry.head), identifier(&entry.base));
        let note = t(cx, "Its commits stay on the branch, and it can be opened again on GitHub.");
        let question = Question {
            title: t_with(cx, "Close pull request #{{number}} without merging", &[("number", Arg::Str(&self.number.to_string()))]),
            about: format!("{}\n{repo}\n{branches}\n{note}", one_line(&entry.title)).into(),
            confirm: t(cx, "Close without merging"),
            look: ButtonVariant::Danger,
        };
        let this = cx.weak_entity();
        confirm::ask(question, window, cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| {
                if let Some(refusal) = named.refuse_close(this.looked.as_ref(), this.may(cx)) {
                    this.refuse(&refusal, cx);
                    this.read(cx);
                } else {
                    this.act(Doing::Closing, Act::Close, window, cx);
                }
            });
        });
    }

    pub fn check_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may(cx).check_out {
            self.act(Doing::CheckingOut, Act::Checkout, window, cx);
        }
    }

    pub fn typed(&self, cx: &App) -> String {
        self.comment.read(cx).value().trim().to_owned()
    }

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may(cx).comment {
            self.act(Doing::Sending, Act::Comment(self.typed(cx)), window, cx);
        }
    }

    /// Does it, says why when it was not done, and looks how it stands then.
    fn act(&mut self, doing: Doing, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some((github, looked)) = self.github().zip(self.looked.as_ref()).filter(|_| self.doing.is_none()) else { return };
        let work = github.act(self.number, act.clone(), looked.repo.clone());
        let lost = Lost::new(act, Some(looked));
        let sent = lost.clone();
        self.trouble = None;
        cx.emit(DocumentEvent::Kept);
        let task = cx.spawn_in(window, async move |this, cx| {
            let answer = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.doing = None;
                match answer {
                    Ok(()) => this.done(sent, window, cx),
                    Err(refusal) => {
                        this.refuse(&refusal, cx);
                        this.lost = refusal.is_lost().then_some(sent);
                    }
                }
                this.read(cx);
                cx.notify();
            });
        });
        self.doing = Some((doing, lost, task));
        cx.notify();
    }

    /// Says why something was not done.
    fn refuse(&mut self, refusal: &Refusal, cx: &mut Context<Self>) {
        let (words, detail) = refusal.words(cx);
        let is_in_the_way = *refusal == Refusal::Git(super::super::changes_view::git::Refusal::InTheWay);
        self.trouble = Some(Trouble { words, detail, is_in_the_way, is_of_message: false });
        cx.notify();
    }

    /// What was typed since then is another comment.
    fn sent_comment(&mut self, repo: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.comments.here.as_deref() == Some(repo) && self.typed(cx) == text {
            self.comment.update(cx, |comment, cx| comment.set_value("", window, cx));
        } else if self.comments.kept.get(repo).is_some_and(|kept| kept.trim() == text) {
            self.comments.kept.remove(repo);
            cx.emit(DocumentEvent::Changed);
        }
    }

    fn done(&mut self, sent: Lost, window: &mut Window, cx: &mut Context<Self>) {
        match sent.act {
            Act::Comment(text) => self.sent_comment(&sent.repo, &text, window, cx),
            Act::Merge { way, .. } => {
                BenchPrefs::update(cx, |prefs| {
                    prefs.merge_ways.insert(sent.repo, way);
                });
                self.read_list(false, cx);
            }
            Act::Close => self.read_list(false, cx),
            _ => {}
        }
    }

    fn read_list(&self, anew: bool, cx: &mut Context<Self>) {
        if let Some(about) = self.requests.read(cx).for_list(self.held.is_some(), self.about.as_ref()) {
            self.requests.update(cx, |requests, cx| requests.read(about, anew, cx));
        }
    }

    /// Writes into the message field what failed, for the person to send. The end of the log is read for it first, where there is one.
    pub fn fix(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((github, looked)) = self.github().zip(self.looked.as_ref()).filter(|_| self.fixing.is_none()) else { return };
        let Some(check) = self.check(id).cloned() else { return };
        cx.emit(DocumentEvent::Kept);
        let job = check.job.map(|(_, job)| job);
        let steps = job.map(|job| self.steps.of(job).to_vec()).unwrap_or_default();
        let fix = ToFix { entry: looked.detail.entry.clone(), check, steps };
        let Some(job) = job.filter(|job| !self.logs.contains_key(job)) else {
            return self.ask_to_fix(fix, window, cx);
        };
        let (reading, asked) = (github.log(job, looked.repo.clone()), place(window, cx));
        // The line may break under a very long log. It is not asked for a second time, and the message says what else is known.
        self.logs.insert(job, Vec::new());
        let task = cx.spawn_in(window, async move |this, cx| {
            let (log, may_ask_again) = match reading.await {
                Ok(log) => (log, false),
                Err(refusal) => (String::new(), !refusal.is_unreachable()),
            };
            let lines = cx.background_spawn(async move { end_of_log(&log) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.fixing = None;
                this.logs.insert(job, lines);
                if place(window, cx) == asked {
                    this.ask_to_fix(fix, window, cx);
                } else {
                    // The log is kept, so the next press writes at once.
                    let words = t(cx, "You have gone to another conversation, so nothing was written there. Press “Fix with Coy” again to write it here.");
                    this.trouble = Some(Trouble { words, detail: None, is_in_the_way: false, is_of_message: true });
                }
                if may_ask_again {
                    this.logs.remove(&job);
                }
                cx.notify();
            });
        });
        self.fixing = Some((id, task));
        cx.notify();
    }

    fn ask_to_fix(&mut self, fix: ToFix, window: &mut Window, cx: &mut Context<Self>) {
        self.trouble.take_if(|trouble| trouble.is_of_message);
        let lines = fix.check.job.and_then(|(_, job)| self.logs.get(&job)).map(Vec::as_slice).unwrap_or_default();
        let failure = Failure { check: &fix.check, steps: &fix.steps, lines };
        let words = to_fix(&cx.global::<I18n>().0, &fix.entry, &failure, self.is_here(cx));
        to_prompt(ForPrompt::Lines(words), window, cx);
        cx.notify();
    }

    pub fn turn_passed(&mut self, cx: &mut Context<Self>) {
        self.passed_open = !self.passed_open;
        self.lay_out(cx);
    }

    pub fn open_file(&mut self, at: usize, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.files.get(at) else { return };
        self.marked_file = at;
        // The diff that is only looked at would take the place of a request that is only looked at.
        cx.emit(DocumentEvent::Kept);
        let Some(repo) = self.looked.as_ref().map(|looked| &looked.repo) else { return };
        let (repo, host) = (repo.name.clone().into(), repo.host.clone().into());
        let of = DiffOf::Pull { file: PullFile { host, repo, number: self.number, name: file.path.clone().into(), page: page_of(at) } };
        let key = DocumentKey::Diff { of };
        super::super::open(&self.folder, if keep { Open::keep(key) } else { Open::glance(key) }, window, cx);
        cx.notify();
    }

    fn step_file(&mut self, down: bool, cx: &mut Context<Self>) {
        let last = self.files.len().saturating_sub(1);
        self.marked_file = if down { (self.marked_file + 1).min(last) } else { self.marked_file.saturating_sub(1) };
        if let Some(at) = self.rows.iter().position(|row| *row == Row::File(self.marked_file)) {
            self.list.scroll_to_reveal_item(at);
        }
        cx.notify();
    }

    fn scroll(&mut self, by: Pixels, cx: &mut Context<Self>) {
        self.list.scroll_by(by);
        cx.notify();
    }

    /// What the keys do in it, around what it draws.
    pub fn with_keys(&self, frame: Div, cx: &mut Context<Self>) -> Div {
        let page = |this: &Self| this.list.viewport_bounds().size.height * 0.9;
        frame
            .key_context(PULL)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ScrollUp, _, cx| this.scroll(px(-60.), cx)))
            .on_action(cx.listener(|this, _: &ScrollDown, _, cx| this.scroll(px(60.), cx)))
            .on_action(cx.listener(move |this, _: &PageUp, _, cx| this.scroll(-page(this), cx)))
            .on_action(cx.listener(move |this, _: &PageDown, _, cx| this.scroll(page(this), cx)))
            .on_action(cx.listener(|this, _: &ToTop, _, cx| {
                this.list.scroll_to(ListOffset::default());
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToEnd, _, cx| {
                this.list.scroll_to_end();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Reload, _, cx| this.refresh(cx)))
            .on_action(cx.listener(|this, _: &NextFile, _, cx| this.step_file(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousFile, _, cx| this.step_file(false, cx)))
            .on_action(cx.listener(|this, _: &OpenFile, window, cx| this.open_file(this.marked_file, true, window, cx)))
    }

    pub fn url(&self) -> Option<&str> {
        self.looked.as_ref().map(|looked| looked.detail.entry.url.as_str()).filter(|url| !url.is_empty())
    }

    /// The ways to merge, and what else can be done with the request.
    pub fn more(&self, menu: PopupMenu, with_ways: bool, cx: &mut Context<Self>) -> PopupMenu {
        more(cx.weak_entity(), self.offers(with_ways, cx), menu, cx)
    }

    pub fn offers(&self, with_ways: bool, cx: &App) -> Offers {
        let open = self.looked.as_ref().is_some_and(|looked| matches!(looked.detail.entry.state(), State::Open | State::Draft));
        let ways = self.looked.as_ref().filter(|_| with_ways && open).map(|looked| looked.repo.ways.clone()).unwrap_or_default();
        Offers { ways, way: self.way(cx), idle: self.doing.is_none(), may: self.may(cx), open, url: self.url().unwrap_or_default().to_owned() }
    }

    fn text_of(&self, said: &Said) -> bool {
        !said.body.is_empty()
    }

    /// The text of a comment, made when it is first drawn, and whether there is more of it on GitHub.
    pub fn said_text(&mut self, at: usize, cx: &mut Context<Self>) -> Option<(Entity<TextViewState>, bool)> {
        let said = self.looked.as_ref()?.detail.timeline.get(at).filter(|said| self.text_of(said))?;
        let (_, is_cut, text) = self.said.entry(at).or_insert_with(|| {
            let piece = beginning(&said.body);
            (said.body.clone(), piece.is_cut, cx.new(|cx| TextViewState::markdown(&piece.text, cx)))
        });
        Some((text.clone(), *is_cut))
    }

    /// The same for a piece of the description.
    pub fn text_piece(&mut self, at: usize, cx: &mut Context<Self>) -> Option<Entity<TextViewState>> {
        let (text, view) = self.text.get_mut(at)?;
        Some(view.get_or_insert_with(|| cx.new(|cx| TextViewState::markdown(&text.text, cx))).clone())
    }
}

/// What the menu of a request offers, as it is when the menu is made.
#[derive(Clone)]
pub(super) struct Offers {
    ways: Vec<Way>,
    way: Way,
    idle: bool,
    may: May,
    open: bool,
    url: String,
}

/// What an entry of the menu does.
type Does = fn(&mut PullDocument, &mut Window, &mut Context<PullDocument>);

pub(super) fn more(this: WeakEntity<PullDocument>, offers: Offers, mut menu: PopupMenu, cx: &App) -> PopupMenu {
    let Offers { ways, way, idle, may, open, url } = offers;
    let any = !ways.is_empty();
    for one in ways {
        let this = this.clone();
        menu = menu.item(PopupMenuItem::new(t(cx, one.label())).checked(one == way).disabled(!idle).on_click(move |_, _, cx| {
            let _ = this.update(cx, |this, cx| this.choose_way(one, cx));
        }));
    }
    if any {
        menu = menu.separator();
    }
    let item = |label: &str, enabled: bool, does: Does| {
        let this = this.clone();
        PopupMenuItem::new(t(cx, label)).disabled(!enabled).on_click(move |_, window, cx| {
            let _ = this.update(cx, |this, cx| does(this, window, cx));
        })
    };
    let (copied, leads) = (url.clone(), url);
    let menu = menu
        .item(item("Check out the branch here", may.check_out, PullDocument::check_out))
        .separator()
        .item(PopupMenuItem::new(t(cx, "Copy link")).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))))
        .item(PopupMenuItem::new(t(cx, "Open on GitHub")).on_click(move |event, window, cx| page::follow(&leads, event.modifiers().control, window, cx)));
    if open { menu.separator().item(item("Close without merging…", may.close, PullDocument::close)) } else { menu }
}

impl EventEmitter<DocumentEvent> for PullDocument {}

impl Focusable for PullDocument {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Document for PullDocument {
    fn title(&self, _: &App) -> SharedString {
        match &self.looked {
            Some(looked) => format!("#{} {}", self.number, one_line(&looked.detail.entry.title)).into(),
            None => format!("#{}", self.number).into(),
        }
    }

    fn icon(&self, _: &App) -> Icon {
        super::draw::sign(self.looked.as_ref().map_or(State::Open, |looked| looked.detail.entry.state()))
    }

    fn unsaved(&self, cx: &App) -> bool {
        !self.typed(cx).is_empty() || self.comments.kept.values().any(|text| !text.trim().is_empty())
    }

    fn menu(&mut self, menu: PopupMenu, _: &mut Window, cx: &mut Context<Self>) -> PopupMenu {
        if self.looked.is_none() { menu } else { self.more(menu, false, cx).separator() }
    }

    fn closing(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Closing {
        if !self.unsaved(cx) {
            return Closing::Now;
        }
        Closing::ask(Question {
            title: t(cx, "Discard the comment"),
            about: t(cx, "You have written a comment and not sent it. It is lost when this tab closes."),
            confirm: t(cx, "Discard"),
            look: ButtonVariant::Danger,
        })
    }

    fn shown(&mut self, shown: bool, _: &mut Window, cx: &mut Context<Self>) {
        if self.held.is_some() != shown {
            self.requests.update(cx, |requests, _| requests.set_beside(shown));
        }
        if !shown {
            self.turn.end();
            (self.held, self.reading, self.again, self.reading_files) = (None, None, None, None);
            self.steps.stop();
            self.reading_steps.clear();
            return;
        }
        let repository = watch::repository(&self.folder, cx);
        let hears = cx.observe(&repository, |this, repository, cx| this.hear(&repository, cx));
        self.held = Some((repository.clone(), hears));
        self.hear(&repository, cx);
        if !self.is_reading() {
            self.read(cx);
        }
    }

    fn set_core(&mut self, core: Option<Core>, _: &mut Window, cx: &mut Context<Self>) {
        // The answers of the old connection do not come any more.
        self.turn.end();
        (self.core, self.reading, self.again, self.reading_files) = (core, None, None, None);
        self.steps.stop();
        self.reading_steps.clear();
        if let Some((_, lost, _)) = self.doing.take() {
            self.refuse(&Refusal::Unsure, cx);
            self.lost = Some(lost);
        }
        self.read(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::super::model::{Detail, Entry, Repo, Tally, Went};
    use super::*;

    fn looked(checks: &[(u64, Went)], total: u64, files: u64, said: usize) -> Looked {
        let check = |(id, went): &(u64, Went)| Check { id: *id, name: id.to_string(), went: *went, url: String::new(), job: None, title: None, took: None };
        let entry = Entry { number: 7, checks: Tally { total, ..Tally::default() }, ..Entry::default() };
        let detail = Detail { entry, changed_files: files, timeline: vec![Said::default(); said], ..Detail::default() };
        Looked { all: true, sha: "a".into(), listed: detail.entry.checks, detail, checks: checks.iter().map(check).collect(), repo: Repo::default() }
    }

    #[test]
    fn a_comment_stays_with_its_repository() {
        let mut comments = Comments::default();
        let repo = |host: &str, name: &str| Some(Repo { host: host.into(), name: name.into(), ..Repo::default() }.key());
        let here = repo("github.com", "o/n");
        let other = repo("github.com", "o/m");
        let elsewhere = repo("git.example", "o/n");
        assert_eq!(comments.turn_to(here.clone(), String::new()), "");
        assert_eq!(comments.turn_to(other.clone(), "  mine\n".into()), "");
        assert_eq!(comments.turn_to(None, "another".into()), "");
        assert_eq!(comments.turn_to(elsewhere, String::new()), "");
        assert_eq!(comments.turn_to(here, "third".into()), "  mine\n");
        assert_eq!(comments.turn_to(other, String::new()), "another");
    }

    #[test]
    fn what_failed_stands_open_and_what_passed_in_one_line() {
        let checks = [(1, Went::Failed), (2, Went::Running), (3, Went::Passed), (4, Went::Skipped)];
        let looked = looked(&checks, 6, 3, 1);
        let head = [Row::Heading(Part::Checks), Row::Failed(1), Row::Going(2), Row::Passed];
        let rest = [
            Row::Elsewhere,
            Row::Heading(Part::Text),
            Row::Text(0),
            Row::Heading(Part::Files),
            Row::File(0),
            Row::File(1),
            Row::MoreFiles,
            Row::Heading(Part::Said),
            Row::Said(0),
            Row::Write,
        ];
        assert_eq!(rows(&looked, &[false], 2, false), [&head[..], &rest].concat(), "two checks and a file are still to be told of");
        assert_eq!(rows(&looked, &[false], 2, true), [&head[..], &[Row::Fine(3), Row::Fine(4)], &rest].concat());
        let empty =
            [Row::Heading(Part::Checks), Row::NoChecks, Row::Heading(Part::Text), Row::NoText, Row::Heading(Part::Files), Row::Heading(Part::Said), Row::Write];
        assert_eq!(rows(&self::looked(&[], 0, 0, 0), &[], 0, true), empty);
        let cut = rows(&self::looked(&[], 0, 0, 0), &[false, true, false], 0, true);
        assert_eq!(cut[3..7], [Row::Text(0), Row::Text(1), Row::Rest(1), Row::Text(2)], "what is left out is said where it is missing");
    }

    /// What the list keeps of its heights and its place hangs on that only what is another one is put anew.
    #[test]
    fn new_facts_touch_only_the_lines_that_they_change() {
        let before = rows(&looked(&[(1, Went::Running), (2, Went::Passed)], 2, 300, 1), &[false], 300, true);
        let after = rows(&looked(&[(1, Went::Failed), (2, Went::Passed)], 2, 300, 2), &[false], 300, true);
        let changed = changes(&before, &after);
        let mut made = before.clone();
        for (old, new) in &changed {
            made.splice(old.clone(), after[new.clone()].iter().copied());
        }
        assert_eq!(made, after);
        let touched: usize = changed.iter().map(|(old, new)| old.len() + new.len()).sum();
        assert_eq!(touched, 3, "the check, and the new comment: {changed:?}");
        assert!(changes(&after, &after).is_empty());
    }
}
