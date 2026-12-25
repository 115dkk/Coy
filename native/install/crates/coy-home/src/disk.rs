//! Files that are there whole or not at all, and locks.
use crate::step;
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind, Write as _};
use std::path::Path;
use std::time::{Duration, Instant};

/// So long a virus scanner may have a file of a few hundred bytes. The person waits for it when Coy starts.
const A_MOMENT: Duration = Duration::from_secs(1);

/// Holds the file until it is dropped. The system lets go of it when the process ends, however that happens, so no lock is ever left over.
/// `WouldBlock` says that somebody else still had it after `wait`.
///
/// On Linux whoever can read a file can hold it, so nobody else can read one that is made here. Otherwise anybody could keep the administrator
/// of a shared home from changing it.
pub fn lock(path: &Path, wait: Duration) -> io::Result<File> {
    let until = Instant::now() + wait;
    let mut options = File::options();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(path)?;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::Error(error)) => return Err(error),
            Err(TryLockError::WouldBlock) if Instant::now() >= until => return Err(ErrorKind::WouldBlock.into()),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// Puts `bytes` in the place of what `path` holds. Whoever reads the file, and whoever comes after a crash, finds the old bytes or the new
/// ones. Two may not do this with one file at a time.
pub fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut beside = path.as_os_str().to_owned();
    beside.push(".new");
    let mut file = patiently(A_MOMENT, || File::create(&beside))?;
    file.write_all(&bytes[..bytes.len() / 2])?;
    step("half of the state is written");
    file.write_all(&bytes[bytes.len() / 2..])?;
    // Without this the name could be on the disk before what it names.
    file.sync_all()?;
    drop(file);
    step("the state lies beside the old one");
    rename(Path::new(&beside), path, Duration::from_secs(10))?;
    step("the state has its name");
    path.parent().map_or(Ok(()), sync_folder)
}

/// A new name for a file or a folder. Windows refuses that while a virus scanner or the search index reads what is in it, which they do with
/// everything that is new.
pub fn rename(from: &Path, to: &Path, wait: Duration) -> io::Result<()> {
    patiently(wait, || fs::rename(from, to))
}

/// All of a small file.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    patiently(A_MOMENT, || fs::read(path))
}

/// Tries again until `wait` is over what Windows refuses because somebody else has the file.
pub fn patiently<T>(wait: Duration, action: impl Fn() -> io::Result<T>) -> io::Result<T> {
    let until = Instant::now() + if cfg!(windows) { wait } else { Duration::ZERO };
    loop {
        match action() {
            Err(error) if error.kind() == ErrorKind::PermissionDenied && Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            // ERROR_SHARING_VIOLATION, for which there is no kind.
            Err(error) if cfg!(windows) && error.raw_os_error() == Some(32) && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(50));
            }
            done => return done,
        }
    }
}

/// The names in a folder are on the disk. Windows does that by itself, and opens no folder for it.
pub fn sync_folder(folder: &Path) -> io::Result<()> {
    if cfg!(unix) { File::open(folder)?.sync_all() } else { Ok(()) }
}
