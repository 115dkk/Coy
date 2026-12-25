//! Windows: the dialog, the shell with its shortcuts, the entry under "Installed apps", an administrator's rights, and how a program deletes itself.
mod dialog;
mod leaving;
mod rights;
mod shell;

pub use dialog::{Dialog, Watcher, choose, press};
pub use shell::{ThisSystem, read_shortcut};

use crate::arguments::Arguments;
use crate::pages::{Job, Known, Pages, Wish};
use crate::{Ending, Failure, Setup};
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::core::PWSTR;

/// What has to happen before anything else. `Some` if this process is only there to delete what the one before it could not.
pub fn before_all() -> Option<ExitCode> {
    // What is loaded from here on comes from Windows' own folder, as what was loaded before (build.rs).
    // SAFETY: the call takes no pointer.
    let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if std::env::args_os().nth(1).is_some_and(|argument| argument == leaving::LAST_STEP) {
        return Some(leaving::last_step());
    }
    // A program with windows has no console of its own. In that of whoever started it `--help` and what went wrong can be read.
    // SAFETY: the call takes no pointer. There may be none, which is no matter.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    None
}

/// The last thing that the program does.
pub fn after_all() {
    leaving::at_the_end();
}

pub fn run(setup: Setup, arguments: &Arguments, for_all: bool) -> ExitCode {
    let wish = match (arguments.uninstall, arguments.repair) {
        (true, _) => Wish::Remove,
        (_, true) => Wish::Repair,
        _ => Wish::Any,
    };
    let known = |setup: &Setup| Known { folder: setup.places.home.root().to_owned(), found: setup.found() };
    let all = setup.for_the_computer().map(|computer| (known(&computer), !setup.system.is_administrator()));
    let (pages, first) = Pages::with_choice(setup.words, known(&setup), all, setup.places.data.clone(), wish, for_all);
    code(&Dialog::new(Arc::new(setup), pages, first).show(None))
}

/// The computer's part, with an administrator's rights. The first program waits for the number that this one ends with.
pub fn run_second(computer: Setup, arguments: &Arguments) -> ExitCode {
    let end_work = arguments.end_work;
    let job = match &arguments.take {
        Some(folder) => Job::Take(folder.clone()),
        None if arguments.uninstall => Job::Remove { with_data: false, end_work },
        None if arguments.repair => Job::Repair { end_work },
        None => Job::Install { on_desktop: arguments.desktop_shortcut },
    };
    let (pages, first) = Pages::of_the_second(computer.words, computer.places.home.root().to_owned(), job);
    code(&Dialog::new(Arc::new(computer), pages, first).show(None))
}

/// How a window ends the program.
fn code(ended: &Result<Ending, Failure>) -> ExitCode {
    match ended {
        Ok(Ending::Done) => ExitCode::SUCCESS,
        Ok(Ending::Cancelled) => ExitCode::from(3),
        Err(failure) => ExitCode::from(failure.code()),
    }
}

/// The languages that the person has chosen for Windows itself, the one that they like best first.
pub fn languages() -> Vec<String> {
    let (mut count, mut length) = (0, 0);
    // SAFETY: without a buffer the call says how long one has to be.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut length) }.is_err() {
        return Vec::new();
    }
    let mut names = vec![0_u16; length as usize];
    // SAFETY: `length` is how much `names` has room for.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(names.as_mut_ptr())), &mut length) }.is_err() {
        return Vec::new();
    }
    // Each one ends with a zero, and the list with one more.
    names.split(|unit| *unit == 0).filter(|name| !name.is_empty()).map(String::from_utf16_lossy).collect()
}

/// `C:\Windows`. Its programs are started by their whole path, and not by a name that something else can have. Windows itself says where that is: a
/// person can set the variable to something else, also for the programs that get an administrator's rights.
fn windows_folder() -> PathBuf {
    let mut path = [0_u16; 1024];
    // SAFETY: Windows gets the size with the buffer.
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut path)) } as usize;
    path.get(..length).filter(|path| !path.is_empty()).map_or_else(|| r"C:\Windows".into(), |path| OsString::from_wide(path).into())
}

/// As Windows wants a text: in units of 16 bits, with a zero at its end.
pub(crate) fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}
