//! Prompts that were begun and not sent yet. Each is kept on this computer a moment after the last key, so that it is there again when the
//! window was closed, the program was quit or it crashed: for each session, and for the new tasks of each folder. It goes once it is sent or
//! emptied.
//!
//! It is the person's own text. It lies in Coy's home beside the desktop's preferences (`desktop-drafts/`), where nobody else can read it, never
//! in the project, and the core hears nothing of it before it is sent. Each draft is a folder of its own with `draft.json` and a file for each
//! thing that is attached, which is written once and not with every letter. A thread of its own writes, one draft after another; a file is made
//! beside its place and then takes it, so that a crash leaves the text of before or the new one.
//!
//! Two new tasks of one folder have two drafts, and what stands in a field of one window comes into none of another one. The windows of the program
//! share the drafts, and a tab that goes lets go of its own. Another program, as a version from before all windows were of one, is kept away by a
//! lock on each draft, which the system takes away when the program ends in whatever way.

#![allow(clippy::disallowed_methods, reason = "the drafts have a thread of their own; at the start and at the end the window waits for it")]

use std::collections::{HashMap, HashSet};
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
/// What a crash has left is older than this when Coy looks for it. Nothing is lost by finding it a day later.
const LEFT_BEHIND: Duration = Duration::from_secs(60 * 60);
const FOLDER: &str = "desktop-drafts";
const DRAFT: &str = "draft.json";
/// What the lock on a draft has behind its name.
const LOCKED: &str = ".lock";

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

/// The drafts of the program.
#[derive(Default)]
pub struct Drafts {
    /// `None` without a home folder: nothing is kept then.
    folder: Option<PathBuf>,
    /// Those that stand in a field of one of the windows, each with its lock.
    held: HashMap<String, Lock>,
    writer: Option<mpsc::Sender<Job>>,
}

impl Global for Drafts {}

enum Job {
    Keep(String, Draft, Vec<Attachment>),
    /// With the lock on it, so that no other program takes it before it is gone.
    Forget(String, Option<Lock>),
    /// Says when all that was asked for before is done.
    Tell(mpsc::Sender<()>),
}

impl Drafts {
    /// Those of the process's Coy home.
    pub fn load() -> Drafts {
        Folders::from_process().map(|folders| Drafts::in_home(&folders.coy_home)).unwrap_or_default()
    }

    fn in_home(home: &Path) -> Drafts {
        let folder = home.join(FOLDER);
        let (writer, jobs) = mpsc::channel();
        let own = folder.clone();
        let started = std::thread::Builder::new().name("drafts".into()).spawn(move || write(&own, jobs));
        let writer = started.inspect_err(|error| log::warn!("drafts are not kept: {error}")).ok().map(|_| writer);
        Drafts { folder: Some(folder), held: HashMap::new(), writer }
    }

    /// The newest draft of `owner` that stands in no field, in whichever window, for one. Of a new task that also is one that did not
    /// know yet where it would work.
    pub fn take(&mut self, owner: &Owner) -> Option<Found> {
        let folder = self.folder.clone()?;
        let mut there = read(&folder);
        there.retain(|(id, draft)| {
            !self.held.contains_key(id) && (draft.owner == *owner || draft.owner == Owner::Somewhere && matches!(owner, Owner::NewTask(_)))
        });
        there.sort_by_key(|(_, draft)| (draft.owner == *owner, draft.at));
        while let Some((id, _)) = there.pop() {
            let Some(lock) = lock(&folder, &id) else { continue };
            // Another program may have written or sent it before it let go.
            let Some(Draft { text, attached, .. }) = read_one(&folder.join(&id)) else { continue };
            self.held.insert(id.clone(), lock);
            return Some(Found { folder: folder.join(&id), id, text, attached });
        }
        None
    }

    /// Where the new task was to work whose draft is the newest.
    pub fn last_place(&self) -> Option<Place> {
        let places = read(self.folder.as_ref()?).into_iter().filter_map(|(_, draft)| match draft.owner {
            Owner::NewTask(Some(folder)) => Some((draft.at, Place::Folder(folder))),
            Owner::NewTask(None) => Some((draft.at, Place::NoProject)),
            _ => None,
        });
        places.max_by_key(|(at, _)| *at).map(|(_, place)| place)
    }

    /// Keeps what stands in a field, under the name that it was kept under before, or under a new one.
    pub fn keep(&mut self, id: Option<String>, owner: Owner, prompt: Prompt) -> Option<String> {
        self.writer.as_ref()?;
        let id = id.unwrap_or_else(new_id);
        if !self.held.contains_key(&id)
            && let Some(lock) = self.folder.as_ref().and_then(|folder| lock(folder, &id))
        {
            self.held.insert(id.clone(), lock);
        }
        // The writer finds names for what is attached.
        let draft = Draft { owner, text: prompt.text, attached: Vec::new(), at: chrono::Utc::now().timestamp_millis() };
        self.tell(Job::Keep(id.clone(), draft, prompt.attachments));
        Some(id)
    }

    /// It was sent, or the field is empty.
    pub fn forget(&mut self, id: &str) {
        let lock = self.held.remove(id);
        self.tell(Job::Forget(id.to_owned(), lock));
    }

    /// The session is gone, and its draft with it. Another program that has it in a field hears of that by itself.
    pub fn forget_session(&mut self, thread: &str) {
        let Some(folder) = self.folder.clone() else { return };
        self.flush();
        let owner = Owner::Session(thread.to_owned());
        for (id, _) in read(&folder).into_iter().filter(|(_, draft)| draft.owner == owner) {
            if !self.held.contains_key(&id) {
                let Some(lock) = lock(&folder, &id) else { continue };
                self.held.insert(id.clone(), lock);
            }
            self.forget(&id);
        }
    }

    /// The field that it stood in is closed. It is there for the next one that asks, in this window or another.
    pub fn let_go(&mut self, id: &str) {
        self.flush();
        self.held.remove(id);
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
    // Another program of Coy may make one in the same millisecond.
    format!("{:x}-{:x}-{:x}", chrono::Utc::now().timestamp_millis(), std::process::id(), MADE.fetch_add(1, Ordering::Relaxed))
}

/// All that are on the disk, each with its name.
fn read(folder: &Path) -> Vec<(String, Draft)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.filter(|entry| entry.path().is_dir()).filter_map(|entry| Some((entry.file_name().into_string().ok()?, read_one(&entry.path())?))).collect()
}

fn lock_of(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}{LOCKED}"))
}

/// A draft is held by whoever has this.
struct Lock(fs::File);

impl Drop for Lock {
    /// To close the file is not enough: a program that is started at this moment has it too, until it has become that program.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Holds a draft for this program. `None` while another one holds it.
fn lock(folder: &Path, id: &str) -> Option<Lock> {
    let locked = make_folder(folder).and_then(|()| own_file(&lock_of(folder, id)));
    let file = locked.inspect_err(|error| log::warn!("drafts: one cannot be held: {error}")).ok()?;
    match file.try_lock() {
        Err(fs::TryLockError::WouldBlock) => None,
        // On a disk that knows no locks everybody has it.
        Ok(()) | Err(fs::TryLockError::Error(_)) => Some(Lock(file)),
    }
}

/// `None` for one that cannot be read. It stays where it is: it may be of a later version.
fn read_one(folder: &Path) -> Option<Draft> {
    let bytes = fs::read(folder.join(DRAFT)).ok()?;
    serde_json::from_slice(&bytes).inspect_err(|error| log::warn!("drafts: {} is not read: {error}", folder.display())).ok()
}

/// Takes away what a crash has left: the folder of a draft that was not written yet or was being taken away, with all that is attached, and
/// locks of drafts that are gone. Nobody can read these again. What another program holds is about to be written, and one that is only just making
/// its lock does not hold it yet: whatever is younger than `age` stays for a later start.
fn sweep(folder: &Path, age: Duration) {
    let id = |entry: fs::DirEntry| {
        let name = entry.file_name().into_string().ok()?;
        name.strip_suffix(LOCKED).map(str::to_owned).or_else(|| entry.path().is_dir().then_some(name))
    };
    let ids: HashSet<String> = fs::read_dir(folder).into_iter().flatten().flatten().filter_map(id).collect();
    for id in ids {
        let own = folder.join(&id);
        let is_there = || own.join(DRAFT).try_exists().unwrap_or(true);
        let is_young = |path: &Path| {
            let made = fs::metadata(path).and_then(|file| file.modified());
            made.map_or_else(|error| error.kind() != io::ErrorKind::NotFound, |at| at.elapsed().map_or(true, |since| since < age))
        };
        if is_there() || is_young(&own) || is_young(&lock_of(folder, &id)) {
            continue;
        }
        let Ok(file) = own_file(&lock_of(folder, &id)) else { continue };
        if file.try_lock().is_ok() && !is_there() {
            take_away(folder, &id, Some(Lock(file)));
        }
    }
}

/// The text goes first: what is left after a crash is no draft any more.
fn take_away(folder: &Path, id: &str, lock: Option<Lock>) {
    let own = folder.join(id);
    let gone = |result: io::Result<()>| match result {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    };
    let done = patiently(|| gone(fs::remove_file(own.join(DRAFT)))).and_then(|()| patiently(|| gone(fs::remove_dir_all(&own))));
    if let Err(error) = done {
        return log::warn!("drafts: one stays though it is done: {error}");
    }
    drop(lock);
    let _ = fs::remove_file(lock_of(folder, id));
}

/// On Windows a file cannot be replaced or removed while another program looks through it, as one that searches for viruses does with each
/// that is new. That is over in a moment.
fn patiently(act: impl Fn() -> io::Result<()>) -> io::Result<()> {
    for pause in [10, 50, 200] {
        match act() {
            Err(error) if cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied => std::thread::sleep(Duration::from_millis(pause)),
            done => return done,
        }
    }
    act()
}

/// Writes what it is told to until nobody can tell it anything any more.
fn write(folder: &Path, jobs: mpsc::Receiver<Job>) {
    sweep(folder, LEFT_BEHIND);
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
            Job::Forget(id, lock) => {
                written.remove(&id);
                take_away(folder, &id, lock);
            }
            Job::Tell(done) => drop(done.send(())),
        }
    }
}

/// Writes one draft. What is attached goes first, and what is not attached any more goes last. When there is no room for something that is
/// attached, the text is kept all the same and names it, so that the person hears later that it is missing.
fn keep(folder: &Path, mut draft: Draft, attachments: Vec<Attachment>, written: &mut Vec<(Attachment, String)>) -> io::Result<()> {
    make_folder(folder)?;
    for attachment in attachments {
        let (kind, mime, bytes) = attachment.kept();
        let same = |(known, _): &&(Attachment, String)| std::ptr::eq(known.kept().2, bytes);
        let file = match written.iter().find(same) {
            Some((_, file)) => file.clone(),
            None => {
                let file = new_id();
                match put(&folder.join(&file), bytes) {
                    // Remembered at once: were the text not written after it, each further letter would write it once more.
                    Ok(()) => written.push((attachment.clone(), file.clone())),
                    // The next letter tries it again.
                    Err(error) => log::warn!("drafts: an attachment was not kept: {error}"),
                }
                file
            }
        };
        draft.attached.push(Attached { name: attachment.name.to_string(), kind, mime: mime.to_owned(), file });
    }
    put(&folder.join(DRAFT), &serde_json::to_vec(&draft)?)?;
    written.retain(|(_, file)| draft.attached.iter().any(|attached| attached.file == *file));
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

/// An empty file that nobody else can read.
fn own_file(path: &Path) -> io::Result<fs::File> {
    let mut opening = fs::OpenOptions::new();
    opening.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opening, 0o600);
    opening.open(path)
}

/// Writes a file that nobody else can read, and puts it into its place in one step.
fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let beside = path.with_extension("new");
    let mut file = own_file(&beside)?;
    // After a power cut the name could stand for an empty file otherwise.
    let written = file.write_all(bytes).and_then(|()| file.sync_data());
    drop(file);
    // What does not get its place goes: half a picture would take the room that the text still has.
    written.and_then(|()| patiently(|| fs::rename(&beside, path))).inspect_err(|_| drop(fs::remove_file(&beside)))
}

#[cfg(test)]
mod kept;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attachments::long_text;

    fn prompt(text: &str, attachments: Vec<Attachment>) -> Prompt {
        Prompt { text: text.into(), attachments, lost: false }
    }

    fn drafts(folder: &tempfile::TempDir) -> Drafts {
        Drafts::in_home(folder.path())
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
        let mut second = drafts(&folder);
        assert!(second.take(&owner).is_none(), "it stands in a field of another window");
        drop(one);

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
        drop(one);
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
        drop(one);
        let back = drafts(&folder).take(&owner).unwrap().prompt();
        assert_eq!((back.attachments.len(), back.lost), (0, true));
    }

    /// The files of a draft but its text.
    fn attached_files(own: &Path) -> Vec<PathBuf> {
        fs::read_dir(own).unwrap().flatten().map(|entry| entry.path()).filter(|path| !path.ends_with(DRAFT)).collect()
    }

    #[test]
    fn a_text_that_cannot_be_written_does_not_make_the_folder_grow() {
        let folder = tempfile::tempdir().unwrap();
        let mut one = drafts(&folder);
        let owner = in_a("a");
        let own = folder.path().join(FOLDER).join("x");
        // Nothing can take the place of a folder that has something in it.
        fs::create_dir_all(own.join(DRAFT).join("in the way")).unwrap();
        let picture = long_text(&"a".repeat(2_000)).unwrap();
        for text in ["o", "on", "one"] {
            one.keep(Some("x".into()), owner.clone(), prompt(text, vec![picture.clone()]));
        }
        one.flush();
        assert_eq!(attached_files(&own).len(), 1, "{:?}", attached_files(&own));
        fs::remove_dir_all(own.join(DRAFT)).unwrap();
        one.keep(Some("x".into()), owner.clone(), prompt("one", vec![picture]));
        one.flush();
        drop(one);
        let back = drafts(&folder).take(&owner).unwrap().prompt();
        assert_eq!((back.text.as_str(), back.attachments.len(), back.lost), ("one", 1, false));
    }

    #[test]
    fn what_a_crash_left_half_made_goes_and_what_is_held_stays() {
        let folder = tempfile::tempdir().unwrap();
        let all = folder.path().join(FOLDER);
        let half = |id: &str| {
            fs::create_dir_all(all.join(id)).unwrap();
            fs::write(all.join(id).join("picture"), "x").unwrap();
        };
        ["left", "held"].into_iter().for_each(half);
        fs::write(all.join("nothing.lock"), "").unwrap();
        let held = lock(&all, "held").unwrap();
        // One of a later version, which nobody here can read.
        fs::create_dir_all(all.join("later")).unwrap();
        fs::write(all.join("later").join(DRAFT), "{}").unwrap();
        let names = || {
            let mut names: Vec<_> = fs::read_dir(&all).unwrap().flatten().map(|entry| entry.file_name().into_string().unwrap()).collect();
            names.sort();
            names
        };
        drafts(&folder).flush();
        assert_eq!(names(), ["held", "held.lock", "later", "left", "nothing.lock"], "they may be another window's, which is at work on them");
        sweep(&all, Duration::ZERO);
        assert_eq!(names(), ["held", "held.lock", "later"]);
        drop(held);
    }

    /// As a program that is started just then has all files that are open.
    #[test]
    fn one_that_was_let_go_is_free_while_somebody_still_has_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let held = lock(folder.path(), "x").unwrap();
        let copy = held.0.try_clone().unwrap();
        assert!(lock(folder.path(), "x").is_none());
        drop(held);
        assert!(lock(folder.path(), "x").is_some());
        drop(copy);
    }

    #[test]
    fn one_that_was_sent_is_taken_by_no_other_window() {
        let folder = tempfile::tempdir().unwrap();
        let owner = Owner::Session("sess_a".into());
        let (mut one, mut second) = (drafts(&folder), drafts(&folder));
        for _ in 0..50 {
            let id = one.keep(None, owner.clone(), prompt("sent", vec![long_text(&"y".repeat(2_000)).unwrap()])).unwrap();
            one.flush();
            one.forget(&id);
            assert!(second.take(&owner).is_none());
            one.flush();
        }
    }

    /// Each window looks for what a crash has left while it starts, and the other one is written in at that moment.
    #[test]
    fn a_window_that_starts_leaves_what_is_just_begun_in_another_one_alone() {
        let owner = Owner::Session("sess_a".into());
        for _ in 0..200 {
            let folder = tempfile::tempdir().unwrap();
            let (mut one, mut second) = (drafts(&folder), drafts(&folder));
            let id = one.keep(None, owner.clone(), prompt("begun", Vec::new())).unwrap();
            assert!(one.held.contains_key(&id));
            one.flush();
            assert!(second.take(&owner).is_none());
        }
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
