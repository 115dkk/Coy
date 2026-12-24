//! What this phone alone knows of its files: where one it sends comes from, and where one it received landed. The core has the rest.
//! Kept for each core in a small file, so that an app that was thrown out of the memory goes on.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

use mixdog_parcel::{Landed, Offer, OfferId};
use serde::{Deserialize, Serialize};

use crate::reach::hosts;

const VERSION: u32 = 1;

/// A file that is sent. It is noted before the core hears of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Sending {
    pub source: String,
    pub offer: Offer,
    pub session: Option<String>,
    /// Seconds since 1970.
    pub at: u64,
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
