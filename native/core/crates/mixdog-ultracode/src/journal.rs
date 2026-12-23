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

impl Entry {
    fn is_answer(&self) -> bool {
        matches!(self.outcome, Outcome::Answer { .. })
    }
}

/// Where the entries of a run go.
///
/// The journal of a run that starts again begins with the answers of the run before ([`Run::earlier`](crate::Run::earlier)),
/// whoever makes it writes them, and [`void`](Journal::void) takes back those that no longer count. So it is whole without the
/// journals before it at every moment, however the run ends. Beside them it gets one entry for every call that ended, in the order
/// the script heard of them. It is called on a thread of the run's own, so it may block, and after a run was stopped it may still
/// get an answer that had come before that. An error is told once as a log line and does not end the run.
pub trait Journal: Send {
    fn keep(&mut self, entry: &Entry) -> io::Result<()>;

    /// What is there of call `from` and those after it is of an earlier run, and this one asks for something else, or asks anew.
    fn void(&mut self, from: u32) -> io::Result<()>;
}

/// A journal nobody reads.
impl Journal for () {
    fn keep(&mut self, _entry: &Entry) -> io::Result<()> {
        Ok(())
    }

    fn void(&mut self, _from: u32) -> io::Result<()> {
        Ok(())
    }
}

/// A journal in a file, one line of JSON for each entry.
#[derive(Debug)]
pub struct FileJournal {
    file: File,
}

/// A line of the file.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Line {
    Entry(Entry),
    Void { void: u32 },
}

impl FileJournal {
    /// A new file, which only its owner can read, with the answers of the run before in it. It must not exist: a run that starts
    /// again gets a file of its own. Blocking.
    pub fn create(path: &Path, earlier: &[Entry]) -> io::Result<FileJournal> {
        let mut file = mixdog_statefile::create_new(&Unlaned, path, Access::OwnerOnly, 0o600)?;
        let mut lines = Vec::new();
        for entry in earlier.iter().filter(|entry| entry.is_answer()) {
            serde_json::to_writer(&mut lines, entry)?;
            lines.push(b'\n');
        }
        file.write_all(&lines)?;
        Ok(FileJournal { file })
    }

    /// The entries of a file, for [`Run::earlier`](crate::Run::earlier). A last line that was cut off is not one, and neither is
    /// a line that does not read. Blocking.
    pub fn read(path: &Path) -> io::Result<Vec<Entry>> {
        let bytes = mixdog_fsio::read(&Unlaned, path)?;
        let whole = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
        let mut entries: Vec<Entry> = Vec::new();
        for line in bytes[..whole].split(|byte| *byte == b'\n') {
            match serde_json::from_slice(line) {
                Ok(Line::Entry(entry)) => entries.push(entry),
                Ok(Line::Void { void }) => entries.retain(|entry| entry.index < void),
                Err(_) => {}
            }
        }
        Ok(entries)
    }

    fn add(&mut self, line: &impl Serialize) -> io::Result<()> {
        let mut line = serde_json::to_vec(line)?;
        line.push(b'\n');
        // One write, so that a process that dies leaves at most its last line cut off.
        self.file.write_all(&line)
    }
}

impl Journal for FileJournal {
    fn keep(&mut self, entry: &Entry) -> io::Result<()> {
        self.add(entry)
    }

    fn void(&mut self, from: u32) -> io::Result<()> {
        self.add(&Line::Void { void: from })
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

/// What the earlier run says to a call.
pub(crate) enum Taken {
    /// Its answer, and the place of that in the earlier journal, which is the order the script heard the answers in.
    Kept(usize, Entry),
    /// Nothing, and from this call on nothing it has counts.
    Ended,
    /// Nothing.
    None,
}

impl Earlier {
    pub fn new(entries: Vec<Entry>) -> Earlier {
        Earlier { entries: entries.into_iter().enumerate().map(|(place, entry)| (entry.index, (place, entry))).collect(), same: true }
    }

    /// The answer to call `index`. Calls are asked about in order, and the first without an answer ends it for all after it.
    pub fn take(&mut self, index: u32, digest: &str) -> Taken {
        match self.entries.remove(&index) {
            _ if !self.same => Taken::None,
            Some((place, entry)) if entry.digest == digest && entry.is_answer() => Taken::Kept(place, entry),
            differs => {
                self.same = false;
                if differs.is_some() || !self.entries.is_empty() { Taken::Ended } else { Taken::None }
            }
        }
    }
}
