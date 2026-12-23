//! The answers of a run, kept so that a run which starts again need not ask for them.

use std::collections::HashMap;
use std::io;
use std::io::Write;
use std::path::Path;

use mixdog_fsio::File;
use mixdog_fsio::Unlaned;
use mixdog_statefile::Access;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use sha2::Digest;
use sha2::Sha256;

use crate::host::AgentCall;

/// One call of `agent()` that ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// [`AgentCall::index`].
    pub index: u32,
    /// Of what the call asked: two calls with the same digest ask the same thing.
    pub digest: String,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// What the script got: a text, or the checked value of a call with a schema.
    Answer { value: Value, session: Option<String> },
    /// The script got `null`, or the call threw. The next run asks again.
    Failed(String),
}

/// Where the entries of a run go.
///
/// It gets one entry for every call that ended, in the order the script heard of them, and those taken from an earlier run are
/// among them: the journal of a run is whole without the journals before it. It is called on the script's own thread, so it may
/// block, and after a run was stopped it may still get an answer that had come before that. An error is told once as a log line and
/// does not end the run.
pub trait Journal: Send {
    fn keep(&mut self, entry: &Entry) -> io::Result<()>;
}

/// A journal nobody reads.
impl Journal for () {
    fn keep(&mut self, _entry: &Entry) -> io::Result<()> {
        Ok(())
    }
}

/// A journal in a file, one line of JSON for each entry.
#[derive(Debug)]
pub struct FileJournal {
    file: File,
}

impl FileJournal {
    /// A new file, which only its owner can read. It must not exist: a run that starts again gets a file of its own, so the
    /// journal it starts from stays as it was until the new one holds more.
    pub fn create(path: &Path) -> io::Result<FileJournal> {
        Ok(FileJournal { file: mixdog_statefile::create_new(&Unlaned, path, Access::OwnerOnly, 0o600)? })
    }

    /// The entries of a file, for [`Run::earlier`](crate::Run::earlier). A last line that was cut off is not one, and neither is
    /// a line that does not read. Blocking.
    pub fn read(path: &Path) -> io::Result<Vec<Entry>> {
        let bytes = mixdog_fsio::read(&Unlaned, path)?;
        let whole = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
        Ok(bytes[..whole].split(|byte| *byte == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect())
    }
}

impl Journal for FileJournal {
    fn keep(&mut self, entry: &Entry) -> io::Result<()> {
        let mut line = serde_json::to_vec(entry)?;
        line.push(b'\n');
        // One write, so that a process that dies leaves at most its last line cut off.
        self.file.write_all(&line)
    }
}

/// What `call` asks, as a digest. Its label and phase are how it is shown, not what is asked, so they are left out.
pub(crate) fn digest(call: &AgentCall) -> String {
    let AgentCall { index: _, label: _, phase: _, prompt, schema, model, provider, effort, agent, isolated } = call;
    let asked = json!([prompt, schema, model, provider, effort, agent, isolated]).to_string();
    Sha256::digest(asked.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The answers of an earlier run that this one takes: those of the first calls, for as long as each asks what it asked then and
/// has an answer.
pub(crate) struct Earlier {
    entries: HashMap<u32, (usize, Entry)>,
    same: bool,
}

/// An answer taken from an earlier run.
pub(crate) struct Kept {
    /// Its place in the earlier journal, which is the order the script heard the answers in.
    pub place: usize,
    pub entry: Entry,
}

impl Earlier {
    pub fn new(entries: Vec<Entry>) -> Earlier {
        Earlier { entries: entries.into_iter().enumerate().map(|(place, entry)| (entry.index, (place, entry))).collect(), same: true }
    }

    /// The answer to call `index`. Calls are asked about in order, and the first without an answer ends it for all after it.
    pub fn take(&mut self, index: u32, digest: &str) -> Option<Kept> {
        let entry = self.entries.remove(&index).filter(|_| self.same);
        let kept = entry.filter(|(_, entry)| entry.digest == digest && matches!(entry.outcome, Outcome::Answer { .. }));
        self.same = kept.is_some();
        kept.map(|(place, entry)| Kept { place, entry })
    }
}
