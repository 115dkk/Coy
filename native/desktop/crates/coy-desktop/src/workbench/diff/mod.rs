//! A diff as a document: what is staged or not of one file or of all, a commit, or what a turn of a session changed. The Kit's viewer
//! draws the lines (`gpui_component::diff`); this decides what it gets, and does what is done with a part of it.
//!
//! - `patch.rs` and `conflict.rs` take patches and marked files apart and put them together again, without a window.
//! - `source.rs` asks the core, `sheet.rs` makes of its answer what the viewer takes. Both run beside the window.
//! - `view.rs` draws the head, the bands over the hunks and what stands in place of lines, `pictures.rs` the pictures among that.
//!
//! While it is shown it follows the disk, for the agent changes files all the time. It is read anew when Git or the folder says that
//! something changed, and is only touched when the patch is another one then; the lines that are being read stay where they are.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::Icon;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::diff::{DiffEvent, DiffLinePosition, DiffLineRange, DiffSide, DiffState};
use gpui_kit::component::input::Copy;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

use super::changes_view::ask_to_discard;
use super::changes_view::git::{Act, Git, Which};
use super::document::{AnyDocument, DiffOf, Document, DocumentEvent, DocumentKey, Open, Spot};
use super::folder::{FilePath, Folder};
use super::fs::{Content, Disk, ReadOnly, Trouble};
use super::long::is_long;
use super::{BenchPrefs, ForPrompt, to_prompt, watch};
use crate::confirm::{self, Question};
use crate::connection::Core;
use crate::strings::{t, t_with};
use conflict::Keep;
use patch::Side;
use pictures::Pictures;
use sheet::{Opened, Sheet, side, side_of};
use source::{Listed, Source};

mod conflict;
mod patch;
mod pictures;
mod sheet;
mod source;
mod view;
mod words;

pub(super) use conflict::conflicts;
pub(super) use patch::{Section, between, named, sections};
pub(super) use sheet::drawn;
pub(super) use source::{Change, Reading, What, spec};
pub(super) use view::{AsCode, TWO, viewer};
pub(super) use words::Words;

actions!(
    diff,
    [
        /// Goes to the next run of changed lines, over the files.
        NextChange,
        PreviousChange,
        /// Puts the selected lines into the message field.
        AskAboutThis
    ]
);

/// The key context of a diff, around that of the viewer.
const LINES: &str = "DiffLines";
/// Why a part of a file cannot be changed by itself.
const NOT_TEXT: &str = "Coy cannot change a part of this file, because it is not UTF-8 text.";
const TOO_LARGE: &str = "This file is too large to change a part of it here.";
pub(super) const CHANGED: &str = "This part has changed in the meantime. Look at it again.";
pub fn open(folder: &Folder, of: DiffOf, at: Option<Spot>, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnyDocument {
    static BOUND: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if BOUND.set(()).is_ok() {
        // The arrows with Shift select lines in the viewer, and this goes on from there.
        cx.bind_keys([KeyBinding::new("enter", AskAboutThis, Some("DiffLines > Diff"))]);
    }
    AnyDocument::new(cx.new(|cx| DiffDocument::new(folder.clone(), of, at, core, window, cx)))
}

/// Between two readings, so that a file which is written all the time does not keep the core busy.
const REST: Duration = Duration::from_millis(400);
/// A longer part goes into the prompt by its name alone, as one with a very long line does; the agent can read it.
const QUOTED: usize = 300;

/// What there is to show.
enum Told {
    /// Nothing yet.
    Reading,
    Failed(Trouble),
    /// The connection went while it was read, as it does when an answer is too large. It is not asked for again by itself.
    Lost,
    Known,
}

/// What the document holds while it is shown.
struct Held {
    repository: Entity<watch::Repository>,
    _files: Option<Entity<watch::Files>>,
    _hears: Vec<Subscription>,
}

/// Lines that the person selected.
#[derive(Clone, Debug, PartialEq)]
struct Chosen {
    file: usize,
    from: (Side, usize),
    to: (Side, usize),
    /// Where the pointer was let go; without one the button stands at the bottom.
    place: Option<Point<Pixels>>,
}

pub(super) struct DiffDocument {
    folder: Folder,
    of: DiffOf,
    core: Option<Core>,
    /// Where to go once it is read.
    at: Option<Spot>,
    told: Told,
    /// What was read last. It is shown as soon as its sheet is made.
    next: Read,
    /// What is shown. It goes with the sheet.
    read: Arc<Reading>,
    /// The files as Git tells of them, when it was read.
    listed: Vec<Listed>,
    /// How the workbench names each file that is shown.
    paths: Arc<[FilePath]>,
    opened: Opened,
    sheet: Arc<Sheet>,
    state: Entity<DiffState>,
    reading: Option<Task<()>>,
    /// The answer is still to come, and not only the rest after it.
    waits: bool,
    /// Something changed while it was read.
    again: bool,
    /// The next reading counts even when it is the same as the last.
    anew: bool,
    /// The text for the gaps did not fit the changes when it was read last.
    missed: bool,
    making: Option<Task<()>>,
    held: Option<Held>,
    /// The body as it was last drawn.
    bounds: Bounds<Pixels>,
    /// The viewer was drawn. It learns how wide it is while that is done for the first time, and has to be drawn once more.
    viewer_drawn: bool,
    /// The change that was gone to last, until the person scrolls.
    gone_to: Option<usize>,
    pointer: Option<DiffLinePosition>,
    pressed: Option<DiffLinePosition>,
    chosen: Option<Chosen>,
    doing: Option<Task<()>>,
    trouble: Option<(SharedString, Option<SharedString>)>,
    files_open: bool,
    pictures: Pictures,
    focus: FocusHandle,
    _hears: [Subscription; 3],
}

/// A reading, and how the workbench names each of its files.
#[derive(Clone, Default)]
struct Read {
    reading: Arc<Reading>,
    paths: Arc<[FilePath]>,
}

impl DiffDocument {
    fn new(folder: Folder, of: DiffOf, at: Option<Spot>, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> DiffDocument {
        // What is hidden is said in a band of ours (`sheet.rs`), so the viewer folds nothing, and what changed in a line is marked by us
        // (`words.rs`).
        let state = cx.new(|cx| DiffState::new([], cx).with_context_lines(None).with_inline_unit(None));
        let hears = cx.subscribe_in(&state, window, |this, _, event: &DiffEvent, window, cx| match event {
            DiffEvent::SelectionEnded(range) => this.choose_range(range, window.mouse_position(), cx),
            DiffEvent::SelectionChanged(None) => this.unchoose(cx),
            DiffEvent::Scrolled => {
                this.gone_to = None;
                // The button would stay where the lines were.
                if let Some(chosen) = this.chosen.as_mut().filter(|chosen| chosen.place.is_some()) {
                    chosen.place = None;
                    cx.notify();
                }
            }
            _ => {}
        });
        let draws = cx.observe(&state, |_, _, cx| cx.notify());
        let sheet = Arc::new(Sheet::of(&Reading::default(), &Opened::default(), false));
        DiffDocument {
            folder,
            of,
            core,
            at,
            told: Told::Reading,
            next: Read::default(),
            read: Arc::default(),
            listed: Vec::new(),
            paths: Arc::default(),
            opened: Opened::default(),
            sheet,
            state,
            reading: None,
            waits: false,
            again: false,
            anew: false,
            missed: false,
            making: None,
            held: None,
            bounds: Bounds::default(),
            viewer_drawn: false,
            gone_to: None,
            pointer: None,
            pressed: None,
            chosen: None,
            doing: None,
            trouble: None,
            files_open: false,
            pictures: Pictures::default(),
            focus: cx.focus_handle(),
            _hears: [hears, draws, cx.on_release(pictures::release)],
        }
    }

    /// It has a head for each file.
    fn has_heads(&self) -> bool {
        !matches!(self.of, DiffOf::File { .. } | DiffOf::Pull { .. })
    }

    /// What is changed with it is the working tree, or what is staged.
    fn staged(&self) -> Option<bool> {
        match self.of {
            DiffOf::File { staged, .. } | DiffOf::All { staged } => Some(staged),
            _ => None,
        }
    }

    /// Whether the lines between the changes can be had. The core gives nothing of a stash but the patch, and so does GitHub of a request.
    fn unfolds(&self) -> bool {
        !matches!(self.of, DiffOf::Stash { .. } | DiffOf::Pull { .. })
    }

    fn disk(&self) -> Option<Disk> {
        Some(Disk::new(self.core.clone()?, self.folder.clone()))
    }

    /// Reads it anew, or once more after the reading that is under way.
    fn read(&mut self, cx: &mut Context<Self>) {
        let (Some(disk), Some(held)) = (self.disk(), &self.held) else { return };
        if self.reading.is_some() || matches!(self.told, Told::Lost) {
            self.again = true;
            return;
        }
        let before = if std::mem::take(&mut self.anew) { Arc::default() } else { self.next.reading.clone() };
        let repository = held.repository.clone();
        self.waits = true;
        self.reading = Some(cx.spawn(async move |this, cx| {
            // The watch hears of a change a moment later, and what was staged just now is to be seen at once.
            let asks = this.read_with(cx, |this, _| this.staged().is_some()).unwrap_or_default();
            let status = if asks { Some(disk.git_status().await) } else { None };
            let source = this.update(cx, |this, cx| {
                let repository = repository.read(cx);
                let files = match status {
                    // It went with its folder. An empty list would say that nothing has changed.
                    Some(Ok(status)) if !status.repository => return Err(Trouble::NoRepository),
                    Some(Ok(status)) => status.files.into_iter().map(|file| Listed { path: repository.path(&file.path), file }).collect(),
                    Some(Err(trouble)) => return Err(trouble),
                    None => Vec::new(),
                };
                Ok(Source { disk, folder: this.folder.clone(), of: this.of.clone(), files })
            });
            let Ok(source) = source else { return };
            // Nothing that grows with the diff is done where the window is drawn, comparing it with the last one neither.
            let answer = match source {
                Err(trouble) => Err(trouble),
                Ok(source) => {
                    let work = async move {
                        let listed = source.files.clone();
                        let read = source.read().await?;
                        Ok((listed, (read != *before).then_some(read)))
                    };
                    cx.background_spawn(work).await
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.waits = false;
                this.take(answer, cx);
            });
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                if std::mem::take(&mut this.again) {
                    this.read(cx);
                }
            });
        }));
    }

    fn take(&mut self, answer: Result<(Vec<Listed>, Option<Reading>), Trouble>, cx: &mut Context<Self>) {
        match answer {
            Ok((listed, read)) => {
                self.listed = listed;
                match read {
                    Some(read) => {
                        let known: HashMap<&str, &FilePath> = self.listed.iter().map(|listed| (listed.file.path.as_str(), &listed.path)).collect();
                        let path =
                            |change: &Change| known.get(change.name.as_str()).map_or_else(|| self.path_of(&change.name, &read, cx), |path| (*path).clone());
                        let paths = read.changes.iter().map(path).collect();
                        self.next = Read { reading: Arc::new(read), paths };
                        // The texts are those of before.
                        self.opened.texts.clear();
                        self.fill(cx);
                    }
                    // Without a sheet under way, what is shown is what was read.
                    None if self.making.is_none() && !matches!(self.told, Told::Known) => {
                        self.told = Told::Known;
                        cx.notify();
                    }
                    None => {}
                }
            }
            // What was read stays to be seen while the connection is away.
            Err(Trouble::Unreachable) if matches!(self.told, Told::Known) => {}
            Err(trouble) => {
                self.told = Told::Failed(trouble);
                cx.notify();
            }
        }
    }

    fn path_of(&self, name: &str, read: &Reading, cx: &App) -> FilePath {
        match (&read.root, &self.held) {
            (Some(root), _) => FilePath::new(&self.folder, &format!("{}/{name}", root.trim_end_matches(['/', '\\']))),
            (None, Some(held)) if held.repository.read(cx).status().is_some() => held.repository.read(cx).path(name),
            _ => FilePath::new(&self.folder, name),
        }
    }

    /// Reads the texts for the gaps that are open, then makes the sheet.
    fn fill(&mut self, cx: &mut Context<Self>) {
        let Read { reading, paths } = self.next.clone();
        let open: Vec<usize> = (0..reading.changes.len())
            .filter(|at| {
                let name = &reading.changes[*at].name;
                self.opened.gaps.get(name).is_some_and(|gaps| !gaps.is_empty()) && !self.opened.texts.contains_key(name)
            })
            .collect();
        let (Some(disk), false) = (self.disk(), open.is_empty()) else { return self.make(cx) };
        let of = self.of.clone();
        let asked = |at: usize| (reading.changes[at].name.clone(), reading.changes[at].old_name.clone(), paths[at].clone());
        let asked: Vec<_> = open.into_iter().map(asked).collect();
        self.making = Some(cx.spawn(async move |this, cx| {
            let (mut texts, mut failed) = (Vec::new(), Vec::new());
            for (name, old_name, path) in asked {
                match source::new_text(&disk, &of, &name, old_name.as_deref(), &path).await {
                    Ok(text) => texts.push((name, text)),
                    Err(trouble) => failed.push((name, trouble)),
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.opened.texts.extend(texts);
                for (name, trouble) in failed {
                    // It can be asked for again.
                    this.opened.gaps.remove(&name);
                    this.trouble = Some(match trouble {
                        Trouble::TooMuch | Trouble::TooLarge => (t(cx, "This file is too large to show the lines that did not change."), None),
                        trouble => (trouble.words(cx), trouble.detail()),
                    });
                }
                this.make(cx);
            });
        }));
    }

    fn make(&mut self, cx: &mut Context<Self>) {
        let (next, opened, acts, heads) = (self.next.clone(), self.opened.clone(), self.staged().is_some(), self.has_heads());
        self.making = Some(cx.spawn(async move |this, cx| {
            let reading = next.reading.clone();
            let sheet = Arc::new(cx.background_spawn(async move { Sheet::of(&reading, &opened, acts) }).await);
            loop {
                let looks = |this: &Self, cx: &App| (this.top(cx), this.chosen.clone());
                let Ok((before, looked)) = this.read_with(cx, |this, cx| (this.sheet.clone(), looks(this, cx))) else { return };
                let (after, (top, chosen)) = (sheet.clone(), looked.clone());
                let found = cx.background_spawn(async move {
                    let place = top.and_then(|top| after.place(&before, &top, heads));
                    let chosen = chosen.and_then(|lines| Some(Chosen { file: after.still_has(&before, lines.file, lines.from, lines.to)?, ..lines }));
                    (place, chosen)
                });
                let (place, chosen) = found.await;
                let shown = this.update(cx, |this, cx| {
                    // The reader went on in the meantime.
                    let still = looks(this, cx) == looked;
                    if still {
                        this.show(&next, sheet.clone(), place, chosen, cx);
                    }
                    still
                });
                if shown.unwrap_or(true) {
                    return;
                }
            }
        }));
    }

    /// Shows it, with this line at the top and these lines selected.
    fn show(&mut self, read: &Read, sheet: Arc<Sheet>, place: Option<DiffLinePosition>, chosen: Option<Chosen>, cx: &mut Context<Self>) {
        // A selection in the middle of a line is one of whole lines now, which is what is asked about.
        let lines = chosen.as_ref().and_then(|lines| {
            let name = sheet.files.get(lines.file)?.path().clone();
            Some(DiffLineRange::new(name, side(lines.from.0), lines.from.1, lines.to.1).with_end_side(side(lines.to.0)))
        });
        self.state.update(cx, |state, cx| {
            state.set_files(sheet.files.iter().cloned(), cx);
            state.set_selected_lines(lines, cx);
            if let Some(place) = place {
                state.scroll_to_line(place, cx);
            }
        });
        let before = std::mem::replace(&mut self.sheet, sheet);
        // To give back the lines of a large one takes a while too.
        cx.background_spawn(async move { drop(before) }).detach();
        if !Arc::ptr_eq(&self.read, &read.reading) {
            self.pictures.compare(&self.read, &read.reading, cx);
            (self.read, self.paths) = (read.reading.clone(), read.paths.clone());
            cx.emit(DocumentEvent::Changed);
        }
        self.told = Told::Known;
        self.making = None;
        let stale = &self.sheet.stale;
        let missed = std::mem::replace(&mut self.missed, !stale.is_empty());
        if !stale.is_empty() {
            for name in stale {
                self.opened.texts.remove(name);
            }
            if missed || self.staged().is_none() {
                for name in stale {
                    self.opened.gaps.remove(name);
                }
                self.missed = false;
                self.trouble = Some((t(cx, "The file has changed since then, so the lines that did not change cannot be shown."), None));
            } else {
                // Somebody wrote between the two readings. Both are read once more, and what was opened stays open.
                self.anew = true;
                self.read(cx);
            }
        }
        (self.gone_to, self.chosen) = (None, chosen);
        self.go(cx);
        cx.notify();
    }

    fn top(&self, cx: &App) -> Option<DiffLinePosition> {
        let state = self.state.read(cx);
        state.top_visible_line(DiffSide::Modified).or_else(|| state.top_visible_line(DiffSide::Original))
    }

    /// Goes to the place that was asked for.
    fn go(&mut self, cx: &mut Context<Self>) {
        let Some(at) = self.at.take_if(|_| !self.sheet.files.is_empty()) else { return };
        let file = at.file.as_ref().map_or(Some(0), |wanted| self.paths.iter().position(|path| path == wanted));
        let Some(name) = file.and_then(|file| self.sheet.files.get(file)).map(|file| file.path().clone()) else { return };
        self.state.update(cx, |state, cx| {
            let line = DiffLinePosition::new(name.clone(), DiffSide::Modified, at.line);
            if at.line > 1 && state.has_line(&line) { state.scroll_to_line(line, cx) } else { state.scroll_to_file(&name, cx) }
        });
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let top = self.top(cx);
        let Some(mut next) = self.sheet.next_change(top.as_ref(), self.gone_to, forward) else { return };
        let mut line = self.over(next, cx);
        // It stands there already, and a key that moves nothing seems not to work.
        if self.gone_to.is_none() && top.as_ref() == Some(&line) {
            next = self.sheet.next_change(None, Some(next), forward).unwrap_or(next);
            line = self.over(next, cx);
        }
        self.gone_to = Some(next);
        self.state.update(cx, |state, cx| state.scroll_to_line(line, cx));
    }

    /// The line to put at the top for a change: some lines over it say where one is.
    fn over(&self, change: usize, cx: &App) -> DiffLinePosition {
        let (to, state) = (&self.sheet.changes[change], self.state.read(cx));
        let above = |by: usize| Some(DiffLinePosition::new(to.path().clone(), to.side(), to.line().checked_sub(by).filter(|line| *line > 0)?));
        (1..=3).rev().filter_map(above).find(|line| state.has_line(line)).unwrap_or_else(|| to.clone())
    }

    fn choose_range(&mut self, range: &DiffLineRange, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(file) = self.sheet.file(range.path()) else { return };
        let place = self.bounds.contains(&pointer).then_some(pointer);
        self.chosen = Some(Chosen { file, from: (side_of(range.side()), range.start()), to: (side_of(range.end_side()), range.end()), place });
        cx.notify();
    }

    fn unchoose(&mut self, cx: &mut Context<Self>) {
        if self.chosen.take().is_some() {
            cx.notify();
        }
    }

    /// The pointer was let go. The viewer tells of lines that were chosen by their numbers; what was marked in the text is taken from where
    /// the pointer was.
    fn let_go(&mut self, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(from) = self.pressed.take() else { return };
        let state = self.state.read(cx);
        if state.selected_lines().is_some() || state.selected_text(cx).trim().is_empty() {
            return;
        }
        let to = self.pointer.clone().filter(|to| to.path() == from.path()).unwrap_or_else(|| from.clone());
        let Some(file) = self.sheet.file(from.path()) else { return };
        let place = self.bounds.contains(&pointer).then_some(pointer);
        self.chosen = Some(Chosen { file, from: (side_of(from.side()), from.line()), to: (side_of(to.side()), to.line()), place });
        cx.notify();
    }

    /// Puts the chosen lines into the message field.
    fn ask_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chosen) = self.chosen.take() else { return };
        let (Some(section), Some(path)) = (self.sheet.sections.get(chosen.file), self.paths.get(chosen.file)) else { return };
        let Some(words) = patch::quoted(section, path.as_str(), chosen.from, chosen.to) else { return };
        // The first line says the file and the lines.
        let short = words.lines().count() <= QUOTED && !words.lines().any(is_long);
        let words = if short { words } else { words.lines().next().unwrap_or_default().trim_end_matches(':').to_owned() };
        to_prompt(ForPrompt::Lines(words), window, cx);
        self.state.update(cx, |state, cx| state.set_selected_lines(None, cx));
        cx.notify();
    }

    /// Copies what is selected, with all that its lines say.
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.chosen.as_ref().map(|chosen| (chosen.file, (chosen.from, chosen.to)));
        if let Some(whole) = self.sheet.whole(&self.state.read(cx).selected_text(cx), chosen) {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(whole));
        }
    }

    fn open_gap(&mut self, file: usize, gap: usize, cx: &mut Context<Self>) {
        let Some(change) = self.read.changes.get(file) else { return };
        self.opened.gaps.entry(change.name.clone()).or_default().insert(gap);
        self.trouble = None;
        self.fill(cx);
    }

    fn git_file(&self, file: usize) -> Option<&Listed> {
        let name = &self.read.changes.get(file)?.name;
        self.listed.iter().find(|listed| listed.file.path == *name)
    }

    fn act(&mut self, act: Act, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.doing.is_none()) else { return };
        let doing = Git::new(core, self.folder.clone()).act(act);
        self.trouble = None;
        self.doing = Some(cx.spawn(async move |this, cx| {
            let outcome = doing.await;
            let _ = this.update(cx, |this, cx| {
                this.doing = None;
                this.trouble = outcome.refused.map(|refusal| refusal.words(cx));
                this.read(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn stage(&mut self, file: usize, cx: &mut Context<Self>) {
        let (Some(listed), Some(staged)) = (self.git_file(file), self.staged()) else { return };
        self.act(if staged { Act::Unstage(Which::staged([&listed.file])) } else { Act::Stage(Which::unstaged([&listed.file])) }, cx);
    }

    /// Stages one part, or takes it out of what is staged.
    fn stage_hunk(&mut self, file: usize, hunk: usize, cx: &mut Context<Self>) {
        let (Some(change), Some(staged)) = (self.read.changes.get(file), self.staged()) else { return };
        let What::Lines(section) = &change.what else { return };
        if let Some(patch) = section.alone(hunk) {
            self.act(Act::Hunk { path: change.name.clone(), patch, unstage: staged }, cx);
        }
    }

    fn discard(&mut self, file: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(listed) = self.git_file(file) else { return };
        let this = cx.weak_entity();
        ask_to_discard(vec![(listed.file.clone(), listed.path.clone())], false, window, cx, move |act, _, cx| {
            let _ = this.update(cx, |this, cx| this.act(act, cx));
        });
    }

    /// Takes one part out of the file again. Git's own way to do that does not go through the core, so the text is written.
    fn discard_hunk(&mut self, file: usize, hunk: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(change), Some(path)) = (self.read.changes.get(file), self.paths.get(file).cloned()) else { return };
        let What::Lines(section) = &change.what else { return };
        let Some(hunk) = section.hunks.get(hunk).filter(|hunk| hunk.is_text()).cloned() else { return };
        let about = t_with(
            cx,
            "These lines of \"{{file}}\" go back to their staged or last committed version. This cannot be undone.",
            &[("file", coy_i18n::Arg::Str(path.name()))],
        );
        let question = Question { title: t(cx, "Discard this part?"), about, confirm: t(cx, "Discard"), look: ButtonVariant::Danger };
        let this = cx.weak_entity();
        confirm::ask(question, window, cx, move |_, cx| {
            let _ = this.update(cx, |this, cx| {
                this.rewrite(path, move |text| patch::taken_back(text, &hunk), cx);
            });
        });
    }

    fn settle(&mut self, file: usize, conflict: usize, keep: Keep, cx: &mut Context<Self>) {
        let (Some(change), Some(path)) = (self.read.changes.get(file), self.paths.get(file).cloned()) else { return };
        let What::Conflict(shown, _) = &change.what else { return };
        let shown = shown.clone();
        let settled = move |text: &str| conflict::settled(text, conflict, keep).filter(|_| *text == *shown);
        self.rewrite(path, settled, cx);
    }

    /// Writes what `change` makes of the text that the file has now; when it makes nothing of it, says why.
    fn rewrite(&mut self, path: FilePath, change: impl FnOnce(&str) -> Option<String> + Send + 'static, cx: &mut Context<Self>) {
        let Some(disk) = self.disk().filter(|_| self.doing.is_none()) else { return };
        self.trouble = None;
        self.doing = Some(cx.spawn(async move |this, cx| {
            // Nothing when it was written, and why not when it was not.
            let work = async move {
                match disk.read(&path).await? {
                    Content::Text(text) if text.read_only == Some(ReadOnly::Encoding) => Ok(Some(NOT_TEXT)),
                    Content::Text(text) => match change(&text.text) {
                        Some(new) => disk.write(&path, new, &text.text).await.map(|_| None),
                        None => Ok(Some(CHANGED)),
                    },
                    Content::Binary | Content::TooLarge => Ok(Some(CHANGED)),
                }
            };
            let written = cx.background_spawn(work).await;
            let _ = this.update(cx, |this, cx| {
                this.doing = None;
                this.trouble = match written {
                    Ok(why) => why.map(|why| (t(cx, why), None)),
                    Err(Trouble::Changed(_) | Trouble::ChangedKind) => Some((t(cx, CHANGED), None)),
                    Err(Trouble::TooLong) => Some((t(cx, TOO_LARGE), None)),
                    Err(trouble) => Some((trouble.words(cx), trouble.detail())),
                };
                this.read(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn open_file(&self, file: usize, line: Option<usize>, window: &mut Window, cx: &mut App) {
        if let Some(path) = self.paths.get(file) {
            super::open(&self.folder, Open::keep(DocumentKey::file(path.clone())).at(line.map(Spot::line)), window, cx);
        }
    }

    /// The file that the menu of the tab is about.
    fn one_file(&self) -> Option<&FilePath> {
        if let DiffOf::File { path, .. } = &self.of { Some(path) } else { None }
    }

    fn in_two(&self, cx: &App) -> bool {
        !BenchPrefs::get(cx).diff_in_one && self.bounds.size.width >= px(view::TWO)
    }
}

impl EventEmitter<DocumentEvent> for DiffDocument {}

impl Focusable for DiffDocument {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        // The arrows and the selection are the viewer's.
        if self.sheet.files.is_empty() { self.focus.clone() } else { self.state.read(cx).focus_handle(cx) }
    }
}

impl Document for DiffDocument {
    fn title(&self, cx: &App) -> SharedString {
        match &self.of {
            DiffOf::File { path, staged: false } => path.name().to_owned().into(),
            DiffOf::File { path, staged: true } => t_with(cx, "{{name}} (staged)", &[("name", coy_i18n::Arg::Str(path.name()))]),
            DiffOf::All { staged: false } => t(cx, "Changes"),
            DiffOf::All { staged: true } => t(cx, "Staged Changes"),
            DiffOf::Commit { hash } => match &self.read.about {
                Some(about) if !about.subject.is_empty() => about.subject.clone().into(),
                _ => hash.chars().take(7).collect::<String>().into(),
            },
            DiffOf::Stash { stash } => stash.words().to_owned().into(),
            DiffOf::Turn { .. } => t(cx, "Turn changes"),
            DiffOf::Pull { file } => file.name.rsplit('/').next().unwrap_or_default().to_owned().into(),
        }
    }

    fn icon(&self, _: &App) -> Icon {
        Icon::new(gpui_kit::assets::IconName::FileDiff)
    }

    fn tooltip(&self, _: &App) -> Option<SharedString> {
        match &self.of {
            DiffOf::File { path, .. } => Some(path.on_disk(&self.folder).into()),
            DiffOf::Commit { .. } => self.read.about.as_ref().map(|about| format!("{} {}", about.short_hash, about.subject).into()),
            DiffOf::Pull { file } => Some(format!("#{} {}", file.number, file.name).into()),
            _ => None,
        }
    }

    fn menu(&mut self, menu: PopupMenu, _: &mut Window, cx: &mut Context<Self>) -> PopupMenu {
        let Some(path) = self.one_file().cloned() else { return menu };
        let folder = self.folder.clone();
        let copied = path.on_disk(&folder);
        menu.item(
            PopupMenuItem::new(t(cx, "Open file")).on_click(move |_, window, cx| super::open(&folder, Open::keep(DocumentKey::file(path.clone())), window, cx)),
        )
        .item(PopupMenuItem::new(t(cx, "Copy path")).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))))
        .separator()
    }

    fn shown(&mut self, shown: bool, _: &mut Window, cx: &mut Context<Self>) {
        if !shown {
            // An answer that is on its way would find nobody.
            (self.held, self.reading, self.waits, self.again) = (None, None, false, false);
            return;
        }
        let repository = watch::repository(&self.folder, cx);
        // They stay as they are, and what is on GitHub changes no file here.
        let follows = !matches!(self.of, DiffOf::Commit { .. } | DiffOf::Stash { .. } | DiffOf::Pull { .. });
        let files = follows.then(|| watch::files(&self.folder, cx));
        let mut hears = vec![cx.observe(&repository, move |this, _, cx| {
            if follows || matches!(this.told, Told::Reading) {
                this.read(cx);
            }
        })];
        hears.extend(files.as_ref().map(|files| {
            cx.subscribe(files, |this, _, change: &watch::Change, cx| {
                // Git tells of the rest: which files there are, and how many lines changed. A line that is written anew changes neither.
                let written = this.read.changes.iter().zip(this.paths.iter()).filter(|(shown, path)| shown.what.is_picture() && change.touches(path));
                let written: Vec<_> = written.map(|(shown, _)| shown.name.clone()).collect();
                if !written.is_empty() {
                    written.iter().for_each(|name| this.pictures.touched(name));
                    cx.notify();
                }
                if this.paths.iter().chain(this.one_file()).any(|path| change.touches(path)) {
                    this.read(cx);
                }
            })
        }));
        self.held = Some(Held { repository, _files: files, _hears: hears });
        // Somebody may have pushed meanwhile.
        if follows || matches!(self.of, DiffOf::Pull { .. }) || !matches!(self.told, Told::Known) {
            self.read(cx);
        }
    }

    fn set_core(&mut self, core: Option<Core>, _: &mut Window, cx: &mut Context<Self>) {
        if core.is_none() && std::mem::take(&mut self.waits) {
            self.told = Told::Lost;
        }
        (self.core, self.reading, self.doing) = (core, None, None);
        self.pictures.try_again();
        self.read(cx);
        cx.notify();
    }

    fn reopened(&mut self, at: Option<Spot>, _: &mut Window, cx: &mut Context<Self>) {
        self.at = at;
        self.go(cx);
    }

    fn renamed(&mut self, key: &DocumentKey, _: &mut Window, cx: &mut Context<Self>) {
        if let DocumentKey::Diff { of } = key {
            self.of = of.clone();
            self.read(cx);
        }
    }
}
