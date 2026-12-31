//! The name that a shell looks up stays the same when the version changes.
use crate::{CommandAction, Failure, File, Holds, Setup, for_all::Ended, install::writing};
use std::io::{self, Write as _};

pub use system::CommandPlace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandState {
    On,
    Off,
    Taken,
}

impl CommandState {
    fn text(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
            Self::Taken => "taken",
        }
    }
}

impl Setup {
    pub(crate) fn command(&self, action: CommandAction) -> Result<(), Failure> {
        let path = self.places.terminal();
        let state = || self.system.command_state(&self.places).map_err(writing(&path));
        if action == CommandAction::State {
            return writeln!(io::stdout(), "{}", state()?.text()).map_err(writing(&path));
        }
        self.may_change()?;
        let on = action == CommandAction::On;
        let home = &self.places.home;
        // Off also works after removal, without making a home or claiming a foreign folder.
        let installed = coy_release::Work::was_in(home);
        if on && !installed {
            return Err(Failure::NoVersion);
        }
        if installed && self.is_for_all() {
            self.system.keep_for_the_administrator(home).map_err(writing(home.root()))?;
        }
        let _work = installed.then(|| self.begin()).transpose()?;
        if on {
            let version = home.state().unwrap_or_default().current().ok_or(Failure::NoVersion)?;
            if path.is_file() {
                if !self.places.has_bin() || path.is_symlink() {
                    return Err(writing(&path)(io::ErrorKind::InvalidInput.into()));
                }
            } else {
                if self.terminal.is_empty() {
                    return Err(Failure::NoStarter);
                }
                self.write(&File { path: path.clone(), holds: Holds::Terminal }, &version).map_err(writing(&path))?;
            }
        }
        self.system.set_command(&self.places, on).map_err(writing(&path))?;
        match (on, state()?) {
            (true, CommandState::On) | (false, CommandState::Off | CommandState::Taken) => Ok(()),
            (_, CommandState::Taken) => Err(writing(&path)(io::Error::new(io::ErrorKind::AlreadyExists, "the name coy is taken"))),
            _ => Err(writing(&path)(io::Error::other("the command did not change"))),
        }
    }

    pub(crate) fn enable_command(&self) {
        let result = self.system.set_command(&self.places, true).and_then(|()| self.system.command_state(&self.places));
        match result {
            Ok(CommandState::On) => (),
            Ok(CommandState::Taken) => {
                log::warn!("the name coy is taken");
                let _ = writeln!(io::stderr(), "coy-setup: the name coy is taken. The existing command was left alone.");
            }
            Ok(CommandState::Off) => log::warn!("the command coy is still off"),
            Err(error) => log::warn!("the command coy could not be enabled: {error}"),
        }
    }

    pub(crate) fn command_for_all(&self, action: CommandAction) -> Result<Ended, Failure> {
        let computer = self.for_the_computer().ok_or(Failure::NoRights)?;
        if action != CommandAction::State && !self.system.is_administrator() {
            let value = if action == CommandAction::On { "on" } else { "off" };
            return self.has_done(&["--command".into(), value.into()]);
        }
        computer.command(action).map(|()| Ended::Well)
    }
}

#[cfg(unix)]
mod system {
    use super::CommandState;
    use std::fs;
    use std::io::{self, ErrorKind};
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    #[derive(Clone, Debug)]
    pub struct CommandPlace(PathBuf);

    impl CommandPlace {
        pub(crate) fn usual(all: bool) -> Option<Self> {
            let folder = if all { PathBuf::from("/usr/local/bin") } else { std::env::home_dir()?.join(".local").join("bin") };
            Some(Self(folder.join("coy")))
        }

        pub fn on_trial(root: &Path, _: &str, all: bool) -> Self {
            let folder = if all { root.join("everybody").join("bin") } else { root.join("person").join(".local").join("bin") };
            Self(folder.join("coy"))
        }

        pub(crate) fn state(&self, program: &Path) -> io::Result<CommandState> {
            let target = match fs::read_link(&self.0) {
                Ok(target) => self.0.with_file_name(target),
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(CommandState::Off),
                Err(error) if error.kind() == ErrorKind::InvalidInput => return Ok(CommandState::Taken),
                Err(error) => return Err(error),
            };
            // A link that we made is ours even after the file has gone.
            let ours = target == program || target.canonicalize().is_ok_and(|real| program.canonicalize().is_ok_and(|ours| real == ours));
            Ok(if ours { CommandState::On } else { CommandState::Taken })
        }

        pub(crate) fn set(&self, program: &Path, on: bool) -> io::Result<()> {
            match (on, self.state(program)?) {
                (true, CommandState::Off) => {
                    fs::create_dir_all(self.0.parent().ok_or(ErrorKind::InvalidInput)?)?;
                    symlink(program, &self.0)
                }
                (false, CommandState::On) => fs::remove_file(&self.0),
                _ => Ok(()),
            }
        }
    }
}

#[cfg(any(windows, test))]
pub(crate) mod path {
    pub fn contains(value: &str, folder: &str) -> bool {
        value.split(';').any(|entry| same(entry, folder))
    }

    fn same(entry: &str, folder: &str) -> bool {
        entry.trim_end_matches('\\').to_lowercase() == folder.trim_end_matches('\\').to_lowercase()
    }

    /// None leaves the original value alone, including an absent Path.
    pub fn edit(value: &str, folder: &str, on: bool) -> Option<String> {
        if contains(value, folder) == on {
            return None;
        }
        if on {
            return Some(if value.is_empty() { folder.to_owned() } else { format!("{value};{folder}") });
        }
        Some(value.split(';').filter(|entry| !same(entry, folder)).collect::<Vec<_>>().join(";"))
    }
}

#[cfg(windows)]
mod system {
    use super::{CommandState, path};
    use std::io::{self, ErrorKind};
    use std::path::Path;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
    use windows::core::w;
    use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Type, Value};

    #[derive(Clone, Debug)]
    pub struct CommandPlace {
        all: bool,
        key: String,
    }

    impl CommandPlace {
        pub(crate) fn usual(all: bool) -> Self {
            let key = if all { r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment" } else { "Environment" };
            Self { all, key: key.into() }
        }

        pub fn on_trial(_: &Path, key: &str, all: bool) -> Self {
            Self { all, key: format!(r"Software\Coy tests\{key}\Environment") }
        }

        fn hive(&self) -> &'static Key {
            if self.all { LOCAL_MACHINE } else { CURRENT_USER }
        }

        fn read(&self) -> io::Result<(String, Type)> {
            // get_value reads the raw text, not the expansion of %variables%.
            match self.hive().open(&self.key).and_then(|key| key.get_value("Path")) {
                Ok(value) => {
                    let ty = value.ty();
                    if !matches!(ty, Type::String | Type::ExpandString) || !value.len().is_multiple_of(2) {
                        return Err(io::Error::new(ErrorKind::InvalidData, "Path is not text"));
                    }
                    let text = String::try_from(value)?;
                    if text.contains('\0') {
                        return Err(ErrorKind::InvalidData.into());
                    }
                    Ok((text, ty))
                }
                Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok((String::new(), Type::ExpandString)),
                Err(error) => Err(error.into()),
            }
        }

        pub(crate) fn state(&self, program: &Path) -> io::Result<CommandState> {
            Ok(if path::contains(&self.read()?.0, folder(program)?) { CommandState::On } else { CommandState::Off })
        }

        pub(crate) fn set(&self, program: &Path, on: bool) -> io::Result<()> {
            let (old, ty) = self.read()?;
            if let Some(new) = path::edit(&old, folder(program)?, on) {
                let mut value = Value::from(new.as_str());
                value.set_ty(ty);
                self.hive().create(&self.key)?.set_value("Path", &value)?;
                if self.key == Self::usual(self.all).key {
                    tell_programs();
                }
            }
            Ok(())
        }
    }

    fn folder(program: &Path) -> io::Result<&str> {
        program.parent().and_then(Path::to_str).filter(|folder| !folder.contains(';')).ok_or(ErrorKind::InvalidInput.into())
    }

    fn tell_programs() {
        // A broadcast's timeout is per window. Bound the whole wait too.
        let (done, wait) = std::sync::mpsc::channel();
        if std::thread::Builder::new()
            .spawn(move || {
                // SAFETY: the text is static and terminated, and no reply is requested.
                unsafe {
                    SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("Environment").as_ptr() as isize), SMTO_ABORTIFHUNG, 1000, None)
                };
                let _ = done.send(());
            })
            .is_ok()
        {
            let _ = wait.recv_timeout(std::time::Duration::from_secs(1));
        }
    }
}
