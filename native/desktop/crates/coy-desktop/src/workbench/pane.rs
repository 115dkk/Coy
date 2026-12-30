//! The work pane of one folder: its documents in tabs. The inside is the Kit's dock (ADR 0015, decision 2): the tree of groups, dragging a
//! tab to another place or to an edge, and the sizes of a split are its own. How it looks and how a tab is closed are Coy's
//! ([`TabStrip`]): the Kit's own dress closes a tab without asking, and is no strip of Coy's.
//!
//! The dock knows a document as a [`Page`], which has its key, and whether it is a preview. Nothing outside of this file knows of the
//! dock.

use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dock::{
    BasePanel, BasePanelView, DockArea, DockAreaRenderer, DockEvent, DockPlacement, DragPanel, InsertTarget, NodeId, PaneNode, PaneRef, PanelEvent, PanelId,
    TabGroupContext, TabGroupRenderer,
};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Placement, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::came_back;
use super::document::{AnyDocument, Closing, DocumentEvent, DocumentKey, Mark, Open};
use super::folder::{FilePath, Folder};
use super::fs::{Disk, Entry};
use super::side::{BAND, band_button, reachable};
use super::{Workbench, keys, makers, page, terminal, with_agents};
use crate::confirm;
use crate::connection::Core;
use crate::fonts;
use crate::last_window::{LastDocument, LastPane};
use crate::strings::t;
use crate::theme::AppTheme;

/// A document with its place in the pane.
pub(super) struct Page {
    key: DocumentKey,
    document: AnyDocument,
    /// A preview is not: the next one takes its place.
    kept: bool,
    shown: bool,
    /// Around the document, whose own handle may be another one when there is something else to see in it.
    frame: FocusHandle,
    /// What goes on when it is asked whether it can close.
    closing: Option<Task<()>>,
    _hears: [Subscription; 3],
}

impl EventEmitter<PanelEvent> for Page {}

impl BasePanel for Page {
    fn panel_name(&self) -> &'static str {
        "document"
    }
}

impl Focusable for Page {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.document.focus_handle(cx)
    }
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let context = match self.key {
            DocumentKey::Terminal { .. } => format!("{} {}", keys::DOCUMENT, keys::TERMINAL),
            DocumentKey::Page { .. } => format!("{} {}", keys::DOCUMENT, keys::PAGE),
            _ => keys::DOCUMENT.to_owned(),
        };
        div().size_full().bg(AppTheme::global(cx).sheet).key_context(context.as_str()).track_focus(&self.frame).child(self.document.view())
    }
}

fn page_of(panel: &Arc<dyn BasePanelView>) -> Option<&Entity<Page>> {
    panel.as_any().downcast_ref::<Entity<Page>>()
}

/// What has the focus when the page has.
fn keys_of(page: &Entity<Page>, cx: &App) -> FocusHandle {
    page.read(cx).document.focus_handle(cx)
}

fn id_of(page: &Entity<Page>) -> PanelId {
    PanelId::from(page.entity_id())
}

pub(super) struct Pane {
    folder: Folder,
    core: Option<Core>,
    area: Entity<DockArea>,
    /// The one that was used last comes first.
    pages: Vec<Entity<Page>>,
    /// The person has it open. Without a document it is open only when they asked for it empty.
    pub(super) open: bool,
    /// It takes the room of the conversation.
    pub(super) wide: bool,
    /// It is drawn.
    on_screen: bool,
    /// The tab on which a mouse button was pressed, until the pointer leaves it: a tooltip would lie over its menu.
    pressed: Option<PanelId>,
    /// The group that each page was in when it was last looked at: one that is in another was dragged there.
    stood: HashMap<PanelId, NodeId>,
    /// The conversation is not beside it, so its own strip has the button that goes back there.
    pub(super) alone: bool,
    /// Around all of it, the strips too.
    pub(super) keys: FocusHandle,
    _hears: [Subscription; 2],
}

impl Pane {
    pub(super) fn new(folder: Folder, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> Pane {
        let strips = Rc::new(Strips(cx.weak_entity()));
        let area = cx.new(|cx| {
            let mut area = DockArea::new("work-pane", None, window, cx).with_renderer(strips);
            area.set_center_emptiable(true, window, cx);
            area
        });
        let keys = cx.focus_handle();
        let _hears = [
            cx.subscribe_in(&area, window, |this, _, event: &DockEvent, window, cx| {
                if matches!(event, DockEvent::LayoutChanged) {
                    this.settle(window, cx);
                }
            }),
            // Whoever gives the pane the keys means the document in it.
            cx.on_focus(&keys, window, |this, window, cx| this.focus(window, cx)),
        ];
        Pane {
            folder,
            core,
            area,
            pages: Vec::new(),
            open: false,
            wide: false,
            on_screen: false,
            pressed: None,
            stood: HashMap::new(),
            alone: false,
            keys,
            _hears,
        }
    }

    pub(super) fn as_it_is(&self, cx: &App) -> Option<LastPane> {
        let recent = self.pages.iter().filter_map(|entity| {
            let page = entity.read(cx);
            let address = match &page.key {
                DocumentKey::Page { id } => page::address_of(id, cx),
                _ => None,
            };
            Some((id_of(entity), LastDocument::of(&page.key, page.kept, address)?))
        });
        came_back::snapshot(&self.folder, self.open, recent, self.groups(cx).into_iter().flat_map(|group| group.panels))
    }

    pub(super) fn bring_back(&mut self, last: LastPane, window: &mut Window, cx: &mut Context<Self>) {
        // Fill the dock off screen. Only after the selection is final may settle tell a document it is shown.
        let mut active = 0;
        for (index, tab) in last.tabs.into_iter().enumerate() {
            let Some((key, kept)) = tab.document(&self.folder, cx) else { continue };
            if self.page(&key, cx).is_some() {
                continue;
            }
            if index == last.active {
                active = self.pages.len();
            }
            let document = makers::document(&key, None, &self.folder, self.core.clone(), window, cx);
            let page = self.make_page(key, document, kept, window, cx);
            self.area.update(cx, |area, cx| area.add_panel(page.clone(), DockPlacement::Center, None, window, cx));
            self.pages.push(page);
        }
        if !self.pages.is_empty() {
            self.pages.swap(0, active);
            self.area.update(cx, |area, cx| area.select_panel(id_of(&self.pages[0]), window, cx));
        }
        self.open = last.open;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// The keys of its documents, the one that was used last first.
    pub(super) fn keys(&self, cx: &App) -> Vec<DocumentKey> {
        self.pages.iter().map(|page| page.read(cx).key.clone()).collect()
    }

    /// The document that was used last, if the pane shows it.
    pub(super) fn shown(&self, cx: &App) -> Option<DocumentKey> {
        let page = self.pages.first().filter(|page| page.read(cx).shown)?;
        Some(page.read(cx).key.clone())
    }

    fn page(&self, key: &DocumentKey, cx: &App) -> Option<Entity<Page>> {
        self.pages.iter().find(|page| page.read(cx).key == *key).cloned()
    }

    pub(super) fn open(&mut self, wanted: Open, window: &mut Window, cx: &mut Context<Self>) {
        let Open { key, at, keep, beside, focus } = wanted;
        self.open = true;
        let page = match self.page(&key, cx) {
            Some(page) => {
                page.update(cx, |page, cx| {
                    // A second opening keeps it.
                    page.kept = true;
                    if at.is_some() {
                        page.document.clone().reopened(at, window, cx);
                    }
                });
                if beside {
                    self.put_beside(&page, window, cx);
                }
                self.area.update(cx, |area, cx| area.select_panel(id_of(&page), window, cx));
                page
            }
            None => {
                let document = makers::document(&key, at, &self.folder, self.core.clone(), window, cx);
                let page = self.make_page(key, document, keep, window, cx);
                self.place(&page, beside, window, cx);
                page
            }
        };
        self.used(&page);
        self.settle(window, cx);
        if focus {
            keys_of(&page, cx).focus(window, cx);
        }
    }

    /// An agent has opened it, and nobody here has asked for it. It lies behind what the person has before them, unless that gives way to it.
    pub(super) fn comes(&mut self, key: DocumentKey, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.pages.first().cloned();
        let shown = before.as_ref().map(|page| page.read(cx).key.clone());
        let gives_way = with_agents::gives_way(shown.as_ref(), self.has_focus(window, cx));
        let document = makers::document(&key, None, &self.folder, self.core.clone(), window, cx);
        let page = self.make_page(key, document, true, window, cx);
        self.place(&page, false, window, cx);
        if let Some(before) = before.filter(|_| !gives_way) {
            self.area.update(cx, |area, cx| area.select_panel(id_of(&before), window, cx));
            self.used(&before);
        }
        self.settle(window, cx);
    }

    /// Takes away the documents that are gone by themselves. Nobody is asked: there is nothing left to keep.
    pub(super) fn without(&mut self, gone: impl Fn(&DocumentKey, &App) -> bool, window: &mut Window, cx: &mut Context<Self>) {
        for page in self.pages.clone() {
            if gone(&page.read(cx).key, cx) {
                self.remove(&page, window, cx);
            }
        }
    }

    fn make_page(&self, key: DocumentKey, document: AnyDocument, kept: bool, window: &mut Window, cx: &mut Context<Self>) -> Entity<Page> {
        let pane = cx.weak_entity();
        cx.new(|cx| {
            let this = cx.weak_entity();
            let focused = {
                let (pane, this) = (pane.clone(), this.clone());
                move |_: &mut Window, cx: &mut App| {
                    if let (Some(pane), Some(page)) = (pane.upgrade(), this.upgrade()) {
                        pane.update(cx, |pane, cx| pane.focused(&page, cx));
                    }
                }
            };
            let hear = move |event, window: &mut Window, cx: &mut App| {
                let (Some(pane), Some(page)) = (pane.upgrade(), this.upgrade()) else { return };
                match event {
                    DocumentEvent::Changed => pane.update(cx, |pane, cx| pane.redraw(cx)),
                    DocumentEvent::Kept => pane.update(cx, |pane, cx| pane.keep(&page, cx)),
                    DocumentEvent::Close => ask_to_close(pane, page, window, cx),
                }
            };
            let told = document.follow(Box::new(hear), window, cx);
            let frame = cx.focus_handle();
            let focused = window.on_focus_in(&frame, cx, focused);
            // As after a click beside the text.
            let passes = cx.on_focus(&frame, window, |page: &mut Page, window, cx| page.document.focus_handle(cx).focus(window, cx));
            Page { key, document, kept, shown: false, frame, closing: None, _hears: [told, focused, passes] }
        })
    }

    /// Puts a new page into the group that was used last, behind the tab that is shown there, or in the place of the preview; `beside`:
    /// into the next group, which is made when there is none.
    fn place(&mut self, page: &Entity<Page>, beside: bool, window: &mut Window, cx: &mut Context<Self>) {
        let groups = self.groups(cx);
        let id = id_of(page);
        let last = self.pages.first().and_then(|last| groups.iter().position(|group| group.panels.contains(&id_of(last))));
        // From here on the pane has it, so the preview that goes is never its last document.
        self.used(page);
        self.area.update(cx, |area, cx| area.add_panel(page.clone(), DockPlacement::Center, None, window, cx));
        let Some(at) = last else { return };
        if beside {
            return self.go_beside(id, &groups, at, None, window, cx);
        }
        // One that has something unsaved stays, whether it has said so or not.
        let replaced = |other: &Entity<Page>| other != page && !other.read(cx).kept && !other.read(cx).document.holds_changes(cx);
        let preview = self.pages.iter().find(|other| replaced(other)).cloned().filter(|_| !page.read(cx).kept);
        let preview_at =
            preview.as_ref().and_then(|preview| groups.iter().find_map(|group| Some((group.node, group.panels.iter().position(|id| *id == id_of(preview))?))));
        let (node, ix) = preview_at.unwrap_or((groups[at].node, groups[at].active + 1));
        self.area.update(cx, |area, cx| area.move_panel(id, InsertTarget::Tabs { node, ix: Some(ix), activate: true }, window, cx));
        if let Some(preview) = preview {
            self.remove(&preview, window, cx);
        }
    }

    /// Moves a page that is open to another half than the one that was used last, for a file is never in two tabs.
    fn put_beside(&mut self, page: &Entity<Page>, window: &mut Window, cx: &mut Context<Self>) {
        let groups = self.groups(cx);
        let of = |page: &Entity<Page>| groups.iter().position(|group| group.panels.contains(&id_of(page)));
        if let (Some(last), Some(at)) = (self.pages.first().and_then(of), of(page)) {
            self.go_beside(id_of(page), &groups, last, Some(at), window, cx);
        }
    }

    fn go_beside(&mut self, id: PanelId, groups: &[Group], last: usize, at: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let sizes: Vec<usize> = groups.iter().map(|group| group.panels.len()).collect();
        let target = match beside(&sizes, last, at) {
            Beside::Stays => return,
            Beside::Into(group) => InsertTarget::Tabs { node: groups[group].node, ix: None, activate: true },
            Beside::Split => InsertTarget::Split { node: groups[last].node, placement: Placement::Right, size: None },
        };
        self.area.update(cx, |area, cx| area.move_panel(id, target, window, cx));
    }

    /// Keeps a preview.
    fn keep(&mut self, page: &Entity<Page>, cx: &mut Context<Self>) {
        page.update(cx, |page, _| page.kept = true);
        self.redraw(cx);
    }

    fn used(&mut self, page: &Entity<Page>) {
        self.pages.retain(|known| known != page);
        self.pages.insert(0, page.clone());
    }

    /// Takes a page away for good. Nothing asks here whether it can go ([`ask_to_close`]).
    fn remove(&mut self, page: &Entity<Page>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.pages.iter().position(|known| known == page) else { return };
        self.pages.remove(at);
        self.area.update(cx, |area, cx| area.remove_panel(page.clone(), window, cx));
        ended(page, window, cx);
        if self.pages.is_empty() {
            (self.open, self.wide) = (false, false);
        }
        self.settle(window, cx);
    }

    /// What was called `from` is called `to` now, and so are the documents about it.
    pub(super) fn renamed(&mut self, from: &FilePath, to: &FilePath, window: &mut Window, cx: &mut Context<Self>) {
        let folders: HashSet<FilePath> = self.replaced(from, to, cx).iter().map(|path| FilePath::new(&self.folder, path.parent())).collect();
        let Some(disk) = self.core.clone().filter(|_| !folders.is_empty()).map(|core| Disk::new(core, self.folder.clone())) else {
            return self.rename_pages(from, to, &HashSet::new(), window, cx);
        };
        // A text that goes on without its file gets a name that nothing on the disk has: under another file's name it would be that file, with
        // changes that nobody made.
        let (from, to, folder) = (from.clone(), to.clone(), self.folder.clone());
        let listing: Vec<_> = folders.into_iter().map(|folder| (disk.list(&folder), folder)).collect();
        cx.spawn_in(window, async move |this, cx| {
            let mut there = HashSet::new();
            for (list, parent) in listing {
                let path = |entry: Entry| FilePath::new(&folder, &below(&parent, &entry.name));
                there.extend(list.await.unwrap_or_default().into_iter().map(path).map(same_name));
            }
            let _ = this.update_in(cx, |this, window, cx| this.rename_pages(&from, &to, &there, window, cx));
        })
        .detach();
    }

    /// The files that are open with something unsaved and lose their place when `from` is called `to`.
    fn replaced(&self, from: &FilePath, to: &FilePath, cx: &App) -> Vec<FilePath> {
        let goes = |page: &Entity<Page>| {
            let key = &page.read(cx).key;
            let moved = self.pages.iter().any(|other| other != page && other.read(cx).key.renamed(from, to).as_ref() == Some(key));
            (moved || *key == DocumentKey::file(to.clone())) && key.renamed(from, to).is_none() && page.read(cx).document.holds_changes(cx)
        };
        self.pages.iter().filter(|page| goes(page)).filter_map(|page| page.read(cx).key.path().cloned()).collect()
    }

    /// `there` are the files that lie beside those which lose their place.
    fn rename_pages(&mut self, from: &FilePath, to: &FilePath, there: &HashSet<String>, window: &mut Window, cx: &mut Context<Self>) {
        for page in self.pages.clone() {
            let key = page.read(cx).key.clone();
            if let Some(new) = key.renamed(from, to) {
                // One tab for a file: what it took the place of goes.
                if let Some(replaced) = self.page(&new, cx).filter(|other| *other != page) {
                    self.make_way(&replaced, there, window, cx);
                }
                rename(&page, new, window, cx);
            } else if key == DocumentKey::file(to.clone()) && page.read(cx).document.holds_changes(cx) {
                self.make_way(&page, there, window, cx);
            }
        }
        self.redraw(cx);
        Workbench::pane_changed(cx);
    }

    /// The file of this page is in the bin, and another one has its name. A text that was not saved is nowhere else: it goes on as a file
    /// that is not there yet, and can be saved by a name of its own.
    fn make_way(&mut self, page: &Entity<Page>, there: &HashSet<String>, window: &mut Window, cx: &mut Context<Self>) {
        let (key, unsaved) = (page.read(cx).key.clone(), page.read(cx).document.holds_changes(cx));
        match key.path().filter(|_| unsaved) {
            Some(path) => {
                let is_open = |path: &FilePath| self.page(&DocumentKey::file(path.clone()), cx).is_some();
                let aside = aside(&self.folder, path, &t(cx, "Unsaved"), |path| is_open(path) || there.contains(&same_name(path.clone())));
                rename(page, DocumentKey::file(aside), window, cx);
            }
            None => self.remove(page, window, cx),
        }
    }

    /// The folder of a file, while another one of the same name is open.
    fn told_apart(&self, page: &Entity<Page>, cx: &App) -> Option<SharedString> {
        let (path, title) = (page.read(cx).key.path()?, page.read(cx).document.title(cx));
        let other = |other: &Page| other.key.path().is_some_and(|other| other != path) && other.document.title(cx) == title;
        let folder = path.parent().rsplit('/').next().filter(|folder| !folder.is_empty())?;
        self.pages.iter().any(|page| other(page.read(cx))).then(|| folder.to_owned().into())
    }

    /// The files among its documents that have something unsaved.
    pub(super) fn unsaved(&self, cx: &App) -> Vec<FilePath> {
        let unsaved = self.pages.iter().map(|page| page.read(cx)).filter(|page| page.document.holds_changes(cx));
        unsaved.filter_map(|page| page.key.path().cloned()).collect()
    }

    /// Saves these files where they are open. The answer is whether all of them are saved now.
    pub(super) fn save(&self, paths: &[FilePath], window: &mut Window, cx: &mut App) -> Task<bool> {
        let of = |path: &FilePath| self.page(&DocumentKey::file(path.clone()), cx).map(|page| page.read(cx).document.clone());
        let documents: Vec<AnyDocument> = paths.iter().filter_map(of).collect();
        let saving: Vec<Task<bool>> = documents.iter().map(|document| document.save_now(window, cx)).collect();
        cx.spawn(async move |_| {
            let mut all = true;
            for saved in saving {
                all &= saved.await;
            }
            all
        })
    }

    pub(super) fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        for page in self.pages.clone() {
            let document = page.read(cx).document.clone();
            document.set_core(self.core.clone(), window, cx);
        }
    }

    /// Whether it is drawn at all: the folder is the one that is shown, and it is open.
    pub(super) fn set_on_screen(&mut self, on_screen: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.on_screen != on_screen {
            self.on_screen = on_screen;
            self.settle(window, cx);
        }
    }

    pub(super) fn set_alone(&mut self, alone: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.alone, alone) != alone {
            self.redraw(cx);
        }
    }

    /// Its groups of tabs, from the left to the right and from the top down.
    fn groups(&self, cx: &App) -> Vec<Group> {
        let area = self.area.read(cx);
        let mut groups = Vec::new();
        if let Some(tree) = area.layout(DockPlacement::Center) {
            tree.root().walk(&mut |node: &PaneNode| {
                if let PaneRef::Tabs { panels, active_ix } = node.kind() {
                    groups.push(Group {
                        node: node.id(),
                        panels: panels.to_vec(),
                        active: active_ix,
                        over: area.zoomed_group().is_some_and(|zoomed| zoomed != node.id()),
                    });
                }
            });
        }
        groups
    }

    /// Tells the documents which of them can be seen, after anything that may have changed it.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let groups = self.groups(cx);
        let mut told: Vec<(AnyDocument, bool)> = Vec::new();
        for page in &self.pages {
            let shown = self.on_screen && is_shown(&groups, id_of(page));
            page.update(cx, |page, _| {
                if std::mem::replace(&mut page.shown, shown) != shown {
                    told.push((page.document.clone(), shown));
                }
            });
        }
        let stands: HashMap<PanelId, NodeId> = groups.iter().flat_map(|group| group.panels.iter().map(|page| (*page, group.node))).collect();
        let before = std::mem::replace(&mut self.stood, stands);
        let dragged = |page: &&Entity<Page>| {
            let id = id_of(page);
            before.get(&id).is_some_and(|node| self.stood.get(&id) != Some(node)) && is_shown(&groups, id)
        };
        // The person goes on with the one that they have dragged.
        if let Some(page) = self.pages.iter().find(dragged).cloned() {
            self.used(&page);
            keys_of(&page, cx).focus(window, cx);
        }
        // The one that a person has just clicked is the one that is used.
        let last = self.pages.first().is_none_or(|page| is_shown(&groups, id_of(page)));
        if !last {
            let node = self.pages.first().and_then(|page| groups.iter().find(|group| group.panels.contains(&id_of(page)))).map(|group| group.node);
            let next = self.pages.iter().find(|page| {
                let group = groups.iter().find(|group| group.panels.contains(&id_of(page)));
                is_shown(&groups, id_of(page)) && (node.is_none() || group.map(|group| group.node) == node)
            });
            if let Some(next) = next.cloned() {
                self.used(&next);
            }
        }
        // Those that go first: nothing is watched twice.
        told.sort_by_key(|(_, shown)| *shown);
        for (document, shown) in told {
            document.shown(shown, window, cx);
        }
        self.redraw(cx);
        Workbench::pane_changed(cx);
    }

    fn redraw(&self, cx: &mut Context<Self>) {
        self.area.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// The focus went into one of the documents.
    fn focused(&mut self, page: &Entity<Page>, cx: &mut Context<Self>) {
        if self.pages.first() != Some(page) {
            self.used(page);
            Workbench::pane_changed(cx);
        }
    }

    /// Gives the keys to the document that was used last. Without one they are the pane's, so that Tab goes to what it offers.
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        match self.pages.first() {
            Some(page) => keys_of(page, cx).focus(window, cx),
            None => self.keys.focus(window, cx),
        }
    }

    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.keys.contains_focused(window, cx)
    }

    /// Shows the document that stands `by` tabs from the one that was used last, over the groups and from the last to the first.
    pub(super) fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let order: Vec<PanelId> = self.groups(cx).iter().flat_map(|group| group.panels.clone()).collect();
        let Some(at) = self.pages.first().and_then(|page| order.iter().position(|id| *id == id_of(page))) else { return };
        let next = order[(at as isize + by).rem_euclid(order.len() as isize) as usize];
        if let Some(page) = self.pages.iter().find(|page| id_of(page) == next).cloned() {
            self.show(&page, window, cx);
        }
    }

    /// Shows a page and gives it the keys.
    fn show(&mut self, page: &Entity<Page>, window: &mut Window, cx: &mut Context<Self>) {
        self.area.update(cx, |area, cx| area.select_panel(id_of(page), window, cx));
        self.used(page);
        self.settle(window, cx);
        keys_of(page, cx).focus(window, cx);
    }

    /// The page that the keys go to, to be closed by a shortcut.
    pub(super) fn focused_page(&self, window: &Window, cx: &App) -> Option<Entity<Page>> {
        self.pages.first().filter(|_| self.has_focus(window, cx)).cloned()
    }

    pub(super) fn pages(&self) -> Vec<Entity<Page>> {
        self.pages.clone()
    }

    /// Puts a page into a new group of its own at that side of the one that it is in.
    fn split(&mut self, page: &Entity<Page>, side: Placement, window: &mut Window, cx: &mut Context<Self>) {
        let id = id_of(page);
        if let Some(group) = self.groups(cx).into_iter().find(|group| group.panels.contains(&id)) {
            self.area.update(cx, |area, cx| area.split_at(group.node, id, side, window, cx));
            self.show(page, window, cx);
        }
    }
}

/// Gives a page another name.
fn rename(page: &Entity<Page>, key: DocumentKey, window: &mut Window, cx: &mut App) {
    let document = page.update(cx, |page, _| {
        page.key = key.clone();
        page.document.clone()
    });
    document.renamed(&key, window, cx);
}

/// The way to a name in a folder. Of the top the folder has no name, and one that lies elsewhere begins with a slash.
fn below(parent: &FilePath, name: &str) -> String {
    if parent.as_str().is_empty() { name.to_owned() } else { format!("{}/{name}", parent.as_str()) }
}

/// By this two names are compared that may be one on the disk: some systems do not tell capitals apart.
fn same_name(path: FilePath) -> String {
    path.as_str().to_lowercase()
}

/// A name beside `path` that nothing has: `main (unsaved).rs`.
fn aside(folder: &Folder, path: &FilePath, word: &str, taken: impl Fn(&FilePath) -> bool) -> FilePath {
    let name = path.name();
    let (stem, ending) = name.split_at(name.rfind('.').filter(|at| *at > 0).unwrap_or(name.len()));
    let named = |number: usize| {
        let number = if number == 1 { String::new() } else { format!(" {number}") };
        let name = format!("{stem} ({word}{number}){ending}");
        let in_top = path.parent().is_empty() && !path.is_elsewhere();
        FilePath::new(folder, &if in_top { name } else { format!("{}/{name}", path.parent()) })
    };
    (1..).map(named).find(|path| !taken(path)).unwrap_or_else(|| path.clone())
}

/// Where a page goes that is to stand beside the one that was used last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Beside {
    /// It stands there already, or has nothing to stand beside.
    Stays,
    Into(usize),
    /// Into a new half at the right of the one that was used last.
    Split,
}

/// `sizes` says how many pages each group has, `last` which of them was used last, and `at` in which the page is, unless it is new.
fn beside(sizes: &[usize], last: usize, at: Option<usize>) -> Beside {
    match at {
        Some(at) if at != last || sizes[at] < 2 => Beside::Stays,
        _ if last + 1 < sizes.len() => Beside::Into(last + 1),
        _ if last > 0 => Beside::Into(last - 1),
        _ => Beside::Split,
    }
}

struct Group {
    node: NodeId,
    panels: Vec<PanelId>,
    active: usize,
    /// Another group fills the pane.
    over: bool,
}

/// Whether the tab of this page is the one that its group shows.
fn is_shown(groups: &[Group], page: PanelId) -> bool {
    groups.iter().any(|group| !group.over && group.panels.get(group.active) == Some(&page))
}

/// Asks a page whether it can go, asks the person what is to be asked, and closes it.
pub(super) fn ask_to_close(pane: Entity<Pane>, page: Entity<Page>, window: &mut Window, cx: &mut App) {
    let closing = page.read(cx).document.clone().closing(window, cx);
    let going = page.clone();
    let done = Box::new(move |window: &mut Window, cx: &mut App| {
        let had_focus = page_has_focus(&going, window, cx);
        pane.update(cx, |pane, cx| pane.remove(&going, window, cx));
        // The next tab has it, or with the last one the conversation.
        if had_focus {
            if pane.read(cx).is_empty() {
                Workbench::to_conversation(cx);
            } else {
                pane.update(cx, |pane, cx| pane.focus(window, cx));
            }
        }
    });
    go_through(page, closing, done, window, cx);
}

/// Whether it has something that is not saved ([`super::Document::holds_changes`]).
pub(super) fn holds_changes(page: &Entity<Page>, cx: &App) -> bool {
    page.read(cx).document.holds_changes(cx)
}

/// What a page would lose if Coy went now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loses {
    /// What the person has written and not saved or sent.
    Words,
    /// A program that runs in a terminal.
    Program,
}

pub(super) fn loses(page: &Entity<Page>, window: &mut Window, cx: &mut App) -> Option<Loses> {
    let (document, key) = page.read_with(cx, |page, _| (page.document.clone(), page.key.clone()));
    let what = if matches!(key, DocumentKey::Terminal { .. }) { Loses::Program } else { Loses::Words };
    (!matches!(document.closing(window, cx), Closing::Now)).then_some(what)
}

/// Tells a page's document that it goes.
pub(super) fn ended(page: &Entity<Page>, window: &mut Window, cx: &mut App) {
    let (document, shown) = page.update(cx, |page, _| (page.document.clone(), std::mem::take(&mut page.shown)));
    if shown {
        document.shown(false, window, cx);
    }
    document.closed(window, cx);
}

fn page_has_focus(page: &Entity<Page>, window: &Window, cx: &App) -> bool {
    page.read(cx).frame.contains_focused(window, cx) || window.focused(cx).is_none()
}

/// Goes through the steps of closing, and on to `done` when it can go.
fn go_through(page: Entity<Page>, closing: Closing, done: Then, window: &mut Window, cx: &mut App) {
    match closing {
        Closing::Now => done(window, cx),
        Closing::Stay => {}
        Closing::Ask(choice, answer) => confirm::ask_which(choice, window, cx, move |way, window, cx| {
            let next = answer(way, window, cx);
            go_through(page, next, done, window, cx);
        }),
        Closing::Later(task) => {
            let going = page.downgrade();
            let waiting = window.spawn(cx, async move |cx| {
                let next = task.await;
                let _ = cx.update(|window, cx| {
                    if let Some(page) = going.upgrade() {
                        go_through(page, next, done, window, cx);
                    }
                });
            });
            // Asked again it begins anew.
            page.update(cx, |page, _| page.closing = Some(waiting));
        }
    }
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let frame = div().size_full().bg(app.sheet).track_focus(&self.keys);
        if !self.pages.is_empty() {
            return frame.child(self.area.clone());
        }
        let line = |id: &'static str, icon: Icon, words: SharedString, keys: Option<String>| {
            reachable(h_flex().id(id), &app)
                .w(px(260.))
                .h(px(32.))
                .px(px(10.))
                .gap(px(8.))
                .rounded(app.radius_md)
                .cursor_pointer()
                .text_size(app.font_ui)
                .text_color(app.text_soft)
                .hover(|style| style.bg(app.hover).text_color(app.text))
                .child(icon.size(px(16.)).flex_none().text_color(app.icon_muted))
                .child(div().flex_1().min_w_0().truncate().child(words))
                .children(keys.map(|keys| div().flex_none().text_size(app.font_meta).text_color(app.text_muted).child(keys)))
        };
        let offer = |id: &'static str, icon: Icon, label: &'static str, words: SharedString| {
            let shortcut = keys::TABLE.iter().find(|shortcut| shortcut.label == label);
            line(id, icon, words, keys::shown(label)).on_click(move |_, window, cx| {
                if let Some(shortcut) = shortcut {
                    shortcut.run(window, cx);
                }
            })
        };
        let folder = self.folder.clone();
        let new_page = page::is_offered(cx).then(|| {
            let line = line("open-page", Icon::new(IconName::Globe), t(cx, "New page"), None);
            line.on_click(move |_, window, cx| page::new(&folder, window, cx))
        });
        frame.flex().flex_col().child(h_flex().h(px(BAND)).flex_none().justify_end().pr(px(8.)).children(self.back(&app, cx))).child(
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .pb(px(BAND))
                .child(offer("go-to-file", Icon::new(Lucide::FileSearch), "Go to File…", t(cx, "Go to File…")))
                .child(offer("open-files", Icon::new(IconName::Folder), "Show files", t(cx, "Files")))
                .child(offer("open-changes", Icon::new(Lucide::FileDiff), "Show changes", t(cx, "Changes")))
                .child(offer("open-terminal", Icon::new(IconName::SquareTerminal), "Show the terminal", t(cx, "New terminal")))
                .children(new_page),
        )
    }
}

impl Pane {
    /// The button that goes back to the conversation, where that is not beside the pane.
    fn back(&self, app: &AppTheme, cx: &App) -> Option<AnyElement> {
        self.alone.then(|| super::pane_button(true, app, cx).into_any_element())
    }

    /// What stands at the right end of the strip at the top right. In a narrow window it is as wide as it gets.
    fn end(&self, app: &AppTheme, cx: &App) -> Vec<AnyElement> {
        let (icon, label) = if self.wide { (IconName::Minimize, "Restore the width") } else { (IconName::Maximize, "Widen the work pane") };
        let label = super::with_keys(t(cx, label), "Widen the work pane");
        let widen = band_button("widen-pane", icon, label, app).on_click(|_, window, cx| super::widen_pane(window, cx));
        let widen = (self.wide || !self.alone).then(|| widen.into_any_element());
        widen.into_iter().chain(self.back(app, cx)).collect()
    }
}

/// The dress of the dock.
struct Strips(WeakEntity<Pane>);

impl DockAreaRenderer for Strips {
    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(TabStrip { pane: self.0.clone(), scroll: ScrollHandle::default(), width: Rc::default(), drawn: Cell::default() })
    }
}

/// The strip of tabs of a group, as that of the sessions (`shell.rs`).
struct TabStrip {
    pane: WeakEntity<Pane>,
    scroll: ScrollHandle,
    /// How wide it came out.
    width: Rc<Cell<Pixels>>,
    /// The tab that was shown when it was last drawn, and in which width: another one, or less room, scrolls it into sight.
    drawn: Cell<(Option<PanelId>, Pixels)>,
}

/// What follows the pointer while a tab is dragged.
struct Dragged(SharedString);

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx);
        div()
            .max_w(px(220.))
            .px(px(12.))
            .py(px(6.))
            .rounded(app.radius_md)
            .bg(app.popup_bg)
            .border_1()
            .border_color(app.border_muted)
            .text_size(app.font_ui)
            .text_color(app.text)
            .truncate()
            .child(self.0.clone())
    }
}

impl TabStrip {
    fn tab(&self, group: &TabGroupContext, at: usize, page: &Entity<Page>, app: &AppTheme, cx: &mut App) -> AnyElement {
        let active = at == group.active_ix();
        let (document, kept) = (page.read(cx).document.clone(), page.read(cx).kept);
        let (title, tooltip) = (document.title(cx), document.tooltip(cx));
        let sign = document.sign(cx).unwrap_or_else(|| document.icon(cx).size(px(15.)).flex_none().into_any_element());
        let (unsaved, mark) = (document.unsaved(cx), document.mark(cx));
        let folder = self.pane.read_with(cx, |pane, cx| pane.told_apart(page, cx)).ok().flatten();
        let name = SharedString::from(format!("document-{}", page.entity_id()));
        let label = t(cx, "Close");
        let (pane, page) = (self.pane.clone(), page.clone());
        let close = {
            let (pane, page) = (pane.clone(), page.clone());
            move |window: &mut Window, cx: &mut App| {
                if let Some(pane) = pane.upgrade() {
                    ask_to_close(pane, page.clone(), window, cx);
                }
            }
        };
        let cross = {
            let close = close.clone();
            div()
                .id("close")
                .size(px(18.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(app.radius_sm)
                .text_color(app.text_muted)
                .hover(|style| style.bg(app.hover).text_color(app.text))
                .child(Icon::new(IconName::Close).size(px(12.)))
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    close(window, cx);
                })
        };
        // The mark stands where the cross comes under the pointer.
        let ink = match (unsaved, mark) {
            (true, _) => Some(app.text_soft),
            (false, Some(Mark::Failed)) => Some(app.danger),
            (false, Some(Mark::News)) => Some(app.status_unread),
            (false, None) => None,
        };
        let end = match ink {
            Some(ink) => div()
                .relative()
                .size(px(18.))
                .flex_none()
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .group_hover(name.clone(), |style| style.invisible())
                        .child(div().size(px(7.)).rounded_full().bg(ink)),
                )
                .child(div().absolute().inset_0().invisible().group_hover(name.clone(), |style| style.visible()).child(cross))
                .into_any_element(),
            None => div().when(!active, |cross| cross.invisible().group_hover(name.clone(), |style| style.visible())).child(cross).into_any_element(),
        };
        let select = group.clone();
        let tab = h_flex()
            .id(name.clone())
            .group(name.clone())
            .relative()
            .flex_none()
            .h(px(BAND - 1.))
            // With its cross it fits into the narrowest pane.
            .max_w(px(180.))
            .min_w(px(56.))
            .px(px(12.))
            .gap(px(5.))
            .cursor_pointer()
            .text_size(app.font_ui)
            .text_color(if active { app.text } else { app.tab_idle_ink })
            .child(
                div()
                    .absolute()
                    .top(px(7.))
                    .bottom(px(6.))
                    .left(px(3.))
                    .right(px(3.))
                    .rounded(app.radius_md)
                    .when(active, |plate| plate.bg(app.tab_plate))
                    .when(!active, |plate| plate.group_hover(name.clone(), |style| style.bg(app.hover))),
            )
            .child(sign)
            .child(div().min_w_0().truncate().when(active, |label| label.font_weight(fonts::LABEL)).when(!kept, |label| label.italic()).child(title.clone()))
            .children(folder.map(|folder| div().min_w(px(16.)).max_w(px(64.)).truncate().text_size(app.font_meta).text_color(app.text_muted).child(folder)))
            .child(end)
            .when(!self.pane.read_with(cx, |pane, _| pane.pressed == Some(id_of(&page))).unwrap_or_default(), |tab| {
                let words = tooltip.unwrap_or_else(|| title.clone());
                tab.tooltip(move |window, cx| Tooltip::new(words.clone()).build(window, cx))
            })
            .on_any_mouse_down({
                let (pane, id) = (pane.clone(), id_of(&page));
                move |_, _, cx| {
                    let _ = pane.update(cx, |pane, cx| {
                        pane.pressed = Some(id);
                        pane.redraw(cx);
                    });
                }
            })
            .on_hover({
                let pane = pane.clone();
                move |hovered, _, cx| {
                    let _ = pane.update(cx, |pane, cx| {
                        if !hovered && pane.pressed.take().is_some() {
                            pane.redraw(cx);
                        }
                    });
                }
            })
            .on_click({
                let (pane, page) = (pane.clone(), page.clone());
                move |event: &ClickEvent, window, cx| {
                    select.select_tab(at, window, cx);
                    let _ = pane.update(cx, |pane, cx| {
                        if event.click_count() == 2 {
                            pane.keep(&page, cx);
                        }
                        pane.show(&page, window, cx);
                    });
                }
            })
            .on_aux_click({
                let close = close.clone();
                move |event: &ClickEvent, window, cx| {
                    if event.is_middle_click() {
                        cx.stop_propagation();
                        close(window, cx);
                    }
                }
            })
            .when_some(group.is_draggable().then(|| group.drag_panel(at, cx)).flatten(), |tab, drag| {
                let title = title.clone();
                tab.on_drag(drag, move |drag, offset, _, cx| {
                    cx.stop_propagation();
                    drag.set_drag_offset(offset);
                    drag.set_preview_size(size(px(120.), px(32.)));
                    cx.new(|_| Dragged(title.clone()))
                })
            })
            .when(group.is_droppable(), |tab| {
                let group = group.clone();
                let line = app.accent_ink;
                tab.drag_over::<DragPanel>(move |style, _, _, _| style.border_l_2().border_color(line))
                    .on_drop(move |drag: &DragPanel, window, cx| group.drop_panel(drag.clone(), Some(at), true, window, cx))
            });
        tab.context_menu(tab_menu(pane, page, document)).into_any_element()
    }
}

/// What can be done with a tab: what its document offers, and the tabs around it.
fn tab_menu(
    pane: WeakEntity<Pane>,
    page: Entity<Page>,
    document: AnyDocument,
) -> impl Fn(gpui_kit::component::menu::PopupMenu, &mut Window, &mut Context<gpui_kit::component::menu::PopupMenu>) -> gpui_kit::component::menu::PopupMenu {
    move |menu, window, cx| {
        let menu = document.menu(menu, window, cx).separator();
        let many = pane.read_with(cx, |pane, _| pane.pages.len()).unwrap_or_default() > 1;
        let split = |label: &str, side: Placement| {
            let (pane, page) = (pane.clone(), page.clone());
            PopupMenuItem::new(t(cx, label)).disabled(!many).on_click(move |_, window, cx| {
                let _ = pane.update(cx, |pane, cx| pane.split(&page, side, window, cx));
            })
        };
        let close = |label: &str, which: fn(&Entity<Page>, &Entity<Page>) -> bool, enabled: bool| {
            let (pane, page) = (pane.clone(), page.clone());
            PopupMenuItem::new(t(cx, label)).disabled(!enabled).on_click(move |_, window, cx| {
                let Some(pane) = pane.upgrade() else { return };
                let going = pane.read(cx).pages().into_iter().filter(|other| which(&page, other)).collect();
                close_all(pane, going, window, cx);
            })
        };
        let (right, down) = (split("Split right", Placement::Right), split("Split down", Placement::Bottom));
        let (this, others, all) = (
            close("Close", |page, other| page == other, true),
            close("Close Others", |page, other| page != other, many),
            close("Island: Close all", |_, _| true, true),
        );
        menu.item(right).item(down).separator().item(this).item(others).item(all)
    }
}

/// Closes pages, those first that need no question. One that stays keeps the others that would have been asked after it.
fn close_all(pane: Entity<Pane>, mut going: Vec<Entity<Page>>, window: &mut Window, cx: &mut App) {
    going.sort_by_key(|page| page.read(cx).document.unsaved(cx));
    let close = {
        let pane = pane.clone();
        Rc::new(move |page: &Entity<Page>, window: &mut Window, cx: &mut App| pane.update(cx, |pane, cx| pane.remove(page, window, cx)))
    };
    let after = move |window: &mut Window, cx: &mut App| match pane.read(cx).is_empty() {
        true => Workbench::to_conversation(cx),
        false => pane.update(cx, |pane, cx| pane.focus(window, cx)),
    };
    in_turn(going.into(), close, Box::new(after), window, cx);
}

/// Asks pages one after another whether they can go, does `each` with one that can, and `after` when all have gone through.
pub(super) fn in_turn(mut going: VecDeque<Entity<Page>>, each: Rc<Each>, after: Then, window: &mut Window, cx: &mut App) {
    let Some(page) = going.pop_front() else { return after(window, cx) };
    let closing = page.read(cx).document.clone().closing(window, cx);
    let done = {
        let page = page.clone();
        Box::new(move |window: &mut Window, cx: &mut App| {
            each(&page, window, cx);
            in_turn(going, each, after, window, cx);
        })
    };
    go_through(page, closing, done, window, cx);
}

/// What follows once it can go.
type Then = Box<dyn FnOnce(&mut Window, &mut App)>;

pub(super) type Each = dyn Fn(&Entity<Page>, &mut Window, &mut App);

impl TabGroupRenderer for TabStrip {
    fn render_tab_bar(&self, group: &TabGroupContext, _: &mut Window, cx: &mut App) -> AnyElement {
        let app = AppTheme::global(cx).clone();
        let shown = group.panels().get(group.active_ix()).map(|panel| panel.panel_id(cx));
        let drawn = (shown, self.width.get());
        if self.drawn.replace(drawn) != drawn {
            self.scroll.scroll_to_item(group.active_ix());
        }
        let pages: Vec<(usize, Entity<Page>)> = group.panels().iter().enumerate().filter_map(|(at, panel)| Some((at, page_of(panel)?.clone()))).collect();
        let tabs: Vec<AnyElement> = pages.iter().map(|(at, page)| self.tab(group, *at, page, &app, cx)).collect();
        let Some(pane) = self.pane.upgrade() else { return Empty.into_any_element() };
        let top_right = pane.read(cx).top_right(cx) == Some(group.node());
        let end = if top_right { pane.read(cx).end(&app, cx) } else { Vec::new() };
        let folder = pane.read(cx).folder.clone();
        let last = group.panels().len();
        let more = Button::new("new-document")
            .ghost()
            .size(px(28.))
            .icon(Icon::new(IconName::Plus).size(px(16.)).text_color(app.text_soft))
            .tooltip(t(cx, if page::is_offered(cx) { "New tab" } else { "New terminal" }))
            .dropdown_menu(move |menu, window, cx| terminal::new_menu(menu, &folder, window, cx));
        let room = div().id("room").flex_1().h_full().min_w(px(12.)).when(group.is_droppable(), |room| {
            let (group, wash) = (group.clone(), app.hover);
            room.drag_over::<DragPanel>(move |style, _, _, _| style.bg(wash)).on_drop(move |drag: &DragPanel, window, cx| {
                let at = (drag.source() == group.node()).then(|| last - 1);
                group.drop_panel(drag.clone(), at, true, window, cx);
            })
        });
        let measure = {
            let (width, pane) = (self.width.clone(), self.pane.clone());
            canvas(
                move |bounds, _, cx| {
                    if width.replace(bounds.size.width) != bounds.size.width {
                        cx.defer(move |cx| {
                            let _ = pane.update(cx, |pane, cx| pane.redraw(cx));
                        });
                    }
                },
                |_, _, _, _| {},
            )
        };
        h_flex()
            .relative()
            .h(px(BAND))
            .w_full()
            .flex_none()
            .pl(px(4.))
            .pr(px(8.))
            .bg(app.sheet)
            .child(measure.absolute().size_full())
            .child(h_flex().id("documents").h_full().min_w_0().overflow_x_scroll().track_scroll(&self.scroll).children(tabs))
            .child(div().flex_none().px(px(2.)).child(more))
            .child(room)
            .children(end)
            .into_any_element()
    }

    fn render_active_panel(&self, panel: AnyView, _: &TabGroupContext, _: &mut Window, _: &mut App) -> AnyElement {
        div().relative().flex_1().min_h_0().w_full().child(panel.cached(StyleRefinement::default().absolute().size_full())).into_any_element()
    }

    fn render_drop_indicator(&self, indicator: gpui_kit::component::dock::DropIndicator, _: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let to = indicator.to();
        let app = AppTheme::global(cx);
        Some(div().absolute().left(to.origin().x).top(to.origin().y).w(to.size().width).h(to.size().height).bg(app.accent_ink.opacity(0.14)).into_any_element())
    }
}

impl Pane {
    /// The group whose strip ends at the top right corner.
    fn top_right(&self, cx: &App) -> Option<NodeId> {
        fn corner(node: &PaneNode) -> Option<NodeId> {
            match node.kind() {
                PaneRef::Tabs { .. } => Some(node.id()),
                PaneRef::Split { axis: Axis::Vertical, children, .. } => children.first().and_then(corner),
                PaneRef::Split { children, .. } => children.last().and_then(corner),
            }
        }
        let area = self.area.read(cx);
        area.zoomed_group().or_else(|| corner(area.layout(DockPlacement::Center)?.root()))
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_comes_back_once_and_a_page_waits_until_it_is_shown() {
        use crate::{prefs::Prefs, strings};

        Application::with_platform(platform::current_platform(true)).run(|cx| {
            gpui_kit::init(cx);
            cx.set_global(Prefs::for_this_run(Default::default()));
            strings::install(coy_i18n::Locale::negotiate(["en"]), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.))))),
                ..Default::default()
            };
            let opening = cx.open_window(options, |window, cx| {
                let bench = cx.new(|cx| Workbench::new(window, cx));
                let field = cx.focus_handle();
                field.focus(window, cx);
                let last = LastPane {
                    folder: "/w/demo".into(),
                    open: true,
                    tabs: vec![
                        LastDocument::File { path: "a.rs".into(), kept: false },
                        LastDocument::Pull { number: 3 },
                        LastDocument::Page { address: "https://example.org/".into() },
                    ],
                    active: 1,
                };
                bench.update(cx, |bench, cx| {
                    bench.bring_back(vec![last.clone()]);
                    let visit = |bench: &mut Workbench, path, window: &mut Window, cx: &mut Context<Workbench>| {
                        bench.set_folder(Some(Folder::new(path, None)), None, true, window, cx);
                    };
                    visit(bench, "/w/other", window, cx);
                    assert!(bench.panes.is_empty());
                    assert_eq!(bench.as_they_are(cx), std::slice::from_ref(&last));
                    visit(bench, "/w/demo", window, cx);
                    let pane = bench.pane_here().unwrap();
                    assert_eq!(bench.as_they_are(cx), std::slice::from_ref(&last));
                    assert!(field.is_focused(window));
                    let web = pane.read(cx).pages.iter().find(|p| matches!(p.read(cx).key, DocumentKey::Page { .. })).unwrap().clone();
                    let document = web.read(cx).document.view().downcast::<page::PageDocument>().ok().unwrap();
                    assert!(!document.read(cx).begun());
                    visit(bench, "/w/other", window, cx);
                    visit(bench, "/w/demo/", window, cx);
                    assert_eq!(bench.pane_here(), Some(pane.clone()));
                    assert_eq!(bench.as_they_are(cx), [last]);
                    assert!(!document.read(cx).begun());
                    pane.update(cx, |pane, cx| {
                        pane.show(&web, window, cx);
                        assert!(document.read(cx).begun());
                        pane.remove(&web, window, cx);
                    });
                    visit(bench, "/w/other", window, cx);
                    visit(bench, "/w/demo", window, cx);
                    assert_eq!(bench.as_they_are(cx)[0].tabs.len(), 2);
                    assert!(pane.read(cx).pages.iter().all(|p| !matches!(p.read(cx).key, DocumentKey::Page { .. })));
                });
                cx.new(|_| Empty)
            });
            cx.spawn(async move |cx| {
                opening.await.unwrap();
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn a_file_that_is_opened_beside_goes_to_the_other_half() {
        assert_eq!(beside(&[3], 0, None), Beside::Split);
        assert_eq!(beside(&[3], 0, Some(0)), Beside::Split, "it is open among the others already");
        assert_eq!((beside(&[2, 1], 0, Some(0)), beside(&[1, 2], 1, Some(1))), (Beside::Into(1), Beside::Into(0)));
        assert_eq!(beside(&[2, 1], 0, Some(1)), Beside::Stays, "it is in the other half");
        assert_eq!((beside(&[1], 0, Some(0)), beside(&[1, 2], 0, Some(0))), (Beside::Stays, Beside::Stays), "a split would leave an empty half");
    }

    #[test]
    fn a_text_without_its_file_gets_a_name_that_nothing_else_has() {
        let folder = Folder::new("/w/demo", None);
        let path = |path: &str| FilePath::new(&folder, path);
        let name = |of: &str, taken: &[&str]| aside(&folder, &path(of), "unsaved", |name| taken.contains(&name.as_str())).as_str().to_owned();
        assert_eq!(name("src/main.rs", &[]), "src/main (unsaved).rs");
        assert_eq!(name("src/main.rs", &["src/main (unsaved).rs"]), "src/main (unsaved 2).rs");
        assert_eq!((name("Makefile", &[]), name(".env", &[])), ("Makefile (unsaved)".into(), ".env (unsaved)".into()));
        assert_eq!(name("/etc/app/a.toml", &[]), "/etc/app/a (unsaved).toml");
        // Beside what the disk has, in whatever capitals.
        let there = ["src/Main (Unsaved).rs", "src/MAIN (unsaved 2).rs"].map(|name| same_name(path(name)));
        assert_eq!(aside(&folder, &path("src/main.rs"), "unsaved", |name| there.contains(&same_name(name.clone()))).name(), "main (unsaved 3).rs");
        assert_eq!([below(&path(""), "a"), below(&path("src"), "a"), below(&path("/etc"), "a")], ["a", "src/a", "/etc/a"]);
    }
}
