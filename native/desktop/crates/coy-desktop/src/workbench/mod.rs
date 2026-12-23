//! The workbench: what a session works on, beside its conversation. The side panel shows the sessions, the files of the folder, a search
//! in them or what changed; the work pane has documents in tabs: a file, a diff, a terminal. Both belong to the folder and not to the
//! session, so two sessions of one folder share them, and another folder's come back as they were left.
//!
//! [`Workbench`] is the frame. The shell makes it, tells it which core and which folder there is, and has it drawn around the sessions and
//! the conversation ([`Workbench::frame`]). Everybody else uses the functions of this module, which need no reference to anything:
//! [`open`] shows a document, [`here`] says which folder and session is looked at, [`to_prompt`] writes into the message field. They can be
//! called from anywhere, also from within a document or a view: what changes something happens once the caller is done.
//!
//! The parts are in folders of their own (`makers.rs`), and share the access to the core (`fs.rs`, `watch.rs`), the shortcuts
//! (`keys.rs`) and the pieces of a side view (`side.rs`).

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::component::{h_flex, window_paddings};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::connection::Core;
use crate::strings::t;
use crate::theme::AppTheme;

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
mod makers;
mod pane;
mod prefs;
pub mod search_view;
pub mod side;
pub mod terminal;
pub mod watch;

pub use document::{AnyDocument, Closing, DiffOf, Document, DocumentEvent, DocumentKey, Mark, Open, Spot};
pub use folder::{FilePath, Folder, FolderId};
use layout::{Layout, Stands, Wanted};
use pane::Pane;
pub use prefs::BenchPrefs;
pub use side::{AnySideView, Side, SideView};

/// What is looked at. It is a global of its own, so that a document can ask while the frame is busy with it; `observe_global::<Here>`
/// hears of each change.
#[derive(Clone, Default)]
pub struct Here {
    folder: Option<Folder>,
    shown: Option<DocumentKey>,
    open: Vec<DocumentKey>,
}

impl Here {
    fn is(&self, other: &Here) -> bool {
        let of = |here: &Here| here.folder.as_ref().map(|folder| (folder.id(), folder.thread().map(str::to_owned)));
        of(self) == of(other) && self.shown == other.shown && self.open == other.open
    }
}

struct Bench(WeakEntity<Workbench>);

impl Global for Here {}
impl Global for Bench {}

/// The folder and the session that the person looks at; `None` when the session has no folder.
pub fn here(cx: &App) -> Option<Folder> {
    cx.try_global::<Here>()?.folder.clone()
}

/// The document of that folder that was used last, when it can be seen.
pub fn shown_document(cx: &App) -> Option<DocumentKey> {
    cx.try_global::<Here>()?.shown.clone()
}

/// The documents that are open for that folder, the one that was used last first.
pub fn open_documents(cx: &App) -> &[DocumentKey] {
    cx.try_global::<Here>().map(|here| here.open.as_slice()).unwrap_or_default()
}

/// Opens a document in the pane of `folder`, or shows it where it is open already.
pub fn open(folder: &Folder, open: Open, window: &mut Window, cx: &mut App) {
    let folder = folder.clone();
    later(window, cx, move |workbench, window, cx| workbench.open(&folder, open, window, cx));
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

/// What goes into the message field of the session that is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForPrompt {
    /// Files and folders, named as the `@` list names them.
    Files(Vec<FilePath>),
    /// Lines that stand by themselves: a quotation, a piece of a diff.
    Lines(String),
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

/// Closes the window, once its documents can go.
pub fn close_window(window: &mut Window, cx: &mut App) {
    if workbench(cx).is_none_or(|workbench| Workbench::may_close(workbench, window, cx)) {
        window.remove_window();
    }
}

fn workbench(cx: &App) -> Option<Entity<Workbench>> {
    cx.try_global::<Bench>()?.0.upgrade()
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
    core: Option<Core>,
    here: Option<Folder>,
    panes: HashMap<FolderId, Entity<Pane>>,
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
    _changes: Option<Subscription>,
}

impl EventEmitter<WorkbenchEvent> for Workbench {}

/// How long the window stays after its documents have ended.
const LEAVE: Duration = Duration::from_millis(80);

/// An edge that is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    Side,
    Pane,
}

impl Workbench {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Workbench {
        cx.set_global(Bench(cx.weak_entity()));
        cx.set_global(Here::default());
        keys::bind(cx);
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| this.upgrade().is_none_or(|workbench| Workbench::may_close(workbench, window, cx)));
        let prefs = BenchPrefs::get(cx);
        Workbench {
            core: None,
            here: None,
            panes: HashMap::new(),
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
            _changes: None,
        }
    }

    pub fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        watch::set_core(self.core.clone(), cx);
        for pane in self.panes.values().cloned().collect::<Vec<_>>() {
            pane.update(cx, |pane, cx| pane.set_core(self.core.clone(), window, cx));
        }
        for view in self.views.values().cloned().collect::<Vec<_>>() {
            view.set_core(self.core.clone(), window, cx);
        }
    }

    /// The folder of the session that is shown now, with that session.
    pub fn set_folder(&mut self, folder: Option<Folder>, window: &mut Window, cx: &mut Context<Self>) {
        let of = |folder: &Option<Folder>| folder.as_ref().map(|folder| (folder.id(), folder.thread().map(str::to_owned)));
        let (before, now) = (of(&self.here), of(&folder));
        let moved = before.as_ref().map(|(id, _)| id) != now.as_ref().map(|(id, _)| id);
        self.here = folder;
        if moved {
            self.repository = self.here.as_ref().map(|folder| watch::repository(folder, cx));
            self._changes = self.repository.as_ref().map(|repository| cx.observe(repository, |_, _, cx| cx.notify()));
        }
        if std::mem::take(&mut self.comes_back) {
            self.reveal_conversation(window, cx);
        } else if before != now {
            self.settle(window, cx);
        }
    }

    /// The person works in this window. What could not be watched is looked at when they come back to it.
    pub fn set_window_front(&mut self, front: bool, cx: &mut Context<Self>) {
        if front {
            watch::look_again(cx);
        }
    }

    /// Whether the conversation is on the screen, and the workbench with it.
    pub fn set_visible(&mut self, visible: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            self.settle(window, cx);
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

    /// A click on the rail: the view of the icon, or none when it is there already.
    pub fn press(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let hides = self.visible && self.side() == Some(side);
        if hides && self.side_has_focus(window, cx) {
            cx.emit(WorkbenchEvent::Conversation);
        }
        self.set_side((!hides).then_some(side));
        self.come(cx);
        self.settle(window, cx);
    }

    /// The settings give way to what is asked for.
    fn come(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.visible, true) {
            cx.emit(WorkbenchEvent::Come);
        }
    }

    fn side_has_focus(&self, window: &Window, cx: &App) -> bool {
        let view = self.told.as_ref().and_then(|told| self.views.get(told));
        view.is_some_and(|view| view.focus_handle(cx).contains_focused(window, cx))
    }

    fn show_side(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        self.come(cx);
        self.set_side(Some(side));
        self.settle(window, cx);
        if let Some(view) = self.told.as_ref().and_then(|told| self.views.get(told)) {
            view.focus_handle(cx).focus(window, cx);
        }
    }

    /// The number on the icon of a view.
    pub fn count(&self, side: Side, cx: &App) -> Option<usize> {
        let status = self.repository.as_ref().filter(|_| side == Side::Changes)?.read(cx).status()?;
        Some(status.files.len() + status.untracked_omitted as usize).filter(|count| *count > 0)
    }

    fn open(&mut self, folder: &Folder, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let pane = self.panes.entry(folder.id()).or_insert_with(|| cx.new(|cx| Pane::new(folder.clone(), core, window, cx))).clone();
        self.come(cx);
        // What it lies over would hide the document.
        self.side_over = None;
        pane.update(cx, |pane, cx| pane.open(open, window, cx));
        self.settle(window, cx);
        // What had the keys lies behind it now.
        if self.pane_here().as_ref() == Some(&pane) && !self.lay_out(self.width, cx).conversation && !pane.read(cx).has_focus(window, cx) {
            pane.update(cx, |pane, cx| pane.focus(window, cx));
        }
    }

    /// Hides the pane and shows it again as it was. One without a document offers what can be opened.
    fn toggle_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.here.clone() else { return };
        let core = self.core.clone();
        let pane = self.panes.entry(folder.id()).or_insert_with(|| cx.new(|cx| Pane::new(folder, core, window, cx))).clone();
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
        let here = Here { folder: self.here.clone(), shown, open };
        if !cx.global::<Here>().is(&here) {
            cx.set_global(here);
        }
    }

    /// A pane says that another of its documents is shown, or that none is left.
    fn pane_changed(cx: &mut App) {
        cx.defer(|cx| {
            if let Some(workbench) = workbench(cx) {
                workbench.update(cx, |workbench, cx| {
                    workbench.tell_here(cx);
                    cx.notify();
                });
            }
        });
    }

    fn to_conversation(cx: &mut App) {
        cx.defer(|cx| {
            if let Some(workbench) = workbench(cx) {
                workbench.update(cx, |_, cx| cx.emit(WorkbenchEvent::Conversation));
            }
        });
    }

    /// Whether the window can close now. Otherwise the documents are asked one after another, and it closes when all of them can go.
    fn may_close(workbench: Entity<Workbench>, window: &mut Window, cx: &mut App) -> bool {
        let panes: Vec<_> = workbench.read(cx).panes.values().cloned().collect();
        let pages: Vec<_> = panes.iter().flat_map(|pane| pane.read(cx).pages()).collect();
        if pages.is_empty() {
            return true;
        }
        use gpui_kit::component::WindowExt;
        // It asks already.
        if !window.has_active_dialog(cx) {
            let all = pages.clone();
            // Only when every one of them can go: after the first answers the person may still think better of it.
            let close = Box::new(move |window: &mut Window, cx: &mut App| {
                all.iter().for_each(|page| pane::ended(page, window, cx));
                // With the last window the program ends, and what they have told the core is to get there.
                let leaving = window.spawn(cx, async move |cx| {
                    cx.background_executor().timer(LEAVE).await;
                    let _ = cx.update(|window, _| window.remove_window());
                });
                leaving.detach();
            });
            window.defer(cx, move |window, cx| pane::in_turn(pages.into(), std::rc::Rc::new(|_, _, _| {}), close, window, cx));
        }
        false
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
        let panel = |width: f32| {
            div()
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
