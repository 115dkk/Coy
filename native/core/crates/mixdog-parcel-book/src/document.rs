//! The book on the disk: `<data>/files/transfers.json`, whole or not at all.

use std::io;
use std::path::Path;
use std::path::PathBuf;

use mixdog_app_protocol_params::v2::files::FileState;
use mixdog_fsio::ReadProof;
use mixdog_fsio::WriteProof;
use mixdog_statefile::Opts;
use mixdog_statefile::Peek;
use serde::Deserialize;
use serde::Serialize;

use crate::transfer::Transfer;

const VERSION: u32 = 1;

#[derive(Default)]
pub(crate) struct Content {
    pub(crate) transfers: Vec<Transfer>,
    /// The folders that may hold a partial file.
    pub(crate) folders: Vec<String>,
}

#[derive(Serialize)]
struct Written<'a> {
    version: u32,
    transfers: &'a [Transfer],
    folders: &'a [String],
}

#[derive(Deserialize)]
struct Read {
    version: u32,
    transfers: Vec<serde_json::Value>,
}

pub(crate) struct Document {
    path: PathBuf,
}

impl Document {
    pub(crate) fn of(data: &Path) -> Self {
        Self { path: data.join("files").join("transfers.json") }
    }

    /// What the last core left. A file that does not read is put aside, and one of a newer core too: the book begins anew, and no
    /// file of anybody's is lost by it, only the way to go on.
    pub(crate) fn load<P: WriteProof>(&self, proof: &P) -> io::Result<Content> {
        let mut folders: Vec<String> = Vec::new();
        let (why, read) = match mixdog_statefile::peek(proof, &self.path, None)? {
            Peek::Absent => return Ok(Content::default()),
            Peek::Value(value) => {
                // Whatever else it says: nobody but the sweep would ever take away what lies there.
                folders = value.get("folders").and_then(|folders| serde_json::from_value(folders.clone()).ok()).unwrap_or_default();
                match serde_json::from_value::<Read>(value) {
                    Ok(read) if read.version == VERSION => ("", Some(read)),
                    Ok(read) => (if read.version > VERSION { "a newer core wrote it" } else { "there is no such version" }, None),
                    Err(_) => ("it is not as a core writes it", None),
                }
            }
            Peek::Damaged(_) => ("it is damaged", None),
            Peek::Unsupported => ("a newer core wrote it", None),
        };
        let Some(Read { transfers, .. }) = read else {
            let aside = mixdog_statefile::quarantine_path(proof, &self.path);
            tracing::warn!(why, aside = %aside.display(), "the book of files cannot be used and is put aside");
            mixdog_statefile::rename_with_retry(proof, &self.path, &aside)?;
            return Ok(Content { transfers: Vec::new(), folders });
        };
        // One line that does not read says nothing about the others.
        let mut transfers: Vec<Transfer> = transfers.into_iter().filter_map(|line| serde_json::from_value(line).ok()).collect();
        for transfer in &mut transfers {
            // Its connection ended with the core that wrote this.
            if transfer.state == FileState::Moving {
                transfer.state = FileState::Waiting;
            }
        }
        Ok(Content { transfers, folders })
    }

    pub(crate) fn store<P: WriteProof + ReadProof>(&self, proof: &P, transfers: &[Transfer], folders: &[String]) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            mixdog_statefile::create_private_dir_all(proof, folder)?;
        }
        let document = serde_json::to_value(Written { version: VERSION, transfers, folders })?;
        let private = Opts { secret: true, fsync_dir: true, restore_backup: false, ..Opts::default() };
        mixdog_statefile::write_json(proof, &self.path, &document, &private).map(drop).map_err(io::Error::other)
    }
}
