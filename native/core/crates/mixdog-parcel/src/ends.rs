//! What stands at the two ends of a transfer: the source, the store, and the thread they work on.

use std::io;

use serde::Deserialize;
use serde::Serialize;

use crate::offer::Facts;
use crate::volume::Volume;

/// Where the bytes come from. Every call may block.
pub trait Source: Send {
    /// The facts as they are now. They are read again and again while the bytes are, so a source that is written to meanwhile
    /// has to give others.
    fn facts(&mut self) -> io::Result<Facts>;

    /// Reads from `at` into `into` and says how many bytes it was. Fewer than asked for is no end; none is.
    fn read_at(&mut self, at: u64, into: &mut [u8]) -> io::Result<usize>;
}

/// What an earlier try left in a store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// The file's first bytes, all of them on the disk.
    pub bytes: u64,
    /// The source they came from.
    pub facts: Option<Facts>,
}

/// Where the bytes go: the place of one offer, which outlives connections and the program. Every call may block.
///
/// `testing::store_kit` (feature `test-support`) checks what is written here.
pub trait Store: Send {
    /// What an earlier try left: the number of the last [`checkpoint`](Self::checkpoint), and the facts of its
    /// [`begin`](Self::begin). Nothing when what is there does not bear the number out.
    fn held(&mut self) -> io::Result<Held>;

    /// The `length` bytes before `held`, to compare them with the source's.
    fn tail(&mut self, held: u64, length: usize) -> io::Result<Vec<u8>>;

    /// The volume the bytes go to, as it is now; `None` when the system does not say. What [`begin`](Self::begin) will take away of an
    /// earlier try counts as free. It is asked again every second while bytes are written, and has to be cheap.
    fn volume(&mut self) -> io::Result<Option<Volume>>;

    /// Bytes of `facts` follow from `from`, which is 0 or what is held. What lies behind it goes away, and the number of it
    /// first: a crash after this call must not find an old number over new bytes.
    fn begin(&mut self, facts: &Facts, from: u64) -> io::Result<()>;

    /// `at` is the end of what was written.
    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()>;

    /// Makes `held` what the next try finds. The bytes are on the disk BEFORE the number says so.
    fn checkpoint(&mut self, held: u64) -> io::Result<()>;

    /// The file is whole: puts it on the disk, then gives it its name, never in the place of another file.
    fn finish(&mut self) -> io::Result<Landed>;

    /// Removes what is held. Nothing held is no error.
    fn discard(&mut self) -> io::Result<()>;
}

/// The file at its place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Landed {
    /// The name it got, which is not always the one it was offered under.
    pub name: String,
    /// Where it is, in the words of the store: a path, or an address of Android's.
    pub place: String,
}

/// Runs one blocking job for as long as a transfer lasts. The core gives a thread under its own rules, the phone one of its own.
///
/// `run` returns when the job has begun, not when it has ended: a job waits for the transfer that started it. An error means
/// that there is no thread now, and the transfer ends as `Later`.
pub trait Worker: Send + Sync {
    fn run(&self, job: Box<dyn FnOnce() + Send>) -> io::Result<()>;
}
