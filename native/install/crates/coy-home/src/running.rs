//! Whether a process that was written down still runs. Its number alone does not say so, because the system gives numbers again.
use std::path::Path;

/// Whether the process `id` runs a program from `folder`, which can also be the program itself.
pub fn runs_in(id: u32, folder: &Path) -> bool {
    // Both paths in the same form: without links, and on Windows with the long names.
    let Ok(folder) = folder.canonicalize() else { return false };
    id != 0 && program(id).is_some_and(|program| program.starts_with(folder))
}

/// The program that the process `id` runs, without links in its path. `None` if there is no such process, or nobody may know.
#[cfg(target_os = "linux")]
pub fn program(id: u32) -> Option<std::path::PathBuf> {
    std::fs::read_link(format!("/proc/{id}/exe")).ok()
}

#[cfg(windows)]
pub fn program(id: u32) -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;
    use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
    use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
    };
    // SAFETY: the call takes no pointer.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, id) };
    if process.is_null() {
        return None;
    }
    // SAFETY: the handle was just opened, and nobody else closes it.
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    // A process that has ended is still there for as long as somebody holds it.
    // SAFETY: the handle is open.
    if unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } != WAIT_TIMEOUT {
        return None;
    }
    let mut path = vec![0_u16; 32 * 1024];
    let mut length = path.len() as u32;
    // SAFETY: the handle is open, and `length` is how many units `path` has room for.
    if unsafe { QueryFullProcessImageNameW(process.as_raw_handle(), PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut length) } == 0 {
        return None;
    }
    path.truncate(length as usize);
    Path::new(&std::ffi::OsString::from_wide(&path)).canonicalize().ok()
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn program(_: u32) -> Option<std::path::PathBuf> {
    None
}
