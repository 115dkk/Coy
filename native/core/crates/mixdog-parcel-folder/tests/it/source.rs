use std::io;
use std::time::Duration;
use std::time::SystemTime;

use mixdog_fsio::OpenOptions;
use mixdog_fsio::Unlaned;
use mixdog_parcel::Facts;
use mixdog_parcel::Source as _;
use mixdog_parcel_folder::FileSource;

use crate::support::folder;
use crate::support::noise;
use crate::support::write;

fn facts(path: &std::path::Path) -> Facts {
    FileSource::open(path).unwrap().facts().unwrap()
}

#[test]
fn a_file_reads_from_anywhere_to_its_end() {
    let folder = folder();
    let path = folder.path().join("a");
    let content = noise(1, 1000);
    write(&path, &content);
    let mut source = FileSource::open(&path).unwrap();
    assert_eq!(source.facts().unwrap().size, 1000);
    let mut into = [0; 300];
    for (at, read) in [(0, 300), (500, 300), (900, 100), (1000, 0), (5000, 0)] {
        assert_eq!(source.read_at(at, &mut into).unwrap(), read);
        assert!(into[..read] == content[at.min(1000) as usize..][..read]);
    }
}

/// Each thing that makes another version changes the facts, and nothing else does.
#[test]
fn the_stamp_tells_versions_apart() {
    let folder = folder();
    let path = folder.path().join("a");
    write(&path, b"one");
    let set_time = |time: SystemTime| OpenOptions::new().write(true).open(&Unlaned, &path).unwrap().set_modified(&Unlaned, time).unwrap();
    let time = SystemTime::UNIX_EPOCH + Duration::new(1_800_000_000, 123_456_700);
    set_time(time);
    let first = facts(&path);
    assert_eq!(facts(&path), first, "looking changes nothing");

    set_time(time + Duration::from_nanos(100));
    let later = facts(&path);
    assert!(later.size == first.size && later.stamp != first.stamp, "a tenth of a microsecond counts");

    write(&path, b"longer");
    set_time(time);
    assert_ne!(facts(&path).stamp, first.stamp, "the size alone counts");

    write(&path, b"one");
    set_time(time);
    assert_eq!(facts(&path), first);
    mixdog_fsio::rename(&Unlaned, &path, folder.path().join("b")).unwrap();
    assert_eq!(facts(&folder.path().join("b")), first, "a name is no version");
    write(&path, b"one");
    set_time(time);
    assert_ne!(facts(&path).stamp, first.stamp, "another file in the same place is another version");

    set_time(SystemTime::UNIX_EPOCH - Duration::from_secs(1));
    let before = facts(&path);
    set_time(SystemTime::UNIX_EPOCH + Duration::from_secs(1));
    assert_ne!(facts(&path), before);
}

/// An editor that saves by putting a new file in the place of the old one: the bytes stay those of one version.
#[test]
fn an_open_source_stays_the_file_it_was() {
    let folder = folder();
    let (path, new) = (folder.path().join("a"), folder.path().join("new"));
    write(&path, b"old");
    write(&new, b"new");
    let mut source = FileSource::open(&path).unwrap();
    let before = source.facts().unwrap();
    mixdog_fsio::rename(&Unlaned, &new, &path).unwrap();
    let mut read = [0; 3];
    source.read_at(0, &mut read).unwrap();
    assert_eq!((&read, source.facts().unwrap()), (b"old", before.clone()));
    assert_ne!(facts(&path), before);
}

#[test]
fn only_a_regular_file_is_a_source() {
    let folder = folder();
    assert_eq!(FileSource::open(folder.path().join("missing")).err().unwrap().kind(), io::ErrorKind::NotFound);
    assert!(FileSource::open(folder.path()).is_err());
    #[cfg(unix)]
    {
        assert_eq!(FileSource::open("/dev/zero").err().unwrap().kind(), io::ErrorKind::InvalidInput);
        // A person may name a file by a link to it.
        write(folder.path().join("a"), b"x");
        mixdog_fsio::symlink_file(&Unlaned, folder.path().join("a"), folder.path().join("link")).unwrap();
        assert_eq!(facts(&folder.path().join("link")), facts(&folder.path().join("a")));
    }
}
