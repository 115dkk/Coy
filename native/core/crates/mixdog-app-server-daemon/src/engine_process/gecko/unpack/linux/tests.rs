use mixdog_testkit as files;
use std::os::unix::fs::MetadataExt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use tar::{Builder, Header};

use super::super::extract;
use super::*;

#[tokio::test]
async fn reads_the_checked_archive_to_the_xz_footer() {
    // A USTAR file, firefox/firefox, with the five bytes "gecko", compressed with xz -0. No encoder in the daemon.
    let mut bytes = STANDARD
        .decode(concat!(
            "/Td6WFoAAATm1rRGAgAhAQwAAACPmEGc4Cf/AGRdADMaSqrnr3bOnFWetx+j96ldqa6vditJ5Pt2NVlLkD1D29JcO1UevlBgWLh6nuwj3IUlEaEB",
            "I30sn7lqVipr9YRxTRvhxke+geOoXCIvwQF93CqdpzaDHJmmOcnsq7e+G4SKAAAA0MNbAkXOr2sAAYABgFAAAD5xYGGxxGf7AgAAAAAEWVo="
        ))
        .unwrap();
    let download = tempfile::tempdir().unwrap();
    let archive = download.path().join("engine.tar.xz");
    let lane = mixdog_rt::testing::tokens().maintenance_io;
    let stage = tempfile::tempdir().unwrap();
    files::write(&archive, &bytes);
    let folder = extract(&archive, stage.path(), lane).await.unwrap();
    assert_eq!(folder, stage.path().join("firefox"));
    assert_eq!(files::read(folder.join("firefox")), b"gecko");

    bytes.truncate(bytes.len() - 2);
    files::write(&archive, bytes);
    let other = tempfile::tempdir().unwrap();
    assert!(extract(&archive, other.path(), lane).await.is_err());
}

// Write the header fields directly so even names rejected by tar's builder reach our reader.
fn append(tar: &mut Builder<Vec<u8>>, kind: EntryType, name: &str, value: &str, mode: u32) {
    let mut header = Header::new_gnu();
    header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
    header.set_entry_type(kind);
    header.set_mode(mode);
    let data = if kind.is_file() {
        value.as_bytes()
    } else {
        header.set_link_name_literal(value.as_bytes()).unwrap();
        &[]
    };
    header.set_size(data.len() as u64);
    header.set_cksum();
    tar.append(&header, data).unwrap();
}

fn with_program() -> Builder<Vec<u8>> {
    let mut tar = Builder::new(Vec::new());
    append(&mut tar, EntryType::Regular, "firefox/firefox", "program", 0o6777);
    tar
}

#[test]
fn keeps_internal_links_and_modes_but_not_special_bits_or_write_for_others() {
    let mut tar = Builder::new(Vec::new());
    append(&mut tar, EntryType::Directory, "firefox/", "", 0o6777);
    append(&mut tar, EntryType::Symlink, "firefox/bin/link", "../firefox", 0);
    append(&mut tar, EntryType::Link, "firefox/firefox", "firefox/program", 0);
    append(&mut tar, EntryType::Regular, "firefox/program", "program", 0o6757);
    append(&mut tar, EntryType::Regular, "firefox/data", "data", 0o666);
    let stage = tempfile::tempdir().unwrap();
    let root = unpack_tar(&mixdog_fsio::Unlaned, tar.into_inner().unwrap().as_slice(), stage.path()).unwrap();
    let stat = |name: &str| fs::metadata(&fs::Unlaned, root.join(name)).unwrap();
    assert_eq!(stat("").mode() & 0o7777, 0o755);
    assert_eq!(stat("program").mode() & 0o7777, 0o755);
    assert_eq!(stat("data").mode() & 0o7777, 0o644);
    assert_eq!(stat("firefox").ino(), stat("program").ino());
    assert_eq!(fs::read_link(&fs::Unlaned, root.join("bin/link")).unwrap(), Path::new("../firefox"));
    assert_eq!(files::read(root.join("bin/link")), b"program");
}

#[test]
fn refuses_paths_and_links_outside_the_folder_special_files_and_overwrites() {
    use EntryType::*;
    for (kind, name, target) in [
        (Regular, "other/file", ""),
        (Regular, "firefox/../outside", ""),
        (Regular, "/firefox/absolute", ""),
        (Regular, "firefox/firefox", "replacement"),
        (Symlink, "firefox/link", "../outside"),
        (Symlink, "firefox/dir/link", "../../outside"),
        (Symlink, "firefox/link", "/outside"),
        (Symlink, "firefox/link", "dir/../outside"),
        (Link, "firefox/link", "firefox/../outside"),
        (Link, "firefox/link", "outside"),
        (Fifo, "firefox/pipe", ""),
        (Char, "firefox/device", ""),
    ] {
        let mut tar = with_program();
        append(&mut tar, kind, name, target, 0o644);
        let stage = tempfile::tempdir().unwrap();
        files::write(stage.path().join("outside"), "unchanged");
        assert!(unpack_tar(&mixdog_fsio::Unlaned, tar.into_inner().unwrap().as_slice(), stage.path()).is_err(), "{kind:?} {name} {target}");
        assert_eq!(files::read(stage.path().join("outside")), b"unchanged");
    }
}

#[test]
fn no_entry_can_write_through_a_link() {
    let mut tar = with_program();
    append(&mut tar, EntryType::Directory, "firefox/dest", "", 0o755);
    append(&mut tar, EntryType::Symlink, "firefox/alias", "dest", 0);
    append(&mut tar, EntryType::Regular, "firefox/alias/file", "data", 0o644);
    let stage = tempfile::tempdir().unwrap();
    assert!(unpack_tar(&mixdog_fsio::Unlaned, tar.into_inner().unwrap().as_slice(), stage.path()).is_err());
    assert!(!files::exists(stage.path().join("firefox/dest/file")));
}

#[test]
fn refuses_oversized_files_and_too_many_entries() {
    let mut tar = with_program();
    let mut header = Header::new_gnu();
    header.set_path("firefox/large").unwrap();
    header.set_size(MAX_BYTES + 1);
    header.set_mode(0o644);
    header.set_cksum();
    tar.append(&header, io::empty()).unwrap();
    let stage = tempfile::tempdir().unwrap();
    assert!(unpack_tar(&mixdog_fsio::Unlaned, tar.into_inner().unwrap().as_slice(), stage.path()).is_err());
    assert!(!files::exists(stage.path().join("firefox/large")));

    let mut tar = with_program();
    for _ in 0..MAX_ENTRIES {
        append(&mut tar, EntryType::Directory, "firefox/dir", "", 0o755);
    }
    let stage = tempfile::tempdir().unwrap();
    assert!(unpack_tar(&mixdog_fsio::Unlaned, tar.into_inner().unwrap().as_slice(), stage.path()).is_err());
}
