//! The folder of a run, `<data>/ultracode/<run id>/`. Only its owner can read it.

use std::io;
use std::path::Path;
use std::path::PathBuf;

use mixdog_core_base::support::write_atomic;
use mixdog_fsio::ReadProof;
use mixdog_rt::DurabilityIo;
use mixdog_rt::InLane;
use mixdog_ultracode::Entry;
use mixdog_ultracode::FileJournal;
use serde_json::Value;

use super::record::Record;
use super::record::State;

type Durable = InLane<DurabilityIo>;

/// The folder of the run `id` below `root`. `None` for what is not a run's id, which may come from a model or a client.
pub(super) fn folder(root: &Path, id: &str) -> Option<PathBuf> {
    let known = id.starts_with("ultra_") && id.len() <= 64 && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    known.then(|| root.join(id))
}

pub(super) fn result(folder: &Path) -> PathBuf {
    folder.join("result.json")
}

/// Begins the folder: the script as it runs, the record, and the journal, which the engine writes.
pub(super) fn create(lane: &Durable, folder: &Path, script: &str, record: &Record) -> Result<FileJournal, String> {
    let failed = |error: &dyn std::fmt::Display| format!("the folder of the run could not be written: {error}");
    if let Some(root) = folder.parent() {
        mixdog_statefile::create_private_dir_all(lane, root).map_err(|error| failed(&error))?;
    }
    // It must be new: another run's files are never written over.
    mixdog_statefile::create_dir(lane, folder).map_err(|error| failed(&error))?;
    mixdog_statefile::secure_private_dir(lane, folder).map_err(|error| failed(&error))?;
    write_atomic(lane, &folder.join("script.js"), script.as_bytes(), false).map_err(|error| failed(&error.error))?;
    keep(lane, folder, record).map_err(|error| failed(&error))?;
    FileJournal::create(&folder.join("journal.jsonl")).map_err(|error| failed(&error))
}

pub(super) fn keep(lane: &Durable, folder: &Path, record: &Record) -> io::Result<()> {
    let bytes = serde_json::to_vec(record)?;
    write_atomic(lane, &folder.join("run.json"), &bytes, false).map_err(|failure| failure.error)
}

pub(super) fn keep_result(lane: &Durable, folder: &Path, value: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    write_atomic(lane, &result(folder), &bytes, false).map_err(|failure| failure.error)
}

/// The record of a run that does not go on in this process. One that was going when its process ended was stopped by that.
pub(super) fn read(lane: &impl ReadProof, folder: &Path) -> Option<Record> {
    let mut record: Record = serde_json::from_slice(&mixdog_fsio::read(lane, folder.join("run.json")).ok()?).ok()?;
    if record.state == State::Running {
        let last = record.agents.iter().filter_map(|agent| agent.ended_at.or(agent.started_at)).max().unwrap_or(record.started_at);
        record.end(State::Stopped, last);
        record.error = Some("Coy ended while the run was going.".to_owned());
    }
    Some(record)
}

pub(super) fn script(lane: &impl ReadProof, folder: &Path) -> io::Result<String> {
    mixdog_fsio::read_to_string(lane, folder.join("script.js"))
}

pub(super) fn answers(folder: &Path) -> io::Result<Vec<Entry>> {
    FileJournal::read(&folder.join("journal.jsonl"))
}

/// The records of the runs of `thread`, oldest first.
pub(super) fn of_thread(lane: &impl ReadProof, root: &Path, thread: &str) -> Vec<Record> {
    let folders = mixdog_fsio::read_dir(lane, root).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut records: Vec<Record> = folders.filter_map(|folder| read(lane, &folder)).filter(|record| record.thread_id == thread).collect();
    records.sort_by(|a, b| (a.started_at, &a.id).cmp(&(b.started_at, &b.id)));
    records
}

pub(super) fn remove(lane: &Durable, folder: &Path) -> io::Result<()> {
    mixdog_statefile::remove_dir_all(lane, folder)
}
