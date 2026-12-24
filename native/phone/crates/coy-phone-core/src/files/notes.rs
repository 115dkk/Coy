//! What this phone alone knows of its files: where one it sends comes from, where one it received landed, and what the person wants that
//! the core has not heard yet. The core has the rest. Kept for each core in a small file, so that an app that was thrown out of the memory
//! goes on.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use mixdog_parcel::{Facts, Landed, Offer, OfferId};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use super::{FileFailure, Wish};
use crate::reach::hosts;

const VERSION: u32 = 2;

/// A file that is sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Sending {
    pub source: String,
    pub name: String,
    pub note: Option<String>,
    pub session: Option<String>,
    /// The version that is offered. `None` until somebody has looked.
    pub facts: Option<Facts>,
    /// Milliseconds since 1970, and no two alike.
    pub at: u64,
    /// The core has it in its book.
    pub is_heard: bool,
    /// It is not offered any more, for this reason.
    pub failed: Option<FileFailure>,
}

/// A file that is received: from the first byte, for there may be a partial file to throw away.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Receiving {
    pub offer: Offer,
    pub landed: Option<Landed>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Content {
    version: u32,
    #[serde(default)]
    pub sends: BTreeMap<OfferId, Sending>,
    #[serde(default)]
    pub receives: BTreeMap<OfferId, Receiving>,
    #[serde(default)]
    pub wishes: BTreeMap<OfferId, Vec<Wish>>,
}

#[derive(Clone, Debug)]
pub(super) struct Notes {
    folder: PathBuf,
    path: PathBuf,
}

impl Notes {
    /// The notes about the files of one core, in `folder`, which is made when it is missing.
    pub fn open(folder: PathBuf, core: &str) -> io::Result<Self> {
        fs::create_dir_all(&folder)?;
        // An id of the core's making, which names a file here.
        let core: String = core.chars().filter(char::is_ascii_alphanumeric).collect();
        let notes = Self { path: folder.join(format!("files.{core}.json")), folder };
        let _lock = hosts::lock_folder(&notes.folder)?;
        hosts::remove_unfinished(&notes.folder, &notes.path);
        Ok(notes)
    }

    /// Nothing when there is no file, or none that reads: the phone then only forgets where something came from.
    pub fn read(&self) -> io::Result<Content> {
        match fs::read(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Content::default()),
            text => Ok(serde_json::from_slice::<Content>(&text?).ok().filter(|content| content.version == VERSION).unwrap_or_default()),
        }
    }

    pub fn remove(&self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Two programs may share the folder, so each change begins with what is there now.
    pub fn change(&self, edit: impl FnOnce(&mut Content)) -> io::Result<Content> {
        let _lock = hosts::lock_folder(&self.folder)?;
        let before = self.read()?;
        let mut content = before.clone();
        edit(&mut content);
        content.version = VERSION;
        if content != before {
            hosts::replace(&self.folder, &self.path, &content)?;
        }
        Ok(content)
    }
}

/// A change of the notes. Made twice it is the same change.
pub(super) type Edit = Box<dyn Fn(&mut Content) + Send>;

/// How long a note that could not be written waits for another try, when nothing else is noted before.
const WRITE_AGAIN: Duration = Duration::from_secs(10);

enum Order {
    Write(Edit),
    Tell(oneshot::Sender<()>),
}

/// Writes the notes in their order on a thread of its own, so that whoever has something to note goes on at once. One that cannot be
/// written, on a phone whose memory is full for one, is kept and tried again: somebody may be sending a file away to make room.
#[derive(Clone)]
pub(super) struct Scribe(mpsc::Sender<Order>);

impl Scribe {
    pub fn new(notes: Notes) -> io::Result<Self> {
        let (orders, ordered) = mpsc::channel();
        std::thread::Builder::new().name("file notes".to_owned()).spawn(move || {
            let mut edits: Vec<Edit> = Vec::new();
            loop {
                let next = if edits.is_empty() { ordered.recv().map_err(RecvTimeoutError::from) } else { ordered.recv_timeout(WRITE_AGAIN) };
                if matches!(next, Err(RecvTimeoutError::Disconnected)) {
                    return;
                }
                // Everything that has come by now at once: a hundred photos are shared in one moment.
                let mut asked = Vec::new();
                for order in next.into_iter().chain(ordered.try_iter()) {
                    match order {
                        Order::Write(edit) => edits.push(edit),
                        Order::Tell(written) => asked.push(written),
                    }
                }
                if !edits.is_empty() && notes.change(|content| edits.iter().for_each(|edit| edit(content))).is_ok() {
                    edits.clear();
                }
                for written in asked {
                    let _ = written.send(());
                }
            }
        })?;
        Ok(Self(orders))
    }

    pub fn write(&self, edit: Edit) {
        let _ = self.0.send(Order::Write(edit));
    }

    /// Until everything that was given to it is on the disk, or could not be written.
    pub async fn is_done(&self) {
        let (tell, told) = oneshot::channel();
        if self.0.send(Order::Tell(tell)).is_ok() {
            let _ = told.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An app that is ended while it writes leaves the next version half done beside the last one.
    #[test]
    fn half_a_note_is_taken_away_at_the_next_start() {
        let folder = tempfile::tempdir().unwrap();
        let notes = Notes::open(folder.path().to_owned(), "a-1").unwrap();
        notes.change(|content| drop(content.wishes.insert(OfferId::from_bytes([1; 16]), vec![Wish::Pause]))).unwrap();
        let half = tempfile::Builder::new().prefix("files.a1.json.").tempfile_in(folder.path()).unwrap().keep().unwrap().1;
        fs::write(folder.path().join("files.a2.json"), "of another core").unwrap();
        assert_eq!(Notes::open(folder.path().to_owned(), "a-1").unwrap().read().unwrap().wishes.len(), 1);
        assert!(!half.exists() && folder.path().join("files.a2.json").exists());
    }
}
