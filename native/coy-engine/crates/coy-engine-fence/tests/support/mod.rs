//! A person for a test, and what the program says when it is run by them.
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]
#![allow(dead_code, reason = "each test program uses some of it")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::Value;

/// A person's folder with the engine's in it, for one test.
pub struct Place(pub PathBuf);

impl Place {
    pub fn new() -> Self {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let name = format!("coy-fence-test-{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
        let place = Self(std::env::temp_dir().join(name));
        fs::create_dir_all(place.own()).unwrap();
        place
    }

    pub fn own(&self) -> PathBuf {
        self.0.join("data")
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn example(name: &str) -> PathBuf {
    let name = format!("examples/{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe().unwrap().ancestors().map(|folder| folder.join(&name)).find(|path| path.is_file()).expect("cargo test builds the examples")
}

pub fn run(program: &Path, place: &Place, without: bool, prepare: impl FnOnce(&mut Command)) -> Value {
    let mut command = Command::new(program);
    command.args(without.then_some("--without")).arg(place.own()).arg("localhost").stdin(Stdio::null());
    // The person's folder is the test's own: nothing is written into the real one, and nobody's variables name another.
    command.env("HOME", &place.0).env("USERPROFILE", &place.0).env_remove("XDG_DATA_HOME").env_remove("XDG_CONFIG_HOME");
    prepare(&mut command);
    // Without a fence the example tries to trace this process. Only one tracer at a time can succeed.
    #[cfg(target_os = "linux")]
    static TRACER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[cfg(target_os = "linux")]
    let _tracer = without.then(|| TRACER.lock().unwrap());
    let output = command.output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    serde_json::from_str(&said).unwrap_or_else(|_| panic!("{}: {said}{errors}", output.status))
}

pub fn said(without: bool) -> Value {
    run(&example("fenced"), &Place::new(), without, |_| {})
}

pub fn holds(within: &Value) {
    assert!(within["fence"].is_string(), "{within}");
    let holes: Vec<_> = within["tries"].as_object().unwrap().iter().filter(|(_, worked)| **worked != false).collect();
    assert!(holes.is_empty(), "behind the fence it can still do this: {holes:?} {within}");
}

#[cfg(windows)]
#[allow(unused_imports, reason = "as above")]
pub use of_windows::{close_to_others, end_of, fill_the_clipboard, in_a_job};

#[cfg(windows)]
mod of_windows {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use std::process::Command;
    use std::ptr::{null, null_mut};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE};

    /// Puts a word where the program will look for one.
    ///
    /// It needs a window of its own: without one, `EmptyClipboard` leaves the clipboard to nobody, and then `SetClipboardData` may fail,
    /// as its documentation says. Other programs open the clipboard as well, so it is tried for some seconds.
    pub fn fill_the_clipboard() {
        const CF_UNICODETEXT: u32 = 13;
        let word: Vec<u16> = "secret\0".encode_utf16().collect();
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: the memory is as long as the word, and belongs to the clipboard once it has taken it. The class is the system's, its name
        // ends with a zero, and the window is this thread's and goes before the function ends.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(word.as_slice()));
            let place = GlobalLock(memory).cast::<u16>();
            place.copy_from_nonoverlapping(word.as_ptr(), word.len());
            GlobalUnlock(memory);
            let window = CreateWindowExW(0, class.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), null_mut(), null());
            assert!(!window.is_null(), "{}", std::io::Error::last_os_error());
            let until = Instant::now() + Duration::from_secs(10);
            loop {
                let opened = OpenClipboard(window) != 0;
                let filled = opened && EmptyClipboard() != 0 && !SetClipboardData(CF_UNICODETEXT, memory).is_null();
                let error = std::io::Error::last_os_error();
                if opened {
                    CloseClipboard();
                }
                if filled {
                    break;
                }
                assert!(Instant::now() < until, "{error}");
                std::thread::sleep(Duration::from_millis(50));
            }
            DestroyWindow(window);
        }
    }

    /// Leaves nobody but the person, the system and the administrators in a folder and in what is put there from now on.
    pub fn close_to_others(folder: &Path) {
        let user = format!("{}:(OI)(CI)F", std::env::var("USERNAME").unwrap());
        let mut icacls = Command::new("icacls");
        icacls.arg(folder).args(["/inheritance:r", "/grant:r", &user, "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F", "/Q"]);
        assert!(icacls.status().unwrap().success());
    }

    pub struct End(OwnedHandle);

    pub fn end_of(process: u32) -> End {
        // SAFETY: no memory is involved, and what was opened is nobody else's.
        unsafe {
            let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, process);
            assert!(!handle.is_null(), "{}", std::io::Error::last_os_error());
            End(OwnedHandle::from_raw_handle(handle))
        }
    }

    impl End {
        pub fn within(&self, time: Duration) -> bool {
            // SAFETY: the process is open.
            unsafe { WaitForSingleObject(self.0.as_raw_handle(), time.as_millis() as u32) == WAIT_OBJECT_0 }
        }
    }

    /// Puts this program and all that it starts from now on into a job, as the core does with an engine.
    pub fn in_a_job() {
        // SAFETY: a job without a name, which stays for as long as this program does.
        unsafe {
            let job = CreateJobObjectW(null(), null());
            assert!(!job.is_null() && AssignProcessToJobObject(job, GetCurrentProcess()) != 0, "{}", std::io::Error::last_os_error());
        }
    }
}
