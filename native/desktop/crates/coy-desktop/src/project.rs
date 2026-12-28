//! Where a task works: in the folder of a project, or in none. What a new task starts in until the person picks something else,
//! the projects that were worked in, and the button over the message field that offers them (composer-support.tsx
//! `projectContextChoice`).

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use coy_presentation::listing::folder_of;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Side, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_protocol::ThreadSummary;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::composer::{Composer, ComposerEvent};
use crate::palette::{Line, Pick};
use crate::strings::t;
use crate::theme::AppTheme;

/// Where a task works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Folder(String),
    /// In no project: the core has a folder of its own for these.
    NoProject,
}

impl Place {
    pub fn of(session: &ThreadSummary) -> Place {
        folder_of(session).map_or(Place::NoProject, |folder| Place::Folder(folder.to_owned()))
    }

    pub fn folder(&self) -> Option<&str> {
        match self {
            Place::Folder(folder) => Some(folder),
            Place::NoProject => None,
        }
    }
}

/// The folder's own name; the root of a drive has only its path.
pub fn name(folder: &str) -> String {
    Path::new(folder).file_name().map_or_else(|| folder.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// The folder that `folder` lies in, `~` for the person's own.
pub(crate) fn parent(folder: &str, home: Option<&Path>) -> Option<String> {
    let parent = Path::new(folder).parent()?;
    match home.and_then(|home| parent.strip_prefix(home).ok()) {
        Some(below) if below.as_os_str().is_empty() => Some("~".to_owned()),
        Some(below) => Some(format!("~/{}", below.display())),
        None => Some(parent.display().to_string()),
    }
}

/// Two ways to write one folder are one project. Windows takes both slashes and does not tell capitals from small letters.
pub(crate) fn identity(folder: &str, windows: bool) -> String {
    let folder = if windows { folder.replace('/', "\\").to_lowercase() } else { folder.to_owned() };
    let trimmed = folder.trim_end_matches(if windows { '\\' } else { '/' });
    if trimmed.is_empty() { folder } else { trimmed.to_owned() }
}

fn same(one: &str, other: &str) -> bool {
    // The list asks this of every session each time it is drawn, and nearly always they are written alike.
    one == other || identity(one, cfg!(windows)) == identity(other, cfg!(windows))
}

/// The folder the app was started in, when it is one to work in, as a terminal's is.
pub fn started_in() -> Option<Place> {
    let folder = std::env::current_dir().ok()?;
    let program = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    let system = std::env::var_os("SystemRoot").map(PathBuf::from);
    let installed = crate::updates::start::here().and_then(|here| here.home.as_ref()).map(|home| home.root().to_owned());
    let taken = chosen(&folder, installed.or(program).as_deref(), std::env::home_dir().as_deref(), system.as_deref());
    taken.then(|| Place::Folder(folder.display().to_string()))
}

/// A launcher starts a program in its own folder (for an installed Coy that is the one with all its versions, where the starter lies), the home folder, the root of a drive or the system's folder. The person chose
/// none of these, and a task must not write into the first or the last.
#[allow(clippy::disallowed_methods, reason = "asked once, before the first window")]
fn chosen(folder: &Path, program: Option<&Path>, home: Option<&Path>, system: Option<&Path>) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let folder = real(folder);
    let within = |outer: Option<&Path>| outer.is_some_and(|outer| folder.starts_with(real(outer)));
    folder.parent().is_some() && home.map(real).as_ref() != Some(&folder) && !within(program) && !within(system)
}

/// For how long a new task waits for a folder to answer.
pub const PATIENCE: Duration = Duration::from_secs(2);

/// What the folders have answered to the question whether they are there. One on a network, or on a disk that has to spin up first,
/// can take long to say so, or never does: nothing here waits for it for longer than [`PATIENCE`], and it is not taken for gone.
#[derive(Default)]
pub struct Folders {
    /// The last answer of each.
    there: HashMap<String, bool>,
    /// Those that owe an answer, and since when.
    asked: HashMap<String, Instant>,
}

impl Folders {
    /// Notes that these are asked `now` and says which there are to ask: one that still owes an answer is not asked again.
    pub fn ask(&mut self, folders: impl IntoIterator<Item = String>, now: Instant) -> Vec<String> {
        let new = |folder: &String| match self.asked.entry(identity(folder, cfg!(windows))) {
            Entry::Vacant(entry) => {
                entry.insert(now);
                true
            }
            Entry::Occupied(_) => false,
        };
        folders.into_iter().filter(new).collect()
    }

    pub fn answer(&mut self, folder: &str, there: bool) {
        let folder = identity(folder, cfg!(windows));
        self.asked.remove(&folder);
        self.there.insert(folder, there);
    }

    /// Whether it has said that it is not there.
    pub fn gone(&self, folder: &str) -> bool {
        self.there.get(&identity(folder, cfg!(windows))) == Some(&false)
    }

    /// Whether it may still answer in time.
    pub fn awaited(&self, folder: &str, now: Instant) -> bool {
        self.asked.get(&identity(folder, cfg!(windows))).is_some_and(|since| now.duration_since(*since) < PATIENCE)
    }

    /// Whether a new task can work there without being told to; `None` when that is not known yet. One that does not answer in time
    /// can: the person sees its name before they send, and in another place the task would do its work on the wrong files.
    fn holds(&self, folder: &str, now: Instant) -> Option<bool> {
        let folder = identity(folder, cfg!(windows));
        let there = self.there.get(&folder).copied();
        match self.asked.get(&folder) {
            Some(since) if now.duration_since(*since) < PATIENCE => there,
            Some(_) => Some(there != Some(false)),
            None => Some(there == Some(true)),
        }
    }
}

/// Asks the folders whether they are there, in their order, and gives each answer as it comes. The question can hold its thread
/// for a minute, so each has one of its own, and the next question waits for an answer only a moment.
#[allow(clippy::disallowed_methods, reason = "each question has a thread of its own")]
pub fn look(folders: Vec<String>) -> UnboundedReceiver<(String, bool)> {
    look_with(folders, |folder| Path::new(folder).is_dir())
}

#[allow(clippy::disallowed_methods, reason = "a thread of its own waits")]
fn look_with(folders: Vec<String>, there: impl Fn(&str) -> bool + Clone + Send + 'static) -> UnboundedReceiver<(String, bool)> {
    let (tell, answers) = unbounded_channel();
    if !folders.is_empty() {
        std::thread::spawn(move || {
            for folder in folders {
                let (tell, there) = (tell.clone(), there.clone());
                let (done, answered) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let answer = there(&folder);
                    let _ = (tell.send((folder, answer)), done.send(()));
                });
                let _ = answered.recv_timeout(Duration::from_millis(20));
            }
        });
    }
    answers
}

/// Where the person's newest session worked, passing over folders that are gone; `None` while one that comes first may still answer.
/// What a schedule or a bot started says nothing about where the person works.
pub fn last_used<'a>(newest_first: impl IntoIterator<Item = &'a ThreadSummary>, folders: &Folders, now: Instant) -> Option<Place> {
    let own = newest_first.into_iter().filter(|session| session.source_type.is_none() && session.agent_home.is_none());
    for place in own.map(Place::of) {
        match place.folder().map_or(Some(true), |folder| folders.holds(folder, now)) {
            Some(true) => return Some(place),
            Some(false) => {}
            None => return None,
        }
    }
    Some(Place::NoProject)
}

/// Where a new task shall work.
pub struct Chosen {
    /// `None` until the sessions say where the last one did.
    pub place: Option<Place>,
    /// The person picked it for this very task: no other place is put in its stead.
    by_hand: bool,
}

/// What becomes of the first prompt of a new task.
#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    /// It is not known yet where the task works, or whether that is still there.
    Wait,
    Go,
    /// This folder is gone.
    Gone(String),
}

impl Chosen {
    /// What a new task has from the start.
    pub fn default(place: Option<Place>) -> Chosen {
        Chosen { place, by_hand: false }
    }

    pub fn by_hand(place: Place) -> Chosen {
        Chosen { place: Some(place), by_hand: true }
    }

    fn gone(&self, folders: &Folders) -> Option<&str> {
        self.place.as_ref().and_then(Place::folder).filter(|folder| folders.gone(folder))
    }

    /// Takes the default place where the task has none yet, or had an earlier default that is gone.
    pub fn follow(&mut self, default: Option<&Place>, folders: &Folders) {
        if self.place.is_none() || (!self.by_hand && self.gone(folders).is_some()) {
            self.place = default.cloned();
        }
    }

    pub fn start(&self, folders: &Folders, now: Instant) -> Start {
        match &self.place {
            None => Start::Wait,
            Some(Place::Folder(folder)) if folders.awaited(folder, now) => Start::Wait,
            Some(_) => self.gone(folders).map_or(Start::Go, |folder| Start::Gone(folder.to_owned())),
        }
    }
}

/// The folders of the sessions' projects, each once, in the sessions' order.
pub fn folders<'a>(sessions: impl IntoIterator<Item = &'a ThreadSummary>) -> impl Iterator<Item = &'a str> {
    let mut seen = HashSet::new();
    sessions.into_iter().filter_map(folder_of).filter(move |folder| seen.insert(identity(folder, cfg!(windows))))
}

/// Whether the sessions work in different places, so that a list of them has to say which works where.
pub fn differ<'a>(sessions: impl IntoIterator<Item = &'a ThreadSummary>) -> bool {
    let mut places = sessions.into_iter().map(folder_of);
    let Some(first) = places.next() else { return false };
    places.any(|place| match (first, place) {
        (Some(first), Some(place)) => !same(first, place),
        (first, place) => first != place,
    })
}

/// The projects the menu lists.
const OFFERED: usize = 8;

/// The projects that were worked in, without those that are gone, the last one first.
pub fn all<'a>(newest_first: impl IntoIterator<Item = &'a ThreadSummary>, known: &Folders) -> impl Iterator<Item = String> {
    folders(newest_first).filter(|folder| !known.gone(folder)).map(str::to_owned)
}

/// The projects last worked in.
pub fn recent<'a>(newest_first: impl IntoIterator<Item = &'a ThreadSummary>, known: &Folders) -> Vec<String> {
    all(newest_first, known).take(OFFERED).collect()
}

/// What the menu lists: the recent projects, and before them the chosen folder when it is none of these.
fn offered(place: Option<&Place>, recent: &[String]) -> Vec<String> {
    let new = place.and_then(Place::folder).filter(|folder| !recent.iter().any(|known| same(known, folder)));
    new.map(str::to_owned).into_iter().chain(recent.iter().cloned()).collect()
}

/// The same choice as lines of the list over the message field, for a new task.
pub fn lines(place: Option<&Place>, recent: &[String], cx: &App) -> Vec<Line> {
    let home = std::env::home_dir().filter(|_| cfg!(not(windows)));
    let line = |pick, icon: IconName, name: SharedString, about| Line {
        pick,
        heading: None,
        icon: Some(Icon::new(icon)),
        faint: 0..0,
        matched: 0..0,
        name,
        about,
        chip: None,
    };
    let folders = offered(place, recent).into_iter().map(|folder| {
        let (name, parent) = (SharedString::from(name(&folder)), parent(&folder, home.as_deref()).map(SharedString::from));
        line(Pick::Place(Place::Folder(folder)), IconName::Folder, name, parent)
    });
    let none = line(Pick::Place(Place::NoProject), IconName::Minus, t(cx, "No project"), None);
    let other = line(Pick::Folder, IconName::FolderOpen, t(cx, "Choose a folder…"), None);
    folders.chain([none, other]).collect()
}

/// The button over the message field: the project of the task, and for a new one the menu that changes it.
pub fn chip(composer: &Entity<Composer>, place: Option<&Place>, recent: &Rc<Vec<String>>, draft: bool, app: &AppTheme, cx: &App) -> AnyElement {
    let folder = place.and_then(Place::folder).map(str::to_owned);
    let words = match (place, &folder) {
        (_, Some(folder)) => SharedString::from(name(folder)),
        (Some(_), None) => t(cx, "No project"),
        // The sessions are not read yet, and with them where the last one worked.
        (None, None) => t(cx, "Project"),
    };
    let words = named(words, app);
    if !draft {
        return h_flex()
            .id("project-chip")
            .h(px(28.))
            .max_w(px(280.))
            .px(px(8.))
            .child(words)
            .when_some(folder, |chip, folder| chip.tooltip(move |window, cx| Tooltip::new(folder.clone()).build(window, cx)))
            .into_any_element();
    }
    let (composer, place, recent) = (composer.downgrade(), place.cloned(), recent.clone());
    Button::new("project-chip")
        .ghost()
        .h(px(28.))
        .max_w(px(280.))
        .px(px(8.))
        .tooltip(folder.map_or_else(|| t(cx, "Select project"), SharedString::from))
        .child(words.child(Icon::new(IconName::ChevronDown).size(px(14.)).flex_none()))
        .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, cx| {
            let none = PopupMenuItem::new(t(cx, "No project")).checked(place == Some(Place::NoProject));
            let none = none.on_click(tells(&composer, || ComposerEvent::Place(Place::NoProject)));
            let picks = composer.clone();
            let menu = with_projects(menu.check_side(Side::Right).item(none), place.as_ref(), &recent, move |folder, _, cx| {
                let _ = picks.update(cx, |_, cx| cx.emit(ComposerEvent::Place(Place::Folder(folder))));
            });
            menu.separator().item(PopupMenuItem::new(t(cx, "Choose a folder…")).on_click(tells(&composer, || ComposerEvent::PickFolder)))
        })
        .into_any_element()
}

/// The name of a project behind the sign of a folder.
fn named(name: SharedString, app: &AppTheme) -> Div {
    let line = h_flex().min_w_0().gap(px(4.)).text_size(app.font_ui).text_color(app.text);
    line.child(Icon::new(IconName::Folder).size(px(14.)).flex_none().text_color(app.icon_muted)).child(div().min_w_0().truncate().child(name))
}

/// Adds a line for each project, with a tick at the one that is chosen.
fn with_projects(menu: PopupMenu, place: Option<&Place>, known: &[String], pick: impl Fn(String, &mut Window, &mut App) + Clone + 'static) -> PopupMenu {
    // Windows has no short word for the home folder.
    let home = std::env::home_dir().filter(|_| cfg!(not(windows)));
    offered(place, known).into_iter().fold(menu, |menu, folder| {
        let (name, parent) = (SharedString::from(name(&folder)), parent(&folder, home.as_deref()).map(SharedString::from));
        let chosen = place.and_then(Place::folder).is_some_and(|place| same(place, &folder));
        let line = PopupMenuItem::element(move |_, cx| project_line(name.clone(), parent.clone(), AppTheme::global(cx)));
        let (line, pick) = (line.accessibility_label(folder.clone()).checked(chosen), pick.clone());
        menu.item(line.on_click(move |_, window, cx| pick(folder.clone(), window, cx)))
    })
}

/// The same button for a page that shows something of one project. All that are `known` are offered.
pub fn chooser(
    id: &'static str,
    chosen: &str,
    known: &Rc<Vec<String>>,
    app: &AppTheme,
    pick: impl Fn(String, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let (place, known) = (Place::Folder(chosen.to_owned()), known.clone());
    Button::new(id)
        .ghost()
        .h(px(28.))
        .max_w(px(280.))
        .px(px(8.))
        .tooltip(SharedString::from(chosen.to_owned()))
        .child(named(name(chosen).into(), app).child(Icon::new(IconName::ChevronDown).size(px(14.)).flex_none()))
        .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
            with_projects(menu.check_side(Side::Right).scrollable(true), Some(&place), &known, pick.clone())
        })
        .into_any_element()
}

/// Has the composer tell the window what was chosen.
fn tells(composer: &WeakEntity<Composer>, event: impl Fn() -> ComposerEvent + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let composer = composer.clone();
    move |_, _, cx| {
        let _ = composer.update(cx, |_, cx| cx.emit(event()));
    }
}

/// A project in the menu: its name, and where it lies, which tells two of one name apart. The end of that says more than its
/// beginning.
fn project_line(name: SharedString, parent: Option<SharedString>, app: &AppTheme) -> Div {
    let lies = |parent| div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_start().text_color(app.text_muted).child(parent);
    h_flex().w(px(300.)).gap(px(16.)).justify_between().child(div().max_w(px(180.)).flex_none().truncate().child(name)).children(parent.map(lies))
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    // Not `super::*`: the Kit's glob brings GPUI's own `test` attribute, which would shadow Rust's.
    use std::fs::create_dir_all;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant};

    use mixdog_protocol::ThreadSummary;
    use serde_json::{Value, json};

    use super::{
        Chosen, Folders, OFFERED, PATIENCE, Place, Start, chosen, differ, folders, identity, last_used, look, look_with, name, offered, parent, recent,
    };

    fn temporary(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("coy-project-{name}-{}", std::process::id()));
        for folder in ["home/work", "home/app/core", "windows/System32"] {
            create_dir_all(root.join(folder)).unwrap();
        }
        root
    }

    fn session(project: Option<&str>, more: Value) -> ThreadSummary {
        let mut value = json!({"id":"t","title":"t","preview":"","updatedAt":1,"messageCount":0,"cwd":"/tasks","projectPath":project});
        value["classification"] = json!(if project.is_some() { "project" } else { "task" });
        for (key, field) in more.as_object().into_iter().flatten() {
            value[key] = field.clone();
        }
        serde_json::from_value(value).unwrap()
    }

    fn folder(folder: &str) -> Place {
        Place::Folder(folder.to_owned())
    }

    /// Folders that have all answered.
    fn known(answers: &[(&str, bool)]) -> Folders {
        let mut folders = Folders::default();
        for (folder, there) in answers {
            folders.answer(folder, *there);
        }
        folders
    }

    #[test]
    fn a_folder_that_a_launcher_starts_programs_in_is_not_taken() {
        let root = temporary("started");
        let (home, program, system) = (root.join("home"), root.join("home/app"), root.join("windows"));
        let taken = |folder: &Path| chosen(folder, Some(&program), Some(&home), Some(&system));
        assert!(taken(&home.join("work")), "a terminal's folder");
        assert!(!taken(&program) && !taken(&program.join("core")), "the program's own");
        assert!(!taken(&home) && !taken(&home.join("work/..")), "the home folder, however it is written");
        assert!(!taken(&system.join("System32")));
        assert!(!taken(root.ancestors().last().unwrap()), "the root");
        assert!(chosen(&home, None, None, None), "nothing is known of the others");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_session_works_in_its_project_or_in_none() {
        assert_eq!(Place::of(&session(Some("/w/app"), json!({}))), folder("/w/app"));
        assert_eq!(Place::of(&session(None, json!({}))), Place::NoProject, "the core's own folder is not one of the person's");
        assert_eq!(Place::of(&session(None, json!({ "classification": {}, "cwd": "/w/cli" }))), folder("/w/cli"), "another client's session");
        assert_eq!(Place::of(&session(None, json!({ "classification": {}, "cwd": "" }))), Place::NoProject);
    }

    #[test]
    fn a_new_task_goes_on_where_the_person_last_worked() {
        let folders = known(&[("/w/gone", false), ("/w/app", true)]);
        let last = |sessions: &[ThreadSummary]| last_used(sessions, &folders, Instant::now()).unwrap();
        let app = session(Some("/w/app"), json!({}));
        assert_eq!(last(&[session(Some("/w/gone"), json!({})), app.clone()]), folder("/w/app"), "a folder that is gone is passed over");
        assert_eq!(last(&[session(None, json!({})), app.clone()]), Place::NoProject, "no project was a choice as well");
        let others = [json!({ "sourceType": "schedule" }), json!({ "agentHome": "bot" })].map(|more| session(None, more));
        assert_eq!(last(&[others[0].clone(), others[1].clone(), app]), folder("/w/app"), "the person did not start these");
        assert_eq!(last(&[]), Place::NoProject);
    }

    #[test]
    fn only_a_newer_folder_that_does_not_answer_is_waited_for_and_not_for_long() {
        let sessions = ["/w/new", "/share/old", "/w/oldest"].map(|path| session(Some(path), json!({})));
        let (mut known, asked) = (Folders::default(), Instant::now());
        let names = || sessions.iter().map(|session| session.project_path.clone().unwrap());
        assert_eq!(known.ask(names(), asked), ["/w/new", "/share/old", "/w/oldest"]);
        let last = |sessions: &[ThreadSummary], known: &Folders, later: Duration| last_used(sessions, known, asked + later);
        assert_eq!(last(&sessions, &known, Duration::ZERO), None, "nothing is known, and that is not no project");
        known.answer("/w/new", true);
        assert_eq!(last(&sessions, &known, Duration::ZERO), Some(folder("/w/new")), "an older session's folder is not waited for");

        known.answer("/w/oldest", true);
        let (older, almost) = (&sessions[1..], PATIENCE - Duration::from_millis(1));
        assert_eq!(last(older, &known, almost), None, "it may still answer");
        assert_eq!(last(older, &known, PATIENCE), Some(folder("/share/old")), "a disk that is still asleep keeps its project");
        assert_eq!(recent(older, &known), ["/share/old", "/w/oldest"], "it is not gone for that");
        assert_eq!(known.ask(names(), asked + PATIENCE), ["/w/new", "/w/oldest"], "nor asked twice at once");
        known.answer("/share/old", false);
        assert_eq!(recent(older, &known), ["/w/oldest"]);
        assert_eq!(last(older, &known, PATIENCE), Some(folder("/w/oldest")), "what was known of it holds while it is asked anew");
    }

    #[test]
    fn a_default_that_is_gone_is_replaced_and_a_picked_folder_is_not() {
        let (gone, other) = (folder("/w/gone"), folder("/w/app"));
        let folders = known(&[("/w/gone", false), ("/w/app", true)]);
        let after = |mut chosen: Chosen, default: Option<&Place>| {
            chosen.follow(default, &folders);
            chosen.place
        };
        assert_eq!(after(Chosen::default(None), Some(&other)), Some(other.clone()));
        assert_eq!(after(Chosen::default(Some(gone.clone())), Some(&other)), Some(other.clone()));
        assert_eq!(after(Chosen::default(Some(gone.clone())), None), None, "the next one is not known yet");
        assert_eq!(after(Chosen::by_hand(gone.clone()), Some(&other)), Some(gone));
        for kept in [other, Place::NoProject, folder("/w/silent")] {
            assert_eq!(after(Chosen::default(Some(kept.clone())), Some(&folder("/w/default"))), Some(kept));
        }
    }

    #[test]
    fn a_first_prompt_waits_for_its_place_and_does_not_go_to_a_folder_that_is_gone() {
        let (mut known, asked) = (known(&[("/w/gone", false), ("/w/app", true)]), Instant::now());
        let start = |chosen: &Chosen, known: &Folders, later| chosen.start(known, asked + later);
        assert_eq!(start(&Chosen::default(None), &known, PATIENCE * 9), Start::Wait, "never as a task without a project");
        assert_eq!(start(&Chosen::by_hand(Place::NoProject), &known, Duration::ZERO), Start::Go);
        assert_eq!(start(&Chosen::by_hand(folder("/w/gone")), &known, Duration::ZERO), Start::Gone("/w/gone".into()));
        let app = Chosen::default(Some(folder("/w/app")));
        assert_eq!(start(&app, &known, Duration::ZERO), Start::Go);
        // It is looked at again when the prompt is sent.
        known.ask(["/w/app".to_owned()], asked);
        assert_eq!(start(&app, &known, Duration::ZERO), Start::Wait);
        assert_eq!(start(&app, &known, PATIENCE), Start::Go, "the person chose it, and it is not known to be gone");
        known.answer("/w/app", false);
        assert_eq!(start(&app, &known, Duration::ZERO), Start::Gone("/w/app".into()));
    }

    #[test]
    fn the_menu_has_each_recent_project_once_and_the_chosen_folder() {
        let sessions = ["/w/b", "/w/a", "/w/gone", "/w/b/", "/w/c"].map(|path| session(Some(path), json!({})));
        let sessions = [&[session(None, json!({}))], &sessions[..]].concat();
        let recent = recent(&sessions, &known(&[("/w/gone/", false), ("/w/a", true)]));
        assert_eq!(recent, ["/w/b", "/w/a", "/w/c"]);
        assert_eq!(offered(Some(&folder("/w/a/")), &recent), recent, "a folder that is among them keeps its line");
        assert_eq!(offered(Some(&folder("/new")), &recent), ["/new", "/w/b", "/w/a", "/w/c"]);
        assert_eq!((offered(Some(&Place::NoProject), &recent), offered(None, &recent)), (recent.clone(), recent.clone()));
        let many: Vec<_> = (0..30).map(|n| session(Some(&format!("/w/{n}")), json!({}))).collect();
        assert_eq!(super::recent(&many, &Folders::default()).len(), OFFERED);
        assert_eq!(folders(&many).count(), 30);
    }

    #[test]
    fn a_list_names_the_projects_only_when_there_is_more_than_one_place() {
        let (a, b, none) = (session(Some("/w/a"), json!({})), session(Some("/w/b"), json!({})), session(None, json!({})));
        assert!(!differ(&[]) && !differ([&a, &a]) && !differ([&none, &none]));
        assert!(differ([&a, &b]) && differ([&a, &none]) && differ([&none, &a]));
        assert!(!differ([&a, &session(Some("/w/a/"), json!({}))]));
    }

    #[test]
    fn a_folder_has_a_name_and_a_place_it_lies_in() {
        assert_eq!((name("/w/내 프로젝트"), name("/")), ("내 프로젝트".into(), "/".into()));
        let home = Some(Path::new("/home/me"));
        let lies = |folder| parent(folder, home);
        assert_eq!((lies("/home/me/app"), lies("/home/me/work/app")), (Some("~".into()), Some("~/work".into())));
        assert_eq!((lies("/srv/app"), lies("/home/me2/app"), lies("/")), (Some("/srv".into()), Some("/home/me2".into()), None));
        assert_eq!(parent("/home/me/app", None), Some("/home/me".into()));
        assert_eq!(identity("c:/Work/App/", true), identity("C:\\work\\app", true));
        assert_ne!(identity("/w/App", false), identity("/w/app", false));
        assert_eq!((identity("/w/app/", false), identity("/", false)), ("/w/app".into(), "/".into()));
    }

    #[test]
    fn a_folder_says_whether_it_is_there_and_holds_up_no_other() {
        let root = temporary("there");
        let [work, none] = ["home/work", "home/none"].map(|path| root.join(path).display().to_string());
        let mut answers = look(vec![work.clone(), none.clone()]);
        let mut two = [answers.blocking_recv().unwrap(), answers.blocking_recv().unwrap()];
        two.sort();
        assert_eq!(two, [(none, false), (work, true)]);
        assert_eq!(answers.blocking_recv(), None);
        assert_eq!(look(Vec::new()).blocking_recv(), None);
        std::fs::remove_dir_all(root).unwrap();

        let share = Arc::new(Barrier::new(2));
        let silent = share.clone();
        let slow = move |folder: &str| {
            if folder == "/share" {
                silent.wait();
            }
            true
        };
        let mut answers = look_with(vec!["/share".into(), "/w/app".into()], slow);
        assert_eq!(answers.blocking_recv().unwrap().0, "/w/app", "the share has not answered yet");
        share.wait();
        assert_eq!(answers.blocking_recv().unwrap().0, "/share");
    }
}
