//! The data folder is live. Set each folder's inheritable label before looking for its existing children.

use std::io;
use std::path::Path;

use mixdog_fsio::{self as fs, WriteProof};

pub(super) const COMPLETE: &str = ".private-label-v1";

/// The caller has checked the marker's parents and set the root label. An empty file created last is the whole record.
pub(super) fn once(lane: &impl WriteProof, marker: &Path, walk: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    match fs::symlink_metadata(lane, marker) {
        Ok(info) if info.is_file() && info.len() == 0 => return Ok(()),
        Ok(_) => return Err(io::Error::other("invalid data protection marker")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    walk()?;
    fs::File::create_new(lane, marker)?;
    Ok(())
}

/// A link returns None. Hold the checked directory while visiting its children, without recursing on the thread stack.
pub(super) fn children<H>(lane: &impl WriteProof, data: &Path, mut label: impl FnMut(&Path, bool) -> io::Result<Option<H>>) -> io::Result<()> {
    let mut stack = vec![(None, fs::read_dir(lane, data)?)];
    while let Some((_, entries)) = stack.last_mut() {
        let Some(entry) = entries.next() else {
            stack.pop();
            continue;
        };
        let Some(entry) = present(entry)? else { continue };
        if stack.len() == 1 && entry.file_name().eq_ignore_ascii_case("engine") {
            continue;
        }
        let path = entry.path();
        let Some(kind) = present(entry.file_type(lane))? else { continue };
        let folder = kind.is_dir();
        let Some(Some(held)) = present(label(&path, folder))? else { continue };
        if folder && let Some(entries) = present(fs::read_dir(lane, &path))? {
            stack.push((Some(held), entries));
        }
    }
    Ok(())
}

fn present<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        other => other.map(Some),
    }
}

#[cfg(test)]
mod tests {
    use mixdog_fsio::Unlaned;
    use mixdog_testkit as files;

    use super::*;

    #[test]
    fn only_a_finished_walk_counts_and_a_folder_is_labelled_before_it_is_listed() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path();
        let marker = data.join("engine/gecko-program").join(COMPLETE);
        files::create_dir_all(marker.parent().unwrap());
        files::create_dir_all(data.join("engine/profile"));
        files::create_dir(data.join("private"));
        files::write(data.join("gone"), "old");
        let run = |fail| {
            let mut saw_new = false;
            once(&Unlaned, &marker, || {
                children(&Unlaned, data, |path, folder| {
                    assert!(!path.starts_with(data.join("engine")));
                    if folder {
                        if fail {
                            return Err(io::Error::other("busy"));
                        }
                        files::write(path.join("new"), "new");
                    } else if path == data.join("gone") {
                        return Err(io::ErrorKind::NotFound.into());
                    } else {
                        saw_new = path == data.join("private/new");
                    }
                    Ok(Some(()))
                })?;
                assert!(saw_new);
                Ok(())
            })
        };
        assert!(run(true).is_err());
        assert!(!files::exists(&marker));
        run(false).unwrap();
        once(&Unlaned, &marker, || panic!("already done")).unwrap();
        files::remove_file(&marker);
        assert!(run(true).is_err());
    }
}
