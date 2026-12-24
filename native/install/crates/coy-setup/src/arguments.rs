//! What the setup can be told when it is started.
use std::ffi::OsString;

pub const HELP: &str = "\
Installs Coy for you alone, repairs it, or removes it.

Usage: coy-setup [--repair | --uninstall] [options]

  --repair             download and install the newest version again
  --uninstall          remove Coy; what is in ~/.coy stays
  --with-data          with --uninstall: delete that, too: your conversations,
                       settings, and files of tasks without a project
  --end-work           stop tasks that are running, instead of giving up
  --desktop-shortcut   with --quiet: also put a shortcut on the desktop (Windows)
  --quiet              no window and no question; the exit code says how it went
  --yes                in a terminal: do not ask
  --version, --help

Exit codes: 0 done, 2 wrong arguments, 3 cancelled, 10 no network, 11 too many
questions to GitHub, 12 wrong clock, 13 no space, 14 folder cannot be written to,
15 another setup or update is running, 16 damaged download, 17 not proven to be
Coy's, 18 setup too old, 19 no version, 20 folder has other files, 21 Coy is
working, 22 Coy did not close, 23 files cannot be deleted, 24 Coy did not start,
25 built without a starter
";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arguments {
    pub repair: bool,
    pub uninstall: bool,
    pub with_data: bool,
    pub end_work: bool,
    pub desktop_shortcut: bool,
    pub quiet: bool,
    pub yes: bool,
    pub version: bool,
    pub help: bool,
}

impl Arguments {
    /// The error names what is wrong. Whoever writes a switch wrong gets nothing done and not something else.
    pub fn read(given: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut arguments = Self::default();
        for argument in given {
            let switch = match argument.to_str() {
                Some("--repair") => &mut arguments.repair,
                Some("--uninstall") => &mut arguments.uninstall,
                Some("--with-data") => &mut arguments.with_data,
                Some("--end-work") => &mut arguments.end_work,
                Some("--desktop-shortcut") => &mut arguments.desktop_shortcut,
                Some("--quiet") => &mut arguments.quiet,
                Some("--yes") => &mut arguments.yes,
                Some("--version") => &mut arguments.version,
                Some("--help" | "-h") => &mut arguments.help,
                _ => return Err(format!("{} is not known", argument.display())),
            };
            *switch = true;
        }
        if arguments.repair && arguments.uninstall {
            return Err("--repair and --uninstall do not go together".into());
        }
        if arguments.with_data && !arguments.uninstall {
            return Err("--with-data goes with --uninstall".into());
        }
        Ok(arguments)
    }
}
