//! Room on the disk. Coy never fills it up: a computer whose disk is full loses other work than Coy's.
use crate::Error;
use crate::error::writing;
use std::io;
use std::path::Path;

/// So much stays free, whatever is downloaded or unpacked.
pub const KEPT_FREE: u64 = 1 << 30;

/// How much has to stay free, and how that is found out. A program has one way; a test can say what is free.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub kept: u64,
    /// Others write to the disk as well, so it is looked at again after so many bytes.
    pub every: u64,
    pub free: fn(&Path) -> io::Result<u64>,
}

impl Default for Room {
    fn default() -> Self {
        Self { kept: KEPT_FREE, every: 64 << 20, free }
    }
}

impl Room {
    /// Whether it is still there when `new` bytes follow on `done` and `left` are to come after that. Mostly it does not look.
    pub fn is_still_there(self, folder: &Path, done: u64, new: u64, left: u64) -> Result<(), Error> {
        if done / self.every == (done + new) / self.every { Ok(()) } else { self.is_there(folder, new + left) }
    }

    /// Whether `bytes` more can be written to `folder`.
    pub fn is_there(self, folder: &Path, bytes: u64) -> Result<(), Error> {
        let free = (self.free)(folder).map_err(writing(folder))?;
        match bytes.saturating_add(self.kept).checked_sub(free) {
            None | Some(0) => Ok(()),
            Some(missing) => {
                log::warn!("{} has {free} bytes free, and {bytes} are to be written", folder.display());
                Err(Error::NoRoom { folder: folder.to_owned(), missing })
            }
        }
    }
}

/// What this person can still write there, which is less than what is free when the system gives each a share.
#[cfg(unix)]
fn free(folder: &Path) -> io::Result<u64> {
    use std::os::unix::ffi::OsStrExt as _;
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes())?;
    let mut said = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: the path ends with a zero, and there is room for the answer.
    if unsafe { libc::statvfs(path.as_ptr(), said.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call has succeeded, so it is filled in. It was all zeros before, which is a value of this type too.
    let said = unsafe { said.assume_init() };
    #[allow(clippy::unnecessary_cast, reason = "these are 32 bits wide on some systems")]
    Ok((said.f_bavail as u64).saturating_mul(said.f_frsize as u64))
}

#[cfg(windows)]
fn free(folder: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt as _;
    // With a backslash at its end, which a folder on another computer has to have.
    let path: Vec<u16> = folder.join("").as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: the path ends with a zero, `free` has room for the answer, and the other two answers are not wanted.
    let done = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(path.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    if done == 0 { Err(io::Error::last_os_error()) } else { Ok(free) }
}
