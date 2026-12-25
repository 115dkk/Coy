//! The one program of an installed Coy that a shortcut names, called `Coy` where it lies. It starts the version that `state.json` names, with
//! the arguments that it was given itself, and is gone. An update changes `state.json` and not this program, so it stays for years beside
//! versions that are newer than it: it does as little as it can, and `coy-home` says what.
//!
//! In a home that all accounts share it is the same program. How this person's starts went is in their own part of it then (`coy-home`).
//!
//! It checks no proof. What lies in `versions` was checked before it got there, and whoever can write there can replace this program too.
// Started from Explorer it opens no console window.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod say;

use coy_home::{FELL_BACK, Home, State, Version};
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Duration;

/// Somebody else has the state for a few milliseconds at most. Whatever holds it longer is no reason for Coy not to start.
const PATIENCE: Duration = Duration::from_secs(2);

fn main() -> ExitCode {
    let Some(home) = std::env::current_exe().ok().and_then(|starter| starter.parent().map(Home::at)) else {
        say::nothing_to_start(None);
        return ExitCode::FAILURE;
    };
    let given = std::env::args_os().skip(1).collect();
    match start(&home, given) {
        Ok(()) => ExitCode::SUCCESS,
        Err(None) => {
            say::nothing_to_start(Some(home.root()));
            ExitCode::FAILURE
        }
        Err(Some((version, error))) => {
            say::not_started(&version, &error);
            ExitCode::FAILURE
        }
    }
}

/// Starts the version that is to be started, or else the one before it. The error is what the system said about the last one, or that there
/// was none.
fn start(home: &Home, given: Vec<OsString>) -> Result<(), Option<(Version, io::Error)>> {
    // This is no home. Somebody may have copied the starter to the desktop, and finds no file of its there.
    if !home.versions().is_dir() {
        return Err(None);
    }
    // Nothing can be written down on a disk that is full or in a folder that belongs to somebody else. Coy starts all the same.
    let mut held = home.hold(PATIENCE).ok();
    let mut read = if held.is_some() { State::default() } else { home.state().unwrap_or_default() };
    let state = held.as_mut().map_or(&mut read, |held| &mut held.state);
    let first = state.next_start(home).ok_or(None)?;
    // One that was started in place of another says nothing about that other one.
    let counts = state.current().as_ref() == Some(&first.version);
    let next = state.previous().filter(|next| *next != first.version && home.has(next));
    let write_down = |process| {
        if let Some(mut held) = held {
            if counts {
                held.state.started(process);
            }
            let _ = held.keep();
        }
    };
    let Err(error) = launch(&home.program(&first.version), arguments(first.instead_of.as_ref(), &given), write_down) else { return Ok(()) };
    // Now and then the system does not start a program that is all right, so this one is tried again the next time.
    let Some(next) = next else { return Err(Some((first.version, error))) };
    launch(&home.program(&next), arguments(Some(&first.version), &given), |_| ()).map_err(|error| Some((next, error)))
}

fn arguments(instead_of: Option<&Version>, given: &[OsString]) -> Vec<OsString> {
    let fell_back = instead_of.map(|version| [FELL_BACK.into(), version.to_string().into()]);
    fell_back.into_iter().flatten().chain(given.iter().cloned()).collect()
}

/// This process becomes the program, so whoever started it finds the program under the same number.
#[cfg(unix)]
fn launch(program: &Path, arguments: Vec<OsString>, write_down: impl FnOnce(u32)) -> io::Result<()> {
    use std::io::Read as _;
    use std::os::unix::process::CommandExt as _;
    write_down(std::process::id());
    // The C library gives a file that the system does not take for a program to a shell, and the shell makes nothing of it and says that all
    // is well. A power cut can leave such a file, full of zeros.
    let mut begins = [0; 4];
    std::fs::File::open(program)?.read_exact(&mut begins)?;
    if cfg!(target_os = "linux") && begins != *b"\x7fELF" {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the file is damaged"));
    }
    Err(Command::new(program).args(arguments).exec())
}

/// `write_down` comes after the start, because only then the program has a number. The program cannot say that it arrived before that: it
/// waits for the state, which is held until `write_down` is through.
#[cfg(windows)]
fn launch(program: &Path, arguments: Vec<OsString>, write_down: impl FnOnce(u32)) -> io::Result<()> {
    let started = Command::new(program).args(arguments).spawn();
    if let Ok(child) = &started {
        // Windows lets a program come to the front that the person has started. That is this one, so it hands the right on.
        // SAFETY: the call takes no pointer.
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id()) };
    }
    write_down(started.as_ref().map_or(0, std::process::Child::id));
    started.map(drop)
}
