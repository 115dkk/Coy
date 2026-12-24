//! The book on the disk: `<data>/files/transfers.json`, whole or not at all.

use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;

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
    /// The folders once more, one to a line, so that they outlive whatever becomes of the book: nobody but the sweep would ever take away
    /// what lies there, and it goes by them.
    folders: PathBuf,
    /// The folders as they stand there.
    written: Mutex<Option<Vec<String>>>,
}

impl Document {
    pub(crate) fn of(data: &Path) -> Self {
        let files = data.join("files");
        Self { path: files.join("transfers.json"), folders: files.join("folders.jsonl"), written: Mutex::new(None) }
    }

    /// What the last core left. A book that does not read is put aside, and one of a newer core too: it begins anew, and no file of
    /// anybody's is lost by it, only the way to go on.
    pub(crate) fn load<P: WriteProof>(&self, proof: &P) -> Content {
        let mut folders = self.load_folders(proof);
        let mut also = |value: &serde_json::Value| {
            let more: Vec<String> = value.get("folders").and_then(|folders| serde_json::from_value(folders.clone()).ok()).unwrap_or_default();
            folders.extend(more);
        };
        let (why, read) = match mixdog_statefile::peek(proof, &self.path, None) {
            Ok(Peek::Absent) => ("", Some(Read { version: VERSION, transfers: Vec::new() })),
            Ok(Peek::Value(value)) => {
                also(&value);
                match serde_json::from_value::<Read>(value) {
                    Ok(read) if read.version == VERSION => ("", Some(read)),
                    Ok(read) => (if read.version > VERSION { "a newer core wrote it" } else { "there is no such version" }, None),
                    Err(_) => ("it is not as a core writes it", None),
                }
            }
            Ok(Peek::Damaged(_)) => ("it is damaged", None),
            Ok(Peek::Unsupported) => ("a newer core wrote it", None),
            Err(_) => ("it cannot be read", None),
        };
        let mut known = HashSet::new();
        folders.retain(|folder| known.insert(folder.clone()));
        let Some(Read { transfers, .. }) = read else {
            let aside = mixdog_statefile::quarantine_path(proof, &self.path);
            let moved = mixdog_statefile::rename_with_retry(proof, &self.path, &aside);
            tracing::warn!(why, aside = %aside.display(), ?moved, "the book of files cannot be used and is put aside");
            return Content { transfers: Vec::new(), folders };
        };
        // One line that does not read says nothing about the others.
        let mut transfers: Vec<Transfer> = transfers.into_iter().filter_map(|line| serde_json::from_value(line).ok()).collect();
        for transfer in &mut transfers {
            // Its connection ended with the core that wrote this.
            if transfer.state == FileState::Moving {
                transfer.state = FileState::Waiting;
            }
        }
        Content { transfers, folders }
    }

    /// A line that does not read costs that one folder.
    fn load_folders<P: ReadProof>(&self, proof: &P) -> Vec<String> {
        let text = mixdog_fsio::read(proof, &self.folders).unwrap_or_default();
        text.split(|byte| *byte == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect()
    }

    pub(crate) fn store<P: WriteProof + ReadProof>(&self, proof: &P, transfers: &[Transfer], folders: &[String]) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            mixdog_statefile::create_private_dir_all(proof, folder)?;
        }
        let private = Opts { secret: true, fsync_dir: true, restore_backup: false, ..Opts::default() };
        // First, so that a folder is on the disk before anything of a phone's comes into it.
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if written.as_deref() != Some(folders) {
            let lines: String = folders.iter().map(|folder| format!("{}\n", serde_json::Value::from(folder.as_str()))).collect();
            mixdog_statefile::write_file(proof, &self.folders, lines.as_bytes(), &private).map_err(io::Error::other)?;
            *written = Some(folders.to_vec());
        }
        let document = serde_json::to_value(Written { version: VERSION, transfers, folders })?;
        mixdog_statefile::write_json(proof, &self.path, &document, &private).map(drop).map_err(io::Error::other)
    }
}
