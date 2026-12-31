use super::*;
use std::io;

pub(super) trait Launch: Send + Sync {
    /// Without an argument the browser comes up as when the person starts it.
    fn start(&self, program: &Path, argument: Option<&str>) -> io::Result<()>;
    fn runs(&self, program: &Path) -> bool;
}

/// Whether this process is the person's Firefox. What stands on the PATH of a Linux is a script or a link, and the program has another folder.
fn is_browser(image: &Path, program: &Path, ours: &Path) -> bool {
    if cfg!(windows) {
        return image.to_string_lossy().eq_ignore_ascii_case(&program.to_string_lossy());
    }
    // Coy's own Gecko is a Firefox by name.
    !image.starts_with(ours) && matches!(image.file_name().and_then(|name| name.to_str()), Some("firefox" | "firefox-bin" | "firefox-esr"))
}

impl Launch for System {
    fn runs(&self, program: &Path) -> bool {
        let data = self.data();
        mixdog_daemon_lifecycle::server_ensure::process_images().is_some_and(|all| all.iter().any(|process| is_browser(&process.image, program, data)))
    }

    #[cfg(unix)]
    fn start(&self, program: &Path, argument: Option<&str>) -> io::Result<()> {
        let path = program.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        mixdog_spawn::detached::spawn_detached(path, &argument.map(str::to_owned).into_iter().collect::<Vec<_>>()).map(|_| ())
    }

    #[cfg(windows)]
    fn start(&self, program: &Path, argument: Option<&str>) -> io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use std::ptr::null;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, CreateProcessW, PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWMINNOACTIVE;

        // Use the App Paths executable directly. No quoted word can contain a quote or escape its closing quote.
        let exe = program.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        let words: Vec<&str> = std::iter::once(exe).chain(argument).collect();
        if words.iter().any(|word| word.contains(['"', '\0']) || word.ends_with('\\')) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let exe_name: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
        let line = words.iter().map(|word| format!("\"{word}\"")).collect::<Vec<_>>().join(" ");
        let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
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
