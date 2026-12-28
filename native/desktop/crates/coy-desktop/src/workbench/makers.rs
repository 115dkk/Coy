//! Who makes what: the one place where the frame names the parts. Each part owns the folder that its function is in.

use gpui_kit::{App, Window};

use super::document::{AnyDocument, DocumentKey, Spot};
use super::folder::Folder;
use super::side::{AnySideView, Side};
use super::{changes_view, diff, file, files_view, page, pulls, search_view, side_chat, terminal};
use crate::connection::Core;

/// Makes the document of a key. It hears right after whether it is shown.
pub(super) fn document(key: &DocumentKey, at: Option<Spot>, folder: &Folder, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnyDocument {
    match key {
        DocumentKey::File { path } => file::open(folder, path.clone(), at, core, window, cx),
        DocumentKey::Diff { of } => diff::open(folder, of.clone(), at, core, window, cx),
        DocumentKey::Terminal { id } => terminal::open(folder, id.clone(), core, window, cx),
        DocumentKey::Page { id } => page::open(folder, id.clone(), core, window, cx),
        DocumentKey::Pull { number } => pulls::open(folder, *number, core, window, cx),
        DocumentKey::NewPull { branch } => pulls::form::open(folder, branch.clone(), core, window, cx),
        DocumentKey::SideChat { thread } => side_chat::open(thread.clone(), core, window, cx),
    }
}

/// Makes a side view for a folder; the sessions are the shell's.
pub(super) fn side(side: Side, folder: &Folder, core: Option<Core>, window: &mut Window, cx: &mut App) -> Option<AnySideView> {
    Some(match side {
        Side::Sessions => return None,
        Side::Files => files_view::make(folder, core, window, cx),
        Side::Search => search_view::make(folder, core, window, cx),
        Side::Changes => changes_view::make(folder, core, window, cx),
        Side::Pulls => pulls::make(folder, core, window, cx),
    })
}
