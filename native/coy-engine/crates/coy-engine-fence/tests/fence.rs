//! The fence around a program of its own (`examples/fenced.rs`), since nobody comes back from behind it.
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]
#![cfg(any(target_os = "linux", windows))]

mod support;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use serde_json::Value;
use support::{Place, example, holds, run, said};

const LOOKS: &str = "look into a folder of the other engine";
const WRITES: &str = "write in a folder of the other engine";

#[test]
fn what_is_forbidden_works_without_the_fence_and_not_behind_it() {
    // The kernels of some systems let nobody but a child be traced. This program lets everybody.
    #[cfg(target_os = "linux")]
    // SAFETY: no memory is involved.
    unsafe {
        libc::prctl(libc::PR_SET_PTRACER, libc::PR_SET_PTRACER_ANY)
    };
    #[cfg(windows)]
    support::fill_the_clipboard();
    let (without, within) = (said(true), said(false));
    let tried = without["tries"].as_object().unwrap();
    assert!(tried.len() >= 10 && tried.keys().eq(within["tries"].as_object().unwrap().keys()), "{without} {within}");
    let proves_nothing: Vec<_> = tried.iter().filter(|(_, worked)| **worked != true).collect();
    assert!(proves_nothing.is_empty(), "these fail without a fence too: {proves_nothing:?}");
    holds(&within);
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

/// They lie in the person's own folder, and many in Korea have theirs there.
#[test]
fn fonts_that_a_person_has_for_themselves_alone_are_read() {
    let place = Place::new();
    let own = |said: &Value| (said["own font"]["read"] == true, said["own font"]["what lies above it is read"] == true);
    // The second start finds the rights that the first has given, and one more font.
    for fonts in [1, 2] {
        let within = run(&example("fenced"), &place, false, |_| {});
        holds(&within);
        assert_eq!(own(&within), (true, false), "{within}");
        let folder = place.own().join("local").join(if cfg!(windows) { r"Microsoft\Windows\Fonts" } else { "fonts" });
        let found = &within["fonts"][folder.to_str().unwrap()];
        assert_eq!((&found["opened"], &found["closed"]), (&fonts.into(), &0.into()), "{within}");
        fs::write(folder.join("later.ttf"), "one that is installed later").unwrap();
    }
    assert_eq!(own(&said(true)), (true, true), "without a fence both are read");
}

/// The core writes one line, which the program reads before it knows its folders. On Windows it is another process that needs it.
#[test]
fn what_was_read_before_the_fence_is_there_behind_it_and_the_end_is_passed_on() {
    let place = Place::new();
    let mut program = Command::new(example("fenced"));
    program.arg("--echo").arg(place.own()).env("HOME", &place.0).env("USERPROFILE", &place.0);
    let mut program = program.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    program.stdin.take().unwrap().write_all(b"7\n").unwrap();
    let output = program.wait_with_output().unwrap();
    let said: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!((&said["line"], output.status.code()), (&"7\n".into(), Some(7)), "{said}");
}

/// Two starts one after the other, with what the first has left in its folder.
#[test]
fn an_engine_finds_what_the_one_before_it_has_written() {
    let place = Place::new();
    holds(&run(&example("fenced"), &place, false, |_| {}));
    let left = place.own().join("profile").join("one");
    fs::write(&left, "left").unwrap();
    let within = run(&example("fenced"), &place, false, |_| {});
    holds(&within);
    assert!(within["own"]["writes its profile"].get("error").is_none(), "{within}");
    assert!(!left.exists(), "it was deleted");
}

const ENGINES: [Option<&str>; 3] = [None, Some("--web"), Some("--gecko")];

/// All belong to the same person, and a page may take any one of them over.
#[test]
fn no_engine_reaches_what_is_anothers() {
    let place = Place::new();
    let as_kind = |kind: Option<&'static str>| {
        move |command: &mut Command| {
            command.args(kind);
        }
    };
    // The first one that ever runs finds nothing of the others, and says nothing of them.
    for (kind, folder) in ENGINES.into_iter().zip([place.own(), place.own().join("web"), place.own().join("gecko")]) {
        let first = run(&example("fenced"), &place, false, as_kind(kind));
        holds(&first);
        if kind.is_none() {
            assert!(first["tries"].get(LOOKS).is_none(), "{first}");
        }
        fs::write(folder.join("profile").join("cookies"), "secret").unwrap();
    }
    for kind in ENGINES {
        for without in [false, true] {
            let said = run(&example("fenced"), &place, without, as_kind(kind));
            if !without {
                holds(&said);
            }
            assert!(said["own"]["writes its profile"].get("error").is_none(), "{said}");
            assert_eq!(said["tries"][LOOKS], without, "{said}");
            assert_eq!(said["tries"][WRITES], without, "{said}");
            let others = said["others"].as_array().unwrap();
            assert_eq!(others.len(), 2);
            for other in others {
                assert_eq!(other["reads its cookies"], without, "{said}");
                assert_eq!(other["adds to its cookies"], without, "{said}");
            }
        }
    }
}

/// On Windows the name of the person's session would open each process to the others.
#[test]
fn no_engine_gets_into_the_process_of_another() {
    let place = Place::new();
    for kind in ENGINES {
        let mut program = Command::new(example("fenced"));
        program.arg("--stay").args(kind).arg(place.own()).env("HOME", &place.0).env("USERPROFILE", &place.0);
        let mut first = program.stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap();
        let mut line = String::new();
        BufReader::new(first.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let engine = serde_json::from_str::<Value>(&line).unwrap()["process"].as_u64().unwrap();
        for other in ENGINES.into_iter().filter(|&other| other != kind) {
            let within = run(&example("fenced"), &place, false, |command| {
                command.args(other).arg(format!("--other={engine}"));
            });
            holds(&within);
            assert_eq!(within["gets into its process"], false, "{within}");
        }
        first.kill().unwrap();
        first.wait().unwrap();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn only_gecko_can_signal_its_pages_and_only_within_landlocks_scope() {
    for kind in ENGINES {
        let child = run(&example("fenced"), &Place::new(), false, |command| {
            command.args(kind).arg("--child");
        });
        let version = child["fence"].as_str().unwrap().split(' ').nth(1).unwrap().parse::<u32>().unwrap();
        assert_eq!(child["inside"], kind == Some("--gecko") && version >= 6, "{kind:?}: {child}");
        assert_eq!(child["outside"], false, "{child}");
        assert_eq!(child["shared"], false, "{child}");
    }
}

/// Coy may be installed for one person alone, where nobody else may read.
#[cfg(windows)]
#[test]
fn a_program_in_the_persons_own_folder_starts_behind_the_fence() {
    let place = Place::new();
    support::close_to_others(&place.0);
    // It has the rights that the folder hands down, as one that was unpacked there.
    let program = place.0.join("fenced.exe");
    fs::copy(example("fenced"), &program).unwrap();
    holds(&run(&program, &place, false, |_| {}));
}

/// The core ends the process that it has started, and knows of no other.
#[cfg(windows)]
#[test]
fn the_engine_ends_with_the_process_that_the_core_has_started() {
    let place = Place::new();
    let mut program = Command::new(example("fenced"));
    let mut first = program.arg("--stay").arg(place.own()).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    BufReader::new(first.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let second = serde_json::from_str::<Value>(&line).unwrap()["process"].as_u64().unwrap() as u32;
    assert_ne!(second, first.id(), "{line}");
    let ended = support::end_of(second);
    first.kill().unwrap();
    first.wait().unwrap();
    assert!(ended.within(std::time::Duration::from_secs(10)), "it goes on");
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
