//! A store over files that somebody else opens. An app on Android gets descriptors of the folders it shares with others, not paths, and
//! the system decides who sees a file before it is whole. A [`Drawer`] has that part. How many bytes count is written down here, in the
//! app's own folder, together with the place: the same offer finds its place again, also after the person chose another folder.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use mixdog_parcel::{Facts, Held, Landed, Offer, OfferId, Source, Store, Volume, clean_file_name, other_name};
use serde::{Deserialize, Serialize};

use super::{FileSource, Shelf};
use crate::reach::hosts;

const VERSION: u32 = 1;
const MAX_NAMES: u32 = 10_000;
const ENDING: &str = "json";

/// Where the files themselves are. Every call may block. A place is an address of the drawer's own making.
pub trait Drawer: Send + Sync + 'static {
    /// Makes an empty place for the file of the offer `id`, which nobody sees before it has [landed](Self::land).
    fn create(&self, id: &str) -> io::Result<String>;

    /// The file at `place`, to be read and written, with a position of its own. [`io::ErrorKind::NotFound`] when it is not there any more,
    /// or has landed: what the person has by then is not written to again.
    fn open(&self, place: &str) -> io::Result<File>;

    /// Gives the file at `place` its name and shows it, never in the place of another file. `None` when the name is taken.
    fn land(&self, place: &str, name: &str) -> io::Result<Option<Landed>>;

    /// Removes the file at `place`. One that has landed stays, and one that is not there is no error.
    fn discard(&self, place: &str) -> io::Result<()>;

    /// These places are still wanted, and the drawer may throw away every other one that has not landed. It is told once, before anything
    /// else.
    fn keep(&self, places: Vec<String>);

    /// A file to send, to be read. [`Shelf::source`] says what `reference` is.
    fn source(&self, reference: &str) -> io::Result<File>;
}

/// The [`Shelf`] over a [`Drawer`]. An app has one, for all its connections.
#[derive(Clone)]
pub struct DrawerShelf(Arc<Inner>);

struct Inner {
    /// The folder for the records.
    records: PathBuf,
    drawer: Arc<dyn Drawer>,
    /// The offers that have a store now: one that was let go may still be in a call when the next one begins.
    taken: Mutex<HashSet<OfferId>>,
}

impl DrawerShelf {
    /// `records` is made when it is missing, and is the same one every time.
    pub fn open(records: impl Into<PathBuf>, drawer: Arc<dyn Drawer>) -> io::Result<Self> {
        let records = records.into();
        fs::create_dir_all(&records)?;
        let mut places = Vec::new();
        for entry in fs::read_dir(&records)?.flatten() {
            let path = entry.path();
            match (path.extension().is_some_and(|ending| ending == ENDING), Record::read(&path)) {
                (true, Ok(Some(record))) => places.push(record.place),
                // It may be readable again, and until then nothing is thrown away.
                (true, Err(error)) => return Err(error),
                // An app that was ended while it wrote leaves half of the next version.
                _ => drop(fs::remove_file(&path)),
            }
        }
        drawer.keep(places);
        Ok(Self(Arc::new(Inner { records, drawer, taken: Mutex::default() })))
    }
}

impl Shelf for DrawerShelf {
    fn store(&self, offer: &Offer) -> io::Result<Box<dyn Store>> {
        Ok(Box::new(DrawerStore::open(self.0.clone(), offer)?))
    }

    fn source(&self, reference: &str) -> io::Result<Box<dyn Source>> {
        Ok(Box::new(FileSource::of(self.0.drawer.source(reference)?)?))
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Record {
    v: u32,
    place: String,
    held: u64,
    facts: Option<Facts>,
}

impl Record {
    /// `None` when there is none, or none that reads.
    fn read(path: &Path) -> io::Result<Option<Self>> {
        match fs::read(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            text => Ok(serde_json::from_slice::<Self>(&text?).ok().filter(|record| record.v == VERSION)),
        }
    }
}

struct DrawerStore {
    shelf: Arc<Inner>,
    id: OfferId,
    name: String,
    path: PathBuf,
    /// Both or neither.
    at: Option<(Record, File)>,
    facts: Option<Facts>,
}

impl DrawerStore {
    fn open(shelf: Arc<Inner>, offer: &Offer) -> io::Result<Self> {
        if !shelf.taken.lock().unwrap_or_else(PoisonError::into_inner).insert(offer.id) {
            return Err(io::Error::new(io::ErrorKind::ResourceBusy, "another transfer of this file has not ended"));
        }
        let path = shelf.records.join(format!("{}.{ENDING}", offer.id));
        // From here on the end of the store gives the offer free.
        let mut store = Self { shelf, id: offer.id, name: clean_file_name(&offer.name), path, at: None, facts: None };
        if let Some(record) = Record::read(&store.path)? {
            match store.shelf.drawer.open(&record.place) {
                Ok(file) => store.at = Some((record, file)),
                // The system or the person has thrown it away.
                Err(error) if error.kind() == io::ErrorKind::NotFound => store.forget()?,
                Err(error) => return Err(error),
            }
        }
        Ok(store)
    }

    /// The place, made when there is none.
    fn place(&mut self) -> io::Result<&mut (Record, File)> {
        if self.at.is_none() {
            let drawer = &self.shelf.drawer;
            let place = drawer.create(&self.id.to_string())?;
            let record = Record { v: VERSION, place, held: 0, facts: None };
            // Before the first byte: what nobody knows of nobody throws away.
            let opened = self.note(&record).and_then(|()| drawer.open(&record.place));
            self.at = Some((record.clone(), opened.inspect_err(|_| drop(drawer.discard(&record.place)))?));
        }
        Ok(self.at.as_mut().expect("made above"))
    }

    fn note(&self, record: &Record) -> io::Result<()> {
        hosts::replace(&self.shelf.records, &self.path, record)
    }

    fn begun(&self) -> io::Result<(&Record, &File, &Facts)> {
        let begun = self.at.as_ref().zip(self.facts.as_ref()).map(|((record, file), facts)| (record, file, facts));
        begun.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the transfer has not begun"))
    }

    fn forget(&self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

impl Drop for DrawerStore {
    fn drop(&mut self) {
        self.at = None;
        self.shelf.taken.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.id);
    }
}

impl Store for DrawerStore {
    fn held(&mut self) -> io::Result<Held> {
        match &self.at {
            Some((record, file)) if record.facts.is_some() && file.metadata()?.len() >= record.held => {
                Ok(Held { bytes: record.held, facts: record.facts.clone() })
            }
            _ => Ok(Held::default()),
        }
    }

    fn tail(&mut self, held: u64, length: usize) -> io::Result<Vec<u8>> {
        let (_, file) = self.at.as_mut().ok_or(io::ErrorKind::NotFound)?;
        file.seek(SeekFrom::Start(held.checked_sub(length as u64).ok_or(io::ErrorKind::InvalidInput)?))?;
        let mut bytes = vec![0; length];
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn volume(&mut self) -> io::Result<Option<Volume>> {
        let has_begun = self.facts.is_some();
        let held = self.held()?.bytes;
        let (_, file) = self.place()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let (metadata, Ok(volume)) = (file.metadata()?, rustix::fs::fstatvfs(&*file)) else { return Ok(None) };
            // What lies behind the bytes that count goes away when the transfer begins, and only then.
            let goes = if has_begun { 0 } else { metadata.len().saturating_sub(held) };
            let bytes = |blocks: u64| blocks.saturating_mul(volume.f_frsize);
            let (free, size) = (bytes(volume.f_bavail).saturating_add(goes), bytes(volume.f_blocks));
            Ok(Some(Volume { number: metadata.dev(), free, size }).filter(|volume| volume.size > 0))
        }
        #[cfg(not(unix))]
        {
            let _ = (file, has_begun, held);
            Ok(None)
        }
    }

    fn begin(&mut self, facts: &Facts, from: u64) -> io::Result<()> {
        let (record, file) = self.place()?;
        if file.metadata()?.len() < from {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the partial file is shorter than that"));
        }
        // The number goes first, and for good: a crash after the cut would leave it over other bytes.
        if from == 0 && record.facts.is_some() {
            (record.held, record.facts) = (0, None);
            let record = record.clone();
            self.note(&record)?;
        }
        self.place()?.1.set_len(from)?;
        self.facts = Some(facts.clone());
        Ok(())
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let mut file = self.begun()?.1;
        file.seek(SeekFrom::Start(at))?;
        file.write_all(bytes)
    }

    fn checkpoint(&mut self, held: u64) -> io::Result<()> {
        let (record, file, facts) = self.begun()?;
        // What a write left that failed half-way.
        if file.metadata()?.len() > held {
            file.set_len(held)?;
        }
        file.sync_data()?;
        let next = Record { held, facts: Some(facts.clone()), ..record.clone() };
        self.note(&next)?;
        self.place()?.0 = next;
        Ok(())
    }

    fn finish(&mut self) -> io::Result<Landed> {
        let (record, file, facts) = self.begun()?;
        if file.metadata()?.len() != facts.size {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "the partial file is not whole"));
        }
        file.sync_all()?;
        for nth in 1..=MAX_NAMES {
            if let Some(landed) = self.shelf.drawer.land(&record.place, &other_name(&self.name, nth))? {
                self.at = None;
                let _ = self.forget();
                return Ok(landed);
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "no name is free"))
    }

    fn discard(&mut self) -> io::Result<()> {
        if let Some((record, _)) = &self.at {
            self.shelf.drawer.discard(&record.place)?;
        }
        self.at = None;
        self.forget()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use mixdog_parcel::Stamp;

    use super::super::notes::{Content, Notes, Receiving};
    use super::*;

    /// A folder whose files have other names than their places, as those of Android's have.
    struct Shared {
        folder: PathBuf,
        made: AtomicU32,
        kept: Mutex<Vec<String>>,
    }

    impl Shared {
        fn new(folder: &Path) -> Arc<Self> {
            fs::create_dir_all(folder).unwrap();
            Arc::new(Self { folder: folder.to_owned(), made: AtomicU32::new(0), kept: Mutex::default() })
        }

        fn at(&self, place: &str) -> PathBuf {
            self.folder.join(format!(".pending-{place}"))
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }

    impl Drawer for Shared {
        fn create(&self, _: &str) -> io::Result<String> {
            let place = self.made.fetch_add(1, Ordering::Relaxed).to_string();
            File::create_new(self.at(&place)).map(|_| place)
        }

        fn open(&self, place: &str) -> io::Result<File> {
            File::options().read(true).write(true).open(self.at(place))
        }

        fn land(&self, place: &str, name: &str) -> io::Result<Option<Landed>> {
            let target = self.folder.join(name);
            if target.exists() {
                return Ok(None);
            }
            fs::rename(self.at(place), &target)?;
            Ok(Some(Landed { name: name.to_owned(), place: target.to_string_lossy().into_owned() }))
        }

        fn discard(&self, place: &str) -> io::Result<()> {
            fs::remove_file(self.at(place)).or_else(|error| if error.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
        }

        fn keep(&self, places: Vec<String>) {
            *self.kept.lock().unwrap() = places;
        }

        fn source(&self, reference: &str) -> io::Result<File> {
            File::open(reference)
        }
    }

    fn offer(byte: u8, size: u64) -> Offer {
        let stamp = Stamp::new("s").unwrap();
        Offer { id: OfferId::from_bytes([byte; 16]), name: "a.txt".into(), size, stamp, from: mixdog_parcel::From::Person, note: None }
    }

    fn files(folder: &Path) -> usize {
        fs::read_dir(folder).unwrap().count()
    }

    #[test]
    fn descriptors_are_a_store() {
        let folder = tempfile::tempdir().unwrap();
        let (records, drawer) = (folder.path().join("records"), Shared::new(&folder.path().join("Coy")));
        let shelf = DrawerShelf::open(&records, drawer.clone()).unwrap();
        mixdog_parcel::testing::store_kit(|offer| shelf.store(offer), |landed| fs::read(&landed.place));
        assert!(!drawer.names().iter().any(|name| name.starts_with('.')), "{:?}", drawer.names());
        assert_eq!(files(&records), 0);
    }

    #[test]
    fn an_offer_has_one_store_at_a_time() {
        let folder = tempfile::tempdir().unwrap();
        let shelf = DrawerShelf::open(folder.path().join("records"), Shared::new(folder.path())).unwrap();
        let first = shelf.store(&offer(1, 3)).unwrap();
        assert_eq!(shelf.store(&offer(1, 3)).err().unwrap().kind(), io::ErrorKind::ResourceBusy);
        assert!(shelf.store(&offer(2, 3)).is_ok());
        drop(first);
        assert!(shelf.store(&offer(1, 3)).is_ok());
    }

    /// The app is ended, and the system tidied up meanwhile.
    #[test]
    fn a_place_is_known_at_the_next_start_and_one_that_is_gone_begins_anew() {
        let folder = tempfile::tempdir().unwrap();
        let (records, shared) = (folder.path().join("records"), folder.path().join("Coy"));
        let hold = |shelf: &DrawerShelf, offer: &Offer| {
            let mut store = shelf.store(offer).unwrap();
            store.begin(&offer.facts(), 0).unwrap();
            store.write(0, b"ab").unwrap();
            store.checkpoint(2).unwrap();
        };
        let shelf = DrawerShelf::open(&records, Shared::new(&shared)).unwrap();
        hold(&shelf, &offer(1, 3));
        fs::write(records.join(format!("{}.json.x1", offer(1, 3).id)), "{").unwrap();
        let drawer = Shared::new(&shared);
        let shelf = DrawerShelf::open(&records, drawer.clone()).unwrap();
        assert_eq!((drawer.kept.lock().unwrap().clone(), files(&records)), (vec!["0".to_owned()], 1));
        assert_eq!(shelf.store(&offer(1, 3)).unwrap().held().unwrap().bytes, 2);

        fs::remove_file(drawer.at("0")).unwrap();
        let mut store = shelf.store(&offer(1, 3)).unwrap();
        assert_eq!(store.held().unwrap(), Held::default());
        store.discard().unwrap();
        assert_eq!((files(&records), files(&shared)), (0, 0));
    }

    /// The app was ended after the file had its name and before that was noted.
    #[test]
    fn a_file_that_landed_is_not_written_to_again_and_not_thrown_away() {
        let folder = tempfile::tempdir().unwrap();
        let (records, drawer) = (folder.path().join("records"), Shared::new(&folder.path().join("Coy")));
        let shelf = DrawerShelf::open(&records, drawer.clone()).unwrap();
        let mut store = shelf.store(&offer(1, 2)).unwrap();
        store.begin(&offer(1, 2).facts(), 0).unwrap();
        store.write(0, b"ab").unwrap();
        store.checkpoint(2).unwrap();
        drop(store);
        drawer.land("0", "a.txt").unwrap();
        let mut store = shelf.store(&offer(1, 2)).unwrap();
        assert_eq!(store.held().unwrap(), Held::default());
        store.discard().unwrap();
        assert_eq!(drawer.names(), ["a.txt"]);
    }
    /// The person has removed the computer from the phone in the middle of a film.
    #[test]
    fn what_a_forgotten_core_began_goes_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let (records, notes) = (folder.path().join("records"), folder.path().join("notes"));
        let drawer = Shared::new(&folder.path().join("Coy"));
        let shelf = DrawerShelf::open(&records, drawer.clone()).unwrap();
        for (core, byte) in [("one", 1), ("two", 2)] {
            let offer = offer(byte, 3);
            shelf.store(&offer).unwrap().begin(&offer.facts(), 0).unwrap();
            let receiving = Receiving { offer: offer.clone(), landed: None };
            let edit = |content: &mut Content| drop(content.receives.insert(offer.id, receiving.clone()));
            Notes::open(notes.clone(), core).unwrap().change(edit).unwrap();
        }
        crate::files::forget(&notes, "one", &shelf).unwrap();
        assert_eq!((drawer.names(), files(&records)), (vec![".pending-1".to_owned()], 1));
        let left = |core| Notes::open(notes.clone(), core).unwrap().read().unwrap().receives.len();
        assert_eq!((left("one"), left("two")), (0, 1));
    }
}
