//! The files of the folder in the side panel: a tree whose folders are listed when they are opened, with what Git says of each file. It goes along
//! with the disk, and what was at the top of the view stays there while files come and go above it.
//!
//! What decides is without a window: the rows in `tree.rs`, what Git ignores in `ignored.rs`, its marks in `marks.rs`, and which names can be given
//! in `names.rs`. `rows.rs` draws, and `acts.rs` does what a person asks for.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::InputState;
use gpui_kit::*;

use super::became::Became;
use super::document::DocumentKey;
use super::folder::{FilePath, Folder};
use super::fs::{Answer, Content, Disk, Entry, Trouble};
use super::side::{AnySideView, LINE as ROW, SideView};
use super::{BenchPrefs, watch};
use crate::connection::Core;

mod acts;
mod ignored;
mod marks;
mod names;
mod rows;
mod tree;
mod typing;

use ignored::Rules;
use marks::Marks;
use tree::{Listing, Tree, Way};

/// How long after a file was made or opened the tree still goes to it.
const ARRIVES: Duration = Duration::from_secs(3);
/// How many marks are looked up before the interface has its turn again.
const MARKS_AT_ONCE: usize = 500;

pub fn make(folder: &Folder, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnySideView {
    AnySideView::new(cx.new(|cx| FilesView::new(folder.clone(), core, window, cx)))
}

/// What the core said of a folder.
struct Told {
    entries: Arc<Vec<Entry>>,
    /// Of its own `.gitignore`.
    rules: Option<Arc<Rules>>,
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
    /// The rules of the folders above this one, up to the top of the repository.
    above: Vec<Arc<Rules>>,
    /// The top of the repository that `above` was read for.
    above_of: Option<String>,
    /// The questions that are on their way. A new one for the same folder drops the one before with its answer.
    reading: HashMap<FilePath, Task<()>>,
    /// These changed while they were asked for.
    list_after: HashSet<FilePath>,
    sifting: Option<Task<()>>,
    climbing: Option<Task<()>>,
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
    watch: Option<[Subscription; 2]>,
    held: Option<(Entity<watch::Files>, Entity<watch::Repository>)>,
}

impl FilesView {
    fn new(folder: Folder, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> FilesView {
        cx.observe_global_in::<super::Here>(window, |this, _, cx| this.look_at_pane(cx)).detach();
        FilesView {
            tree: Tree::new(folder.clone()),
            folder,
            core,
            focus: cx.focus_handle(),
            told: HashMap::new(),
            above: Vec::new(),
            above_of: None,
            reading: HashMap::new(),
            list_after: HashSet::new(),
            sifting: None,
            climbing: None,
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
        let Some(disk) = self.disk() else { return };
        let (list, of) = (disk.list(folder), folder.clone());
        let ignores = FilePath::new(&self.folder, format!("{}/.gitignore", folder.as_str()).trim_start_matches('/'));
        let task = cx.spawn(async move |this, cx| {
            let told = match list.await {
                Ok(entries) => {
                    let rules = match entries.iter().any(|entry| entry.name == ".gitignore" && !entry.is_folder) {
                        true => text_of(disk.read(&ignores).await).map(|text| Arc::new(Rules::of(&text, of.as_str()))),
                        false => None,
                    };
                    Ok(Told { entries: Arc::new(entries), rules })
                }
                Err(trouble) => Err(trouble),
            };
            let _ = this.update(cx, |this, cx| {
                this.reading.remove(&of);
                let again = this.list_after.remove(&of);
                this.hear(of.clone(), told, cx);
                if again {
                    this.list(&of, cx);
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
            self.list(folder, cx);
        }
    }

    fn hear(&mut self, folder: FilePath, told: Answer<Told>, cx: &mut Context<Self>) {
        match told {
            Ok(told) => {
                let same = |known: &Told| known.entries == told.entries && known.rules == told.rules;
                if self.tree.is_listed(&folder) && self.told.get(&folder).is_some_and(same) {
                    return self.go_on(cx);
                }
                // Other rules hold for all that is below them.
                let sifts_all = self.told.get(&folder).is_some_and(|known| known.rules != told.rules);
                self.told.insert(folder.clone(), told);
                let folders =
                    if sifts_all { self.told.keys().filter(|below| *below == &folder || below.is_within(&folder)).cloned().collect() } else { vec![folder] };
                self.sift(folders, cx);
            }
            // The list of before can still be read while there is no connection.
            Err(Trouble::Unreachable | Trouble::Busy) if self.tree.is_listed(&folder) => {}
            Err(trouble) => {
                self.told.remove(&folder);
                self.changed(cx, |tree| tree.fail(folder, trouble));
            }
        }
    }

    /// The rules for what lies in a folder, from the farthest to its own.
    fn rules(&self, folder: &FilePath) -> Vec<Arc<Rules>> {
        let own = self.told.get(folder).and_then(|told| told.rules.clone());
        let mut rules = self.above.clone();
        let mut on_the_way: Vec<_> = self.told.iter().filter(|(path, told)| *path != folder && folder.is_within(path) && told.rules.is_some()).collect();
        on_the_way.sort_by_key(|(path, _)| path.as_str().len());
        rules.extend(on_the_way.into_iter().filter_map(|(_, told)| told.rules.clone()));
        rules.extend(own);
        rules
    }

    /// Makes the rows of some folders of what the core told, beside the interface.
    fn sift(&mut self, folders: Vec<FilePath>, cx: &mut Context<Self>) {
        let all = self.all;
        let work: Vec<_> = folders.into_iter().filter_map(|folder| Some((self.told.get(&folder)?.entries.clone(), self.rules(&folder), folder))).collect();
        let sifted = cx.background_spawn(async move {
            let sift = |(entries, rules, folder): (Arc<Vec<Entry>>, Vec<Arc<Rules>>, FilePath)| {
                let listing = Arc::new(Listing::of(&entries, folder.as_str(), &rules, all));
                (folder, entries, rules, listing)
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
                let holds = |(folder, entries, rules, _): &(FilePath, Arc<Vec<Entry>>, Vec<Arc<Rules>>, _)| {
                    this.all == all && this.told.get(folder).is_some_and(|told| Arc::ptr_eq(&told.entries, entries)) && this.rules(folder) == *rules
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
        self.climb(status.as_ref().map(|status| status.root.clone()), cx);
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

    /// Reads the rules of the folders above, when the repository begins there.
    fn climb(&mut self, root: Option<String>, cx: &mut Context<Self>) {
        if self.above_of == root {
            return;
        }
        self.above_of.clone_from(&root);
        let (Some(disk), Some(root)) = (self.disk(), root) else { return };
        let ways = above(&root, self.folder.path());
        let files: Vec<_> = ways.into_iter().map(|(at, way)| (disk.read(&FilePath::new(&self.folder, &format!("{at}/.gitignore"))), way)).collect();
        self.climbing = Some(cx.spawn(async move |this, cx| {
            let mut above = Vec::new();
            for (read, way) in files {
                above.extend(text_of(read.await).map(|text| Arc::new(Rules::above(&text, &way))));
            }
            let _ = this.update(cx, |this, cx| {
                if this.above != above {
                    this.above = above;
                    this.sift(this.told.keys().cloned().collect(), cx);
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

fn text_of(content: Answer<Content>) -> Option<Arc<str>> {
    if let Ok(Content::Text(text)) = content { Some(text.text) } else { None }
}

/// The folders from the top of a repository down to the one above `folder`, each with the way from there to `folder`.
fn above(root: &str, folder: &str) -> Vec<(String, String)> {
    let (root, folder) = (root.trim_end_matches('/'), folder.replace('\\', "/"));
    let folder = folder.trim_end_matches('/');
    let Some(way) = folder.strip_prefix(root).and_then(|way| way.strip_prefix('/')).filter(|way| !way.is_empty()) else { return Vec::new() };
    let starts = [0].into_iter().chain(way.match_indices('/').map(|(at, _)| at + 1));
    starts.map(|at| (format!("{root}/{}", &way[..at]).trim_end_matches('/').to_owned(), way[at..].to_owned())).collect()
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
            return;
        }
        let (files, repository) = (watch::files(&self.folder, cx), watch::repository(&self.folder, cx));
        self.watch = Some([
            cx.subscribe(&files, |this, _, change: &watch::Change, cx| this.hear_change(change, cx)),
            cx.observe(&repository, |this, repository, cx| this.hear_git(&repository, cx)),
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

    use super::above;

    #[test]
    fn the_rules_above_are_looked_for_up_to_the_repository() {
        let ways = |root, folder| above(root, folder).into_iter().map(|(at, way)| format!("{at} > {way}")).collect::<Vec<_>>();
        assert_eq!(ways("/w/repo", "/w/repo/apps/web/"), ["/w/repo > apps/web", "/w/repo/apps > web"]);
        assert_eq!(ways("/w/repo", "/w/repo"), [""; 0]);
        assert_eq!(ways("/w/repo", "/w/repository/a"), [""; 0]);
        assert_eq!(ways("C:/w", "C:\\w\\a"), ["C:/w > a"]);
    }
}
