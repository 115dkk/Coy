//! A search in the files of the folder, in the side panel (SearchPane.tsx): the field with its three switches, the files that are looked in or
//! left out, what was found by file with the found part marked in its line, and something else in its place. It looks while one types. The
//! last search stays with the folder.
//!
//! The core answers a question in one piece, which can take seconds. It ends when nobody waits for it any more, so another question, a view that
//! is closed and another folder drop the one before (`Disk::search`). It looks in 50 000 files at most and in none over 2 MB, and says when
//! it left some out, which the view says too, whatever was found (`textsearch.rs`, `walk.rs`, tried on 2026-12-23).
//!
//! `results.rs` knows the list, `replace.rs` makes the new texts, `draw.rs` draws.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::{Value, json};

use super::document::{DocumentKey, Open, Spot};
use super::folder::{FilePath, Folder};
use super::fs::{Answer, Content, Disk, ReadOnly, Trouble, can_be_written, is_marker};
use super::side::{AnySideView, SideView};
use super::{layout, watch};
use crate::confirm::{Choice, ask_which};
use crate::connection::Core;
use crate::rewind::{About, Told};
use crate::search_field::{FieldEvent, SearchField, focus_message};
use crate::session_search::SessionSearch;
use crate::strings::{t, t_with};
use replace::Rule;
use results::{Asked, FileHits, Outcome, Row, place, row_of, rows};

mod draw;
pub mod replace;
pub mod results;

/// For how long nothing may be typed before the core is asked.
const PAUSE: Duration = Duration::from_millis(150);
/// For how long the files may be changed before they are looked through anew, and how long that may take to be done without being asked for.
const SETTLED: Duration = Duration::from_millis(600);
const QUICK: Duration = Duration::from_secs(1);
/// For how long an arrow has to rest on a result before its file is shown.
const REST: Duration = Duration::from_millis(80);
/// How much of what comes in its place the question says.
const SHOWN: usize = 80;
/// The core writes so much in one go: all of it, or nothing (`max_batch_files`, `RECOVERY_MAX_BYTES`, of which each file takes its old and its
/// new text).
const FILES_AT_ONCE: usize = 100;
const BYTES_AT_ONCE: usize = 6 << 20;

pub fn make(folder: &Folder, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnySideView {
    AnySideView::new(cx.new(|cx| SearchView::new(folder.clone(), core, window, cx)))
}

/// An answer of the core, with the question that it belongs to.
struct Answered {
    asked: Asked,
    outcome: Answer<Outcome>,
    took: Duration,
    /// What was typed is no pattern, and why.
    no_pattern: Option<SharedString>,
}

struct SearchView {
    folder: Folder,
    core: Option<Core>,
    focus: FocusHandle,
    field: Entity<SearchField>,
    replacement: Entity<SearchField>,
    include: Entity<SearchField>,
    exclude: Entity<SearchField>,
    /// The switches of the question; its words are in the fields.
    switches: Asked,
    replaces: bool,
    chooses_files: bool,

    /// The pause before the core is asked.
    due: Option<Task<()>>,
    searching: Option<Task<()>>,
    /// The files have changed while the core still searched.
    again: bool,
    /// The view was closed over a search, which is begun again when it is seen.
    given_up: bool,
    answered: Option<Answered>,
    /// What is listed was replaced, in part at least, and is looked for anew. Replaced twice, `foo` for `foobar` would give `foobarbar`.
    spent: bool,
    /// How the results of that answer would be replaced now.
    rule: Option<Rule>,
    folded: HashSet<String>,
    rows: Vec<Row>,

    list: UniformListScrollHandle,
    list_focus: FocusHandle,
    /// The button at the end of the marked row.
    put_focus: FocusHandle,
    marked: Option<usize>,
    /// Shows the file of the marked result once the arrows rest.
    resting: Option<Task<()>>,

    replacing: Option<Task<()>>,
    told: Option<Told>,
    /// While it is shown.
    watch: Option<(Entity<watch::Files>, Subscription)>,
    _subscriptions: Vec<Subscription>,
}

/// What a replacement did.
#[derive(Default)]
struct Replaced {
    results: usize,
    files: usize,
    /// The files that stayed as they were, and why.
    left: Vec<(String, Left)>,
}

enum Left {
    /// It is open with changes that were not saved.
    Unsaved,
    /// It no longer says what was found.
    Changed,
    /// The core writes no such file.
    ReadOnly(ReadOnly),
    Trouble(Trouble),
}

/// A file with its new text, ready to be written.
struct Ready {
    path: String,
    results: usize,
    before: Arc<str>,
    after: String,
}

/// The files that are written in one go.
#[derive(Default)]
struct Batch {
    files: Vec<Ready>,
    /// The core takes names that differ in capitals alone for one file, and refuses a batch that has both.
    names: HashSet<String>,
    bytes: usize,
}

impl Batch {
    fn takes(&self, file: &Ready) -> bool {
        let more = file.before.len() + file.after.len();
        self.files.is_empty() || self.files.len() < FILES_AT_ONCE && self.bytes + more <= BYTES_AT_ONCE && !self.names.contains(&file.path.to_lowercase())
    }

    fn add(&mut self, file: Ready) {
        self.bytes += file.before.len() + file.after.len();
        self.names.insert(file.path.to_lowercase());
        self.files.push(file);
    }
}

impl SearchView {
    fn new(folder: Folder, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> SearchView {
        let mut field = |placeholder: &str| {
            let placeholder = t(cx, placeholder);
            cx.new(|cx| SearchField::new(placeholder, window, cx))
        };
        let (words, replacement) = (field("Search text"), field("Replace with"));
        let (include, exclude) = (field("Only in files such as *.rs, src/**"), field("Not in files such as *.lock, docs/**"));
        let focus = cx.focus_handle();
        let mut subscriptions = vec![
            cx.subscribe_in(&words, window, Self::follow_words),
            cx.subscribe_in(&replacement, window, Self::follow_replacement),
            // Whoever asks for the view means its field.
            cx.on_focus(&focus, window, |this, window, cx| this.field.update(cx, |field, cx| field.take_keys(window, cx))),
            cx.on_focus_lost(window, Self::pass_keys_on),
        ];
        subscriptions.extend([&include, &exclude].map(|field| cx.subscribe_in(field, window, Self::follow_words)));
        SearchView {
            folder,
            core,
            focus,
            field: words,
            replacement,
            include,
            exclude,
            switches: Asked::default(),
            replaces: false,
            chooses_files: false,
            due: None,
            searching: None,
            again: false,
            given_up: false,
            answered: None,
            spent: false,
            rule: None,
            folded: HashSet::new(),
            rows: Vec::new(),
            list: UniformListScrollHandle::new(),
            list_focus: cx.focus_handle(),
            put_focus: cx.focus_handle().tab_stop(true),
            marked: None,
            resting: None,
            replacing: None,
            told: None,
            watch: None,
            _subscriptions: subscriptions,
        }
    }

    /// What is asked for now. The files count only while their fields are open: a filter that nobody sees would hide results.
    fn asked(&self, cx: &App) -> Asked {
        let words = |field: &Entity<SearchField>| field.read(cx).text().to_string();
        let files = |field| if self.chooses_files { words(field) } else { String::new() };
        Asked { query: words(&self.field), include: files(&self.include), exclude: files(&self.exclude), ..self.switches.clone() }
    }

    fn follow_words(&mut self, field: &Entity<SearchField>, event: &FieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            FieldEvent::Typed => self.search_after(PAUSE, cx),
            FieldEvent::Enter { .. } => self.search_after(Duration::ZERO, cx),
            FieldEvent::Escape if field == &self.field && !field.read(cx).text().is_empty() => field.update(cx, |field, cx| field.set_text("", window, cx)),
            FieldEvent::Escape => {}
            FieldEvent::Move(by) if *by > 0 => self.enter_list(window, cx),
            FieldEvent::Move(_) => {}
        }
    }

    fn follow_replacement(&mut self, _: &Entity<SearchField>, event: &FieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            FieldEvent::Typed => {
                self.make_rule(cx);
                cx.notify();
            }
            FieldEvent::Enter { secondary: true, .. } => self.replace_all(window, cx),
            FieldEvent::Move(by) if *by > 0 => self.enter_list(window, cx),
            _ => {}
        }
    }

    fn search_after(&mut self, pause: Duration, cx: &mut Context<Self>) {
        self.told = None;
        self.due = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let _ = this.update(cx, |this, cx| this.search(cx));
        }));
        cx.notify();
    }

    /// Asks the core. A search that is under way ends with this.
    fn search(&mut self, cx: &mut Context<Self>) {
        (self.due, self.again, self.given_up) = (None, false, false);
        cx.notify();
        let asked = self.asked(cx);
        if asked.is_empty() {
            (self.answered, self.searching) = (None, None);
            return self.lay_out(None, cx);
        }
        // A pattern that is none yet, as while it is typed, need not go to the core.
        if let Some(fault) = Rule::fault(&asked) {
            self.searching = None;
            self.answered = Some(Answered { asked, outcome: Err(Trouble::Refused), took: Duration::ZERO, no_pattern: Some(fault.into()) });
            return self.lay_out(None, cx);
        }
        let Some(core) = self.core.clone() else { return };
        let (disk, whole) = (Disk::new(core, self.folder.clone()), FilePath::new(&self.folder, ""));
        let searching = disk.search(asked.options());
        let begun = std::time::Instant::now();
        self.searching = Some(cx.spawn(async move |this, cx| {
            let answer = searching.await;
            let took = begun.elapsed();
            // Two thousand lines are some megabytes.
            let mut outcome = cx.background_spawn(async move { answer.and_then(read) }).await;
            // In a folder that is gone the core finds nothing, and says no more than that.
            if outcome.as_ref().is_ok_and(|outcome| outcome.files.is_empty())
                && let Err(trouble) = disk.facts(&whole).await
            {
                outcome = Err(trouble);
            }
            let _ = this.update(cx, |this, cx| this.answer(Answered { asked, outcome, took, no_pattern: None }, cx));
        }));
    }

    fn answer(&mut self, answered: Answered, cx: &mut Context<Self>) {
        self.searching = None;
        if std::mem::take(&mut self.again) {
            self.search_changed(cx);
        }
        let same = self.answered.as_ref().is_some_and(|before| before.asked == answered.asked);
        let kept = self.marked.filter(|_| same).and_then(|row| place(self.files(), *self.rows.get(row)?));
        if !same {
            self.folded.clear();
            self.list.scroll_to_item(0, ScrollStrategy::Top);
        }
        (self.answered, self.spent) = (Some(answered), false);
        self.make_rule(cx);
        self.lay_out(kept, cx);
    }

    fn files(&self) -> &[FileHits] {
        self.outcome().map(|outcome| outcome.files.as_slice()).unwrap_or_default()
    }

    fn outcome(&self) -> Option<&Outcome> {
        self.answered.as_ref()?.outcome.as_ref().ok()
    }

    /// Whether the list answers what is asked for now. It may be looked through once more because files have changed: the agent works in
    /// them all the time, and what is replaced is compared with the file as it is then.
    fn is_current(&self, cx: &App) -> bool {
        !self.spent && self.answered.as_ref().is_some_and(|answered| answered.asked == self.asked(cx))
    }

    /// Makes the rows anew, with the mark where it was.
    fn lay_out(&mut self, kept: Option<results::Place>, cx: &mut Context<Self>) {
        // It knows its result by the row, which may be another one's now.
        self.resting = None;
        self.rows = rows(self.files(), &self.folded);
        self.marked = kept.and_then(|place| row_of(self.files(), &self.rows, &place));
        cx.notify();
    }

    fn make_rule(&mut self, cx: &App) {
        let replacement = self.replacement.read(cx).text().clone();
        self.rule = self.answered.as_ref().filter(|_| self.replaces).and_then(|answered| Rule::new(&answered.asked, &replacement));
    }

    /// The list had the keys and is gone, as after the last result was replaced, or its button is. No shortcut would work then.
    fn pass_keys_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.list_focus.is_focused(window) && !self.put_focus.is_focused(window) {
            return;
        }
        let (shown, listed) = (self.watch.is_some(), !self.rows.is_empty());
        let (list, field) = (self.list_focus.clone(), self.field.clone());
        window.defer(cx, move |window, cx| match () {
            () if shown && listed => list.focus(window, cx),
            () if shown => field.update(cx, |field, cx| field.take_keys_at_end(window, cx)),
            // Another view stands here now.
            () => focus_message(window, cx),
        });
    }

    // ── the list ──

    fn enter_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        self.list_focus.focus(window, cx);
        // The first row is a file's own.
        let first = self.rows.iter().position(|row| matches!(row, Row::Hit { .. })).unwrap_or(0);
        self.mark(self.marked.unwrap_or(first), window, cx);
    }

    fn mark(&mut self, row: usize, window: &Window, cx: &mut Context<Self>) {
        self.marked = Some(row);
        self.list.scroll_to_item(row, ScrollStrategy::Nearest);
        // In a narrow window the file would come to lie over the list.
        let beside = !layout::is_narrow(window.viewport_size().width.as_f32());
        self.resting = beside.then(|| {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(REST).await;
                let _ = this.update_in(cx, |this, window, cx| this.open_row(row, false, window, cx));
            })
        });
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Some(last)) = (self.marked, self.rows.len().checked_sub(1)) else { return };
        // A button in the list has keys of its own.
        if event.keystroke.modifiers.modified() || !self.list_focus.is_focused(window) {
            return;
        }
        let to = match event.keystroke.key.as_str() {
            // Above the first row is the field.
            "up" if at == 0 => return self.leave_list(window, cx),
            "up" => at - 1,
            "down" => (at + 1).min(last),
            "pageup" => at.saturating_sub(10),
            "pagedown" => (at + 10).min(last),
            "home" => 0,
            "end" => last,
            "left" => return self.fold_marked(true, cx),
            "right" => return self.fold_marked(false, cx),
            "enter" => {
                cx.stop_propagation();
                return match self.rows[at] {
                    Row::File(file) => self.fold(file, cx),
                    Row::Hit { .. } => self.open_row(at, true, window, cx),
                };
            }
            "escape" => return self.leave_list(window, cx),
            _ => return,
        };
        cx.stop_propagation();
        self.mark(to, window, cx);
    }

    fn leave_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.resting = None;
        self.field.update(cx, |field, cx| field.take_keys(window, cx));
        cx.notify();
    }

    /// Opens the file at a result: to look at, or to work in with `keep`.
    fn open_row(&mut self, row: usize, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.resting = None;
        let Some(Row::Hit { file, hit }) = self.rows.get(row).copied() else { return };
        let Some(hits) = self.files().get(file) else { return };
        let key = DocumentKey::file(FilePath::new(&self.folder, &hits.path));
        let at = Spot { file: None, line: hits.hits[hit].line, column: hits.hits[hit].column };
        let open = if keep { Open::keep(key) } else { Open::glance(key) };
        super::open(&self.folder, open.at(at), window, cx);
    }

    fn fold(&mut self, file: usize, cx: &mut Context<Self>) {
        let Some(path) = self.files().get(file).map(|file| file.path.clone()) else { return };
        if !self.folded.remove(&path) {
            self.folded.insert(path.clone());
        }
        self.lay_out(Some(results::Place { path, at: None }), cx);
    }

    /// The arrow to the left goes to the file of a result and then closes it, the one to the right opens it.
    fn fold_marked(&mut self, fold: bool, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(row) = self.marked.and_then(|at| self.rows.get(at)).copied() else { return };
        match row {
            Row::Hit { file, .. } if fold => {
                self.marked = self.rows.iter().position(|row| *row == Row::File(file));
                self.marked.into_iter().for_each(|row| self.list.scroll_to_item(row, ScrollStrategy::Nearest));
                cx.notify();
            }
            Row::File(file) if self.files().get(file).is_some_and(|file| self.folded.contains(&file.path) != fold) => self.fold(file, cx),
            _ => {}
        }
    }

    fn all_folded(&self) -> bool {
        !self.rows.is_empty() && self.rows.iter().all(|row| matches!(row, Row::File(_)))
    }

    fn fold_all(&mut self, cx: &mut Context<Self>) {
        let kept = self.marked.and_then(|row| place(self.files(), *self.rows.get(row)?));
        self.folded = if self.all_folded() { HashSet::new() } else { self.files().iter().map(|file| file.path.clone()).collect() };
        self.lay_out(kept, cx);
    }

    // ── something else in its place ──

    /// Whether something can be replaced now: not in results that answer another question.
    fn can_replace(&self, cx: &App) -> bool {
        self.replaces && self.replacing.is_none() && self.core.is_some() && self.rule.is_some() && self.is_current(cx) && !self.files().is_empty()
    }

    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(outcome) = self.outcome().filter(|outcome| !outcome.stopped && self.can_replace(cx)) else { return };
        let left_out = outcome.left_out();
        self.ask_to_replace(self.files().to_vec(), left_out, window, cx);
    }

    fn replace_file(&mut self, file: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(file) = self.files().get(file).filter(|_| self.can_replace(cx)).cloned() {
            self.ask_to_replace(vec![file], false, window, cx);
        }
    }

    fn replace_one(&mut self, file: usize, hit: usize, window: &mut Window, cx: &mut Context<Self>) {
        let hit = self.files().get(file).filter(|_| self.can_replace(cx)).and_then(|file| Some((file.path.clone(), file.hits.get(hit)?.clone())));
        if let Some((path, hit)) = hit {
            self.ask_to_replace(vec![FileHits { path, hits: vec![hit] }], false, window, cx);
        }
    }

    /// `left_out`: whoever says "all" may think of files that nobody looked in.
    fn ask_to_replace(&mut self, files: Vec<FileHits>, left_out: bool, window: &mut Window, cx: &mut Context<Self>) {
        let with = self.replacement.read(cx).text().clone();
        // What the person says yes to is this, whatever is found and typed until then.
        let Some(rule) = self.answered.as_ref().and_then(|answered| Rule::new(&answered.asked, &with)) else { return };
        let results = files.iter().map(|file| file.hits.len()).sum::<usize>();
        let (results, count, with) = (draw::results(results, cx), draw::files(files.len(), cx), results::short(&with, SHOWN));
        let args = [("results", results.as_ref()), ("files", count.as_ref()), ("text", with.as_str())].map(|(name, words)| (name, coy_i18n::Arg::Str(words)));
        let about = if with.is_empty() {
            "Removes {{results}} from {{files}}. Coy cannot undo this."
        } else {
            "Replaces {{results}} in {{files}} with “{{text}}”. Coy cannot undo this."
        };
        // The core replaces what is on the disk, and what stands in an editor is not there yet.
        let unsaved = self.unsaved_of(&files, cx);
        let others = files.len() > unsaved.len();
        let kept = match &unsaved[..] {
            [] => None,
            [path] => Some(t_with(
                cx,
                "{{name}} is open with unsaved changes. It stays as it is unless you save it first.",
                &[("name", coy_i18n::Arg::Str(path.name()))],
            )),
            many => Some(t_with(
                cx,
                "{{count}} of the files are open with unsaved changes. They stay as they are unless you save them first.",
                &[("count", coy_i18n::Arg::Int(many.len() as i64))],
            )),
        };
        let ways = match (&kept, others) {
            (None, _) => vec![(t(cx, "Replace text"), ButtonVariant::Danger)],
            (Some(_), true) => vec![(t(cx, "Replace in the others"), ButtonVariant::Default), (t(cx, "Save and replace"), ButtonVariant::Danger)],
            (Some(_), false) => vec![(t(cx, "Save and replace"), ButtonVariant::Danger)],
        };
        let saves = kept.is_some().then(|| ways.len() - 1);
        let left_out = left_out.then(|| t(cx, "Files that were not searched stay as they are."));
        let about = [Some(t_with(cx, about, &args)), left_out, kept].into_iter().flatten().collect::<Vec<_>>().join("\n");
        let choice = Choice { title: t(cx, "Replace in files"), about: about.into(), more: None, ways };
        let this = cx.entity().downgrade();
        ask_which(choice, window, cx, move |way, window, cx| {
            let _ = this.update(cx, |this, cx| {
                let saving = (saves == Some(way)).then(|| super::save_files(&this.folder, &unsaved, window, cx));
                this.replace(files, rule, saving, cx);
            });
        });
    }

    /// Those of the files that are open with something unsaved now.
    fn unsaved_of(&self, files: &[FileHits], cx: &App) -> Vec<FilePath> {
        let unsaved = super::unsaved_files(&self.folder, cx);
        files.iter().map(|file| FilePath::new(&self.folder, &file.path)).filter(|path| unsaved.contains(path)).collect()
    }

    /// Replaces in the files, once those that the person wanted to be saved first are. A file with something unsaved is left alone, also
    /// when that was typed after the question.
    fn replace(&mut self, files: Vec<FileHits>, rule: Rule, saving: Option<Task<bool>>, cx: &mut Context<Self>) {
        self.told = None;
        self.replacing = Some(cx.spawn(async move |this, cx| {
            if let Some(saving) = saving {
                // One that could not be saved is still unsaved, and its document says why.
                saving.await;
            }
            let begun = this.update(cx, |this, cx| {
                let unsaved = this.unsaved_of(&files, cx);
                let (kept, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|file| unsaved.contains(&FilePath::new(&this.folder, &file.path)));
                let kept: Vec<_> = kept.into_iter().map(|file| (file.path, Left::Unsaved)).collect();
                let Some(core) = this.core.clone() else {
                    let left = files.into_iter().map(|file| (file.path, Left::Trouble(Trouble::Unreachable)));
                    return Task::ready(Replaced { left: left.chain(kept).collect(), ..Replaced::default() });
                };
                let (disk, folder) = (Disk::new(core, this.folder.clone()), this.folder.clone());
                cx.background_spawn(async move {
                    let mut replaced = replace_in(disk, folder, files, rule).await;
                    replaced.left.extend(kept);
                    replaced
                })
            });
            let Ok(work) = begun else { return };
            let replaced = work.await;
            let _ = this.update(cx, |this, cx| {
                (this.replacing, this.spent) = (None, replaced.files > 0 || !replaced.left.is_empty());
                this.search(cx);
                this.told = Some(told(&replaced, cx));
            });
        }));
        cx.notify();
    }

    /// The agent works in the same files: what is listed shall be there.
    fn files_changed(&mut self, change: &watch::Change, cx: &mut Context<Self>) {
        let listed = |file: &FileHits| change.touches(&FilePath::new(&self.folder, &file.path));
        let quick = self.answered.as_ref().is_some_and(|answered| answered.took < QUICK);
        if quick && self.due.is_none() && self.replacing.is_none() && self.files().iter().any(listed) {
            // One that is under way goes on to its end first. Else none would ever get there while something is written all the time.
            if self.searching.is_some() { self.again = true } else { self.search_changed(cx) }
        }
    }

    fn search_changed(&mut self, cx: &mut Context<Self>) {
        self.due = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLED).await;
            let _ = this.update(cx, |this, cx| this.search(cx));
        }));
    }
}

fn read(answer: Value) -> Answer<Outcome> {
    let mut outcome = Outcome::deserialize(answer).map_err(|error| Trouble::unread("projectFs/searchText", &error))?;
    // Nobody looks for what is in the core's own marker, and nobody means it when they replace all.
    let ours = |file: &mut FileHits| is_marker(&file.path);
    outcome.count = outcome.count.saturating_sub(outcome.files.extract_if(.., ours).map(|file| file.hits.len()).sum());
    // The core gives them as the disk does, which is no order.
    outcome.files.sort_by(|one, other| one.path.cmp(&other.path));
    Ok(outcome)
}

/// Puts something else in the place of the results, by the texts as they are now, and has the core write them.
async fn replace_in(disk: Disk, folder: Folder, files: Vec<FileHits>, rule: Rule) -> Replaced {
    let write = |files: Vec<Value>| disk.call("projectFs/writeTextBatch", json!({ "root": folder.path(), "files": files }));
    let (mut done, mut batch) = (Replaced::default(), Batch::default());
    for file in files {
        let before = match disk.read(&FilePath::new(&folder, &file.path)).await {
            Ok(Content::Text(text)) => match text.read_only {
                None => text.text,
                Some(why) => {
                    done.left.push((file.path, Left::ReadOnly(why)));
                    continue;
                }
            },
            // It was a text when it was searched.
            Ok(Content::Binary | Content::TooLarge) => {
                done.left.push((file.path, Left::Changed));
                continue;
            }
            Err(trouble) => {
                done.left.push((file.path, Left::Trouble(trouble)));
                continue;
            }
        };
        let Ok(after) = replace::replaced(&before, &file.hits, &rule) else {
            done.left.push((file.path, Left::Changed));
            continue;
        };
        if !can_be_written(&after) {
            done.left.push((file.path, Left::Trouble(Trouble::TooLong)));
            continue;
        }
        let ready = Ready { path: file.path, results: file.hits.len(), before, after };
        if !batch.takes(&ready) {
            write_down(std::mem::take(&mut batch).files, write, &mut done).await;
        }
        batch.add(ready);
    }
    write_down(batch.files, write, &mut done).await;
    done
}

/// Has the files written. The core writes all of a batch or none of it: when one file is in the way, the others go by themselves.
async fn write_down<W: Future<Output = Answer<Value>>>(batch: Vec<Ready>, write: impl Fn(Vec<Value>) -> W, done: &mut Replaced) {
    let sent = |file: &Ready| json!({ "relPath": file.path, "content": file.after, "expectedContent": file.before.as_ref() });
    if batch.is_empty() {
        return;
    }
    let trouble = match write(batch.iter().map(sent).collect()).await {
        Ok(_) => {
            done.results += batch.iter().map(|file| file.results).sum::<usize>();
            done.files += batch.len();
            return;
        }
        Err(trouble) => trouble,
    };
    // These are found before anything is written, and are about a single file, which the core does not name.
    let of_one = matches!(
        trouble,
        Trouble::Changed(_)
            | Trouble::ChangedKind
            | Trouble::Denied
            | Trouble::Outside
            | Trouble::ReadOnlyDisk
            | Trouble::Missing
            | Trouble::NotAFile
            | Trouble::NotAFolder
    );
    let alone = batch.len() == 1;
    for file in batch {
        let trouble = match &trouble {
            // The others have their text again.
            Trouble::Damaged { files, because } if !files.is_empty() && !files.contains(&file.path) => because.as_ref(),
            trouble => trouble,
        };
        let answer = if of_one && !alone { write(vec![sent(&file)]).await.map(drop) } else { Err(trouble.clone()) };
        match answer {
            Ok(()) => (done.results, done.files) = (done.results + file.results, done.files + 1),
            Err(Trouble::Changed(_) | Trouble::ChangedKind) => done.left.push((file.path, Left::Changed)),
            Err(trouble) => done.left.push((file.path, Left::Trouble(trouble))),
        }
    }
}

fn told(replaced: &Replaced, cx: &App) -> Told {
    let (results, files) = (draw::results(replaced.results, cx), draw::files(replaced.files, cx));
    let args = [("results", results.as_ref()), ("files", files.as_ref())].map(|(name, words)| (name, coy_i18n::Arg::Str(words)));
    // The connection went while the core wrote: a part may be done.
    let unknown = replaced.left.iter().any(|(_, left)| matches!(left, Left::Trouble(Trouble::Unknown)));
    let line = match (replaced.files, replaced.left.is_empty()) {
        (0, _) if unknown => Trouble::Unknown.words(cx),
        (0, _) => t(cx, "Nothing was replaced."),
        (_, true) => t_with(cx, "Replaced {{results}} in {{files}}.", &args),
        (_, false) => t_with(cx, "Replaced {{results}} in {{files}}. These files are as they were:", &args),
    };
    let why = |left: &Left| match left {
        Left::Unsaved => t(cx, "It is open with unsaved changes."),
        Left::Changed => t(cx, "It has changed since the search."),
        Left::ReadOnly(ReadOnly::Size) => t(cx, "Read-only: this file is too long to be saved here, so it can be viewed but not edited."),
        Left::ReadOnly(ReadOnly::Encoding) => {
            t(cx, "Read-only: this file has invalid text encoding. Convert or repair it in an external editor to avoid data loss.")
        }
        Left::Trouble(trouble) => trouble.words(cx),
    };
    let said = |left: &Left| if let Left::Trouble(trouble) = left { trouble.detail() } else { None };
    let tag = |left: &Left| [Some(why(left)), said(left)].into_iter().flatten().collect::<Vec<_>>().join("\n");
    let about = replaced.left.iter().map(|(path, left)| About { name: path.clone(), tag: Some(tag(left)) });
    Told { line: line.to_string(), why: None, about: about.collect() }
}

impl Focusable for SearchView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SideView for SearchView {
    fn shown(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.resting = None;
        // The keys go along from the field that was in this panel a moment ago.
        if shown && SessionSearch::of(cx).read(cx).has_keys(window, cx) {
            self.field.update(cx, |field, cx| field.take_keys(window, cx));
        }
        self.watch = shown.then(|| {
            let files = watch::files(&self.folder, cx);
            let hears = cx.subscribe(&files, |this, _, change: &watch::Change, cx| this.files_changed(change, cx));
            (files, hears)
        });
        if !shown {
            // Nobody waits for it any more, and the core ends it.
            self.given_up |= self.searching.take().is_some() || self.due.take().is_some();
            return;
        }
        // The files may have changed while nobody looked, and what was asked last may have gone with the connection.
        if self.given_up || !self.is_current(cx) || self.answered.as_ref().is_some_and(|answered| answered.took < QUICK) {
            self.search(cx);
        }
    }

    fn set_core(&mut self, core: Option<Core>, _: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        self.searching = None;
        if self.watch.is_some() {
            self.search(cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn the_files_of_an_answer_are_put_in_order() {
        let file = |path: &str| json!({ "relPath": path, "matches": [{ "line": 1, "column": 1, "endColumn": 2, "preview": "a", "matchText": "a" }] });
        let outcome = read(json!({ "files": [file("src/b.rs"), file("a.rs"), file("src/a.rs")], "matchCount": 3, "limitHit": true })).unwrap();
        assert_eq!(outcome.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["a.rs", "src/a.rs", "src/b.rs"]);
        assert!(outcome.stopped && outcome.count == 3);
        assert_eq!(read(json!({ "files": 1 })), Err(Trouble::Refused));
    }

    fn ready(path: &str) -> Ready {
        Ready { path: path.into(), results: 2, before: "a a".into(), after: "b b".into() }
    }

    /// Has files written by a core that has something against a batch with one of `refused` in it.
    fn written(files: &[&str], refused: &[(&str, Trouble)]) -> (Replaced, Vec<Vec<String>>) {
        let asked = std::cell::RefCell::new(Vec::new());
        let write = |files: Vec<Value>| {
            let names: Vec<String> = files.iter().map(|file| file["relPath"].as_str().unwrap().to_owned()).collect();
            let answer = refused.iter().find(|(path, _)| names.iter().any(|name| name == path)).map_or(Ok(json!({})), |(_, trouble)| Err(trouble.clone()));
            asked.borrow_mut().push(names);
            std::future::ready(answer)
        };
        let mut done = Replaced::default();
        let writing = write_down(files.iter().map(|path| ready(path)).collect(), write, &mut done);
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(writing);
        (done, asked.into_inner())
    }

    #[test]
    fn a_file_that_cannot_be_written_does_not_keep_the_others_as_they_were() {
        let (done, asked) = written(&["a", "b", "c", "d"], &[("b", Trouble::Denied), ("d", Trouble::Changed("now".into()))]);
        assert_eq!((done.files, done.results), (2, 4));
        assert!(matches!(&done.left[..], [(b, Left::Trouble(Trouble::Denied)), (d, Left::Changed)] if b == "b" && d == "d"));
        assert_eq!(asked, [vec!["a", "b", "c", "d"], vec!["a"], vec!["b"], vec!["c"], vec!["d"]]);
        assert_eq!(written(&["a", "b"], &[]).1.len(), 1, "they go together when nothing is in the way");
    }

    #[test]
    fn what_is_not_about_one_file_is_not_tried_again() {
        for trouble in [Trouble::Unknown, Trouble::Unreachable, Trouble::Full] {
            let (done, asked) = written(&["a", "b"], &[("a", trouble)]);
            assert_eq!((done.files, done.left.len(), asked.len()), (0, 2, 1));
        }
        assert_eq!(written(&["a"], &[("a", Trouble::Denied)]).1.len(), 1, "one file alone was asked for alone");
        assert_eq!(written(&[], &[]).1.len(), 0);
    }

    #[test]
    fn a_batch_has_no_two_names_that_differ_in_capitals_alone_and_is_not_too_large() {
        let mut batch = Batch::default();
        batch.add(ready("docs/Readme.md"));
        assert!(batch.takes(&ready("docs/other.md")));
        assert!(!batch.takes(&ready("docs/README.md")));
        assert!(!batch.takes(&Ready { after: "b".repeat(BYTES_AT_ONCE), ..ready("large") }));
        assert!(Batch::default().takes(&Ready { after: "b".repeat(BYTES_AT_ONCE), ..ready("large") }), "it goes alone");
        (1..FILES_AT_ONCE).for_each(|at| batch.add(ready(&at.to_string())));
        assert!(!batch.takes(&ready("one more")));
    }
}
