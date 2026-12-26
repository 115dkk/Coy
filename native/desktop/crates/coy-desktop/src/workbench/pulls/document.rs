//! A pull request as a document: how it stands and the button that merges it at the top, and below that the checks, the description, the files
//! and what was said, in one list of which only what is seen is drawn.
//!
//! It is read when it is shown and with its button, and every half minute while checks run and somebody looks. What comes then changes the
//! lines that say something else and no other: what is open stays open, the place stays where it is, and what is typed stays typed.
//!
//! What is merged is the commit that was read before anything of it was shown (`gh.rs`). When there is another one by then, GitHub refuses, and
//! the document shows what came.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::Duration;

use coy_i18n::Arg;
use gpui_kit::component::Icon;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;

use super::super::document::{AnyDocument, Closing, DiffOf, Document, DocumentEvent, DocumentKey, Open, PullFile};
use super::super::folder::Folder;
use super::super::{BenchPrefs, ForPrompt, page, to_prompt, watch};
use super::gh::{Act, GitHub, Looked, Refusal};
use super::known::{Requests, Turn, requests};
use super::model::{Check, Failure, File, Piece, Said, Stand, State, Way, beginning, end_of_log, one_line, pieces, stand, to_fix};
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

/// How often it is read while checks run.
const AGAIN: Duration = Duration::from_secs(30);
/// GitHub needs a moment to find out whether something can be merged, and is asked so many times whether it knows.
const SOON: Duration = Duration::from_secs(4);
const TIMES: usize = 6;
/// The steps are asked for of so many runs.
const RUNS: usize = 6;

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

/// So many checks are in GitHub's numbers and not in its list.
pub(super) fn elsewhere(looked: &Looked) -> u64 {
    looked.detail.entry.checks.total.saturating_sub(looked.checks.len() as u64)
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
}

pub(super) struct PullDocument {
    pub folder: Folder,
    pub number: u64,
    core: Option<Core>,
    requests: Entity<Requests>,
    pub looked: Option<Looked>,
    pub refused: Option<Refusal>,
    turn: Turn,
    reading: Option<Task<()>>,
    /// Reads it again after a while.
    again: Option<Task<()>>,
    /// How often GitHub was asked in a row whether it can be merged.
    asked: usize,
    /// While it is shown.
    held: Option<(Entity<watch::Repository>, Subscription)>,
    /// The branch that is checked out in the folder.
    branch: Option<String>,
    pub files: Vec<File>,
    /// The commit whose files these are.
    files_of: String,
    /// The rest of them could not be read.
    pub files_cut: bool,
    reading_files: Option<Task<()>>,
    /// The steps of a job that failed.
    pub steps: HashMap<u64, Vec<String>>,
    /// The runs that were asked for them.
    asked_runs: HashSet<u64>,
    reading_steps: Vec<Task<()>>,
    pub passed_open: bool,
    /// The pieces of the description, each with its text once it was drawn.
    pub text: Vec<(Piece, Option<Entity<TextViewState>>)>,
    pub said: HashMap<usize, (String, Entity<TextViewState>)>,
    pub rows: Vec<Row>,
    pub list: ListState,
    pub comment: Entity<TextareaState>,
    /// The way to merge that was chosen here.
    way: Option<Way>,
    pub doing: Option<(Doing, Task<()>)>,
    pub trouble: Option<Trouble>,
    /// The check whose log is read for the message.
    pub fixing: Option<(u64, Task<()>)>,
    /// The end of the logs that were read, by the job; empty for one that could not be.
    logs: HashMap<u64, Vec<String>>,
    pub marked_file: usize,
    pub file_keys: FocusHandle,
    pub focus: FocusHandle,
    _hears: Subscription,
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
        PullDocument {
            requests: requests(&folder, cx),
            folder,
            number,
            core,
            looked: None,
            refused: None,
            turn: Turn::default(),
            reading: None,
            again: None,
            asked: 0,
            held: None,
            branch: None,
            files: Vec::new(),
            files_of: String::new(),
            files_cut: false,
            reading_files: None,
            steps: HashMap::new(),
            asked_runs: HashSet::new(),
            reading_steps: Vec::new(),
            passed_open: false,
            text: Vec::new(),
            said: HashMap::new(),
            rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(300.)),
            comment,
            way: None,
            doing: None,
            trouble: None,
            fixing: None,
            logs: HashMap::new(),
            marked_file: 0,
            file_keys: cx.focus_handle().tab_stop(true),
            focus: cx.focus_handle(),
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

    /// Its branch is the one that is checked out here. One of somebody else's copy may only be called the same.
    pub fn is_here(&self) -> bool {
        let of = |looked: &Looked| Some(&looked.detail.entry.head) == self.branch.as_ref() && looked.repo.default_branch != looked.detail.entry.head;
        self.looked.as_ref().is_some_and(of)
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        let Some(github) = self.github().filter(|_| self.held.is_some()) else { return };
        let known = self.looked.as_ref().map(|looked| looked.repo.clone()).or_else(|| Some(self.requests.read(cx).lists()?.repo.clone()));
        let question = self.turn.begin();
        let asking = github.look(self.number, known);
        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = asking.await;
            let _ = this.update(cx, |this, cx| {
                if this.turn.takes(question) {
                    this.take(answer, cx);
                }
            });
        }));
        cx.notify();
    }

    fn take(&mut self, answer: Result<Looked, Refusal>, cx: &mut Context<Self>) {
        match answer {
            Ok(looked) => {
                self.take_text(&looked);
                if self.files_of != looked.sha {
                    (self.files_of, self.files_cut, self.reading_files) = (looked.sha.clone(), false, None);
                    self.files = looked.detail.files.clone();
                    self.marked_file = 0;
                }
                (self.looked, self.refused) = (Some(looked), None);
                self.lay_out(cx);
                self.read_files(cx);
                self.read_steps(cx);
                cx.emit(DocumentEvent::Changed);
            }
            Err(refusal) => self.refused = Some(refusal),
        }
        self.look_again(cx);
        cx.notify();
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
        self.said.retain(|at, (text, _)| looked.detail.timeline.get(*at).is_some_and(|said| said.body == *text));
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

    fn look_again(&mut self, cx: &mut Context<Self>) {
        let runs = self.looked.as_ref().is_some_and(|looked| looked.detail.entry.checks.pending > 0 || looked.checks.iter().any(|check| check.went.goes_on()));
        let unknown = self.refused.is_none() && self.stand() == Some(Stand::Unknown) && self.asked < TIMES;
        self.asked = if unknown { self.asked + 1 } else { 0 };
        let wait = if unknown { Some(SOON) } else { runs.then_some(AGAIN) };
        self.again = wait.filter(|_| self.held.is_some()).map(|wait| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |this, cx| this.read(cx));
            })
        });
    }

    /// The list that came with the request ends at the hundredth.
    fn read_files(&mut self, cx: &mut Context<Self>) {
        let Some((github, looked)) = self.github().zip(self.looked.as_ref()) else { return };
        let wanted = looked.detail.changed_files as usize;
        if self.files.len() >= wanted || self.files_cut || self.reading_files.is_some() {
            return;
        }
        let (number, repo) = (self.number, looked.repo.clone());
        // Only whole pages are gone on from.
        let mut page = self.files.len() / super::gh::PAGE + 1;
        self.reading_files = Some(cx.spawn(async move |this, cx| {
            loop {
                let answer = github.files(number, repo.clone(), page).await;
                let goes_on = this.update(cx, |this, cx| {
                    let more = match answer {
                        Ok((files, more)) if !files.is_empty() => {
                            this.files.truncate((page - 1) * super::gh::PAGE);
                            this.files.extend(files);
                            more && page < super::gh::FILE_PAGES
                        }
                        _ => false,
                    };
                    if !more {
                        // GitHub lists three thousand at most.
                        (this.reading_files, this.files_cut) = (None, this.files.len() < wanted);
                    }
                    this.lay_out(cx);
                    more
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
                page += 1;
            }
        }));
    }

    fn read_steps(&mut self, cx: &mut Context<Self>) {
        let Some((github, looked)) = self.github().zip(self.looked.as_ref()) else { return };
        let failed = looked.checks.iter().filter(|check| check.went.has_failed()).filter_map(|check| check.job);
        let runs: Vec<u64> = failed.filter(|(_, job)| !self.steps.contains_key(job)).map(|(run, _)| run).collect();
        for run in runs {
            if self.asked_runs.len() >= RUNS * 4 || self.reading_steps.len() >= RUNS || !self.asked_runs.insert(run) {
                continue;
            }
            let asking = github.steps(run, looked.repo.clone());
            self.reading_steps.push(cx.spawn(async move |this, cx| {
                let answer = asking.await;
                let _ = this.update(cx, |this, cx| {
                    this.steps.extend(answer.unwrap_or_default().into_iter().filter(|(_, steps)| !steps.is_empty()));
                    this.list.remeasure();
                    cx.notify();
                });
            }));
        }
    }

    pub fn way(&self, cx: &App) -> Way {
        let Some(looked) = &self.looked else { return Way::default() };
        looked.repo.way(self.way.or_else(|| BenchPrefs::get(cx).merge_ways.get(&looked.repo.name).copied()))
    }

    pub fn choose_way(&mut self, way: Way, cx: &mut Context<Self>) {
        self.way = Some(way);
        cx.notify();
    }

    /// Asks whether it is to be merged, and merges the commit that is shown now, whatever comes while the question stands there.
    pub fn merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let can = matches!(self.stand(), Some(Stand::Ready | Stand::ReadyBut(_)));
        let Some(looked) = self.looked.as_ref().filter(|_| can && self.doing.is_none()) else { return };
        let (sha, way, name) = (looked.sha.clone(), self.way(cx), looked.repo.name.clone());
        let title = t_with(cx, "Merge pull request #{{number}}", &[("number", Arg::Str(&self.number.to_string()))]);
        let about = super::draw::about_merge(looked, way);
        let choice = Choice { title, about: SharedString::default(), more: Some(about), ways: vec![(t(cx, way.does()), ButtonVariant::Primary)] };
        let this = cx.weak_entity();
        confirm::ask_which(choice, window, cx, move |_, window, cx| {
            let _ = this.update(cx, |this, cx| {
                BenchPrefs::update(cx, |prefs| {
                    prefs.merge_ways.insert(name, way);
                });
                this.act(Doing::Merging, Act::Merge { sha, way }, window, cx);
            });
        });
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(looked) = self.looked.as_ref().filter(|_| self.doing.is_none()) else { return };
        let question = Question {
            title: t_with(cx, "Close pull request #{{number}} without merging", &[("number", Arg::Str(&self.number.to_string()))]),
            about: format!("{}\n{}", one_line(&looked.detail.entry.title), t(cx, "Its commits stay on the branch, and it can be opened again on GitHub."))
                .into(),
            confirm: t(cx, "Close without merging"),
            look: ButtonVariant::Danger,
        };
        let this = cx.weak_entity();
        confirm::ask(question, window, cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| this.act(Doing::Closing, Act::Close, window, cx));
        });
    }

    pub fn check_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.act(Doing::CheckingOut, Act::Checkout, window, cx);
    }

    pub fn typed(&self, cx: &App) -> String {
        self.comment.read(cx).value().trim().to_owned()
    }

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        if !typed.is_empty() {
            self.act(Doing::Sending, Act::Comment(typed), window, cx);
        }
    }

    /// Does it, says why when it was not done, and looks how it stands then.
    fn act(&mut self, doing: Doing, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some((github, looked)) = self.github().zip(self.looked.as_ref()).filter(|_| self.doing.is_none()) else { return };
        let work = github.act(self.number, act.clone(), looked.repo.clone());
        self.trouble = None;
        cx.emit(DocumentEvent::Kept);
        let task = cx.spawn_in(window, async move |this, cx| {
            let answer = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.doing = None;
                match answer {
                    Ok(()) => this.done(act, window, cx),
                    Err(refusal) => {
                        let (words, detail) = refusal.words(cx);
                        let is_in_the_way = refusal == Refusal::Git(super::super::changes_view::git::Refusal::InTheWay);
                        this.trouble = Some(Trouble { words, detail, is_in_the_way });
                        if refusal == Refusal::Moved {
                            this.read_list(cx);
                        }
                    }
                }
                this.read(cx);
                cx.notify();
            });
        });
        self.doing = Some((doing, task));
        cx.notify();
    }

    fn done(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            // What was typed since then is another comment.
            Act::Comment(sent) if self.typed(cx) == sent => self.comment.update(cx, |comment, cx| comment.set_value("", window, cx)),
            Act::Merge { .. } | Act::Close => self.read_list(cx),
            _ => {}
        }
    }

    fn read_list(&self, cx: &mut Context<Self>) {
        let branch = self.branch.clone();
        self.requests.update(cx, |requests, cx| requests.read(branch, cx));
    }

    /// Writes into the message field what failed, for the person to send. The end of the log is read for it first, where there is one.
    pub fn fix(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((github, looked)) = self.github().zip(self.looked.as_ref()).filter(|_| self.fixing.is_none()) else { return };
        let Some(job) = self.check(id).and_then(|check| check.job).map(|(_, job)| job).filter(|job| !self.logs.contains_key(job)) else {
            return self.ask_to_fix(id, window, cx);
        };
        let reading = github.log(job, looked.repo.clone());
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
                this.ask_to_fix(id, window, cx);
                if may_ask_again {
                    this.logs.remove(&job);
                }
                cx.notify();
            });
        });
        self.fixing = Some((id, task));
        cx.notify();
    }

    fn ask_to_fix(&self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(looked), Some(check)) = (&self.looked, self.check(id)) else { return };
        let job = check.job.map(|(_, job)| job);
        let of = |known: &HashMap<u64, Vec<String>>| job.and_then(|job| known.get(&job).cloned()).unwrap_or_default();
        let (steps, lines) = (of(&self.steps), of(&self.logs));
        let words = to_fix(&cx.global::<I18n>().0, &looked.detail.entry, &Failure { check, steps: &steps, lines: &lines }, self.is_here());
        to_prompt(ForPrompt::Lines(words), window, cx);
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
        let of = DiffOf::Pull { file: PullFile { number: self.number, name: file.path.clone().into(), page: page_of(at) } };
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
            .on_action(cx.listener(|this, _: &Reload, _, cx| this.read(cx)))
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
        let may_write = self.looked.as_ref().is_some_and(|looked| looked.repo.may_write != Some(false));
        Offers { ways, way: self.way(cx), idle: self.doing.is_none(), is_here: self.is_here(), open, may_write, url: self.url().unwrap_or_default().to_owned() }
    }

    fn text_of(&self, said: &Said) -> bool {
        !said.body.is_empty()
    }

    /// The text of a comment, made when it is first drawn, and whether there is more of it on GitHub.
    pub fn said_text(&mut self, at: usize, cx: &mut Context<Self>) -> Option<(Entity<TextViewState>, bool)> {
        let said = self.looked.as_ref()?.detail.timeline.get(at).filter(|said| self.text_of(said))?;
        let (body, piece) = (said.body.clone(), beginning(&said.body));
        let text = self.said.entry(at).or_insert_with(|| (body, cx.new(|cx| TextViewState::markdown(&piece.text, cx)))).1.clone();
        Some((text, piece.is_cut))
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
    is_here: bool,
    open: bool,
    may_write: bool,
    url: String,
}

/// What an entry of the menu does.
type Does = fn(&mut PullDocument, &mut Window, &mut Context<PullDocument>);

pub(super) fn more(this: WeakEntity<PullDocument>, offers: Offers, mut menu: PopupMenu, cx: &App) -> PopupMenu {
    let Offers { ways, way, idle, is_here, open, may_write, url } = offers;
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
        .item(item("Check out the branch here", idle && open && !is_here, PullDocument::check_out))
        .separator()
        .item(PopupMenuItem::new(t(cx, "Copy link")).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))))
        .item(PopupMenuItem::new(t(cx, "Open on GitHub")).on_click(move |event, window, cx| page::follow(&leads, event.modifiers().control, window, cx)));
    if open { menu.separator().item(item("Close without merging…", idle && may_write, PullDocument::close)) } else { menu }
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
        !self.typed(cx).is_empty()
    }

    fn menu(&mut self, menu: PopupMenu, _: &mut Window, cx: &mut Context<Self>) -> PopupMenu {
        if self.looked.is_none() { menu } else { self.more(menu, false, cx).separator() }
    }

    fn closing(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Closing {
        if self.typed(cx).is_empty() {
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
        if !shown {
            self.turn.end();
            (self.held, self.reading, self.again, self.reading_files) = (None, None, None, None);
            self.reading_steps.clear();
            return;
        }
        let repository = watch::repository(&self.folder, cx);
        let branch_of = |repository: &watch::Repository| repository.status().filter(|status| !status.detached).map(|status| status.branch.clone());
        let hears = cx.observe(&repository, move |this, repository, cx| {
            let branch = branch_of(repository.read(cx));
            if this.branch != branch {
                this.branch = branch;
                cx.notify();
            }
        });
        self.branch = branch_of(repository.read(cx));
        self.held = Some((repository, hears));
        // The runs that were being asked for their steps are asked again.
        self.asked_runs.clear();
        self.read(cx);
    }

    fn set_core(&mut self, core: Option<Core>, _: &mut Window, cx: &mut Context<Self>) {
        // The answers of the old connection do not come any more. What was being done is seen when it is read.
        self.turn.end();
        (self.core, self.reading, self.again, self.doing, self.reading_files) = (core, None, None, None, None);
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
        Looked { sha: "a".into(), detail, checks: checks.iter().map(check).collect(), repo: Repo::default() }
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
