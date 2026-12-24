//! This computer's end of a transfer: the threads that touch the files, the folder a file is received into, and the source of one
//! that is sent.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use std::time::SystemTime;

use mixdog_fsio::Unlaned;
use mixdog_parcel::Facts;
use mixdog_parcel::Held;
use mixdog_parcel::Landed;
use mixdog_parcel::Offer;
use mixdog_parcel::OfferId;
use mixdog_parcel::Stamp;
use mixdog_parcel::Store;
use mixdog_parcel::Volume;
use mixdog_parcel::Worker;
use mixdog_parcel_folder::FileSource;
use mixdog_parcel_folder::FolderStore;
use tokio::sync::oneshot;

use crate::book::Book;
use crate::book::BookError;
use crate::book::Key;
use crate::book::Seen;
use crate::transfer::Transfer;

/// A thread for each job. A file can lie on a drive that answers when it likes, and a transfer lasts for hours: neither may hold a
/// lane that others wait for.
pub(crate) struct OwnThread;

impl Worker for OwnThread {
    fn run(&self, job: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        std::thread::Builder::new().name("parcel".to_owned()).spawn(job).map(drop)
    }
}

/// What `work` gives, done on a thread of its own.
pub(crate) async fn on_a_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> io::Result<T> {
    let (done, answer) = oneshot::channel();
    OwnThread.run(Box::new(move || drop(done.send(work()))))?;
    answer.await.map_err(|_| io::Error::other("the work on a file ended early"))
}

/// The store of a file that is received, and the note in the book that it landed. The note is written before the phone hears of it,
/// so that a core that ends in between does not ask for the file again.
pub(crate) struct Landing {
    pub(crate) store: FolderStore,
    pub(crate) book: Arc<Book>,
    pub(crate) key: Key,
}

impl Store for Landing {
    fn held(&mut self) -> io::Result<Held> {
        self.store.held()
    }

    fn tail(&mut self, held: u64, length: usize) -> io::Result<Vec<u8>> {
        self.store.tail(held, length)
    }

    fn volume(&mut self) -> io::Result<Option<Volume>> {
        Ok(self.store.volume()?.map(|volume| (self.book.options.volume)(volume)))
    }

    fn begin(&mut self, facts: &Facts, from: u64) -> io::Result<()> {
        self.store.begin(facts, from)
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.store.write(at, bytes)
    }

    fn checkpoint(&mut self, held: u64) -> io::Result<()> {
        self.store.checkpoint(held)
    }

    fn finish(&mut self) -> io::Result<Landed> {
        let landed = self.store.finish()?;
        self.book.landed(&self.key, &landed);
        Ok(landed)
    }

    fn discard(&mut self) -> io::Result<()> {
        self.store.discard()
    }
}

/// How long the job of an earlier connection may take to let go of the partial file.
const LETTING_GO: [Duration; 5] =
    [Duration::from_millis(10), Duration::from_millis(50), Duration::from_millis(250), Duration::from_secs(1), Duration::from_secs(3)];

/// The folder of a file that is received. The one in the downloads is the core's to make, also when it was deleted meanwhile; the one
/// of a session is not.
pub(crate) fn open_folder(transfer: &Transfer) -> io::Result<FolderStore> {
    if transfer.thread_id.is_none() {
        mixdog_fsio::create_dir_all(&Unlaned, &transfer.path)?;
    }
    open_place(transfer)
}

/// Removes the partial file of a transfer. The thread that wrote it may still be on its way out.
pub(crate) fn discard(transfer: &Transfer) -> io::Result<()> {
    open_place(transfer)?.discard()
}

fn open_place(transfer: &Transfer) -> io::Result<FolderStore> {
    let mut patience = LETTING_GO.iter();
    loop {
        match FolderStore::open(&transfer.path, &transfer.offer()) {
            Err(error) if error.kind() == io::ErrorKind::ResourceBusy => match patience.next() {
                Some(wait) => mixdog_fsio::sleep(&Unlaned, *wait),
                None => return Err(error),
            },
            opened => return opened,
        }
    }
}

/// Whether the folder takes a file of that size now, and the volume it is on. A partial file is begun and taken away again: nothing else
/// says whether a folder can be written.
pub(crate) fn try_folder(transfer: &Transfer, as_seen: &Seen) -> Result<Option<Volume>, BookError> {
    let refusal = |error: io::Error| match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => BookError::NoSpace,
        _ => BookError::Unwritable(error.to_string()),
    };
    let mut store = open_folder(transfer).map_err(refusal)?;
    let volume = store.volume().map_err(refusal)?.map(|volume| as_seen(volume));
    if volume.is_some_and(|volume| volume.room(0) < transfer.size) {
        return Err(BookError::NoSpace);
    }
    store.begin(&transfer.facts(), 0).and_then(|()| store.discard()).map_err(refusal)?;
    Ok(volume)
}

/// The file that was offered to a phone, or `None` when what stands there now is another version of it. A phone compares them too, but
/// it may be a stranger's by now, and the person offered it this one and no later one.
pub(crate) fn open_source(transfer: &Transfer) -> io::Result<Option<FileSource>> {
    use mixdog_parcel::Source as _;
    let mut source = FileSource::open(&transfer.path)?;
    Ok((source.facts()? == transfer.facts()).then_some(source))
}

/// The file at `path` as it is now.
pub(crate) fn look_at(path: &Path) -> Result<Facts, BookError> {
    use mixdog_parcel::Source as _;
    // Asked first: opening does not say of a link that leads nowhere what it is, and Windows does not say it of a folder.
    match mixdog_fsio::metadata(&Unlaned, path) {
        Ok(metadata) if !metadata.is_file() => return Err(BookError::NotAFile),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(BookError::NoFile),
        _ => {}
    }
    FileSource::open(path).and_then(|mut source| source.facts()).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => BookError::NoFile,
        io::ErrorKind::InvalidInput => BookError::NotAFile,
        _ => BookError::Unreadable(error.to_string()),
    })
}

/// Throws away what stands in `folder` for offers that are not in `known` and was not touched for `after`. `true` when something of
/// that kind stays, or when the folder cannot be read now: it has to be looked at again.
pub(crate) fn sweep(folder: &str, known: &[OfferId], now: u64, after: Duration) -> bool {
    let entries = match mixdog_fsio::read_dir(&Unlaned, folder) {
        Ok(entries) => entries,
        Err(error) => return error.kind() != io::ErrorKind::NotFound,
    };
    // An offer's files count as one: the newest of them says when it was touched.
    let mut found: HashMap<OfferId, Option<Duration>> = HashMap::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|name| name.strip_prefix(".coy-")?.get(..32)?.parse().ok()) else { continue };
        let changed = entry.metadata(&Unlaned).and_then(|metadata| metadata.modified()).ok().and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok());
        let newest = found.entry(id).or_insert(changed);
        *newest = newest.zip(changed).map(|(one, other)| one.max(other));
    }
    let untouched = |changed: Option<Duration>| changed.is_some_and(|changed| u128::from(now).saturating_sub(changed.as_millis()) >= after.as_millis());
    let (old, rest): (Vec<_>, Vec<_>) = found.into_iter().partition(|(id, changed)| !known.contains(id) && untouched(*changed));
    let mut stays = !rest.is_empty();
    for (id, _) in old {
        // Through the store, whose lock says whether somebody is at it all the same.
        let offer = Offer { id, name: String::new(), size: 0, stamp: Stamp::new("").expect("a short stamp"), from: mixdog_parcel::From::Person, note: None };
        stays |= FolderStore::open(folder, &offer).and_then(|mut store| store.discard()).is_err();
    }
    stays
}
