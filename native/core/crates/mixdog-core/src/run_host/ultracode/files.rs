//! The folder of a run, `<data>/ultracode/<run id>/`. Only its owner can read it.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use mixdog_core_base::support::write_atomic;
use mixdog_fsio::ReadProof;
use mixdog_rt::DurabilityIo;
use mixdog_rt::InLane;
use mixdog_ultracode::Entry;
use mixdog_ultracode::FileJournal;
use serde::Deserialize;
use serde_json::Value;

use super::record::Record;

type Durable = InLane<DurabilityIo>;

/// The folder of the run `id` below `root`. `None` for what is not a run's id, which may come from a model or a client.
pub(super) fn folder(root: &Path, id: &str) -> Option<PathBuf> {
    let known = id.starts_with("ultra_") && id.len() <= 64 && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    known.then(|| root.join(id))
}

pub(super) fn result(folder: &Path) -> PathBuf {
    folder.join("result.json")
}

/// Begins the folder: the script as it runs, the record, and the journal, which begins with the answers of the run before and which
/// the engine writes from then on.
pub(super) fn create(lane: &Durable, folder: &Path, script: &str, record: &Record, earlier: &[Entry]) -> Result<FileJournal, String> {
    let failed = |error: &dyn std::fmt::Display| format!("the folder of the run could not be written: {error}");
    if let Some(root) = folder.parent() {
        mixdog_statefile::create_private_dir_all(lane, root).map_err(|error| failed(&error))?;
    }
    // It must be new: another run's files are never written over.
    mixdog_statefile::create_dir(lane, folder).map_err(|error| failed(&error))?;
    mixdog_statefile::secure_private_dir(lane, folder).map_err(|error| failed(&error))?;
    write_atomic(lane, &folder.join("script.js"), script.as_bytes(), false).map_err(|error| failed(&error.error))?;
    keep(lane, folder, record).map_err(|error| failed(&error))?;
    FileJournal::create(&folder.join("journal.jsonl"), earlier).map_err(|error| failed(&error))
}

pub(super) fn keep(lane: &Durable, folder: &Path, record: &Record) -> io::Result<()> {
    let bytes = serde_json::to_vec(record)?;
    write_atomic(lane, &folder.join("run.json"), &bytes, false).map_err(|failure| failure.error)
}

pub(super) fn keep_result(lane: &Durable, folder: &Path, value: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    write_atomic(lane, &result(folder), &bytes, false).map_err(|failure| failure.error)
}

/// The record as it was last written. One that reads `running` is of a run that goes on, or that went on when its process ended.
pub(super) fn read(lane: &impl ReadProof, folder: &Path) -> Option<Record> {
    serde_json::from_slice(&mixdog_fsio::read(lane, folder.join("run.json")).ok()?).ok()
}

/// The whole result, on one line.
pub(super) fn whole_result(lane: &impl ReadProof, folder: &Path) -> Option<String> {
    let value: Value = serde_json::from_slice(&mixdog_fsio::read(lane, result(folder)).ok()?).ok()?;
    Some(value.to_string())
}

pub(super) fn script(lane: &impl ReadProof, folder: &Path) -> io::Result<String> {
    mixdog_fsio::read_to_string(lane, folder.join("script.js"))
}

pub(super) fn answers(folder: &Path) -> io::Result<Vec<Entry>> {
    FileJournal::read(&folder.join("journal.jsonl"))
}

/// Which runs there are and whose, by session and oldest first. It reads every record, so it is asked once.
pub(super) fn index(lane: &impl ReadProof, root: &Path) -> HashMap<String, Vec<String>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Head {
        id: String,
        thread_id: String,
        started_at: i64,
    }
    let folders = mixdog_fsio::read_dir(lane, root).into_iter().flatten().flatten().map(|entry| entry.path());
    let head = |folder: PathBuf| serde_json::from_slice::<Head>(&mixdog_fsio::read(lane, folder.join("run.json")).ok()?).ok();
    let mut heads: Vec<Head> = folders.filter_map(head).collect();
    heads.sort_by(|a, b| (a.started_at, &a.id).cmp(&(b.started_at, &b.id)));
    let mut index: HashMap<String, Vec<String>> = HashMap::new();
    for Head { id, thread_id, .. } in heads {
        index.entry(thread_id).or_default().push(id);
    }
    index
}

pub(super) fn remove(lane: &Durable, folder: &Path) -> io::Result<()> {
    mixdog_statefile::remove_dir_all(lane, folder)
}
