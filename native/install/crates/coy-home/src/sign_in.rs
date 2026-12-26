//! Whether Coy begins to wait in the tray when the person signs in to the computer (docs/adr/0033, decision 11). It is written where the system
//! looks for such programs, for this person alone, and names the starter, so that it holds for every later version. The desktop writes it, and
//! the setup takes it away with Coy.
use std::io;
use std::path::Path;

/// Has the desktop begin without a window. Versions that do not know it pass over it and open one.
pub const WAITS: &str = "--tray";

/// Where this person's system has it.
#[derive(Clone, Debug)]
pub struct SignIn(system::Place);

impl SignIn {
    /// `name` is what the system shows, and `id` what no other program is called.
    pub fn usual(name: &str, id: &str) -> Option<Self> {
        system::usual(name, id).map(Self)
    }

    /// The same in a folder, or a key of the registry, that nobody looks into, for a trial.
    pub fn on_trial(folder: &Path, key: &str) -> Self {
        Self(system::on_trial(folder, key))
    }

    /// Whether `program` starts at the sign-in. It does not if the person has switched it off in the system's own list, or if what is written
    /// there names another program.
    pub fn is_on(&self, program: &Path) -> bool {
        self.0.names(program) && !self.0.is_switched_off()
    }

    pub fn switch_on(&self, program: &Path) -> io::Result<()> {
        self.0.write(program)
    }

    /// Takes it away, if it is that of `program`. That of another Coy stays.
    pub fn switch_off(&self, program: &Path) -> io::Result<()> {
        if self.0.names(program) { self.0.remove() } else { Ok(()) }
    }
}

/// The Desktop Application Autostart Specification of freedesktop.org: a file for each program.
#[cfg(not(windows))]
mod system {
    use super::WAITS;
    use crate::write_whole;
    use std::io::{self, ErrorKind};
    use std::path::{Path, PathBuf};

    #[derive(Clone, Debug)]
    pub struct Place {
        pub file: PathBuf,
        pub name: String,
    }

    pub fn usual(name: &str, id: &str) -> Option<Place> {
        let config = crate::set("XDG_CONFIG_HOME").or_else(|| Some(std::env::home_dir()?.join(".config")))?;
        Some(Place { file: config.join("autostart").join(format!("{id}.desktop")), name: name.to_owned() })
    }

    pub fn on_trial(folder: &Path, _: &str) -> Place {
        Place { file: folder.join("autostart").join("coy.desktop"), name: "Coy".into() }
    }

    impl Place {
        fn line(&self, key: &str) -> Option<String> {
            let file = std::fs::read_to_string(&self.file).ok()?;
            file.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('=').map(|value| value.trim().to_owned()))
        }

        pub fn names(&self, program: &Path) -> bool {
            command(program).is_ok_and(|command| self.line("Exec") == Some(command))
        }

        /// The desktops write one of these into the file when somebody switches it off in their settings.
        pub fn is_switched_off(&self) -> bool {
            self.line("Hidden").as_deref() == Some("true") || self.line("X-GNOME-Autostart-enabled").as_deref() == Some("false")
        }

        pub fn write(&self, program: &Path) -> io::Result<()> {
            let folder = self.file.parent().ok_or(ErrorKind::InvalidInput)?;
            std::fs::create_dir_all(folder)?;
            let program = (command(program)?, text(program)?.replace('\\', r"\\"));
            // Whoever is told to try the program first says nothing when Coy is gone.
            let entry = format!("[Desktop Entry]\nType=Application\nName={}\nExec={}\nTryExec={}\nTerminal=false\n", self.name, program.0, program.1);
            write_whole(&self.file, entry.as_bytes())
        }

        pub fn remove(&self) -> io::Result<()> {
            match std::fs::remove_file(&self.file) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        }
    }

    fn command(program: &Path) -> io::Result<String> {
        Ok(format!("{} {WAITS}", crate::exec(&text(program)?)))
    }

    /// The file is UTF-8, and a line of it ends where a name has a new line. No program is called like that.
    fn text(program: &Path) -> io::Result<String> {
        let text = program.to_str().filter(|text| !text.contains(['\n', '\r']));
        text.map(str::to_owned).ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "the program has a name that cannot be written down"))
    }
}

/// A value of the key `Run`. What the person switches off in Settings or in the task manager stays there, and is noted beside it: the first
/// byte is even for what starts, and odd for what does not.
#[cfg(windows)]
mod system {
    use super::WAITS;
    use crate::entry::{read, wide, write};
    use std::io;
    use std::path::Path;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegDeleteKeyValueW, RegGetValueW};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    #[derive(Clone, Debug)]
    pub struct Place {
        pub run: String,
        pub approved: String,
        pub name: String,
    }

    #[expect(clippy::unnecessary_wraps, reason = "elsewhere the person's folder may not be known")]
    pub fn usual(name: &str, _: &str) -> Option<Place> {
        Some(Place { run: RUN.to_owned(), approved: APPROVED.to_owned(), name: name.to_owned() })
    }

    pub fn on_trial(_: &Path, key: &str) -> Place {
        Place { run: format!(r"{key}\Run"), approved: format!(r"{key}\StartupApproved\Run"), name: "Coy".into() }
    }

    impl Place {
        pub fn names(&self, program: &Path) -> bool {
            read(&self.run, &self.name).is_some_and(|there| there.eq_ignore_ascii_case(&command(program)))
        }

        pub fn is_switched_off(&self) -> bool {
            let (key, name) = (wide(&self.approved), wide(&self.name));
            let mut noted = [0_u8; 32];
            let mut bytes = noted.len() as u32;
            // SAFETY: the names end with a zero, and `bytes` is how much `noted` has room for.
            let read = unsafe {
                RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_BINARY, null_mut(), noted.as_mut_ptr().cast(), &raw mut bytes)
            };
            read == ERROR_SUCCESS && noted[0] % 2 == 1
        }

        /// Whoever switches it on in Coy wants it to start, whatever they have said before in the system's list.
        pub fn write(&self, program: &Path) -> io::Result<()> {
            write(&self.run, &self.name, &command(program))?;
            forget(&self.approved, &self.name)
        }

        pub fn remove(&self) -> io::Result<()> {
            forget(&self.run, &self.name)?;
            forget(&self.approved, &self.name)
        }
    }

    fn command(program: &Path) -> String {
        format!("\"{}\" {WAITS}", program.display())
    }

    fn forget(key: &str, name: &str) -> io::Result<()> {
        let (key, name) = (wide(key), wide(name));
        // SAFETY: the names end with a zero.
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
            error => Err(io::Error::from_raw_os_error(error as i32)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SignIn;
    use std::path::Path;

    #[cfg(not(windows))]
    #[test]
    fn it_shows_what_the_system_has() {
        let folder = std::env::temp_dir().join(format!("coy-sign-in-{}", std::process::id()));
        let file = folder.join("autostart/coy.desktop");
        let (sign_in, coy, other) = (SignIn::on_trial(&folder, ""), Path::new("/home/a b/50%/Coy"), Path::new("/opt/coy/Coy"));
        assert!(!sign_in.is_on(coy));
        sign_in.switch_off(coy).unwrap();
        sign_in.switch_on(coy).unwrap();
        assert!(sign_in.is_on(coy) && !sign_in.is_on(other), "it names one program");
        let written = std::fs::read_to_string(&file).unwrap();
        assert!(written.contains("\nExec=\"/home/a b/50%%/Coy\" --tray\nTryExec=/home/a b/50%/Coy\n"), "{written}");
        for off in ["Hidden=true", "X-GNOME-Autostart-enabled=false"] {
            std::fs::write(&file, format!("{written}{off}\n")).unwrap();
            assert!(!sign_in.is_on(coy), "{off}");
        }
        sign_in.switch_on(coy).unwrap();
        assert!(sign_in.is_on(coy), "the person has switched it on again");
        sign_in.switch_off(other).unwrap();
        assert!(sign_in.is_on(coy), "that of another Coy stays");
        sign_in.switch_off(coy).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn it_shows_what_the_system_has() {
        use crate::entry::{read, wide};
        use windows_sys::Win32::Foundation::ERROR_SUCCESS;
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_BINARY, RegDeleteTreeW, RegSetKeyValueW};

        let key = format!(r"Software\Coy tests\sign-in-{}", std::process::id());
        let sign_in = SignIn::on_trial(Path::new(""), &key);
        let (run, approved) = (sign_in.0.run.clone(), sign_in.0.approved.clone());
        let (coy, other) = (Path::new(r"C:\a b\Coy.exe"), Path::new(r"C:\Program Files\Coy\Coy.exe"));
        assert!(!sign_in.is_on(coy));
        sign_in.switch_off(coy).unwrap();
        sign_in.switch_on(coy).unwrap();
        assert_eq!(read(&run, "Coy").as_deref(), Some(r#""C:\a b\Coy.exe" --tray"#));
        assert!(sign_in.is_on(coy) && !sign_in.is_on(other), "it names one program");
        let note = |first: u8| {
            let (key, name, noted) = (wide(&approved), wide("Coy"), [first, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
            // SAFETY: the names end with a zero, and the number is that of the bytes.
            assert_eq!(unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_BINARY, noted.as_ptr().cast(), 12) }, ERROR_SUCCESS);
        };
        for (first, on) in [(2, true), (3, false), (6, true), (7, false)] {
            note(first);
            assert_eq!(sign_in.is_on(coy), on, "{first}");
        }
        sign_in.switch_on(coy).unwrap();
        assert!(sign_in.is_on(coy), "the person has switched it on again");
        sign_in.switch_off(other).unwrap();
        assert!(sign_in.is_on(coy), "that of another Coy stays");
        sign_in.switch_off(coy).unwrap();
        assert!(!sign_in.is_on(coy) && read(&run, "Coy").is_none());
        let key = wide(&key);
        // SAFETY: the name ends with a zero.
        assert_eq!(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) }, ERROR_SUCCESS);
    }
}
