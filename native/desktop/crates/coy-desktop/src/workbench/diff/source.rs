//! What a diff is made of: the patches of the core, one [`Change`] for each file. All of it runs beside the window.
//!
//! Of a file only what changed is asked for, with a few lines around it, so a large one with a small change is there at once. The rest is read
//! when somebody unfolds it ([`new_text`]). What is too much for one answer is asked for file by file, and the core says when a file is too much
//! by itself. New files come from the disk and not from Git, which says nothing of one without text.

use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;

use super::super::became::Became;
use super::super::changes_view::git::literal;
use super::super::changes_view::model::{Stash, ThisStash};
use super::super::document::DiffOf;
use super::super::folder::{FilePath, Folder};
use super::super::fs::{ALL_LINES, Answer, CONTEXT, Content, Disk, GitFile, Patch, Trouble};
use super::conflict::{Conflict, conflicts};
use super::patch::{self, Section};

/// A file of a diff.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// From the root of the repository on, as Git names it.
    pub name: String,
    pub old_name: Option<String>,
    pub became: Became,
    /// Lines that came and went.
    pub counts: (usize, usize),
    /// The old and the new mode, when that changed.
    pub modes: Option<(String, String)>,
    pub what: What,
    /// The patch has every line of the file, so nothing is hidden.
    pub whole: bool,
    /// It was taken back since.
    pub undone: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Lines(Arc<Section>),
    /// The file as it is, with the marks that Git put into it.
    Conflict(Arc<str>, Vec<Conflict>),
    /// With what tells one version of it from another.
    Picture(Arc<str>),
    Binary,
    TooLarge,
    /// A new or a deleted file without a text in it.
    Empty,
    /// Its name or its mode changed and nothing else.
    Nothing,
    /// A patch that cannot be shown in columns.
    Raw(Arc<str>),
    Failed(Trouble),
}

/// What is known of a commit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct About {
    pub hash: String,
    pub short_hash: String,
    pub subject: String,
    pub author: String,
    pub authored_at: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub changes: Vec<Change>,
    pub about: Option<About>,
    /// Where the names begin, when that is not the root that Git names now.
    pub root: Option<String>,
    /// So many files are not among them.
    pub left_out: usize,
    /// In place of the files.
    pub says: Option<&'static str>,
}

/// A file that Git tells of, and how the workbench names it.
#[derive(Clone, Debug)]
pub struct Listed {
    pub file: GitFile,
    pub path: FilePath,
}

/// So many files are shown at once.
const FILES: usize = 500;
/// So many lines are asked for with one call, and so many of one file at all.
const TOGETHER: usize = 30_000;
const LINES: usize = 200_000;

pub fn is_picture(name: &str) -> bool {
    let end = Path::new(name).extension().and_then(|end| end.to_str()).unwrap_or_default().to_ascii_lowercase();
    ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg", "avif", "tif", "tiff"].contains(&end.as_str())
}

pub struct Source {
    pub disk: Disk,
    pub folder: Folder,
    pub of: DiffOf,
    /// What Git says of the folder now.
    pub files: Vec<Listed>,
}

impl Source {
    pub async fn read(self) -> Answer<Reading> {
        match &self.of {
            DiffOf::File { path, staged } => {
                let Some(listed) = self.files.iter().find(|listed| listed.path == *path && belongs(&listed.file, *staged)) else {
                    return Ok(Reading::default());
                };
                Ok(Reading { changes: vec![self.one(listed, *staged).await?], ..Reading::default() })
            }
            DiffOf::All { staged } => self.all(*staged).await,
            DiffOf::Commit { hash } => self.commit(hash).await,
            DiffOf::Stash { stash } => self.stash(stash).await,
            DiffOf::Turn { thread, checkpoint } => self.turn(thread, checkpoint).await,
            DiffOf::Pull { file } => super::super::pulls::source::read(&self.disk, self.folder.path(), file).await,
        }
    }

    /// One file of the working tree.
    async fn one(&self, listed: &Listed, staged: bool) -> Answer<Change> {
        let file = &listed.file;
        if file.conflicted {
            let what = match self.disk.read(&listed.path).await {
                Ok(Content::Text(text)) => {
                    let marks = conflicts(&text.text);
                    What::Conflict(text.text, marks)
                }
                Ok(Content::Binary) => binary(&file.path, ""),
                Ok(Content::TooLarge) => What::TooLarge,
                // One side deleted it.
                Err(Trouble::Missing) => What::Conflict("".into(), Vec::new()),
                Err(trouble) => return Err(trouble),
            };
            return Ok(told(file, staged, what));
        }
        if file.untracked {
            let what = self.new_file(listed).await?;
            return Ok(told(file, staged, what));
        }
        let lines = if staged { file.staged_additions + file.staged_deletions } else { file.unstaged_additions + file.unstaged_deletions };
        if lines as usize > LINES {
            return Ok(told(file, staged, What::TooLarge));
        }
        let patch = match self.disk.git_diff(&spec(file), staged, CONTEXT).await {
            Err(Trouble::TooMuch) => return Ok(told(file, staged, What::TooLarge)),
            patch => patch?,
        };
        let section = patch::sections(&patch.text).into_iter().find(|section| section.path() == file.path);
        Ok(Change { whole: patch.is_whole, ..section.map_or_else(|| told(file, staged, What::Nothing), of_section) })
    }

    async fn new_file(&self, listed: &Listed) -> Answer<What> {
        Ok(match self.disk.read(&listed.path).await? {
            Content::Text(text) if text.text.is_empty() => What::Empty,
            Content::Text(text) => {
                let section = patch::as_new(&listed.file.path, &text.text);
                if section.counts().0 > LINES { What::TooLarge } else { What::Lines(Arc::new(section)) }
            }
            Content::Binary => binary(&listed.file.path, ""),
            Content::TooLarge => What::TooLarge,
        })
    }

    async fn all(&self, staged: bool) -> Answer<Reading> {
        let mut wanted: Vec<Listed> = self.files.iter().filter(|listed| belongs(&listed.file, staged)).cloned().collect();
        let left_out = wanted.len().saturating_sub(FILES);
        wanted.truncate(FILES);
        let followed: Vec<&Listed> = wanted.iter().filter(|listed| !listed.file.untracked && !listed.file.conflicted).collect();
        let lines: u64 = followed.iter().map(|listed| listed.file.additions + listed.file.deletions).sum();
        let any = !followed.is_empty();
        let together = left_out == 0 && any && lines as usize <= TOGETHER;
        let patch = if together { self.disk.git_diff(".", staged, CONTEXT).await } else { Ok(Patch::default()) };
        let mut sections = match patch {
            // One of them may still be small enough.
            Err(Trouble::TooMuch) => Vec::new(),
            patch => patch::sections(&patch?.text),
        };
        let mut changes = Vec::with_capacity(wanted.len());
        for listed in &wanted {
            let found = sections.iter().position(|section| section.path() == listed.file.path);
            if let Some(at) = found {
                changes.push(of_section(sections.swap_remove(at)));
                continue;
            }
            let change = self.one(listed, staged).await;
            changes.push(match change {
                // One file that cannot be read keeps none of the others back.
                Err(trouble) if trouble != Trouble::Unreachable => told(&listed.file, staged, What::Failed(trouble)),
                change => change?,
            });
        }
        Ok(Reading { changes, left_out, ..Reading::default() })
    }

    async fn commit(&self, hash: &str) -> Answer<Reading> {
        let shown = self.disk.call("git/show", json!({ "cwd": self.folder.path(), "hash": hash })).await?;
        let files: Vec<Named> = serde_json::from_value(shown["files"].clone()).unwrap_or_default();
        let about: About = serde_json::from_value(shown).unwrap_or_default();
        let (changes, left_out) = named(files, self).await?;
        Ok(Reading { changes, about: Some(about), left_out, ..Reading::default() })
    }

    async fn stash(&self, stash: &ThisStash) -> Answer<Reading> {
        let cwd = self.folder.path();
        let stashes = self.disk.call("git/stashList", json!({ "cwd": cwd })).await?;
        let Some(stash) = stash.found_in(&serde_json::from_value::<Vec<Stash>>(stashes).unwrap_or_default()) else {
            return Ok(Reading { says: Some("This stash is no longer there. Look at the list again."), ..Reading::default() });
        };
        let patch = self.disk.call("git/stashDiff", json!({ "cwd": cwd, "ref": stash.name })).await?;
        let mut sections = patch::sections(patch.as_str().unwrap_or_default());
        let left_out = sections.len().saturating_sub(FILES);
        sections.truncate(FILES);
        // Below the last change there may be more, which nobody can show.
        let changes = sections.into_iter().map(|section| Change { whole: true, ..of_section(section) }).collect();
        Ok(Reading { changes, left_out, about: Some(About { subject: stash.words().to_owned(), ..About::default() }), ..Reading::default() })
    }

    async fn turn(&self, thread: &str, checkpoint: &str) -> Answer<Reading> {
        let told = self.disk.call("review/diff/get", json!({ "scope": "turn", "threadId": thread, "checkpointId": checkpoint })).await?;
        let files: Vec<Named> = serde_json::from_value(told["files"].clone()).unwrap_or_default();
        let says = match told["status"].as_str() {
            Some("missing") => Some("What this turn changed is no longer kept."),
            _ if files.is_empty() => Some("This turn changed no files."),
            _ => None,
        };
        let (changes, left_out) = named(files, self).await?;
        let root = told["root"].as_str().filter(|root| !root.is_empty()).map(str::to_owned);
        Ok(Reading { changes, root, left_out, says, ..Reading::default() })
    }
}

/// A file of a commit or a turn, as the core lists it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Named {
    path: String,
    old_path: Option<String>,
    status: String,
    additions: u64,
    deletions: u64,
    binary: bool,
    state: Option<String>,
}

impl Named {
    fn change(&self, what: What) -> Change {
        // A turn says it in words, a commit in Git's letters.
        let became = match self.status.as_str() {
            "added" => Became::Added,
            "deleted" => Became::Deleted,
            "renamed" => Became::Renamed,
            letter => Became::by_letter(letter),
        };
        let counts = (self.additions as usize, self.deletions as usize);
        Change {
            name: self.path.clone(),
            old_name: self.old_path.clone(),
            became,
            counts,
            modes: None,
            what,
            whole: false,
            undone: self.state.as_deref() == Some("reverted"),
        }
    }
}

/// Where the patches of a commit or a turn come from.
trait Patches: Sync {
    /// That of one file, or of all.
    fn patch(&self, name: Option<&str>) -> impl Future<Output = Answer<String>> + Send;
}

impl Patches for Source {
    fn patch(&self, name: Option<&str>) -> impl Future<Output = Answer<String>> + Send {
        let (method, params) = match &self.of {
            DiffOf::Turn { thread, checkpoint } => {
                let mut params = json!({ "scope": "turn", "threadId": thread, "checkpointId": checkpoint, "patch": true });
                if let Some(name) = name {
                    params["path"] = json!(name);
                }
                ("review/diff/get", params)
            }
            DiffOf::Commit { hash } => ("git/showDiff", json!({ "cwd": self.folder.path(), "hash": hash, "path": from_root(name) })),
            _ => unreachable!("the working tree is asked for by its files"),
        };
        let answer = self.disk.call(method, params);
        // A turn has it among other things.
        async move { answer.await.map(|answer| answer.as_str().or_else(|| answer["patch"].as_str()).unwrap_or_default().to_owned()) }
    }
}

/// The patches of these files: with one call where that is not too much, else one by one.
async fn named(mut files: Vec<Named>, from: &impl Patches) -> Answer<(Vec<Change>, usize)> {
    let left_out = files.len().saturating_sub(FILES);
    files.truncate(FILES);
    let lines = |file: &Named| (file.additions + file.deletions) as usize;
    let together = !files.is_empty() && left_out == 0 && files.iter().map(lines).sum::<usize>() <= TOGETHER;
    let mut sections = if together { patch::sections(&from.patch(None).await?) } else { Vec::new() };
    let mut changes = Vec::with_capacity(files.len());
    for file in &files {
        if !together && lines(file) <= LINES {
            sections = patch::sections(&from.patch(Some(&file.path)).await?);
        }
        let found = sections.iter().position(|section| section.path() == file.path);
        changes.push(match found {
            Some(at) => {
                let change = of_section(sections.swap_remove(at));
                Change { undone: file.state.as_deref() == Some("reverted"), became: file.change(What::Nothing).became, ..change }
            }
            None if lines(file) > LINES => file.change(What::TooLarge),
            None if file.binary => file.change(binary(&file.path, "")),
            None => file.change(What::Nothing),
        });
    }
    Ok((changes, left_out))
}

/// A file of the working tree, with the numbers that Git tells of it.
fn told(file: &GitFile, staged: bool, what: What) -> Change {
    let (added, removed) = match file {
        // It counts the marks of a conflict.
        file if file.conflicted => (0, 0),
        file if staged => (file.staged_additions, file.staged_deletions),
        file => (file.unstaged_additions, file.unstaged_deletions),
    };
    Change {
        name: file.path.clone(),
        old_name: file.old_path.clone(),
        became: Became::of(file, staged),
        counts: (added as usize, removed as usize),
        modes: None,
        what,
        whole: false,
        undone: false,
    }
}

fn belongs(file: &GitFile, staged: bool) -> bool {
    if staged { file.is_staged() } else { file.is_unstaged() }
}

/// `version` is another one when the file is.
fn binary(name: &str, version: &str) -> What {
    if is_picture(name) { What::Picture(version.into()) } else { What::Binary }
}

/// A file of a commit, or all of them. For this call alone the core does not begin at the root of the repository but in the folder, and a
/// commit has files beside it too.
fn from_root(name: Option<&str>) -> String {
    name.map_or_else(|| ":(top)".to_owned(), |name| format!(":(top,literal){name}"))
}

/// What to ask Git about to hear of this file. Asked for the new name of a renamed one alone, Git calls it a new file; so it is asked about the
/// folder that has both names.
pub fn spec(file: &GitFile) -> String {
    spec_of(&file.path, file.old_path.as_deref())
}

fn spec_of(name: &str, old: Option<&str>) -> String {
    let Some(old) = old else { return literal(name) };
    let both = old.split('/').zip(name.split('/')).take_while(|(old, new)| old == new).map(|(part, _)| part);
    let common = both.collect::<Vec<_>>().join("/");
    if common.is_empty() { ".".to_owned() } else { literal(&common) }
}

fn of_section(section: Section) -> Change {
    let name = section.path().to_owned();
    let renamed = section.old_path.is_some() && section.new_path.is_some() && section.old_path != section.new_path;
    let became = match (&section.old_path, &section.new_path) {
        (None, _) => Became::Added,
        (_, None) => Became::Deleted,
        _ if renamed => Became::Renamed,
        _ => Became::Modified,
    };
    let counts = section.counts();
    let what = if section.binary {
        // Git names both versions there.
        binary(&name, section.head.lines().find(|line| line.starts_with("index ")).unwrap_or_default())
    } else if section.combined {
        What::Raw(section.head.as_str().into())
    } else if counts.0 + counts.1 > LINES {
        What::TooLarge
    } else if !section.hunks.is_empty() {
        What::Lines(Arc::new(section.clone()))
    } else if matches!(became, Became::Added | Became::Deleted) {
        What::Empty
    } else {
        What::Nothing
    };
    Change { name, old_name: section.old_path.filter(|_| renamed), became, counts, modes: section.modes, what, whole: false, undone: false }
}

/// The whole new text of a file that a diff of `of` shows, for what is folded in it. `name` counts from the root of the repository.
pub async fn new_text(disk: &Disk, of: &DiffOf, name: &str, old_name: Option<&str>, path: &FilePath) -> Answer<Arc<str>> {
    // What is no UTF-8 is lost in the patch as well.
    let committed = |bytes: Option<Vec<u8>>| bytes.map(|bytes| String::from_utf8_lossy(&bytes).into()).ok_or(Trouble::Missing);
    let on_disk = |content: Content| match content {
        Content::Text(text) => Ok(text.text),
        Content::TooLarge => Err(Trouble::TooMuch),
        Content::Binary => Err(Trouble::ChangedKind),
    };
    match of {
        DiffOf::File { staged, .. } | DiffOf::All { staged } => {
            // Git may keep other line ends than the disk has (`core.autocrlf`), and the patch has those of Git. So it gives the text too.
            match disk.git_diff(&spec_of(name, old_name), *staged, ALL_LINES).await {
                Ok(patch) => {
                    let section = patch::sections(&patch.text).into_iter().find(|section| section.path() == name);
                    section.as_ref().and_then(patch::new_text).ok_or(Trouble::Missing)
                }
                Err(Trouble::TooMuch) if *staged => committed(disk.committed(":0", name).await?),
                Err(Trouble::TooMuch) => on_disk(disk.read(path).await?),
                Err(trouble) => Err(trouble),
            }
        }
        DiffOf::Commit { hash } => committed(disk.committed(hash, name).await?),
        DiffOf::Stash { .. } | DiffOf::Pull { .. } => Err(Trouble::Missing),
        // What a turn left may be another text by now. Then it does not fit, and the gap stays closed.
        _ => on_disk(disk.read(path).await?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, old: Option<&str>) -> GitFile {
        GitFile { path: path.into(), old_path: old.map(str::to_owned), index: "R".into(), ..GitFile::default() }
    }

    #[test]
    fn a_renamed_file_is_asked_for_by_the_folder_of_both_names() {
        assert_eq!(spec(&file("src/a.rs", None)), ":(literal)src/a.rs");
        assert_eq!(spec(&file("src/new.rs", Some("src/old.rs"))), ":(literal)src");
        assert_eq!(spec(&file("src/deep/new.rs", Some("src/old.rs"))), ":(literal)src");
        assert_eq!(spec(&file("new.rs", Some("src/old.rs"))), ".");
        assert_eq!(spec(&file("srcs/a", Some("src/a"))), ".", "a name that only begins alike is another folder");
    }

    #[test]
    fn a_commit_is_asked_for_from_the_root_on() {
        assert_eq!((from_root(None).as_str(), from_root(Some("src/[id].rs")).as_str()), (":(top)", ":(top,literal)src/[id].rs"));
    }

    #[test]
    fn a_patch_says_what_became_of_the_file() {
        let change = |patch: &str| of_section(patch::sections(patch).remove(0));
        let renamed = change("diff --git a/src/old.rs b/src/new.rs\nsimilarity index 100%\nrename from src/old.rs\nrename to src/new.rs\n");
        assert_eq!((renamed.became, renamed.old_name.as_deref(), renamed.what), (Became::Renamed, Some("src/old.rs"), What::Nothing));
        assert_eq!(change("diff --git a/run.sh b/run.sh\nold mode 100644\nnew mode 100755\n").what, What::Nothing);
        assert_eq!(
            change("diff --git a/p.png b/p.png\nindex 1..2 100644\nBinary files a/p.png and b/p.png differ\n").what,
            What::Picture("index 1..2 100644".into())
        );
        assert_eq!(change("diff --git a/p.bin b/p.bin\nindex 1..2 100644\nBinary files a/p.bin and b/p.bin differ\n").what, What::Binary);
        assert_eq!(change("diff --git a/e b/e\nnew file mode 100644\nindex 0000000..e69de29\n").what, What::Empty);
        let gone = change("diff --git a/g b/g\ndeleted file mode 100644\nindex 2..0\n--- a/g\n+++ /dev/null\n@@ -1 +0,0 @@\n-gone\n");
        assert_eq!((gone.became, gone.counts), (Became::Deleted, (0, 1)));
    }

    #[tokio::test]
    async fn many_lines_are_asked_for_file_by_file() {
        let files = |lines: u64| -> Vec<Named> {
            let file = |path: &str| Named { path: path.into(), status: "M".into(), additions: lines, ..Named::default() };
            vec![file("a"), file("b")]
        };
        struct Fake(std::sync::Mutex<Vec<Option<String>>>);
        impl Patches for Fake {
            async fn patch(&self, name: Option<&str>) -> Answer<String> {
                self.0.lock().unwrap().push(name.map(str::to_owned));
                let patch = |path: &str| format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-x\n+y\n");
                Ok(name.map_or_else(|| patch("a") + &patch("b"), patch))
            }
        }
        let fake = Fake(Default::default());
        let asked = || std::mem::take(&mut *fake.0.lock().unwrap());
        let (changes, left_out) = named(files(10), &fake).await.unwrap();
        assert_eq!((changes.len(), left_out, asked()), (2, 0, vec![None]));
        assert!(changes.iter().all(|change| matches!(change.what, What::Lines(_))));
        named(files(TOGETHER as u64), &fake).await.unwrap();
        assert_eq!(asked(), [Some("a".to_owned()), Some("b".to_owned())]);
        let (changes, _) = named(files(LINES as u64 + 1), &fake).await.unwrap();
        assert!(asked().is_empty() && changes.iter().all(|change| change.what == What::TooLarge));
        let many = (0..FILES + 3).map(|at| Named { path: at.to_string(), ..Named::default() }).collect();
        let (changes, left_out) = named(many, &fake).await.unwrap();
        assert_eq!((changes.len(), left_out), (FILES, 3));
    }

    #[test]
    fn a_picture_is_known_by_its_name() {
        assert!(is_picture("a/B.PNG") && is_picture("x.svg") && !is_picture("png") && !is_picture("a.rs"));
    }
}
