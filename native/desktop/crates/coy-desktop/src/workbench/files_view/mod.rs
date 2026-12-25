//! The files of the folder in the side panel: a tree whose folders are listed when they are opened, with what Git says of each file. It goes along
//! with the disk, and what was at the top of the view stays there while files come and go above it.
//!
//! What decides is without a window: the rows in `tree.rs`, the marks of Git in `marks.rs`, and which names can be given in `names.rs`. `rows.rs` draws, and `acts.rs` does what a person asks for.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::InputState;
use gpui_kit::*;

use super::became::Became;
use super::document::DocumentKey;
use super::folder::{FilePath, Folder};
use super::fs::{Answer, Disk, Entry, Trouble};
use super::side::{AnySideView, LINE as ROW, SideView};
use super::{BenchPrefs, watch};
use crate::connection::Core;

mod acts;
mod marks;
mod names;
mod rows;
mod tree;
mod typing;

use marks::Marks;
use tree::{Listing, Tree, Way};

/// How long after a file was made or opened the tree still goes to it.
const ARRIVES: Duration = Duration::from_secs(3);
/// How long a folder waits for Git to say what it ignores in it.
const PATIENCE: Duration = Duration::from_millis(300);
/// How many marks are looked up before the interface has its turn again.
const MARKS_AT_ONCE: usize = 500;

pub fn make(folder: &Folder, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnySideView {
    AnySideView::new(cx.new(|cx| FilesView::new(folder.clone(), core, window, cx)))
}

/// What the core said of a folder.
struct Told {
    entries: Arc<Vec<Entry>>,
    /// The names that Git ignores.
    ignored: Arc<HashSet<String>>,
}

/// The field for a new name.
struct Naming {
    /// What gets another name; without one something new is made.
    of: Option<FilePath>,
    /// Where it lies.
    folder: FilePath,
    is_folder: bool,
    name: Entity<InputState>,
    problem: Option<&'static str>,
    _hears: [Subscription; 2],
}

struct FilesView {
    folder: Folder,
    core: Option<Core>,
    focus: FocusHandle,
    tree: Tree,
    /// As the core told it, to be sifted anew when other files are to be shown.
    told: HashMap<FilePath, Told>,
    /// The questions that are on their way. A new one for the same folder drops the one before with its answer.
    reading: HashMap<FilePath, Task<()>>,
    /// These changed while they were asked for.
    list_after: HashSet<FilePath>,
    sifting: Option<Task<()>>,
    /// Asks anew what is ignored in the folders that can be seen.
    asking: Option<Task<()>>,
    /// Something changed meanwhile.
    ask_after: bool,
    all: bool,
    marks: Marks,
    marking: Option<Task<()>>,
    /// The row that the keys go from.
    selected: Option<FilePath>,
    /// The file that the work pane shows.
    shown: Option<FilePath>,
    /// A file that is on its way into view, and since when.
    revealing: Option<(FilePath, Instant)>,
    naming: Option<Naming>,
    /// The change that is under way, one after another.
    acting: Option<Task<()>>,
    /// What did not work, and what the system said to it.
    trouble: Option<(SharedString, Option<SharedString>)>,
    /// The folder that something is held over.
    target: Option<(FilePath, Instant)>,
    opening: Option<Task<()>>,
    /// What was typed to find a name, the part that is still composed, and when.
    typed: String,
    composed: String,
    typed_at: Option<Instant>,
    scroll: UniformListScrollHandle,
    /// While it is shown.
    watch: Option<[Subscription; 3]>,
    held: Option<(Entity<watch::Files>, Entity<watch::Repository>)>,
}

impl FilesView {
    fn new(folder: Folder, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> FilesView {
        cx.observe_global_in::<super::Benches>(window, |this, _, cx| this.look_at_pane(cx)).detach();
        FilesView {
            tree: Tree::new(folder.clone()),
            folder,
            core,
            focus: cx.focus_handle(),
            told: HashMap::new(),
            reading: HashMap::new(),
            list_after: HashSet::new(),
            sifting: None,
            asking: None,
            ask_after: false,
            all: BenchPrefs::get(cx).hidden_files,
            marks: Marks::default(),
            marking: None,
            selected: None,
            shown: None,
            revealing: None,
            naming: None,
            acting: None,
            trouble: None,
            target: None,
            opening: None,
            typed: String::new(),
            composed: String::new(),
            typed_at: None,
            scroll: UniformListScrollHandle::new(),
            watch: None,
            held: None,
        }
    }

    fn disk(&self) -> Option<Disk> {
        Some(Disk::new(self.core.clone()?, self.folder.clone()))
    }

    // -- What is in the folders ------------------------------------------------------------------------------------------------------

    /// Asks for what is in a folder.
    fn list(&mut self, folder: &FilePath, cx: &mut Context<Self>) {
        self.read_folder(folder, true, cx);
    }

    /// Unless it is `anew`, Git is asked about the names alone that were not there before: when a rule changes, it is asked about all of them
    /// (`ask_ignored`), and in a large folder in which a program writes that would keep the core busy.
    fn read_folder(&mut self, folder: &FilePath, anew: bool, cx: &mut Context<Self>) {
        let Some(disk) = self.disk() else { return };
        let (list, of) = (disk.list(folder), folder.clone());
        let known = self.told.get(folder).filter(|_| !anew).map(|told| told.entries.clone());
        let task = cx.spawn(async move |this, cx| {
            let told = match list.await {
                Ok(entries) => {
                    let entries = Arc::new(entries);
                    let (there, of_git) = (entries.clone(), of.clone());
                    let mut asking = cx.background_spawn(async move {
                        let asked = new_names(&there, known.as_deref());
                        let ignored = disk.ignored(&of_git, asked.iter().cloned().collect()).await;
                        (asked, ignored)
                    });
                    // Before it is known what is ignored, all that a build made would be seen for a moment. A large folder is not held back for it.
                    let (asked, ignored) = tokio::select! {
                        answer = &mut asking => answer,
                        () = cx.background_executor().timer(PATIENCE) => {
                            let _ = this.update(cx, |this, cx| {
                                let ignored = this.told.get(&of).map(|told| told.ignored.clone()).unwrap_or_default();
                                this.hear(of.clone(), Ok(Told { entries: entries.clone(), ignored }), cx);
                            });
                            asking.await
                        }
                    };
                    match ignored {
                        Err(trouble @ (Trouble::Unreachable | Trouble::Busy)) => Err(trouble),
                        ignored => Ok((entries, asked, ignored.unwrap_or_default())),
                    }
                }
                Err(trouble) => Err(trouble),
            };
            let _ = this.update(cx, |this, cx| {
                this.reading.remove(&of);
                let again = this.list_after.remove(&of);
                let told = told.map(|(entries, asked, ignored)| {
                    let ignored = Arc::new(merged(this.told.get(&of).map(|told| &*told.ignored), &asked, ignored));
                    Told { entries, ignored }
                });
                this.hear(of.clone(), told, cx);
                if again {
                    this.read_folder(&of, false, cx);
                }
            });
        });
        self.list_after.remove(folder);
        self.reading.insert(folder.clone(), task);
    }

    /// Something in the folder changed. An answer that is on its way is waited for, and it is asked once more after it: if each change began anew, a
    /// large folder in which a program writes all the time would never be listed.
    fn list_again(&mut self, folder: &FilePath, cx: &mut Context<Self>) {
        if self.reading.contains_key(folder) {
            self.list_after.insert(folder.clone());
        } else {
            self.read_folder(folder, false, cx);
        }
    }

    fn hear(&mut self, folder: FilePath, told: Answer<Told>, cx: &mut Context<Self>) {
        match told {
            Ok(told) => {
                let same = |known: &Told| known.entries == told.entries && known.ignored == told.ignored;
                if self.tree.is_listed(&folder) && self.told.get(&folder).is_some_and(same) {
                    return self.go_on(cx);
                }
                self.told.insert(folder.clone(), told);
                self.sift(vec![folder], cx);
            }
            // The list of before can still be read while there is no connection.
            Err(Trouble::Unreachable | Trouble::Busy) if self.tree.is_listed(&folder) => {}
            Err(trouble) => {
                self.told.remove(&folder);
                self.changed(cx, |tree| tree.fail(folder, trouble));
            }
        }
    }

    /// Makes the rows of some folders of what the core told, beside the interface.
    fn sift(&mut self, folders: Vec<FilePath>, cx: &mut Context<Self>) {
        let all = self.all;
        let told = |folder: FilePath| self.told.get(&folder).map(|told| (told.entries.clone(), told.ignored.clone(), folder.clone()));
        let work: Vec<_> = folders.into_iter().filter_map(told).collect();
        let sifted = cx.background_spawn(async move {
            let sift = |(entries, ignored, folder): (Arc<Vec<Entry>>, Arc<HashSet<String>>, FilePath)| {
                let listing = Arc::new(Listing::of(&entries, folder.as_str(), &ignored, all));
                (folder, entries, ignored, listing)
            };
            work.into_iter().map(sift).collect::<Vec<_>>()
        });
        let before = self.sifting.take();
        self.sifting = Some(cx.spawn(async move |this, cx| {
            // One after another, so that none is lost when the next begins.
            if let Some(before) = before {
                before.await;
            }
            let sifted = sifted.await;
            let _ = this.update(cx, |this, cx| {
                // What was told anew meanwhile, or is to be shown in another way, has its own turn.
                let holds = |(folder, entries, ignored, _): &(FilePath, Arc<Vec<Entry>>, Arc<HashSet<String>>, _)| {
                    let is_it = |told: &Told| Arc::ptr_eq(&told.entries, entries) && Arc::ptr_eq(&told.ignored, ignored);
                    this.all == all && this.told.get(folder).is_some_and(is_it)
                };
                let sifted: Vec<_> = sifted.into_iter().filter(holds).collect();
                this.changed(cx, |tree| sifted.into_iter().for_each(|(folder, _, _, listing)| tree.list(folder, listing)));
            });
        }));
    }

    /// Changes the rows, and keeps the one at the top of the view and the one that is chosen where they are.
    fn changed(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Tree)) {
        let handle = self.scroll.0.borrow().base_handle.clone();
        let top = (-f32::from(handle.offset().y) / ROW).max(0.);
        // One of the first that are seen is still there, most of the time.
        let anchors: Vec<_> = (top as usize..).take(40).filter_map(|at| Some((at, self.tree.row(at)?.path()?.clone()))).collect();
        let chosen = self.selected.as_ref().and_then(|path| self.tree.find(path));
        change(&mut self.tree);
        if top >= 1.
            && let Some((was, is)) = anchors.into_iter().find_map(|(was, path)| Some((was, self.tree.find(&path)?)))
            && was != is
        {
            handle.set_offset(point(handle.offset().x, handle.offset().y + px((was as f32 - is as f32) * ROW)));
        }
        // Another takes the place of a file that is gone.
        if let (Some(at), Some(path)) = (chosen, &self.selected)
            && self.tree.find(path).is_none()
        {
            self.selected = self.tree.step(at, 0).and_then(|at| self.tree.row(at)?.path().cloned());
        }
        self.go_on(cx);
        cx.notify();
    }

    /// Opens or closes a folder. One that is opened is always asked for anew, since nobody looked at it while it was closed.
    fn set_open(&mut self, folder: &FilePath, open: bool, cx: &mut Context<Self>) {
        self.tree.set_open(folder, open);
        if open {
            let below: Vec<_> = self.tree.seen().filter(|path| *path == folder || path.is_within(folder)).cloned().collect();
            below.iter().filter(|path| *path != folder).for_each(|path| self.list(path, cx));
            self.list(folder, cx);
        }
        cx.notify();
    }

    /// Asks for all that can be seen.
    fn list_seen(&mut self, cx: &mut Context<Self>) {
        let mut folders: Vec<_> = self.tree.seen().cloned().collect();
        let top = self.tree.top();
        if !folders.contains(&top) {
            folders.push(top);
        }
        folders.iter().for_each(|folder| self.list(folder, cx));
    }

    fn hear_change(&mut self, change: &watch::Change, cx: &mut Context<Self>) {
        let watch::Change::Files(changed) = change else { return self.list_seen(cx) };
        self.tree.stale_after(changed).iter().for_each(|folder| self.list_again(folder, cx));
        // It holds for all that is below it.
        if changed.iter().any(|path| path.name() == ".gitignore") {
            self.ask_ignored(cx);
        }
    }

    fn show_all(&mut self, all: bool, cx: &mut Context<Self>) {
        self.all = all;
        BenchPrefs::update(cx, |prefs| prefs.hidden_files = all);
        self.sift(self.told.keys().cloned().collect(), cx);
        cx.notify();
    }

    // -- What Git says ---------------------------------------------------------------------------------------------------------------

    fn hear_git(&mut self, repository: &Entity<watch::Repository>, cx: &mut Context<Self>) {
        let status = match repository.read(cx).known() {
            watch::Known::Status(status) => Some(status.clone()),
            watch::Known::Reading => return,
            _ => None,
        };
        let (repository, folder) = (repository.clone(), self.folder.clone());
        self.marking = Some(cx.spawn(async move |this, cx| {
            let mut files = Vec::new();
            // The entity alone knows how the folder names what Git names.
            for part in status.iter().flat_map(|status| status.files.chunks(MARKS_AT_ONCE)) {
                files.extend(cx.update(|cx| part.iter().map(|file| (repository.read(cx).path(&file.path), Became::of_whole(file))).collect::<Vec<_>>()));
                cx.background_executor().timer(Duration::from_millis(1)).await;
            }
            let marks = cx.background_spawn(async move { Marks::of(&folder, files) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.marks != marks {
                    this.marks = marks;
                    cx.notify();
                }
            });
        }));
    }

    /// Asks once more what is ignored in the folders that can be seen. One question is under way at a time, and the next one waits for some
    /// times as long as the last one took.
    fn ask_ignored(&mut self, cx: &mut Context<Self>) {
        const RESTS: u32 = 4;
        if self.asking.is_some() {
            self.ask_after = true;
            return;
        }
        let Some(disk) = self.disk() else { return };
        let known = |folder: &FilePath| self.told.get(folder).map(|told| (folder.clone(), told.entries.clone()));
        let asked: Vec<_> = self.tree.seen().filter_map(known).collect();
        if asked.is_empty() {
            return;
        }
        self.asking = Some(cx.spawn(async move |this, cx| {
            let began = Instant::now();
            let asking = cx.background_spawn(async move {
                let mut told = Vec::new();
                for (folder, entries) in asked {
                    let asked = new_names(&entries, None);
                    if let Ok(ignored) = disk.ignored(&folder, asked.iter().cloned().collect()).await {
                        told.push((folder, asked, ignored));
                    }
                }
                told
            });
            let told = asking.await;
            let _ = this.update(cx, |this, cx| {
                let mut other = Vec::new();
                for (folder, asked, ignored) in told {
                    let Some(known) = this.told.get_mut(&folder) else { continue };
                    // It may have been listed since, and what came to be there meanwhile has its own answer.
                    let ignored = merged(Some(&known.ignored), &asked, ignored);
                    if *known.ignored != ignored {
                        known.ignored = Arc::new(ignored);
                        other.push(folder);
                    }
                }
                if !other.is_empty() {
                    this.sift(other, cx);
                }
            });
            cx.background_executor().timer(began.elapsed() * RESTS).await;
            let _ = this.update(cx, |this, cx| {
                this.asking = None;
                if std::mem::take(&mut this.ask_after) {
                    this.ask_ignored(cx);
                }
            });
        }));
    }

    // -- What is looked at -----------------------------------------------------------------------------------------------------------

    /// The work pane shows another file, which is marked and comes into view.
    fn look_at_pane(&mut self, cx: &mut Context<Self>) {
        let here = super::here(cx).is_some_and(|here| here.id() == self.folder.id());
        let shown = match super::shown_document(cx) {
            Some(DocumentKey::File { path }) if here => Some(path),
            _ => None,
        };
        if self.shown != shown {
            self.shown.clone_from(&shown);
            if let Some(path) = shown {
                self.selected = Some(path.clone());
                self.revealing = Some((path, Instant::now()));
                self.go_on(cx);
            }
            cx.notify();
        }
    }

    /// The next step to a file that is on its way into view.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        let Some((path, since)) = &self.revealing else { return };
        match self.tree.reveal(path) {
            Way::At(at) => {
                self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
                self.revealing = None;
            }
            // It is asked for once. When it is there this goes on.
            Way::List(folder) if self.watch.is_some() => {
                if !self.reading.contains_key(&folder) && !self.told.contains_key(&folder) {
                    self.list(&folder, cx);
                }
            }
            Way::List(_) => {}
            // It may have come to be there a moment ago, and the list with it is still to come. Later on nobody waits for it any more.
            Way::None if since.elapsed() < ARRIVES => {}
            Way::None => self.revealing = None,
        }
    }

    fn select(&mut self, path: FilePath, cx: &mut Context<Self>) {
        self.selected = Some(path);
        cx.notify();
    }
}

/// The names that Git is asked about: those that were not there before.
fn new_names(entries: &[Entry], before: Option<&Vec<Entry>>) -> HashSet<String> {
    let before: HashSet<&str> = before.into_iter().flatten().map(|entry| entry.name.as_str()).collect();
    entries.iter().map(|entry| &entry.name).filter(|name| *name != ".git" && !before.contains(name.as_str())).cloned().collect()
}

/// What is ignored when Git has said it of the names `asked`. Of the others it stays as it was.
fn merged(before: Option<&HashSet<String>>, asked: &HashSet<String>, mut ignored: HashSet<String>) -> HashSet<String> {
    ignored.extend(before.into_iter().flatten().filter(|name| !asked.contains(*name)).cloned());
    ignored
}

impl Focusable for FilesView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SideView for FilesView {
    fn shown(&mut self, shown: bool, _: &mut Window, cx: &mut Context<Self>) {
        if !shown {
            (self.watch, self.held) = (None, None);
            // What was asked for is asked for again when it is seen.
            self.reading.clear();
            self.list_after.clear();
            (self.asking, self.ask_after) = (None, false);
            return;
        }
        let (files, repository) = (watch::files(&self.folder, cx), watch::repository(&self.folder, cx));
        self.watch = Some([
            cx.subscribe(&files, |this, _, change: &watch::Change, cx| this.hear_change(change, cx)),
            cx.observe(&repository, |this, repository, cx| this.hear_git(&repository, cx)),
            // It is asked after a line in `info/exclude` or in a `.gitignore` above this folder too, and after a file that it follows from now on.
            cx.subscribe(&repository, |this, _, _: &watch::Asked, cx| this.ask_ignored(cx)),
        ]);
        self.hear_git(&repository, cx);
        self.held = Some((files, repository));
        self.look_at_pane(cx);
        self.list_seen(cx);
    }

    fn set_core(&mut self, core: Option<Core>, _: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        if self.watch.is_some() {
            self.list_seen(cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn git_is_asked_about_what_is_new_and_the_rest_stays_as_it_was() {
        let entries = |names: &[&str]| -> Vec<Entry> { names.iter().map(|name| Entry { name: (*name).into(), is_folder: false, is_link: false }).collect() };
        let set = |names: &[&str]| -> HashSet<String> { names.iter().map(|name| (*name).to_owned()).collect() };
        let before = entries(&[".git", "a.log", "b"]);
        assert_eq!(new_names(&before, None), set(&["a.log", "b"]), "the folder of Git itself is nobody's file");
        let asked = new_names(&entries(&["a.log", "b", "c.log"]), Some(&before));
        assert_eq!(asked, set(&["c.log"]));
        assert_eq!(merged(Some(&set(&["a.log"])), &asked, set(&["c.log"])), set(&["a.log", "c.log"]));
        assert_eq!(merged(Some(&set(&["a.log"])), &set(&["a.log", "b"]), set(&["b"])), set(&["b"]), "a rule went, and another came");
    }
}
