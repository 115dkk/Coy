//! A search in the files of the folder, in the side panel (SearchPane.tsx): the field with its three switches, the files that are looked in or
//! left out, what was found by file with the found part marked in its line, and something else in its place. It looks while one types. The
//! last search stays with the folder.
//!
//! The core answers a question in one piece and takes none back: with one of 50 000 files that lasts half a second, so only one is
//! asked at a time, and the newest after it. It looks in 20 000 files at most, and in none over 2 MB, and does not say when it left some out
//! (`textsearch.rs`, `walk.rs`, tried on 2026-12-23): where nothing is found, the view says what is not looked in.
//!
//! `results.rs` knows the list, `replace.rs` makes the new texts, `draw.rs` draws.

use std::collections::HashSet;
use std::time::Duration;

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::{Value, json};

use super::document::{DocumentKey, Open, Spot};
use super::folder::{FilePath, Folder};
use super::fs::{Answer, Content, Disk, Trouble};
use super::side::{AnySideView, SideView};
use super::{layout, watch};
use crate::confirm::{Question, ask};
use crate::connection::Core;
use crate::rewind::{About, Told};
use crate::search_field::{FieldEvent, SearchField};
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
    /// Something else was asked while the core still searched.
    again: bool,
    answered: Option<Answered>,
    /// How the results of that answer would be replaced now.
    rule: Option<Rule>,
    folded: HashSet<String>,
    rows: Vec<Row>,

    list: UniformListScrollHandle,
    list_focus: FocusHandle,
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
struct Replaced {
    results: usize,
    files: usize,
    /// The files that stayed as they were, and why.
    left: Vec<(String, Left)>,
}

enum Left {
    /// It no longer says what was found.
    Changed,
    Trouble(Trouble),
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
            answered: None,
            rule: None,
            folded: HashSet::new(),
            rows: Vec::new(),
            list: UniformListScrollHandle::new(),
            list_focus: cx.focus_handle(),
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

    fn search(&mut self, cx: &mut Context<Self>) {
        self.due = None;
        cx.notify();
        let asked = self.asked(cx);
        if asked.is_empty() {
            (self.answered, self.again) = (None, false);
            return self.lay_out(None, cx);
        }
        // A pattern that is none yet, as while it is typed, need not go to the core.
        if let Some(fault) = Rule::fault(&asked) {
            (self.searching, self.again) = (None, false);
            self.answered = Some(Answered { asked, outcome: Err(Trouble::Said(fault.into())), took: Duration::ZERO });
            return self.lay_out(None, cx);
        }
        let Some(core) = self.core.clone() else { return };
        if self.searching.is_some() {
            self.again = true;
            return;
        }
        let params = json!({ "root": self.folder.path(), "options": asked.options() });
        let searching = Disk::new(core, self.folder.clone()).call("projectFs/searchText", params);
        let begun = std::time::Instant::now();
        self.searching = Some(cx.spawn(async move |this, cx| {
            let answer = searching.await;
            let took = begun.elapsed();
            // Two thousand lines are some megabytes.
            let outcome = cx.background_spawn(async move { answer.and_then(read) }).await;
            let _ = this.update(cx, |this, cx| this.answer(Answered { asked, outcome, took }, cx));
        }));
    }

    fn answer(&mut self, answered: Answered, cx: &mut Context<Self>) {
        self.searching = None;
        // What was asked meanwhile is what the person waits for.
        if std::mem::take(&mut self.again) && answered.asked != self.asked(cx) {
            return self.search(cx);
        }
        let same = self.answered.as_ref().is_some_and(|before| before.asked == answered.asked);
        let kept = self.marked.filter(|_| same).and_then(|row| place(self.files(), *self.rows.get(row)?));
        if !same {
            self.folded.clear();
            self.list.scroll_to_item(0, ScrollStrategy::Top);
        }
        self.answered = Some(answered);
        self.make_rule(cx);
        self.lay_out(kept, cx);
    }

    fn files(&self) -> &[FileHits] {
        self.outcome().map(|outcome| outcome.files.as_slice()).unwrap_or_default()
    }

    fn outcome(&self) -> Option<&Outcome> {
        self.answered.as_ref()?.outcome.as_ref().ok()
    }

    /// Whether the list answers what is asked for now.
    fn is_current(&self, cx: &App) -> bool {
        self.due.is_none() && self.searching.is_none() && self.answered.as_ref().is_some_and(|answered| answered.asked == self.asked(cx))
    }

    /// Makes the rows anew, with the mark where it was.
    fn lay_out(&mut self, kept: Option<results::Place>, cx: &mut Context<Self>) {
        self.rows = rows(self.files(), &self.folded);
        self.marked = kept.and_then(|place| row_of(self.files(), &self.rows, &place));
        cx.notify();
    }

    fn make_rule(&mut self, cx: &App) {
        let replacement = self.replacement.read(cx).text().clone();
        self.rule = self.answered.as_ref().filter(|_| self.replaces).and_then(|answered| Rule::new(&answered.asked, &replacement));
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
        if event.keystroke.modifiers.modified() {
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
        if self.can_replace(cx) && self.outcome().is_some_and(|outcome| !outcome.stopped) {
            self.ask_to_replace(self.files().to_vec(), window, cx);
        }
    }

    fn replace_file(&mut self, file: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(file) = self.files().get(file).filter(|_| self.can_replace(cx)).cloned() {
            self.ask_to_replace(vec![file], window, cx);
        }
    }

    /// One result is seen with what comes in its place. There is nothing to ask.
    fn replace_one(&mut self, file: usize, hit: usize, cx: &mut Context<Self>) {
        if let Some(file) = self.files().get(file).filter(|_| self.can_replace(cx)) {
            let one = FileHits { path: file.path.clone(), hits: vec![file.hits[hit].clone()] };
            self.replace(vec![one], cx);
        }
    }

    fn ask_to_replace(&mut self, files: Vec<FileHits>, window: &mut Window, cx: &mut Context<Self>) {
        let results = files.iter().map(|file| file.hits.len()).sum::<usize>();
        let (results, count) = (draw::results(results, cx), draw::files(files.len(), cx));
        let with = self.replacement.read(cx).text().clone();
        let args = [("results", results.as_ref()), ("files", count.as_ref()), ("text", with.as_ref())].map(|(name, words)| (name, coy_i18n::Arg::Str(words)));
        let about = if with.is_empty() {
            "Removes {{results}} from {{files}}. Coy cannot undo this."
        } else {
            "Replaces {{results}} in {{files}} with “{{text}}”. Coy cannot undo this."
        };
        let question = Question { title: t(cx, "Replace"), about: t_with(cx, about, &args), confirm: t(cx, "Replace"), look: ButtonVariant::Danger };
        let this = cx.entity().downgrade();
        ask(question, window, cx, move |_, cx| {
            let _ = this.update(cx, |this, cx| {
                // The question may have stood there while something else was looked for.
                if this.can_replace(cx) {
                    this.replace(files, cx);
                }
            });
        });
    }

    fn replace(&mut self, files: Vec<FileHits>, cx: &mut Context<Self>) {
        let (Some(core), Some(answered)) = (self.core.clone(), &self.answered) else { return };
        let Some(rule) = Rule::new(&answered.asked, self.replacement.read(cx).text()) else { return };
        let (disk, folder) = (Disk::new(core, self.folder.clone()), self.folder.clone());
        let work = cx.background_spawn(async move { replace_in(disk, folder, files, rule).await });
        self.told = None;
        self.replacing = Some(cx.spawn(async move |this, cx| {
            let replaced = work.await;
            let _ = this.update(cx, |this, cx| {
                this.replacing = None;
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
            self.due = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SETTLED).await;
                let _ = this.update(cx, |this, cx| this.search(cx));
            }));
        }
    }
}

fn read(answer: Value) -> Answer<Outcome> {
    let mut outcome = Outcome::deserialize(answer).map_err(|error| Trouble::Said(error.to_string().into()))?;
    // The core gives them as the disk does, which is no order.
    outcome.files.sort_by(|one, other| one.path.cmp(&other.path));
    Ok(outcome)
}

/// Puts something else in the place of the results, by the texts as they are now, and has the core write them.
async fn replace_in(disk: Disk, folder: Folder, files: Vec<FileHits>, rule: Rule) -> Replaced {
    let mut done = Replaced { results: 0, files: 0, left: Vec::new() };
    let (mut batch, mut results, mut bytes) = (Vec::new(), 0, 0);
    for file in files {
        let text = match disk.read(&FilePath::new(&folder, &file.path)).await {
            Ok(Content::Text(text)) if text.read_only.is_none() => text.text,
            Ok(_) => {
                done.left.push((file.path, Left::Trouble(Trouble::Denied)));
                continue;
            }
            Err(trouble) => {
                done.left.push((file.path, Left::Trouble(trouble)));
                continue;
            }
        };
        let Ok(new) = replace::replaced(&text, &file.hits, &rule) else {
            done.left.push((file.path, Left::Changed));
            continue;
        };
        if !batch.is_empty() && (batch.len() == FILES_AT_ONCE || bytes + text.len() + new.len() > BYTES_AT_ONCE) {
            write(&disk, &folder, std::mem::take(&mut batch), std::mem::take(&mut results), &mut done).await;
            bytes = 0;
        }
        bytes += text.len() + new.len();
        results += file.hits.len();
        batch.push((file.path, text, new));
    }
    if !batch.is_empty() {
        write(&disk, &folder, batch, results, &mut done).await;
    }
    done
}

async fn write(disk: &Disk, folder: &Folder, batch: Vec<(String, std::sync::Arc<str>, String)>, results: usize, done: &mut Replaced) {
    let files: Vec<_> = batch.iter().map(|(path, before, after)| json!({ "relPath": path, "content": after, "expectedContent": before.as_ref() })).collect();
    match disk.call("projectFs/writeTextBatch", json!({ "root": folder.path(), "files": files })).await {
        Ok(_) => {
            done.results += results;
            done.files += batch.len();
        }
        // The core writes all of them or none.
        Err(trouble) => {
            let changed = matches!(trouble, Trouble::Changed(_) | Trouble::ChangedKind);
            let left = |(path, _, _): (String, std::sync::Arc<str>, String)| (path, if changed { Left::Changed } else { Left::Trouble(trouble.clone()) });
            done.left.extend(batch.into_iter().map(left));
        }
    }
}

fn told(replaced: &Replaced, cx: &App) -> Told {
    let (results, files) = (draw::results(replaced.results, cx), draw::files(replaced.files, cx));
    let args = [("results", results.as_ref()), ("files", files.as_ref())].map(|(name, words)| (name, coy_i18n::Arg::Str(words)));
    let line = match (replaced.files, replaced.left.is_empty()) {
        (0, _) => t(cx, "Nothing was replaced."),
        (_, true) => t_with(cx, "Replaced {{results}} in {{files}}.", &args),
        (_, false) => t_with(cx, "Replaced {{results}} in {{files}}. These files are as they were:", &args),
    };
    let why = |left: &Left| match left {
        Left::Changed => t(cx, "It has changed since the search."),
        Left::Trouble(trouble) => trouble.words(cx),
    };
    let about = replaced.left.iter().map(|(path, left)| About { name: path.clone(), tag: Some(why(left).to_string()) });
    Told { line: line.to_string(), about: about.collect() }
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
        if shown && SessionSearch::of(cx).0.read(cx).has_keys(window, cx) {
            self.field.update(cx, |field, cx| field.take_keys(window, cx));
        }
        self.watch = shown.then(|| {
            let files = watch::files(&self.folder, cx);
            let hears = cx.subscribe(&files, |this, _, change: &watch::Change, cx| this.files_changed(change, cx));
            (files, hears)
        });
        // The files may have changed while nobody looked.
        if shown && self.answered.as_ref().is_some_and(|answered| answered.took < QUICK) {
            self.search(cx);
        }
    }

    fn set_core(&mut self, core: Option<Core>, _: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        (self.searching, self.again) = (None, false);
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
        assert!(matches!(read(json!({ "files": 1 })), Err(Trouble::Said(_))));
    }
}
