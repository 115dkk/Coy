//! A folder that files are received into, and a file that is sent, over `std::fs`: for the software phone and for a folder of the
//! app's own. Android's shared folder has its own store (`drawer.rs`), held to the same checks (`mixdog_parcel::testing::store_kit`).
//!
//! Until a file is whole, `.coy-<id>.part` holds its bytes and `.coy-<id>.json` says how many of them count.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use mixdog_parcel::{Facts, Held, Landed, Offer, Source, Stamp, Store, Volume, clean_file_name, other_name};
use serde::{Deserialize, Serialize};

use super::Shelf;
use crate::reach::hosts;

const VERSION: u32 = 1;
const MAX_NAMES: u32 = 10_000;

/// Receives into one folder, which is made when it is missing. What it sends is named by its path.
#[derive(Clone, Debug)]
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self(folder.into())
    }
}

impl Shelf for Folder {
    fn store(&self, offer: &Offer) -> io::Result<Box<dyn Store>> {
        Ok(Box::new(FolderStore::open(&self.0, offer)?))
    }

    fn source(&self, reference: &str) -> io::Result<Box<dyn Source>> {
        Ok(Box::new(FileSource::open(reference)?))
    }
}

/// A regular file. It stays the one that was opened, whatever takes its name.
pub struct FileSource(File);

impl FileSource {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        // Asked first: opening a pipe would wait for its other end.
        if !fs::metadata(&path)?.is_file() {
            return Err(no_file());
        }
        File::open(path).map(Self)
    }

    /// One that somebody else has opened, with a position of its own.
    pub fn of(file: File) -> io::Result<Self> {
        if file.metadata()?.is_file() { Ok(Self(file)) } else { Err(no_file()) }
    }
}

fn no_file() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "it is not a file")
}

impl Source for FileSource {
    fn facts(&mut self) -> io::Result<Facts> {
        let metadata = self.0.metadata()?;
        let written = metadata.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        #[cfg(unix)]
        let number = std::os::unix::fs::MetadataExt::ino(&metadata);
        #[cfg(not(unix))]
        let number = 0;
        let size = metadata.len();
        let stamp = Stamp::new(format!("{size}.{written}.{number:x}")).ok_or(io::ErrorKind::InvalidData)?;
        Ok(Facts { size, stamp })
    }

    fn read_at(&mut self, at: u64, into: &mut [u8]) -> io::Result<usize> {
        self.0.seek(SeekFrom::Start(at))?;
        self.0.read(into)
    }
}

#[derive(Serialize, Deserialize)]
struct Record {
    v: u32,
    held: u64,
    facts: Facts,
}

/// The place of one offer in a folder. It holds the partial file locked: a transfer that was let go may still be in a call when the
/// next one begins.
pub struct FolderStore {
    folder: PathBuf,
    name: String,
    partial: PathBuf,
    record: PathBuf,
    file: Option<File>,
    facts: Option<Facts>,
}

impl FolderStore {
    pub fn open(folder: impl AsRef<Path>, offer: &Offer) -> io::Result<Self> {
        let folder = folder.as_ref().to_owned();
        fs::create_dir_all(&folder)?;
        let place = |ending: &str| folder.join(format!(".coy-{}.{ending}", offer.id));
        let (partial, record) = (place("part"), place("json"));
        let mut store = Self { folder, name: clean_file_name(&offer.name), partial, record, file: None, facts: None };
        store.file = match store.claim(false) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            claimed => Some(claimed?),
        };
        Ok(store)
    }

    fn claim(&self, create: bool) -> io::Result<File> {
        loop {
            let file = File::options().read(true).write(true).create(create).truncate(false).open(&self.partial)?;
            lock(&file)?;
            // Before the lock the last store may have given the file its name. Writing on would change a file that has landed.
            match is_at(&file, &self.partial) {
                Ok(true) => return Ok(file),
                Ok(false) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
    }

    fn begun(&self) -> io::Result<(&File, &Facts)> {
        self.file.as_ref().zip(self.facts.as_ref()).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the transfer has not begun"))
    }

    /// The record, and what an app that was ended left of one it was writing.
    fn remove_record(&self) -> io::Result<()> {
        remove(&self.record)?;
        hosts::remove_unfinished(&self.folder, &self.record);
        Ok(())
    }

    fn sync_folder(&self) -> io::Result<()> {
        #[cfg(unix)]
        File::open(&self.folder)?.sync_all()?;
        Ok(())
    }

    /// Takes the first free name with an empty file, and puts the whole one in its place. Not every system has a rename that never
    /// replaces, and Android refuses hard links to apps. A phone that dies between the two steps is left with the empty file.
    fn take_a_name(&self) -> io::Result<PathBuf> {
        for nth in 1..=MAX_NAMES {
            let target = self.folder.join(other_name(&self.name, nth));
            match File::create_new(&target) {
                Ok(_) => return fs::rename(&self.partial, &target).map(|()| target.clone()).inspect_err(|_| drop(fs::remove_file(&target))),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "no name is free"))
    }
}

/// [`io::ErrorKind::ResourceBusy`] when another store has it.
fn lock(file: &File) -> io::Result<()> {
    let busy = || io::Error::new(io::ErrorKind::ResourceBusy, "another transfer of this file has not ended");
    #[cfg(unix)]
    return match rustix::fs::flock(file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
        Err(rustix::io::Errno::WOULDBLOCK) => Err(busy()),
        locked => Ok(locked?),
    };
    #[cfg(not(unix))]
    return match file.try_lock() {
        Err(fs::TryLockError::WouldBlock) => Err(busy()),
        Err(fs::TryLockError::Error(error)) => Err(error),
        Ok(()) => Ok(()),
    };
}

fn is_at(file: &File, path: &Path) -> io::Result<bool> {
    let there = fs::symlink_metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let here = file.metadata()?;
        Ok((here.dev(), here.ino()) == (there.dev(), there.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        Ok(there.is_file())
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

impl Store for FolderStore {
    fn held(&mut self) -> io::Result<Held> {
        let Some(file) = &self.file else { return Ok(Held::default()) };
        let record = match fs::read(&self.record) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Held::default()),
            text => serde_json::from_slice::<Record>(&text?).ok().filter(|record| record.v == VERSION),
        };
        match record {
            Some(record) if file.metadata()?.len() >= record.held => Ok(Held { bytes: record.held, facts: Some(record.facts) }),
            _ => Ok(Held::default()),
        }
    }

    fn tail(&mut self, held: u64, length: usize) -> io::Result<Vec<u8>> {
        let mut file = self.file.as_ref().ok_or(io::ErrorKind::NotFound)?;
        file.seek(SeekFrom::Start(held.checked_sub(length as u64).ok_or(io::ErrorKind::InvalidInput)?))?;
        let mut bytes = vec![0; length];
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn volume(&mut self) -> io::Result<Option<Volume>> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let (Ok(folder), Ok(volume)) = (fs::metadata(&self.folder), rustix::fs::statvfs(&self.folder)) else { return Ok(None) };
            // What lies behind the bytes that count goes away when the transfer begins, and only then.
            let goes = match &self.file {
                Some(file) if self.facts.is_none() => file.metadata()?.len().saturating_sub(self.held()?.bytes),
                _ => 0,
            };
            let bytes = |blocks: u64| blocks.saturating_mul(volume.f_frsize);
            let (free, size) = (bytes(volume.f_bavail).saturating_add(goes), bytes(volume.f_blocks));
            Ok(Some(Volume { number: folder.dev(), free, size }).filter(|volume| volume.size > 0))
        }
        #[cfg(not(unix))]
        Ok(None)
    }

    fn begin(&mut self, facts: &Facts, from: u64) -> io::Result<()> {
        let file = match self.file.take() {
            Some(file) => file,
            None => self.claim(true)?,
        };
        if file.metadata()?.len() < from {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the partial file is shorter than that"));
        }
        // The number goes first, and for good: a crash after the cut would leave it over other bytes.
        if from == 0 {
            self.remove_record()?;
            self.sync_folder()?;
        }
        file.set_len(from)?;
        (self.file, self.facts) = (Some(file), Some(facts.clone()));
        Ok(())
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let mut file = self.begun()?.0;
        file.seek(SeekFrom::Start(at))?;
        file.write_all(bytes)
    }

    fn checkpoint(&mut self, held: u64) -> io::Result<()> {
        let (file, facts) = self.begun()?;
        // What a write left that failed half-way.
        if file.metadata()?.len() > held {
            file.set_len(held)?;
        }
        file.sync_data()?;
        hosts::replace(&self.folder, &self.record, &Record { v: VERSION, held, facts: facts.clone() })
    }

    fn finish(&mut self) -> io::Result<Landed> {
        let (file, facts) = self.begun()?;
        if file.metadata()?.len() != facts.size {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "the partial file is not whole"));
        }
        file.sync_all()?;
        // Windows renames no file that is open.
        #[cfg(not(unix))]
        drop(self.file.take());
        let target = self.take_a_name()?;
        self.file = None;
        self.sync_folder()?;
        let _ = self.remove_record();
        let name = target.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(Landed { name, place: target.to_string_lossy().into_owned() })
    }

    fn discard(&mut self) -> io::Result<()> {
        self.remove_record()?;
        // Windows removes no file that is open.
        #[cfg(not(unix))]
        drop(self.file.take());
        remove(&self.partial)?;
        self.file = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_a_store() {
        let folder = tempfile::tempdir().unwrap();
        // Made when it is missing.
        let shelf = Folder::new(folder.path().join("Coy"));
        mixdog_parcel::testing::store_kit(|offer| shelf.store(offer), |landed| fs::read(&landed.place));
        let left: Vec<_> = fs::read_dir(folder.path().join("Coy")).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert!(!left.iter().any(|name| name.to_string_lossy().starts_with(".coy-")), "{left:?}");
    }

    #[test]
    fn a_store_has_its_file_alone_and_does_not_follow_it_to_its_name() {
        let folder = tempfile::tempdir().unwrap();
        let facts = Facts { size: 3, stamp: Stamp::new("s").unwrap() };
        let offer = Offer {
            id: "00".repeat(16).parse().unwrap(),
            name: "a.txt".into(),
            size: 3,
            stamp: facts.stamp.clone(),
            from: mixdog_parcel::From::Person,
            note: None,
        };
        let mut first = FolderStore::open(folder.path(), &offer).unwrap();
        first.begin(&facts, 0).unwrap();
        assert_eq!(FolderStore::open(folder.path(), &offer).err().unwrap().kind(), io::ErrorKind::ResourceBusy);
        first.write(0, b"abc").unwrap();
        assert_eq!(first.finish().unwrap().name, "a.txt");
        let mut second = FolderStore::open(folder.path(), &offer).unwrap();
        assert_eq!(second.held().unwrap(), Held::default());
        second.begin(&facts, 0).unwrap();
        second.write(0, b"xyz").unwrap();
        assert_eq!(fs::read(folder.path().join("a.txt")).unwrap(), b"abc");
    }

    #[test]
    fn only_a_file_is_a_source_and_a_change_shows_in_its_stamp() {
        let folder = tempfile::tempdir().unwrap();
        assert!(FileSource::open(folder.path()).is_err() && FileSource::open("/dev/zero").is_err());
        let path = folder.path().join("a");
        fs::write(&path, "one").unwrap();
        let facts = || FileSource::open(&path).unwrap().facts().unwrap();
        let before = facts();
        assert_eq!((before.size, facts()), (3, before.clone()));
        fs::remove_file(&path).unwrap();
        fs::write(&path, "two").unwrap();
        assert_ne!(facts(), before);
        let mut into = [0; 8];
        assert_eq!(FileSource::open(&path).unwrap().read_at(1, &mut into).unwrap(), 2);
        assert_eq!(&into[..2], b"wo");
    }

    /// The app was ended while it wrote down how much counts.
    #[test]
    fn half_a_record_goes_with_the_partial_file() {
        let folder = tempfile::tempdir().unwrap();
        let facts = Facts { size: 3, stamp: Stamp::new("s").unwrap() };
        let offer = |byte: u8| Offer {
            id: mixdog_parcel::OfferId::from_bytes([byte; 16]),
            name: "a.txt".into(),
            size: 3,
            stamp: facts.stamp.clone(),
            from: mixdog_parcel::From::Person,
            note: None,
        };
        for byte in [1, 2] {
            fs::write(folder.path().join(format!(".coy-{}.json.x1y2z3", offer(byte).id)), "{").unwrap();
        }
        let mut store = FolderStore::open(folder.path(), &offer(1)).unwrap();
        store.begin(&facts, 0).unwrap();
        store.write(0, b"abc").unwrap();
        store.finish().unwrap();
        FolderStore::open(folder.path(), &offer(2)).unwrap().discard().unwrap();
        let left: Vec<_> = fs::read_dir(folder.path()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, ["a.txt"]);
    }
}
