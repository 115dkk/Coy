//! The file a hook is told about (`transcript_path`): the session's model context as Claude Code writes its own transcript
//! ([`super::claude_transcript`]). It costs a hook what is new since the last one: rows are added at the end, and the file is
//! written anew only when what stands there no longer holds (ADR 0039).

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;

use async_trait::async_trait;
use mixdog_core_api::CoreError;
use mixdog_core_api::ids::ItemId;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_base::support::io_failure;
use mixdog_core_base::support::on_lane_wait;
use mixdog_core_base::support::remove_file_forced;
use mixdog_core_base::support::write_atomic;
use mixdog_mcp::hook_bus::TranscriptExport;
use mixdog_rt::CancellationToken;
use mixdog_rt::MaintenanceIo;
use mixdog_store::schema::record::Header;
use serde_json::Value;
use serde_json::json;

use super::SessionLanes;
use super::claude_transcript::Records;
use super::context_edit::whole;
use super::delete::is_session_id;
use super::run::read_context;
use super::seams::ContextStands;
use super::seams::ThreadStore;

/// `SESSION_LOG_SUFFIX`: also the name under which an older Coy finds the file when it deletes the conversation.
const LOG_SUFFIX: &str = ".log.jsonl";
/// How often a file is made anew because the conversation changed while it was read. What the last look found is written.
const LOOKS: usize = 3;

/// `<data>/sessions/<id>.log.jsonl`: the file a session's export is written to and delete
/// removes.
pub fn export_path(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join("sessions").join(format!("{id}{LOG_SUFFIX}"))
}

/// The latest header of a loaded session.
pub type LiveHeaders = Arc<dyn Fn(&str) -> Option<Arc<Header>> + Send + Sync>;

/// The exports of the sessions the thread store holds.
pub struct TranscriptFiles(Arc<Exports>);

struct Exports {
    data_dir: PathBuf,
    store: Arc<dyn ThreadStore>,
    lanes: SessionLanes,
    writes: MaintenanceIo,
    headers: Option<LiveHeaders>,
    files: Mutex<HashMap<String, SessionFile>>,
}

/// What a session's file holds, locked for the whole of a refresh: hooks of parallel tool calls would otherwise read the same
/// rows and add them twice.
#[allow(clippy::disallowed_types, reason = "one refresh of a session's file at a time, across the reads it awaits")]
type SessionFile = Arc<tokio::sync::Mutex<Option<Standing>>>;

/// What this process has written to a session's file.
struct Standing {
    /// The context that is in the file; without it the next refresh writes the file anew.
    stands: Option<ContextStands>,
    len: u64,
    records: Records,
}

type Rows = Vec<(ItemId, Value)>;

impl TranscriptFiles {
    pub fn new(data_dir: &Path, store: Arc<dyn ThreadStore>, lanes: SessionLanes, writes: MaintenanceIo) -> Self {
        Self(Arc::new(Exports { data_dir: data_dir.to_owned(), store, lanes, writes, headers: None, files: Mutex::default() }))
    }

    /// Takes the folder of a loaded session from memory: its record is the whole log to read.
    pub fn with_headers(mut self, headers: LiveHeaders) -> Self {
        Arc::get_mut(&mut self.0).expect("nobody has asked for a file yet").headers = Some(headers);
        self
    }
}

impl Exports {
    fn files(&self) -> std::sync::MutexGuard<'_, HashMap<String, SessionFile>> {
        self.files.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    async fn header(&self, thread: &ThreadId) -> Result<Arc<Header>, CoreError> {
        if let Some(header) = self.headers.as_ref().and_then(|live| live(thread.as_str())) {
            return Ok(header);
        }
        let (store, id) = (self.store.clone(), thread.clone());
        let picked = on_lane_wait(self.lanes.io, &CancellationToken::new(), move |lane| store.read_header_fields(lane, &id, &["cwd", "createdAt"])).await??;
        Ok(Arc::new(picked.unwrap_or_default()))
    }

    async fn stands(&self, thread: &ThreadId) -> Result<Option<ContextStands>, CoreError> {
        let (store, id) = (self.store.clone(), thread.clone());
        on_lane_wait(self.lanes.io, &CancellationToken::new(), move |lane| store.context_stands(lane, &id)).await?
    }

    /// `rows` as a hook is shown them, with what an edit of the context took out of them.
    async fn shown(&self, thread: &ThreadId, rows: Rows) -> Result<Rows, CoreError> {
        let mut rows = whole(&self.store, self.lanes, thread, rows).await?;
        rows.iter_mut().for_each(|(_, row)| mixdog_agent::interrupt::without_recovery_mark(row));
        Ok(rows)
    }

    /// Adds `rows` to the file that `standing` tells of. `None`: the file is not the one that was written, or does not take them.
    async fn add(&self, path: &Path, cwd: PathBuf, mut standing: Standing, rows: Rows) -> Result<Option<Standing>, CoreError> {
        let path = path.to_owned();
        on_lane_wait(self.lanes.durability, &CancellationToken::new(), move |lane| {
            if !mixdog_statefile::metadata(lane, &path).is_ok_and(|meta| meta.len() == standing.len) {
                return None;
            }
            let mut text = String::new();
            for (iid, row) in &rows {
                standing.records.write(&mut text, &cwd, iid.as_str(), row);
            }
            super::store::rewrite_holds::at("exported");
            if !text.is_empty() {
                // Not synced: after a crash the file is written anew in any case.
                mixdog_statefile::append_file(lane, &path, text.as_bytes()).ok()?;
            }
            super::store::rewrite_holds::at("written");
            standing.len += text.len() as u64;
            Some(standing)
        })
        .await
    }

    async fn write(&self, path: &Path, cwd: PathBuf, mut records: Records, rows: Rows) -> Result<Standing, CoreError> {
        let path = path.to_owned();
        on_lane_wait(self.writes, &CancellationToken::new(), move |lane| {
            let mut text = String::new();
            for (iid, row) in &rows {
                records.write(&mut text, &cwd, iid.as_str(), row);
            }
            super::store::rewrite_holds::at("exported");
            write_atomic(lane, &path, text.as_bytes(), false)?;
            super::store::rewrite_holds::at("written");
            Ok(Standing { stands: None, len: text.len() as u64, records })
        })
        .await?
        .map_err(|failure| io_failure("session", &failure))
    }

    /// Adds what is new to the file `held` tells of. `None`: the file has to be written anew.
    async fn follow(&self, thread: &ThreadId, path: &Path, cwd: &Path, held: Option<Standing>) -> Option<Standing> {
        let mut held = held?;
        let seen = held.stands.take()?;
        let (store, id) = (self.store.clone(), thread.clone());
        let read = on_lane_wait(self.lanes.io, &CancellationToken::new(), move |lane| store.context_added(lane, &id, &seen)).await;
        let (rows, now) = read.ok()?.ok()??;
        let rows = self.shown(thread, rows).await.ok()?;
        Some(Standing { stands: Some(now), ..self.add(path, cwd.to_owned(), held, rows).await.ok()?? })
    }

    /// The context after a write to the session's file. A deletion marks the conversation and removes the file after that: what was
    /// written later still is found here, and removed.
    async fn stands_after_write(&self, thread: &ThreadId, path: &Path) -> Result<Option<ContextStands>, CoreError> {
        let stands = self.stands(thread).await;
        if matches!(stands, Err(CoreError::ThreadNotFound { .. })) {
            let path = path.to_owned();
            on_lane_wait(self.writes, &CancellationToken::new(), move |_lane| remove_file_forced(&path))
                .await?
                .map_err(|failure| io_failure("session", &failure))?;
        }
        stands
    }

    /// Brings the session's file up to the context as stored; false when the session has none to export.
    async fn refresh(&self, id: &str) -> Result<bool, CoreError> {
        let file = self.files().entry(id.to_owned()).or_default().clone();
        let refreshed = self.refresh_locked(id, &mut *file.lock().await).await;
        if !matches!(refreshed, Err(CoreError::ThreadNotFound { .. })) {
            return refreshed;
        }
        let mut files = self.files();
        // This one's and the map's: whoever else holds it waits for it, and the next to come has to wait for the same.
        if Arc::strong_count(&file) == 2 {
            files.remove(id);
        }
        Ok(false)
    }

    async fn refresh_locked(&self, id: &str, file: &mut Option<Standing>) -> Result<bool, CoreError> {
        let (thread, path) = (ThreadId::from(id), export_path(&self.data_dir, id));
        let header = self.header(&thread).await?;
        let cwd = PathBuf::from(header.get("cwd").and_then(Value::as_str).unwrap_or_default());
        // Taken: whatever fails below leaves nothing, and the next hook writes the file anew.
        if let Some(standing) = self.follow(&thread, &path, &cwd, file.take()).await {
            self.stands_after_write(&thread, &path).await?;
            *file = Some(standing);
            return Ok(true);
        }
        for _ in 0..LOOKS {
            self.store.unheld(&thread).await;
            let before = self.stands(&thread).await?;
            let rows = self.shown(&thread, read_context(&self.store, &self.lanes, &thread).await?).await?;
            if rows.is_empty() {
                return Ok(false);
            }
            let records = Records::new(id, header.get("createdAt").and_then(Value::as_i64).unwrap_or_default());
            let written = self.write(&path, cwd.clone(), records, rows).await?;
            // The rows were read in between: only when nothing came meanwhile are they the ones it stands for.
            let after = self.stands_after_write(&thread, &path).await?;
            let same = after == before;
            *file = Some(Standing { stands: after.filter(|_| same), ..written });
            if same {
                break;
            }
        }
        Ok(true)
    }
}

#[async_trait]
impl TranscriptExport for TranscriptFiles {
    async fn transcript_path(&self, session_id: &str) -> Value {
        if !is_session_id(session_id) {
            return Value::Null;
        }
        // A task of its own, which ends also when the caller leaves: a write that has begun is not called back, and the session's
        // lock is held until it is done.
        let (exports, id) = (self.0.clone(), session_id.to_owned());
        let refreshed = mixdog_rt::spawn("hook-transcript", mixdog_rt::TaskClass::Work, async move { exports.refresh(&id).await }).await;
        let ended = refreshed.unwrap_or_else(|error| Err(CoreError::Internal { incident_id: format!("hook-transcript: {error}").into() }));
        let exported = ended.unwrap_or_else(|error| {
            tracing::warn!(?error, session_id, "hook transcript export failed");
            false
        });
        let data_dir = &self.0.data_dir;
        let shown = if exported { export_path(data_dir, session_id) } else { data_dir.join("sessions").join(format!("{session_id}.json")) };
        json!(shown.to_string_lossy())
    }
}

/// What the tests of the store (`sensitive_carry_tests`) see of who waits for a file.
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    impl super::TranscriptFiles {
        /// Counts as one who asks for the file of `id`, while it is held.
        pub(in crate::session) fn waiter(&self, id: &str) -> impl Sized + use<> {
            self.0.files().entry(id.to_owned()).or_default().clone()
        }

        /// How many ask for the file of `id` now. `None`: nobody, and nothing is kept of it.
        pub(in crate::session) fn askers(&self, id: &str) -> Option<usize> {
            self.0.files().get(id).map(|file| Arc::strong_count(file) - 1)
        }
    }
}
