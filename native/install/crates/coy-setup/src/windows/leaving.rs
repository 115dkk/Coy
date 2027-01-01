//! How the program for removing removes itself. Windows deletes no program that runs, but it gives one another name and another folder. So the
//! file goes out of the home while it runs, the home can be deleted, and whoever started the program (winget waits for it) sees that all is gone
//! when it ends.
//!
//! What is left is a file in the folder for temporary ones. At the very end a copy of it is made that Windows deletes by itself as soon as nobody
//! has it open any more. That copy waits for this program to end, and deletes the file. It cannot be deleted either while it runs, so it hands
//! the open file on to a small program of Windows, which outlives it by a moment. rustup removes itself this way. Nothing of it needs a restart
//! or a script.
//!
//! If anything of that fails, a file is left in a folder that Windows clears out.
//!
//! With an administrator's rights the folder for temporary files is none for this: it is a person's, and a program of theirs could put another file
//! in the place of the copy before that is started. Then all of it goes on beside the home, where nobody else can write, and what cannot be deleted
//! there goes when Windows starts the next time.
use super::{wide, windows_folder};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use windows::Win32::Storage::FileSystem::{FILE_FLAG_DELETE_ON_CLOSE, FILE_SHARE_DELETE, FILE_SHARE_READ, MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::core::PCWSTR;

/// What the copy is started with.
pub const LAST_STEP: &str = "--last-step";
/// Behind the name of the file is this in the name of its copy, so the copy needs nobody to tell it what to delete.
const COPY: &str = "-last";
/// So long the one before may take to end.
const ENDS: Duration = Duration::from_secs(60);
/// A virus scanner looks at every program that is new.
const SCANNED: Duration = Duration::from_secs(10);

/// Where the file of this program is, if it was moved.
static MOVED: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn leave(copy: &Path, is_for_all: bool) -> io::Result<()> {
    let runs_from_there = match (std::env::current_exe().and_then(|program| program.canonicalize()), copy.canonicalize()) {
        (Ok(program), Ok(copy)) => program == copy,
        _ => false,
    };
    if !runs_from_there {
        // This is the setup from the downloads folder, which stays there.
        return coy_home::patiently(SCANNED, || match fs::remove_file(copy) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            removed => removed,
        });
    }
    let name = format!("coy-setup-{}", std::process::id());
    let aside = |folder: PathBuf| folder.join(format!("{name}.exe"));
    // A new name is possible on the same disk only. The folder that the home lies in always is on it.
    let beside_the_home = copy.parent().and_then(Path::parent).map(|folder| aside(folder.to_owned()));
    let temporary = (!is_for_all).then(|| aside(std::env::temp_dir()));
    let places: Vec<PathBuf> = [temporary, beside_the_home].into_iter().flatten().collect();
    // Windows gives a program that runs another name, but not while a scanner has it open.
    let moved = coy_home::patiently(SCANNED, || {
        let mut refused = io::Error::from(ErrorKind::NotFound);
        for place in &places {
            match fs::rename(copy, place) {
                Ok(()) => return Ok(place.clone()),
                Err(error) => refused = error,
            }
        }
        Err(refused)
    })?;
    MOVED.lock().unwrap_or_else(PoisonError::into_inner).replace(moved);
    Ok(())
}

/// The program ends now. If its file was moved out of the home, somebody has to delete it.
pub fn at_the_end() {
    if let Some(moved) = MOVED.lock().unwrap_or_else(PoisonError::into_inner).take()
        && let Err(error) = delete_after_the_end(&moved)
    {
        log::warn!("{} is left: {error}", moved.display());
    }
}

fn delete_after_the_end(program: &Path) -> io::Result<()> {
    let name = program.file_stem().unwrap_or_default().to_string_lossy();
    let copy = program.with_file_name(format!("{name}{COPY}.exe"));
    fs::write(&copy, fs::read(program)?)?;
    let share = (FILE_SHARE_READ | FILE_SHARE_DELETE).0;
    let mut options = File::options();
    options.read(true).share_mode(share).custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0);
    let open = coy_home::patiently(SCANNED, || options.open(&copy))?;
    let mut last = Command::new(&copy);
    // The standard input is a file that programs hand on to those that they start. Nobody reads it. The folder is one that stays.
    last.arg(LAST_STEP).stdin(open).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).current_dir(std::env::temp_dir());
    // `last` has the file open until it is dropped, and by then the other one runs and has it too.
    last.spawn().map(drop)
}

/// The copy: deletes the file that it is named after, as soon as that can be.
pub fn last_step() -> ExitCode {
    let deleted = std::env::current_exe().and_then(|this| {
        let name = this.file_stem().and_then(|name| name.to_str()).and_then(|name| name.strip_suffix(COPY)).ok_or(ErrorKind::InvalidInput)?;
        let file = this.with_file_name(format!("{name}.exe"));
        let deleted = coy_home::patiently(ENDS, || match fs::remove_file(&file) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            removed => removed,
        });
        // The program that a person has started runs from the same file, for as long as its last page is open. Windows does this for an
        // administrator only.
        let file = wide(file);
        // SAFETY: the path ends with a zero and outlives the call, and no new name means that the file is deleted.
        deleted.or_else(|_| unsafe { MoveFileExW(PCWSTR(file.as_ptr()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT) }.map_err(io::Error::from))
    });
    // This one inherits the open file, and is over in a moment.
    let _ = Command::new(windows_folder().join("System32").join("net.exe"))
        .stdin(Stdio::inherit())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn();
    if deleted.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
