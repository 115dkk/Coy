//! What this process is, among the versions of Coy that lie on this computer: before its window opens, and after it has closed.
//!
//! One core serves all windows, and it takes only a desktop of its own version. So an update that came while Coy was open does not change what
//! a second window is: as long as a window is open or a task runs, whoever starts Coy gets another window of the version that runs. When
//! neither is the case, the older core is only still there, because a phone may connect or because its window closed a moment ago. Then it goes,
//! and nobody is asked.

#![allow(
    clippy::disallowed_methods,
    reason = "before the first window and after the last one nothing waits for this thread, and a file in the home is a small one"
)]

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use coy_release::{FELL_BACK, Home, STARTER, Version, version};
use mixdog_app_server_client::ctl::{CoreStatus, CtlClient};
use mixdog_launch::ensure_core::{CoreHost, CoreView, EnsureOptions, SystemHost};

use super::state::Kind;

/// So long a start may take until the window is there, not counting the time that the computer sleeps. A program that hangs before that shows
/// nothing, and as long as it runs the starter does not go back. It is more than a hundred times what a start takes, because a virus scanner
/// may read the whole program first, from a slow disk that is busy with other things.
const STUCK: Duration = Duration::from_secs(180);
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
    began: Instant,
    /// The window is there.
    window: AtomicBool,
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
            began: Instant::now(),
            window: AtomicBool::new(false),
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

fn fell_back_from(mut arguments: impl Iterator<Item = OsString>) -> Option<Version> {
    arguments.find(|argument| argument == FELL_BACK)?;
    version(arguments.next()?.to_str()?)
}

// ── before the window ──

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
    /// It becomes another window of the version that runs.
    Join(Version),
}

fn first(other: Option<Other>, a_window_is_open: bool) -> First {
    match other {
        Some(Other { version, of_this_home: true, works }) if works || a_window_is_open => First::Join(version),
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

/// Makes this process another window of the version that runs, if one is open or it works. Comes back when it does not.
pub fn join_the_one_that_runs(here: &Here) {
    let Some(home) = &here.home else { return };
    let host = SystemHost::new(&EnsureOptions::default());
    let Ok(Some(view)) = host.read_discovery() else { return };
    let Some(version) = of_this_home(here, &view).filter(|_| host.runs(view.discovery.pid)) else { return };
    let works = status_of(&view).is_some_and(|status| works(&status));
    let First::Join(version) = first(Some(Other { version, of_this_home: true, works }), a_window_is_open(home)) else { return };
    log::info!("updates: {version} runs, so this is a window of it");
    // Nothing is known of this version by it. If that cannot be written down, this counts as a start that failed, and the next one may be better.
    if let Err(error) = home.left_to_another() {
        log::warn!("updates: how this start went is not written down: {error}");
    }
    let given = std::env::args_os().skip(1).collect::<Vec<_>>();
    if let Err(error) = become_program(&home.program(&version), &given) {
        log::warn!("updates: {version} could not be started: {error}");
    }
}

fn status_of(view: &CoreView) -> Option<CoreStatus> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
    let core = CtlClient::new(view.discovery.control_endpoint());
    runtime.block_on(async move { tokio::time::timeout(PATIENCE, core.status()).await }).ok()?.ok()
}

/// Whether the core that serves is one that an update has left over: of another version from the same home, and no window is open that uses it.
/// It is asked to end when it has finished what it does, as the person can have any other one do by a button.
pub fn is_left_over(view: &CoreView) -> bool {
    let Some(here) = here() else { return false };
    of_this_home(here, view).is_some() && here.home.as_ref().is_some_and(|home| !another_window_is_open(home))
}

// ── while the window is there ──

/// Ends the program when its window is not there after [`STUCK`]. Nothing of it could be used, and the starter goes back to the version before
/// only when it is gone.
pub fn end_when_stuck(here: &'static Here) {
    if here.home.is_none() {
        return;
    }
    let watch = move || {
        let step = Duration::from_secs(1);
        // Counted and not compared with a clock: a computer that has slept for a night has not tried for a night.
        for _ in 0..stuck().as_secs() {
            std::thread::sleep(step);
            if here.window.load(Ordering::Acquire) {
                return;
            }
        }
        eprintln!("coy-desktop: no window after {} s, so it ends", stuck().as_secs());
        end_at_once(STUCK_CODE);
    };
    if let Err(error) = std::thread::Builder::new().name("coy-start".into()).spawn(watch) {
        log::warn!("updates: nothing ends this program if it hangs: {error}");
    }
}

fn stuck() -> Duration {
    #[cfg(feature = "updates-trial")]
    if let Some(seconds) = std::env::var("COY_TRIAL_STUCK_AFTER").ok().and_then(|seconds| seconds.parse().ok()) {
        return Duration::from_secs(seconds);
    }
    STUCK
}

const STUCK_CODE: i32 = 70;

/// There is no display, and the version before would find none either: this says nothing about the version.
pub fn end_without_a_display() -> ! {
    if let Some(home) = here().and_then(|here| here.home.as_ref()) {
        let _ = home.left_to_another();
    }
    eprintln!("coy-desktop: there is no display to open a window on");
    std::process::exit(1)
}

/// Without anything that is usually done at the end: the thread that would do it may be the one that hangs.
fn end_at_once(code: i32) -> ! {
    #[cfg(unix)]
    // SAFETY: the call takes a number, and nothing comes after it.
    unsafe {
        libc::_exit(code)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        // SAFETY: the handle is the process's own, which needs no closing.
        unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
        std::process::abort()
    }
}

/// The window is open and the program goes on.
pub fn window_is_there() {
    if let Some(here) = here() {
        here.window.store(true, Ordering::Release);
        if let Some(home) = &here.home {
            hold_window(home);
        }
    }
}

/// How this start went is known now, or it says nothing.
pub fn is_known() {
    if let Some(here) = here() {
        here.known.store(true, Ordering::Release);
    }
}

/// The lock of this window.
static OPEN: Mutex<Option<File>> = Mutex::new(None);

fn hold_window(home: &Home) {
    let held = home.window_lock().and_then(|file| file.try_lock_shared().map_err(std::io::Error::from).map(|()| file));
    match held {
        Ok(file) => *OPEN.lock().unwrap_or_else(PoisonError::into_inner) = Some(file),
        Err(error) => log::info!("updates: other versions do not see this window: {error}"),
    }
}

/// Whether a window of Coy is open that belongs to this home, for a process that has none itself. In a shared home it is one of this person's: the
/// others have a core of their own.
fn a_window_is_open(home: &Home) -> bool {
    home.window_lock().is_ok_and(|file| {
        let alone = file.try_lock();
        let _ = file.unlock();
        matches!(alone, Err(TryLockError::WouldBlock))
    })
}

/// The same for a process that has one.
fn another_window_is_open(home: &Home) -> bool {
    let open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(own) = open.as_ref() else { return a_window_is_open(home) };
    // Nobody who holds it can take it for itself alone, so it lets go of it for this moment.
    let _ = own.unlock();
    let alone = own.try_lock();
    let _ = own.unlock();
    if let Err(error) = own.try_lock_shared() {
        log::info!("updates: other versions do not see this window: {error}");
    }
    matches!(alone, Err(TryLockError::WouldBlock))
}

/// Whether another window is open, which would go on with the version that runs.
pub fn others_are_open() -> bool {
    here().and_then(|here| here.home.as_ref()).is_some_and(another_window_is_open)
}

// ── after the window ──

/// Coy starts again once this program has come to its end.
static AGAIN: AtomicBool = AtomicBool::new(false);

pub fn start_again() {
    AGAIN.store(true, Ordering::Release);
}

/// The window is closed and everything is on the disk: the last thing that the program does.
pub fn end() {
    let Some((here, home)) = here().and_then(|here| Some((here, here.home.as_ref()?))) else { return };
    // Whoever has closed it before the core could answer has not seen it fail.
    if !here.known.load(Ordering::Acquire) && here.window.load(Ordering::Acquire) && here.began.elapsed() < HASTY {
        let _ = home.left_to_another();
    }
    if !AGAIN.load(Ordering::Acquire) {
        return;
    }
    // The next version must not find this window still open.
    if let Some(open) = OPEN.lock().unwrap_or_else(PoisonError::into_inner).take() {
        let _ = open.unlock();
    }
    let started = programs(home).into_iter().map(|program| Command::new(program).spawn()).find(Result::is_ok);
    if started.is_none() {
        log::error!("updates: Coy could not be started again");
        eprintln!("coy-desktop: Coy could not be started again. Start it as usual.");
    }
}

/// What starts Coy: the starter, or where that is missing the version itself.
fn programs(home: &Home) -> Vec<PathBuf> {
    let current = home.state().ok().and_then(|state| state.current()).map(|current| home.program(&current));
    [home.root().join(STARTER)].into_iter().chain(current).filter(|program| program.is_file()).collect()
}

/// This process goes on as `program`, so that whoever started it finds it under the same number.
#[cfg(unix)]
fn become_program(program: &Path, given: &[OsString]) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt as _;
    Err(Command::new(program).args(given).exec())
}

#[cfg(windows)]
fn become_program(program: &Path, given: &[OsString]) -> std::io::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    let child = Command::new(program).args(given).spawn()?;
    // The person has started this one, so it may come to the front, and hands that on.
    // SAFETY: the call takes a number.
    unsafe { AllowSetForegroundWindow(child.id()) };
    std::process::exit(0)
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
        assert_eq!(first(other(true, false), true), First::Join(v("0.1.0-pre.23")), "a window is open");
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
    fn a_window_is_seen_by_others_for_as_long_as_it_is_open() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::at(folder.path());
        assert!(!a_window_is_open(&home));
        hold_window(&home);
        assert!(a_window_is_open(&home));
        assert!(!another_window_is_open(&home), "its own is not another one");
        assert!(a_window_is_open(&home), "and it has its lock back");
        let second = home.window_lock().unwrap();
        second.try_lock_shared().unwrap();
        assert!(another_window_is_open(&home));
        second.unlock().unwrap();
        assert!(!another_window_is_open(&home));
        drop(OPEN.lock().unwrap().take());
        assert!(!a_window_is_open(&home));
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
        assert!(a_window_is_open(&one) && !a_window_is_open(&other));
        assert_eq!(there(), before);
    }

    #[test]
    fn coy_is_started_by_the_starter_or_without_it_by_its_version() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::at(folder.path());
        let next = v("0.1.0-pre.24");
        assert!(programs(&home).is_empty());
        std::fs::create_dir_all(home.version(&next)).unwrap();
        std::fs::write(home.program(&next), b"").unwrap();
        let mut held = home.hold(PATIENCE).unwrap();
        held.state.switch_to(&next, None);
        held.keep().unwrap();
        drop(held);
        assert_eq!(programs(&home), [home.program(&next)]);
        std::fs::write(home.root().join(STARTER), b"").unwrap();
        assert_eq!(programs(&home), [home.root().join(STARTER), home.program(&next)]);
    }
}
