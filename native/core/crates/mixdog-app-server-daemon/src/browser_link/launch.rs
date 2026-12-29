use super::*;
use std::io;

pub(super) trait Launch: Send + Sync {
    fn start(&self, program: &Path, argument: &str) -> io::Result<()>;
}

impl Launch for System {
    #[cfg(unix)]
    fn start(&self, program: &Path, argument: &str) -> io::Result<()> {
        let path = program.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        mixdog_spawn::detached::spawn_detached(path, &[argument.to_owned()]).map(|_| ())
    }

    #[cfg(windows)]
    fn start(&self, program: &Path, argument: &str) -> io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, CreateProcessW, PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWMINNOACTIVE;

        // Use the App Paths executable directly. Neither quoted word can contain a quote or escape its closing quote.
        let exe = program.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        if [exe, argument].iter().any(|word| word.contains(['"', '\0']) || word.ends_with('\\')) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let exe_name: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
        let mut line: Vec<u16> = format!("\"{exe}\" \"{argument}\"").encode_utf16().chain([0]).collect();
        let start =
            STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, dwFlags: STARTF_USESHOWWINDOW, wShowWindow: SW_SHOWMINNOACTIVE as u16, ..Default::default() };
        let mut child = PROCESS_INFORMATION::default();
        // Do not fall back to the core's job. It can kill the person's browser at shutdown.
        let flags = CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW;
        // SAFETY: the buffers are terminated and live through the call. No handles are inherited.
        if unsafe { CreateProcessW(exe_name.as_ptr(), line.as_mut_ptr(), null(), null(), 0, flags, null(), null(), &start, &mut child) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both handles were returned to us by CreateProcessW.
        unsafe {
            CloseHandle(child.hThread);
            CloseHandle(child.hProcess);
        }
        Ok(())
    }
}
