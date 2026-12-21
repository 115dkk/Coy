//! Move the effective session header, never its history. Let the normal log
//! writer handle framing, checkpoints and rotation. Its working segment is
//! private until one atomic rename, so even a torn append cannot be published.
use std::fs;
use std::path::{Component, Path};
use std::sync::Arc;

use anyhow::{Result, ensure};
use mixdog_core_session::session::worktree::{read_session_workspace, workspace_for_project_selection};
use mixdog_daemon_lifecycle::ownership::CoreOwnership;
use mixdog_rt::{DurabilityIo, InLane};
use mixdog_store::{
    blobs::BlobStore,
    encode::encode_record,
    fold::NoIndex,
    log::{self, ForwardEnd, LogStatus, LogWriter, OsIo, WriterDeps},
    schema::{
        blob::Slot,
        record::{HeaderChange, MetaRecord, Record},
    },
};
use serde_json::Value;

use crate::{
    Journal, Plan, checks,
    journal::sync_dir,
    plan::{digest, unclassified},
};

fn readable(lane: &InLane<DurabilityIo>, dir: &Path, blobs: &BlobStore) -> Result<log::OpenedLog> {
    let opened = log::open_log(lane, dir, blobs, &NoIndex)?;
    ensure!(opened.status == LogStatus::Clean, "log status: {:?}", opened.status);
    // open_log can start at the last checkpoint. Also decode the earlier segments.
    let mut next = log::first_frame(lane, dir)?;
    loop {
        match log::read_forward(lane, dir, next, 4 * 1024 * 1024)?.next {
            ForwardEnd::More(pos) => next = pos,
            ForwardEnd::Done { torn: false, .. } => return Ok(opened),
            end => anyhow::bail!("unreadable log: {end:?}"),
        }
    }
}

pub struct Sessions<'a> {
    pub lane: &'a InLane<DurabilityIo>,
    pub blobs: BlobStore,
    pub owner: Arc<CoreOwnership>,
    pub plan: &'a Plan,
}

impl Sessions<'_> {
    pub fn prepare(&self, id: &str, dir: &Path, journal: &mut Journal) -> Result<()> {
        let expected = journal.rehomed.get(id);
        if let Some((segment, hash)) = expected {
            let path = dir.join(log::log_name(*segment));
            checks::no_link(&path)?;
            ensure!(digest(&path)? == *hash, "Staged session changed after the move: {id}");
        }
        let mut opened = match readable(self.lane, dir, &self.blobs) {
            Ok(opened) => opened,
            Err(e) if expected.is_none() => return journal.omit(id.to_owned(), e.to_string()),
            Err(e) => return Err(e),
        };
        if let Some((segment, _)) = expected {
            ensure!(*segment == opened.newest_file_no, "Unexpected session segment: {id}");
            return Ok(());
        }
        let header = &opened.fold.header;
        let Some(cwd) = header.get("cwd").and_then(Value::as_str).map(Path::new) else { return Ok(()) };
        let workspace = header.get("workspace");
        if read_session_workspace(workspace).is_some_and(|w| w.is_bound()) {
            return Ok(());
        }
        let source = unclassified(&self.plan.source.join("data"));
        let target = unclassified(&self.plan.data);
        // A stop between rename and receipt leaves a clean, already moved fold.
        if cwd.starts_with(&target) {
            let segment = opened.newest_file_no;
            return journal.rehome(id.to_owned(), segment, digest(&dir.join(log::log_name(segment)))?);
        }
        let Ok(rest) = cwd.strip_prefix(source) else { return Ok(()) };
        if rest.components().any(|c| c == Component::ParentDir) {
            return Ok(());
        }
        let next = if rest.as_os_str().is_empty() { target } else { target.join(rest) };
        let next = next.to_string_lossy();
        let mut change = HeaderChange::default();
        change.set.insert("cwd".into(), Value::String(next.to_string()));
        match workspace_for_project_selection(workspace, &next).0 {
            Some(value) => {
                change.set.insert("workspace".into(), value);
            }
            None => change.unset.push("workspace".into()),
        }
        let record = encode_record(Record::Meta(MetaRecord { op: None, change: Slot::Inline(change) }))?;
        let deps = WriterDeps { io: Arc::new(OsIo), blobs: self.blobs.clone(), ownership: self.owner.clone(), index: Arc::new(NoIndex) };
        // Outside the published tree. The writer needs only the current file:
        // its fold and rotation state came from the complete staged session.
        let scratch = tempfile::tempdir_in(self.plan.data.join(crate::WORK))?;
        let last = log::log_name(opened.newest_file_no);
        fs::copy(dir.join(&last), scratch.path().join(&last))?;
        opened.dir = scratch.path().to_owned();
        let mut writer = LogWriter::open(self.lane, opened, deps)?;
        writer.append_barrier(self.lane, vec![record])?;
        let segment = writer.file_no();
        drop(writer);
        let name = log::log_name(segment);
        let path = dir.join(&name);
        checks::no_link(&path)?;
        let hash = digest(&scratch.path().join(&name))?;
        fs::rename(scratch.path().join(name), &path)?;
        sync_dir(dir)?;
        let moved = readable(self.lane, dir, &self.blobs)?;
        ensure!(moved.fold.header.get("cwd").and_then(Value::as_str) == Some(&next), "Session move was not applied: {id}");
        journal.rehome(id.to_owned(), segment, hash)
    }
}
