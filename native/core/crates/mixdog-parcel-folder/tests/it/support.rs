//! What the tests share: folders, offers, and bytes that repeat with their seed.

use std::path::Path;
use std::path::PathBuf;

use mixdog_fsio::Unlaned;
use mixdog_parcel::Offer;
use mixdog_parcel::OfferId;
use mixdog_parcel::Source as _;
use mixdog_parcel_folder::FileSource;
use tempfile::TempDir;

/// A folder of its own. What the tests see does not depend on a flush, so none is waited for.
pub fn folder() -> TempDir {
    mixdog_fsio::elide::elide_syncs();
    tempfile::tempdir().expect("a folder")
}

pub fn noise(seed: u8, length: usize) -> Vec<u8> {
    let mut state = u64::from(seed) << 32 | 0x9E37_79B9;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 24) as u8
    };
    (0..length).map(|_| next()).collect()
}

pub fn write(path: impl AsRef<Path>, bytes: &[u8]) {
    mixdog_fsio::write(&Unlaned, path, bytes).expect("write");
}

pub fn read(path: impl AsRef<Path>) -> Vec<u8> {
    mixdog_fsio::read(&Unlaned, path).expect("read")
}

/// The names in a folder, in order.
pub fn names(folder: &Path) -> Vec<String> {
    let entries = mixdog_fsio::read_dir(&Unlaned, folder).expect("a folder");
    let mut names: Vec<_> = entries.map(|entry| entry.expect("an entry").file_name().into_string().expect("a name")).collect();
    names.sort();
    names
}

/// The offer of the file at `path` as it is now.
pub fn offer(byte: u8, path: &Path, name: &str) -> Offer {
    let facts = FileSource::open(path).expect("a source").facts().expect("its facts");
    Offer { id: OfferId::from_bytes([byte; 16]), name: name.to_owned(), size: facts.size, stamp: facts.stamp, from: mixdog_parcel::From::Person, note: None }
}

/// Where the partial file and the record of [`offer`]`(byte, ..)` stand.
pub fn partial_and_record(folder: &Path, byte: u8) -> (PathBuf, PathBuf) {
    let id = format!("{byte:02x}").repeat(16);
    (folder.join(format!(".coy-{id}.part")), folder.join(format!(".coy-{id}.json")))
}
