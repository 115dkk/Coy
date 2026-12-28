//! The setup writes the listener only in a shared home. In either kind it takes it away.
use coy_home::{Home, PORT, Version, patiently, rename};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::time::Duration;

const SCANNED: Duration = Duration::from_secs(10);

fn old(name: &OsStr) -> bool {
    name.to_str().and_then(|name| name.strip_prefix("coy-port.exe.old")).is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
}

pub(super) fn ours(name: &OsStr) -> bool {
    name == PORT || name == "coy-port.exe.new" || old(name)
}

pub(super) fn is_file(entry: &fs::DirEntry) -> bool {
    ours(&entry.file_name()) && entry.file_type().is_ok_and(|kind| kind.is_file())
}

pub(super) fn install(home: &Home, version: &Version) -> io::Result<()> {
    let source = home.version(version).join("core").join(PORT);
    let bytes = match patiently(SCANNED, || fs::read(&source)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        result => result?,
    };
    let _held = home.hold(SCANNED)?;
    let path = home.root().join(PORT);
    let same = patiently(SCANNED, || fs::read(&path)).is_ok_and(|current| current == bytes);
    if !same {
        let new = crate::install::beside(&path);
        if new.try_exists()? {
            patiently(SCANNED, || fs::remove_file(&new))?;
        }
        let mut file = fs::File::create_new(&new)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        let present = path.try_exists()?;
        let mut aside = path.with_extension("exe.old");
        if present {
            if !path.is_file() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut n = 0;
            while aside.try_exists()? {
                n += 1;
                aside = path.with_extension(format!("exe.old{n}"));
            }
            rename(&path, &aside, SCANNED)?;
        }
        if let Err(error) = rename(&new, &path, SCANNED) {
            if present {
                rename(&aside, &path, SCANNED)?;
            }
            return Err(error);
        }
    }
    for entry in fs::read_dir(home.root()).into_iter().flatten().flatten() {
        if old(&entry.file_name()) {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

pub(super) fn remove(home: &Path, wait: Duration) -> io::Result<()> {
    for entry in fs::read_dir(home)? {
        let entry = entry?;
        if is_file(&entry) {
            match patiently(wait, || fs::remove_file(entry.path())) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => (),
            }
        }
    }
    Ok(())
}
