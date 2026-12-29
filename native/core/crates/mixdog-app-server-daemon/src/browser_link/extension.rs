//! The browser remembers this folder, not the folder of a particular release.
use super::*;
use mixdog_fsio::{self as fs, WriteProof};
use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;

const MANIFEST: &str = "manifest.json";

pub(super) fn folder(lane: &impl WriteProof, program: &Path, data: &Path, browser: Browser, on: bool) -> io::Result<Option<String>> {
    let family = if browser == Browser::Firefox { "firefox" } else { "chrome" };
    let source = program.with_file_name("browser-extension").join(family);
    let target = data.join("extension").join(family);
    if !fs::is_file(lane, source.join(MANIFEST)) {
        return Ok(None);
    }
    if on {
        publish(lane, &source, &target)?;
    }
    Ok(fs::is_file(lane, target.join(MANIFEST)).then(|| target.to_string_lossy().into_owned()))
}

fn files(lane: &impl WriteProof, root: &Path, relative: &Path, paths: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(lane, root.join(relative))? {
        let entry = entry?;
        let kind = entry.file_type(lane)?;
        let child = relative.join(entry.file_name());
        if kind.is_dir() {
            files(lane, root, &child, paths)?;
        } else if kind.is_file() {
            paths.insert(child);
        } else {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(())
}

fn publish(lane: &impl WriteProof, source: &Path, target: &Path) -> io::Result<()> {
    let mut new = BTreeSet::new();
    let mut old = BTreeSet::new();
    files(lane, source, Path::new(""), &mut new)?;
    fs::create_dir_all(lane, target)?;
    files(lane, target, Path::new(""), &mut old)?;
    let mut changed = Vec::new();
    for path in &new {
        if !old.contains(path) || fs::read(lane, source.join(path))? != fs::read(lane, target.join(path))? {
            changed.push(path);
        }
    }
    if !changed.is_empty() {
        let stage = tempfile::tempdir_in(target.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        changed.sort_by_key(|path| path.as_path() == Path::new(MANIFEST));
        for path in &changed {
            let copy = stage.path().join(path);
            fs::create_dir_all(lane, copy.parent().expect("staged file"))?;
            fs::copy(lane, source.join(path), copy)?;
        }
        for path in changed {
            let dest = target.join(path);
            fs::create_dir_all(lane, dest.parent().expect("extension file"))?;
            mixdog_statefile::rename_with_retry(lane, &stage.path().join(path), &dest)?;
        }
    }
    for path in old.difference(&new) {
        fs::remove_file(lane, target.join(path))?;
    }
    Ok(())
}

#[test]
fn the_two_stores_share_one_copy_across_updates_but_an_unbundled_core_offers_none() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("coy");
    let data = dir.path().join("data");
    let lane = &fs::Unlaned;
    let src = dir.path().join("browser-extension/chrome");
    let copy = |b, on| folder(lane, &program, &data, b, on).unwrap();
    assert_eq!(copy(Browser::Chrome, true), None);
    fs::create_dir_all(lane, src.join("lib")).unwrap();
    fs::write(lane, src.join(MANIFEST), "1").unwrap();
    fs::write(lane, src.join("lib/a"), "a").unwrap();
    assert_eq!(copy(Browser::Chrome, false), None);
    let dest = PathBuf::from(copy(Browser::Edge, true).unwrap());
    fs::write(lane, src.join("lib/a"), "b").unwrap();
    assert_eq!(copy(Browser::Chrome, false), copy(Browser::Edge, false));
    assert_eq!(fs::read(lane, dest.join("lib/a")).unwrap(), b"a");
    copy(Browser::Chrome, true);
    assert_eq!(fs::read(lane, dest.join("lib/a")).unwrap(), b"b");
    fs::remove_file(lane, src.join("lib/a")).unwrap();
    fs::write(lane, src.join(MANIFEST), "2").unwrap();
    copy(Browser::Edge, true);
    assert_eq!(fs::read(lane, dest.join(MANIFEST)).unwrap(), b"2");
    assert!(!fs::is_file(lane, dest.join("lib/a")));
    assert_eq!(copy(Browser::Firefox, true), None);
}
