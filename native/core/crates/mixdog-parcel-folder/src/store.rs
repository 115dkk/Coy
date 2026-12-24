//! A folder that files are received into.
//!
//! Until the file is whole, two files stand in the folder under names that hold the offer's id: `.coy-<id>.part` with the bytes,
//! and `.coy-<id>.json`, the record, which says how many of them count and which source they are of. They are beside the target
//! because only there the last step is a mere change of name.

use std::fs::TryLockError;
use std::io;
use std::io::Read as _;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use mixdog_fsio::File;
use mixdog_fsio::OpenOptions;
use mixdog_fsio::Unlaned;
use mixdog_parcel::Facts;
use mixdog_parcel::Held;
use mixdog_parcel::Landed;
use mixdog_parcel::Offer;
use mixdog_parcel::Store;
use mixdog_parcel::Volume;
use mixdog_parcel::clean_file_name;
use mixdog_parcel::other_name;
use mixdog_statefile::Opts;
use serde::Deserialize;
use serde::Serialize;

use crate::mark;

/// The version of the record.
const VERSION: u32 = 1;

/// The longest record, and all that is read of one.
const MAX_RECORD_BYTES: u64 = 4096;

/// How many names are tried before a folder counts as one in which none is free.
const MAX_NAMES: u32 = 10_000;

/// How long a rename waits for a program that looks into the new file just now, as virus scanners on Windows do.
const RENAME_PATIENCE: [Duration; 6] = [
    Duration::from_millis(10),
    Duration::from_millis(50),
    Duration::from_millis(200),
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
];

#[derive(Serialize, Deserialize)]
struct Record {
    v: u32,
    held: u64,
    facts: Facts,
}

/// The place of one offer in a folder.
///
/// It holds the partial file locked, so there is one store of an offer at a time: a transfer that was let go may still be in a
/// call when the next one begins, and must not write into its file.
pub struct FolderStore {
    folder: PathBuf,
    name: String,
    partial: PathBuf,
    record: PathBuf,
    /// The partial file. `None` while there is none.
    file: Option<File>,
    /// The source whose bytes are written, once they are.
    facts: Option<Facts>,
    /// Says of the whole file that it came from elsewhere. A test has another one.
    pub(crate) mark: fn(&Path) -> io::Result<()>,
}

impl FolderStore {
    /// The place of `offer` in `folder`, which has to exist. [`io::ErrorKind::ResourceBusy`] when another store has it: the
    /// caller may try again later.
    pub fn open(folder: impl AsRef<Path>, offer: &Offer) -> io::Result<Self> {
        let folder = folder.as_ref().to_path_buf();
        if !mixdog_fsio::metadata(&Unlaned, &folder)?.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        let place = |ending: &str| folder.join(format!(".coy-{}.{ending}", offer.id));
        let (partial, record) = (place("part"), place("json"));
        let mut store = Self { folder, name: clean_file_name(&offer.name), partial, record, file: None, facts: None, mark: mark::from_elsewhere };
        store.file = match store.claim(OpenOptions::new().read(true).write(true)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            claimed => Some(claimed?),
        };
        Ok(store)
    }

    /// Opens the partial file and locks it.
    fn claim(&self, options: &OpenOptions) -> io::Result<File> {
        loop {
            let file = options.open_regular(&Unlaned, &self.partial)?;
            match file.try_lock(&Unlaned) {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Err(io::Error::new(io::ErrorKind::ResourceBusy, "another transfer of this offer has not ended")),
                // Some network drives have no locks. There the offer's id has to do.
                Err(TryLockError::Error(error)) if is_not_supported(&error) => {}
                Err(TryLockError::Error(error)) => return Err(error),
            }
            // Between the open and the lock the store before may have given the file its name. This handle would then write into a
            // file that has landed.
            let now = match OpenOptions::new().read(true).open_regular(&Unlaned, &self.partial) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                now => now?,
            };
            if now.identity(&Unlaned)? == file.identity(&Unlaned)? {
                return Ok(file);
            }
        }
    }

    /// The file and its source, once bytes may be written.
    fn begun(&self) -> io::Result<(&File, &Facts)> {
        self.file.as_ref().zip(self.facts.as_ref()).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the transfer has not begun"))
    }

    /// `None` for a record that is missing, is a link, or does not read.
    fn read_record(&self) -> io::Result<Option<Record>> {
        let file = match OpenOptions::new().read(true).open_regular(&Unlaned, &self.record) {
            Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::InvalidInput) => return Ok(None),
            file => file?,
        };
        let mut text = Vec::new();
        file.take(MAX_RECORD_BYTES).read_to_end(&mut text)?;
        Ok(serde_json::from_slice(&text).ok().filter(|record: &Record| record.v == VERSION))
    }

    /// Whole or not at all, and on the disk when it returns. A link in its place is replaced, not followed.
    fn write_record(&self, held: u64, facts: &Facts) -> io::Result<()> {
        let text = serde_json::to_vec(&Record { v: VERSION, held, facts: facts.clone() })?;
        let opts = Opts { fsync_dir: true, ..Opts::default() };
        mixdog_statefile::write_file(&Unlaned, &self.record, &text, &opts).map(drop).map_err(|error| match error {
            mixdog_statefile::StateError::Io(error) => error,
            other => io::Error::other(other.to_string()),
        })
    }

    /// Removes the record. What a crash may have left of one that was being written goes too, as far as the folder lets itself be
    /// read: it says nothing to anybody and is only untidy.
    fn remove_record(&self) -> io::Result<()> {
        remove(&self.record)?;
        let record = self.record.file_name().unwrap_or_default().as_encoded_bytes();
        for entry in mixdog_fsio::read_dir(&Unlaned, &self.folder).into_iter().flatten().flatten() {
            if entry.file_name().as_encoded_bytes().starts_with(record) {
                let _ = remove(&entry.path());
            }
        }
        Ok(())
    }

    /// Gives the partial file the first name that is free.
    fn take_a_name(&self) -> io::Result<String> {
        let mut patience = RENAME_PATIENCE.iter();
        let mut nth = 1;
        while nth <= MAX_NAMES {
            let name = other_name(&self.name, nth);
            match mixdog_fsio::rename_new(&Unlaned, &self.partial, self.folder.join(&name)) {
                Ok(()) => return Ok(name),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => nth += 1,
                Err(error) => match patience.next() {
                    Some(wait) if is_in_use(&error) => mixdog_fsio::sleep(&Unlaned, *wait),
                    _ => return Err(error),
                },
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "no name is free"))
    }
}

/// A missing file is as good as removed.
fn remove(path: &Path) -> io::Result<()> {
    match mixdog_fsio::remove_file(&Unlaned, path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn is_not_supported(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput)
}

/// Whether another program has the file open in a way that keeps it from being renamed. Only Windows has that.
fn is_in_use(error: &io::Error) -> bool {
    // ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

/// Network drives and some of the cloud refuse to flush, a folder more often than a file. Nothing more can be done for the bytes
/// there, and `mixdog-statefile` sees it the same way.
fn flushed(result: io::Result<()>) -> io::Result<()> {
    result.or_else(|error| if is_not_supported(&error) || error.kind() == io::ErrorKind::PermissionDenied { Ok(()) } else { Err(error) })
}

impl Store for FolderStore {
    fn held(&mut self) -> io::Result<Held> {
        let Some(file) = &self.file else { return Ok(Held::default()) };
        let Some(record) = self.read_record()? else { return Ok(Held::default()) };
        // Somebody cut the file, or a disk lost its end.
        if file.metadata(&Unlaned)?.len() < record.held {
            return Ok(Held::default());
        }
        Ok(Held { bytes: record.held, facts: Some(record.facts) })
    }

    fn tail(&mut self, held: u64, length: usize) -> io::Result<Vec<u8>> {
        let file = self.file.as_ref().ok_or(io::ErrorKind::NotFound)?;
        let start = held.checked_sub(length as u64).ok_or(io::ErrorKind::InvalidInput)?;
        let mut bytes = vec![0; length];
        let mut read = 0;
        while read < length {
            match file.read_at(&Unlaned, start + read as u64, &mut bytes[read..]) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(more) => read += more,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(bytes)
    }

    fn volume(&mut self) -> io::Result<Option<Volume>> {
        // A drive that does not say how much room it has may have enough.
        let Some(volume) = mixdog_fsio::volume(&Unlaned, &self.folder).ok().filter(|volume| volume.size > 0) else { return Ok(None) };
        // The bytes behind the ones that are held go away when the transfer begins, and only then.
        let goes = match &self.file {
            Some(file) if self.facts.is_none() => file.metadata(&Unlaned)?.len().saturating_sub(self.held()?.bytes),
            _ => 0,
        };
        Ok(Some(Volume { number: volume.number, free: volume.free.saturating_add(goes), size: volume.size }))
    }

    fn begin(&mut self, facts: &Facts, from: u64) -> io::Result<()> {
        let file = match self.file.take() {
            Some(file) => file,
            None => self.claim(OpenOptions::new().read(true).write(true).create(true))?,
        };
        if file.metadata(&Unlaned)?.len() < from {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the partial file is shorter than that"));
        }
        // The number goes first, and for good: a crash after the cut would leave it over whatever comes to stand there. Taking the
        // record away needs no room, which a disk that was full may not have. When a transfer goes on, its number is right.
        if from == 0 {
            self.remove_record()?;
            flushed(mixdog_statefile::sync_dir(&Unlaned, &self.folder))?;
        }
        file.set_len(&Unlaned, from)?;
        (self.file, self.facts) = (Some(file), Some(facts.clone()));
        Ok(())
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.begun()?.0.write_all_at(&Unlaned, at, bytes)
    }

    fn checkpoint(&mut self, held: u64) -> io::Result<()> {
        let (file, facts) = self.begun()?;
        // What a write left that failed half-way. On a full disk the record needs the room.
        if file.metadata(&Unlaned)?.len() > held {
            file.set_len(&Unlaned, held)?;
        }
        flushed(file.sync_data(&Unlaned))?;
        self.write_record(held, facts)
    }

    fn finish(&mut self) -> io::Result<Landed> {
        let (file, facts) = self.begun()?;
        if file.metadata(&Unlaned)?.len() != facts.size {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "the partial file is not whole"));
        }
        flushed(file.sync_all(&Unlaned))?;
        // Before it has a name by which anybody could open it. Not every volume can hold it, and the file is worth more than its mark.
        let _ = (self.mark)(&self.partial);
        // The lock goes after the rename, so that no other store takes the file for a partial one.
        let name = self.take_a_name()?;
        self.file = None;
        flushed(mixdog_statefile::sync_dir(&Unlaned, &self.folder))?;
        // The file is there. A record that stays is found to have no bytes, and is no reason to say that it is not.
        let _ = self.remove_record();
        Ok(Landed { place: self.folder.join(&name).to_string_lossy().into_owned(), name })
    }

    fn discard(&mut self) -> io::Result<()> {
        // The number first, as in `begin`. The lock goes last.
        self.remove_record()?;
        remove(&self.partial)?;
        self.file = None;
        Ok(())
    }
}
