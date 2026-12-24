//! The files that pass between this phone and a core (docs/adr/0027).
//!
//! The core keeps the book of them, and says over the conversation what is offered and how things stand. The bytes of each file go
//! over a connection of its own, which the phone always makes, also for a file it receives, and makes again after a break. What only
//! the phone knows, where a file came from or landed, it notes beside its other things, so a transfer goes on after the app was
//! ended.
//!
//! An app gives a [`Shelf`], shows [`Files::watch`], and calls [`Files::accept`] for what the person wants. Whether to ask, on mobile
//! data for one, is the app's to decide; nothing is received that was not accepted.

mod cut;
mod folder;
mod keeper;
mod notes;

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mixdog_app_protocol::v2::files::FileTransfer as Seen;
pub use mixdog_app_protocol::v2::files::{FileFailure, FileFrom, FileState, FileWay};
use mixdog_app_server_client::{CallOptions, ClientError, Json, ProtocolClient};
/// What a [`Shelf`] is written with.
pub use mixdog_parcel::{Facts, Held, Landed, Offer, Source, Stamp, Store, Volume};
use mixdog_parcel::{From, OfferId, clean_file_name};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

pub use folder::{FileSource, Folder, FolderStore};

use crate::connection::Inner;
use crate::reach::{AssociationId, PinnedConnector, hosts};
use crate::{Connection, PhoneError};
use keeper::Table;
use notes::{Notes, Sending};

/// Where an app keeps files. Both calls may block, and come on threads that may.
pub trait Shelf: Send + Sync + 'static {
    /// The place of an offer, for a file that is received. The same offer gets the same place again, with what an earlier try left. Its name
    /// is one part of a path that any system can hold.
    fn store(&self, offer: &Offer) -> io::Result<Box<dyn Store>>;

    /// What `reference` names: a path, or an address of Android's. It has to name the same file after the app was ended.
    fn source(&self, reference: &str) -> io::Result<Box<dyn Source>>;
}

/// One file as an app shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTransfer {
    pub id: String,
    pub way: FileWay,
    pub name: String,
    pub size: u64,
    pub from: FileFrom,
    pub note: Option<String>,
    /// The session a file for the computer goes to.
    pub session: Option<String>,
    pub state: FileState,
    /// Why it failed.
    pub why: Option<FileFailure>,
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
    /// The core has said what there is. Before that an empty list says nothing.
    pub known: bool,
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
    /// Which transfers this program moves. An app moves all of them; a program that was called for one file leaves the others to
    /// whoever has them.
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
    carries: Box<dyn Fn(&FileTransfer) -> bool + Send + Sync>,
    table: Mutex<Table>,
    list: watch::Sender<FileList>,
    /// Something changed that the keeper has to look at.
    wake: Notify,
}

impl Shared {
    fn table(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks something of the core that is safe to ask again, as every `files/` call is.
    async fn ask(&self, method: &str, params: Json) -> Result<Seen, PhoneError> {
        #[derive(Deserialize)]
        struct News {
            transfer: Seen,
        }
        let client = self.inner.client().await?;
        let (answer, since) = loop {
            let since = self.table().heard;
            match client.call_raw(method, params.clone(), CallOptions::default()).await {
                Err(ClientError::ConnectionLost | ClientError::OpNotApplied(_) | ClientError::OpOutcomeUnknown { .. }) => {}
                answer => break (answer?, since),
            }
        };
        let News { transfer } = News::deserialize(answer).map_err(|error| PhoneError::Protocol(format!("{method}: {error}")))?;
        self.table().answered(transfer.clone(), since);
        self.wake.notify_one();
        Ok(transfer)
    }

    /// What `transfer` looks like here.
    fn show(&self, transfer: &Seen) -> FileTransfer {
        self.table().show(transfer)
    }
}

/// Work with files, on a thread that may block.
async fn on_a_thread<T: Send + 'static>(work: impl FnOnce() -> io::Result<T> + Send + 'static) -> io::Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(io::Error::other)?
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
        let shared = Arc::new(Shared {
            inner: self.inner.clone(),
            pinned,
            shelf,
            table: Mutex::new(Table::new(notes.read().map_err(|error| refused(&error))?)),
            notes,
            carries,
            list: watch::Sender::default(),
            wake: Notify::new(),
        });
        let keeper = self.inner.runtime.spawn(keeper::keep(shared.clone()));
        Ok(Files { shared, keeper })
    }
}

impl Files {
    pub fn list(&self) -> FileList {
        self.shared.list.borrow().clone()
    }

    /// The list and its changes: a file that is offered comes into it as [`FileState::Offered`], and how far one is changes a few
    /// times a second.
    pub fn watch(&self) -> watch::Receiver<FileList> {
        self.shared.list.subscribe()
    }

    /// The person wants a file that was offered. It is received from here on, over as many connections as it takes.
    pub async fn accept(&self, id: &str) -> Result<FileTransfer, PhoneError> {
        self.ask("files/answer", json!({ "id": id, "accept": true })).await
    }

    pub async fn refuse(&self, id: &str) -> Result<FileTransfer, PhoneError> {
        self.ask("files/answer", json!({ "id": id, "accept": false })).await
    }

    /// Holds a transfer until it is resumed, here or at the computer.
    pub async fn pause(&self, id: &str) -> Result<FileTransfer, PhoneError> {
        self.shared.table().control(id, |control| control.pause());
        self.ask("files/pause", json!({ "id": id })).await
    }

    /// Goes on with one that was paused, or that failed for a reason the person has seen to.
    pub async fn resume(&self, id: &str) -> Result<FileTransfer, PhoneError> {
        self.ask("files/resume", json!({ "id": id })).await
    }

    /// Ends a transfer, and what came of it is thrown away on both sides. The core answers `noSuchTransfer` for one that it has not
    /// heard of; it is not offered any more then.
    pub async fn cancel(&self, id: &str) -> Result<FileTransfer, PhoneError> {
        self.shared.table().control(id, |control| control.cancel());
        // One that the core has not heard of is not offered any more, whenever it wakes up.
        if let Some(id) = id.parse().ok().filter(|id| !self.shared.table().knows(id)) {
            self.shared.forget(id).await;
        }
        self.ask("files/cancel", json!({ "id": id })).await
    }

    /// Offers a file to the computer, which agrees at once or refuses in its own words ([`PhoneError::Refused`]). It is sent from here
    /// on. Nothing has to be repeated when the app ends meanwhile: the file is noted before the core hears of it.
    pub async fn send(&self, file: NewFile) -> Result<FileTransfer, PhoneError> {
        let NewFile { id, source, name, note, session } = file;
        let id: OfferId = id.parse().map_err(|error: &str| PhoneError::Refused { code: Some("invalidId".into()), message: error.into() })?;
        let (shelf, reference) = (self.shared.shelf.clone(), source.clone());
        let facts = on_a_thread(move || shelf.source(&reference)?.facts()).await.map_err(|error| refused(&error))?;
        let offer = Offer { id, name: clean_file_name(&name), size: facts.size, stamp: facts.stamp, from: From::Person, note };
        let sending = Sending { source, offer, session, at: hosts::now() };
        self.shared.offer(sending, true).await
    }

    async fn ask(&self, method: &str, params: Json) -> Result<FileTransfer, PhoneError> {
        let transfer = self.shared.ask(method, params).await?;
        Ok(self.shared.show(&transfer))
    }

    /// Stops moving files and writes down what has come. Offers and transfers stay as they are.
    pub async fn close(mut self) {
        self.shared.table().close();
        self.shared.wake.notify_one();
        let _ = (&mut self.keeper).await;
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        // The keeper lets go of the lines, and each transfer writes down what it has.
        self.shared.table().close();
        self.shared.wake.notify_one();
    }
}

/// An offer under way. It is made again after its caller let go of it, but not beside it.
struct Offering<'a>(&'a Shared, OfferId);

impl Drop for Offering<'_> {
    fn drop(&mut self) {
        self.0.table().offering.retain(|id| *id != self.1);
    }
}

impl Shared {
    /// Offers a file for the first time, or again (`is_new` is false): one that was promised before is kept when the core does not take it
    /// now, since nobody is there to hear of that, and is offered another time.
    async fn offer(&self, sending: Sending, is_new: bool) -> Result<FileTransfer, PhoneError> {
        let (notes, noted, id) = (self.notes.clone(), sending.clone(), sending.offer.id);
        on_a_thread(move || notes.change(|content| drop(content.sends.insert(noted.offer.id, noted)))).await.map_err(|error| refused(&error))?;
        {
            let mut table = self.table();
            table.sends.insert(id, sending.clone());
            table.offering.push(id);
        }
        let Sending { offer, session, .. } = sending;
        let mut params = json!({ "id": id, "name": offer.name, "size": offer.size, "stamp": offer.stamp });
        if let Some(note) = offer.note {
            params["note"] = json!(note);
        }
        if let Some(session) = session {
            params["threadId"] = json!(session);
        }
        let _offering = Offering(self, id);
        let mut offered = self.ask("files/offer", params).await;
        // The person cancelled it while the core was asked, and may have been heard first.
        if offered.as_ref().is_ok_and(|transfer| !keeper::is_ended(transfer) && !self.table().sends.contains_key(&id)) {
            offered = self.ask("files/cancel", json!({ "id": id })).await;
        }
        if is_new && matches!(offered, Err(PhoneError::Refused { .. })) {
            self.forget(id).await;
        }
        offered.map(|transfer| self.show(&transfer))
    }

    async fn forget(&self, id: OfferId) {
        self.table().sends.remove(&id);
        let notes = self.notes.clone();
        let _ = on_a_thread(move || notes.change(|content| drop(content.sends.remove(&id)))).await;
    }
}
