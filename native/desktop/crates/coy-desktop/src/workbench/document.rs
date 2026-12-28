//! A document of the work pane: what each one can be asked, by what name it is opened, and how it is closed. A part of the workbench
//! implements [`Document`] for its view; the frame holds it as an [`AnyDocument`] and never knows what is inside.

use std::rc::Rc;

use gpui_kit::component::Icon;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::*;

use super::changes_view::model::ThisStash;
use super::folder::FilePath;
use crate::confirm::{Choice, Question};
use crate::connection::Core;

/// What a document is, and the name by which it is found again: opening a key that is open shows that tab.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DocumentKey {
    File {
        path: FilePath,
    },
    Diff {
        of: DiffOf,
    },
    /// `id` is the terminal's own, whatever its part takes for one.
    Terminal {
        id: SharedString,
    },
    /// `id` is the tab's own, for a page goes from address to address, and two tabs may show the same one.
    Page {
        id: SharedString,
    },
    /// A pull request of the folder's repository.
    Pull {
        number: u64,
    },
    /// The form for a new one, of the branch that it is for.
    NewPull {
        branch: SharedString,
    },
    /// The chat beside a conversation. The pane is the folder's, and this is of one of its sessions.
    SideChat {
        thread: SharedString,
    },
}

/// What a diff compares.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiffOf {
    /// One file: what is staged of it, or what is not.
    File {
        path: FilePath,
        staged: bool,
    },
    /// Every file: what is staged, or what is not.
    All {
        staged: bool,
    },
    Commit {
        hash: SharedString,
    },
    Stash {
        stash: ThisStash,
    },
    /// What a turn of a session changed in files, by the checkpoint that the turn's end names.
    Turn {
        thread: SharedString,
        checkpoint: SharedString,
    },
    /// What a pull request changes in one file, as GitHub has it.
    Pull {
        file: PullFile,
    },
}

/// A file of a pull request.
#[derive(Clone, Debug)]
pub struct PullFile {
    /// The repository on GitHub, as `owner/name`, and where that is: the folder may have another remote later.
    pub repo: SharedString,
    pub host: SharedString,
    pub number: u64,
    /// From the root of the repository on.
    pub name: SharedString,
    /// On which page of GitHub's list it was. It is the same file on another one.
    pub page: usize,
}

impl PartialEq for PullFile {
    fn eq(&self, other: &PullFile) -> bool {
        (self.number, &self.name, &self.repo, &self.host) == (other.number, &other.name, &other.repo, &other.host)
    }
}

impl Eq for PullFile {}

impl std::hash::Hash for PullFile {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (self.number, &self.name, &self.repo, &self.host).hash(state);
    }
}

impl DocumentKey {
    pub fn file(path: FilePath) -> DocumentKey {
        DocumentKey::File { path }
    }

    /// The file it is about, if it is about one.
    pub fn path(&self) -> Option<&FilePath> {
        match self {
            DocumentKey::File { path } | DocumentKey::Diff { of: DiffOf::File { path, .. } } => Some(path),
            _ => None,
        }
    }

    /// Its key once `from` is called `to`; `None` when that does not touch it.
    pub(super) fn renamed(&self, from: &FilePath, to: &FilePath) -> Option<DocumentKey> {
        let path = self.path()?.renamed(from, to)?;
        Some(match self {
            DocumentKey::Diff { of: DiffOf::File { staged, .. } } => DocumentKey::Diff { of: DiffOf::File { path, staged: *staged } },
            _ => DocumentKey::File { path },
        })
    }
}

/// A place in a document. Lines and columns count from 1.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spot {
    /// Which file, in a document that has several.
    pub file: Option<FilePath>,
    pub line: usize,
    pub column: usize,
}

impl Spot {
    pub fn line(line: usize) -> Spot {
        Spot { file: None, line: line.max(1), column: 1 }
    }

    pub fn file(path: FilePath) -> Spot {
        Spot { file: Some(path), ..Spot::line(1) }
    }
}

/// What to open, and how. [`Open::glance`] and [`Open::keep`] make the two usual ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub key: DocumentKey,
    pub at: Option<Spot>,
    /// It gets a tab of its own. Else it stands in the one preview tab, whose document it replaces, until something keeps it: an edit, a
    /// double click on the tab, or a second opening.
    pub keep: bool,
    /// In another group beside the one that was used last.
    pub beside: bool,
    /// The keys go to it. Else they stay where they are.
    pub focus: bool,
}

impl Open {
    /// To look at: a click in a list, whose arrows go on to the next.
    pub fn glance(key: DocumentKey) -> Open {
        Open { key, at: None, keep: false, beside: false, focus: false }
    }

    /// To work in: a double click, Enter.
    pub fn keep(key: DocumentKey) -> Open {
        Open { key, at: None, keep: true, beside: false, focus: true }
    }

    pub fn at(self, at: impl Into<Option<Spot>>) -> Open {
        Open { at: at.into(), ..self }
    }

    pub fn beside(self) -> Open {
        Open { beside: true, ..self }
    }

    pub fn focus(self, focus: bool) -> Open {
        Open { focus, ..self }
    }
}

/// A mark on a tab beside its title. That a document has something unsaved is [`Document::unsaved`], and outranks these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Something came of it while nobody looked.
    News,
    /// The same, and it went wrong. Of a terminal also that its last command did, until the next one begins.
    Failed,
}

/// Whether a document can go. It says so and changes nothing: the frame asks what is to be asked, closes the tab, and calls
/// [`Document::closed`]. The same is gone through for every document when the window closes, where one that stays keeps the window.
pub enum Closing {
    Now,
    /// It stays, and has said why itself (a file that could not be saved).
    Stay,
    /// The shared question, and what follows from the way that the person chose. Cancel leaves the document open.
    Ask(Choice, Answer),
    /// It is not known yet. [`Closing::later`] makes it.
    Later(Box<Task<Closing>>),
}

/// What follows from an answer, by the place of its button.
pub type Answer = Box<dyn FnOnce(usize, &mut Window, &mut App) -> Closing>;

impl Closing {
    /// The answer has to be looked for: in the core, or by saving first.
    pub fn later(task: Task<Closing>) -> Closing {
        Closing::Later(Box::new(task))
    }

    /// A question with one way to go ahead, which closes it.
    pub fn ask(question: Question) -> Closing {
        let Question { title, about, confirm, look } = question;
        Closing::Ask(Choice { title, about, more: None, ways: vec![(confirm, look)] }, Box::new(|_, _, _| Closing::Now))
    }
}

/// What a document tells the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentEvent {
    /// What its tab shows is another now: the title, the icon, the mark, `unsaved`.
    Changed,
    /// The person works in it, so a preview gets a tab of its own.
    Kept,
    /// It wants to be closed. It is asked as by a press on its cross.
    Close,
}

/// The view of a document. Every method but the first two has an answer that will do.
///
/// What it shows is only there while [`Document::shown`] says so: a document that is behind another tab, in a pane that is hidden or
/// in the folder of another session ends its watches and timers, and reads anew when it is shown again. It is told so once after it was
/// made, before it is drawn.
pub trait Document: Render + Focusable + EventEmitter<DocumentEvent> + Sized {
    fn title(&self, cx: &App) -> SharedString;

    fn icon(&self, cx: &App) -> Icon;

    /// What stands in the place of the icon while there is something that is none: a page's own picture, the mark that it loads. It is 15 px
    /// wide as the icon is.
    fn sign(&self, _cx: &App) -> Option<AnyElement> {
        None
    }

    /// What the pointer over the tab says; the title when there is nothing more to say.
    fn tooltip(&self, _cx: &App) -> Option<SharedString> {
        None
    }

    fn unsaved(&self, _cx: &App) -> bool {
        false
    }

    /// The same, asked for where something would be lost: the text is looked at anew, for a syllable that is being composed has told nothing yet.
    fn holds_changes(&self, cx: &App) -> bool {
        self.unsaved(cx)
    }

    /// Saves what is unsaved, when that needs no question. The answer is whether nothing is left that is not saved.
    fn save_now(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Task<bool> {
        Task::ready(true)
    }

    fn mark(&self, _cx: &App) -> Option<Mark> {
        None
    }

    /// Adds what can be done with it to the menu of its tab, above what the frame offers.
    fn menu(&mut self, menu: PopupMenu, _window: &mut Window, _cx: &mut Context<Self>) -> PopupMenu {
        menu
    }

    fn closing(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Closing {
        Closing::Now
    }

    /// It goes: what it holds in the core ends now.
    fn closed(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    fn shown(&mut self, _shown: bool, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// The connection to the core, `None` while there is none. It is given one when it is made, too.
    fn set_core(&mut self, _core: Option<Core>, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// It was asked for again while it is open: it goes to the place.
    fn reopened(&mut self, _at: Option<Spot>, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// The file it is about is called something else now ([`super::renamed`]).
    fn renamed(&mut self, _key: &DocumentKey, _window: &mut Window, _cx: &mut Context<Self>) {}
}

/// A document of any kind.
#[derive(Clone)]
pub struct AnyDocument(Rc<dyn Handle>);

impl AnyDocument {
    pub fn new<D: Document>(document: Entity<D>) -> AnyDocument {
        AnyDocument(Rc::new(document))
    }
}

impl std::ops::Deref for AnyDocument {
    type Target = dyn Handle;
    fn deref(&self) -> &(dyn Handle + 'static) {
        self.0.as_ref()
    }
}

/// Takes what a document tells.
pub type Hear = dyn Fn(DocumentEvent, &mut Window, &mut App);

/// [`Document`] behind an entity.
pub trait Handle {
    fn view(&self) -> AnyView;
    fn focus_handle(&self, cx: &App) -> FocusHandle;
    fn title(&self, cx: &App) -> SharedString;
    fn icon(&self, cx: &App) -> Icon;
    fn sign(&self, cx: &App) -> Option<AnyElement>;
    fn tooltip(&self, cx: &App) -> Option<SharedString>;
    fn unsaved(&self, cx: &App) -> bool;
    fn holds_changes(&self, cx: &App) -> bool;
    fn save_now(&self, window: &mut Window, cx: &mut App) -> Task<bool>;
    fn mark(&self, cx: &App) -> Option<Mark>;
    fn menu(&self, menu: PopupMenu, window: &mut Window, cx: &mut App) -> PopupMenu;
    fn closing(&self, window: &mut Window, cx: &mut App) -> Closing;
    fn closed(&self, window: &mut Window, cx: &mut App);
    fn shown(&self, shown: bool, window: &mut Window, cx: &mut App);
    fn set_core(&self, core: Option<Core>, window: &mut Window, cx: &mut App);
    fn reopened(&self, at: Option<Spot>, window: &mut Window, cx: &mut App);
    fn renamed(&self, key: &DocumentKey, window: &mut Window, cx: &mut App);
    /// Hears what it tells for as long as the subscription is kept.
    fn follow(&self, hear: Box<Hear>, window: &mut Window, cx: &mut App) -> Subscription;
}

impl<D: Document> Handle for Entity<D> {
    fn view(&self) -> AnyView {
        self.clone().into()
    }
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.read(cx).focus_handle(cx)
    }
    fn title(&self, cx: &App) -> SharedString {
        self.read(cx).title(cx)
    }
    fn icon(&self, cx: &App) -> Icon {
        self.read(cx).icon(cx)
    }
    fn sign(&self, cx: &App) -> Option<AnyElement> {
        self.read(cx).sign(cx)
    }
    fn tooltip(&self, cx: &App) -> Option<SharedString> {
        self.read(cx).tooltip(cx)
    }
    fn unsaved(&self, cx: &App) -> bool {
        self.read(cx).unsaved(cx)
    }
    fn holds_changes(&self, cx: &App) -> bool {
        self.read(cx).holds_changes(cx)
    }
    fn save_now(&self, window: &mut Window, cx: &mut App) -> Task<bool> {
        self.update(cx, |document, cx| document.save_now(window, cx))
    }
    fn mark(&self, cx: &App) -> Option<Mark> {
        self.read(cx).mark(cx)
    }
    fn menu(&self, menu: PopupMenu, window: &mut Window, cx: &mut App) -> PopupMenu {
        self.update(cx, |document, cx| document.menu(menu, window, cx))
    }
    fn closing(&self, window: &mut Window, cx: &mut App) -> Closing {
        self.update(cx, |document, cx| document.closing(window, cx))
    }
    fn closed(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |document, cx| document.closed(window, cx))
    }
    fn shown(&self, shown: bool, window: &mut Window, cx: &mut App) {
        self.update(cx, |document, cx| document.shown(shown, window, cx))
    }
    fn set_core(&self, core: Option<Core>, window: &mut Window, cx: &mut App) {
        self.update(cx, |document, cx| document.set_core(core, window, cx))
    }
    fn reopened(&self, at: Option<Spot>, window: &mut Window, cx: &mut App) {
        self.update(cx, |document, cx| document.reopened(at, window, cx))
    }
    fn renamed(&self, key: &DocumentKey, window: &mut Window, cx: &mut App) {
        self.update(cx, |document, cx| document.renamed(key, window, cx))
    }
    fn follow(&self, hear: Box<Hear>, window: &mut Window, cx: &mut App) -> Subscription {
        window.subscribe(self, cx, move |_, event: &DocumentEvent, window, cx| hear(*event, window, cx))
    }
}

#[cfg(test)]
mod tests {
    // GPUI has a `test` of its own among the names that come with `super::*`.
    use std::prelude::v1::test;

    use super::*;
    use crate::workbench::folder::Folder;

    #[test]
    fn a_file_that_is_renamed_takes_its_documents_along() {
        let folder = Folder::new("/w/demo", None);
        let path = |path: &str| FilePath::new(&folder, path);
        let (from, to) = (path("src"), path("lib"));
        let file = DocumentKey::file(path("src/a.rs"));
        assert_eq!(file.renamed(&from, &to), Some(DocumentKey::file(path("lib/a.rs"))));
        let diff = |file: &str, staged| DocumentKey::Diff { of: DiffOf::File { path: path(file), staged } };
        assert_eq!(diff("src/a.rs", true).renamed(&from, &to), Some(diff("lib/a.rs", true)));
        assert_eq!(DocumentKey::file(path("b.rs")).renamed(&from, &to), None);
        assert_eq!(DocumentKey::Terminal { id: "src".into() }.renamed(&from, &to), None, "it has no path");
        assert_eq!(DocumentKey::Diff { of: DiffOf::All { staged: false } }.path(), None);
    }

    #[test]
    fn a_document_is_found_by_its_key() {
        let folder = Folder::new("/w/demo", None);
        let open: std::collections::HashSet<DocumentKey> = [DocumentKey::file(FilePath::new(&folder, "/w/demo/a.rs"))].into();
        assert!(open.contains(&DocumentKey::file(FilePath::new(&folder, "./a.rs"))));
        assert!(!open.contains(&DocumentKey::Diff { of: DiffOf::File { path: FilePath::new(&folder, "a.rs"), staged: false } }));
        // A commit put another file before it, so it is on the next page of GitHub's list.
        let of = |repo: &'static str, number, page| {
            let (repo, host) = (repo.into(), "github.com".into());
            DocumentKey::Diff { of: DiffOf::Pull { file: PullFile { repo, host, number, name: "a.rs".into(), page } } }
        };
        let open: std::collections::HashSet<DocumentKey> = [of("o/n", 7, 1)].into();
        assert!(open.contains(&of("o/n", 7, 2)) && !open.contains(&of("o/n", 8, 1)) && !open.contains(&of("o/m", 7, 1)));
    }
}
