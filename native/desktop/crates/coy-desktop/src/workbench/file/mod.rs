//! A file as a document: its text in the Kit's code editor, a Markdown file also as a page, a picture as a picture, and a document of Word, Excel
//! or PowerPoint or a PDF as its pages.
//!
//! The agent writes files all the time, so a file that changes on the disk is the normal case. A document without changes of its own goes
//! along, and whoever reads stays at the line where they are. One with changes says so and leaves it to the person which one holds.
//! What the disk said last is the [`Paper`], and the core writes over nothing else (`projectFs/writeText` compares the whole text).
//!
//! No read is under way while a text is written, so an answer from before cannot bring the old text back.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::diff::{DiffFile, DiffState};
use gpui_kit::component::input::{Copy, Editor, EditorState, InputEvent, Replace, RopeExt, Search};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::diff::{Words, between, drawn};
use super::document::{AnyDocument, Closing, Document, DocumentEvent, DocumentKey, Spot};
use super::folder::{FilePath, Folder};
use super::fs::{Answer, Content, Disk, ReadOnly, Trouble, can_be_written};
use super::{BenchPrefs, ForPrompt, keys, side, watch};
use crate::confirm::{self, Choice, Question};
use crate::connection::Core;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::workbench;

pub mod colors;
mod face;
mod find;
mod habits;
mod language;
mod pages;
pub(super) mod picture;
mod place;
mod text;

use find::{FindBar, FindEvent, GoTo};
use habits::Habits;
use pages::{NoPages, Pages};
use picture::Picture;
use place::Place;
use text::{Heard, Mine, Paper, Step, heard};

actions!(
    file,
    [
        /// Writes the document that has the keys.
        Save,
        /// Asks for a line, and goes there.
        GoToLine
    ]
);

pub fn open(folder: &Folder, path: FilePath, at: Option<Spot>, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnyDocument {
    AnyDocument::new(cx.new(|cx| FileDocument::new(folder.clone(), path, at, core, window, cx)))
}

/// Whether the file is a document that is seen as its pages.
pub use pages::has_pages;
pub use picture::is_picture;

/// A picture as the page draws it.
type Drawing = Result<Arc<RenderImage>, ImageCacheError>;

/// What there is of the file.
enum Shows {
    /// Nothing yet.
    Reading,
    Text,
    Binary,
    TooLarge,
    Failed(Trouble),
}

/// How it is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Face {
    Text,
    /// Markdown as a page.
    Page,
    Picture,
    /// A document as its pages.
    Pages,
    /// What the disk says beside what the person has changed.
    Difference,
}

/// The text in its editor.
struct Sheet {
    editor: Entity<EditorState>,
    paper: Paper,
    encoding: String,
    read_only: Option<ReadOnly>,
    habits: Habits,
    unsaved: bool,
    wrapping: Wrapping,
    /// The disk says something else than what the person's changes were made on.
    clash: Option<Clash>,
    /// What was written when the connection was lost: it may have arrived.
    sent: Option<Arc<str>>,
    _hears: [Subscription; 2],
}

impl Sheet {
    /// Whether the editor says something else than the disk. A syllable that is being composed is in the editor and has told nothing yet, so
    /// this is asked anew wherever something could be lost, and `unsaved` is what is shown.
    fn differs(&self, cx: &App) -> bool {
        !place::says(self.editor.read(cx).text(), &self.paper.text)
    }

    /// Whether the person can write in it. Where the editor has not all that the file says, nothing of it may ever go to the disk.
    fn is_editable(&self) -> bool {
        self.read_only.is_none() && !self.paper.is_cut()
    }

    /// The other text, while there is one.
    fn theirs(&self) -> Option<&Theirs> {
        if let Some(Clash::Text(theirs)) = &self.clash { Some(theirs) } else { None }
    }
}

/// Whether long lines go on in the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wrapping {
    AsChosen,
    /// It has a line that cannot be drawn as one, see [`place::has_long_line`].
    Always,
    /// The editor wraps a whole text at once, and again whenever the pane gets another width. For one of this size that takes too long.
    Never,
}

impl Wrapping {
    fn of<'a>(size: usize, chunks: impl IntoIterator<Item = &'a str>) -> Wrapping {
        match () {
            _ if place::has_long_line(chunks) => Wrapping::Always,
            _ if size > language::COLOURED => Wrapping::Never,
            _ => Wrapping::AsChosen,
        }
    }

    fn wraps(self, chosen: bool) -> bool {
        self == Wrapping::Always || (chosen && self == Wrapping::AsChosen)
    }
}

/// What became of the file on the disk while there were changes of the person's own.
enum Clash {
    Text(Theirs),
    /// It is no text any more.
    Other,
    Gone,
}

/// What the disk says instead of what the person's changes were made on.
#[derive(Clone)]
struct Theirs {
    paper: Paper,
    encoding: String,
    read_only: Option<ReadOnly>,
}

impl Theirs {
    fn is_editable(&self) -> bool {
        self.read_only.is_none() && !self.paper.is_cut()
    }
}

/// What a read has brought, made ready beside the interface.
enum Ready {
    Text(Box<ReadyText>),
    Binary,
    TooLarge,
    Failed(Trouble),
}

struct ReadyText {
    paper: Paper,
    /// From the paper that was there before to this one.
    step: Option<Step>,
    encoding: String,
    read_only: Option<ReadOnly>,
    habits: Habits,
    language: &'static str,
}

/// The comparison with the disk.
struct Difference {
    state: Entity<DiffState>,
    words: Words,
    /// How wide it came out, which decides whether it has two columns.
    width: Pixels,
    /// The colours come when they are ready, and the marks are those of what is in view.
    _draws: Subscription,
}

struct FileDocument {
    folder: Folder,
    path: FilePath,
    core: Option<Core>,
    focus: FocusHandle,
    shows: Shows,
    face: Face,
    sheet: Option<Sheet>,
    picture: Option<Entity<Picture>>,
    pages: Option<(Entity<Pages>, Subscription)>,
    page: Option<Entity<TextViewState>>,
    /// The pictures of the page, by their addresses; `None` while one is on its way.
    pictures: HashMap<SharedString, Option<Drawing>>,
    difference: Option<Difference>,
    find: Option<(Entity<FindBar>, Subscription)>,
    go_to: Option<(Entity<GoTo>, Subscription)>,
    /// Where to go once there is a text.
    at: Option<Spot>,
    /// Whether long lines go on in the next one, when that was said for this document.
    wraps: Option<bool>,
    /// Why the last write went wrong.
    trouble: Option<Trouble>,
    kept: bool,
    /// The newest read. One that it takes the place of is dropped with its answer.
    reading: Option<Task<()>>,
    /// Something changed while a text was read or written.
    read_after: bool,
    saving: Option<Task<()>>,
    /// The person wants the next write to take the place of what is no text.
    replaces: bool,
    /// It takes a while: without a connection it waits for the next one.
    saves_slowly: bool,
    /// Who wants to know whether the next write arrives.
    waiting: Vec<oneshot::Sender<bool>>,
    comparing: Option<Task<()>>,
    /// Nothing is there yet, and it takes so long that somebody may ask themselves whether anything happens.
    slow: bool,
    _patience: Task<()>,
    /// While it is shown.
    watch: Option<(Entity<watch::Files>, Subscription)>,
    _focused: Subscription,
}

impl FileDocument {
    fn new(folder: Folder, path: FilePath, at: Option<Spot>, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> FileDocument {
        let focus = cx.focus_handle();
        let _focused = cx.on_focus(&focus, window, |this, window, cx| this.pass_focus(window, cx));
        let (is_picture, has_pages) = (picture::is_picture(path.name()), pages::has_pages(path.name()));
        FileDocument {
            // Who comes for a line wants the text, also of a picture that is one.
            face: match () {
                _ if is_picture && at.is_none() => Face::Picture,
                _ if has_pages && (at.is_none() || !pages::is_text(path.name())) => Face::Pages,
                _ => Face::Text,
            },
            picture: is_picture.then(|| cx.new(|_| Picture::new())),
            pages: has_pages.then(|| {
                let pages = cx.new(|cx| Pages::new(window, cx));
                // An older core makes none, and the file is what it was without them.
                let hears = cx.subscribe_in(&pages, window, |this, _, _: &NoPages, window, cx| {
                    if let Some((pages, _)) = this.pages.take() {
                        pages.update(cx, |pages, cx| pages.let_go(window, cx));
                    }
                    this.turn_to(Face::Text, window, cx);
                });
                (pages, hears)
            }),
            folder,
            path,
            core,
            focus,
            shows: Shows::Reading,
            sheet: None,
            page: None,
            pictures: HashMap::new(),
            difference: None,
            find: None,
            go_to: None,
            at,
            wraps: None,
            trouble: None,
            kept: false,
            reading: None,
            read_after: false,
            saving: None,
            replaces: false,
            saves_slowly: false,
            waiting: Vec::new(),
            comparing: None,
            slow: false,
            _patience: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(picture::PATIENCE).await;
                let _ = this.update(cx, |this, cx| {
                    this.slow = true;
                    cx.notify();
                });
            }),
            watch: None,
            _focused,
        }
    }

    fn disk(&self) -> Option<Disk> {
        Some(Disk::new(self.core.clone()?, self.folder.clone()))
    }

    // -- What the disk says ----------------------------------------------------------------------------------------------------------

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(disk) = self.disk() else { return };
        if let Some(picture) = self.picture.clone().filter(|_| self.face == Face::Picture) {
            return picture.update(cx, |picture, cx| picture.read(&disk, &self.path, window, cx));
        }
        if let Some(pages) = self.shown_pages() {
            return pages.update(cx, |pages, cx| pages.read(disk, &self.path, cx));
        }
        if self.saving.is_some() {
            self.read_after = true;
            return;
        }
        self.read_after = false;
        let read = disk.read(&self.path);
        let settings = self.sheet.is_none().then(|| disk.editor_settings(&self.path));
        let name = self.path.name().to_owned();
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = read.await;
            // Without them it is edited by what the text says.
            let settings = match settings {
                Some(settings) => settings.await.ok(),
                None => None,
            };
            let Ok(before) = this.read_with(cx, |this, _| this.sheet.as_ref().map(|sheet| sheet.paper.text.clone())) else { return };
            let known = before.clone();
            let ready = cx.background_spawn(async move { Ready::of(answer, before, settings, &name) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reading = None;
                // Its step leads on from what was known then. The person may have chosen the other text since.
                if this.sheet.as_ref().map(|sheet| sheet.paper.text.as_ptr()) != known.as_ref().map(|text| text.as_ptr()) {
                    return this.read(window, cx);
                }
                this.hear(ready, window, cx);
                if this.read_after {
                    this.read_again(window, cx);
                }
            });
        }));
    }

    /// The disk says that something changed. A read that is under way goes on to its end, and another follows it: if each change began a new one,
    /// a file that is written all the time, like a log, would be shown as it was at the beginning.
    fn read_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pages) = self.shown_pages() {
            pages.update(cx, |pages, cx| pages.changed(cx));
        } else if self.reading.is_some() {
            self.read_after = true;
        } else {
            self.read(window, cx);
        }
    }

    fn hear(&mut self, ready: Ready, window: &mut Window, cx: &mut Context<Self>) {
        let shows = match ready {
            Ready::Text(ready) => return self.hear_text(*ready, window, cx),
            Ready::Binary => Shows::Binary,
            Ready::TooLarge => Shows::TooLarge,
            Ready::Failed(trouble) => Shows::Failed(trouble),
        };
        match (&mut self.sheet, &shows) {
            // What is there stays: the text can be read without a connection, and is read again when it is back.
            (Some(_), Shows::Failed(Trouble::Unreachable | Trouble::Busy)) => {}
            // The person may be about to copy something out of it, and it may come back at once, as it does when a branch is changed.
            (Some(sheet), Shows::Failed(Trouble::Missing)) => {
                if !matches!(sheet.clash.replace(Clash::Gone), Some(Clash::Gone)) {
                    self.trouble = None;
                }
            }
            (Some(sheet), _) if sheet.differs(cx) => sheet.clash = Some(Clash::Other),
            _ => {
                self.put_away(cx);
                self.sheet = None;
                self.shows = shows;
            }
        }
        if self.face == Face::Difference && self.sheet.as_ref().and_then(Sheet::theirs).is_none() {
            self.turn_to(Face::Text, window, cx);
        }
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    fn hear_text(&mut self, ready: ReadyText, window: &mut Window, cx: &mut Context<Self>) {
        self.shows = Shows::Text;
        let Some(sheet) = &mut self.sheet else { return self.lay_out(ready, window, cx) };
        sheet.habits = ready.habits;
        let text = sheet.editor.read(cx).text();
        // The editor has a long line whole when the person has made it.
        let mine = match () {
            _ if place::says(text, &sheet.paper.text) => Mine::AsBefore,
            _ if place::says(text, &ready.paper.whole().text) => Mine::AsNow,
            _ => Mine::Own,
        };
        let heard = heard(&ready.paper.raw, &sheet.paper.raw, mine, sheet.sent.as_deref());
        sheet.sent = None;
        match heard {
            Heard::Same => (sheet.clash, sheet.encoding) = (None, ready.encoding),
            Heard::Clash => {
                sheet.clash = Some(Clash::Text(Theirs { paper: ready.paper, encoding: ready.encoding, read_only: ready.read_only }));
                // Whoever compares decides by what they see.
                if self.face == Face::Difference {
                    self.compare(window, cx);
                }
            }
            Heard::Ours | Heard::Follow => {
                // What the editor says goes on from there, with all of its lines.
                let paper = if heard == Heard::Ours { ready.paper.whole() } else { ready.paper };
                (sheet.paper, sheet.encoding, sheet.read_only, sheet.clash) = (paper, ready.encoding, ready.read_only, None);
                if let Some(step) = ready.step.filter(|_| heard == Heard::Follow) {
                    let (to, editable) = (sheet.paper.text.clone(), sheet.is_editable());
                    let editor = sheet.editor.clone();
                    editor.update(cx, |editor, cx| place::go_along(editor, &step, &to, editable, window, cx));
                }
                self.trouble = None;
            }
        }
        self.settle(window, cx);
    }

    /// The first text there is.
    fn lay_out(&mut self, ready: ReadyText, window: &mut Window, cx: &mut Context<Self>) {
        let ReadyText { paper, encoding, read_only, habits, language, .. } = ready;
        // Sentences go on in the next line by themselves.
        let wraps = *self.wraps.get_or_insert(BenchPrefs::get(cx).soft_wrap || habits.wraps || language::is_prose(self.path.name()));
        let wrapping = Wrapping::of(paper.text.len(), [&*paper.text]);
        let text = SharedString::from(paper.text.clone());
        let editor = cx.new(|cx| {
            EditorState::new(window, cx).language(language).tab_size(habits.tab()).soft_wrap(wrapping.wraps(wraps)).searchable(false).default_value(text)
        });
        let _hears = [
            cx.subscribe_in(&editor, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.settle(window, cx);
                }
            }),
            // A syllable that is being composed is no change yet, and the next preview would take the document away.
            cx.observe(&editor, |this, editor, cx| {
                if editor.read(cx).is_composing() {
                    this.keep(cx);
                }
            }),
        ];
        let sheet = Sheet { editor, paper, encoding, read_only, habits, unsaved: false, wrapping, clash: None, sent: None, _hears };
        // Before it is drawn: a text that can only be looked at is nothing that undo may bring back (`go_along`).
        sheet.editor.update(cx, |editor, cx| editor.set_readonly(!sheet.is_editable(), cx));
        self.sheet = Some(sheet);
        self.go(window, cx);
        if self.focus.is_focused(window) {
            self.pass_focus(window, cx);
        }
        self.settle(window, cx);
    }

    /// Looks whether something is unsaved, after the text or the paper has changed.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = &mut self.sheet else { return };
        let text = sheet.editor.read(cx).text();
        let (unsaved, wrapping) = (!place::says(text, &sheet.paper.text), Wrapping::of(text.len(), text.chunks()));
        if std::mem::replace(&mut sheet.wrapping, wrapping) != wrapping {
            self.wrap(window, cx);
        }
        let Some(sheet) = &mut self.sheet else { return };
        let changed = std::mem::replace(&mut sheet.unsaved, unsaved) != unsaved;
        let (clash, compares) = (sheet.clash.is_some(), sheet.theirs().is_some());
        if !unsaved && !clash {
            // There is nothing left that would have to be saved.
            self.trouble = None;
        }
        if unsaved {
            self.keep(cx);
        } else if changed && clash {
            // The person went back to where they began, so the disk leads again.
            self.read(window, cx);
        }
        if let (Face::Page, Some(page), Some(sheet)) = (self.face, &self.page, &self.sheet) {
            let text = sheet.editor.read(cx).text().to_string();
            page.update(cx, |page, cx| page.set_text(&text, cx));
        }
        if self.face == Face::Difference && !compares {
            self.turn_to(Face::Text, window, cx);
        }
        if changed {
            cx.emit(DocumentEvent::Changed);
        }
        cx.notify();
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.kept, true) {
            cx.emit(DocumentEvent::Kept);
        }
    }

    // -- Saving ----------------------------------------------------------------------------------------------------------------------

    /// Ctrl+S.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = &self.sheet else { return };
        if matches!(sheet.clash, Some(Clash::Text(_) | Clash::Other)) {
            let this = cx.entity().downgrade();
            // With what is no text there is nothing to compare.
            let compares = sheet.theirs().is_some();
            let choice = self.which_one(compares, cx);
            return confirm::ask_which(choice, window, cx, move |way, window, cx| {
                let _ = this.update(cx, |this, cx| match way {
                    0 if compares => this.compare(window, cx),
                    _ => drop(this.save_over(window, cx)),
                });
            });
        }
        drop(self.write(window, cx));
    }

    /// The question which one holds. `compares` offers to look at both first.
    fn which_one(&self, compares: bool, cx: &App) -> Choice {
        let name = self.path.name();
        let compare = compares.then(|| (t(cx, "Compare"), ButtonVariant::Default));
        Choice {
            title: t_with(cx, "{{name}} was changed on disk, too", &[("name", coy_i18n::Arg::Str(name))]),
            about: t(cx, "If you save your version, what was written to the file in the meantime is lost."),
            more: None,
            ways: compare.into_iter().chain([(t(cx, "Save my version"), ButtonVariant::Danger)]).collect(),
        }
    }

    fn save_over(&mut self, window: &mut Window, cx: &mut Context<Self>) -> oneshot::Receiver<bool> {
        self.replaces = true;
        self.keep_mine(window, cx);
        self.write(window, cx)
    }

    /// Writes what the editor says. The answer is whether it is on the disk.
    fn write(&mut self, window: &mut Window, cx: &mut Context<Self>) -> oneshot::Receiver<bool> {
        let (tell, told) = oneshot::channel();
        self.waiting.push(tell);
        // The one that is under way has left with an older text; this one goes after it.
        if self.saving.is_none() {
            self.write_now(window, cx);
        }
        told
    }

    fn write_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = std::mem::take(&mut self.waiting);
        let answer = |saved: bool| {
            waiting.into_iter().for_each(|tell| {
                let _ = tell.send(saved);
            })
        };
        let replaces = std::mem::take(&mut self.replaces);
        let (gone, replaces) = match self.sheet.as_ref().filter(|sheet| sheet.is_editable()).map(|sheet| &sheet.clash) {
            Some(None) => (false, false),
            Some(Some(Clash::Gone)) => (true, false),
            Some(Some(Clash::Other)) if replaces => (true, true),
            _ => return answer(false),
        };
        let (Some(core), Some(sheet)) = (self.core.clone(), &mut self.sheet) else {
            self.trouble = Some(Trouble::Unreachable);
            cx.notify();
            return answer(false);
        };
        self.trouble = None;
        if !gone && !sheet.differs(cx) {
            cx.notify();
            return answer(true);
        }
        // A syllable that is being composed would end with this.
        if sheet.habits.ends_last_line && !sheet.editor.read(cx).is_composing() {
            sheet.editor.update(cx, |editor, cx| place::end_last_line(editor, window, cx));
        }
        self.read_after |= self.reading.take().is_some();
        let (text, paper, encoding) = (sheet.editor.read(cx).text().clone(), sheet.paper.clone(), sheet.encoding.clone());
        if gone {
            // It is made empty first. From here on what stands in the editor is the person's own, until it has arrived.
            sheet.paper = sheet.paper.emptied();
        }
        let before = sheet.paper.raw.clone();
        // One that lies elsewhere is made in the folder that it was in.
        let (home, path) = home(&self.folder, &self.path);
        let disk = Disk::new(core, home.clone());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(picture::PATIENCE).await;
            let _ = this.update(cx, |this, cx| {
                this.saves_slowly = this.saving.is_some();
                cx.notify();
            });
        })
        .detach();
        // All of it beside the window: a text of some megabytes is gone through and copied several times until it is on its way.
        let writing = cx.background_spawn(async move {
            let text: Arc<str> = text.to_string().into();
            let next = paper.saying(text);
            let written = if !can_be_written(&next.raw) || !can_be_written(&before) {
                // Before anything is made: an empty file would be all that is left of it.
                Err(Trouble::TooLong)
            } else if gone {
                let made = async {
                    // The core writes over nothing but the text that it is told, so what is no text goes into the bin first. A folder of that
                    // name is not what the person was asked about.
                    if replaces {
                        if disk.facts(&path).await?.is_folder {
                            return Err(Trouble::NotAFile);
                        }
                        disk.trash(&path).await?;
                    }
                    disk.create(&FilePath::new(&home, path.parent()), path.name(), false).await
                };
                match made.await {
                    // One that is back already is not written over: it says something else than nothing.
                    Ok(()) | Err(Trouble::Taken) => {
                        let file =
                            json!({ "root": home.path(), "rel": path.as_str(), "content": &*next.raw, "expectedContent": &*before, "encoding": encoding });
                        disk.call("projectFs/writeText", file).await.map(drop)
                    }
                    Err(trouble) => Err(trouble),
                }
            } else {
                disk.write(&path, next.raw.to_string(), &before).await.map(drop)
            };
            (next, written)
        });
        self.saving = Some(cx.spawn_in(window, async move |this, cx| {
            let (next, written) = writing.await;
            answer(written.is_ok());
            let _ = this.update_in(cx, |this, window, cx| this.wrote(next, written, window, cx));
        }));
        cx.notify();
    }

    fn wrote(&mut self, next: Paper, answer: Answer<()>, window: &mut Window, cx: &mut Context<Self>) {
        (self.saving, self.saves_slowly) = (None, false);
        let mut read = std::mem::take(&mut self.read_after);
        if let Some(sheet) = &mut self.sheet {
            match answer {
                Ok(_) => (sheet.paper, sheet.clash) = (next, None),
                // The read finds out what it says instead, and what follows.
                Err(Trouble::Changed(_) | Trouble::ChangedKind) => read = true,
                Err(trouble) => {
                    sheet.sent = (trouble == Trouble::Unknown).then_some(next.raw);
                    self.trouble = Some(trouble);
                }
            }
        }
        self.settle(window, cx);
        if read {
            self.read(window, cx);
        }
        if !self.waiting.is_empty() {
            self.write_now(window, cx);
        }
    }

    /// The person's changes hold: the next write goes over what the disk says now.
    fn keep_mine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = &mut self.sheet else { return };
        if let Some(Clash::Text(theirs)) = sheet.clash.take_if(|clash| matches!(clash, Clash::Text(_))) {
            (sheet.paper, sheet.encoding) = (theirs.paper.whole(), theirs.encoding);
        }
        self.settle(window, cx);
    }

    fn ask_for_theirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let about = match self.sheet.as_ref().and_then(Sheet::theirs) {
            Some(theirs) if theirs.is_editable() => "What is on disk takes their place. Undo brings them back while the file is open.",
            // What is only looked at takes nothing back.
            Some(_) => "They are lost for good, because the file on disk can only be viewed here now.",
            None => "They are lost for good, because the file on disk is no longer a text file.",
        };
        let question = Question { title: t(cx, "Discard your changes?"), about: t(cx, about), confirm: t(cx, "Discard"), look: ButtonVariant::Danger };
        let this = cx.entity().downgrade();
        confirm::ask(question, window, cx, move |window, cx| drop(this.update(cx, |this, cx| this.take_theirs(window, cx))));
    }

    /// What the disk says takes the place of the person's changes, as one step that can be undone.
    fn take_theirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = &self.sheet else { return };
        let theirs = match &sheet.clash {
            Some(Clash::Text(theirs)) => theirs.clone(),
            // It went while the person was asked, and what stands here is all that there is.
            Some(Clash::Gone) => return,
            Some(Clash::Other) => {
                self.put_away(cx);
                self.sheet = None;
                return self.read(window, cx);
            }
            // It says again what it said before the changes.
            None => Theirs { paper: sheet.paper.clone(), encoding: sheet.encoding.clone(), read_only: sheet.read_only },
        };
        let mine = sheet.editor.read(cx).text().clone();
        self.comparing = Some(cx.spawn_in(window, async move |this, cx| {
            let (from, to) = (mine.clone(), theirs.paper.text.clone());
            let step = cx.background_spawn(async move { Step::between(&from.to_string(), &to) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(sheet) = &mut this.sheet else { return };
                let now = match &sheet.clash {
                    None => Some(&sheet.paper),
                    Some(_) => sheet.theirs().map(|theirs| &theirs.paper),
                };
                if *sheet.editor.read(cx).text() != mine || now.is_none_or(|now| !Arc::ptr_eq(&now.raw, &theirs.paper.raw)) {
                    // Something was typed since, or the disk says something else again.
                    return this.take_theirs(window, cx);
                }
                (sheet.paper, sheet.encoding, sheet.read_only, sheet.clash) = (theirs.paper, theirs.encoding, theirs.read_only, None);
                let (editor, to, editable) = (sheet.editor.clone(), sheet.paper.text.clone(), sheet.is_editable());
                editor.update(cx, |editor, cx| place::go_along(editor, &step, &to, editable, window, cx));
                this.settle(window, cx);
            });
        }));
    }

    /// Shows what the disk says beside what the editor says, or shows it anew.
    fn compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((sheet, theirs)) = self.sheet.as_ref().and_then(|sheet| Some((sheet, sheet.theirs()?))) else { return };
        let (mine, theirs, name) = (sheet.editor.read(cx).text().clone(), theirs.paper.clone(), self.path.name().to_owned());
        let anew = self.face == Face::Difference;
        let language = language::language(&name, &theirs.text);
        self.comparing = Some(cx.spawn_in(window, async move |this, cx| {
            let (files, words) = cx.background_spawn(async move { difference(&theirs.whole().text, &mine.to_string(), &name) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // The person has gone back to the text, or there is nothing to compare any more.
                if anew && this.face != Face::Difference || this.sheet.as_ref().and_then(Sheet::theirs).is_none() {
                    return;
                }
                let files = files.into_iter().map(|file| file.with_language(language));
                // What changed in a line is marked by us, as in every diff (`diff/words.rs`).
                let state = cx.new(|cx| DiffState::new(files, cx).with_context_lines(None).with_inline_unit(None));
                let width = this.difference.as_ref().map_or(px(0.), |before| before.width);
                let _draws = cx.observe(&state, |_, _, cx| cx.notify());
                this.difference = Some(Difference { state, words, width, _draws });
                if anew { cx.notify() } else { this.turn_to(Face::Difference, window, cx) }
            });
        }));
    }

    // -- Looking at it ---------------------------------------------------------------------------------------------------------------

    /// The person looks at it another way, and goes on there.
    fn show(&mut self, face: Face, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.turn_to(face, window, cx);
    }

    /// The same when the disk is the cause, or after a while. The keys stay with whoever has them, for the person may write to the agent by now.
    fn turn_to(&mut self, face: Face, window: &mut Window, cx: &mut Context<Self>) {
        let has_keys = self.focus.contains_focused(window, cx);
        self.face = face;
        if face != Face::Text {
            self.put_away(cx);
        }
        match face {
            Face::Page => {
                let text = self.sheet.as_ref().map(|sheet| sheet.editor.read(cx).text().to_string()).unwrap_or_default();
                self.page = Some(cx.new(|cx| TextViewState::markdown(&text, cx)));
            }
            // It was not read while the other was looked at.
            Face::Picture | Face::Pages => self.read(window, cx),
            Face::Text if self.sheet.is_none() => self.read(window, cx),
            _ => {}
        }
        if face != Face::Page {
            self.page = None;
            self.let_pictures_go(window, cx);
        }
        if face != Face::Difference {
            self.difference = None;
        }
        if has_keys {
            self.focus.focus(window, cx);
            self.pass_focus(window, cx);
        }
        cx.notify();
    }

    /// A picture of the page. One of the project comes from the core, as every file does. One from elsewhere is not fetched: whoever reads a
    /// file does not mean to tell a server so.
    fn picture_of_page(&mut self, address: &SharedString, cx: &mut Context<Self>) -> Option<Drawing> {
        if let Some(known) = self.pictures.get(address) {
            return known.clone();
        }
        let svg = cx.svg_renderer();
        let drawn = match picture::in_page(address) {
            picture::InPage::Data(format, bytes) => Some(cx.background_spawn(async move { picture::draw_for_page(format, bytes, svg) })),
            picture::InPage::File(format, path) => self.disk().map(|disk| {
                let read = disk.picture(&FilePath::new(&self.folder, format!("{}/{path}", self.path.parent()).trim_start_matches('/')));
                cx.background_spawn(async move { picture::draw_for_page(format, read.await?, svg) })
            }),
            picture::InPage::Elsewhere => None,
        };
        let Some(drawn) = drawn else {
            let error: Drawing = Err(ImageCacheError::Asset("it is not fetched".into()));
            self.pictures.insert(address.clone(), Some(error.clone()));
            return Some(error);
        };
        self.pictures.insert(address.clone(), None);
        let address = address.clone();
        cx.spawn(async move |this, cx| {
            let drawn = drawn.await.map_err(|trouble| ImageCacheError::Asset(format!("{trouble:?}").into()));
            let _ = this.update(cx, |this, cx| {
                this.pictures.insert(address, Some(drawn));
                // It is as high as its picture now.
                this.page.iter().for_each(|page| page.update(cx, |page, cx| page.invalidate_inline_layout(cx)));
                cx.notify();
            });
        })
        .detach();
        None
    }

    fn let_pictures_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (_, drawn) in self.pictures.drain() {
            if let Some(Ok(image)) = drawn {
                cx.drop_image(image, Some(window));
            }
        }
    }

    /// Closes the fields that lie over the text.
    fn put_away(&mut self, cx: &mut Context<Self>) {
        if let Some((find, _)) = self.find.take() {
            find.update(cx, |find, cx| find.end(cx));
        }
        self.go_to = None;
        cx.notify();
    }

    /// The pages, while they are what is looked at.
    fn shown_pages(&self) -> Option<Entity<Pages>> {
        self.pages.as_ref().filter(|_| self.face == Face::Pages).map(|(pages, _)| pages.clone())
    }

    /// Whether there is a text to turn to. Most pictures and documents have none.
    fn has_text(&self) -> bool {
        match self.face {
            Face::Picture => picture::is_drawn(self.path.name()),
            Face::Pages => pages::is_text(self.path.name()),
            _ => true,
        }
    }

    /// The frame gives the keys to the document, and the document to what is in it.
    fn pass_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pages) = self.shown_pages() {
            return pages.update(cx, |pages, cx| pages.take_keys(window, cx));
        }
        if let Some(sheet) = self.sheet.as_ref().filter(|_| self.face == Face::Text) {
            sheet.editor.update(cx, |editor, cx| editor.focus(window, cx));
        }
    }

    /// Goes to the place that was asked for.
    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sheet) = &self.sheet
            && let Some(at) = self.at.take()
        {
            sheet.editor.update(cx, |editor, cx| place::go_to(editor, &at, line_height(cx), window, cx));
        }
    }

    /// Copies what is chosen, with what the marks at the end of long lines stand for.
    fn copy(&mut self, _: &Copy, window: &mut Window, cx: &mut Context<Self>) {
        // The field of the search and the page have their own text to copy, and this hears of it before they do.
        let has_keys = |sheet: &&Sheet| sheet.editor.focus_handle(cx).is_focused(window);
        let Some(sheet) = self.sheet.as_ref().filter(|sheet| sheet.paper.is_cut()).filter(has_keys) else { return };
        let mut chosen: Vec<_> = sheet.editor.read(cx).selections().into_iter().map(|(part, _)| part).filter(|part| !part.is_empty()).collect();
        if chosen.is_empty() {
            return;
        }
        chosen.sort_by_key(|part| part.start);
        cx.stop_propagation();
        cx.write_to_clipboard(ClipboardItem::new_string(sheet.paper.meant(chosen).join("\n")));
    }

    fn find(&mut self, replaces: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_text() {
            return;
        }
        if self.face != Face::Text {
            self.show(Face::Text, window, cx);
        }
        let Some(sheet) = &self.sheet else { return };
        self.go_to = None;
        let editor = sheet.editor.clone();
        let (find, _) = self.find.get_or_insert_with(|| {
            let find = cx.new(|cx| FindBar::new(editor, window, cx));
            let hears = cx.subscribe_in(&find, window, |this, _, _: &FindEvent, window, cx| {
                this.put_away(cx);
                this.pass_focus(window, cx);
            });
            (find, hears)
        });
        find.update(cx, |find, cx| find.begin(replaces, window, cx));
        cx.notify();
    }

    fn ask_for_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_text() {
            return;
        }
        if self.face != Face::Text {
            self.show(Face::Text, window, cx);
        }
        let Some(sheet) = &self.sheet else { return };
        let lines = sheet.editor.read(cx).text().lines_len();
        self.put_away(cx);
        let go_to = cx.new(|cx| GoTo::new(lines, window, cx));
        let hears = cx.subscribe_in(&go_to, window, |this, _, at: &Option<Spot>, window, cx| {
            this.go_to = None;
            if at.is_some() {
                this.at.clone_from(at);
                this.go(window, cx);
            }
            this.pass_focus(window, cx);
            cx.notify();
        });
        self.go_to = Some((go_to, hears));
        cx.notify();
    }

    fn set_wraps(&mut self, wraps: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.wraps = Some(wraps);
        BenchPrefs::update(cx, |prefs| prefs.soft_wrap = wraps);
        self.wrap(window, cx);
        cx.notify();
    }

    fn wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = &self.sheet else { return };
        let wraps = sheet.wrapping.wraps(self.wraps == Some(true));
        sheet.editor.update(cx, |editor, cx| {
            let place = Place::of(editor);
            editor.set_soft_wrap(wraps, window, cx);
            place.restore_after_layout(editor, window, cx);
        });
    }
}

impl Ready {
    fn of(answer: Answer<Content>, before: Option<Arc<str>>, settings: Option<Value>, name: &str) -> Ready {
        match answer {
            Ok(Content::Text(text)) => {
                let habits = Habits::of(settings.as_ref(), &text.text);
                let paper = Paper::new(text.text).ending(habits.ends).drawn();
                let step = before.filter(|before| *before != paper.text).map(|before| Step::between(&before, &paper.text));
                let language = if paper.text.len() > language::COLOURED { language::PLAIN } else { language::language(name, &paper.text) };
                Ready::Text(Box::new(ReadyText { paper, step, encoding: text.encoding, read_only: text.read_only, habits, language }))
            }
            Ok(Content::Binary) => Ready::Binary,
            Ok(Content::TooLarge) => Ready::TooLarge,
            Err(trouble) => Ready::Failed(trouble),
        }
    }
}

/// The folder that a file is watched and made in, and its name from there on. For a file that lies elsewhere it is the one that it is in, and
/// [`watch::files_with`] names what changes there from that folder on, too.
fn home(folder: &Folder, path: &FilePath) -> (Folder, FilePath) {
    if !path.is_elsewhere() {
        return (folder.clone(), path.clone());
    }
    let home = Folder::new(if path.parent().is_empty() { "/".to_owned() } else { path.parent().to_owned() }, folder.thread());
    let path = FilePath::new(&home, path.as_str());
    (home, path)
}

/// From what the disk says to what the person has: what differs, with a few lines around it.
fn difference(theirs: &str, mine: &str, name: &str) -> (Vec<DiffFile>, Words) {
    let section = between(name, theirs, mine, CONTEXT);
    let files = DiffFile::parse(&drawn(&section).text()).inspect_err(|error| log::warn!("the comparison cannot be shown: {error:?}")).unwrap_or_default();
    let words = Words::of(files.iter().map(|file| (file.path().as_ref(), &section)));
    (files, words)
}

/// How many lines stand around what differs.
const CONTEXT: usize = 5;

/// The height of a line of code.
fn line_height(cx: &App) -> Pixels {
    px((f32::from(AppTheme::global(cx).font_code) * 1.55).round())
}

impl EventEmitter<DocumentEvent> for FileDocument {}

impl Focusable for FileDocument {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Document for FileDocument {
    fn title(&self, _: &App) -> SharedString {
        self.path.name().to_owned().into()
    }

    fn icon(&self, _: &App) -> Icon {
        file_icon(self.path.name())
    }

    fn tooltip(&self, _: &App) -> Option<SharedString> {
        Some(self.path.on_disk(&self.folder).into())
    }

    fn unsaved(&self, _: &App) -> bool {
        self.sheet.as_ref().is_some_and(|sheet| sheet.unsaved)
    }

    fn holds_changes(&self, cx: &App) -> bool {
        self.sheet.as_ref().is_some_and(|sheet| sheet.differs(cx))
    }

    /// Not when the disk says something else by now: which one holds is a question.
    fn save_now(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        if !self.holds_changes(cx) {
            return Task::ready(true);
        }
        let written = self.write(window, cx);
        cx.spawn(async move |_, _| written.await == Ok(true))
    }

    fn menu(&mut self, menu: PopupMenu, _: &mut Window, cx: &mut Context<Self>) -> PopupMenu {
        let this = cx.entity().downgrade();
        let item = |label: SharedString, enabled: bool, act: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let this = this.clone();
            PopupMenuItem::new(label).disabled(!enabled).on_click(move |_, window, cx| drop(this.update(cx, |this, cx| act(this, window, cx))))
        };
        let with_keys = |label: &str| workbench::with_keys(t(cx, label), label);
        let text = self.sheet.is_some();
        let wrapping = self.sheet.as_ref().map_or(Wrapping::Never, |sheet| sheet.wrapping);
        let wraps = wrapping.wraps(self.wraps == Some(true));
        menu.when(self.can_save(), |menu| menu.item(item(with_keys("Save file"), self.unsaved(cx), Self::save)))
            .when(text, |menu| {
                menu.item(item(with_keys("Find"), true, |this, window, cx| this.find(false, window, cx)))
                    .item(item(with_keys("Go to line"), true, Self::ask_for_line))
                    .item(
                        item(t(cx, "Wrap long lines"), wrapping == Wrapping::AsChosen, |this, window, cx| this.set_wraps(this.wraps != Some(true), window, cx))
                            .checked(wraps),
                    )
                    .separator()
            })
            .item(item(t(cx, "Copy path"), true, |this, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(this.path.on_disk(&this.folder)))))
            .item(item(t(cx, "Show in the file manager"), true, |this, _, cx| cx.reveal_path(this.path.on_disk(&this.folder).as_ref())))
            .item(item(t(cx, "Put into the message"), true, |this, window, cx| workbench::to_prompt(ForPrompt::Files(vec![this.path.clone()]), window, cx)))
    }

    fn closing(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Closing {
        let Some(sheet) = self.sheet.as_ref().filter(|sheet| sheet.differs(cx)) else { return Closing::Now };
        let clash = matches!(sheet.clash, Some(Clash::Text(_) | Clash::Other));
        let choice = Choice {
            title: t_with(cx, "Save your changes to {{name}}?", &[("name", coy_i18n::Arg::Str(self.path.name()))]),
            // It can be asked for a document that is not on the screen.
            about: format!("{}\n{}", t(cx, "They are lost if you close the file without saving."), self.path.on_disk(&self.folder)).into(),
            more: None,
            ways: vec![(t(cx, "Close without saving"), ButtonVariant::Danger), (t(cx, "Save"), ButtonVariant::Primary)],
        };
        let this = cx.entity();
        let over = clash.then(|| self.which_one(false, cx));
        Closing::Ask(
            choice,
            Box::new(move |way, window, cx| match (way, over) {
                (0, _) => Closing::Now,
                (_, None) => this.update(cx, |this, cx| {
                    let written = this.write(window, cx);
                    closes_once(written, window, cx)
                }),
                (_, Some(over)) => Closing::Ask(
                    over,
                    Box::new(move |_, window, cx| {
                        this.update(cx, |this, cx| {
                            let written = this.save_over(window, cx);
                            closes_once(written, window, cx)
                        })
                    }),
                ),
            }),
        )
    }

    fn closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picture) = &self.picture {
            picture.update(cx, |picture, cx| picture.let_go(window, cx));
        }
        if let Some((pages, _)) = &self.pages {
            pages.update(cx, |pages, cx| pages.let_go(window, cx));
        }
        self.let_pictures_go(window, cx);
    }

    fn shown(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.watch = shown.then(|| {
            let files = watch::files_with(&self.folder, &self.path, cx);
            let (_, path) = home(&self.folder, &self.path);
            let hears = cx.subscribe_in(&files, window, move |this, _, change: &watch::Change, window, cx| {
                if change.touches(&path) {
                    this.read_again(window, cx);
                }
            });
            (files, hears)
        });
        if shown {
            self.read(window, cx);
        }
    }

    fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        if let Some((pages, _)) = &self.pages {
            pages.update(cx, |pages, cx| pages.cut_off(cx));
        }
        if self.watch.is_some() {
            self.read(window, cx);
        }
        cx.notify();
    }

    fn reopened(&mut self, at: Option<Spot>, window: &mut Window, cx: &mut Context<Self>) {
        self.at = at;
        if self.at.is_some() && self.face != Face::Text && self.has_text() {
            let focused = self.focus.contains_focused(window, cx);
            self.face = Face::Text;
            (self.page, self.difference) = (None, None);
            if self.sheet.is_none() {
                self.read(window, cx);
            }
            if focused {
                self.pass_focus(window, cx);
            }
        }
        self.go(window, cx);
        cx.notify();
    }

    fn renamed(&mut self, key: &DocumentKey, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = key.path() else { return };
        self.path = path.clone();
        // An answer that is on its way is about the file that has the old name now.
        (self.reading, self.read_after) = (None, false);
        if let Some(sheet) = &self.sheet {
            let start = sheet.paper.text.get(..sheet.paper.text.len().min(200)).unwrap_or_default();
            let language = if sheet.paper.text.len() > language::COLOURED { language::PLAIN } else { language::language(self.path.name(), start) };
            sheet.editor.update(cx, |editor, cx| {
                if editor.language_name() != language {
                    editor.set_highlighter(language, cx);
                }
            });
        }
        if self.watch.is_some() {
            self.shown(true, window, cx);
        }
    }
}

/// Closes the document when the text has arrived. Otherwise it stays, and says why. What was typed until then is asked for once more.
fn closes_once(written: oneshot::Receiver<bool>, window: &mut Window, cx: &mut Context<FileDocument>) -> Closing {
    Closing::later(cx.spawn_in(window, async move |this, cx| match written.await {
        Ok(true) => this.update_in(cx, |this, window, cx| this.closing(window, cx)).unwrap_or(Closing::Now),
        _ => Closing::Stay,
    }))
}

/// The picture of a file by its name, in the tabs and in the tree.
pub fn file_icon(name: &str) -> Icon {
    match () {
        _ if picture::is_picture(name) => Icon::new(Lucide::Image),
        _ if language::is_prose(name) => Icon::new(IconName::FileText),
        _ if language::language(name, "") != language::PLAIN => Icon::new(Lucide::FileCode),
        _ => Icon::new(IconName::File),
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn a_file_elsewhere_hears_of_its_own_changes() {
        let folder = Folder::new("/w/demo", None);
        let hears = |path: &str, changed: &str| {
            let path = FilePath::new(&folder, path);
            let (home, named) = home(&folder, &path);
            // As the watch of that folder tells it.
            let change = watch::Change::Files(Rc::new([FilePath::new(&home, changed)].into()));
            (home.path().to_owned(), change.touches(&named))
        };
        assert_eq!(hears("/etc/app/settings.toml", "/etc/app/settings.toml"), ("/etc/app".to_owned(), true));
        assert_eq!(hears("/etc/app/settings.toml", "/etc/app/other.toml"), ("/etc/app".to_owned(), false));
        assert_eq!(hears("/hosts", "/hosts"), ("/".to_owned(), true));
        assert_eq!(hears("src/a.rs", "/w/demo/src/a.rs"), ("/w/demo".to_owned(), true));
    }

    #[test]
    fn a_comparison_shows_every_line_that_differs() {
        let mine = format!("// mine fn page() {{}}\n{}", "fn page() {}\n".repeat(29));
        for (theirs, mine) in [("fn page() {}\nfn page() { other() }\n", mine.as_str()), ("a\n", "b"), ("", "a\nb\n"), ("a\nb", "a\nc\n")] {
            let (files, _) = difference(theirs, mine, "settings.rs");
            assert_eq!(files.len(), 1, "{theirs:?}");
        }
    }
}
