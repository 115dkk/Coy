//! What this phone alone knows of its files: where one it sends comes from, where one it received landed, and what the person wants that
//! the core has not heard yet. The core has the rest. Kept for each core in a small file, so that an app that was thrown out of the memory
//! goes on.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc;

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
        Ok(Self { path: folder.join(format!("files.{core}.json")), folder })
    }

    /// Nothing when there is no file, or none that reads: the phone then only forgets where something came from.
    pub fn read(&self) -> io::Result<Content> {
        match fs::read(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Content::default()),
            text => Ok(serde_json::from_slice::<Content>(&text?).ok().filter(|content| content.version == VERSION).unwrap_or_default()),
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

pub(super) type Edit = Box<dyn FnOnce(&mut Content) + Send>;

enum Order {
    Write(Edit),
    Tell(oneshot::Sender<()>),
}

/// Writes the notes in their order on a thread of its own, so that whoever has something to note goes on at once. A note that cannot be
/// written is given up: it is for an app that is ended, and this one knows it.
#[derive(Clone)]
pub(super) struct Scribe(mpsc::Sender<Order>);

impl Scribe {
    pub fn new(notes: Notes) -> io::Result<Self> {
        let (orders, ordered) = mpsc::channel();
        std::thread::Builder::new().name("file notes".to_owned()).spawn(move || {
            while let Ok(first) = ordered.recv() {
                // Everything that has come by now at once: a hundred photos are shared in one moment.
                let (mut edits, mut asked) = (Vec::new(), Vec::new());
                for order in std::iter::once(first).chain(ordered.try_iter()) {
                    match order {
                        Order::Write(edit) => edits.push(edit),
                        Order::Tell(written) => asked.push(written),
                    }
                }
                if !edits.is_empty() {
                    let _ = notes.change(|content| edits.into_iter().for_each(|edit| edit(content)));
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

    /// Until everything that was given to it is on the disk.
    pub async fn is_done(&self) {
        let (tell, told) = oneshot::channel();
        if self.0.send(Order::Tell(tell)).is_ok() {
            let _ = told.await;
        }
    }
}
