//! The folder that the workbench works in, and how a file in it is named: one way for each, so that two sessions of a folder share
//! its documents and a file that is written in two ways is opened once.

use std::hash::{Hash, Hasher};

use gpui_kit::{App, SharedString};
use mixdog_protocol::ThreadSummary;

use crate::project;
use crate::strings::t;

/// A folder, with the session that it is looked at from. It is cheap to clone.
#[derive(Clone, Debug)]
pub struct Folder {
    path: SharedString,
    /// It is the core's own folder for the sessions without a project, whose name says nothing to a person.
    unnamed: bool,
    thread: Option<SharedString>,
}

/// Which folder it is, however it is written and whatever session it is looked at from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FolderId(String);

impl Folder {
    /// `path` is absolute, as the core names it.
    pub fn new(path: impl Into<SharedString>, thread: Option<&str>) -> Folder {
        Folder { path: path.into(), unnamed: false, thread: thread.map(|thread| SharedString::from(thread.to_owned())) }
    }

    /// Where a session works; `None` when the core does not say.
    pub fn of(session: &ThreadSummary) -> Option<Folder> {
        let (cwd, project) = (session.cwd.trim(), session.project_path.as_deref().map(str::trim).filter(|project| !project.is_empty()));
        let path = works_in(cwd, project, cfg!(windows))?;
        Some(Folder { unnamed: project::Place::of(session) == project::Place::NoProject, ..Folder::new(path.to_owned(), Some(session.id.as_str())) })
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn name(&self, cx: &App) -> SharedString {
        if self.unnamed { t(cx, "No project") } else { project::name(&self.path).into() }
    }

    /// The session that this was made for. Another one of the same folder may be shown by now: [`super::here`] knows it.
    pub fn thread(&self) -> Option<&str> {
        self.thread.as_deref()
    }

    pub fn id(&self) -> FolderId {
        FolderId(project::identity(&self.path, cfg!(windows)))
    }
}

/// The folder whose files a session changes: its project's, or a worktree of it that lies elsewhere. A session that has gone into a
/// folder of its project still works on the project.
fn works_in<'a>(cwd: &'a str, project: Option<&'a str>, windows: bool) -> Option<&'a str> {
    let Some(project) = project else { return Some(cwd).filter(|cwd| !cwd.is_empty()) };
    let from_project = settle(project, cwd, windows);
    let elsewhere = !cwd.is_empty() && (from_project.starts_with('/') || has_drive(&from_project));
    Some(if elsewhere { cwd } else { project })
}

/// A file or a folder as the workbench names it: from its [`Folder`] on, with slashes, or absolute when it lies elsewhere. Make it with
/// [`FilePath::new`], which takes every way to write it.
#[derive(Clone, Debug)]
pub struct FilePath(SharedString);

impl FilePath {
    pub fn new(folder: &Folder, path: &str) -> FilePath {
        FilePath(settle(folder.path(), path, cfg!(windows)).into())
    }

    /// From its folder on, or absolute; empty for the folder itself.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name alone.
    pub fn name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// What stands before the name, without the last slash; empty for a file right in the folder.
    pub fn parent(&self) -> &str {
        self.0.rsplit_once('/').map_or("", |(parent, _)| parent)
    }

    /// It lies outside the folder.
    pub fn is_elsewhere(&self) -> bool {
        self.0.starts_with('/') || has_drive(&self.0)
    }

    /// Where it is on the disk, as the system writes it.
    pub fn on_disk(&self, folder: &Folder) -> String {
        let path = if self.is_elsewhere() { self.0.to_string() } else { format!("{}/{}", folder.path().trim_end_matches(['/', '\\']), self.0) };
        let path = if path.len() > 1 { path.trim_end_matches('/').to_owned() } else { path };
        if cfg!(windows) { path.replace('/', "\\") } else { path }
    }

    /// It is `other` or lies in it.
    pub fn is_within(&self, other: &FilePath) -> bool {
        let (path, other) = (self.key(), other.key());
        if other.is_empty() {
            return !self.is_elsewhere();
        }
        path.strip_prefix(&other).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    /// What it is called after `from`, which it is or lies in, was renamed to `to`; `None` when that does not touch it.
    pub fn renamed(&self, from: &FilePath, to: &FilePath) -> Option<FilePath> {
        (!from.0.is_empty() && self.is_within(from)).then(|| FilePath(format!("{}{}", to.0, &self.0[from.0.len()..]).into()))
    }

    /// Windows does not tell capitals from small letters.
    fn key(&self) -> String {
        if cfg!(windows) { self.0.to_lowercase() } else { self.0.to_string() }
    }
}

impl PartialEq for FilePath {
    fn eq(&self, other: &FilePath) -> bool {
        self.0 == other.0 || cfg!(windows) && self.key() == other.key()
    }
}

impl Eq for FilePath {}

impl Hash for FilePath {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

fn has_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// `path` from `folder` on when it lies in it, else absolute, without `.` and `..` and with slashes. A link is not followed: the tree and
/// the agent name a file by the way they went to it.
fn settle(folder: &str, path: &str, windows: bool) -> String {
    let slashes = |path: &str| if windows { path.trim_start_matches(r"\\?\").replace('\\', "/") } else { path.to_owned() };
    let (folder, path) = (slashes(folder), slashes(path));
    let absolute = |path: &str| path.starts_with('/') || windows && has_drive(path);
    let whole = if absolute(&path) { path } else { format!("{}/{path}", folder.trim_end_matches('/')) };
    let (whole, folder) = (without_dots(&whole), without_dots(&folder));
    let same = |one: &str, other: &str| if windows { one.to_lowercase() == other.to_lowercase() } else { one == other };
    let inside = whole.get(..folder.len()).filter(|start| same(start, &folder)).map(|_| &whole[folder.len()..]);
    match inside {
        Some("") => String::new(),
        // The root of a drive keeps its slash.
        Some(rest) if folder.ends_with('/') => rest.to_owned(),
        Some(rest) if rest.starts_with('/') => rest[1..].to_owned(),
        _ => whole,
    }
}

/// An absolute path without `.`, `..` and slashes that say nothing.
fn without_dots(path: &str) -> String {
    // A share of Windows (`//server/share`) keeps both of its slashes.
    let start = if path.starts_with("//") && !path.starts_with("///") { "//" } else { "/" };
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                // Nothing lies over the root.
                if parts.last().is_some_and(|last| !has_drive(last)) {
                    parts.pop();
                }
            }
            part => parts.push(part),
        }
    }
    match parts.first() {
        Some(drive) if has_drive(drive) => {
            if parts.len() == 1 {
                format!("{drive}/")
            } else {
                parts.join("/")
            }
        }
        _ => format!("{start}{}", parts.join("/")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_one_name_however_it_is_written() {
        let on_linux = |path| settle("/w/demo/", path, false);
        for path in ["src/main.rs", "./src/main.rs", "/w/demo/src/main.rs", "src/../src//main.rs", "../demo/src/main.rs"] {
            assert_eq!(on_linux(path), "src/main.rs", "{path}");
        }
        assert_eq!(on_linux("/w/demo"), "");
        assert_eq!(on_linux("../other/새 파일.md"), "/w/other/새 파일.md");
        assert_eq!(on_linux("/w/demo2/a"), "/w/demo2/a", "a name that only begins alike");
        assert_eq!(on_linux("/../../etc/hosts"), "/etc/hosts");
        assert_eq!(on_linux(r"a\b.txt"), r"a\b.txt", "a name on Linux may have one");
        assert_eq!(settle("/", "etc/hosts", false), "etc/hosts");

        let on_windows = |path| settle(r"C:\Work\Demo", path, true);
        for path in [r"src\main.rs", r"c:\work\demo\src\main.rs", "C:/Work/Demo/src/main.rs", r"\\?\C:\Work\Demo\src\main.rs"] {
            assert_eq!(on_windows(path), "src/main.rs", "{path}");
        }
        assert_eq!(on_windows(r"D:\x\..\y.txt"), "D:/y.txt");
        assert_eq!(on_windows(r"\\server\share\a.txt"), "//server/share/a.txt");
        assert_eq!(settle(r"C:\", r"C:\a.txt", true), "a.txt");
    }

    #[test]
    fn a_name_has_its_parts_and_follows_what_it_lies_in() {
        let folder = Folder::new("/w/demo", None);
        let path = |path: &str| FilePath::new(&folder, path);
        let main = path("src/deep/main.rs");
        assert_eq!((main.name(), main.parent(), main.is_elsewhere()), ("main.rs", "src/deep", false));
        assert_eq!((path("a.rs").name(), path("a.rs").parent()), ("a.rs", ""));
        assert!(main.is_within(&path("src")) && main.is_within(&path("")) && main.is_within(&main));
        assert!(!main.is_within(&path("sr")) && !path("/etc/hosts").is_within(&path("")));
        assert_eq!(main.renamed(&path("src"), &path("lib")), Some(path("lib/deep/main.rs")));
        assert_eq!(main.renamed(&main, &path("src/deep/app.rs")), Some(path("src/deep/app.rs")));
        assert_eq!(main.renamed(&path("other"), &path("lib")), None);
        #[cfg(unix)]
        assert_eq!((main.on_disk(&folder).as_str(), path("/etc/hosts").on_disk(&folder).as_str()), ("/w/demo/src/deep/main.rs", "/etc/hosts"));
        #[cfg(unix)]
        assert_eq!(path("").on_disk(&folder), "/w/demo");
    }

    #[test]
    fn a_session_works_where_the_agent_changes_files() {
        let linux = |cwd, project| works_in(cwd, project, false);
        assert_eq!(linux("/w/demo", Some("/w/demo")), Some("/w/demo"));
        assert_eq!(linux("/w/demo/sub", Some("/w/demo")), Some("/w/demo"), "it has gone into a folder of its project");
        assert_eq!(linux("/data/worktrees/x", Some("/w/demo")), Some("/data/worktrees/x"));
        assert_eq!(linux("/data/unclassified", None), Some("/data/unclassified"));
        assert_eq!(linux("", Some("/w/demo")), Some("/w/demo"));
        assert_eq!(linux("", None), None);
        assert_eq!(works_in(r"D:\trees\x", Some(r"C:\Work"), true), Some(r"D:\trees\x"));
    }

    #[test]
    fn two_sessions_of_a_folder_look_at_the_same_one() {
        let (one, other) = (Folder::new("/w/demo", Some("a")), Folder::new("/w/demo/", Some("b")));
        assert_eq!(one.id(), other.id());
        assert_ne!(one.id(), Folder::new("/w/demo2", Some("a")).id());
        assert_eq!((one.thread(), other.thread()), (Some("a"), Some("b")));
    }
}
