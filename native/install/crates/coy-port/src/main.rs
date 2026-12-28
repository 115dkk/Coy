#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, test))]
mod protocol;
#[cfg(windows)]
mod windows;

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    windows::run();
    #[cfg(not(windows))]
    std::process::ExitCode::FAILURE
}
