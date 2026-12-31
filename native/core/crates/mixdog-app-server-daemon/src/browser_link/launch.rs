use super::*;
use std::io;

pub(super) trait Launch: Send + Sync {
    /// Without an argument the browser comes up as when the person starts it.
    fn start(&self, program: &Path, argument: Option<&str>) -> io::Result<()>;
    fn runs(&self, program: &Path) -> bool;
}

/// Whether this process is the person's Firefox. What stands on the PATH of a Linux is a script or a link, and the program has another folder.
#[allow(clippy::disallowed_methods, reason = "the process scan runs on the maintenance I/O lane")]
fn is_browser(image: &Path, program: &Path, ours: &Path) -> bool {
    if cfg!(windows) {
        return image.to_string_lossy().eq_ignore_ascii_case(&program.to_string_lossy());
    }
    let Some(name) = image.file_name().and_then(|name| name.to_str()) else { return false };
    #[cfg(target_os = "linux")]
    let name = name.strip_suffix(" (deleted)").unwrap_or(name);
    if !matches!(name, "firefox" | "firefox-bin" | "firefox-esr") || image.starts_with(ours) {
        return false;
    }
    // Coy's own Gecko has the same name. Its folder can still be resolved after an update.
    let ours = ours.canonicalize().unwrap_or_else(|_| ours.to_owned());
    let image = image.with_file_name(name);
    let real = image.canonicalize().or_else(|_| image.parent().unwrap_or(&image).canonicalize());
    !image.starts_with(&ours) && !real.is_ok_and(|path| path.starts_with(ours))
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

#[cfg(target_os = "linux")]
#[test]
fn firefox_still_runs_after_its_file_was_replaced() {
    assert!(is_browser(Path::new("/usr/lib/firefox-bin (deleted)"), Path::new("/usr/bin/firefox"), Path::new("/data/coy")));
}

#[cfg(target_os = "linux")]
#[test]
#[allow(clippy::disallowed_methods, reason = "the test sets up a link in its own temporary folder")]
fn a_link_to_coys_data_does_not_make_gecko_the_persons_firefox() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("real");
    std::fs::create_dir(&data).unwrap();
    let link = dir.path().join("data");
    std::os::unix::fs::symlink(&data, &link).unwrap();
    let program = Path::new("/usr/bin/firefox");
    std::fs::write(data.join("firefox"), "").unwrap();
    assert!(!is_browser(&data.join("firefox"), program, &link));
    assert!(!is_browser(&data.join("firefox (deleted)"), program, &link));
    assert!(!is_browser(&link.join("firefox"), program, &data));
}
