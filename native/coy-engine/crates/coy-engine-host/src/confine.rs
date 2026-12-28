//! The engine's own folders, and the fence that it goes behind before it shows a page (docs/adr/0029).
use std::fs::{self, DirBuilder};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use coy_engine_fence::{Fenced, Grounds, Kind, enter_after};
use coy_page_link::{Folders, Shows};

/// What became of it.
pub struct Confined {
    /// Where the frames of its pages go.
    pub folders: Folders,
    /// What the fence is made of, or why there is none, in words for a log.
    pub fence: Result<String, String>,
}

/// Makes the folders of an engine and goes behind the fence with them. It is the first thing that the program does: it must have one thread and
/// have opened nothing.
///
/// An engine that shows pages of this computer goes on without a fence. Whoever lets it show others has to look at `fence` first, as [`crate::serve`]
/// does. `shows` says which of the two it is: behind its fence it cannot reach the folders of the other.
///
/// `read` is what the program has read from its standard input, and all that it gets there. On Windows this process starts another one that reads it
/// again, and comes back from here only if that did not work ([`enter_after`]).
pub fn confine(profile: &Path, shows: Shows, read: &[u8]) -> io::Result<Confined> {
    let folders = prepare(profile)?;
    let (cache, temp) = (profile.join("own-cache"), profile.join("own-temp"));
    let (frames, picked) = (folders.frames(), folders.picked());
    let kind = if shows == Shows::Web { Kind::Web } else { Kind::Here };
    // An agent profile is a sibling of web. Run the same check against this computer's folders.
    let other = folders.of_the_other(shows).or_else(|| {
        let parent = profile.parent()?;
        if shows != Shows::Web || !parent.ends_with("agent") {
            return None;
        }
        Folders::beside(&parent.parent()?.join("profile"))
    });
    let others = other.map_or_else(Vec::new, |other| vec![other.profile(), other.frames(), other.picked()]);
    let grounds = Grounds { kind, read: vec![picked], write: vec![profile.into()], share: vec![frames.clone()], others };
    #[cfg(target_os = "linux")]
    let fonts = coy_engine_fence::fonts::write(&cache, kind);
    let fence = enter_after(&grounds, read).map_err(|error| error.to_string()).and_then(|fenced| holds(&fenced));
    // Leave the original FONTCONFIG_FILE in place until the fence has opened it for reading.
    #[cfg(target_os = "linux")]
    match fonts {
        // SAFETY: confine runs first, on the program's only thread, even on a kernel without Landlock.
        Ok(file) => unsafe { std::env::set_var("FONTCONFIG_FILE", file) },
        Err(error) => eprintln!("WARN Servo is starting without its own fontconfig file: {error}"),
    }
    // One engine at a time has them, so what is there was left by one that was killed: a hundred megabytes for each page that it showed. It may have
    // been in the hands of a page, so this is done with no more rights than that one had.
    empty(&frames);
    empty(&temp);
    if fence.is_ok() {
        // SAFETY: on Linux the fence is there only for a process with one thread, and on Windows any thread may do this.
        unsafe {
            std::env::set_var("XDG_CACHE_HOME", &cache);
            std::env::remove_var("MESA_SHADER_CACHE_DIR");
            for name in ["TMPDIR", "TEMP", "TMP"] {
                std::env::set_var(name, &temp);
            }
        }
    }
    Ok(Confined { folders, fence })
}

fn prepare(profile: &Path) -> io::Result<Folders> {
    let folders = Folders::beside(profile).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "it is no folder of an engine"))?;
    for folder in [profile, &profile.join("own-cache"), &profile.join("own-temp"), &folders.frames(), &folders.picked()] {
        make_private(folder)?;
    }
    Ok(folders)
}

/// For an engine that shows pages only in a child process. Its own frame channels stay outside the child's fence.
/// Keep the file until the child and its pages have gone. A previous owner may still be closing after losing the core.
pub fn for_child(profile: &Path) -> io::Result<(Folders, fs::File)> {
    let parent = profile.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(parent)?;
    let lock = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(parent.join("gecko.lock"))?;
    let until = Instant::now() + Duration::from_secs(6);
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::Error(error)) => return Err(error),
            Err(fs::TryLockError::WouldBlock) if Instant::now() >= until => {
                return Err(io::Error::new(io::ErrorKind::WouldBlock, "another engine still has the profile"));
            }
            Err(fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let folders = prepare(profile)?;
    empty(&folders.frames());
    Ok((folders, lock))
}

/// A fence with a hole is none.
fn holds(fence: &Fenced) -> Result<String, String> {
    let holes: Vec<_> = fence.proven().into_iter().filter(|attempt| attempt.worked).map(|attempt| attempt.what).collect();
    if holes.is_empty() { Ok(fence.to_string()) } else { Err(format!("{fence} are there, and it can still {}", holes.join(", "))) }
}

/// Makes a folder that other users of the computer cannot read. An engine that was in the hands of a page may have made its own into a way to
/// another folder, on Windows. That is taken away, and the other folder stays as it is.
fn make_private(folder: &Path) -> io::Result<()> {
    if fs::symlink_metadata(folder).is_ok_and(|about| about.is_symlink()) {
        // Windows has a link to a folder for a folder, and Linux for a file.
        fs::remove_dir(folder).or_else(|_| fs::remove_file(folder))?;
    }
    let builder = &mut DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(builder, 0o700);
    builder.create(folder)
}

fn empty(folder: &Path) {
    for left in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = left.path();
        // On Windows a desktop may still have one, which goes when it lets go.
        let _ = if left.file_type().is_ok_and(|kind| kind.is_dir()) { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_second_child_cannot_clear_the_first_ones_frames() {
        let place = std::env::temp_dir().join(format!("coy-engine-held-{}", std::process::id()));
        let profile = Folders::of(&place, Shows::Web).profile();
        let (folders, lock) = for_child(&profile).unwrap();
        let frame = folders.frames().join("open");
        fs::write(&frame, "picture").unwrap();
        assert!(matches!(for_child(&profile), Err(error) if error.kind() == io::ErrorKind::WouldBlock));
        assert!(frame.is_file());
        drop(lock);
        drop(for_child(&profile).unwrap());
        assert!(!frame.exists());
        fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_folder_that_leads_elsewhere_is_made_anew() {
        let place = std::env::temp_dir().join(format!("coy-engine-confine-{}", std::process::id()));
        let (theirs, own) = (place.join("theirs"), place.join("own"));
        make_private(&theirs).unwrap();
        fs::write(theirs.join("letter"), "").unwrap();
        std::os::unix::fs::symlink(&theirs, &own).unwrap();
        make_private(&own).unwrap();
        empty(&own);
        assert!(own.symlink_metadata().unwrap().is_dir() && theirs.join("letter").exists());
        fs::remove_dir_all(place).unwrap();
    }
}
