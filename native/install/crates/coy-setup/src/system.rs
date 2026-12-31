//! What the setup asks of the system beyond files. Behind this seam there is Windows or Linux in a program, and in a test something that writes
//! down what it was told, so that what is installed and removed can be tried on any computer.
use crate::CommandState;
use crate::plan::{Entry, Places, Shortcut};
use coy_home::Home;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub trait System: Send + Sync {
    fn command_state(&self, places: &Places) -> io::Result<CommandState> {
        places.command.state(&places.terminal())
    }
    fn set_command(&self, places: &Places, on: bool) -> io::Result<()> {
        places.command.set(&places.terminal(), on)
    }

    fn make_shortcut(&self, shortcut: &Shortcut) -> io::Result<()>;
    /// Takes a shortcut away that leads to the same program. One of the same name that leads elsewhere is not Coy's.
    fn remove_shortcut(&self, shortcut: &Shortcut) -> io::Result<()>;
    fn write_entry(&self, entry: &Entry) -> io::Result<()>;
    fn has_key(&self, key: &str) -> bool;
    /// Takes a key of the registry away with all that is in it, and is content if there is none.
    fn remove_key(&self, key: &str) -> io::Result<()>;
    /// Today as `20261224`, for those who show when something was installed.
    fn today(&self) -> Option<String>;

    /// The processes whose programs lie somewhere in `folder`.
    fn running(&self, folder: &Path) -> Vec<Program>;
    /// Asks a program to end, as somebody does who closes its windows. It need not.
    fn close(&self, program: &Program);
    /// Runs `coyd` with these arguments, and gives back what it writes.
    fn ask_core(&self, coyd: &Path, arguments: &[&str]) -> io::Result<String>;

    /// Whether a program runs for the same account as this one.
    fn is_own(&self, program: &Program) -> bool;

    /// Starts Coy as a click on the shortcut does, and is not there to see what becomes of it.
    fn start(&self, shortcut: &Shortcut) -> io::Result<()>;
    /// Shows the person a folder, where the system has a program for that.
    fn open(&self, folder: &Path) -> io::Result<()>;
    /// Takes this program out of the home, also when it runs from there.
    fn leave(&self, copy: &Path, is_for_all: bool) -> io::Result<()>;

    /// Whether this program may change what all accounts share.
    fn is_administrator(&self) -> bool;
    /// Starts this program once more with an administrator's rights, for which the system asks the person, and waits until that one has ended. Gives
    /// back the number that it ended with, or `None` if the person has said no.
    fn as_administrator(&self, program: &Path, arguments: &[OsString]) -> io::Result<Option<u8>>;
    /// Makes sure that nobody but the administrator can write to a home for all accounts, before anything is put there. The error is what is wrong
    /// with a folder that somebody else has made.
    fn keep_for_the_administrator(&self, home: &Home) -> io::Result<()>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub id: u32,
    pub path: PathBuf,
}

impl Program {
    /// Whether the program is called so, with or without `.exe`.
    pub fn is(&self, name: &str) -> bool {
        self.path.file_stem().is_some_and(|stem| stem.eq_ignore_ascii_case(name))
    }
}

/// So long the core may take to answer. It has a limit of its own, of three seconds.
const ANSWERS: Duration = Duration::from_secs(10);

/// What a program writes until it ends. One that does not end is ended.
pub(crate) fn answer(command: &mut Command) -> io::Result<String> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let until = Instant::now() + ANSWERS;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status,
            None if Instant::now() > until => {
                child.kill()?;
                child.wait()?;
                return Err(io::ErrorKind::TimedOut.into());
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    // What it says is far less than a pipe holds, so it never waited for somebody to read.
    let output = child.wait_with_output()?;
    if status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim().to_owned()))
    }
}
