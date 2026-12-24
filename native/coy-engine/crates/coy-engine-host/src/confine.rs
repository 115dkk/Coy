//! The engine's own folders, and the fence that it goes behind before it shows a page (docs/adr/0029).
use std::fs::{self, DirBuilder};
use std::io;
use std::path::Path;

use coy_engine_fence::{Fenced, Grounds, enter};
use coy_page_link::Folders;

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
/// An engine without a fence goes on, since it shows pages of this computer only. Whoever lets it show others has to look at `fence` first.
pub fn confine(profile: &Path) -> io::Result<Confined> {
    let folders = Folders::beside(profile).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "it is no folder of an engine"))?;
    // Beside cookies. Fontconfig and Mesa put into the first what they work out once. In the caches of the person's lies what other programs
    // run, so an engine may not write there.
    let (cache, temp) = (profile.join("own-cache"), profile.join("own-temp"));
    let (frames, picked) = (folders.frames(), folders.picked());
    for folder in [profile, &cache, &temp, &frames, &picked] {
        make_private(folder)?;
    }
    // One engine at a time has them, so what is there was left by one that was killed: a hundred megabytes for each page that it showed.
    empty(&frames);
    empty(&temp);
    let grounds = Grounds { read: vec![picked], write: vec![profile.into()], share: vec![frames] };
    let fence = enter(&grounds).map_err(|error| error.to_string()).and_then(|fenced| holds(&fenced));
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

/// A fence with a hole is none.
fn holds(fence: &Fenced) -> Result<String, String> {
    let holes: Vec<_> = fence.proven().into_iter().filter(|attempt| attempt.worked).map(|attempt| attempt.what).collect();
    if holes.is_empty() { Ok(fence.to_string()) } else { Err(format!("{fence} are there, and it can still {}", holes.join(", "))) }
}

/// Makes a folder that other users of the computer cannot read.
fn make_private(folder: &Path) -> io::Result<()> {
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
