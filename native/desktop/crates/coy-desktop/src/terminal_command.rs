//! Settings, General: whether a terminal knows the command `coy` (docs/adr/0028). The setup of the version that runs answers that and changes
//! it. Where Coy is installed for all accounts, it asks for an administrator's rights first.

use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use coy_i18n::Arg;
use coy_presentation::settings::words as settings_words;
use gpui_kit::component::Disableable;
use gpui_kit::component::switch::Switch;
use gpui_kit::*;

use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::updates::{setup, start};
use crate::widgets;

const TITLE: &str = "Use the command coy in the terminal";
const TAKEN: &str = "Another program has this name.";
const FROM_NOW_ON: &str = "Works in terminals that you open from now on.";
const NOT_IN_PATH: &str = "{{folder}} is not in PATH.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stands {
    On,
    Off,
    /// Another program has the name.
    Taken,
}

impl Stands {
    fn read(said: &str) -> Option<Self> {
        Some(match said.trim() {
            "on" => Self::On,
            "off" => Self::Off,
            "taken" => Self::Taken,
            _ => return None,
        })
    }
}

/// How a change ended: how it stands then, and what went wrong.
type Changed = (Option<Stands>, Option<String>);

pub struct TerminalCommand {
    setup: PathBuf,
    /// The folder of the link, on Linux. A shell finds the command only if it is in `PATH`.
    folder: Option<PathBuf>,
    /// `None` until the setup has said it.
    stands: Option<Stands>,
    is_there: bool,
    /// The person has switched it on, and terminals that are open do not know it.
    is_new: bool,
    error: Option<SharedString>,
    works: Option<Task<()>>,
}

impl TerminalCommand {
    /// `None` where Coy was not installed: there is no program that keeps its path.
    pub fn of_this_installation(cx: &mut App) -> Option<Entity<Self>> {
        let here = start::here()?;
        let home = here.home.as_ref()?;
        let setup = home.setup(&here.version);
        let folder = match home.is_shared() {
            _ if cfg!(windows) => None,
            true => Some(PathBuf::from("/usr/local/bin")),
            false => std::env::home_dir().map(|person| person.join(".local").join("bin")),
        };
        Some(cx.new(|cx| {
            let mut command = TerminalCommand { setup, folder, stands: None, is_there: false, is_new: false, error: None, works: None };
            command.read(cx);
            command
        }))
    }

    /// The setup has answered. It is no part of an installation that somebody has put together by hand.
    pub fn is_there(&self) -> bool {
        self.is_there
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let setup = self.setup.clone();
        let asked = cx.background_spawn(async move { state(&setup) });
        self.works = Some(cx.spawn(async move |this, cx| {
            let stands = asked.await;
            let _ = this.update(cx, |command, cx| {
                (command.stands, command.is_there, command.works) = (stands, stands.is_some(), None);
                cx.notify();
            });
        }));
    }

    fn switch(&mut self, on: bool, cx: &mut Context<Self>) {
        let setup = self.setup.clone();
        let changed = cx.background_spawn(async move { change(&setup, on) });
        self.error = None;
        self.works = Some(cx.spawn(async move |this, cx| {
            let (stands, error) = changed.await;
            let _ = this.update(cx, |command, cx| {
                command.is_new = on && stands == Some(Stands::On);
                (command.stands, command.works, command.error) = (stands, None, error.map(SharedString::from));
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn help(&self, cx: &App) -> Option<SharedString> {
        match self.stands? {
            Stands::Off => None,
            Stands::Taken => Some(t(cx, TAKEN)),
            Stands::On => {
                let folder =
                    self.folder.as_ref().filter(|folder| !std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|one| one == **folder)));
                match folder {
                    Some(folder) => Some(t_with(cx, NOT_IN_PATH, &[("folder", Arg::Str(&folder.to_string_lossy()))])),
                    None => self.is_new.then(|| t(cx, FROM_NOW_ON)),
                }
            }
        }
    }
}

/// Runs the setup with `--command` and waits. A person may be asked for an administrator's password, which takes as long as it takes.
#[allow(clippy::disallowed_methods, reason = "runs on a thread beside the window")]
fn ask(setup: &std::path::Path, what: &str) -> io::Result<std::process::Output> {
    let mut command = Command::new(setup);
    command.args(["--command", what]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = command.spawn()?;
    setup::may_come_to_the_front(&child);
    child.wait_with_output()
}

fn state(setup: &std::path::Path) -> Option<Stands> {
    let said = ask(setup, "state").inspect_err(|error| log::warn!("the command coy: {error}")).ok()?;
    let stands = Stands::read(&String::from_utf8_lossy(&said.stdout));
    if stands.is_none() {
        log::warn!("the command coy: the setup ended with {}: {}", said.status, String::from_utf8_lossy(&said.stderr).trim());
    }
    stands
}

fn change(setup: &std::path::Path, on: bool) -> Changed {
    /// The person has said no to the question for an administrator's rights.
    const NO: i32 = 3;
    let error = match ask(setup, if on { "on" } else { "off" }) {
        Ok(done) if done.status.success() || done.status.code() == Some(NO) => None,
        Ok(done) => Some(String::from_utf8_lossy(&done.stderr).trim().to_owned()),
        Err(error) => Some(error.to_string()),
    };
    (state(setup), error.inspect(|error| log::warn!("the command coy: {error}")))
}

impl Render for TerminalCommand {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let can = self.works.is_none() && matches!(self.stands, Some(Stands::On | Stands::Off));
        let switch = Switch::new("terminal-command").checked(self.stands == Some(Stands::On)).disabled(!can);
        let switch = switch.on_click(cx.listener(|this, on: &bool, _, cx| this.switch(*on, cx)));
        let row = widgets::setting(t(cx, TITLE), self.help(cx), switch, true, &app);
        let error = self.error.clone().map(|detail| {
            let detail = Some(detail).filter(|detail| !detail.is_empty());
            widgets::error_notice(t(cx, settings_words::THE_SETTING_COULD_NOT_BE_SAVED), detail, &app)
        });
        gpui_kit::component::v_flex().w_full().gap(px(8.)).children(error).child(widgets::group(t(cx, "Terminal"), None, vec![row], &app))
    }
}

#[cfg(test)]
mod tests {
    use super::{FROM_NOW_ON, NOT_IN_PATH, TAKEN, TITLE};
    use crate::strings::tests::untranslated;

    #[test]
    fn the_words_are_in_the_catalogs() {
        assert_eq!(untranslated([TITLE, TAKEN, FROM_NOW_ON, NOT_IN_PATH]), [""; 0]);
    }

    /// The program that stands for the setup is written by another one: one that this program had open for writing could not be started while
    /// another test starts a program.
    #[cfg(target_os = "linux")]
    #[test]
    #[allow(clippy::disallowed_methods, reason = "a test may wait")]
    fn the_setup_answers_and_changes_it() {
        use super::{Stands, change, state};
        let folder = tempfile::tempdir().unwrap();
        let (text, setup) = (folder.path().join("text"), folder.path().join("coy-setup"));
        let script = "#!/bin/sh\ncd \"$(dirname \"$0\")\" || exit 1\n[ \"$1\" = --command ] || exit 2\ncase \"$2\" in\nstate) cat now ;;\non) [ -e refused ] && exit 3\n\
                      [ -e broken ] && { echo 'coy-setup: no' >&2; exit 14; }\necho on > now ;;\noff) echo off > now ;;\nesac\n";
        std::fs::write(&text, script).unwrap();
        assert!(std::process::Command::new("install").args(["-m", "755"]).args([&text, &setup]).status().unwrap().success());
        let has = |name: &str, is: &str| std::fs::write(folder.path().join(name), is).unwrap();
        assert_eq!(state(&setup), None, "it says nothing");
        has("now", "taken\n");
        assert_eq!(state(&setup), Some(Stands::Taken));
        assert_eq!(change(&setup, false), (Some(Stands::Off), None));
        assert_eq!(change(&setup, true), (Some(Stands::On), None));
        assert_eq!(change(&setup, false), (Some(Stands::Off), None));
        has("refused", "");
        assert_eq!(change(&setup, true), (Some(Stands::Off), None), "whoever says no has done nothing wrong");
        std::fs::remove_file(folder.path().join("refused")).unwrap();
        has("broken", "");
        assert_eq!(change(&setup, true), (Some(Stands::Off), Some("coy-setup: no".into())));
        assert_eq!(state(&folder.path().join("nothing")), None);
    }
}
