//! The fence around a program of its own (`examples/fenced.rs`), since nobody comes back from behind it.
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]
#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::Value;

/// A person's folder with the engine's in it, for one test.
struct Place(PathBuf);

impl Place {
    fn new() -> Self {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let name = format!("coy-fence-test-{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
        let place = Self(std::env::temp_dir().join(name));
        fs::create_dir_all(place.own()).unwrap();
        place
    }

    fn own(&self) -> PathBuf {
        self.0.join("data")
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn example(name: &str) -> PathBuf {
    let name = format!("examples/{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe().unwrap().ancestors().map(|folder| folder.join(&name)).find(|path| path.is_file()).expect("cargo test builds the examples")
}

/// What the program says that `prepare` has not changed.
fn run(program: &Path, place: &Place, without: bool, prepare: impl FnOnce(&mut Command)) -> Value {
    let mut command = Command::new(program);
    command.args(without.then_some("--without")).arg(place.own()).arg("localhost").stdin(Stdio::null());
    // The person's folder of the test's own: nothing is written into the real one, and nobody's variables name another.
    command.env("HOME", &place.0).env("USERPROFILE", &place.0).env_remove("XDG_DATA_HOME").env_remove("XDG_CONFIG_HOME");
    prepare(&mut command);
    let output = command.output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    serde_json::from_str(&said).unwrap_or_else(|_| panic!("{}: {said}{errors}", output.status))
}

fn said(without: bool) -> Value {
    run(&example("fenced"), &Place::new(), without, |_| {})
}

#[test]
fn what_is_forbidden_works_without_the_fence_and_not_behind_it() {
    // The kernels of some systems let nobody but a child be traced. This program lets everybody.
    #[cfg(target_os = "linux")]
    // SAFETY: no memory is involved.
    unsafe {
        libc::prctl(libc::PR_SET_PTRACER, libc::PR_SET_PTRACER_ANY)
    };
    let (without, within) = (said(true), said(false));
    assert!(within["fence"].is_string(), "{within}");
    let tries = |said: &Value| said["tries"].as_object().unwrap().clone();
    let (without, within) = (tries(&without), tries(&within));
    assert!(without.len() >= 10, "{without:?}");
    assert!(without.keys().eq(within.keys()), "{without:?} {within:?}");
    let proves_nothing: Vec<_> = without.iter().filter(|(_, worked)| **worked != true).collect();
    assert!(proves_nothing.is_empty(), "these fail without a fence too: {proves_nothing:?}");
    let holes: Vec<_> = within.iter().filter(|(_, worked)| **worked != false).collect();
    assert!(holes.is_empty(), "behind the fence it can still do this: {holes:?}");
}

#[test]
fn an_engine_can_work_behind_the_fence() {
    let within = said(false);
    let own = &within["own"];
    assert_eq!(own["writes its profile"]["ok"], Value::Null, "{own}");
    assert!(own["writes its profile"].get("error").is_none(), "{own}");
    assert_eq!(own["makes a frame file of 4096"]["ok"], 4096, "{own}");
    assert_eq!(own["reads what was picked"]["ok"], "picked", "{own}");
    assert_eq!((&own["writes to what was picked"], &own["adds to what was picked"]), (&false.into(), &false.into()));
    assert_eq!(within["machine code"]["ok"], 42, "{within}");
    assert_eq!(within["web"]["this computer"]["ok"], "HTTP/1.1 200 OK", "{within}");
    let addresses = within["names"]["localhost"]["ok"].as_array().unwrap();
    assert!(addresses.iter().any(|address| address == "127.0.0.1" || address == "::1"), "{within}");
}

#[cfg(target_os = "linux")]
#[test]
fn the_filter_refuses_what_landlock_does_not_see() {
    let (without, within) = (said(true), said(false));
    let works = ["socketpair of Servo's threads", "a signal to itself"];
    for (call, error) in within["calls"].as_object().unwrap() {
        if works.contains(&call.as_str()) {
            assert_eq!(error, 0, "{call}");
        } else {
            assert!([libc::EPERM, libc::ENOSYS, libc::EAFNOSUPPORT].iter().any(|refused| error == refused), "{call}: {error}");
            // A call that the kernel itself lacks is refused in the same way.
            let before = &without["calls"][call];
            assert!(before != error || before == libc::ENOSYS, "{call} fails without a fence too: {error}");
        }
    }
}

/// A desktop has the frames in its memory, and would be ended by the system if the engine could take them away. From Linux 6.2 on.
#[cfg(target_os = "linux")]
#[test]
fn a_file_that_a_desktop_has_in_its_memory_stays_as_long_as_it_is() {
    let within = said(false);
    let version = within["fence"].as_str().unwrap().split(' ').nth(1).unwrap().parse::<u32>().unwrap();
    if version >= 3 {
        assert_eq!(within["own"]["makes it shorter"], false, "{within}");
    }
}

/// What the core did not mean to pass on, such as a socket of its own.
#[cfg(target_os = "linux")]
#[test]
fn nothing_that_was_open_stays_open() {
    use std::os::unix::process::CommandExt;
    let place = Place::new();
    let secret = place.0.join("secret");
    fs::write(&secret, "secret").unwrap();
    let file = std::ffi::CString::new(secret.to_str().unwrap()).unwrap();
    let open = move |command: &mut Command| {
        // SAFETY: `open` may be called between fork and exec, and the name was made before. The file is left open on purpose.
        unsafe { command.pre_exec(move || if libc::open(file.as_ptr(), libc::O_RDONLY) < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }) };
    };
    assert_eq!(run(&example("fenced"), &place, true, open.clone())["open"], 1);
    assert_eq!(run(&example("fenced"), &place, false, open)["open"], 0);
}
