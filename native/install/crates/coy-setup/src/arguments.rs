//! What the setup can be told when it is started.
use std::ffi::OsString;
use std::path::PathBuf;

pub const HELP: &str = "\
Installs Coy for you alone or for all accounts, repairs it, or removes it.

Usage: coy-setup [--repair | --uninstall] [options]
       coy-setup [--all-accounts] --command on|off|state

  --command            enable or disable coy in a terminal, or print its state
                       (on, off or taken). Changes for all accounts ask for rights.

  --all-accounts       for all accounts of this computer. It asks for an
                       administrator's rights, and with --quiet it has to have
                       them. If Coy is there for all accounts already, the setup
                       is about that one without this switch
  --take <folder>      with --all-accounts: put in what Coy has downloaded into
                       this folder, if that is newer. Coy does this itself
  --repair             download and install the newest version again
  --uninstall          remove Coy; what is in ~/.coy stays
  --with-data          with --uninstall: delete that, too: your conversations,
                       settings, and files of tasks without a project. What is
                       in other accounts always stays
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
25 built without a starter, 26 no administrator's rights, 27 another account
uses Coy
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandAction {
    On,
    Off,
    State,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arguments {
    pub all_accounts: bool,
    pub command: Option<CommandAction>,
    /// Where a person's Coy has put the next version for all accounts.
    pub take: Option<PathBuf>,
    /// This is the second program, which the first one has started with an administrator's rights (for_all.rs). Nobody else needs the switch, so
    /// the help does not have it.
    pub computers_part: bool,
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
        let mut given = given.into_iter();
        while let Some(argument) = given.next() {
            let switch = match argument.to_str() {
                Some("--command") => {
                    if arguments.command.is_some() {
                        return Err("give --command only once".into());
                    }
                    arguments.command = Some(match given.next().as_deref().and_then(|value| value.to_str()) {
                        Some("on") => CommandAction::On,
                        Some("off") => CommandAction::Off,
                        Some("state") => CommandAction::State,
                        _ => return Err("--command needs on, off or state".into()),
                    });
                    continue;
                }
                Some("--take") => {
                    let folder = given.next().map(PathBuf::from).filter(|folder| is_here(folder));
                    arguments.take = Some(folder.ok_or("--take needs a folder of this computer, with its whole path")?);
                    continue;
                }
                Some("--all-accounts") => &mut arguments.all_accounts,
                Some(COMPUTERS_PART) => &mut arguments.computers_part,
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
        if arguments.command.is_some()
            && (arguments.repair || arguments.uninstall || arguments.take.is_some() || arguments.desktop_shortcut || arguments.end_work)
        {
            return Err("--command does not go with installing, repairing or removing".into());
        }
        if arguments.repair && arguments.uninstall {
            return Err("--repair and --uninstall do not go together".into());
        }
        if arguments.with_data && !arguments.uninstall {
            return Err("--with-data goes with --uninstall".into());
        }
        if (arguments.take.is_some() || arguments.computers_part) && !arguments.all_accounts {
            return Err("--take goes with --all-accounts".into());
        }
        if arguments.take.is_some() && (arguments.repair || arguments.uninstall) {
            return Err("--take goes neither with --repair nor with --uninstall".into());
        }
        Ok(arguments)
    }
}

pub const COMPUTERS_PART: &str = "--computers-part";

/// Whether this is the whole path of a folder on this computer. Windows tells another computer who asks when it opens a folder there, and this may
/// be an administrator.
#[cfg(windows)]
fn is_here(folder: &std::path::Path) -> bool {
    use std::path::{Component, Prefix};
    let on_a_disk = |prefix: Prefix<'_>| matches!(prefix, Prefix::Disk(_) | Prefix::VerbatimDisk(_));
    folder.is_absolute() && matches!(folder.components().next(), Some(Component::Prefix(prefix)) if on_a_disk(prefix.kind()))
}

#[cfg(not(windows))]
fn is_here(folder: &std::path::Path) -> bool {
    folder.is_absolute()
}
