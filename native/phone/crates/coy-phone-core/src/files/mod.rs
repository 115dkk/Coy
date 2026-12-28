//! The files that pass between this phone and a core (docs/adr/0027).
//!
//! The core keeps the book of them, and says over the conversation what is offered and how things stand. The bytes of each file go
//! over a connection of its own, which the phone always makes, also for a file it receives, and makes again after a break. What only
//! the phone knows, where a file came from or landed, it notes beside its other things, so a transfer goes on after the app was
//! ended.
//!
//! An app gives a [`Shelf`] and shows [`Files::watch`]. Everything a person does ([`Files::send`], [`Files::accept`] and the others)
//! returns at once and is seen in the list at once, whether the computer is there or not. The core hears of it when it can. Which files
//! may move, on mobile data for one, the app says with [`FilesOptions::carries`], and calls [`Connection::network_changed`] when that is
//! another answer than before. Nothing is received that was not accepted.

mod carry;
mod cut;
mod drawer;
mod folder;
mod keeper;
mod notes;
mod table;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mixdog_app_protocol::v2::files as protocol;
pub use mixdog_app_protocol::v2::files::{FileFrom, FileWay};
use mixdog_parcel::OfferId;
/// What a [`Shelf`] is written with.
pub use mixdog_parcel::{Facts, Held, Landed, Offer, Source, Stamp, Store, Volume};
use protocol::FileTransfer as Seen;
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, oneshot, watch};
use tokio::task::JoinHandle;

pub use drawer::{Drawer, DrawerShelf};
pub use folder::{FileSource, Folder, FolderStore};

use crate::connection::Inner;
use crate::reach::{AssociationId, PinnedConnector};
use crate::{Connection, Edit, PhoneError};
use notes::{Notes, Scribe};
use table::Table;

/// How long [`Files::close`] takes at most.
const CLOSE_WITHIN: Duration = Duration::from_millis(4800);

/// Where an app keeps files. Both calls may block, and come on threads that may.
pub trait Shelf: Send + Sync + 'static {
    /// The place of an offer, for a file that is received. The same offer gets the same place again, with what an earlier try left. Its name
    /// is one part of a path that any system can hold. How much of a disk may be used is not the shelf's to decide: the store says what
    /// its [`Volume`] is.
    fn store(&self, offer: &Offer) -> io::Result<Box<dyn Store>>;

    /// What `reference` names: a path, or an address of Android's. It has to name the same file after the app was ended.
    fn source(&self, reference: &str) -> io::Result<Box<dyn Source>>;
}

/// How a file stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileState {
    /// To be sent, and the computer has not heard of it: it is not there, or has as many files open as it takes at a time. Nothing has to
    /// be done for it, and nothing is lost when the app ends.
    Unheard,
    /// The computer offers it, and the person has not answered.
    Offered,
    /// Agreed, and its turn or a connection is to come.
    Waiting,
    Moving,
    /// By either side, until it is resumed.
    Paused,
    /// It is there, whole.
    Done,
    /// The person did not want it.
    Refused,
    Cancelled,
    /// [`FileTransfer::why`] says for what reason. Nothing more is tried unless it is resumed.
    Failed,
}

/// Why a file does not go on by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileFailure {
    /// It is not what was offered any more. It has to be sent anew.
    Changed,
    /// The receiving side has no room for it, beside a reserve and what other files still need.
    NoSpace,
    /// The sending side cannot read it.
    Unreadable,
    /// The receiving side cannot write it.
    Unwritable,
    /// The sending side does not know it any more.
    UnknownOffer,
    /// The computer let go of this phone.
    PhoneRemoved,
    /// The two sides did not understand each other.
    Protocol,
    /// The session it was for is not there any more, or is archived.
    NoSession,
    /// The computer has no folder for downloads.
    NoDownloads,
    /// The Coy on the computer is from before there were files. What is sent goes on by itself once there is a newer one.
    TooOld,
    /// The computer does not take it, for a reason this phone has no word for.
    Refused,
}

impl From<protocol::FileState> for FileState {
    fn from(state: protocol::FileState) -> Self {
        match state {
            protocol::FileState::Offered => Self::Offered,
            protocol::FileState::Waiting => Self::Waiting,
            protocol::FileState::Moving => Self::Moving,
            protocol::FileState::Paused => Self::Paused,
            protocol::FileState::Done => Self::Done,
            protocol::FileState::Refused => Self::Refused,
            protocol::FileState::Cancelled => Self::Cancelled,
            protocol::FileState::Failed => Self::Failed,
        }
    }
}

impl From<protocol::FileFailure> for FileFailure {
    fn from(why: protocol::FileFailure) -> Self {
        match why {
            protocol::FileFailure::Changed => Self::Changed,
            protocol::FileFailure::NoSpace => Self::NoSpace,
            protocol::FileFailure::Unreadable => Self::Unreadable,
            protocol::FileFailure::Unwritable => Self::Unwritable,
            protocol::FileFailure::UnknownOffer => Self::UnknownOffer,
            protocol::FileFailure::PhoneRemoved => Self::PhoneRemoved,
            protocol::FileFailure::Protocol => Self::Protocol,
        }
    }
}

/// What a person does to a transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Wish {
    Accept,
    Refuse,
    Pause,
    Resume,
    Cancel,
}

/// One file as an app shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTransfer {
    pub id: String,
    pub way: FileWay,
    pub name: String,
    /// 0 for a file that is sent and that nobody has looked at yet.
    pub size: u64,
    pub from: FileFrom,
    pub note: Option<String>,
    /// The session a file for the computer goes to.
    pub session: Option<String>,
    pub state: FileState,
    /// Why it failed.
    pub why: Option<FileFailure>,
    /// The computer knows of the file, and of everything the person did to it. The state is as it will be then.
    pub is_told: bool,
    /// The bytes that have passed.
    pub held: u64,
    /// Where a file landed on this phone, in the words of the shelf.
    pub place: Option<String>,
    /// When it was offered, and when its state last changed (epoch ms).
    pub at: u64,
    pub changed_at: u64,
}

/// The files as an app shows them, the newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileList {
    pub items: Vec<FileTransfer>,
    /// The core has said what there is. Before that the list has only what this phone sends.
    pub known: bool,
}

impl FileList {
    /// The edits that make this list of `before`, in their order.
    pub fn edits_from(&self, before: &[FileTransfer]) -> Vec<Edit<FileTransfer>> {
        crate::updates::edits_of(before, &self.items, |a, b| a.id == b.id)
    }
}

/// A file to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFile {
    /// Made by [`new_file_id`]. The same one again is the same file, however often it is sent.
    pub id: String,
    /// What the shelf knows it by.
    pub source: String,
    pub name: String,
    pub note: Option<String>,
    /// The session it is for. `None` puts it into the computer's downloads.
    pub session: Option<String>,
}

/// 16 random bytes: whoever knows them could ask for the file.
pub fn new_file_id() -> Result<String, PhoneError> {
    AssociationId::random().map(|id| id.as_str().to_owned()).map_err(|error| PhoneError::Protocol(error.to_string()))
}

pub struct FilesOptions {
    pub shelf: Arc<dyn Shelf>,
    /// The folder for the notes, the same one every time.
    pub notes: PathBuf,
    /// Whether a file may move now. It is asked again and again, also for one that is moving, so it has to answer at once. After
    /// [`Connection::network_changed`] what is not allowed any more stops, and what is goes on. An app says no to a large file on mobile
    /// data; a program that was called for one file leaves the others to whoever has them.
    pub carries: Box<dyn Fn(&FileTransfer) -> bool + Send + Sync>,
}

/// The files between this phone and one core, for as long as this is kept. It needs a direct connection ([`Connection::to_host`]).
pub struct Files {
    shared: Arc<Shared>,
    keeper: JoinHandle<()>,
}

struct Shared {
    inner: Arc<Inner>,
    pinned: Arc<PinnedConnector>,
    shelf: Arc<dyn Shelf>,
    notes: Notes,
    scribe: Scribe,
    carries: Box<dyn Fn(&FileTransfer) -> bool + Send + Sync>,
    table: Mutex<Table>,
    list: watch::Sender<FileList>,
    /// Something changed that the keeper has to look at.
    wake: Notify,
}

impl Shared {
    /// Works with the table, and gives what has to be noted to the one who writes, in the order in which it happened.
    fn with<T>(&self, work: impl FnOnce(&mut Table) -> T) -> T {
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        let done = work(&mut table);
        table.edits.drain(..).for_each(|edit| self.scribe.write(edit));
        done
    }

    /// The file as it is now, or `None` when it cannot be read.
    async fn look_at(&self, source: String) -> Option<Facts> {
        let shelf = self.shelf.clone();
        on_a_thread(move || shelf.source(&source)?.facts()).await.ok()
    }
}

/// A thread of its own for whoever works with files. A shelf that never answers then holds up nobody else, not even the end of the app.
struct OwnThread;

async fn on_a_thread<T: Send + 'static>(work: impl FnOnce() -> io::Result<T> + Send + 'static) -> io::Result<T> {
    let (done, answer) = oneshot::channel();
    std::thread::Builder::new().name("files".to_owned()).spawn(move || drop(done.send(work())))?;
    answer.await.map_err(io::Error::other)?
}

/// Milliseconds since 1970.
fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

/// Forgets everything about the files of a core that the phone is not connected with any more: the partial ones, and the notes in `notes`. It
/// may block. Its [`Files`] have to be closed before.
pub fn forget(notes: &Path, core: &str, shelf: &dyn Shelf) -> io::Result<()> {
    let notes = Notes::open(notes.to_owned(), core)?;
    let begun = notes.read()?.receives.into_values().filter(|receiving| receiving.landed.is_none());
    // One that cannot be thrown away now is one that the shelf knows, and nobody else.
    begun.for_each(|receiving| drop(shelf.store(&receiving.offer).and_then(|mut store| store.discard())));
    notes.remove()
}

fn refused(error: &io::Error) -> PhoneError {
    PhoneError::Refused { code: Some("file".into()), message: error.to_string() }
}

impl Connection {
    /// The files between this phone and the core. One of these at a time for a connection.
    pub fn files(&self, options: FilesOptions) -> Result<Files, PhoneError> {
        let not_direct = || PhoneError::Refused { code: Some("notDirect".into()), message: "Files need a direct connection.".into() };
        let pinned = self.pinned.clone().ok_or_else(not_direct)?;
        let FilesOptions { shelf, notes, carries } = options;
        let notes = Notes::open(notes, &self.core().id).map_err(|error| refused(&error))?;
        let table = Table::new(notes.read().map_err(|error| refused(&error))?);
        let shared = Arc::new(Shared {
            inner: self.inner.clone(),
            pinned,
            shelf,
            scribe: Scribe::new(notes.clone()).map_err(|error| refused(&error))?,
            notes,
            carries,
            list: watch::Sender::new(table.show()),
            table: Mutex::new(table),
            wake: Notify::new(),
        });
        let keeper = self.inner.runtime.spawn(keeper::keep(shared.clone()));
        Ok(Files { shared, keeper })
    }
}

impl Files {
    /// The files as they stand now, with everything that was asked for before this.
    pub fn list(&self) -> FileList {
        self.shared.with(|table| table.show())
    }

    /// The list and its changes, a moment behind [`list`](Self::list): a file that is offered comes into it as [`FileState::Offered`], and
    /// how far one is changes a few times a second.
    pub fn watch(&self) -> watch::Receiver<FileList> {
        self.shared.list.subscribe()
    }

    /// Sends a file to the computer. It is in the list when this returns, and nothing has to be repeated for it: not when the computer is
    /// away, nor when it has too much to do, nor when the app ends. The same id again is the same file. The only error is an id that
    /// [`new_file_id`] did not make.
    pub fn send(&self, file: NewFile) -> Result<(), PhoneError> {
        self.send_at(file, now_ms())
    }

    /// Like [`Self::send`], with the time of the share in epoch milliseconds.
    pub fn send_at(&self, file: NewFile, at: u64) -> Result<(), PhoneError> {
        let id: OfferId = file.id.parse().map_err(|error: &str| PhoneError::Refused { code: Some("invalidId".into()), message: error.into() })?;
        self.shared.with(|table| table.send(id, file, at));
        self.shared.wake.notify_one();
        Ok(())
    }

    /// The person wants a file that was offered. It is received from here on, over as many connections as it takes.
    pub fn accept(&self, id: &str) {
        self.wish(id, Wish::Accept);
    }

    pub fn refuse(&self, id: &str) {
        self.wish(id, Wish::Refuse);
    }

    /// Holds a transfer until it is resumed, here or at the computer.
    pub fn pause(&self, id: &str) {
        self.wish(id, Wish::Pause);
    }

    /// Goes on with one that was paused, or that failed for a reason the person has seen to.
    pub fn resume(&self, id: &str) {
        self.wish(id, Wish::Resume);
    }

    /// Ends a transfer, and what came of it is thrown away on both sides. One that the computer has not heard of it never hears of.
    pub fn cancel(&self, id: &str) {
        self.wish(id, Wish::Cancel);
    }

    /// Notes what the person wants. For a transfer that nobody knows, or that has ended, it changes nothing.
    fn wish(&self, id: &str, wish: Wish) {
        if let Ok(id) = id.parse() {
            self.shared.with(|table| table.wish(id, wish));
            self.shared.wake.notify_one();
        }
    }

    /// Until all that was said here so far is on the disk, or could not be written. An app that is ended before that forgets it.
    pub async fn is_written(&self) {
        self.shared.scribe.is_done().await;
    }

    /// Stops moving files and writes down what has come. Offers and transfers stay as they are. It takes five seconds at most: what a
    /// [`Shelf`] has not written down by then the next connection brings again.
    pub async fn close(mut self) {
        self.shared.with(|table| table.close());
        self.shared.wake.notify_one();
        if tokio::time::timeout(CLOSE_WITHIN, &mut self.keeper).await.is_err() {
            self.keeper.abort();
        }
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        // The keeper lets go of the lines, and each transfer writes down what it has.
        self.shared.with(|table| table.close());
        self.shared.wake.notify_one();
    }
}
