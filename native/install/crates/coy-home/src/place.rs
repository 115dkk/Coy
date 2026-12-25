//! Where Windows has the programs of all accounts.
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt as _;
use std::path::PathBuf;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

/// `C:\Program Files`, or where that is on this computer.
pub fn program_files() -> Option<PathBuf> {
    let mut path = std::ptr::null_mut();
    // SAFETY: the id is a constant, no token means the person who asks, and `path` has room for the answer.
    let found = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT as u32, std::ptr::null_mut(), &mut path) };
    let folder = (found >= 0).then(|| {
        // SAFETY: where Windows has found the folder, the text is there and ends with a zero.
        let text = unsafe { std::slice::from_raw_parts(path, (0..).take_while(|&at| *path.add(at) != 0).count()) };
        PathBuf::from(OsString::from_wide(text))
    });
    // SAFETY: the text was made for this call and is copied by now. Windows takes a null pointer, too.
    unsafe { CoTaskMemFree(path.cast()) };
    folder.filter(|folder| folder.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests run on computers where the variable is right.
    #[test]
    fn windows_says_where_the_programs_are() {
        assert_eq!(program_files(), std::env::var_os("ProgramFiles").map(PathBuf::from));
    }
}
