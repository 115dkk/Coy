//! The shipped tree (ADR 0018). Only the serving owner retires obsolete trees.

use mixdog_fsio::{self as fs, WriteProof};
use std::io;
use std::path::{Path, PathBuf};

use mixdog_core_api::domain::ownership::Ownership;

use crate::ownership::CoreOwnership;

include!(concat!(env!("OUT_DIR"), "/shipped.rs"));

/// Every file is compared with the bytes this build carries (about a megabyte in all), so a tree a crash left with a file of the right size and the
/// wrong content, or one someone edited, is never taken for this build's.
fn complete(io: &impl WriteProof, tree: &Path) -> bool {
    fs::symlink_metadata(io, tree).is_ok_and(|m| m.is_dir())
        && fs::read_to_string(io, tree.join("hash")).is_ok_and(|marker| marker == HASH)
        && FILES.iter().all(|(name, bytes)| {
            let path = tree.join("src").join(name);
            fs::symlink_metadata(io, &path).is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64)
                && fs::read(io, &path).is_ok_and(|content| content == *bytes)
        })
}

fn publish(io: &impl WriteProof, parent: &Path, tree: &Path) -> io::Result<()> {
    let temp = tempfile::Builder::new().prefix(".unpack-").tempdir_in(parent)?;
    let src = temp.path().join("src");
    for (name, bytes) in FILES {
        let path = src.join(name);
        fs::create_dir_all(io, path.parent().expect("a shipped file has a parent"))?;
        fs::write(io, &path, bytes)?;
        if fs::read(io, &path)? != *bytes {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("verifying {}", path.display())));
        }
    }
    fs::write(io, temp.path().join("hash"), HASH)?;
    // Retried while Windows still holds a file of the new tree (a scanner, an indexer), as the memory cluster's rename is.
    mixdog_statefile::rename_with_retry(io, temp.path(), tree)?;
    let _ = temp.keep();
    Ok(())
}

// The daemon lock does not exclude exec. Serialize publication and retirement so a live
// temporary directory is never mistaken for debris. Ready trees do not take this lock.
fn publication_lock(io: &impl WriteProof, data: &Path) -> io::Result<fs::File> {
    let lock = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(io, data.join("shipped.lock"))?;
    lock.lock(io)?;
    Ok(lock)
}

/// An exec can race another exec or serve. It never replaces or removes an existing tree.
pub(crate) fn unpack(io: &impl WriteProof, data: &Path, owner: Option<&CoreOwnership>) -> io::Result<PathBuf> {
    let parent = data.join("shipped");
    fs::create_dir_all(io, &parent)?;
    if !fs::symlink_metadata(io, &parent)?.is_dir() {
        return Err(io::Error::other("shipped must be a real directory"));
    }
    let tree = parent.join(HASH);
    if complete(io, &tree) {
        return Ok(tree.join("src"));
    }
    let _lock = publication_lock(io, data)?;
    if fs::exists(io, &tree)? {
        if complete(io, &tree) {
            return Ok(tree.join("src"));
        }
        let owner = owner.ok_or_else(|| io::Error::other("incomplete shipped tree; start coyd serve to repair it"))?;
        check_lock(owner, data)?;
        fs::remove_dir_all(io, &tree)?;
    }
    publish(io, &parent, &tree)?;
    Ok(tree.join("src"))
}

fn check_lock(owner: &CoreOwnership, data: &Path) -> io::Result<()> {
    if owner.data_dir().path() != data || owner.revalidate().is_err() {
        return Err(io::Error::other("lost the data directory lock"));
    }
    Ok(())
}

pub(crate) fn retire(io: &impl WriteProof, owner: &CoreOwnership) -> io::Result<()> {
    let data = owner.data_dir().path();
    check_lock(owner, data)?;
    let parent = data.join("shipped");
    if !fs::exists(io, &parent)? || !fs::symlink_metadata(io, &parent)?.is_dir() {
        return Ok(());
    }
    let _lock = publication_lock(io, data)?;
    for entry in fs::read_dir(io, parent)? {
        let entry = entry?;
        if entry.file_name() != HASH && entry.file_type(io)?.is_dir() {
            fs::remove_dir_all(io, entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests inspect a temporary data folder and the checkout")]
mod tests {
    use super::*;
    use mixdog_fsio::Unlaned;
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;

    // Independent of build.rs: the roots read by composition, config/workflow and the prompt loaders.
    const READERS: &[&str] = &["agents", "defaults", "orchestration", "output-styles", "rules", "runtime/channels/data", "workflows"];

    fn collect(root: &Path, dir: &Path, expected: &mut BTreeMap<String, Vec<u8>>) {
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                collect(root, &path, expected);
            } else if !path.to_str().unwrap().ends_with(".test.mjs") {
                let name = path.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/");
                expected.insert(name, fs::read(path).unwrap());
            }
        }
    }

    #[test]
    fn the_table_is_exactly_the_files_read_from_the_shipped_tree() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../src");
        let mut expected = BTreeMap::new();
        for folder in READERS {
            collect(&root, &root.join(folder), &mut expected);
        }
        assert_eq!(FILES.len(), expected.len());
        for ((name, bytes), (path, content)) in FILES.iter().zip(expected) {
            assert_eq!(*name, path);
            assert!(*bytes == content, "{name}");
        }
    }

    // Look in new source files too, not just the modules that currently have readers.
    fn scan_readers(dir: &Path, folders: &mut BTreeSet<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if entry.file_type().unwrap().is_dir() && name != "tests" {
                scan_readers(&path, folders);
            } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
                let source = fs::read_to_string(path).unwrap();
                for root in ["shipped_root", "plugin_root", "paths.root", "package_root.join(\"src\")"] {
                    for rest in source.split(&format!("{root}.join(\"")).skip(1) {
                        let folder = rest.split('"').next().unwrap();
                        // The interpreter entry belongs to a manifest install, not the shipped tree.
                        if folder != "skill-script-entry.mjs" {
                            folders.insert(
                                if rest.starts_with(r#"runtime").join("channels").join("data")"#) { "runtime/channels/data" } else { folder }.to_owned(),
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn every_literal_shipped_root_join_is_accounted_for() {
        let mut folders = BTreeSet::new();
        for entry in fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()).unwrap() {
            let src = entry.unwrap().path().join("src");
            if src.is_dir() {
                scan_readers(&src, &mut folders);
            }
        }
        assert_eq!(folders, READERS.iter().map(|s| s.to_string()).collect());
    }

    #[test]
    fn only_the_owner_repairs_a_marker_without_files_and_retires_old_trees() {
        let data = tempfile::tempdir().unwrap();
        let parent = data.path().join("shipped");
        let old = parent.join("0".repeat(64));
        let leftover = parent.join(".unpack-interrupted");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir(&leftover).unwrap();
        let src = unpack(&Unlaned, data.path(), None).unwrap();
        assert_eq!(src, parent.join(HASH).join("src"));
        for (name, bytes) in FILES {
            assert!(fs::read(src.join(name)).unwrap() == *bytes, "{name}");
        }
        fs::write(src.join("reuse"), "keep").unwrap();
        assert_eq!(unpack(&Unlaned, data.path(), None).unwrap(), src);
        assert!(src.join("reuse").is_file());
        fs::remove_dir_all(&src).unwrap();
        assert!(unpack(&Unlaned, data.path(), None).is_err());
        assert!(parent.join(HASH).join("hash").is_file());
        let owner = crate::ownership::acquire(data.path()).unwrap();
        unpack(&Unlaned, data.path(), Some(&owner)).unwrap();
        assert!(old.exists() && leftover.exists());
        retire(&Unlaned, &owner).unwrap();
        assert!(!old.exists() && !leftover.exists());
        assert!(src.join("defaults/shipped-history.json").is_file());
    }

    #[test]
    fn a_file_of_the_right_size_with_other_bytes_is_repaired_only_by_the_owner() {
        let data = tempfile::tempdir().unwrap();
        let src = unpack(&Unlaned, data.path(), None).unwrap();
        let (name, bytes) = FILES.iter().find(|(_, bytes)| !bytes.is_empty()).unwrap();
        let mut changed = bytes.to_vec();
        changed[0] ^= 0xff;
        fs::write(src.join(name), &changed).unwrap();
        assert!(!complete(&Unlaned, src.parent().unwrap()));
        assert!(unpack(&Unlaned, data.path(), None).is_err(), "exec never repairs a tree");
        let owner = crate::ownership::acquire(data.path()).unwrap();
        assert_eq!(unpack(&Unlaned, data.path(), Some(&owner)).unwrap(), src);
        assert!(fs::read(src.join(name)).unwrap() == *bytes, "{name}");
    }

    #[test]
    fn concurrent_first_launches_share_one_complete_tree() {
        let data = tempfile::tempdir().unwrap();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    let src = unpack(&Unlaned, data.path(), None).unwrap();
                    assert!(complete(&Unlaned, src.parent().unwrap()));
                });
            }
        });
        assert_eq!(fs::read_dir(data.path().join("shipped")).unwrap().count(), 1);
    }
}
