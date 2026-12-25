//! Brings what a person has picked to the engine. The engine can read nothing of the person's (docs/adr/0029), and is told no path of theirs. So
//! each file is put into a folder that the engine may read, under its own name: as a clone where the file system can do that, which takes neither
//! time nor room, and else as a copy.
//!
//! ```text
//! <Coy's data>/engine/picked/<run of this program>/<pick>/<number>/<name>
//! ```
//!
//! That is the engine of this computer. The one of the web has its own `picked` (`Folders` in coy-page-link), and neither can read the other's.
//!
//! The folder of a pick goes with the page. That of a run is held by a lock beside it, which the system lets go when the program ends, however it
//! ends, so that the next one sees what nobody needs any more ([`sweep`]).
#![allow(clippy::disallowed_methods, reason = "all of it runs on a thread of its own")]

use std::ffi::OsStr;
use std::fs::{self, DirBuilder, DirEntry, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use tokio::sync::oneshot;

/// What stays free on the disk. Coy keeps its sessions there, and a person may pick a film without a thought of how large it is.
const FREE: u64 = 1 << 30;
/// How much is copied before it is asked again whether anybody still wants it.
#[cfg(not(windows))]
const PIECE: u64 = 64 << 20;

/// The files of one pick, where the engine can read them. They go when this is dropped.
#[derive(Debug)]
pub struct Brought {
    folder: PathBuf,
    /// In the order in which they were picked.
    pub paths: Vec<PathBuf>,
    /// The name of the first that could not be read. The others are there.
    pub unread: Option<String>,
}

impl Drop for Brought {
    fn drop(&mut self) {
        let folder = std::mem::take(&mut self.folder);
        // It may be many files, and this is dropped by the window. What a program that ends leaves of it, the next one finds.
        let _ = thread::Builder::new().name("picked-files".into()).spawn(move || fs::remove_dir_all(folder));
    }
}

#[derive(Debug)]
pub enum NotBrought {
    /// There would be too little room left on the disk.
    Full,
    /// Nobody waits for them any more.
    Left,
    Failed(io::Error),
}

impl From<io::Error> for NotBrought {
    fn from(error: io::Error) -> Self {
        if matches!(error.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) { Self::Full } else { Self::Failed(error) }
    }
}

/// The files on their way. Dropped, it stops them.
pub struct Bringing(Arc<AtomicBool>);

impl Drop for Bringing {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Begins to bring files and folders into the folder `picked`, on a thread of its own.
pub fn bring(picked: PathBuf, theirs: Vec<PathBuf>) -> io::Result<(Bringing, oneshot::Receiver<Result<Brought, NotBrought>>)> {
    let left = Arc::new(AtomicBool::new(false));
    let (tell, told) = oneshot::channel();
    let bringing = Bringing(left.clone());
    thread::Builder::new().name("picked-files".into()).spawn(move || {
        // When nobody hears it, what was brought goes with the message.
        let _ = tell.send(run_in(&picked).and_then(|run| bring_into(&run, &theirs, &left)));
    })?;
    Ok((bringing, told))
}

/// Deletes what programs before this one have left behind.
pub fn sweep(picked: PathBuf) {
    let _ = thread::Builder::new().name("picked-files".into()).spawn(move || {
        for lock in fs::read_dir(&picked).into_iter().flatten().flatten().map(|entry| entry.path()) {
            if lock.extension() != Some(OsStr::new(LOCK)) {
                continue;
            }
            // One that is held belongs to a program that runs.
            let Ok(file) = File::open(&lock) else { continue };
            if file.try_lock().is_ok() {
                let _ = fs::remove_dir_all(lock.with_extension(""));
                drop(file);
                let _ = fs::remove_file(lock);
            }
        }
    });
}

const LOCK: &str = "lock";

/// The folder of this run of the program in the `picked` of an engine, which is made when the first file is picked for a page of that.
fn run_in(picked: &Path) -> Result<PathBuf, NotBrought> {
    static RUNS: Mutex<Vec<(PathBuf, File)>> = Mutex::new(Vec::new());
    let mut runs = RUNS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((run, _)) = runs.iter().find(|(run, _)| run.parent() == Some(picked)) {
        return Ok(run.clone());
    }
    let (run, lock) = make_run(picked)?;
    runs.push((run.clone(), lock));
    Ok(run)
}

fn make_run(picked: &Path) -> io::Result<(PathBuf, File)> {
    private(picked)?;
    for n in 0..1000 {
        let run = picked.join(format!("{}-{n}", std::process::id()));
        let lock = run.with_extension(LOCK);
        // The lock is there before the folder, so no folder is ever without one.
        let file = match OpenOptions::new().write(true).create_new(true).open(&lock) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        match file.try_lock() {
            Ok(()) => {}
            // A sweep was quicker.
            Err(TryLockError::WouldBlock) => continue,
            Err(TryLockError::Error(error)) => return Err(error),
        }
        private(&run)?;
        return Ok((run, file));
    }
    Err(io::Error::other("there is no name left for a folder of picked files"))
}

fn private(folder: &Path) -> io::Result<()> {
    let builder = &mut DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(builder, 0o700);
    builder.create(folder)
}

fn bring_into(run: &Path, theirs: &[PathBuf], left: &AtomicBool) -> Result<Brought, NotBrought> {
    static PICKS: AtomicU32 = AtomicU32::new(0);
    let folder = run.join(PICKS.fetch_add(1, Ordering::Relaxed).to_string());
    private(&folder)?;
    let mut brought = Brought { folder: folder.clone(), paths: Vec::new(), unread: None };
    for (n, path) in theirs.iter().enumerate() {
        // Two may have one name, and a page is told the name that each has.
        let own = folder.join(n.to_string());
        private(&own)?;
        // The root of a disk has none.
        let name = path.file_name().unwrap_or(OsStr::new("files")).to_string_lossy().into_owned();
        let to = own.join(&name);
        // What was picked may be a link, and then it is where that leads that was meant.
        let there = match fs::metadata(path) {
            Ok(about) if about.is_dir() => bring_folder(path, &to, left, &mut brought.unread)?,
            Ok(about) if about.is_file() => bring_file(path, &to, left)?,
            _ => false,
        };
        if there {
            brought.paths.push(to);
        } else {
            brought.unread.get_or_insert(name);
        }
    }
    Ok(brought)
}

/// All that is in a folder, but no links: they may lead anywhere, and a page never got what is behind one.
fn bring_folder(from: &Path, to: &Path, left: &AtomicBool, unread: &mut Option<String>) -> Result<bool, NotBrought> {
    let mut within = vec![(from.to_owned(), to.to_owned())];
    let mut listed = false;
    while let Some((from, to)) = within.pop() {
        private(&to)?;
        let entries: io::Result<Vec<DirEntry>> = fs::read_dir(&from).and_then(Iterator::collect);
        let Ok(entries) = entries else {
            unread.get_or_insert_with(|| from.file_name().unwrap_or_default().to_string_lossy().into_owned());
            continue;
        };
        listed = true;
        for entry in entries {
            let (path, name) = (entry.path(), entry.file_name());
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => within.push((path, to.join(name))),
                Ok(kind) if kind.is_file() && !bring_file(&path, &to.join(&name), left)? => {
                    unread.get_or_insert_with(|| name.to_string_lossy().into_owned());
                }
                _ => {}
            }
        }
    }
    Ok(listed)
}

/// Answers whether the file could be read. That nothing can be written is an error, for then none of the others can be brought either.
fn bring_file(from: &Path, to: &Path, left: &AtomicBool) -> Result<bool, NotBrought> {
    wanted(left)?;
    let Ok(source) = File::open(from) else { return Ok(false) };
    let Ok(about) = source.metadata() else { return Ok(false) };
    copy(from, &source, to, about.len(), left)?;
    // A page is told when a file was changed last. Not every file system knows.
    if let (Ok(changed), Ok(copy)) = (about.modified(), OpenOptions::new().write(true).open(to)) {
        let _ = copy.set_modified(changed);
    }
    Ok(true)
}

fn wanted(left: &AtomicBool) -> Result<(), NotBrought> {
    if left.load(Ordering::Relaxed) { Err(NotBrought::Left) } else { Ok(()) }
}

/// Piece by piece, so that it can be stopped. The standard library asks the system to copy each, and Linux makes a clone of it where the file
/// system can.
#[cfg(not(windows))]
fn copy(_: &Path, source: &File, to: &Path, length: u64, left: &AtomicBool) -> Result<(), NotBrought> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let copy = options.open(to)?;
    let mut copied = 0;
    loop {
        has_room(to.parent().unwrap_or(to), length.saturating_sub(copied).min(PIECE))?;
        let piece = io::copy(&mut io::Read::take(source, PIECE), &mut &copy)?;
        copied += piece;
        if piece < PIECE {
            return Ok(());
        }
        wanted(left)?;
    }
}

/// In one go: the system's own call for it is the one that makes clones, where the file system can.
#[cfg(windows)]
fn copy(from: &Path, _: &File, to: &Path, length: u64, _: &AtomicBool) -> Result<(), NotBrought> {
    has_room(to.parent().unwrap_or(to), length)?;
    fs::copy(from, to)?;
    // It takes along that nobody may write to it, and then it could not be deleted.
    let mut rights = fs::metadata(to)?.permissions();
    if rights.readonly() {
        #[allow(clippy::permissions_set_readonly_false, reason = "on Windows this is a mark on the file, and not who may write to it")]
        rights.set_readonly(false);
        fs::set_permissions(to, rights)?;
    }
    Ok(())
}

fn has_room(folder: &Path, more: u64) -> Result<(), NotBrought> {
    // A system that does not say it says so when it is full.
    let free = free(folder).unwrap_or(u64::MAX);
    if free < FREE.saturating_add(more) { Err(NotBrought::Full) } else { Ok(()) }
}

/// What this person may still write where the folder is.
#[cfg(unix)]
fn free(folder: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
    // SAFETY: a structure of numbers, for which all zeroes are a value.
    let mut about: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: the path ends with a zero, and the structure is there for the length of the call.
    let known = unsafe { libc::statvfs(path.as_ptr(), &raw mut about) } == 0;
    #[allow(clippy::useless_conversion, clippy::unnecessary_cast, reason = "the numbers have another width on other systems")]
    known.then(|| (about.f_bavail as u64).saturating_mul(about.f_frsize as u64))
}

#[cfg(windows)]
fn free(folder: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: the path ends with a zero, the number is there for the length of the call, and the two that are not wanted may be none.
    let known = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &raw mut free, std::ptr::null_mut(), std::ptr::null_mut()) } != 0;
    known.then_some(free)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant, SystemTime};

    use super::*;

    fn wait_until(what: &str, is: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !is() {
            assert!(Instant::now() < deadline, "{what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn now(run: &Path, theirs: &[PathBuf]) -> Brought {
        bring_into(run, theirs, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn files_keep_their_names_and_times_and_go_with_the_page() {
        let folder = tempfile::tempdir().unwrap();
        let (run, theirs) = (folder.path().join("run"), folder.path().join("theirs"));
        let (one, other) = (theirs.join("a/사진 1.png"), theirs.join("b/사진 1.png"));
        for (path, text) in [(&one, "one"), (&other, "other")] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        File::options().write(true).open(&one).unwrap().set_modified(then).unwrap();
        let brought = now(&run, &[one.clone(), theirs.join("gone.txt"), other]);
        let read: Vec<_> = brought.paths.iter().map(|path| fs::read_to_string(path).unwrap()).collect();
        assert_eq!(read, ["one", "other"]);
        assert!(brought.paths.iter().all(|path| path.file_name() == one.file_name() && path.starts_with(&run)));
        assert_eq!(fs::metadata(&brought.paths[0]).unwrap().modified().unwrap(), then);
        assert_eq!(brought.unread.as_deref(), Some("gone.txt"));
        // What the person does with theirs is nothing to the page, and the other way round.
        fs::write(&one, "changed").unwrap();
        assert_eq!(fs::read_to_string(&brought.paths[0]).unwrap(), "one");
        let second = now(&run, &[one]);
        assert_ne!(second.folder, brought.folder);
        let gone = brought.folder.clone();
        drop(brought);
        wait_until("the files stay", || !gone.exists());
        assert!(second.paths[0].is_file());
    }

    #[test]
    fn a_folder_comes_with_its_files_and_without_its_links() {
        let folder = tempfile::tempdir().unwrap();
        let site = folder.path().join("site");
        fs::create_dir_all(site.join("css/empty")).unwrap();
        fs::write(site.join("index.html"), "<p>").unwrap();
        fs::write(site.join("css/a.css"), "").unwrap();
        fs::write(folder.path().join("secret"), "").unwrap();
        #[cfg(unix)]
        for (to, link) in [(folder.path().join("secret"), "link"), (site.clone(), "css/loop")] {
            std::os::unix::fs::symlink(to, site.join(link)).unwrap();
        }
        let brought = now(&folder.path().join("run"), std::slice::from_ref(&site));
        let there = &brought.paths[0];
        assert_eq!(there.file_name(), site.file_name());
        assert_eq!((there.join("index.html").is_file(), there.join("css/a.css").is_file(), there.join("css/empty").is_dir()), (true, true, true));
        assert!(!there.join("link").exists() && !there.join("css/loop").exists());
        assert_eq!(brought.unread, None);
    }

    #[test]
    fn what_nobody_waits_for_any_more_is_not_brought() {
        let folder = tempfile::tempdir().unwrap();
        let (run, file) = (folder.path().join("run"), folder.path().join("a"));
        fs::write(&file, "a").unwrap();
        assert!(matches!(bring_into(&run, &[file], &AtomicBool::new(true)), Err(NotBrought::Left)));
        wait_until("something stays", || fs::read_dir(&run).unwrap().count() == 0);
    }

    #[test]
    fn a_disk_keeps_some_room() {
        let folder = std::env::temp_dir();
        assert!(free(&folder).is_some_and(|free| free > 0));
        assert!(matches!(has_room(&folder, u64::MAX), Err(NotBrought::Full)));
    }

    #[test]
    fn each_engine_gets_files_in_a_folder_of_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let [here, web] = ["picked", "web/picked"].map(|picked| folder.path().join(picked));
        let run = run_in(&here).unwrap();
        assert!(run.starts_with(&here) && run_in(&web).unwrap().starts_with(&web));
        assert_eq!(run_in(&here).unwrap(), run, "one for all of this program's pages");
    }

    #[test]
    fn the_next_start_deletes_what_was_left_and_nothing_that_is_in_use() {
        let folder = tempfile::tempdir().unwrap();
        let picked = folder.path().join("picked");
        let (left, lock) = make_run(&picked).unwrap();
        fs::write(left.join("a"), "a").unwrap();
        // The program that had it has ended.
        drop(lock);
        let (used, _lock) = make_run(&picked).unwrap();
        assert_ne!(left, used);
        sweep(picked);
        wait_until("it stays", || !left.exists() && !left.with_extension(LOCK).exists());
        assert!(used.is_dir());
    }
}
