//! What the parts of the workbench ask of the core about the files of a folder: every call typed, every refusal one [`Trouble`], and its
//! words from one place. The core reads and writes (`projectFs/*`, `mixdog-workspace`); this program never opens a file by itself, so the
//! same views will do for a folder on another computer.
//!
//! What the core does, tried against it on 2026-12-23: a window of this computer may name any absolute folder, and no file outside of it;
//! a text is read up to 10 MB and written up to [`WRITTEN`]; a text that is written carries the one it replaces, whole, and the core
//! refuses it when the file says something else by then, with what it says. A list of 20 000 names takes the core a tenth of a second.

use std::sync::Arc;

use base64::Engine;
use gpui_kit::{App, SharedString};
use mixdog_app_server_client::{CallOptions, ClientError, ErrorData, ProtocolClient, engine::Client};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::folder::{FilePath, Folder};
use crate::account;
use crate::connection::Core;
use crate::strings::t;

/// Why the core did not do what it was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// There is no connection, or it was lost before the answer.
    Unreachable,
    /// It was lost after a change was sent, and nobody knows whether it was made.
    Unknown,
    Missing,
    /// There is something with that name.
    Taken,
    Denied,
    NotAFile,
    NotAFolder,
    /// The disk is full.
    Full,
    /// The core writes no text of this length ([`WRITTEN`]).
    TooLong,
    /// Another program holds it, or the core has too much to do. It can be tried again.
    Busy,
    /// The file has changed since it was read. This is what it says now.
    Changed(Arc<str>),
    /// The file has changed since, and not to a text.
    ChangedKind,
    NoRepository,
    /// Git is not installed.
    NoGit,
    /// The core did not take it, and gave no reason that a person could read.
    Refused,
    /// In the words of the core or of Git, in English.
    Said(SharedString),
}

pub type Answer<T> = Result<T, Trouble>;

impl Trouble {
    pub fn of(error: &ClientError) -> Trouble {
        let said = || account::reason(error).map_or(Trouble::Refused, |words| Trouble::Said(words.into()));
        match error {
            ClientError::ConnectionLost | ClientError::ClientClosed | ClientError::Connector(_) | ClientError::OpNotApplied(_) => Trouble::Unreachable,
            ClientError::OpOutcomeUnknown { .. } => Trouble::Unknown,
            ClientError::Rpc(body) => match error.error_data() {
                Some(ErrorData::PermissionDenied { .. }) => Trouble::Denied,
                Some(ErrorData::PreconditionFailed { actual, .. }) => actual.as_str().map_or(Trouble::ChangedKind, |now| Trouble::Changed(now.into())),
                Some(ErrorData::CapabilityUnavailable { capability, .. }) if capability.contains("git") => Trouble::NoGit,
                Some(ErrorData::QueueFull { .. }) => Trouble::Busy,
                _ => body.data.as_ref().and_then(|data| Trouble::coded(data["code"].as_str()?)).unwrap_or_else(said),
            },
            _ => Trouble::Said(account::error_text(error).into()),
        }
    }

    /// Of the code of a `domainError`: the system's own for a call that failed there, else the core's.
    fn coded(code: &str) -> Option<Trouble> {
        Some(match code {
            "ENOENT" | "notFound" | "pathMissing" => Trouble::Missing,
            "EEXIST" | "ENOTEMPTY" | "alreadyExists" => Trouble::Taken,
            "EACCES" | "EPERM" | "EROFS" | "permissionDenied" => Trouble::Denied,
            "EISDIR" | "notAFile" => Trouble::NotAFile,
            "ENOTDIR" | "notADirectory" => Trouble::NotAFolder,
            "ENOSPC" => Trouble::Full,
            "EBUSY" | "EAGAIN" | "EMFILE" | "busy" | "overloaded" => Trouble::Busy,
            "changed" => Trouble::ChangedKind,
            "NOT_A_REPOSITORY" => Trouble::NoRepository,
            _ => return None,
        })
    }

    /// One sentence for the person. A path is not in it: the place that shows it knows what it is about.
    pub fn words(&self, cx: &App) -> SharedString {
        match self {
            Trouble::Said(words) => words.clone(),
            _ => t(cx, self.key()),
        }
    }

    fn key(&self) -> &'static str {
        match self {
            Trouble::Unreachable => "Not connected",
            Trouble::Unknown => "The connection was lost. It is not known whether the change was made.",
            Trouble::Missing => "It is not there any more.",
            Trouble::Taken => "There is already something with that name.",
            Trouble::Denied => "The system does not allow it.",
            Trouble::NotAFile => "This is not a file.",
            Trouble::NotAFolder => "This is not a folder.",
            Trouble::Full => "The disk is full.",
            Trouble::TooLong => "The text is too long to be saved here.",
            Trouble::Busy => "It is in use at the moment. Try again.",
            Trouble::Changed(_) | Trouble::ChangedKind => "File changed on disk.",
            Trouble::NoRepository => "The selected project is not a Git repository.",
            Trouble::NoGit => "Git is not installed on this computer.",
            Trouble::Refused => "Coy could not do it.",
            Trouble::Said(_) => unreachable!("it has words of its own"),
        }
    }
}

/// A name in a folder.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Entry {
    pub name: String,
    #[serde(rename = "dir")]
    pub is_folder: bool,
}

/// What a file says of itself.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub mtime_ms: f64,
    pub size: u64,
    #[serde(rename = "directory")]
    pub is_folder: bool,
}

/// A file that was read as text.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(Text),
    Binary,
    /// Over 10 MB. The core reads none of it.
    TooLarge,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    /// With the line ends that the file has.
    pub text: Arc<str>,
    pub mtime_ms: f64,
    /// `utf8`, `utf8bom`, `utf16le` or `utf16be`.
    pub encoding: String,
    /// Why the core would not write it.
    pub read_only: Option<ReadOnly>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnly {
    /// It has bytes that no encoding gives back.
    Encoding,
    /// Longer than [`WRITTEN`].
    Size,
}

/// The longest text that the core writes, and that it takes to compare with (`CONTENT_MAX_UNITS`). It counts as JavaScript does. When it
/// reads a file of over a megabyte the core calls it read-only, as advice to an editor; it writes such a file all the same, so this is the
/// one limit here, for the editor, for a part of a diff and for a replacement.
pub const WRITTEN: usize = 4_194_304;
/// The largest file that the core reads (`VIEW_MAX`). It would write a larger one, of Hangul for example, and then neither show it nor write it
/// ever again. The mark at the front of a file counts, too.
const READ: usize = 10_485_760 - "\u{feff}".len();

/// Whether the core writes a text of this length, or compares with it, and can read it afterwards.
pub fn can_be_written(text: &str) -> bool {
    // No text has more of these units than it has bytes.
    text.len() <= WRITTEN || text.len() <= READ && text.encode_utf16().count() <= WRITTEN
}

/// The file by which the core knows a project again. It comes into the person's folder when their first session begins there, and is
/// nobody's work: as long as Git does not follow it, Coy treats it as one that Git ignores, everywhere. The core itself passes over it when it
/// looks for changes in a worktree. Other files in its folder are the project's own (`.coy/tidy.json`).
const MARKER: &str = ".coy/project.id";

/// Whether this is the core's marker, of this folder or of a project below it.
pub fn is_marker(path: &str) -> bool {
    path.strip_suffix(MARKER).is_some_and(|before| before.is_empty() || before.ends_with('/'))
}

pub struct Picture {
    pub mime: String,
    pub bytes: Vec<u8>,
}

/// How many characters are read at a time. One of them takes six bytes of an answer at most, and the client takes none over 16 MB.
const WINDOW: usize = 1_000_000;
/// How many bytes of a picture (`RANGE_MAX`).
const RANGE: u64 = 4 << 20;

/// The files of a folder, by way of the core. Each call gives a future that any executor can await, and works on when it is dropped.
#[derive(Clone)]
pub struct Disk {
    core: Core,
    folder: Folder,
}

impl Disk {
    pub fn new(core: Core, folder: Folder) -> Disk {
        Disk { core, folder }
    }

    /// Any call of the core, for what has no function here yet.
    pub fn call(&self, method: &'static str, params: Value) -> impl Future<Output = Answer<Value>> + Send + 'static + use<> {
        let client = self.core.client.clone();
        self.run(async move { call(&client, method, params).await })
    }

    fn typed<T: DeserializeOwned + Send + 'static>(&self, method: &'static str, params: Value) -> impl Future<Output = Answer<T>> + Send + 'static + use<T> {
        let client = self.core.client.clone();
        self.run(async move { read(method, call(&client, method, params).await?) })
    }

    fn run<T: Send + 'static, W: Future<Output = Answer<T>> + Send + 'static>(&self, work: W) -> impl Future<Output = Answer<T>> + Send + 'static + use<T, W> {
        let answer = self.core.spawn(work);
        async move { answer.await.unwrap_or(Err(Trouble::Unreachable)) }
    }

    /// The params that name a file: the folder and the way from there, or for one that lies elsewhere the folder that it is in.
    fn at(&self, path: &FilePath) -> Value {
        if !path.is_elsewhere() {
            return json!({ "root": self.folder.path(), "rel": path.as_str() });
        }
        let parent = if path.parent().is_empty() { "/" } else { path.parent() };
        json!({ "root": parent, "rel": path.name() })
    }

    fn at_with(&self, path: &FilePath, more: Value) -> Value {
        let mut params = self.at(path);
        if let (Some(params), Value::Object(more)) = (params.as_object_mut(), more) {
            params.extend(more);
        }
        params
    }

    /// What is in a folder: folders first, then by name as the person's language orders them. Hidden and ignored ones are in it.
    pub fn list(&self, folder: &FilePath) -> impl Future<Output = Answer<Vec<Entry>>> + Send + 'static + use<> {
        let params = if folder.is_elsewhere() { json!({ "root": folder.as_str(), "rel": "" }) } else { self.at(folder) };
        self.typed("projectFs/listDir", params)
    }

    pub fn facts(&self, path: &FilePath) -> impl Future<Output = Answer<Facts>> + Send + 'static + use<> {
        self.typed("projectFs/stat", self.at(path))
    }

    /// The whole text, of one moment.
    pub fn read(&self, path: &FilePath) -> impl Future<Output = Answer<Content>> + Send + 'static + use<> {
        let (client, params) = (self.core.client.clone(), self.at(path));
        self.run(async move { read_text(&client, params).await })
    }

    /// Writes `text` over `before`, which is what the file is to say now. The encoding stays, and with it the mark at the front of a file
    /// that has one. The answer is when it was written; [`Trouble::Changed`] has what the file says instead, and nothing was written then.
    pub fn write(&self, path: &FilePath, text: String, before: &str) -> impl Future<Output = Answer<f64>> + Send + 'static + use<> {
        let fits = can_be_written(&text) && can_be_written(before);
        let (client, params) = (self.core.client.clone(), self.at_with(path, json!({ "content": text, "expectedContent": before })));
        self.run(async move {
            if !fits {
                return Err(Trouble::TooLong);
            }
            let answer = call(&client, "projectFs/writeText", params).await?;
            Ok(answer["mtimeMs"].as_f64().unwrap_or_default())
        })
    }

    /// Makes an empty file or a folder in `folder`. A name with slashes makes the folders on the way.
    pub fn create(&self, folder: &FilePath, name: &str, is_folder: bool) -> impl Future<Output = Answer<()>> + Send + 'static + use<> {
        self.done("projectFs/create", json!({ "root": self.folder.path(), "relDir": folder.as_str(), "name": name, "directory": is_folder }))
    }

    pub fn rename(&self, path: &FilePath, name: &str) -> impl Future<Output = Answer<()>> + Send + 'static + use<> {
        self.done("projectFs/rename", self.at_with(path, json!({ "newName": name })))
    }

    /// Moves it into another folder. What is there with its name stays, and the answer is [`Trouble::Taken`].
    pub fn move_into(&self, path: &FilePath, folder: &FilePath) -> impl Future<Output = Answer<()>> + Send + 'static + use<> {
        self.done("projectFs/move", self.at_with(path, json!({ "targetDirRel": folder.as_str() })))
    }

    /// Copies it into a folder, under another name when its own is taken. The answer is the name.
    pub fn copy_into(&self, path: &FilePath, folder: &FilePath) -> impl Future<Output = Answer<String>> + Send + 'static + use<> {
        let copying = self.call("projectFs/copy", self.at_with(path, json!({ "targetDirRel": folder.as_str() })));
        async move { copying.await.map(|answer| answer["name"].as_str().unwrap_or_default().to_owned()) }
    }

    /// Puts it into the system's bin.
    pub fn trash(&self, path: &FilePath) -> impl Future<Output = Answer<()>> + Send + 'static + use<> {
        self.done("projectFs/trash", self.at(path))
    }

    /// The bytes of a picture, by what its name ends with.
    pub fn picture(&self, path: &FilePath) -> impl Future<Output = Answer<Picture>> + Send + 'static + use<> {
        let (client, params) = (self.core.client.clone(), self.at(path));
        self.run(async move { read_picture(&client, params).await })
    }

    /// How the project wants the file edited, as the core gives it (`editorcfg.rs`).
    pub fn editor_settings(&self, path: &FilePath) -> impl Future<Output = Answer<Value>> + Send + 'static + use<> {
        self.call("projectFs/readEditorSettings", self.at(path))
    }

    /// What Git says of the folder's repository now. A view that shows it for longer follows [`super::watch::repository`].
    pub fn git_status(&self) -> impl Future<Output = Answer<GitStatus>> + Send + 'static + use<> {
        self.typed("git/status", json!({ "cwd": self.folder.path() }))
    }

    /// The patch of one file, named from the root of the repository on: what is staged, or what is not. Of a new one that Git does not
    /// follow yet, `untracked` gives it whole. Git has no call for all files at once.
    pub fn git_diff(&self, path: &str, staged: bool, untracked: bool) -> impl Future<Output = Answer<String>> + Send + 'static + use<> {
        self.typed("git/diff", json!({ "cwd": self.folder.path(), "path": path, "staged": staged, "worktreeOnly": !staged, "untracked": untracked }))
    }

    fn done(&self, method: &'static str, params: Value) -> impl Future<Output = Answer<()>> + Send + 'static + use<> {
        let doing = self.call(method, params);
        async move { doing.await.map(drop) }
    }
}

async fn call(client: &Client, method: &str, params: Value) -> Answer<Value> {
    client.call_raw(method, params, CallOptions::default()).await.map_err(|error| {
        log::debug!("{method}: {error}");
        Trouble::of(&error)
    })
}

fn read<T: DeserializeOwned>(method: &str, answer: Value) -> Answer<T> {
    serde_json::from_value(answer).map_err(|error| Trouble::Said(format!("{method}: {error}").into()))
}

/// Reads a text window by window. The core holds the file as it was at the first, and forgets it when many others are read meanwhile:
/// then it is read once more from the start.
async fn read_text(client: &Client, params: Value) -> Answer<Content> {
    for again in [true, false] {
        match read_windows(client, &params).await {
            Err(Trouble::Said(_)) if again => {}
            answer => return answer,
        }
    }
    unreachable!("the second round answers")
}

async fn read_windows(client: &Client, file: &Value) -> Answer<Content> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    #[derive(Default)]
    struct Window {
        content: String,
        mtime_ms: f64,
        binary: bool,
        too_large: bool,
        read_only: bool,
        read_only_reason: Option<String>,
        encoding: String,
        next_char: Option<usize>,
        read_id: Option<String>,
    }
    let mut params = file.clone();
    params["maxChars"] = json!(WINDOW);
    let mut window: Window = read("projectFs/readText", call(client, "projectFs/readText", params.clone()).await?)?;
    if window.too_large {
        return Ok(Content::TooLarge);
    }
    if window.binary {
        return Ok(Content::Binary);
    }
    let mut text = std::mem::take(&mut window.content);
    while let (Some(next), Some(id)) = (window.next_char, window.read_id.take()) {
        (params["fromChar"], params["readId"]) = (json!(next), json!(id));
        window = read("projectFs/readText", call(client, "projectFs/readText", params.clone()).await?)?;
        text.push_str(&window.content);
    }
    let read_only = match window.read_only_reason.as_deref() {
        Some("encoding") if window.read_only => Some(ReadOnly::Encoding),
        _ => (!can_be_written(&text)).then_some(ReadOnly::Size),
    };
    Ok(Content::Text(Text { text: text.into(), mtime_ms: window.mtime_ms, encoding: window.encoding, read_only }))
}

async fn read_picture(client: &Client, mut params: Value) -> Answer<Picture> {
    let mut picture = Picture { mime: String::new(), bytes: Vec::new() };
    let mut version = Value::Null;
    loop {
        (params["offset"], params["length"]) = (json!(picture.bytes.len()), json!(RANGE));
        let part = call(client, "projectFs/previewRange", params.clone()).await?;
        if !version.is_null() && version != part["version"] {
            return Err(Trouble::Busy);
        }
        version = part["version"].clone();
        let data = part["data"].as_str().unwrap_or_default();
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|error| Trouble::Said(error.to_string().into()))?;
        picture.mime = part["mime"].as_str().unwrap_or_default().to_owned();
        let last = bytes.is_empty();
        picture.bytes.extend(bytes);
        if last || picture.bytes.len() as u64 >= part["size"].as_u64().unwrap_or_default() {
            return Ok(picture);
        }
    }
}

/// What Git says of a repository (`git/status`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GitStatus {
    /// `false` also for a folder that is gone.
    pub repository: bool,
    /// The top of the repository as Git names it, with links followed. Paths begin there.
    pub root: String,
    /// The branch, or the short hash of the commit while `detached`.
    pub branch: String,
    pub detached: bool,
    /// There is no commit yet.
    pub unborn: bool,
    pub upstream: bool,
    pub upstream_name: String,
    pub remote: bool,
    pub remote_name: String,
    pub remote_url: String,
    pub ahead: u64,
    pub behind: u64,
    /// What is under way: `merge`, `rebase`, `cherry-pick`, `revert`; empty for nothing.
    pub operation: String,
    /// Without the core's marker ([`is_marker`]), unless Git follows it.
    #[serde(deserialize_with = "without_marker")]
    pub files: Vec<GitFile>,
    /// How many new files are not in the list, which has the first thousand.
    pub untracked_omitted: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GitFile {
    /// From the root of the repository on. A new folder is listed file by file.
    pub path: String,
    pub old_path: Option<String>,
    /// Git's letter for what is staged and for what is not: a space for nothing, `?` for a new file.
    pub index: String,
    pub worktree: String,
    pub untracked: bool,
    pub conflicted: bool,
    pub staged_additions: u64,
    pub staged_deletions: u64,
    pub unstaged_additions: u64,
    pub unstaged_deletions: u64,
    pub additions: u64,
    pub deletions: u64,
}

fn without_marker<'de, D: serde::Deserializer<'de>>(files: D) -> Result<Vec<GitFile>, D::Error> {
    let mut files = Vec::<GitFile>::deserialize(files)?;
    files.retain(|file| !file.untracked || !is_marker(&file.path));
    Ok(files)
}

impl GitFile {
    pub fn is_staged(&self) -> bool {
        !self.untracked && !self.conflicted && !matches!(self.index.as_str(), "" | " ")
    }

    /// It has changes that are not staged; a new file has.
    pub fn is_unstaged(&self) -> bool {
        self.untracked || self.conflicted || !matches!(self.worktree.as_str(), "" | " ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::tests::{answered, connected, sent};

    fn refused(data: Value) -> Trouble {
        Trouble::of(&ClientError::Rpc(serde_json::from_value(json!({ "code": -32600, "message": "x", "data": data })).unwrap()))
    }

    #[test]
    fn a_refusal_of_the_core_is_one_trouble() {
        let coded = |code: &str| refused(json!({ "reason": "domainError", "domain": "workspace", "code": code, "message": format!("{code}: at '/w/x'") }));
        assert_eq!(coded("ENOENT"), Trouble::Missing);
        assert_eq!(coded("EEXIST"), Trouble::Taken);
        assert_eq!(coded("notAFile"), Trouble::NotAFile);
        assert_eq!(coded("NOT_A_REPOSITORY"), Trouble::NoRepository);
        assert_eq!(coded("somethingNew"), Trouble::Said("somethingNew: at '/w/x'".into()));
        assert_eq!(refused(json!({ "reason": "permissionDenied", "method": "projectFs/readText", "origin": "local" })), Trouble::Denied);
        assert_eq!(refused(json!({ "reason": "preconditionFailed", "expected": "a", "actual": "b" })), Trouble::Changed("b".into()));
        assert_eq!(Trouble::of(&ClientError::ConnectionLost), Trouble::Unreachable);
        assert_eq!(
            refused(json!({ "reason": "invalidParams", "path": "x.params", "expected": "missing field `root`" })),
            Trouble::Said("missing field `root`".into())
        );
        assert_eq!(refused(json!({ "reason": "methodNotFound", "method": "nope" })), Trouble::Refused);
    }

    /// The core counts as JavaScript does, and reads and writes with the same measure here.
    #[test]
    fn a_text_is_written_up_to_the_length_that_the_core_takes() {
        assert!(can_be_written(&"a".repeat(WRITTEN)) && !can_be_written(&"a".repeat(WRITTEN + 1)));
        assert!(can_be_written(&"é".repeat(WRITTEN)), "two bytes each, and one unit");
        assert!(can_be_written(&"가".repeat(READ / 3)) && !can_be_written(&"가".repeat(READ / 3 + 1)), "the file could not be read any more");
        assert!(!can_be_written(&"\u{1f600}".repeat(WRITTEN / 2 + 1)), "two units each");
    }

    #[test]
    fn the_marker_of_the_core_is_no_change_until_git_follows_it() {
        let file = |path: &str, index: &str| json!({ "path": path, "index": index, "worktree": index, "untracked": index == "?" });
        let files = [file(".coy/project.id", "?"), file("sub/.coy/project.id", "?"), file(".coy/tidy.json", "?"), file("my.coy/project.id", "?")];
        let names = |files: &[Value]| {
            let status: GitStatus = serde_json::from_value(json!({ "repository": true, "files": files })).unwrap();
            status.files.into_iter().map(|file| file.path).collect::<Vec<_>>()
        };
        assert_eq!(names(&files), [".coy/tidy.json", "my.coy/project.id"]);
        assert_eq!(names(&[file(".coy/project.id", "M")]), [".coy/project.id"], "somebody wants it in the repository");
    }

    #[test]
    fn every_trouble_has_words_in_the_catalogs() {
        use Trouble::*;
        let strings = coy_i18n::Strings::new(coy_i18n::Locale::Ko);
        let all = [
            Unreachable,
            Unknown,
            Missing,
            Taken,
            Denied,
            NotAFile,
            NotAFolder,
            Full,
            TooLong,
            Busy,
            Changed("".into()),
            ChangedKind,
            NoRepository,
            NoGit,
            Refused,
        ];
        let english: Vec<_> = all.iter().map(Trouble::key).filter(|key| strings.t(key) == *key).collect();
        assert!(english.is_empty(), "{english:?}");
    }

    #[test]
    fn a_file_elsewhere_is_named_by_the_folder_that_it_lies_in() {
        let folder = Folder::new("/w/demo", None);
        let name = |path: &str| {
            let path = FilePath::new(&folder, path);
            if path.is_elsewhere() { (path.parent().to_owned(), path.name().to_owned()) } else { (String::new(), path.as_str().to_owned()) }
        };
        assert_eq!(name("src/a.rs"), (String::new(), "src/a.rs".to_owned()));
        assert_eq!(name("/etc/hosts"), ("/etc".to_owned(), "hosts".to_owned()));
        assert_eq!(name("/hosts"), (String::new(), "hosts".to_owned()));
    }

    #[tokio::test]
    async fn a_long_text_is_read_in_windows_of_one_moment() {
        let (client, conn, _) = connected().await;
        let file = json!({ "root": "/w", "rel": "a" });
        let reading = tokio::spawn({
            let (client, file) = (client.clone(), file.clone());
            async move { read_text(&client, file).await }
        });
        let window = |content: &str, more: Value| {
            let mut answer = json!({ "content": content, "mtimeMs": 5.0, "binary": false, "tooLarge": false, "readOnly": true, "encoding": "utf8" });
            answer.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            answer
        };
        answered(&conn, window("가나", json!({ "nextChar": 2, "readId": "one", "totalChars": 4 }))).await;
        // The core has forgotten the read, so all of it is read anew.
        let next = sent(&conn).await;
        assert_eq!((&next["params"]["fromChar"], &next["params"]["readId"]), (&json!(2), &json!("one")));
        let data = json!({ "reason": "domainError", "domain": "workspace", "code": "expired", "message": "gone" });
        conn.server_send(&json!({ "id": next["id"], "error": { "code": -32600, "message": "domainError", "data": data } }));
        let (_, first) = answered(&conn, window("가", json!({ "nextChar": 1, "readId": "two", "totalChars": 2 }))).await;
        assert_eq!(first.get("readId"), None);
        answered(&conn, window("나", json!({}))).await;
        // What the core calls read-only for its size alone is written all the same.
        let text = Text { text: "가나".into(), mtime_ms: 5.0, encoding: "utf8".into(), read_only: None };
        assert_eq!(reading.await.unwrap(), Ok(Content::Text(text)));
    }

    #[test]
    fn what_git_says_of_a_file() {
        let file = |index: &str, worktree: &str| GitFile { index: index.into(), worktree: worktree.into(), untracked: index == "?", ..GitFile::default() };
        assert!(file("M", " ").is_staged() && !file("M", " ").is_unstaged());
        assert!(file("M", "M").is_staged() && file("M", "M").is_unstaged());
        assert!(!file("?", "?").is_staged() && file("?", "?").is_unstaged());
        let status: GitStatus = serde_json::from_value(json!({ "repository": true, "root": "/w", "files": [{ "path": "새 파일.md", "index": "?" }] })).unwrap();
        assert_eq!((status.files[0].path.as_str(), status.ahead), ("새 파일.md", 0));
    }
}
