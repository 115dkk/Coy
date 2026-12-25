//! Programs: this one becomes another or ends at once, and one that does not answer is ended.
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use coy_home::{Home, STARTER};

/// What starts Coy: the starter, or where that is missing the version itself.
pub fn programs(home: &Home) -> Vec<PathBuf> {
    let current = home.state().ok().and_then(|state| state.current()).map(|current| home.program(&current));
    [home.root().join(STARTER)].into_iter().chain(current).filter(|program| program.is_file()).collect()
}

/// This process goes on as `program`, so that whoever started it finds it under the same number. Every file and every lock of it is let go.
#[cfg(unix)]
pub fn become_program(program: &Path, given: &[OsString]) -> io::Error {
    use std::os::unix::process::CommandExt as _;
    Command::new(program).args(given).exec()
}

#[cfg(windows)]
pub fn become_program(program: &Path, given: &[OsString]) -> io::Error {
    match Command::new(program).args(given).spawn() {
        Ok(child) => {
            // The person has started this one, so it may come to the front, and hands that on.
            to_the_front(child.id());
            std::process::exit(0)
        }
        Err(error) => error,
    }
}

/// Without anything that is usually done at the end: the thread that would do it may be the one that hangs.
pub(crate) fn end_at_once(code: i32) -> ! {
    #[cfg(unix)]
    // SAFETY: the call takes a number, and nothing comes after it.
    unsafe {
        libc::_exit(code)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        // SAFETY: the handle is the process's own, which needs no closing.
        unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
        std::process::abort()
    }
}

/// Lets another process come to the front in place of this one, which the person has started. Linux has the token for that ([`crate::Given`]).
#[cfg(windows)]
pub(crate) fn to_the_front(process: u32) {
    // SAFETY: the call takes a number.
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(process) };
}

#[cfg(unix)]
pub(crate) fn to_the_front(_: u32) {}

/// Ends another process without asking it. The caller knows that `process` still is the one that is meant.
#[cfg(unix)]
pub(crate) fn end_other(process: u32) -> io::Result<()> {
    let process = libc::pid_t::try_from(process).ok().filter(|process| *process > 0).ok_or(io::ErrorKind::InvalidInput)?;
    // SAFETY: the call takes two numbers, and the first names one process and no group.
    if unsafe { libc::kill(process, libc::SIGKILL) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(windows)]
pub(crate) fn end_other(process: u32) -> io::Result<()> {
    use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    // SAFETY: the call takes no pointer.
    let process = unsafe { OpenProcess(PROCESS_TERMINATE, 0, process) };
    if process.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle was just opened, and nobody else closes it.
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    // SAFETY: the handle is open.
    if unsafe { TerminateProcess(process.as_raw_handle(), 1) } != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn coy_is_started_by_the_starter_or_without_it_by_its_version() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::at(folder.path());
        let next = coy_home::version("0.1.0-pre.24").unwrap();
        assert!(programs(&home).is_empty());
        std::fs::create_dir_all(home.version(&next)).unwrap();
        std::fs::write(home.program(&next), b"").unwrap();
        let mut held = home.hold(Duration::from_secs(2)).unwrap();
        held.state.switch_to(&next, None);
        held.keep().unwrap();
        drop(held);
        assert_eq!(programs(&home), [home.program(&next)]);
        std::fs::write(home.root().join(STARTER), b"").unwrap();
        assert_eq!(programs(&home), [home.root().join(STARTER), home.program(&next)]);
    }
}
