//! A terminal as a document. This is the frame's stand-in, which only says that there is none yet. The frame draws it in the key context
//! [`super::keys::TERMINAL`], where the program in it has its keys (`keys.rs`).

use std::sync::atomic::{AtomicU64, Ordering};

// The grid is there (`crates/coy-terminal`), and nothing here uses it yet.
use coy_terminal as _;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::*;

use super::document::{AnyDocument, Document, DocumentEvent, DocumentKey, Open};
use super::folder::Folder;
use super::side;
use crate::connection::Core;
use crate::strings::t;
use crate::theme::AppTheme;

pub fn open(_folder: &Folder, _id: SharedString, _core: Option<Core>, _window: &mut Window, cx: &mut App) -> AnyDocument {
    AnyDocument::new(cx.new(|cx| TerminalDocument { focus: cx.focus_handle() }))
}

/// Opens a new terminal in `folder`.
pub fn new(folder: &Folder, window: &mut Window, cx: &mut App) {
    static MADE: AtomicU64 = AtomicU64::new(1);
    let id = format!("{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
    super::open(folder, Open::keep(DocumentKey::Terminal { id: id.into() }), window, cx);
}

/// Shows the terminal of `folder` that was used last, or a new one (Ctrl+`).
pub fn summon(folder: &Folder, window: &mut Window, cx: &mut App) {
    match super::open_documents(cx).iter().find(|key| matches!(key, DocumentKey::Terminal { .. })).cloned() {
        Some(terminal) => super::open(folder, Open::keep(terminal), window, cx),
        None => new(folder, window, cx),
    }
}

/// What the plus at the end of the tabs offers.
pub fn new_menu(menu: PopupMenu, folder: &Folder, _window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let folder = folder.clone();
    menu.item(PopupMenuItem::new(t(cx, "New terminal")).on_click(move |_, window, cx| new(&folder, window, cx)))
}

struct TerminalDocument {
    focus: FocusHandle,
}

impl EventEmitter<DocumentEvent> for TerminalDocument {}

impl Focusable for TerminalDocument {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Document for TerminalDocument {
    fn title(&self, cx: &App) -> SharedString {
        t(cx, "Terminal")
    }

    fn icon(&self, _: &App) -> Icon {
        Icon::new(IconName::SquareTerminal)
    }
}

impl Render for TerminalDocument {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let words = t(cx, "Terminal");
        div().track_focus(&self.focus).size_full().px(px(18.)).child(side::says(words, None, &app))
    }
}
