//! The mark of the web. Windows asks before it opens a file that bears it, and Office opens one without its macros.

use std::io;
use std::path::Path;
use std::path::PathBuf;

use mixdog_fsio::Unlaned;

/// Zone 3 is the internet: whoever sent the file, nobody at this computer has looked into it.
const ZONE: &str = "[ZoneTransfer]\r\nZoneId=3\r\n";

/// Marks `file` as one that came from elsewhere. Only Windows looks for that. A volume without streams takes no mark.
pub(crate) fn from_elsewhere(file: &Path) -> io::Result<()> {
    if cfg!(windows) { write(file) } else { Ok(()) }
}

fn write(file: &Path) -> io::Result<()> {
    mixdog_fsio::write(&Unlaned, stream_of(file), ZONE)
}

/// The mark is a stream of the file, so it goes with the file to any other name.
fn stream_of(file: &Path) -> PathBuf {
    let mut stream = file.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    stream.into()
}

#[cfg(test)]
mod tests {
    use mixdog_parcel::Offer;
    use mixdog_parcel::Stamp;
    use mixdog_parcel::Store as _;

    use super::*;
    use crate::FolderStore;

    fn store(folder: &Path, mark: fn(&Path) -> io::Result<()>) -> FolderStore {
        let stamp = Stamp::new("s").unwrap();
        let from = mixdog_parcel::From::Person;
        let offer = Offer { id: "0a".repeat(16).parse().unwrap(), name: "a.exe".into(), size: 3, stamp, from, note: None };
        let mut store = FolderStore::open(folder, &offer).unwrap();
        store.mark = mark;
        store.begin(&offer.facts(), 0).unwrap();
        store.write(0, b"abc").unwrap();
        store
    }

    /// Elsewhere a stream reads as a file of its own, with a colon in its name, which is as good to see what is written.
    #[test]
    fn a_file_is_marked_while_it_is_still_a_partial_one() {
        let folder = tempfile::tempdir().unwrap();
        store(folder.path(), write).finish().unwrap();
        let name = if cfg!(windows) { "a.exe".to_owned() } else { format!(".coy-{}.part", "0a".repeat(16)) };
        let marked = mixdog_fsio::read_to_string(&Unlaned, stream_of(&folder.path().join(name))).unwrap();
        assert_eq!(marked, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }

    #[test]
    fn a_file_that_takes_no_mark_lands_all_the_same() {
        let folder = tempfile::tempdir().unwrap();
        let landed = store(folder.path(), |_| Err(io::ErrorKind::InvalidFilename.into())).finish().unwrap();
        assert_eq!((landed.name.as_str(), mixdog_fsio::read(&Unlaned, &landed.place).unwrap()), ("a.exe", b"abc".to_vec()));
    }
}
