//! Work panes travel with the window. A folder not visited between two updates goes on to the next one as it was.

use gpui_kit::App;
use indexmap::IndexMap;
use url::Url;

use super::{DocumentKey, FilePath, Folder, FolderId, Workbench, page};
use crate::last_window::{LastDocument, LastPane, MOST_PANES, MOST_TABS};

#[derive(Default)]
pub(super) struct Waiting(IndexMap<FolderId, LastPane>);

impl Waiting {
    pub(super) fn has(&self, id: &FolderId) -> bool {
        self.0.contains_key(id)
    }

    pub(super) fn take(&mut self, folder: &Folder) -> Option<LastPane> {
        self.0.shift_remove(&folder.id())
    }

    fn with(&self, visited: impl Iterator<Item = LastPane>) -> Vec<LastPane> {
        visited.chain(self.0.values().cloned()).take(MOST_PANES).collect()
    }
}

impl Workbench {
    pub(crate) fn bring_back(&mut self, panes: Vec<LastPane>) {
        for pane in panes {
            let id = Folder::new(pane.folder.clone(), None).id();
            self.waiting.0.entry(id).or_insert(pane);
        }
    }

    pub(crate) fn as_they_are(&self, cx: &App) -> Vec<LastPane> {
        self.waiting.with(self.panes.values().rev().filter_map(|pane| pane.read(cx).as_it_is(cx)))
    }
}

impl LastDocument {
    pub(super) fn of(key: &DocumentKey, kept: bool, address: Option<&Url>) -> Option<Self> {
        Some(match key {
            DocumentKey::File { path } => Self::File { path: path.as_str().into(), kept },
            DocumentKey::Page { .. } => return Self::page(address?.clone()),
            DocumentKey::Pull { number } => Self::Pull { number: *number },
            DocumentKey::SideChat { thread } => Self::SideChat { thread: thread.to_string() },
            DocumentKey::Terminal { .. } | DocumentKey::Diff { .. } | DocumentKey::NewPull { .. } => return None,
        })
    }

    pub(super) fn document(self, folder: &Folder, cx: &mut App) -> Option<(DocumentKey, bool)> {
        Some(match self {
            Self::File { path, kept } => (DocumentKey::file(FilePath::new(folder, &path)), kept),
            Self::Page { address } => (page::back_at(&address, cx)?, true),
            Self::Pull { number } => (DocumentKey::Pull { number }, true),
            Self::SideChat { thread } => (DocumentKey::SideChat { thread: thread.into() }, true),
        })
    }
}

/// Choose by last use, then put those that fit back in strip order.
pub(super) fn snapshot<Id: Eq>(
    folder: &Folder,
    open: bool,
    recent: impl Iterator<Item = (Id, LastDocument)>,
    order: impl Iterator<Item = Id>,
) -> Option<LastPane> {
    let mut recent: Vec<_> = recent.take(MOST_TABS).enumerate().collect();
    let mut tabs = Vec::new();
    let mut active = 0;
    for id in order {
        if let Some(at) = recent.iter().position(|(_, (key, _))| *key == id) {
            let (rank, (_, tab)) = recent.swap_remove(at);
            if rank == 0 {
                active = tabs.len();
            }
            tabs.push(tab);
        }
    }
    (open || !tabs.is_empty()).then(|| LastPane { folder: folder.path().into(), open, tabs, active })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::DiffOf;

    #[test]
    fn the_last_document_that_can_return_is_shown_in_its_place() {
        let folder = Folder::new("/w", None);
        let keys = [
            DocumentKey::Terminal { id: "sh".into() },
            DocumentKey::Pull { number: 12 },
            DocumentKey::Diff { of: DiffOf::All { staged: false } },
            DocumentKey::Page { id: "one".into() },
            DocumentKey::NewPull { branch: "main".into() },
            DocumentKey::file(FilePath::new(&folder, "/w/src/a.rs")),
            DocumentKey::Page { id: "blank".into() },
            DocumentKey::SideChat { thread: "s1".into() },
        ];
        let address = Url::parse("http://a:b@localhost:3000/index?q=one#two").unwrap();
        let recent = keys.iter().enumerate().filter_map(|(i, key)| Some((i, LastDocument::of(key, false, (i == 3).then_some(&address))?)));
        let groups = [vec![5, 2, 6], vec![0, 1, 4, 3, 7]];
        let pane = snapshot(&folder, false, recent, groups.into_iter().flatten()).unwrap();
        let tabs = vec![
            LastDocument::File { path: "src/a.rs".into(), kept: false },
            LastDocument::Pull { number: 12 },
            LastDocument::Page { address: "http://localhost:3000/index?q=one#two".into() },
            LastDocument::SideChat { thread: "s1".into() },
        ];
        assert_eq!(pane, LastPane { folder: "/w".into(), open: false, tabs, active: 1 });
        let empty = |open| snapshot(&folder, open, std::iter::empty(), 0..0);
        assert!(empty(false).is_none() && empty(true).unwrap().tabs.is_empty());
    }

    #[test]
    fn the_last_forty_win_without_changing_the_order() {
        let recent = (1..=42).rev().map(|number| (number, LastDocument::Pull { number }));
        let pane = snapshot(&Folder::new("/w", None), true, recent, 1..=42).unwrap();
        assert_eq!((pane.tabs.len(), pane.active), (40, 39));
        assert_eq!(pane.tabs[0], LastDocument::Pull { number: 3 });
        let visited = (1..=42).rev().map(|i| LastPane { folder: format!("/w/{i}"), ..pane.clone() });
        let panes = Waiting::default().with(visited);
        assert_eq!(panes.len(), 40);
        assert_eq!(panes[39].folder, "/w/3");
    }
}
