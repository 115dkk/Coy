//! What the starter says when it can start nothing: in a dialog on Windows, where nobody sees its standard error, and there elsewhere. Korean
//! for a person whose system speaks Korean, and English for everybody else.
use coy_home::Version;
use std::io;
use std::path::Path;

const PAGE: &str = "https://github.com/115dkk/Coy/releases";

/// No version is there, or none that is whole.
pub fn nothing_to_start(root: Option<&Path>) {
    let root = root.map(|root| root.display().to_string()).unwrap_or_default();
    show(&if korean() {
        format!("시작할 수 있는 Coy가 없습니다.\n{root}\n\n{PAGE} 에서 Coy를 받아 다시 설치하세요. 대화와 설정은 그대로 남아 있습니다.")
    } else {
        format!("There is no Coy here that could be started.\n{root}\n\nGet Coy from {PAGE} and install it again. Your conversations and settings are kept.")
    });
}

/// A version is there, and the system does not start it. `error` is in the system's language already.
pub fn not_started(version: &Version, error: &io::Error) {
    show(&if korean() {
        format!("Coy {version}을(를) 시작하지 못했습니다.\n{error}\n\n다시 시도하세요. 계속 시작되지 않으면 {PAGE} 에서 Coy를 받아 다시 설치하세요.")
    } else {
        format!("Coy {version} could not be started.\n{error}\n\nTry again. If it stays that way, get Coy from {PAGE} and install it again.")
    });
}

#[cfg(windows)]
fn show(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW};
    // A test on a runner reads it there, and nobody would press the button.
    if std::env::var_os("COY_START_SAYS_IT_ON_STDERR").is_some() {
        eprintln!("{text}");
        return;
    }
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<_>>();
    let (text, title) = (wide(text), wide("Coy"));
    // SAFETY: both strings end with a zero and live until the dialog is closed. It belongs to no window.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND) };
}

#[cfg(not(windows))]
fn show(text: &str) {
    eprintln!("{text}");
}

#[cfg(windows)]
fn korean() -> bool {
    /// `LANG_KOREAN`, in the ten lowest bits of a language's number.
    const KOREAN: u16 = 0x12;
    // SAFETY: the call takes nothing.
    unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() & 0x3ff == KOREAN }
}

/// The first of these that is set decides, as for every program on such a system.
#[cfg(not(windows))]
fn korean() -> bool {
    let set = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(set).is_some_and(|language| language.starts_with("ko"))
}
