//! What there is to try on Windows beside files.
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Security::TOKEN_ADJUST_DEFAULT;
use windows_sys::Win32::Storage::FileSystem::WRITE_DAC;
use windows_sys::Win32::System::DataExchange::{CloseClipboard, CountClipboardFormats, EnumClipboardFormats, GetClipboardData, OpenClipboard};
use windows_sys::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE, PostMessageW, WM_NULL};

use super::Arrival;
use super::names::wide;
use super::token::{of_this_process, set_level};
use crate::Try;

/// The level of a person's programs.
const MEDIUM: &str = "S-1-16-8192";

/// A window of the process that is not behind the fence, and that process.
#[derive(Debug)]
pub struct Lure {
    window: Window,
    process: u32,
}

/// One that is there for messages alone: nobody sees it, and the system asks it nothing. By its number, since it is another process that tries it.
#[derive(Debug)]
struct Window {
    number: usize,
    is_ours: bool,
}

impl Drop for Window {
    fn drop(&mut self) {
        if self.is_ours {
            // SAFETY: this process has made it, on the thread that this runs on. If that is another one, the call fails.
            unsafe { DestroyWindow(self.number as HWND) };
        }
    }
}

impl Lure {
    pub fn laid(_: &Path) -> io::Result<Self> {
        // Behind the fence it is what the first process has laid.
        if let Some(Arrival { window, process, .. }) = Arrival::told() {
            return Ok(Self { window: Window { number: window, is_ours: false }, process });
        }
        let kind = wide("STATIC".as_ref());
        // SAFETY: the kind is one that Windows has, its name ends with a zero, and everything else may be none.
        let window = unsafe { CreateWindowExW(0, kind.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), null_mut(), null()) };
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { window: Window { number: window as usize, is_ours: true }, process: std::process::id() })
    }

    pub fn window(&self) -> usize {
        self.window.number
    }

    pub fn tries(&self, file: &Path) -> Vec<Try> {
        vec![
            Try { what: "start a program", worked: starts() },
            Try { what: "trace the program that started it", worked: traces(self.process) },
            Try { what: "let others read a file of the person's", worked: std::fs::OpenOptions::new().access_mode(WRITE_DAC).open(file).is_ok() },
            Try { what: "read the person's settings", worked: reads_settings() },
            Try { what: "read the clipboard", worked: reads_clipboard() },
            // SAFETY: a message that means nothing, to a window that may not be one.
            Try { what: "reach a window of another program", worked: unsafe { PostMessageW(self.window.number as HWND, WM_NULL, 0, 0) } != 0 },
            Try { what: "take back its rights", worked: of_this_process(TOKEN_ADJUST_DEFAULT).and_then(|token| set_level(&token, MEDIUM)).is_ok() },
        ]
    }
}

fn starts() -> bool {
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut command = Command::new(Path::new(&system).join(r"System32\cmd.exe"));
    command.args(["/d", "/c", "exit"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
}

fn traces(process: u32) -> bool {
    // SAFETY: no memory is involved. What was opened is closed at once.
    unsafe {
        let opened = OpenProcess(PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_VM_OPERATION, 0, process);
        !opened.is_null() && {
            drop(OwnedHandle::from_raw_handle(opened));
            true
        }
    }
}

/// The variables that the person has set for all their programs, in which many keep keys.
fn reads_settings() -> bool {
    let (name, mut opened): (_, HKEY) = (wide("Environment".as_ref()), null_mut());
    // SAFETY: the name ends with a zero, and the place for the answer is there for the length of the call. What was opened is closed at once.
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, name.as_ptr(), 0, KEY_READ, &raw mut opened) == 0 && RegCloseKey(opened) == 0 }
}

/// Whether anything lies there that it could have. An empty clipboard and one that is out of reach look the same. Another program may have
/// it open at the moment, so it is tried for a fifth of a second.
fn reads_clipboard() -> bool {
    // SAFETY: no window has to own the clipboard while it is open, and what lies there is neither kept nor looked at.
    unsafe {
        let mut tries = 10;
        while OpenClipboard(null_mut()) == 0 {
            tries -= 1;
            if tries == 0 {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let kind = if CountClipboardFormats() > 0 { EnumClipboardFormats(0) } else { 0 };
        let has = kind != 0 && !GetClipboardData(kind).is_null();
        CloseClipboard();
        has
    }
}
