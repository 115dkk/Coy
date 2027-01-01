//! Settings, Commands, Running commands: the shell that agents run commands with. The core takes one by itself, or the one that the person has
//! named. It writes down whatever it is told, so a program is tried here first, and one that does not work leaves the choice as it was.
//!
//! The core goes by the choice on Windows alone, and there takes a PowerShell or the bash that Coy brings along (docs/adr/0054). Elsewhere it
//! always runs the bash that it finds (`chosen_shell` in the core's `shell_choice.rs`), and so there is no such group there.

use coy_presentation::settings::words as settings_words;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use coy_i18n::Arg;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{IndexPath, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::ClientError;
use mixdog_app_server_client::engine::Client;
use serde_json::{Value, json};

use crate::account::error_text;
use crate::connection::Core;
use crate::extensions::{call, title};
use crate::prompt_cache::is_missing;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

// The core's own source, so that what the page says was found is what the core takes.
#[allow(dead_code, clippy::disallowed_methods, reason = "the core's file, of which the app needs a part")]
#[path = "../../../../core/crates/mixdog-app-server-daemon/src/shell_name.rs"]
mod finder;

use coy_presentation::settings::shell::*;

const UNREAD: &str = "Couldn't load settings.";
const NO_PATH: &str = "Enter the path of the program.";
const NOT_THERE: &str = "There is no program at this path.";
const FOLDER: &str = "This is a folder. Enter the path of the program in it.";
const CANNOT_RUN: &str = "This file cannot be run as a program.";
const NO_SHELL: &str = "This program does not run commands.";
const ONLY_POWERSHELL: &str = "Enter the path of pwsh.exe or powershell.exe. For Bash, choose Coy's Bash in the list.";

/// How long a shell may take to run nothing. An old computer needs seconds for its first PowerShell.
const LONGEST: Duration = Duration::from_secs(20);

/// For a trial by hand on another system: the paths to list, parted by `;`.
fn trial() -> Option<String> {
    cfg!(debug_assertions).then(|| std::env::var("COY_TRIAL_SHELL").ok()).flatten()
}

/// Whether the core goes by the choice on this computer.
pub fn is_offered() -> bool {
    cfg!(windows) || trial().is_some()
}

/// The file name of a program without its ending, for either separator.
fn stem(program: &str) -> String {
    let name = program.rsplit(['\\', '/']).next().unwrap_or(program).to_lowercase();
    name.strip_suffix(".exe").map(str::to_owned).unwrap_or(name)
}

fn is_powershell(program: &str) -> bool {
    ["powershell", "pwsh"].contains(&stem(program).as_str())
}

/// The program as the core reads it, without the quotes that a path is copied with.
fn unquoted(typed: &str) -> &str {
    let typed = typed.trim();
    let inside = typed.strip_prefix(['"', '\'']).and_then(|rest| rest.strip_suffix(['"', '\'']));
    inside.unwrap_or(typed).trim()
}

/// Why agents could not run commands with `program`; `None` when they can. It is run once, and does nothing.
#[allow(clippy::disallowed_methods, reason = "runs on a thread beside the window")]
fn refusal(program: &str, windows: bool) -> Option<&'static str> {
    if program.is_empty() {
        return Some(NO_PATH);
    }
    if windows && !is_powershell(program) {
        return Some(ONLY_POWERSHELL);
    }
    if Path::new(program).is_dir() {
        return Some(FOLDER);
    }
    let nothing: &[&str] = if is_powershell(program) { &["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", "exit 0"] } else { &["-c", "exit 0"] };
    let mut command = Command::new(program);
    command.args(nothing).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // A console program started from the desktop opens no console window of its own.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(NOT_THERE),
        Err(_) => return Some(CANNOT_RUN),
    };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return (!status.success()).then_some(NO_SHELL),
            Ok(None) if started.elapsed() < LONGEST => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Some(NO_SHELL);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    Automatic,
    /// The bash that Coy brings along.
    Coys,
    /// One that was found, by its path.
    Found(String),
    Own,
}

/// One of the list: its name, and what there is to know about it.
#[derive(Clone, PartialEq)]
struct Item {
    choice: Choice,
    name: SharedString,
    about: Option<SharedString>,
    /// Where it lies, if another one has the same name.
    place: Option<SharedString>,
}

impl SelectItem for Item {
    type Value = Choice;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let app = AppTheme::global(cx);
        let about = self.about.clone().map(|about| widgets::muted(about, app).w_full().whitespace_normal());
        let place = self.place.clone().map(|place| widgets::muted(place, app).truncate());
        v_flex().w_full().min_w_0().py(px(4.)).gap(px(2.)).child(self.name.clone()).children(about).children(place)
    }

    fn value(&self) -> &Self::Value {
        &self.choice
    }
}

/// What the core has written down: the program, empty where it chooses by itself, and the one that a variable names for that case.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Held {
    command: String,
    effective: String,
    /// What is taken where nobody has chosen, if the core says it.
    automatic: String,
    /// This Coy has a bash of its own.
    has_bash: bool,
}

impl Held {
    fn read(answer: &Value) -> Held {
        let text = |key: &str| answer[key].as_str().unwrap_or_default().to_owned();
        let has_bash = answer["coyBashAvailable"] == true || !cfg!(windows) && is_offered();
        Held { command: text("command"), effective: text("effective"), automatic: automatic(answer, &[]).to_owned(), has_bash }
    }

    fn choice(&self, found: &[String]) -> Choice {
        if self.command.is_empty() {
            return Choice::Automatic;
        }
        if self.command == COY_BASH {
            return Choice::Coys;
        }
        let same = found.iter().find(|path| path.eq_ignore_ascii_case(&self.command));
        same.map_or(Choice::Own, |path| Choice::Found(path.clone()))
    }

    /// What agents run commands with now: a path, or the name of Coy's own.
    fn in_use<'a>(&'a self, found: &'a [String]) -> &'a str {
        if self.effective.is_empty() { found.first().map_or("", String::as_str) } else { &self.effective }
    }
}

/// The name of `program`, a path or Coy's own.
fn called(program: &str, cx: &App) -> SharedString {
    if program == COY_BASH { t(cx, COYS_BASH) } else { name_of(program).into() }
}

impl Core {
    async fn shell(client: Arc<Client>) -> Result<Value, ClientError> {
        call(client, "config/getSystemShell", json!({})).await
    }

    /// An empty `program` has the core choose by itself.
    async fn set_shell(client: Arc<Client>, program: String) -> Result<Value, ClientError> {
        call(client, "config/setSystemShell", json!({ "input": { "command": program } })).await
    }
}

pub struct ShellGroup {
    core: Option<Core>,
    /// `None` until it was read, and for a core that has none of this; then there is no group.
    held: Option<Held>,
    found: Vec<String>,
    list: Entity<SelectState<Vec<Item>>>,
    path: Entity<InputState>,
    /// The person names a program, which holds once it was tried.
    entering: bool,
    /// A program is being tried or saved.
    busy: bool,
    refused: Option<&'static str>,
    trouble: Option<(&'static str, SharedString)>,
    /// It came on the screen again since it was read.
    shown: bool,
    asking: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl ShellGroup {
    pub fn new(core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let list = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let path = cx.new(|cx| InputState::new(window, cx));
        let _subscriptions = [
            cx.subscribe_in(&list, window, |this, _, event: &SelectEvent<Vec<Item>>, window, cx| {
                if let SelectEvent::Confirm(Some(choice)) = event {
                    this.choose(choice.clone(), window, cx);
                }
            }),
            cx.subscribe_in(&path, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.enter(window, cx);
                }
            }),
        ];
        ShellGroup {
            core,
            held: None,
            found: Vec::new(),
            list,
            path,
            entering: false,
            busy: false,
            refused: None,
            trouble: None,
            shown: true,
            asking: None,
            _subscriptions,
        }
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        (self.asking, self.busy) = (None, false);
        self.read_again(cx);
    }

    /// Has it read anew when it is drawn.
    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        self.shown = true;
        cx.notify();
    }

    /// The page comes on the screen again. What went wrong was seen.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            (self.refused, self.trouble, self.entering) = (None, None, false);
        }
        self.read_again(cx);
    }

    #[allow(clippy::disallowed_methods, reason = "looks on a thread beside the window")]
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What is being saved ends with what holds, too.
        let Some(core) = self.core.as_ref().filter(|_| !self.busy) else { return };
        let asked = core.spawn(Core::shell(core.client.clone()));
        let looked = cx.background_spawn(async {
            if let Some(paths) = trial().filter(|paths| paths.contains('\\')) {
                return paths.split(';').map(str::to_owned).collect();
            }
            finder::installed(cfg!(windows), std::env::var_os("PATH").as_deref(), &|name| std::env::var(name).ok(), &|path| path.exists())
        });
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let (found, answer) = (looked.await, asked.await);
            let _ = this.update_in(cx, |group, window, cx| {
                group.found = found;
                match answer {
                    Some(Ok(answer)) => {
                        group.trouble.take_if(|(what, _)| *what == UNREAD);
                        group.held = Some(Held::read(&answer));
                    }
                    Some(Err(error)) if is_missing(&error) => group.held = None,
                    Some(Err(error)) => {
                        log::warn!("config/getSystemShell: {error}");
                        group.trouble = Some((UNREAD, error_text(&error).into()));
                    }
                    None => {}
                }
                group.show(window, cx);
            });
        }));
    }

    /// Lists what there is, and marks what holds, or that the person is naming one.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let all: Vec<_> = self.found.iter().map(String::as_str).collect();
        let named = |path: &String| Item {
            choice: Choice::Found(path.clone()),
            name: name_of(path).into(),
            about: about(path).map(|about| t(cx, about)),
            place: place(path, &all).map(|place| place.to_owned().into()),
        };
        let held = self.held.clone().unwrap_or_default();
        let found = Some(&self.found).filter(|found| are_choices(&held.automatic, found.len())).into_iter().flatten().map(named);
        let item = |choice, name: &str, about: Option<SharedString>| Item { choice, name: t(cx, name), about, place: None };
        let by_itself = Some(&held.automatic).filter(|program| !program.is_empty()).or(self.found.first());
        let automatic = item(Choice::Automatic, AUTOMATIC, by_itself.map(|program| called(program, cx)));
        let own = item(Choice::Own, OWN, None);
        let coys = (held.has_bash || held.command == COY_BASH).then(|| item(Choice::Coys, COYS_BASH, Some(t(cx, ITS_TOOLS))));
        let items: Vec<_> = [automatic].into_iter().chain(coys).chain(found).chain([own]).collect();
        let choice = if self.entering { Choice::Own } else { held.choice(&self.found) };
        if choice == Choice::Own && !self.entering && self.path.read(cx).value() != held.command {
            self.path.update(cx, |path, cx| path.set_value(held.command, window, cx));
        }
        let at = items.iter().position(|item| item.choice == choice).map(IndexPath::new);
        self.list.update(cx, |list, cx| {
            list.set_items(items, window, cx);
            list.set_selected_index(at, window, cx);
        });
        cx.notify();
    }

    fn choose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        (self.refused, self.trouble) = (None, None);
        self.entering = choice == Choice::Own;
        match choice {
            Choice::Automatic => self.save(String::new(), window, cx),
            Choice::Coys => self.save(COY_BASH.to_owned(), window, cx),
            Choice::Found(path) => self.save(path, window, cx),
            Choice::Own => {
                self.path.update(cx, |path, cx| path.focus(window, cx));
                cx.notify();
            }
        }
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = unquoted(&self.path.read(cx).value()).to_owned();
        self.entering = true;
        if typed.is_empty() {
            self.refused = Some(NO_PATH);
            return cx.notify();
        }
        self.save(typed, window, cx);
    }

    /// Tries `program` and saves it if it works. There is nothing to try where the core chooses, or has it itself.
    fn save(&mut self, program: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| !self.busy) else { return };
        (self.busy, self.refused, self.trouble) = (true, None, None);
        let tried = (!program.is_empty() && program != COY_BASH).then(|| {
            let program = program.clone();
            cx.background_spawn(async move { refusal(&program, cfg!(windows)) })
        });
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let refused = match tried {
                Some(tried) => tried.await,
                None => None,
            };
            let answer = if refused.is_none() { core.spawn(Core::set_shell(core.client.clone(), program)).await } else { None };
            let _ = this.update_in(cx, |group, window, cx| {
                group.busy = false;
                group.refused = refused;
                match answer {
                    Some(Ok(answer)) => (group.held, group.entering) = (Some(Held::read(&answer)), false),
                    Some(Err(error)) => {
                        log::warn!("config/setSystemShell: {error}");
                        group.trouble = Some((settings_words::THE_SETTING_COULD_NOT_BE_SAVED, error_text(&error).into()));
                    }
                    None => {}
                }
                group.show(window, cx);
            });
        }));
        cx.notify();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |group, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    let Some(program) = paths.first() else { return };
                    group.path.update(cx, |path, cx| path.set_value(program.display().to_string(), window, cx));
                    group.enter(window, cx);
                }
                // A Linux session without a file dialog.
                Ok(Err(error)) => {
                    log::warn!("picking a program failed: {error}");
                    group.trouble = Some(("Folder browsing is unavailable.", error.to_string().into()));
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    fn rows(&self, held: &Held, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let own = self.entering || held.choice(&self.found) == Choice::Own;
        let ready = self.core.is_some() && !self.busy;
        let select =
            Select::new(&self.list).id("command-shell").accessibility_label(t(cx, SHELL)).menu_width(px(440.)).variable_item_height(true).disabled(!ready);
        let select = div().w(px(240.)).max_w_full().child(select);
        let used = held.in_use(&self.found);
        // The list names it, unless Coy has chosen.
        let in_use = held.command.is_empty().then(|| widgets::muted(t_with(cx, IN_USE, &[("path", Arg::Str(&called(used, cx)))]), app));
        let about = about(used).map(|about| widgets::muted(t(cx, about), app));
        // Why one that was found is not taken stands below it, for there is no field then.
        let refused = |here: bool, cx: &App| self.refused.filter(|_| here).map(|why| widgets::muted(t(cx, why), app).text_color(app.danger));
        let when = held.has_bash.then(|| widgets::muted(t(cx, NEW_SESSIONS), app));
        let words = v_flex().flex_1().min_w(px(220.)).gap(px(4.)).child(title(t(cx, SHELL), app)).children(in_use).children(about);
        let words = words.children(when).children(refused(!own, cx));
        let row = h_flex().w_full().flex_wrap().py(px(14.)).gap_x(px(24.)).gap_y(px(8.)).when(own, |row| row.border_b_1().border_color(app.border_muted));
        let mut rows = vec![row.child(words).child(select).into_any_element()];
        if own {
            let button = |id: &'static str, words: &str, does: fn(&mut Self, &mut Window, &mut Context<Self>), cx: &mut Context<Self>| {
                let button = widgets::button(id, t(cx, words), Look::Plain, ready, app);
                button.when(ready, |button| button.on_click(cx.listener(move |this, _, window, cx| does(this, window, cx))))
            };
            let field = div().flex_1().min_w(px(220.)).child(widgets::field(&self.path, app));
            let browse = button("shell-browse", "Browse…", Self::browse, cx);
            let apply = button("shell-apply", if self.busy { "Checking…" } else { "Apply" }, Self::enter, cx);
            let line = h_flex().w_full().flex_wrap().gap(px(8.)).child(field).child(browse).child(apply);
            let below = v_flex().w_full().py(px(14.)).gap(px(8.)).child(title(t(cx, PATH), app)).child(line).children(refused(true, cx));
            rows.push(below.into_any_element());
        }
        rows
    }
}

impl Render for ShellGroup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.shown) {
            self.read(window, cx);
        }
        let app = AppTheme::global(cx).clone();
        let trouble = self.trouble.clone().map(|(what, why)| widgets::error_notice(t(cx, what), Some(why), &app));
        let group = self.held.clone().map(|held| widgets::group(t(cx, GROUP), None, self.rows(&held, &app, cx), &app));
        v_flex().w_full().gap(px(12.)).children(group).children(trouble)
    }
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use super::{
        AUTOMATIC, CANNOT_RUN, COY_BASH, COYS_BASH, Choice, FOLDER, GROUP, Held, IN_USE, ITS_TOOLS, NEW_SESSIONS, NO_PATH, NO_SHELL, NOT_THERE,
        ONLY_POWERSHELL, OWN, PATH, SHELL, UNREAD, about, is_powershell, refusal, unquoted,
    };
    use crate::strings::tests::untranslated;

    #[test]
    fn what_the_core_has_written_down_is_found_in_the_list() {
        let both = ["C:\\Program Files\\PowerShell\\7\\pwsh.exe", "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"].map(str::to_owned);
        let held = |command: &str| Held { command: command.into(), effective: command.into(), automatic: String::new(), has_bash: true };
        assert_eq!((held("").choice(&both), held("").in_use(&both)), (Choice::Automatic, both[0].as_str()));
        assert_eq!(held(&both[1].to_uppercase()).choice(&both), Choice::Found(both[1].clone()));
        assert_eq!(held("D:\\tools\\pwsh.exe").choice(&both), Choice::Own);
        assert_eq!((held(COY_BASH).choice(&both), held(COY_BASH).in_use(&both)), (Choice::Coys, COY_BASH));
        let named = Held { command: String::new(), effective: "pwsh".into(), automatic: "pwsh".into(), has_bash: false };
        assert_eq!((named.choice(&both), named.in_use(&both)), (Choice::Automatic, "pwsh"), "a variable names it");
    }

    #[test]
    fn by_its_path_windows_takes_powershell_alone() {
        for program in ["C:\\Program Files\\Git\\bin\\bash.exe", "cmd.exe", "C:\\Windows\\System32"] {
            assert_eq!(refusal(program, true), Some(ONLY_POWERSHELL), "{program}");
        }
        assert!(is_powershell("D:\\PowerShell\\7\\PWSH.EXE") && is_powershell("powershell"));
    }

    #[test]
    fn a_path_is_read_without_its_quotes() {
        assert_eq!([" \"C:\\a b\\pwsh.exe\" ", "'x'", "/bin/sh", "\""].map(unquoted), ["C:\\a b\\pwsh.exe", "x", "/bin/sh", "\""]);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_does_not_work_is_refused_with_the_reason() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &str, mode: u32| {
            let path = folder.path().join(name);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            path.to_string_lossy().into_owned()
        };
        let plain = file("notes.txt", "notes", 0o644);
        let fails = file("fails", "#!/bin/sh\nexit 3\n", 0o755);
        let refused = |program: &str| refusal(program, false);
        assert_eq!(refused("/bin/sh"), None);
        assert_eq!(refused("sh"), None, "a name is looked up as the core does");
        assert_eq!(refused(""), Some(NO_PATH));
        assert_eq!(refused(&folder.path().join("nowhere").to_string_lossy()), Some(NOT_THERE));
        assert_eq!(refused(&folder.path().to_string_lossy()), Some(FOLDER));
        assert_eq!(refused(&plain), Some(CANNOT_RUN));
        assert_eq!(refused(&fails), Some(NO_SHELL));
    }

    /// The group is there only where the core goes by the choice.
    #[test]
    fn the_core_still_goes_by_the_choice_on_windows_alone() {
        let core = |file: &str| std::fs::read_to_string(format!("{}/../../../core/crates/{file}", env!("CARGO_MANIFEST_DIR")));
        // An archive of the desktop alone is without the core's sources.
        let Ok(choice) = core("mixdog-tools/src/exec/shell_choice.rs") else { return };
        assert!(choice.contains("if !windows {\n        return default_program.to_owned();"), "elsewhere the choice counts now, too: is_offered");
        let settings = core("mixdog-core-config/src/config/settings.rs").unwrap();
        assert!(settings.contains("if stem != \"powershell\" && stem != \"pwsh\""), "Windows takes others now");
        let kind = core("mixdog-tools/src/exec/shell_kind.rs").unwrap();
        assert!(kind.contains(&format!("\"{COY_BASH}\"")), "the core has another name for it");
    }

    #[test]
    fn its_words_are_in_the_catalogs() {
        let words = [GROUP, SHELL, IN_USE, AUTOMATIC, OWN, PATH, NO_PATH, NOT_THERE, FOLDER, CANNOT_RUN, NO_SHELL, ONLY_POWERSHELL];
        let others =
            [COYS_BASH, ITS_TOOLS, NEW_SESSIONS, "Browse…", "Apply", "Checking…", UNREAD, "The setting could not be saved.", "Folder browsing is unavailable."];
        let known = ["pwsh.exe", "powershell.exe"].map(|program| about(program).unwrap());
        assert_eq!(untranslated(words.into_iter().chain(others).chain(known)), [] as [String; 0]);
    }
}
