//! What this process is, among the versions of Coy that lie on this computer: before its window opens, and after it has closed.
//!
//! There is one desktop for each core (docs/adr/0033). While one runs, every other start hands over to it at the gate (`coy-standby`) and ends,
//! whatever version it is. The one that gets in may still find a core of another version, and a core takes only a desktop of its own one. If a
//! task runs there, whose window was closed, this start becomes a desktop of that version. Otherwise the older core is only still there because a
//! phone may connect or because its desktop has ended a moment ago. Then it goes, and nobody is asked.
//!
//! Versions from before the gate do not know it. What they know is the lock in the home that every desktop holds, so it is still held and asked.

#![allow(
    clippy::disallowed_methods,
    reason = "before the first window and after the last one nothing waits for this thread, and a file in the home is a small one"
)]

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use coy_release::{FELL_BACK, Home, Version, version};
use coy_standby::{Door, Entered, Gate, Given, Visit, become_program, programs};
use mixdog_app_server_client::ctl::{CoreStatus, CtlClient};
use mixdog_app_server_client::discovery::runtime_root;
use mixdog_launch::ensure_core::{CoreHost, CoreView, EnsureOptions, SystemHost};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::state::Kind;
use crate::silent;

/// Whoever closes the window sooner has not waited for the core, which has fifteen seconds to come up.
const HASTY: Duration = Duration::from_secs(20);
/// The core that runs answers in a few milliseconds.
const PATIENCE: Duration = Duration::from_secs(2);

/// This Coy.
#[derive(Debug)]
pub struct Here {
    pub kind: Kind,
    pub version: Version,
    pub home: Option<Home>,
    /// The version in whose place the starter has started this one, because it did not start.
    pub fell_back_from: Option<Version>,
    /// It is known how the start went.
    known: AtomicBool,
}

static HERE: OnceLock<Here> = OnceLock::new();

/// Finds out what this process is. `release` is the version that it was built as.
pub fn look_around(release: &str) -> &'static Here {
    HERE.get_or_init(|| {
        let program = std::env::current_exe().ok();
        let around = program.as_deref().and_then(Home::around);
        // As `settings.rs` finds the licences: they lie beside the program in an archive, and nowhere else.
        let unpacked = program.as_deref().and_then(Path::parent).is_some_and(|folder| folder.join("licenses").is_dir());
        let (home, found) = around.unzip();
        let built_as = version(release).unwrap_or(Version::new(0, 0, 0));
        Here {
            kind: kind(home.as_ref(), unpacked),
            version: found.unwrap_or(built_as),
            home,
            fell_back_from: fell_back_from(std::env::args_os().skip(1)),
            known: AtomicBool::new(false),
        }
    })
}

fn kind(home: Option<&Home>, unpacked: bool) -> Kind {
    match home {
        Some(home) if home.is_shared() => Kind::Shared,
        Some(_) => Kind::Installed,
        None if unpacked => Kind::Unpacked,
        None => Kind::NoRelease,
    }
}

/// `None` in a program that has not looked around: the pairing screen, and a test.
pub fn here() -> Option<&'static Here> {
    HERE.get()
}

/// The version that did not start, if the starter has said so among the arguments.
pub fn fell_back_from(mut arguments: impl Iterator<Item = OsString>) -> Option<Version> {
    arguments.find(|argument| argument == FELL_BACK)?;
    version(arguments.next()?.to_str()?)
}

// ── before the window ──

/// This process is the desktop of its core, since that time.
struct In {
    door: Door,
    gate: Gate,
    since: Instant,
}

static IN: Mutex<Option<In>> = Mutex::new(None);

fn inside() -> MutexGuard<'static, Option<In>> {
    IN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes this process the desktop of its core, and gives back the later starts that call from now on. A start that is not needed ends here.
pub fn go_in(here: &Here) -> UnboundedReceiver<Visit> {
    let folder = crate::project::started_in().and_then(|place| place.folder().map(Into::into));
    let given = Given { folder, ..Given::of_this_start() };
    let mut gate = Gate::of(runtime_root(), here.home.clone().map(|home| (home, here.version.clone())));
    if let Some(seconds) = on_trial("COY_TRIAL_STUCK_AFTER") {
        gate.stuck_after = Duration::from_secs(seconds);
    }
    let (to, visits) = unbounded_channel();
    // Once at most: if the other version cannot be started, this one goes on.
    let mut joins = true;
    loop {
        let to = to.clone();
        let door = match gate.enter(&given, move |visit| drop(to.send(visit))) {
            Entered::First(door) => door,
            Entered::HandedOver => std::process::exit(0),
            Entered::Silent(other) => {
                if silent::ask(other) == silent::Choice::Leave {
                    std::process::exit(0)
                }
                eprintln!("coy-desktop: Coy could not be started again: {}", gate.start_over(&given));
                std::process::exit(1)
            }
        };
        if let Some((home, version)) = here.home.as_ref().filter(|_| joins).and_then(|home| Some((home, to_join(here, home)?))) {
            joins = false;
            log::info!("updates: {version} is in use, so this becomes a desktop of it");
            // The other version goes in itself.
            drop(door);
            // Nothing is known of this version by it. If that cannot be written down, this counts as a start that failed, and the next one may be better.
            if let Err(error) = home.left_to_another() {
                log::warn!("updates: how this start went is not written down: {error}");
            }
            let error = become_program(&home.program(&version), &given.arguments);
            log::warn!("updates: {version} could not be started: {error}");
            continue;
        }
        *inside() = Some(In { door, gate, since: Instant::now() });
        here.home.iter().for_each(hold);
        return visits;
    }
}

/// A number for a trial by hand. No release looks for one.
fn on_trial(name: &str) -> Option<u64> {
    if cfg!(feature = "updates-trial") { std::env::var(name).ok()?.parse().ok() } else { None }
}

/// A core that serves already, of another version than this desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Other {
    version: Version,
    /// Its program lies in the same home, and so does its desktop.
    of_this_home: bool,
    /// It works on something for somebody.
    works: bool,
}

/// What a start does about it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum First {
    /// Its window opens. If the other core is in the way there, it can be replaced.
    Open,
    /// It becomes a desktop of the version that runs.
    Join(Version),
}

/// `a_desktop_runs` can only be one from before the gate, which has let this start in.
fn first(other: Option<Other>, a_desktop_runs: bool) -> First {
    match other {
        Some(Other { version, of_this_home: true, works }) if works || a_desktop_runs => First::Join(version),
        _ => First::Open,
    }
}

/// The work of a session. What the core does for itself, such as filing away what it remembers, is waited for and nothing else. One that was told
/// to finish takes no window any more.
fn works(status: &CoreStatus) -> bool {
    status.drain.is_none() && status.running.iter().any(|work| work.thread_id.is_some())
}

/// The version of the core that serves, if that is another than this one's and lies in the same home.
fn of_this_home(here: &Here, view: &CoreView) -> Option<Version> {
    let (home, other) = (here.home.as_ref()?, version(&view.discovery.core.version)?);
    (other != here.version && home.has(&other) && coy_home::runs_in(view.discovery.pid, &home.version(&other))).then_some(other)
}

/// The other version of this home that runs, if it works or somebody uses it.
fn to_join(here: &Here, home: &Home) -> Option<Version> {
    let host = SystemHost::new(&EnsureOptions::default());
    let view = host.read_discovery().ok()??;
    let version = of_this_home(here, &view).filter(|_| host.runs(view.discovery.pid))?;
    let works = status_of(&view).is_some_and(|status| works(&status));
    match first(Some(Other { version, of_this_home: true, works }), a_desktop_runs(home)) {
        First::Join(version) => Some(version),
        First::Open => None,
    }
}

fn status_of(view: &CoreView) -> Option<CoreStatus> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
    let core = CtlClient::new(view.discovery.control_endpoint());
    runtime.block_on(async move { tokio::time::timeout(PATIENCE, core.status()).await }).ok()?.ok()
}

/// Whether the core that serves is one that an update has left over: of another version from the same home, and no desktop runs that uses it.
/// It is asked to end when it has finished what it does, as the person can have any other one do by a button.
pub fn is_left_over(view: &CoreView) -> bool {
    let Some(here) = here() else { return false };
    of_this_home(here, view).is_some() && here.home.as_ref().is_some_and(|home| !another_desktop_runs(home))
}

// ── while the window is there ──

/// There is no display, and the version before would find none either: this says nothing about the version.
pub fn end_without_a_display() -> ! {
    if let Some(home) = here().and_then(|here| here.home.as_ref()) {
        let _ = home.left_to_another();
    }
    eprintln!("coy-desktop: there is no display to open a window on");
    std::process::exit(1)
}

/// The window is open, and later starts can be taken over. A program that does not get this far ends by itself.
pub fn can_be_reached() {
    if let Some(inside) = &*inside() {
        inside.door.can_be_reached();
    }
}

/// How this start went is known now, or it says nothing.
pub fn is_known() {
    if let Some(here) = here() {
        here.known.store(true, Ordering::Release);
    }
}

/// The lock of the home, by which versions from before the gate see that a desktop runs. It is held whether a window is open or not.
static OPEN: Mutex<Option<File>> = Mutex::new(None);

fn hold(home: &Home) {
    let held = home.window_lock().and_then(|file| file.try_lock_shared().map_err(std::io::Error::from).map(|()| file));
    match held {
        Ok(file) => *OPEN.lock().unwrap_or_else(PoisonError::into_inner) = Some(file),
        Err(error) => log::info!("updates: older versions do not see this desktop: {error}"),
    }
}

/// The file is unlocked before it is closed: a process that is just being started has it open as well, for a moment, and would keep the lock.
fn let_go() {
    if let Some(open) = OPEN.lock().unwrap_or_else(PoisonError::into_inner).take() {
        let _ = open.unlock();
    }
}

/// Whether a desktop runs that belongs to this home, for a process that does not hold the lock itself. In a shared home it is one of this
/// person's: the others have a core of their own.
fn a_desktop_runs(home: &Home) -> bool {
    home.window_lock().is_ok_and(|file| {
        let alone = file.try_lock();
        let _ = file.unlock();
        matches!(alone, Err(TryLockError::WouldBlock))
    })
}

/// The same for a process that holds it.
fn another_desktop_runs(home: &Home) -> bool {
    let open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(own) = open.as_ref() else { return a_desktop_runs(home) };
    // Nobody who holds it can take it for itself alone, so it lets go of it for this moment.
    let _ = own.unlock();
    let alone = own.try_lock();
    let _ = own.unlock();
    if let Err(error) = own.try_lock_shared() {
        log::info!("updates: older versions do not see this desktop: {error}");
    }
    matches!(alone, Err(TryLockError::WouldBlock))
}

/// Whether a desktop from before the gate is there as well, which would go on with the version that runs.
pub fn others_are_open() -> bool {
    here().and_then(|here| here.home.as_ref()).is_some_and(another_desktop_runs)
}

// ── after the window ──

/// Coy starts again once this program has come to its end.
static AGAIN: AtomicBool = AtomicBool::new(false);

pub fn start_again() {
    AGAIN.store(true, Ordering::Release);
}

/// The same without a window: the next version is to wait in the tray as this one did, and this process sees to it that it does.
static GIVES_WAY: AtomicBool = AtomicBool::new(false);

/// Whether a Coy that nobody looks at may change to this version. If the starter has started this one in its place, or its program is gone, that
/// would come back here again and again.
pub fn can_be_tried(version: &Version) -> bool {
    let is_there = |here: &&Here| here.home.as_ref().is_some_and(|home| home.has(version));
    here().filter(is_there).is_some_and(|here| here.fell_back_from.as_ref() != Some(version))
}

pub fn give_way() {
    GIVES_WAY.store(true, Ordering::Release);
}

/// The window is closed and everything is on the disk: the last thing that the program does.
pub fn end() {
    let home = here().and_then(|here| here.home.as_ref());
    let known = here().is_some_and(|here| here.known.load(Ordering::Acquire));
    let inside = inside().take();
    // Whoever has closed it before the core could answer has not seen it fail.
    if inside.as_ref().is_some_and(|inside| !known && inside.door.was_reachable() && inside.since.elapsed() < HASTY) {
        let _ = home.map(Home::left_to_another);
    }
    // The next start must not find this one still there.
    let_go();
    if let Some(inside) = inside {
        if GIVES_WAY.load(Ordering::Acquire) {
            return inside.gate.give_way(inside.door);
        }
        drop(inside.door);
    }
    let Some(home) = home.filter(|_| AGAIN.load(Ordering::Acquire)) else { return };
    let started = programs(home).into_iter().map(|program| Command::new(program).spawn()).find(Result::is_ok);
    if started.is_none() {
        log::error!("updates: Coy could not be started again");
        eprintln!("coy-desktop: Coy could not be started again. Start it as usual.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        version(text).unwrap()
    }

    #[test]
    fn a_second_start_joins_the_version_that_runs_and_the_first_one_replaces_it() {
        let other = |of_this_home, works| Some(Other { version: v("0.1.0-pre.23"), of_this_home, works });
        assert_eq!(first(None, true), First::Open);
        assert_eq!(first(other(true, false), false), First::Open, "nobody uses that core any more");
        assert_eq!(first(other(true, false), true), First::Join(v("0.1.0-pre.23")), "a desktop from before the gate runs");
        assert_eq!(first(other(true, true), false), First::Join(v("0.1.0-pre.23")), "a task runs, and its window was closed");
        assert_eq!(first(other(false, true), true), First::Open, "it lies elsewhere, and the person decides");
    }

    #[test]
    fn only_the_work_of_a_session_keeps_the_version_that_runs() {
        let running = |thread: serde_json::Value, drain: serde_json::Value| {
            let work = serde_json::json!({ "kind": "turn", "threadId": thread, "turnId": null, "title": "" });
            let status = serde_json::json!({
                "state": "serving", "version": "1.0.0", "instanceId": "a", "hold": false, "clients": 1, "running": [work], "blocked": null,
                "migration": null, "drain": drain, "fenced": null, "terminateToken": "", "seqOfSnapshot": 1, "stalledMs": 0,
            });
            works(&serde_json::from_value(status).unwrap())
        };
        let none = serde_json::Value::Null;
        assert!(running("t1".into(), none.clone()));
        assert!(!running(none.clone(), none));
        let drain = serde_json::json!({ "drainId": "d", "reason": "userStop", "confirmToken": "", "releasing": false });
        assert!(!running("t1".into(), drain), "it ends as soon as that is done");
    }

    #[test]
    fn the_version_that_did_not_start_is_found_among_the_arguments() {
        let given = |arguments: &[&str]| fell_back_from(arguments.iter().map(OsString::from));
        assert_eq!(given(&["--fell-back-from", "0.1.0-pre.24", "--else"]), Some(v("0.1.0-pre.24")));
        assert_eq!(given(&["--else", "--fell-back-from", "0.1.0-pre.24"]), Some(v("0.1.0-pre.24")));
        for none in [&[][..], &["--else"], &["--fell-back-from"], &["--fell-back-from", "yesterday"]] {
            assert_eq!(given(none), None, "{none:?}");
        }
    }

    #[test]
    fn a_desktop_is_seen_by_others_for_as_long_as_it_runs() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::at(folder.path());
        assert!(!a_desktop_runs(&home));
        hold(&home);
        assert!(a_desktop_runs(&home));
        assert!(!another_desktop_runs(&home), "its own is not another one");
        assert!(a_desktop_runs(&home), "and it has its lock back");
        let second = home.window_lock().unwrap();
        second.try_lock_shared().unwrap();
        assert!(another_desktop_runs(&home));
        second.unlock().unwrap();
        assert!(!another_desktop_runs(&home));
        let_go();
        assert!(!a_desktop_runs(&home));
    }

    #[test]
    fn in_a_shared_home_each_person_sees_their_own_windows_and_writes_nothing_there() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("Coy");
        let mut held = Home::for_all_at(&root).hold(PATIENCE).unwrap();
        held.state.switch_to(&v("0.1.0-pre.23"), None);
        held.keep().unwrap();
        drop(held);
        let there = || std::fs::read_dir(&root).unwrap().count();
        let before = there();
        let [one, other] = ["one", "other"].map(|person| Home::at(&root).with_part(folder.path().join(person)));
        assert_eq!((kind(Some(&one), true), kind(Some(&Home::at(folder.path())), true)), (Kind::Shared, Kind::Installed));
        assert_eq!((kind(None, true), kind(None, false)), (Kind::Unpacked, Kind::NoRelease));
        let window = one.window_lock().unwrap();
        window.try_lock_shared().unwrap();
        assert!(a_desktop_runs(&one) && !a_desktop_runs(&other));
        assert_eq!(there(), before);
    }
}
