//! Prompts that were begun and not sent yet. Each is kept on this computer a moment after the last key, so that it is there again when the
//! window was closed, the program was quit or it crashed: for each session, and for the new tasks of each folder. It goes once it is sent or
//! emptied.
//!
//! It is the person's own text. It lies in Coy's home beside the desktop's preferences (`desktop-drafts/`), where nobody else can read it, never
//! in the project, and the core hears nothing of it before it is sent. Each draft is a folder of its own with `draft.json` and a file for each
//! thing that is attached, which is written once and not with every letter. A thread of its own writes, one draft after another; a file is made
//! beside its place and then takes it, so that a crash leaves the text of before or the new one.
//!
//! Two new tasks of one folder have two drafts: nothing is ever written over that somebody else has in a field.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use gpui_kit::Global;
use serde::{Deserialize, Serialize};

use crate::attachments::{Attachment, Kept, Prompt};
use crate::import_gate::Folders;
use crate::project::Place;

/// How long after the first letter it is written, with all that was typed until then.
pub const SOON: Duration = Duration::from_millis(500);
/// How long the program waits for the disk before it ends.
const PATIENCE: Duration = Duration::from_secs(3);
/// In Coy's home.
const FOLDER: &str = "desktop-drafts";
const DRAFT: &str = "draft.json";

/// Whose draft it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Owner {
    Session(String),
    /// A task that has not begun, in this folder; `None` in no project.
    NewTask(Option<String>),
    /// One of which it was not known yet where it would work.
    Somewhere,
}

impl Owner {
    pub fn new_task(place: Option<&Place>) -> Owner {
        place.map_or(Owner::Somewhere, |place| Owner::NewTask(place.folder().map(str::to_owned)))
    }
}

/// What is attached, as `draft.json` names it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Attached {
    name: String,
    kind: Kept,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    mime: String,
    file: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Draft {
    owner: Owner,
    text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    attached: Vec<Attached>,
    /// When it was written last, in milliseconds.
    at: i64,
}

/// A draft that was taken into a field.
pub struct Found {
    pub id: String,
    pub text: String,
    attached: Vec<Attached>,
    folder: PathBuf,
}

impl Found {
    pub fn has_attachments(&self) -> bool {
        !self.attached.is_empty()
    }

    /// With all that is attached. It reads files, so it is work for beside the window.
    pub fn prompt(self) -> Prompt {
        let read = |it: &Attached| {
            let path = self.folder.join(&it.file);
            let bytes = fs::read(&path).inspect_err(|error| log::warn!("drafts: {} cannot be read: {error}", path.display())).ok()?;
            Attachment::kept_as(&it.name, it.kind, &it.mime, bytes)
        };
        let all: Vec<_> = self.attached.iter().map(read).collect();
        Prompt { text: self.text, lost: all.iter().any(Option::is_none), attachments: all.into_iter().flatten().collect() }
    }
}

struct Known {
    id: String,
    draft: Draft,
    /// It stands in a field of this window.
    held: bool,
}

/// The drafts of the program.
#[derive(Default)]
pub struct Drafts {
    /// `None` without a home folder: nothing is kept then.
    folder: Option<PathBuf>,
    known: Vec<Known>,
    writer: Option<mpsc::Sender<Job>>,
}

impl Global for Drafts {}

enum Job {
    Keep(String, Draft, Vec<Attachment>),
    Forget(String),
    /// Says when all that was asked for before is done.
    Tell(mpsc::Sender<()>),
}

impl Drafts {
    /// Those of the process's Coy home.
    pub fn load() -> Drafts {
        Folders::from_process().map(|folders| Drafts::of(folders.coy_home.join(FOLDER))).unwrap_or_default()
    }

    fn of(folder: PathBuf) -> Drafts {
        let known = read(&folder);
        let (writer, jobs) = mpsc::channel();
        let own = folder.clone();
        let started = std::thread::Builder::new().name("drafts".into()).spawn(move || write(&own, jobs));
        Drafts { folder: Some(folder), known, writer: started.inspect_err(|error| log::warn!("drafts are not kept: {error}")).ok().map(|_| writer) }
    }

    /// The newest draft of `owner` that stands in no field, for one. Of a new task that also is one that did not know yet where it would work.
    pub fn take(&mut self, owner: &Owner) -> Option<Found> {
        let folder = self.folder.clone()?;
        let newest = |owner: &Owner| {
            let own = self.known.iter().enumerate().filter(|(_, known)| !known.held && known.draft.owner == *owner);
            own.max_by_key(|(_, known)| known.draft.at).map(|(at, _)| at)
        };
        let at = newest(owner).or_else(|| if matches!(owner, Owner::NewTask(_)) { newest(&Owner::Somewhere) } else { None })?;
        let known = &mut self.known[at];
        known.held = true;
        let Draft { text, attached, .. } = known.draft.clone();
        Some(Found { folder: folder.join(&known.id), id: known.id.clone(), text, attached })
    }

    /// Where the new task was to work whose draft is the newest.
    pub fn last_place(&self) -> Option<Place> {
        let newest = self.known.iter().filter(|known| matches!(known.draft.owner, Owner::NewTask(_))).max_by_key(|known| known.draft.at)?;
        match &newest.draft.owner {
            Owner::NewTask(Some(folder)) => Some(Place::Folder(folder.clone())),
            _ => Some(Place::NoProject),
        }
    }

    /// Keeps what stands in a field, under the name that it was kept under before, or under a new one.
    pub fn keep(&mut self, id: Option<String>, owner: Owner, prompt: Prompt) -> Option<String> {
        self.writer.as_ref()?;
        let id = id.unwrap_or_else(new_id);
        // The writer finds names for what is attached.
        let draft = Draft { owner, text: prompt.text, attached: Vec::new(), at: chrono::Utc::now().timestamp_millis() };
        match self.known.iter_mut().find(|known| known.id == id) {
            Some(known) => (known.draft, known.held) = (draft.clone(), true),
            None => self.known.push(Known { id: id.clone(), draft: draft.clone(), held: true }),
        }
        self.tell(Job::Keep(id.clone(), draft, prompt.attachments));
        Some(id)
    }

    /// It was sent, or the field is empty.
    pub fn forget(&mut self, id: &str) {
        self.known.retain(|known| known.id != id);
        self.tell(Job::Forget(id.to_owned()));
    }

    /// The session is gone, and its draft with it.
    pub fn forget_session(&mut self, thread: &str) {
        let owner = Owner::Session(thread.to_owned());
        for id in self.known.iter().filter(|known| known.draft.owner == owner).map(|known| known.id.clone()).collect::<Vec<_>>() {
            self.forget(&id);
        }
    }

    /// The field that it stood in is closed. Its files are read anew when it is taken once more, for the names of what is attached are the
    /// writer's.
    pub fn let_go(&mut self, id: &str) {
        self.flush();
        let Some(folder) = &self.folder else { return };
        if let Some(at) = self.known.iter().position(|known| known.id == id) {
            match read_one(&folder.join(id)) {
                Some(draft) => (self.known[at].draft, self.known[at].held) = (draft, false),
                None => drop(self.known.remove(at)),
            }
        }
    }

    /// Waits until everything is on the disk.
    pub fn flush(&self) {
        let (done, told) = mpsc::channel();
        self.tell(Job::Tell(done));
        if self.writer.is_some() && told.recv_timeout(PATIENCE).is_err() {
            log::warn!("drafts: the disk did not take them in time");
        }
    }

    fn tell(&self, job: Job) {
        if let Some(writer) = &self.writer {
            let _ = writer.send(job);
        }
    }
}

fn new_id() -> String {
    static MADE: AtomicU64 = AtomicU64::new(0);
    // Another window of Coy may make one in the same millisecond.
    format!("{:x}-{:x}-{:x}", chrono::Utc::now().timestamp_millis(), std::process::id(), MADE.fetch_add(1, Ordering::Relaxed))
}

fn read(folder: &Path) -> Vec<Known> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let known = |entry: fs::DirEntry| Some(Known { id: entry.file_name().into_string().ok()?, draft: read_one(&entry.path())?, held: false });
    entries.filter_map(known).collect()
}

/// `None` for one that cannot be read. It stays where it is: it may be of a later version.
fn read_one(folder: &Path) -> Option<Draft> {
    let bytes = fs::read(folder.join(DRAFT)).ok()?;
    serde_json::from_slice(&bytes).inspect_err(|error| log::warn!("drafts: {} is not read: {error}", folder.display())).ok()
}

/// Writes what it is told to until nobody can tell it anything any more.
fn write(folder: &Path, jobs: mpsc::Receiver<Job>) {
    // What is attached to each draft, and in which file it is.
    let mut written: HashMap<String, Vec<(Attachment, String)>> = HashMap::new();
    for job in jobs {
        match job {
            Job::Keep(id, draft, attachments) => {
                let known = written.entry(id.clone()).or_default();
                if let Err(error) = keep(&folder.join(&id), draft, attachments, known) {
                    log::warn!("drafts: one was not kept: {error}");
                }
            }
            Job::Forget(id) => {
                written.remove(&id);
                match fs::remove_dir_all(folder.join(&id)) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => log::warn!("drafts: one stays though it is done: {error}"),
                    _ => {}
                }
            }
            Job::Tell(done) => drop(done.send(())),
        }
    }
}

/// Writes one draft. What is attached goes first, and what is not attached any more goes last. When there is no room for something that is
/// attached, the text is kept all the same and names it, so that the person hears later that it is missing.
fn keep(folder: &Path, mut draft: Draft, attachments: Vec<Attachment>, written: &mut Vec<(Attachment, String)>) -> io::Result<()> {
    make_folder(folder)?;
    let mut now = Vec::new();
    for attachment in attachments {
        let (kind, mime, bytes) = attachment.kept();
        let same = |(known, _): &&(Attachment, String)| std::ptr::eq(known.kept().2, bytes);
        let file = match written.iter().find(same) {
            Some((_, file)) => file.clone(),
            None => {
                let file = new_id();
                if let Err(error) = put(&folder.join(&file), bytes) {
                    log::warn!("drafts: an attachment was not kept: {error}");
                }
                file
            }
        };
        draft.attached.push(Attached { name: attachment.name.to_string(), kind, mime: mime.to_owned(), file: file.clone() });
        now.push((attachment, file));
    }
    put(&folder.join(DRAFT), &serde_json::to_vec(&draft)?)?;
    *written = now;
    for entry in fs::read_dir(folder)?.flatten() {
        let name = entry.file_name();
        if name != DRAFT && !written.iter().any(|(_, file)| name == file.as_str()) {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// A folder that nobody else can look into.
fn make_folder(folder: &Path) -> io::Result<()> {
    let mut making = fs::DirBuilder::new();
    making.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut making, 0o700);
    making.create(folder)
}

/// Writes a file that nobody else can read, and puts it into its place in one step.
fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let beside = path.with_extension("new");
    let mut opening = fs::OpenOptions::new();
    opening.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opening, 0o600);
    let mut file = opening.open(&beside)?;
    file.write_all(bytes)?;
    // After a power cut the name could stand for an empty file otherwise.
    file.sync_data()?;
    drop(file);
    fs::rename(&beside, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attachments::long_text;

    fn prompt(text: &str, attachments: Vec<Attachment>) -> Prompt {
        Prompt { text: text.into(), attachments, lost: false }
    }

    fn drafts(folder: &tempfile::TempDir) -> Drafts {
        Drafts::of(folder.path().join(FOLDER))
    }

    fn in_a(name: &str) -> Owner {
        Owner::NewTask(Some(format!("/w/{name}")))
    }

    #[test]
    fn a_prompt_that_was_begun_is_there_in_the_next_run() {
        let folder = tempfile::tempdir().unwrap();
        let mut one = drafts(&folder);
        let owner = Owner::Session("sess_a".into());
        let log = long_text(&"줄\n".repeat(900)).unwrap();
        let id = one.keep(None, owner.clone(), prompt("반쯤 쓴", vec![log.clone()]));
        assert_eq!(one.keep(id.clone(), owner.clone(), prompt("반쯤 쓴 글", vec![log])), id);
        one.flush();

        let mut next = drafts(&folder);
        assert!(next.take(&Owner::Session("sess_b".into())).is_none());
        let found = next.take(&owner).unwrap();
        assert_eq!((Some(&found.id), found.has_attachments()), (id.as_ref(), true));
        let back = found.prompt();
        assert_eq!((back.text.as_str(), back.attachments.len(), back.lost), ("반쯤 쓴 글", 1, false));
        assert_eq!(back.attachments[0].kept().2.len(), "줄\n".repeat(900).len());
        assert!(next.take(&owner).is_none(), "it stands in a field already");

        // It is sent.
        next.forget(&id.unwrap());
        next.flush();
        assert!(drafts(&folder).take(&owner).is_none());
        assert_eq!(fs::read_dir(folder.path().join(FOLDER)).unwrap().count(), 0);
    }

    #[test]
    fn the_new_tasks_of_a_folder_do_not_take_each_others_place() {
        let folder = tempfile::tempdir().unwrap();
        let mut one = drafts(&folder);
        for (owner, text) in [(in_a("a"), "first"), (in_a("b"), "of b"), (in_a("a"), "second"), (Owner::Somewhere, "anywhere")] {
            one.keep(None, owner, prompt(text, Vec::new()));
            std::thread::sleep(Duration::from_millis(2));
        }
        one.flush();
        let mut next = drafts(&folder);
        assert_eq!(next.last_place(), Some(Place::Folder("/w/a".into())));
        let texts: Vec<_> = std::iter::from_fn(|| next.take(&in_a("a"))).map(|found| found.text).collect();
        assert_eq!(texts, ["second", "first", "anywhere"], "and nobody loses the one that did not know where it would work");
        assert_eq!(next.take(&in_a("b")).unwrap().text, "of b");
    }

    #[test]
    fn a_tab_that_was_closed_leaves_its_draft() {
        let folder = tempfile::tempdir().unwrap();
        let mut drafts = drafts(&folder);
        let owner = Owner::Session("sess_a".into());
        let id = drafts.keep(None, owner.clone(), prompt("x", vec![long_text(&"y".repeat(2_000)).unwrap()])).unwrap();
        drafts.let_go(&id);
        assert_eq!(drafts.take(&owner).unwrap().prompt().attachments.len(), 1);
        drafts.forget_session("sess_a");
        drafts.flush();
        assert!(drafts.take(&owner).is_none() && fs::read_dir(folder.path().join(FOLDER)).unwrap().next().is_none());
    }

    #[test]
    fn what_is_not_attached_any_more_goes_and_what_is_missing_is_told_of() {
        let folder = tempfile::tempdir().unwrap();
        let mut one = drafts(&folder);
        let owner = in_a("a");
        let [a, b] = ["a", "b"].map(|sign| long_text(&sign.repeat(2_000)).unwrap());
        let id = one.keep(None, owner.clone(), prompt("", vec![a.clone(), b.clone()])).unwrap();
        one.keep(Some(id.clone()), owner.clone(), prompt("", vec![b]));
        one.flush();
        let own = folder.path().join(FOLDER).join(&id);
        let files: Vec<_> = fs::read_dir(&own).unwrap().flatten().map(|entry| entry.path()).filter(|path| !path.ends_with(DRAFT)).collect();
        assert_eq!((files.len(), fs::read(&files[0]).unwrap()), (1, "b".repeat(2_000).into_bytes()));
        fs::remove_file(&files[0]).unwrap();
        let back = drafts(&folder).take(&owner).unwrap().prompt();
        assert_eq!((back.attachments.len(), back.lost), (0, true));
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let mut one = drafts(&folder);
        let id = one.keep(None, Owner::Somewhere, prompt("secret", Vec::new())).unwrap();
        one.flush();
        let mode = |path: PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let all = folder.path().join(FOLDER);
        assert_eq!([mode(all.clone()), mode(all.join(&id)), mode(all.join(&id).join(DRAFT))], [0o700, 0o700, 0o600]);
    }
}
