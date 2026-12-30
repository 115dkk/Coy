//! The workbench: what a session works on, beside its conversation. The side panel shows the sessions, the files of the folder, a search
//! in them or what changed; the work pane has documents in tabs: a file, a diff, a terminal, a page of this computer. Both belong to the
//! folder and not to the session, so two sessions of one folder share them, and another folder's come back as they were left.
//!
//! [`Workbench`] is the frame. The shell makes it, tells it which core and which folder there is, and has it drawn around the sessions and
//! the conversation ([`Workbench::frame`]). Everybody else uses the functions of this module, which need no reference to anything:
//! [`open`] shows a document, [`here`] says which folder and session is looked at, [`to_prompt`] writes into the message field. They can be
//! called from anywhere, also from within a document or a view: what changes something happens once the caller is done.
//!
//! The parts are in folders of their own (`makers.rs`), and share the access to the core (`fs.rs`, `watch.rs`), the shortcuts
//! (`keys.rs`) and the pieces of a side view (`side.rs`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::{h_flex, window_paddings};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::connection::Core;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::{standby, windows};

mod became;
mod came_back;
pub mod changes_view;
pub mod diff;
pub mod document;
pub mod file;
pub mod files_view;
pub mod folder;
pub mod fs;
pub mod keys;
mod layout;
pub mod links;
mod long;
mod makers;
pub mod page;
mod pane;
mod prefs;
mod pulls;
pub mod search_view;
pub mod side;
pub mod side_chat;
pub mod terminal;
pub mod watch;
mod with_agents;

pub use document::{AnyDocument, Closing, DiffOf, Document, DocumentEvent, DocumentKey, Mark, Open, Spot};
pub use folder::{FilePath, Folder, FolderId};
use layout::{Layout, Stands, Wanted};
use pane::Pane;
pub use prefs::BenchPrefs;
pub use side::{AnySideView, Side, SideView};

/// What is looked at in a window. It is kept apart from the frame, so that a document can ask while that is busy with it.
#[derive(Clone, Default)]
struct Here {
    folder: Option<Folder>,
    /// The message field of the session, or of the new task.
    field: Option<EntityId>,
    shown: Option<DocumentKey>,
    open: Vec<DocumentKey>,
}

impl Here {
    fn is(&self, other: &Here) -> bool {
        let of = |here: &Here| here.folder.as_ref().map(|folder| (folder.id(), folder.thread().map(str::to_owned)));
        of(self) == of(other) && self.field == other.field && self.shown == other.shown && self.open == other.open
    }
}

/// The workbench of each window. Whoever asks for something of it without a window means that of the window in hand ([`windows::in_hand`]).
/// `observe_global::<Benches>` hears when something else is looked at in one of them.
#[derive(Default)]
struct Benches(HashMap<WindowId, (WeakEntity<Workbench>, Here)>);

impl Global for Benches {}

fn of_window(cx: &App) -> Option<&(WeakEntity<Workbench>, Here)> {
    cx.try_global::<Benches>()?.0.get(&windows::in_hand(cx)?)
}

/// The folder and the session that the person looks at; `None` when the session has no folder.
pub fn here(cx: &App) -> Option<Folder> {
    of_window(cx)?.1.folder.clone()
}

/// The document of that folder that was used last, when it can be seen.
pub fn shown_document(cx: &App) -> Option<DocumentKey> {
    of_window(cx)?.1.shown.clone()
}

/// The documents that are open for that folder, the one that was used last first.
pub fn open_documents(cx: &App) -> &[DocumentKey] {
    of_window(cx).map(|(_, here)| here.open.as_slice()).unwrap_or_default()
}

/// Opens a document in the pane of `folder`, or shows it where it is open already.
pub fn open(folder: &Folder, open: Open, window: &mut Window, cx: &mut App) {
    let folder = folder.clone();
    later(window, cx, move |workbench, window, cx| workbench.open(&folder, open, window, cx));
}

/// Brings a tab of an agent to the front, with the keys in its page.
pub fn open_agents_tab(tab: &str, window: &mut Window, cx: &mut App) {
    if let Some(folder) = here(cx).filter(|_| page::agents::known(tab, cx).is_some()) {
        open(&folder, Open::keep(page::agents::key(tab)), window, cx);
    }
}

/// A file or a folder is called something else now, or lies elsewhere: the documents about it go along.
pub fn renamed(folder: &Folder, from: &FilePath, to: &FilePath, window: &mut Window, cx: &mut App) {
    let (folder, from, to) = (folder.id(), from.clone(), to.clone());
    later(window, cx, move |workbench, window, cx| {
        if let Some(pane) = workbench.panes.get(&folder) {
            pane.update(cx, |pane, cx| pane.renamed(&from, &to, window, cx));
        }
    });
}

/// The files of `folder` that are open with something unsaved, as it is now. Not for a document or a view while the frame tells it something.
pub fn unsaved_files(folder: &Folder, cx: &App) -> Vec<FilePath> {
    let pane = workbench(cx).and_then(|workbench| workbench.read(cx).panes.get(&folder.id()).cloned());
    pane.map(|pane| pane.read(cx).unsaved(cx)).unwrap_or_default()
}

/// Saves these files where they are open. The answer is whether all of them are saved now; one that is not says why in its document.
pub fn save_files(folder: &Folder, paths: &[FilePath], window: &mut Window, cx: &mut App) -> Task<bool> {
    let pane = workbench(cx).and_then(|workbench| workbench.read(cx).panes.get(&folder.id()).cloned());
    pane.map_or(Task::ready(true), |pane| pane.update(cx, |pane, cx| pane.save(paths, window, cx)))
}

/// What goes into the message field of the session that is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForPrompt {
    /// Files and folders, named as the `@` list names them.
    Files(Vec<FilePath>),
    /// Lines that stand by themselves: a quotation, a piece of a diff.
    Lines(String),
}

/// The message field that a person had before them, of which session and folder. Something that is written into it later goes there or nowhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    window: WindowId,
    folder: FolderId,
    session: Option<String>,
    field: Option<EntityId>,
}

impl Here {
    fn place(&self, window: WindowId) -> Option<Place> {
        let folder = self.folder.as_ref()?;
        Some(Place { window, folder: folder.id(), session: folder.thread().map(str::to_owned), field: self.field })
    }
}

/// Where a text would go now.
pub fn place(window: &Window, cx: &App) -> Option<Place> {
    let id = window.window_handle().window_id();
    cx.try_global::<Benches>()?.0.get(&id)?.1.place(id)
}

pub fn to_prompt(words: ForPrompt, window: &mut Window, cx: &mut App) {
    later(window, cx, move |workbench, window, cx| {
        workbench.reveal_conversation(window, cx);
        cx.emit(WorkbenchEvent::Prompt(words));
    });
}

/// What a file is while it is dragged from a list; the conversation takes it as [`ForPrompt::Files`]. Draw it with
/// `on_drag(DraggedFile { .. }, |file, _, _, cx| cx.new(|_| file.clone()))`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraggedFile {
    pub folder: FolderId,
    pub path: FilePath,
}

impl Render for DraggedFile {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx);
        let plate = h_flex().max_w(px(260.)).h(px(28.)).px(px(10.)).rounded(app.radius_md).bg(app.popup_bg).border_1().border_color(app.border_muted);
        plate.text_size(app.font_ui).text_color(app.text).child(div().min_w_0().truncate().child(self.path.name().to_owned()))
    }
}

/// Has the person choose the folder of the new task, as the button over the message field does.
pub fn pick_folder(window: &mut Window, cx: &mut App) {
    later(window, cx, |_, _, cx| cx.emit(WorkbenchEvent::PickFolder));
}

/// Shows a side view and gives it the keys.
pub fn show_side(side: Side, window: &mut Window, cx: &mut App) {
    later(window, cx, move |workbench, window, cx| workbench.show_side(side, window, cx));
}

pub(crate) fn show_terminal(window: &mut Window, cx: &mut App) {
    later(window, cx, |workbench, window, cx| {
        let Some(folder) = workbench.here.clone() else { return workbench.show_side(Side::Files, window, cx) };
        // In a terminal the same keys lead back.
        if let Some(pane) = workbench.pane_here().filter(|pane| pane.read(cx).has_focus(window, cx))
            && matches!(pane.read(cx).shown(cx), Some(DocumentKey::Terminal { .. }))
        {
            workbench.reveal_conversation(window, cx);
            return cx.emit(WorkbenchEvent::Conversation);
        }
        terminal::summon(&folder, window, cx);
    });
}

/// Shows the chat beside the conversation that is looked at, and gives it the keys. A new task that has not begun has none.
pub(crate) fn open_side_chat(window: &mut Window, cx: &mut App) {
    later(window, cx, Workbench::open_side_chat);
}

/// The same by its shortcut, which leads back to the message when it is pressed in there.
pub(crate) fn turn_to_side_chat(window: &mut Window, cx: &mut App) {
    later(window, cx, |workbench, window, cx| {
        let key = workbench.here.as_ref().and_then(side_chat::key_beside);
        if key.is_some() && workbench.pane_here().is_some_and(|pane| pane.read(cx).has_focus(window, cx) && pane.read(cx).shown(cx) == key) {
            workbench.reveal_conversation(window, cx);
            return cx.emit(WorkbenchEvent::Conversation);
        }
        workbench.open_side_chat(window, cx);
    });
}

/// Takes away what lies over the conversation, for something that is about to be written into its field.
pub(crate) fn reveal_conversation(window: &mut Window, cx: &mut App) {
    later(window, cx, Workbench::reveal_conversation);
}

pub(crate) fn toggle_pane(window: &mut Window, cx: &mut App) {
    later(window, cx, Workbench::toggle_pane);
}

pub(crate) fn widen_pane(window: &mut Window, cx: &mut App) {
    later(window, cx, |workbench, window, cx| {
        let Some(pane) = workbench.pane_here().filter(|pane| pane.read(cx).open && workbench.visible) else { return };
        pane.update(cx, |pane, _| pane.wide = !pane.wide);
        workbench.settle(window, cx);
        // The conversation that had them is gone.
        if pane.read(cx).wide {
            pane.update(cx, |pane, cx| pane.focus(window, cx));
        }
    });
}

/// Closes the document that has the keys. A session's tab has no shortcut of its own: what is typed in its field would go with it.
pub(crate) fn close_document(window: &mut Window, cx: &mut App) {
    let Some(pane) = workbench(cx).and_then(|workbench| workbench.read(cx).pane_here()) else { return };
    if let Some(page) = pane.read(cx).focused_page(window, cx) {
        pane::ask_to_close(pane, page, window, cx);
    }
}

pub(crate) fn step_document(by: isize, window: &mut Window, cx: &mut App) {
    later(window, cx, move |workbench, window, cx| {
        let Some(pane) = workbench.pane_here().filter(|pane| !pane.read(cx).is_empty()) else { return };
        let hidden = !pane.read(cx).open || !workbench.visible;
        workbench.come(cx);
        // The first press brings back what was there.
        pane.update(cx, |pane, cx| {
            pane.open = true;
            if hidden { pane.focus(window, cx) } else { pane.step(by, window, cx) }
        });
        workbench.settle(window, cx);
    });
}

/// Closes the window, once its documents can go. With the last one Coy waits in the tray or quits, as the person has said.
pub fn close_window(window: &mut Window, cx: &mut App) {
    if may_close(window, cx) {
        window.remove_window();
    }
}

/// Whether the window can close now. Otherwise it closes, or not, when the person has answered.
fn may_close(window: &mut Window, cx: &mut App) -> bool {
    let is_the_last = windows::is_the_last(window.window_handle().window_id(), cx);
    (!is_the_last || standby::close_the_last(window, cx)) && workbench(cx).is_none_or(|workbench| Workbench::may_close(workbench, window, cx))
}

/// Asks the documents of this window whether they can go, and does `then` once all of them can. They are still there, since the person may think
/// better of it when something else is asked: whoever goes on tells them ([`end`]).
pub fn ask_to_go(window: &mut Window, cx: &mut App, then: impl FnOnce(&mut Window, &mut App) + 'static) {
    let Some(workbench) = workbench(cx) else { return then(window, cx) };
    use gpui_kit::component::WindowExt;
    // It asks already.
    if !window.has_active_dialog(cx) {
        let pages = workbench.read(cx).pages(cx);
        Workbench::ask_all(workbench, pages, Rc::default(), Box::new(then), window, cx);
    }
}

/// The same first step as `ask_to_go`, without putting a question on an unattended computer.
pub fn can_go(window: &mut Window, cx: &mut App) -> bool {
    use gpui_kit::component::WindowExt;
    let Some(bench) = workbench(cx) else { return true };
    let pages = bench.read(cx).pages(cx);
    !window.has_active_dialog(cx) && pages.iter().all(|page| pane::can_go(page, window, cx))
}

/// Tells the documents of this window that they go. What they tell the core then takes a moment to get there ([`LEAVE`]).
pub fn end(window: &mut Window, cx: &mut App) {
    cx.default_global::<Going>().0.insert(window.window_handle().window_id());
    let pages = workbench(cx).map(|workbench| workbench.read(cx).pages(cx)).unwrap_or_default();
    pages.iter().for_each(|page| pane::ended(page, window, cx));
}

/// The windows that are on their way out, with their documents.
#[derive(Default)]
struct Going(HashSet<WindowId>);

impl Global for Going {}

/// Whether the window goes. Nobody has closed one of its documents then.
fn goes(window: &Window, cx: &App) -> bool {
    cx.try_global::<Going>().is_some_and(|going| going.0.contains(&window.window_handle().window_id()))
}

fn workbench(cx: &App) -> Option<Entity<Workbench>> {
    of_window(cx)?.0.upgrade()
}

fn later(window: &mut Window, cx: &mut App, act: impl FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>) + 'static) {
    window.defer(cx, move |window, cx| {
        if let Some(workbench) = workbench(cx) {
            workbench.update(cx, |workbench, cx| act(workbench, window, cx));
        }
    });
}

/// What the workbench asks of the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkbenchEvent {
    Prompt(ForPrompt),
    /// The message field gets the keys.
    Conversation,
    PickFolder,
    /// Something is shown beside the conversation, so the settings give way to it.
    Come,
}

pub struct Workbench {
    window: WindowId,
    core: Option<Core>,
    here: Option<Folder>,
    /// The message field that is shown.
    field: Option<EntityId>,
    /// The most recently visited folder comes last.
    panes: indexmap::IndexMap<FolderId, Entity<Pane>>,
    waiting: came_back::Waiting,
    views: HashMap<(FolderId, Side), AnySideView>,
    /// What the side panel shows, and what it shows over the conversation in a narrow window, where it is closed at first.
    side: Option<Side>,
    side_over: Option<Side>,
    /// The window is so narrow that the side panel lies over the conversation.
    narrow: bool,
    /// The conversation is on the screen, and not the settings.
    visible: bool,
    /// The conversation was drawn, in part at least, and did not give way to the pane.
    conversation: bool,
    /// The person has gone to a session, so its conversation comes out from behind the pane.
    comes_back: bool,
    /// The side view that was told that it is shown.
    told: Option<(FolderId, Side)>,
    /// What Git says of the folder, for the number on the rail.
    repository: Option<Entity<watch::Repository>>,
    /// Sizes while an edge is drawn; they are written down when it is let go.
    side_width: f32,
    pane_share: f32,
    /// That of the window when it was last drawn.
    width: f32,
    /// Around the view in the side panel.
    side_keys: FocusHandle,
    /// Where the keys were last.
    keys_in: KeysIn,
    _changes: Option<Subscription>,
    _hears: Vec<Subscription>,
}

impl EventEmitter<WorkbenchEvent> for Workbench {}

/// A part of the window that can have the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeysIn {
    Side,
    Pane,
    Elsewhere,
}

/// Who gets the keys when what had them is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heir {
    Side,
    Pane,
    Message,
}

/// `side` and `pane` say whether a view and a document are on the screen to take them, `conversation` whether the message field is.
fn heir(was: KeysIn, side: bool, pane: bool, conversation: bool) -> Heir {
    match was {
        // Another part of the same view stands there still.
        KeysIn::Side if side => Heir::Side,
        KeysIn::Side | KeysIn::Pane if pane => Heir::Pane,
        _ if conversation || !pane => Heir::Message,
        _ => Heir::Pane,
    }
}

type Then = Box<dyn FnOnce(&mut Window, &mut App)>;

/// How long the window stays after its documents have ended.
pub const LEAVE: Duration = Duration::from_millis(80);

/// An edge that is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    Side,
    Pane,
}

impl Workbench {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Workbench {
        let (id, bench) = (window.window_handle().window_id(), cx.weak_entity());
        cx.default_global::<Benches>().0.insert(id, (bench, Here::default()));
        cx.on_release(move |_, cx| {
            cx.default_global::<Benches>().0.remove(&id);
            cx.default_global::<Going>().0.remove(&id);
        })
        .detach();
        keys::bind(cx);
        window.on_window_should_close(cx, may_close);
        let prefs = BenchPrefs::get(cx).clone();
        let side_keys = cx.focus_handle();
        let agents = page::agents::Agents::shared(cx);
        let hears = vec![
            cx.on_focus_lost(window, Self::keys_lost),
            cx.on_focus_in(&side_keys, window, Self::keys_moved),
            cx.on_focus_out(&side_keys, window, |this, _, window, cx| this.keys_moved(window, cx)),
            // Whoever gives the panel the keys means the view in it.
            cx.on_focus(&side_keys, window, |this, window, cx| this.focus_side(window, cx)),
            cx.observe_in(&agents, window, |this, _, window, cx| this.follow_agents(window, cx)),
        ];
        Workbench {
            window: id,
            core: None,
            here: None,
            field: None,
            panes: indexmap::IndexMap::new(),
            waiting: Default::default(),
            views: HashMap::new(),
            side: Some(Side::Sessions),
            side_over: None,
            narrow: false,
            visible: true,
            conversation: true,
            comes_back: false,
            told: None,
            repository: None,
            side_width: prefs.side_width.unwrap_or(layout::SIDE),
            pane_share: prefs.pane_share.unwrap_or(layout::HALF),
            width: f32::from(window.viewport_size().width),
            side_keys,
            keys_in: KeysIn::Elsewhere,
            _changes: None,
            _hears: hears,
        }
    }

    /// The pane of a folder, made when it is first needed.
    fn pane_of(&mut self, folder: &Folder, window: &mut Window, cx: &mut Context<Self>) -> Entity<Pane> {
        if let Some(pane) = self.panes.get(&folder.id()) {
            return pane.clone();
        }
        let core = self.core.clone();
        let pane = cx.new(|cx| Pane::new(folder.clone(), core, window, cx));
        if let Some(last) = self.waiting.take(folder) {
            pane.update(cx, |pane, cx| pane.bring_back(last, window, cx));
        }
        let keys = pane.read(cx).keys.clone();
        self._hears.push(cx.on_focus_in(&keys, window, Self::keys_moved));
        self._hears.push(cx.on_focus_out(&keys, window, |this, _, window, cx| this.keys_moved(window, cx)));
        self.panes.insert(folder.id(), pane.clone());
        pane
    }

    /// The keys came to the side panel or a pane, or went from there. A question gives them back, so it does not count.
    fn keys_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::WindowExt;
        if !window.has_active_dialog(cx) {
            self.keys_in = match self.pane_here() {
                _ if self.side_keys.contains_focused(window, cx) => KeysIn::Side,
                Some(pane) if pane.read(cx).has_focus(window, cx) => KeysIn::Pane,
                _ => KeysIn::Elsewhere,
            };
        }
    }

    /// What had the keys is not on the screen any more: a button that has done its work, a row, a view. No shortcut would work until
    /// something is clicked, so they go to what is next to it. Whoever knows better gives them to somebody first.
    fn keys_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.keys_in;
        cx.defer_in(window, move |this, window, cx| {
            use gpui_kit::component::WindowExt;
            let taken = window.focused(cx).is_some_and(|keys| keys.is_rendered(window));
            // The settings, a question and the first steps have keys of their own.
            if taken || !this.visible || window.has_active_dialog(cx) {
                return;
            }
            let side = this.side_view_here().is_some() && this.side_keys.is_rendered(window);
            let pane = this.pane_here().filter(|pane| pane.read(cx).keys.is_rendered(window));
            match heir(was, side, pane.is_some(), this.conversation) {
                Heir::Side => this.focus_side(window, cx),
                Heir::Pane => pane.into_iter().for_each(|pane| pane.update(cx, |pane, cx| pane.focus(window, cx))),
                Heir::Message => cx.emit(WorkbenchEvent::Conversation),
            }
        });
    }

    /// The view that the side panel shows, unless that is the sessions.
    fn side_view_here(&self) -> Option<&AnySideView> {
        self.told.as_ref().and_then(|told| self.views.get(told))
    }

    fn focus_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.side_view_here().cloned() {
            view.focus_handle(cx).focus(window, cx);
        }
    }

    pub fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        watch::set_core(self.core.clone(), cx);
        page::set_core(self.core.as_ref(), cx);
        pulls::known::set_core(self.core.clone(), cx);
        for pane in self.panes.values().cloned().collect::<Vec<_>>() {
            pane.update(cx, |pane, cx| pane.set_core(self.core.clone(), window, cx));
        }
        for view in self.views.values().cloned().collect::<Vec<_>>() {
            view.set_core(self.core.clone(), window, cx);
        }
    }

    /// The folder of the session that is shown now, with that session and its message field.
    pub fn set_folder(&mut self, folder: Option<Folder>, field: Option<EntityId>, visible: bool, window: &mut Window, cx: &mut Context<Self>) {
        let of = |folder: &Option<Folder>| folder.as_ref().map(|folder| (folder.id(), folder.thread().map(str::to_owned)));
        let (before, now) = (of(&self.here), of(&folder));
        let moved = before.as_ref().map(|(id, _)| id) != now.as_ref().map(|(id, _)| id);
        let visibility_changed = std::mem::replace(&mut self.visible, visible) != visible;
        if visible
            && (moved || visibility_changed)
            && let Some(folder) = &folder
        {
            let id = folder.id();
            if let Some(index) = self.panes.get_index_of(&id) {
                self.panes.move_index(index, self.panes.len() - 1);
            } else if self.waiting.has(&id) {
                self.pane_of(folder, window, cx);
                self.comes_back = true;
            }
        }
        self.here = folder;
        let other_field = std::mem::replace(&mut self.field, field) != field;
        if moved {
            self.repository = self.here.as_ref().map(|folder| watch::repository(folder, cx));
            self._changes = self.repository.as_ref().map(|repository| cx.observe(repository, |_, _, cx| cx.notify()));
        }
        if std::mem::take(&mut self.comes_back) {
            self.reveal_conversation(window, cx);
        } else if before != now || other_field || visibility_changed {
            self.settle(window, cx);
        }
        if before != now {
            self.follow_agents(window, cx);
        }
    }

    /// The person works in this window. What could not be watched is looked at when they come back to it.
    pub fn set_window_front(&mut self, front: bool, cx: &mut Context<Self>) {
        if front {
            watch::look_again(cx);
        }
    }

    fn pane_here(&self) -> Option<Entity<Pane>> {
        self.panes.get(&self.here.as_ref()?.id()).cloned()
    }

    /// The side view that is open.
    pub fn side(&self) -> Option<Side> {
        if self.narrow { self.side_over } else { self.side }
    }

    fn set_side(&mut self, side: Option<Side>) {
        *(if self.narrow { &mut self.side_over } else { &mut self.side }) = side;
    }

    /// A click on the rail: the view of the icon, which gets the keys as by its shortcut, or none when it is there already.
    pub fn press(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        if !(self.visible && self.side() == Some(side)) {
            return self.show_side(side, window, cx);
        }
        // If the view had them, they go on from there when it is gone (`keys_lost`).
        self.set_side(None);
        self.settle(window, cx);
    }

    /// The settings give way to what is asked for.
    fn come(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.visible, true) {
            cx.emit(WorkbenchEvent::Come);
        }
    }

    fn show_side(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        self.come(cx);
        self.set_side(Some(side));
        self.settle(window, cx);
        self.focus_side(window, cx);
    }

    /// Whether the rail has a view. The pull requests are those of a repository; while they are shown their icon stays, to take them away.
    pub fn has(&self, side: Side, cx: &App) -> bool {
        side != Side::Pulls || self.side() == Some(side) || self.repository.as_ref().is_some_and(|repository| repository.read(cx).status().is_some())
    }

    /// The number on the icon of a view.
    pub fn count(&self, side: Side, cx: &App) -> Option<usize> {
        let status = self.repository.as_ref().filter(|_| side == Side::Changes)?.read(cx).status()?;
        Some(status.files.len() + status.untracked_omitted as usize).filter(|count| *count > 0)
    }

    fn open(&mut self, folder: &Folder, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.pane_of(folder, window, cx);
        // An answer that came late: the person is with another folder by now, and finds it when they come back.
        if self.here.as_ref().map(Folder::id) != Some(folder.id()) {
            return pane.update(cx, |pane, cx| pane.open(open.focus(false), window, cx));
        }
        self.come(cx);
        // What it lies over would hide the document.
        self.side_over = None;
        pane.update(cx, |pane, cx| pane.open(open, window, cx));
        self.settle(window, cx);
        // What had the keys lies behind it now, unless that is the view at the side, whose arrows go on to the next.
        let in_side = self.side().is_some() && self.side_keys.contains_focused(window, cx);
        if !in_side && !self.lay_out(self.width, cx).conversation && !pane.read(cx).has_focus(window, cx) {
            pane.update(cx, |pane, cx| pane.focus(window, cx));
        }
    }

    fn open_side_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(folder) = self.here.clone()
            && let Some(key) = side_chat::key_beside(&folder)
        {
            self.open(&folder, Open::keep(key), window, cx);
        }
    }

    /// Hides the pane and shows it again as it was. One without a document offers what can be opened.
    fn toggle_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.here.clone() else { return };
        let pane = self.pane_of(&folder, window, cx);
        let had_focus = pane.read(cx).has_focus(window, cx);
        // From the settings the person comes back to it, open or not.
        let visible = self.visible;
        self.come(cx);
        let open = pane.update(cx, |pane, _| {
            pane.open = !pane.open || !visible;
            pane.open
        });
        self.settle(window, cx);
        if open {
            pane.update(cx, |pane, cx| pane.focus(window, cx));
        } else if had_focus {
            cx.emit(WorkbenchEvent::Conversation);
        }
    }

    /// Whether the pane of this folder is open.
    fn pane_open(&self, cx: &App) -> bool {
        self.pane_here().is_some_and(|pane| pane.read(cx).open)
    }

    /// Makes what is shown now and tells everything whether it can be seen.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Whoever is told something asks where it is.
        self.tell_here(cx);
        let here = self.here.as_ref().map(Folder::id);
        for (id, pane) in self.panes.clone() {
            let on_screen = self.visible && here.as_ref() == Some(&id) && pane.read(cx).open;
            pane.update(cx, |pane, cx| pane.set_on_screen(on_screen, window, cx));
        }
        let now = self.here.clone().zip(self.side()).filter(|(_, side)| self.visible && *side != Side::Sessions);
        let told = now.as_ref().map(|(folder, side)| (folder.id(), *side));
        if self.told != told {
            if let Some(view) = self.told.take().and_then(|before| self.views.get(&before).cloned()) {
                view.shown(false, window, cx);
            }
            if let Some((folder, side)) = now {
                let key = (folder.id(), side);
                if !self.views.contains_key(&key)
                    && let Some(view) = makers::side(side, &folder, self.core.clone(), window, cx)
                {
                    self.views.insert(key.clone(), view);
                }
                if let Some(view) = self.views.get(&key).cloned() {
                    view.shown(true, window, cx);
                }
            }
            self.told = told;
        }
        self.tell_here(cx);
        cx.notify();
    }

    fn tell_here(&mut self, cx: &mut Context<Self>) {
        let pane = self.pane_here();
        let shown = pane.as_ref().and_then(|pane| pane.read(cx).shown(cx));
        let open = pane.map(|pane| pane.read(cx).keys(cx)).unwrap_or_default();
        let here = Here { folder: self.here.clone(), field: self.field, shown, open };
        // Whoever observes them hears of a change, and of nothing else.
        if cx.global::<Benches>().0.get(&self.window).is_some_and(|(_, before)| !before.is(&here))
            && let Some((_, before)) = cx.global_mut::<Benches>().0.get_mut(&self.window)
        {
            *before = here;
        }
    }

    /// A pane says that another of its documents is shown, or that none is left.
    fn pane_changed(cx: &mut App) {
        Self::later(cx, |workbench, cx| {
            workbench.tell_here(cx);
            cx.notify();
        });
    }

    fn to_conversation(cx: &mut App) {
        Self::later(cx, |_, cx| cx.emit(WorkbenchEvent::Conversation));
    }

    /// Once the caller is done, and with the workbench of the window that is in hand now.
    fn later(cx: &mut App, act: impl FnOnce(&mut Workbench, &mut Context<Workbench>) + 'static) {
        if let Some(workbench) = workbench(cx) {
            cx.defer(move |cx| workbench.update(cx, act));
        }
    }

    /// Whether the window can close now. Otherwise the documents are asked one after another, and it closes when all of them can go.
    fn may_close(workbench: Entity<Workbench>, window: &mut Window, cx: &mut App) -> bool {
        if workbench.read(cx).pages(cx).is_empty() {
            return true;
        }
        window.defer(cx, |window, cx| {
            ask_to_go(window, cx, |window, cx| {
                end(window, cx);
                // The program may end with it, and what they have told the core is to get there.
                let leaving = window.spawn(cx, async move |cx| {
                    cx.background_executor().timer(LEAVE).await;
                    let _ = cx.update(|window, _| window.remove_window());
                });
                leaving.detach();
            });
        });
        false
    }

    /// The pages of every folder.
    fn pages(&self, cx: &App) -> Vec<Entity<pane::Page>> {
        self.panes.values().flat_map(|pane| pane.read(cx).pages()).collect()
    }

    /// Asks these pages one after another, and does `then` when all pages can go. `given_up` are those whose text the person does not want.
    fn ask_all(
        workbench: Entity<Workbench>,
        pages: Vec<Entity<pane::Page>>,
        given_up: Rc<RefCell<HashSet<EntityId>>>,
        then: Then,
        window: &mut Window,
        cx: &mut App,
    ) {
        let goes = {
            let given_up = given_up.clone();
            Rc::new(move |page: &Entity<pane::Page>, _: &mut Window, cx: &mut App| {
                if pane::holds_changes(page, cx) {
                    given_up.borrow_mut().insert(page.entity_id());
                }
            })
        };
        // Only when every one of them can go: after the first answers the person may still think better of it.
        let close = Box::new(move |window: &mut Window, cx: &mut App| {
            let all = workbench.read(cx).pages(cx);
            // While one was saved the person could go on writing in another.
            let written = |page: &&Entity<pane::Page>| pane::holds_changes(page, cx) && !given_up.borrow().contains(&page.entity_id());
            let again: Vec<_> = all.iter().filter(written).cloned().collect();
            if !again.is_empty() {
                return Workbench::ask_all(workbench, again, given_up, then, window, cx);
            }
            then(window, cx);
        });
        pane::in_turn(pages.into(), goes, close, window, cx);
    }

    /// The side panel, the conversation and the work pane, where they stand. `sessions` draws the sessions for the side panel.
    pub fn frame(&mut self, sessions: AnyElement, conversation: AnyElement, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let app = AppTheme::global(cx).clone();
        let paddings = window_paddings(window);
        let width = f32::from(window.viewport_size().width - paddings.left - paddings.right);
        if self.narrow != layout::is_narrow(width) {
            // It comes over the conversation only when it is asked for.
            (self.narrow, self.side_over) = (layout::is_narrow(width), None);
            cx.defer_in(window, Workbench::settle);
        }
        let layout = self.lay_out(width, cx);
        (self.width, self.conversation) = (width, layout.conversation);
        let side = match self.side() {
            None => None,
            Some(Side::Sessions) => Some(sessions),
            Some(side) => Some(self.side_view(side, &app, cx)),
        };
        let keys = self.side_view_here().map(|_| self.side_keys.clone());
        let panel = |width: f32| {
            div()
                .when_some(keys, |panel, keys| panel.track_focus(&keys))
                .w(px(width))
                .h_full()
                .flex_none()
                .px(px(8.))
                .pb(px(8.))
                .border_r_1()
                .border_color(app.border_structure)
                .bg(app.side_panel)
                .key_context(keys::SIDE_VIEW)
        };
        let pane = self.pane_here().filter(|_| layout.pane != Stands::Not);
        let alone = !layout.conversation;
        if let Some(pane) = pane.clone().filter(|pane| pane.read(cx).alone != alone) {
            // It is drawn from what it was, so it hears of this once this is drawn.
            cx.defer(move |cx| pane.update(cx, |pane, cx| pane.set_alone(alone, cx)));
        }
        let pane = pane.map(|pane| AnyView::from(pane).cached(StyleRefinement::default().size_full()));
        let (beside, over) = match (layout.side, side) {
            (Stands::Beside(width), Some(side)) => (Some((width, panel(width).child(side))), None),
            (Stands::Over(width), Some(side)) => (None, Some(panel(width).absolute().left_0().top_0().bottom_0().shadow_lg().occlude().child(side))),
            _ => (None, None),
        };
        let side_edge = beside.as_ref().map(|(width, _)| self.edge(Edge::Side, &app, cx).left(px(width - 4.)));
        let pane_edge = if let Stands::Beside(width) = layout.pane { Some(self.edge(Edge::Pane, &app, cx).right(px(width - 4.))) } else { None };
        h_flex()
            .id("workbench")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_start()
            .on_drag_move(cx.listener(move |this, event: &DragMoveEvent<Edge>, _, cx| {
                let at = f32::from(event.event.position.x - event.bounds.left()) + layout::RAIL;
                let side = if let Stands::Beside(side) = layout.side { side } else { 0. };
                match *event.drag(cx) {
                    Edge::Side => this.side_width = layout::side_at(at),
                    Edge::Pane => this.pane_share = layout::share_at(at, width, side),
                }
                cx.notify();
            }))
            .on_drop(cx.listener(|this, _: &Edge, _, cx| this.write_sizes(cx)))
            .children(beside.map(|(_, panel)| panel))
            .when(layout.conversation, |frame| frame.child(div().flex_1().min_w_0().h_full().child(conversation)))
            .children(pane.map(|pane| {
                let frame = div().h_full().overflow_hidden();
                match layout.pane {
                    Stands::Beside(width) => frame.w(px(width)).flex_none().border_l_1().border_color(app.border_structure).child(pane),
                    _ => frame.flex_1().min_w_0().child(pane),
                }
            }))
            .children(side_edge)
            .children(pane_edge)
            .children(over)
            .into_any_element()
    }

    fn lay_out(&self, width: f32, cx: &App) -> Layout {
        let pane = self.pane_here().filter(|pane| pane.read(cx).open);
        let wide = pane.as_ref().is_some_and(|pane| pane.read(cx).wide);
        Layout::of(Wanted { window: width, side: self.side().map(|_| self.side_width), pane: pane.map(|_| self.pane_share), wide })
    }

    /// Whether the conversation can be seen.
    pub fn shows_conversation(&self) -> bool {
        self.conversation
    }

    /// The person goes to a session: its conversation is to be seen once it is known which that is.
    pub fn come_back(&mut self) {
        self.comes_back = true;
    }

    /// Takes away what lies over the conversation.
    fn reveal_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.side_over = None;
        if let Some(pane) = self.pane_here().filter(|pane| pane.read(cx).open) {
            pane.update(cx, |pane, _| pane.wide = false);
            if self.lay_out(self.width, cx).pane != Stands::Not && !self.lay_out(self.width, cx).conversation {
                pane.update(cx, |pane, _| pane.open = false);
            }
        }
        self.settle(window, cx);
    }

    fn write_sizes(&mut self, cx: &mut Context<Self>) {
        let (side, share) = (self.side_width, self.pane_share);
        BenchPrefs::update(cx, |prefs| {
            prefs.side_width = (side != layout::SIDE).then_some(side);
            prefs.pane_share = (share != layout::HALF).then_some(share);
        });
    }

    /// What is taken hold of to draw an edge. Two clicks give the width back that it has by itself.
    fn edge(&self, edge: Edge, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let line = app.accent_ink;
        let name = if edge == Edge::Side { "side-edge" } else { "pane-edge" };
        div()
            .id(name)
            .group(name)
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(8.))
            .cursor_col_resize()
            .child(div().absolute().top_0().bottom_0().left(px(3.)).w(px(2.)).group_hover(name, move |style| style.bg(line)))
            .on_drag(edge, |_, _, _, cx| cx.new(|_| Empty))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    match edge {
                        Edge::Side => this.side_width = layout::SIDE,
                        Edge::Pane => this.pane_share = layout::HALF,
                    }
                    this.write_sizes(cx);
                    cx.notify();
                }
            }))
    }

    fn side_view(&self, side: Side, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        if let Some(view) = self.here.as_ref().and_then(|folder| self.views.get(&(folder.id(), side))) {
            return view.view().cached(StyleRefinement::default().size_full()).into_any_element();
        }
        let title = match side {
            Side::Files => t(cx, "Files"),
            Side::Search => t(cx, "Search"),
            Side::Pulls => t(cx, "Pull requests"),
            _ => t(cx, "Changes"),
        };
        let pick = crate::widgets::button("pick-folder", t(cx, "Choose a folder…"), crate::widgets::Look::Plain, true, app);
        let pick = pick.on_click(|_, window, cx| pick_folder(window, cx)).into_any_element();
        div()
            .size_full()
            .child(side::band(title, [], app))
            .child(side::says(t(cx, "Choose a folder to use this. This task works in none."), Some(pick), app))
            .into_any_element()
    }
}

/// The button that hides and shows the work pane, for the right end of a tab strip; `None` without a folder.
pub fn pane_toggle(app: &AppTheme, cx: &App) -> Option<AnyElement> {
    let workbench = workbench(cx)?;
    workbench.read(cx).here.as_ref()?;
    Some(pane_button(workbench.read(cx).pane_open(cx), app, cx).into_any_element())
}

/// The button that opens the chat beside the conversation, for the same place; `None` for a new task, and without a folder.
pub fn side_chat_button(app: &AppTheme, cx: &App) -> Option<AnyElement> {
    here(cx).as_ref().and_then(side_chat::key_beside)?;
    let label = with_keys(t(cx, "Side chat"), side_chat::OPEN);
    Some(side::band_button("open-side-chat", side_chat::icon(), label, app).on_click(|_, window, cx| open_side_chat(window, cx)).into_any_element())
}

fn pane_button(open: bool, app: &AppTheme, cx: &App) -> Stateful<Div> {
    use gpui_kit::component::IconName;
    let (icon, label) = if open { (IconName::PanelRight, "Hide the work pane") } else { (IconName::PanelRightOpen, "Show the work pane") };
    let label = with_keys(t(cx, label), "Hide or show the work pane");
    side::band_button("toggle-pane", icon, label, app).on_click(|_, window, cx| toggle_pane(window, cx))
}

/// A label with the keys of a shortcut behind it, for a tooltip.
pub fn with_keys(label: SharedString, shortcut: &str) -> SharedString {
    keys::shown(shortcut).map_or(label.clone(), |keys| format!("{label}  {keys}").into())
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn the_keys_go_on_from_where_they_were() {
        assert_eq!(heir(KeysIn::Side, true, true, true), Heir::Side, "a row went, and its view is still there");
        assert_eq!(heir(KeysIn::Side, false, true, true), Heir::Pane, "the panel was closed over a file that is looked at");
        assert_eq!(heir(KeysIn::Side, false, false, true), Heir::Message);
        assert_eq!((heir(KeysIn::Pane, true, true, true), heir(KeysIn::Pane, true, false, true)), (Heir::Pane, Heir::Message));
        // An answer was given in the conversation, or a session was closed.
        assert_eq!(heir(KeysIn::Elsewhere, true, true, true), Heir::Message);
        assert_eq!(heir(KeysIn::Elsewhere, false, true, false), Heir::Pane, "it lies over the conversation");
    }

    /// While a log is read, the person goes to another session: what is made of it is not for that one.
    #[test]
    fn a_text_that_comes_later_is_for_the_field_it_was_asked_for_in() {
        let at = |window: u64, folder: &str, session: Option<&str>, field: u64| {
            Here { folder: Some(Folder::new(folder.to_owned(), session)), field: Some(EntityId::from(field)), ..Here::default() }.place(WindowId::from(window))
        };
        let asked = at(1, "/w/demo", Some("a"), 1);
        assert_eq!(asked, at(1, "/w/demo/", Some("a"), 1));
        assert_ne!(asked, at(1, "/w/demo", Some("b"), 1), "another session of the folder");
        assert_ne!(asked, at(1, "/w/other", Some("a"), 1));
        assert_ne!(asked, at(2, "/w/demo", Some("a"), 1), "another window");
        assert_ne!(at(1, "/w/demo", None, 1), at(1, "/w/demo", None, 2), "two new tasks of a folder");
        assert_eq!(Here::default().place(WindowId::from(1)), None);
    }
}
