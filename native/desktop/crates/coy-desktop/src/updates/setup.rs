//! Has Coy's setup put a downloaded version in for all accounts of the computer (docs/adr/0028), and says how that ended. The setup asks for an
//! administrator's rights, or the system does, which can take as long as a person takes. So this belongs on a thread of its own.

#![allow(clippy::disallowed_methods, reason = "a thread of its own waits for the setup")]

use std::process::{Child, Command, Stdio};

use coy_release::{Home, Version};

/// How it ended, told apart by what is done about it. The numbers are those of `native/install/README.md`, and none ever changes its meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// All accounts have the version, or a newer one.
    Well,
    /// The person has said no.
    No,
    /// It takes an administrator, and there was none.
    NoRights,
    /// Another setup is at it.
    Busy,
    /// What was downloaded is not what was made, or is gone. The setup has thrown it away.
    Damaged,
    /// Nothing shows that it is Coy's. It is thrown away as well.
    Unproven,
    /// It is Coy's, and this setup cannot put it in.
    Unfit,
    /// With this number, or without one because the setup did not run to its end.
    Badly(Option<i32>),
}

impl Ended {
    fn with(code: Option<i32>) -> Self {
        match code {
            Some(0) => Self::Well,
            Some(3) => Self::No,
            Some(26) => Self::NoRights,
            Some(15) => Self::Busy,
            // 19: nothing lies in the folder. Another window has begun with the next version, or somebody has tidied up.
            Some(16 | 19) => Self::Damaged,
            Some(17) => Self::Unproven,
            Some(18) => Self::Unfit,
            code => Self::Badly(code),
        }
    }
}

/// `running` is the version of this program, whose setup it is.
pub fn put_in(home: &Home, running: &Version) -> Ended {
    let Some(setup) = home.put_in_for_all(running) else {
        log::warn!("updates: there is no setup in {}", home.root().display());
        return Ended::Badly(None);
    };
    run(setup)
}

/// The person has just pressed the button here, so this program may come to the front, and hands that on. Otherwise Windows' question could wait
/// in the taskbar.
pub fn may_come_to_the_front(setup: &Child) {
    #[cfg(windows)]
    // SAFETY: the call takes a number.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(setup.id())
    };
    #[cfg(not(windows))]
    let _ = setup;
}

fn run(mut setup: Command) -> Ended {
    // Without a terminal, the program of the person's desktop asks for the password. In one, the question would stand where nobody looks who has
    // just pressed a button in a window. What went wrong the setup says on the standard error, where this program's own log goes.
    let started = setup.stdin(Stdio::null()).stdout(Stdio::null()).spawn();
    let ended = started.and_then(|mut setup| {
        may_come_to_the_front(&setup);
        setup.wait()
    });
    match ended {
        Ok(status) => {
            log::info!("updates: the setup has ended: {status}");
            Ended::with(status.code())
        }
        Err(error) => {
            log::warn!("updates: the setup did not run: {error}");
            Ended::Badly(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_number_of_the_setup_means_one_thing() {
        let ended = [0, 3, 26, 15, 16, 19, 17, 18].map(|code| Ended::with(Some(code)));
        let known = [Ended::Well, Ended::No, Ended::NoRights, Ended::Busy, Ended::Damaged, Ended::Damaged, Ended::Unproven, Ended::Unfit];
        assert_eq!(ended, known);
        for code in [Some(2), Some(12), Some(13), Some(14), Some(20), Some(22), Some(25), Some(255), None] {
            assert_eq!(Ended::with(code), Ended::Badly(code));
        }
    }

    #[test]
    fn a_home_without_a_setup_puts_nothing_in() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(put_in(&Home::at(folder.path()), &Version::new(1, 0, 0)), Ended::Badly(None));
    }

    /// A setup in a home is started with what it has to know, and with nobody at its standard input.
    #[cfg(unix)]
    #[test]
    fn the_setup_is_told_where_the_download_lies_and_its_number_comes_back() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::at(folder.path().join("Coy"));
        let running = Version::new(1, 0, 0);
        let setup = home.setup(&running);
        std::fs::create_dir_all(setup.parent().unwrap()).unwrap();
        // Another program writes it: as long as one that is just being started by another test has this one's open files, Linux starts nothing that
        // this one has written.
        let is = |script: String| {
            let text = folder.path().join("setup.sh");
            std::fs::write(&text, script).unwrap();
            assert!(Command::new("install").args(["-m", "755"]).args([&text, &setup]).status().unwrap().success());
        };
        // It ends with 26 when all is as it should be.
        let given = format!("--all-accounts --take {}", home.downloads().display());
        is(format!("#!/bin/sh\n[ \"$*\" = '{given}' ] && [ $# = 3 ] && ! read -r _ && exit 26\nexit 99\n"));
        assert_eq!(put_in(&home, &running), Ended::NoRights);
        is("#!/bin/sh\nkill -9 $$\n".into());
        assert_eq!(put_in(&home, &running), Ended::Badly(None), "somebody has ended it");
    }
}
