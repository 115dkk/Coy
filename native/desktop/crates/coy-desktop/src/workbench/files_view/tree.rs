//! The files of a folder as rows, without a window. Each folder that was opened keeps its list, prepared beside the interface, and the rows
//! are found from those lists when they are drawn: fifty thousand files in a folder are one run of rows, not fifty thousand things.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::SharedString;
use unicode_normalization::UnicodeNormalization;

use super::ignored::{Rules, is_ignored};
use crate::workbench::folder::{FilePath, Folder};
use crate::workbench::fs::{Entry, Trouble, is_marker};

/// A name in a folder, as the tree shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: SharedString,
    pub is_folder: bool,
    /// Git ignores it.
    pub ignored: bool,
    /// The name as it is compared with what a person types.
    key: Box<str>,
}

/// What is in a folder, without what is not shown, in the order of the core.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    items: Vec<Item>,
    at: HashMap<SharedString, usize>,
}

impl Listing {
    /// `rules` are those of the folders on the way, its own last. `all` shows what is hidden or ignored, too.
    pub fn of(entries: &[Entry], folder: &str, rules: &[Arc<Rules>], all: bool) -> Listing {
        // What lies in an ignored folder is ignored, whatever is said of it.
        let inherited = ways(folder).any(|way| is_ignored(rules, way, true));
        let item = |entry: &Entry| {
            // The folder of Git itself is no file of anybody's.
            if entry.name == ".git" || !all && entry.name.starts_with('.') {
                return None;
            }
            let path = if folder.is_empty() { entry.name.clone() } else { format!("{folder}/{}", entry.name) };
            let ignored = inherited || is_ignored(rules, &path, entry.is_folder) || is_marker(&path);
            let name = SharedString::from(entry.name.clone());
            (all || !ignored).then(|| Item { key: key(&entry.name).into(), name, is_folder: entry.is_folder, ignored })
        };
        let items: Vec<Item> = entries.iter().filter_map(item).collect();
        let at = items.iter().enumerate().map(|(at, item)| (item.name.clone(), at)).collect();
        Listing { items, at }
    }
}

/// The folder and those it lies in, without the top.
fn ways(folder: &str) -> impl Iterator<Item = &str> {
    folder.match_indices('/').map(|(at, _)| &folder[..at]).chain((!folder.is_empty()).then_some(folder))
}

/// Without capitals and with the parts of a character apart, so that `하` finds `한글` while it is typed, however the disk writes it.
fn key(name: &str) -> String {
    name.nfd().flat_map(char::to_lowercase).collect()
}

enum Level {
    Listed(Arc<Listing>),
    Failed(Trouble),
}

/// Rows that follow one another: some of the names of a folder, or a single other row.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    start: usize,
    len: usize,
    depth: usize,
    of: Of,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Of {
    /// Those from `from` on.
    Names {
        folder: FilePath,
        from: usize,
    },
    Single(Single),
}

/// A row that is no file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Single {
    /// The field for a new name in this folder.
    Field(FilePath),
    Empty(FilePath),
    Failed(FilePath, Trouble),
}

impl Single {
    /// The folder that it says something of.
    pub fn folder(&self) -> &FilePath {
        match self {
            Single::Field(folder) | Single::Empty(folder) | Single::Failed(folder, _) => folder,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Name { path: FilePath, name: SharedString, depth: usize, is_folder: bool, ignored: bool, open: bool },
    Single { what: Single, depth: usize },
}

impl Row {
    pub fn path(&self) -> Option<&FilePath> {
        if let Row::Name { path, .. } = self { Some(path) } else { None }
    }
}

/// How a file comes into view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// This folder has to be listed first. It is open now.
    List(FilePath),
    /// It is at this row.
    At(usize),
    /// It is not shown.
    None,
}

pub struct Tree {
    folder: Folder,
    levels: HashMap<FilePath, Level>,
    open: HashSet<FilePath>,
    /// Where a new name is typed.
    field: Option<FilePath>,
    runs: Vec<Run>,
}

impl Tree {
    pub fn new(folder: Folder) -> Tree {
        Tree { folder, levels: HashMap::new(), open: HashSet::new(), field: None, runs: Vec::new() }
    }

    fn path(&self, folder: &FilePath, name: &str) -> FilePath {
        FilePath::new(&self.folder, format!("{}/{name}", folder.as_str()).trim_start_matches('/'))
    }

    pub fn top(&self) -> FilePath {
        FilePath::new(&self.folder, "")
    }

    /// The folder that something lies in.
    pub fn parent(&self, path: &FilePath) -> FilePath {
        FilePath::new(&self.folder, path.parent())
    }

    pub fn list(&mut self, folder: FilePath, listing: Arc<Listing>) {
        self.levels.insert(folder, Level::Listed(listing));
        self.lay();
    }

    pub fn fail(&mut self, folder: FilePath, trouble: Trouble) {
        self.levels.insert(folder, Level::Failed(trouble));
        self.lay();
    }

    /// Why the top could not be listed.
    pub fn trouble(&self) -> Option<&Trouble> {
        if let Some(Level::Failed(trouble)) = self.levels.get(&self.top()) { Some(trouble) } else { None }
    }

    pub fn is_listed(&self, folder: &FilePath) -> bool {
        matches!(self.levels.get(folder), Some(Level::Listed(_)))
    }

    pub fn is_open(&self, folder: &FilePath) -> bool {
        folder.as_str().is_empty() || self.open.contains(folder)
    }

    /// The folders whose files can be seen, or could be if they were scrolled to.
    pub fn seen(&self) -> impl Iterator<Item = &FilePath> {
        self.levels.keys().filter(|folder| ways(folder.as_str()).all(|way| self.open.iter().any(|open| open.as_str() == way)))
    }

    pub fn has_open(&self) -> bool {
        !self.open.is_empty()
    }

    pub fn set_open(&mut self, folder: &FilePath, open: bool) {
        if open {
            self.open.insert(folder.clone())
        } else {
            self.open.remove(folder)
        };
        self.lay();
    }

    pub fn close_all(&mut self) {
        self.open.clear();
        self.lay();
    }

    pub fn set_field(&mut self, folder: Option<FilePath>) {
        self.field = folder;
        self.lay();
    }

    /// A folder is called something else: what was open in it stays open.
    pub fn renamed(&mut self, from: &FilePath, to: &FilePath) {
        let new = |path: &FilePath| path.renamed(from, to).unwrap_or_else(|| path.clone());
        self.open = self.open.iter().map(new).collect();
        self.levels = std::mem::take(&mut self.levels).into_iter().map(|(path, level)| (new(&path), level)).collect();
        self.lay();
    }

    /// Whether there is something with that name; of what is not shown nobody here knows.
    pub fn names(&self, folder: &FilePath) -> impl Iterator<Item = &str> {
        self.listing(folder).into_iter().flat_map(|listing| listing.items.iter().map(|item| item.name.as_ref()))
    }

    fn listing(&self, folder: &FilePath) -> Option<&Listing> {
        if let Some(Level::Listed(listing)) = self.levels.get(folder) { Some(listing) } else { None }
    }

    // -- The rows --------------------------------------------------------------------------------------------------------------------

    fn lay(&mut self) {
        let mut within: HashMap<FilePath, Vec<usize>> = HashMap::new();
        for folder in &self.open {
            let parent = self.parent(folder);
            if let Some(at) = self.listing(&parent).and_then(|listing| listing.at.get(folder.name())) {
                within.entry(parent).or_default().push(*at);
            }
        }
        within.values_mut().for_each(|at| at.sort_unstable());
        let mut runs = Vec::new();
        self.lay_folder(&self.top(), 0, &within, &mut runs);
        self.runs = runs;
    }

    fn lay_folder(&self, folder: &FilePath, depth: usize, within: &HashMap<FilePath, Vec<usize>>, runs: &mut Vec<Run>) {
        let single = |what, runs: &mut Vec<Run>| add(runs, 1, depth, Of::Single(what));
        if self.field.as_ref() == Some(folder) {
            single(Single::Field(folder.clone()), runs);
        }
        let listing = match self.levels.get(folder) {
            Some(Level::Listed(listing)) => listing,
            Some(Level::Failed(trouble)) => return single(Single::Failed(folder.clone(), trouble.clone()), runs),
            None => return,
        };
        if listing.items.is_empty() {
            return single(Single::Empty(folder.clone()), runs);
        }
        let mut from = 0;
        for at in within.get(folder).into_iter().flatten().copied() {
            add(runs, at + 1 - from, depth, Of::Names { folder: folder.clone(), from });
            self.lay_folder(&self.path(folder, &listing.items[at].name), depth + 1, within, runs);
            from = at + 1;
        }
        add(runs, listing.items.len() - from, depth, Of::Names { folder: folder.clone(), from });
    }

    pub fn len(&self) -> usize {
        self.runs.last().map_or(0, |run| run.start + run.len)
    }

    pub fn row(&self, at: usize) -> Option<Row> {
        let run = &self.runs[self.runs.partition_point(|run| run.start <= at).checked_sub(1)?];
        let within = Some(at - run.start).filter(|within| *within < run.len)?;
        Some(match &run.of {
            Of::Single(what) => Row::Single { what: what.clone(), depth: run.depth },
            Of::Names { folder, from } => {
                let item = &self.listing(folder)?.items[from + within];
                let path = self.path(folder, &item.name);
                let open = item.is_folder && self.open.contains(&path);
                Row::Name { name: item.name.clone(), depth: run.depth, is_folder: item.is_folder, ignored: item.ignored, open, path }
            }
        })
    }

    /// The row of a file that is shown.
    pub fn find(&self, path: &FilePath) -> Option<usize> {
        let parent = self.parent(path);
        let at = *self.listing(&parent)?.at.get(path.name())?;
        self.runs.iter().find_map(|run| match &run.of {
            Of::Names { folder, from } if *folder == parent && (*from..from + run.len).contains(&at) => Some(run.start + at - from),
            _ => None,
        })
    }

    /// The folder that something goes into which is let go of at this row: that of the row, or the one that it stands in. Below the last row it is
    /// the top.
    pub fn folder_at(&self, at: usize) -> FilePath {
        match self.row(at) {
            Some(Row::Name { path, is_folder: true, .. }) => path,
            Some(Row::Name { path, .. }) => self.parent(&path),
            Some(Row::Single { what, .. }) => what.folder().clone(),
            None => self.top(),
        }
    }

    /// The folders on the screen whose lists these changes may have made old.
    pub fn stale_after(&self, changed: &HashSet<FilePath>) -> Vec<FilePath> {
        // Tens of thousands of files can change at once, and the folders that are open are few.
        let parents: HashSet<&str> = changed.iter().map(FilePath::parent).collect();
        self.seen().filter(|folder| parents.contains(folder.as_str()) || changed.contains(folder)).cloned().collect()
    }

    /// The next row with a file, `by` rows from `at`, or the last one there is on the way.
    pub fn step(&self, at: usize, by: isize) -> Option<usize> {
        let last = self.len().checked_sub(1)?;
        let to = at.saturating_add_signed(by).min(last);
        let is_name = |at: &usize| self.row(*at).is_some_and(|row| row.path().is_some());
        // Past a row that is no file, on in the same direction, or back when there is none.
        if by < 0 {
            (0..=to).rev().find(is_name).or_else(|| (to..=last).find(is_name))
        } else {
            (to..=last).find(is_name).or_else(|| (0..=to).rev().find(is_name))
        }
    }

    /// The first file from `from` on, and then from the top, whose name begins with what was typed.
    pub fn typed(&self, typed: &str, from: usize) -> Option<usize> {
        let typed = key(typed);
        let after = |least: usize| {
            self.runs.iter().filter(move |run| run.start + run.len > least).find_map(|run| {
                let Of::Names { folder, from } = &run.of else { return None };
                let skip = least.saturating_sub(run.start);
                let items = &self.listing(folder)?.items[from + skip..from + run.len];
                items.iter().position(|item| item.key.starts_with(typed.as_str())).map(|at| run.start + skip + at)
            })
        };
        after(from).or_else(|| after(0))
    }

    /// The folder nearest to the top that has to be listed anew for a file that has just come to be there: the first without the next name on
    /// the way, or the one that it lies in.
    pub fn stale(&self, path: &FilePath) -> FilePath {
        let mut parent = self.top();
        for way in ways(path.as_str()) {
            let next = FilePath::new(&self.folder, way);
            if self.listing(&parent).is_some_and(|listing| !listing.at.contains_key(next.name())) {
                return parent;
            }
            parent = next;
        }
        self.parent(path)
    }

    /// Opens the folders on the way to a file.
    pub fn reveal(&mut self, path: &FilePath) -> Way {
        if path.is_elsewhere() || path.as_str().is_empty() {
            return Way::None;
        }
        let mut parent = self.top();
        for way in ways(path.parent()) {
            if !self.is_listed(&parent) {
                break;
            }
            let folder = FilePath::new(&self.folder, way);
            if !self.listing(&parent).is_some_and(|listing| listing.at.contains_key(folder.name())) {
                return Way::None;
            }
            self.open.insert(folder.clone());
            parent = folder;
        }
        self.lay();
        match self.levels.get(&parent) {
            None => Way::List(parent),
            Some(Level::Failed(_)) => Way::None,
            Some(Level::Listed(_)) => self.find(path).map_or(Way::None, Way::At),
        }
    }
}

fn add(runs: &mut Vec<Run>, len: usize, depth: usize, of: Of) {
    let start = runs.last().map_or(0, |run| run.start + run.len);
    if len > 0 {
        runs.push(Run { start, len, depth, of });
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn entries(names: &[&str]) -> Vec<Entry> {
        names.iter().map(|name| Entry { name: name.trim_end_matches('/').to_owned(), is_folder: name.ends_with('/') }).collect()
    }

    fn listing(folder: &str, names: &[&str]) -> Arc<Listing> {
        Arc::new(Listing::of(&entries(names), folder, &[], false))
    }

    fn folder() -> Folder {
        Folder::new("/w/demo", None)
    }

    fn path(path: &str) -> FilePath {
        FilePath::new(&folder(), path)
    }

    fn tree() -> Tree {
        let mut tree = Tree::new(folder());
        tree.list(path(""), listing("", &["docs/", "src/", "a.txt", "z.txt"]));
        tree.list(path("src"), listing("src", &["deep/", "main.rs"]));
        tree.list(path("src/deep"), listing("src/deep", &["one.rs", "two.rs"]));
        tree
    }

    fn rows(tree: &Tree) -> Vec<String> {
        let row = |at| match tree.row(at).unwrap() {
            Row::Name { path, depth, open, .. } => {
                assert_eq!(tree.find(&path), Some(at), "{path:?}");
                format!("{}{}{}", "  ".repeat(depth), path.name(), if open { " v" } else { "" })
            }
            Row::Single { what, depth } => format!("{}{}", "  ".repeat(depth), if matches!(what, Single::Field(_)) { "[ ]" } else { "-" }),
        };
        (0..tree.len()).map(row).collect()
    }

    #[test]
    fn open_folders_have_their_files_below_them() {
        let mut tree = tree();
        assert_eq!(rows(&tree), ["docs", "src", "a.txt", "z.txt"]);
        tree.set_open(&path("src/deep"), true);
        assert_eq!(rows(&tree), ["docs", "src", "a.txt", "z.txt"], "it is open, and the one that it lies in is not");
        tree.set_open(&path("src"), true);
        assert_eq!(rows(&tree), ["docs", "src v", "  deep v", "    one.rs", "    two.rs", "  main.rs", "a.txt", "z.txt"]);
        tree.set_open(&path("docs"), true);
        assert_eq!(rows(&tree).len(), 8, "nothing is said of one that is not listed yet");
        tree.list(path("docs"), listing("docs", &[]));
        assert_eq!(rows(&tree)[..3], ["docs v", "  -", "src v"]);
        tree.set_field(Some(path("src")));
        assert_eq!(rows(&tree)[2..5], ["src v", "  [ ]", "  deep v"]);
        assert_eq!(tree.row(99), None);
        let mut seen: Vec<_> = tree.seen().map(|folder| folder.as_str().to_owned()).collect();
        seen.sort();
        assert_eq!(seen, ["", "docs", "src", "src/deep"]);
        tree.close_all();
        tree.set_field(None);
        assert_eq!(rows(&tree), ["docs", "src", "a.txt", "z.txt"]);
        assert_eq!(tree.seen().count(), 1);
    }

    #[test]
    fn what_is_let_go_of_goes_into_the_folder_of_the_row() {
        let mut tree = tree();
        tree.set_open(&path("src"), true);
        tree.set_open(&path("docs"), true);
        tree.list(path("docs"), listing("docs", &[]));
        assert_eq!(rows(&tree), ["docs v", "  -", "src v", "  deep", "  main.rs", "a.txt", "z.txt"]);
        let into = [0, 1, 2, 3, 4, 5, 99].map(|at| tree.folder_at(at).as_str().to_owned());
        assert_eq!(into, ["docs", "docs", "src", "src/deep", "src", "", ""], "the row that says that `docs` is empty is of `docs`");
        tree.fail(path("docs"), Trouble::Denied);
        assert_eq!(tree.folder_at(1), path("docs"));
    }

    #[test]
    fn only_folders_on_the_screen_are_listed_again() {
        let mut tree = tree();
        tree.set_open(&path("src"), true);
        let after = |changed: &[&str]| {
            let mut stale: Vec<_> =
                tree.stale_after(&changed.iter().map(|changed| path(changed)).collect()).iter().map(|folder| folder.as_str().to_owned()).collect();
            stale.sort();
            stale
        };
        assert_eq!(after(&["a.txt"]), [""]);
        assert_eq!(after(&["src/main.rs", "src/new.rs"]), ["src"]);
        assert_eq!(after(&["src"]), ["", "src"], "it may be another folder with that name");
        assert_eq!(after(&["src/deep/one.rs", "target/debug/x"]), [""; 0], "nobody looks at them");
    }

    #[test]
    fn a_folder_with_another_name_stays_open() {
        let mut tree = tree();
        tree.set_open(&path("src"), true);
        tree.set_open(&path("src/deep"), true);
        tree.renamed(&path("src"), &path("lib"));
        tree.list(path(""), listing("", &["docs/", "lib/", "a.txt", "z.txt"]));
        assert_eq!(rows(&tree)[1..4], ["lib v", "  deep v", "    one.rs"]);
    }

    #[test]
    fn the_keys_go_from_file_to_file() {
        let mut tree = tree();
        tree.set_open(&path("docs"), true);
        tree.list(path("docs"), listing("docs", &[]));
        // Row 1 says that `docs` is empty.
        assert_eq!([tree.step(0, 1), tree.step(2, -1), tree.step(4, 1), tree.step(2, 99), tree.step(3, -99)], [Some(2), Some(0), Some(4), Some(4), Some(0)]);
        assert_eq!(Tree::new(folder()).step(0, 1), None);
    }

    #[test]
    fn typing_finds_the_next_name() {
        let mut tree = Tree::new(folder());
        // The disk of a Mac writes the parts of a syllable one by one.
        let apart: String = "한글.md".nfd().collect();
        tree.list(path(""), listing("", &["Alpha", "beta", &apart, "alps", "각도"]));
        assert_eq!([tree.typed("al", 0), tree.typed("al", 1), tree.typed("AL", 4), tree.typed("x", 0)], [Some(0), Some(3), Some(0), None]);
        // While a syllable is composed: ㅎ, 하, 한.
        assert_eq!([tree.typed("하", 0), tree.typed("한", 0), tree.typed("한글", 0), tree.typed("가", 0)], [Some(2), Some(2), Some(2), Some(4)]);
    }

    #[test]
    fn a_file_that_is_shown_is_found_step_by_step() {
        let mut tree = Tree::new(folder());
        assert_eq!(tree.reveal(&path("src/deep/two.rs")), Way::List(path("")));
        tree.list(path(""), listing("", &["src/", "z.txt"]));
        assert_eq!(tree.reveal(&path("src/deep/two.rs")), Way::List(path("src")));
        tree.list(path("src"), listing("src", &["deep/"]));
        assert_eq!(tree.reveal(&path("src/deep/two.rs")), Way::List(path("src/deep")));
        tree.list(path("src/deep"), listing("src/deep", &["one.rs", "two.rs"]));
        assert_eq!(tree.reveal(&path("src/deep/two.rs")), Way::At(3));
        assert_eq!(tree.reveal(&path("src/gone/two.rs")), Way::None);
        assert_eq!(tree.reveal(&path("/etc/hosts")), Way::None);
        assert_eq!(tree.reveal(&path("z.txt")), Way::At(4));
        // One was made with the folders on its way, one stands there already, and one is new in a folder that is listed.
        assert_eq!(
            [tree.stale(&path("src/new/more/a.rs")), tree.stale(&path("src/deep/two.rs")), tree.stale(&path("b.txt"))],
            [path("src"), path("src/deep"), path("")]
        );
    }

    #[test]
    fn what_is_hidden_or_ignored_comes_with_the_switch() {
        let rules = [Arc::new(Rules::of("target/\n*.log\n", ""))];
        let list = |folder: &str, names: &[&str], all| {
            let listing = Listing::of(&entries(names), folder, &rules, all);
            listing.items.iter().map(|item| (item.name.to_string(), item.ignored)).collect::<Vec<_>>()
        };
        let names = [".git/", ".github/", "target/", "a.log", "b.rs"];
        assert_eq!(list("", &names, false), [("b.rs".to_owned(), false)]);
        assert_eq!(list("", &names, true), [(".github".into(), false), ("target".into(), true), ("a.log".into(), true), ("b.rs".into(), false)]);
        assert_eq!(list("target/debug", &["b.rs"], true), [("b.rs".to_owned(), true)], "all that is in an ignored folder is");
    }

    #[test]
    fn fifty_thousand_files_are_one_run() {
        let names: Vec<Entry> = (0..50_000).map(|n| Entry { name: format!("a-rather-long-file-name-{n}.txt"), is_folder: false }).collect();
        let rules = [Arc::new(Rules::of("node_modules/\n*.log\n/dist\n**/cache/*.bin\n", ""))];
        let began = Instant::now();
        let listing = Arc::new(Listing::of(&names, "", &rules, false));
        let listed = began.elapsed();
        let mut tree = Tree::new(folder());
        let began = Instant::now();
        tree.list(path(""), listing);
        assert_eq!((tree.len(), tree.runs.len()), (50_000, 1));
        let drawn = (30_000..30_040).filter_map(|at| tree.row(at)).count();
        assert_eq!(
            (drawn, tree.find(&path("a-rather-long-file-name-49999.txt")), tree.typed("a-rather-long-file-name-49999", 0)),
            (40, Some(49_999), Some(49_999))
        );
        println!("listed beside the interface in {listed:?}, laid out, drawn and searched in {:?}", began.elapsed());
        assert!(began.elapsed().as_millis() < 200, "{:?}", began.elapsed());
    }
}
