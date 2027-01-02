//! What the parts of the workbench ask of the core about the files of a folder: every call typed, every refusal one [`Trouble`], and its
//! words from one place. The core reads and writes (`projectFs/*`, `mixdog-workspace`); this program never opens a file by itself, so the
//! same views will do for a folder on another computer.
//!
//! What the core does, tried against it on 2026-12-23: a window of this computer may name any absolute folder, and no file outside of it;
//! a text is read up to 10 MB and written up to [`WRITTEN`]; a text that is written carries the one it replaces, whole, and the core
//! refuses it when the file says something else by then, with what it says. A list of 20 000 names takes the core a tenth of a second.

use std::collections::HashSet;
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
    /// It is gone, or the folder that it lies in.
    Missing,
    /// There is something with that name.
    Taken,
    /// The person may not write there.
    Denied,
    /// It leads out of the project. The core says the same when the system keeps it from reading.
    Outside,
    /// The disk can only be read.
    ReadOnlyDisk,
    BadName,
    LongName,
    NotAFile,
    NotAFolder,
    /// The disk is full, or what the person may use of it.
    Full,
    /// The core writes no text of this length ([`WRITTEN`]).
    TooLong,
    /// Another program holds it, or the core has too much to do. It can be tried again.
    Busy,
    /// The core has forgotten what it was to go on with.
    Expired,
    /// The file has changed since it was read. This is what it says now.
    Changed(Arc<str>),
    /// The file has changed since, and not to a text.
    ChangedKind,
    /// The core could not put away what the file says before it writes over it, so it wrote nothing.
    NoSafetyCopy,
    /// It was written in part, and what the file said could not be brought back.
    Damaged {
        /// The files that this is true of, where several were written at once.
        files: Vec<String>,
        because: Box<Trouble>,
    },
    NoRepository,
    /// Git is not installed.
    NoGit,
    /// Git did not come to an end.
    Slow,
    /// What Git says is more than the core hands on.
    TooMuch,
    /// A file of a commit that is larger than the core hands on.
    TooLarge,
    /// The shell that was asked for is not installed.
    NoShell,
    /// Neither Microsoft Office nor LibreOffice is there to make pages of a document.
    NoOffice,
    /// The document opens with a password, and none was given.
    Protected,
    WrongPassword,
    /// The document has a password, and no page can be made of it with one either.
    Locked,
    /// Microsoft Office alone opens a document that is protected in this way.
    NeedsOffice,
    /// What the document is protected with is damaged.
    Broken,
    /// No page could be made of the document, in the core's own words, which are English.
    NoPages(SharedString),
    /// The core did not take it, and gave no reason that a person could do something with. The log has it.
    Refused,
    /// The system refused in a way that has no name here, in its own words, which are English.
    System(SharedString),
    /// So did Git.
    Git(SharedString),
}

pub type Answer<T> = Result<T, Trouble>;

impl Trouble {
    pub fn of(error: &ClientError) -> Trouble {
        let refused = || {
            log::info!("the core refused: {}", account::error_text(error));
            Trouble::Refused
        };
        match error {
            ClientError::ConnectionLost | ClientError::ClientClosed | ClientError::Connector(_) | ClientError::OpNotApplied(_) => Trouble::Unreachable,
            ClientError::OpOutcomeUnknown { .. } => Trouble::Unknown,
            ClientError::Rpc(body) => match error.error_data() {
                Some(ErrorData::PermissionDenied { .. }) => Trouble::Outside,
                Some(ErrorData::PreconditionFailed { actual, .. }) => actual.as_str().map_or(Trouble::ChangedKind, |now| Trouble::Changed(now.into())),
                Some(ErrorData::CapabilityUnavailable { capability, .. }) if capability.contains("git") => Trouble::NoGit,
                Some(ErrorData::QueueFull { .. }) => Trouble::Busy,
                _ => body.data.as_ref().and_then(Trouble::told).unwrap_or_else(refused),
            },
            _ => refused(),
        }
    }

    /// An answer that is not what was asked for.
    pub fn unread(method: &str, error: &serde_json::Error) -> Trouble {
        log::warn!("{method}: {error}");
        Trouble::Refused
    }

    /// By the code of a `domainError` and what stands with it.
    fn told(data: &Value) -> Option<Trouble> {
        let message = data["message"].as_str().unwrap_or_default();
        let code = data["code"].as_str()?;
        // Of a kind of file that the core makes no pages of there is nothing more to say.
        let is_of_pages = data["domain"] == "document" && code != "NO_PREVIEW_FOR_TYPE";
        let trouble = Trouble::coded(code, message).or_else(|| is_of_pages.then(|| Trouble::NoPages(message.trim().to_owned().into())))?;
        // That it was not brought back has no code of its own.
        let listed = message.split_once("Not restored: ").map(|(_, files)| files.trim_end_matches('.'));
        if listed.is_none() && !message.trim_end_matches('.').ends_with("could not be restored") {
            return Some(trouble);
        }
        let files = listed.and_then(|files| serde_json::from_str(files).ok()).unwrap_or_default();
        Some(Trouble::Damaged { files, because: Box::new(trouble) })
    }

    /// The code is the system's own for a call that failed there, else the core's.
    fn coded(code: &str, message: &str) -> Option<Trouble> {
        let said = || SharedString::from(message.trim().to_owned());
        Some(match code {
            // A folder on the way is a file by now.
            "ENOENT" | "ENOTDIR" | "notFound" | "pathMissing" | "CWD_NOT_FOUND" => Trouble::Missing,
            "EEXIST" | "ENOTEMPTY" | "alreadyExists" => Trouble::Taken,
            "EACCES" | "EPERM" => Trouble::Denied,
            "permissionDenied" => Trouble::Outside,
            "EROFS" => Trouble::ReadOnlyDisk,
            "EINVAL" => Trouble::BadName,
            "ENAMETOOLONG" => Trouble::LongName,
            "EISDIR" | "notAFile" => Trouble::NotAFile,
            "notADirectory" => Trouble::NotAFolder,
            "ENOSPC" => Trouble::Full,
            "tooLarge" | "RECOVERY_BATCH_LIMIT" => Trouble::TooLong,
            "EBUSY" | "EAGAIN" | "EMFILE" | "busy" | "overloaded" | "RECOVERY_BUSY" => Trouble::Busy,
            "expired" => Trouble::Expired,
            "changed" => Trouble::ChangedKind,
            "RECOVERY_STORAGE" | "RECOVERY_CAPACITY" => Trouble::NoSafetyCopy,
            "NOT_A_REPOSITORY" => Trouble::NoRepository,
            "GIT_TIMEOUT" => Trouble::Slow,
            "OUTPUT_TOO_LARGE" => Trouble::TooMuch,
            "FILE_TOO_LARGE" => Trouble::TooLarge,
            "UNKNOWN_PROFILE" => Trouble::NoShell,
            "OFFICE_PREVIEW_UNAVAILABLE" => Trouble::NoOffice,
            "OFFICE_PREVIEW_PASSWORD_PROTECTED" => Trouble::Protected,
            "OFFICE_PREVIEW_WRONG_PASSWORD" => Trouble::WrongPassword,
            "OFFICE_PREVIEW_PASSWORD_UNSUPPORTED" => Trouble::Locked,
            // A PDF with a password has no code of its own, and the core takes none for it.
            "FAILED" if message == "No password given" => Trouble::Locked,
            "OFFICE_PREVIEW_PASSWORD_NEEDS_OFFICE" => Trouble::NeedsOffice,
            "OFFICE_PREVIEW_PASSWORD_CORRUPT" => Trouble::Broken,
            "COMMAND_FAILED" => Trouble::Git(said()),
            "io" | "IO_ERROR" => Trouble::System(said()),
            // The system has more names than those that say something to a person.
            code if code.len() > 2 && code.starts_with('E') && code.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) => Trouble::System(said()),
            _ => return None,
        })
    }

    /// One sentence for the person, which says what they can do where there is something. A path is not in it: the place that shows it knows
    /// what it is about. What stands below it in another's words is [`Trouble::detail`].
    pub fn words(&self, cx: &App) -> SharedString {
        t(cx, self.key())
    }

    /// What the system, Git or the core said, in English, where that says more than the sentence.
    pub fn detail(&self) -> Option<SharedString> {
        match self {
            Trouble::System(said) | Trouble::Git(said) | Trouble::NoPages(said) => Some(said.clone()).filter(|said| !said.is_empty()),
            Trouble::Damaged { because, .. } => because.detail(),
            _ => None,
        }
    }

    pub(crate) fn key(&self) -> &'static str {
        match self {
            Trouble::Unreachable => "Not connected",
            Trouble::Unknown => "The connection was lost. It is not known whether the change was made.",
            Trouble::Missing => "It is not there any more.",
            Trouble::Taken => "There is already something with that name.",
            Trouble::Denied => "The system does not allow it. Check the permissions of the file and its folder.",
            Trouble::Outside => "It is outside of the project folder, or the system does not allow Coy to open it.",
            Trouble::ReadOnlyDisk => "The disk is read-only, so nothing can be written to it.",
            Trouble::BadName => "This name cannot be used for a file.",
            Trouble::LongName => "This name is too long. Choose a shorter one.",
            Trouble::NotAFile => "This is not a file.",
            Trouble::NotAFolder => "This is not a folder.",
            Trouble::Full => "The disk is full, or your share of it is used up. Free some space, then try again.",
            Trouble::TooLong => "The text is too long to be saved here.",
            Trouble::Busy => "It is in use at the moment. Try again.",
            Trouble::Expired => "It took too long. Try again.",
            Trouble::Changed(_) | Trouble::ChangedKind => "File changed on disk.",
            Trouble::NoSafetyCopy => {
                "Coy could not keep a copy of the earlier text in its own folder, so nothing was written. Check the free space and the permissions there."
            }
            Trouble::Damaged { .. } => "It was written only in part, and the earlier text could not be brought back. Check the file and save it again.",
            Trouble::NoRepository => "The selected project is not a Git repository.",
            Trouble::NoGit => "Git is not installed on this computer.",
            Trouble::Slow => "Git took too long and was stopped. Try again.",
            Trouble::TooMuch => "This change is too large to display here.",
            Trouble::TooLarge => "This file is larger than 20 MB, so it is not shown here.",
            Trouble::NoShell => "This shell is not installed on this computer.",
            Trouble::NoOffice => "Microsoft Office or LibreOffice is needed to show this file.",
            Trouble::Protected => "This document is protected with a password.",
            Trouble::WrongPassword => "The password is not correct.",
            Trouble::Locked => "This file is password-protected and can't be previewed.",
            Trouble::NeedsOffice => "Previewing this password-protected file needs Microsoft Office.",
            Trouble::Broken => "The file is damaged.",
            Trouble::NoPages(_) => "Preview is unavailable for this file.",
            Trouble::Refused => "Coy could not do it.",
            Trouble::System(_) => "The system could not do it.",
            Trouble::Git(_) => "Git could not do it.",
        }
    }
}

/// A name in a folder.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Entry {
    pub name: String,
    /// Of a link: what it leads to.
    #[serde(rename = "dir")]
    pub is_folder: bool,
    #[serde(rename = "link", default)]
    pub is_link: bool,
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

/// A page of a document as a picture, and what the document was when it was drawn.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentPage {
    /// When the PDF was written that it is drawn from, and its size. The core makes that PDF anew of a document that has changed.
    pub mtime_ms: f64,
    pub size: u64,
    pub page_count: usize,
    /// The one that was asked for.
    pub pages: Vec<PagePicture>,
}

#[derive(Deserialize)]
pub struct PagePicture {
    pub width: u32,
    pub height: u32,
    /// A PNG.
    pub base64: String,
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

/// How many characters are read at a time. One of them takes six bytes of an answer at most, and the client takes none over 16 MB.
const WINDOW: usize = 1_000_000;
/// How many bytes are read at a time (`RANGE_MAX`).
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

    /// Looks for a text in all files. It alone does not work on when it is dropped: the core ends the search, which can take seconds.
    pub fn search(&self, options: Value) -> impl Future<Output = Answer<Value>> + Send + 'static + use<> {
        let (client, params) = (self.core.client.clone(), json!({ "root": self.folder.path(), "options": options }));
        let answer = self.core.spawn_while_wanted(async move { call(&client, "projectFs/searchText", params).await });
        async move { answer.await.unwrap_or(Err(Trouble::Unreachable)) }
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

    /// Which of these names in a folder Git ignores. In a folder without a repository it is none of them.
    pub fn ignored(&self, folder: &FilePath, names: Vec<String>) -> impl Future<Output = Answer<HashSet<String>>> + Send + 'static + use<> {
        let (client, params) = (self.core.client.clone(), json!({ "cwd": self.folder.path() }));
        let before = if folder.as_str().is_empty() { String::new() } else { format!("{}/", folder.as_str()) };
        self.run(async move { ignored(&client, params, &before, &names).await })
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

    /// Copies it into a folder, under the first of these names that is not taken. The answer is the name.
    pub fn copy_into(&self, path: &FilePath, folder: &FilePath, names: Vec<String>) -> impl Future<Output = Answer<String>> + Send + 'static + use<> {
        let (client, params) = (self.core.client.clone(), self.at_with(path, json!({ "targetDirRel": folder.as_str() })));
        self.run(async move { copy(&client, params, names).await })
    }

    /// Puts it into the system's bin.
    pub fn trash(&self, path: &FilePath) -> impl Future<Output = Answer<()>> + Send + 'static + use<> {
        self.done("projectFs/trash", self.at(path))
    }

    /// The bytes of a picture, by what its name ends with.
    pub fn picture(&self, path: &FilePath) -> impl Future<Output = Answer<Vec<u8>>> + Send + 'static + use<> {
        let (client, params) = (self.core.client.clone(), self.at(path));
        self.run(async move { in_parts(&client, "projectFs/previewRange", params).await?.ok_or(Trouble::Missing) })
    }

    /// A page of a document, from 0 on, as a picture of at most `width` points across. The first call for a document can take many seconds, for an
    /// office program is started.
    pub fn document_page(
        &self,
        path: &FilePath,
        page: usize,
        width: u32,
        password: Option<&str>,
    ) -> impl Future<Output = Answer<DocumentPage>> + Send + 'static + use<> {
        const METHOD: &str = "document/previewPages";
        let mut options = json!({ "pages": [page + 1], "maxWidth": width });
        if let Some(password) = password {
            options["password"] = json!(password);
        }
        let (client, params) = (self.core.client.clone(), self.at_with(path, json!({ "options": options })));
        self.run(async move { read(METHOD, call(&client, METHOD, params).await?) })
    }

    /// How the project wants the file edited, as the core gives it (`editorcfg.rs`).
    pub fn editor_settings(&self, path: &FilePath) -> impl Future<Output = Answer<Value>> + Send + 'static + use<> {
        self.call("projectFs/readEditorSettings", self.at(path))
    }

    /// What Git says of the folder's repository now. A view that shows it for longer follows [`super::watch::repository`].
    pub fn git_status(&self) -> impl Future<Output = Answer<GitStatus>> + Send + 'static + use<> {
        self.typed("git/status", json!({ "cwd": self.folder.path() }))
    }

    /// The patch of one file, named from the root of the repository on, or of what fits a pattern: what is staged, or what is not. It has the
    /// changes with `context` lines around them; with [`CONTEXT`] it is short however large the file is. Over 8 MB it is [`Trouble::TooMuch`].
    pub fn git_diff(&self, path: &str, staged: bool, context: usize) -> impl Future<Output = Answer<Patch>> + Send + 'static + use<> {
        let params = json!({ "cwd": self.folder.path(), "path": path, "staged": staged, "worktreeOnly": !staged, "untracked": false, "context": context });
        self.typed("git/diff", params)
    }

    /// A file as a commit has it (`rev` is its hash, `HEAD`, or `:0` for what is staged), named from the root of the repository on; `None` when
    /// it has none of that name. Over 20 MB it is [`Trouble::TooLarge`].
    pub fn committed(&self, rev: &str, path: &str) -> impl Future<Output = Answer<Option<Vec<u8>>>> + Send + 'static + use<> {
        let params = json!({ "cwd": self.folder.path(), "rev": rev, "path": path, "encoding": "base64" });
        let client = self.core.client.clone();
        self.run(async move { in_parts(&client, "git/showFile", params).await })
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
    serde_json::from_value(answer).map_err(|error| Trouble::unread(method, &error))
}

/// Reads a text window by window. The core holds the file as it was at the first, and forgets it when many others are read meanwhile:
/// then it is read once more from the start.
async fn read_text(client: &Client, params: Value) -> Answer<Content> {
    for again in [true, false] {
        match read_windows(client, &params).await {
            Err(Trouble::Expired | Trouble::Refused) if again => {}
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

async fn copy(client: &Client, mut params: Value, names: Vec<String>) -> Answer<String> {
    for name in names {
        params["name"] = json!(name);
        match call(client, "projectFs/copy", params.clone()).await {
            Err(Trouble::Taken) => {}
            answer => return answer.map(|_| name),
        }
    }
    Err(Trouble::Taken)
}

async fn ignored(client: &Client, mut params: Value, before: &str, names: &[String]) -> Answer<HashSet<String>> {
    /// The core takes no more with one call.
    const AT_ONCE: usize = 5_000;
    let mut ignored = HashSet::new();
    for some in names.chunks(AT_ONCE) {
        params["paths"] = some.iter().map(|name| format!("{before}{name}")).collect();
        let told = match call(client, "git/checkIgnore", params.clone()).await {
            Err(Trouble::NoRepository | Trouble::NoGit) => return Ok(HashSet::new()),
            told => told?,
        };
        let paths = told["ignored"].as_array().into_iter().flatten().filter_map(Value::as_str);
        ignored.extend(paths.filter_map(|path| path.strip_prefix(before)).map(str::to_owned));
    }
    Ok(ignored)
}

/// Reads a file in parts, for the client takes no message over 16 MB; `None` when there is none. When it changes meanwhile, it begins again.
async fn in_parts(client: &Client, method: &'static str, mut params: Value) -> Answer<Option<Vec<u8>>> {
    const ROUNDS: usize = 5;
    let (mut bytes, mut version, mut begun) = (Vec::new(), Value::Null, 1);
    loop {
        (params["offset"], params["length"]) = (json!(bytes.len()), json!(RANGE));
        let part = call(client, method, params.clone()).await?;
        if part.is_null() {
            return Ok(None);
        }
        if !version.is_null() && version != part["version"] {
            begun += 1;
            if begun > ROUNDS {
                return Err(Trouble::Busy);
            }
            (bytes, version) = (Vec::new(), Value::Null);
            continue;
        }
        version = part["version"].clone();
        let more = base64::engine::general_purpose::STANDARD.decode(part["data"].as_str().unwrap_or_default()).map_err(|error| {
            log::warn!("{method}: {error}");
            Trouble::Refused
        })?;
        let last = more.is_empty();
        bytes.extend(more);
        if last || bytes.len() as u64 >= part["size"].as_u64().unwrap_or_default() {
            return Ok(Some(bytes));
        }
    }
}

/// How many unchanged lines a patch has around a change.
pub const CONTEXT: usize = 3;
/// All of them.
pub const ALL_LINES: usize = 1_000_000;

/// What `git/diff` gives.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Patch {
    #[serde(rename = "diff")]
    pub text: String,
    /// Every line of the file is in it.
    #[serde(rename = "fullContext")]
    pub is_whole: bool,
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
    use crate::strings::tests::untranslated;

    fn refused(data: Value) -> Trouble {
        Trouble::of(&ClientError::Rpc(serde_json::from_value(json!({ "code": -32600, "message": "x", "data": data })).unwrap()))
    }

    /// Every code of a failed write and of Git that the core has for the workbench, and what is made of it. The names of the errors are the same
    /// on every system.
    fn codes() -> Vec<(&'static str, Trouble)> {
        use Trouble::*;
        let said = |code: &str| SharedString::from(format!("{code}: at '/w/x'"));
        vec![
            ("ENOSPC", Full),
            ("EACCES", Denied),
            ("EPERM", Denied),
            ("EROFS", ReadOnlyDisk),
            ("EINVAL", BadName),
            ("ENAMETOOLONG", LongName),
            ("ENOENT", Missing),
            ("ENOTDIR", Missing),
            ("EEXIST", Taken),
            ("alreadyExists", Taken),
            ("EBUSY", Busy),
            ("EMFILE", Busy),
            ("changed", ChangedKind),
            ("RECOVERY_STORAGE", NoSafetyCopy),
            ("io", System(said("io"))),
            ("NOT_A_REPOSITORY", NoRepository),
            ("COMMAND_FAILED", Git(said("COMMAND_FAILED"))),
            ("OUTPUT_TOO_LARGE", TooMuch),
            ("FILE_TOO_LARGE", TooLarge),
            ("CWD_NOT_FOUND", Missing),
            ("UNKNOWN_PROFILE", NoShell),
            ("OFFICE_PREVIEW_UNAVAILABLE", NoOffice),
            ("OFFICE_PREVIEW_PASSWORD_PROTECTED", Protected),
            ("OFFICE_PREVIEW_WRONG_PASSWORD", WrongPassword),
            ("OFFICE_PREVIEW_PASSWORD_UNSUPPORTED", Locked),
            ("OFFICE_PREVIEW_PASSWORD_NEEDS_OFFICE", NeedsOffice),
            ("OFFICE_PREVIEW_PASSWORD_CORRUPT", Broken),
            // And those that come with older calls, or seldom.
            ("notAFile", NotAFile),
            ("notADirectory", NotAFolder),
            ("tooLarge", TooLong),
            ("expired", Expired),
            ("GIT_TIMEOUT", Slow),
            ("EIO", System(said("EIO"))),
            ("somethingNew", Refused),
        ]
    }

    fn coded(code: &str, message: &str) -> Trouble {
        refused(json!({ "reason": "domainError", "domain": "workspace", "code": code, "message": message }))
    }

    #[test]
    fn every_code_of_the_core_is_one_trouble() {
        for (code, trouble) in codes() {
            assert_eq!(coded(code, &format!("{code}: at '/w/x'")), trouble, "{code}");
        }
        assert_eq!(refused(json!({ "reason": "permissionDenied", "method": "projectFs/readText", "origin": "local" })), Trouble::Outside);
        assert_eq!(refused(json!({ "reason": "preconditionFailed", "expected": "a", "actual": "b" })), Trouble::Changed("b".into()));
        assert_eq!(refused(json!({ "reason": "capabilityUnavailable", "capability": "git", "detail": "notFound" })), Trouble::NoGit);
        assert_eq!(refused(json!({ "reason": "invalidParams", "path": "x.params", "expected": "missing field `root`" })), Trouble::Refused);
        assert_eq!(refused(json!({ "reason": "methodNotFound", "method": "nope" })), Trouble::Refused);
        assert_eq!(Trouble::of(&ClientError::ConnectionLost), Trouble::Unreachable);
    }

    #[test]
    fn what_has_no_code_of_its_own_is_told_in_the_cores_words() {
        let of = |code: &str, message: Value| refused(json!({ "reason": "domainError", "domain": "document", "code": code, "message": message }));
        assert_eq!(of("FAILED", json!("Invalid PDF structure.")), Trouble::NoPages("Invalid PDF structure.".into()));
        assert_eq!(of("FAILED", json!("No password given")), Trouble::Locked);
        assert_eq!(of("HOST_EXITED", Value::Null).detail(), None);
        assert_eq!(of("ENOENT", json!("ENOENT: no such file or directory")), Trouble::Missing);
        assert_eq!(of("NO_PREVIEW_FOR_TYPE", json!("This file type has no built-in document preview.")), Trouble::Refused);
        assert_eq!(coded("FAILED", "why"), Trouble::Refused, "another part of the core");
    }

    #[test]
    fn the_words_of_others_stand_below_and_only_where_they_say_more() {
        let of = |code: &str| coded(code, "why not").detail();
        assert_eq!([of("COMMAND_FAILED"), of("io")], [Some("why not".into()), Some("why not".into())]);
        assert!(["ENOSPC", "RECOVERY_STORAGE", "somethingNew", "OUTPUT_TOO_LARGE", "UNKNOWN_PROFILE"].iter().all(|code| of(code).is_none()));
        assert_eq!(coded("COMMAND_FAILED", " \n").detail(), None);
    }

    #[test]
    fn a_file_that_did_not_get_its_text_back_is_told_of() {
        let one = coded("ENOSPC", "Save failed: No space left on device (os error 28). The original could not be restored.");
        assert_eq!(one, Trouble::Damaged { files: Vec::new(), because: Box::new(Trouble::Full) });
        let of_many = "Workspace edit failed: Input/output error. Not restored: [\"src/a.rs\", \"설정.md\"].";
        let because = Box::new(Trouble::System(of_many.into()));
        assert_eq!(coded("io", of_many), Trouble::Damaged { files: vec!["src/a.rs".into(), "설정.md".into()], because });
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
    fn every_trouble_has_words_in_every_catalog() {
        use Trouble::*;
        let others = [Unreachable, Unknown, Outside, Changed("".into()), NoPages("".into()), Damaged { files: Vec::new(), because: Box::new(Full) }, NoGit];
        let missing = untranslated(codes().iter().map(|(_, trouble)| trouble).chain(&others).map(Trouble::key));
        assert!(missing.is_empty(), "{missing:#?}");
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

    #[tokio::test]
    async fn a_copy_takes_the_next_name_when_one_is_taken() {
        let (client, conn, _) = connected().await;
        let copying = tokio::spawn(async move { copy(&client, json!({ "root": "/w", "rel": "a" }), vec!["a copy".into(), "a copy 2".into()]).await });
        let first = sent(&conn).await;
        let data = json!({ "reason": "domainError", "domain": "workspace", "code": "alreadyExists", "message": "taken" });
        conn.server_send(&json!({ "id": first["id"], "error": { "code": -32600, "message": "domainError", "data": data } }));
        let (_, second) = answered(&conn, json!({ "name": "a copy 2" })).await;
        assert_eq!((&first["params"]["name"], &second["name"]), (&json!("a copy"), &json!("a copy 2")));
        assert_eq!(copying.await.unwrap(), Ok("a copy 2".to_owned()));
    }

    #[tokio::test]
    async fn what_is_ignored_is_asked_from_the_folder_of_the_project_on() {
        let (client, conn, _) = connected().await;
        let names: Vec<String> = (0..5_001).map(|n| format!("f{n}")).collect();
        let asking = tokio::spawn(async move { ignored(&client, json!({ "cwd": "/w" }), "src/", &names).await });
        let (_, first) = answered(&conn, json!({ "ignored": ["src/f7"] })).await;
        let (method, second) = answered(&conn, json!({ "ignored": ["src/f5000"] })).await;
        assert_eq!((method.as_str(), first["paths"].as_array().unwrap().len(), &second["paths"]), ("git/checkIgnore", 5_000, &json!(["src/f5000"])));
        assert_eq!(asking.await.unwrap(), Ok(HashSet::from(["f7".to_owned(), "f5000".to_owned()])));
    }

    /// `HEAD` moves between two parts. What was read of the other version must not become part of this one.
    #[tokio::test]
    async fn a_file_that_changes_while_it_is_read_is_read_from_the_beginning() {
        let (client, conn, _) = connected().await;
        let reading = tokio::spawn(async move { in_parts(&client, "git/showFile", json!({ "path": "a.png" })).await });
        let part = |data: &str, version: &str| {
            let data = base64::engine::general_purpose::STANDARD.encode(data);
            json!({ "encoding": "base64", "size": 4, "version": version, "offset": 0, "data": data })
        };
        let mut offsets = Vec::new();
        for answer in [part("ab", "1"), part("CD", "2"), part("AB", "2"), part("CD", "2")] {
            offsets.push(answered(&conn, answer).await.1["offset"].clone());
        }
        assert_eq!(offsets, [0, 2, 0, 2]);
        assert_eq!(reading.await.unwrap(), Ok(Some(b"ABCD".to_vec())));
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
