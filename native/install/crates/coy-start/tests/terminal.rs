#![cfg(any(windows, target_os = "linux"))]
#![allow(clippy::unwrap_used, clippy::disallowed_methods, reason = "a test waits, and stops with a panic")]

use coy_home::{Home, Version};
use std::fs;
#[cfg(target_os = "linux")]
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// The core that the terminal has started works for the desktop and the phone as well.
#[cfg(windows)]
#[test]
fn what_the_program_has_started_outlives_it_and_the_program_ends_with_its_starter() {
    use std::process::Stdio;
    use std::thread::sleep;
    let root = std::env::temp_dir().join(format!("coy terminal 설치-{}", std::process::id()));
    let home = Home::at(root.join("home"));
    let (bin, version) = (home.root().join("bin"), Version::new(0, 1, 0));
    let core = home.version(&version).join("core");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&core).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_coy-terminal"), bin.join("coy.exe")).unwrap();
    let system = std::env::var_os("SystemRoot").unwrap();
    fs::copy(Path::new(&system).join("System32").join("cmd.exe"), core.join("coy.exe")).unwrap();
    let mut held = home.hold(Duration::ZERO).unwrap();
    held.state.switch_to(&version, None);
    held.keep().unwrap();
    let later = |name: &str| format!("@ping -n 3 127.0.0.1 >nul\r\n@echo there>{name}\r\n");
    fs::write(root.join("core.cmd"), later("core.txt")).unwrap();
    fs::write(root.join("slow.cmd"), later("slow.txt")).unwrap();
    fs::write(root.join("quick.cmd"), "@start \"\" /b cmd /d /c core.cmd\r\n@exit /b 7\r\n").unwrap();
    let run = |script: &str| {
        let mut command = Command::new(bin.join("coy.exe"));
        command.current_dir(&root).args(["/d", "/c", script]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        command
    };
    assert_eq!(run("quick.cmd").status().unwrap().code(), Some(7));
    assert!(!root.join("core.txt").exists(), "it still works when the terminal has ended");
    let mut slow = run("slow.cmd").spawn().unwrap();
    sleep(Duration::from_millis(1000));
    slow.kill().unwrap();
    slow.wait().unwrap();
    for _ in 0..100 {
        if root.join("core.txt").exists() {
            break;
        }
        sleep(Duration::from_millis(100));
    }
    assert!(root.join("core.txt").exists(), "what the program has started goes on");
    sleep(Duration::from_secs(4));
    assert!(!root.join("slow.txt").exists(), "the program ends with its starter");
    let _ = fs::remove_dir_all(root);
}

#[cfg(target_os = "linux")]
#[test]
fn a_link_starts_the_terminal_without_counting_a_desktop_start() {
    let root = std::env::temp_dir().join(format!("coy terminal 설치-{}", std::process::id()));
    let home = Home::at(root.join("home"));
    let bin = home.root().join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_coy-terminal"), bin.join("coy")).unwrap();
    let link = root.join("coy");
    symlink(bin.join("coy"), &link).unwrap();
    let install = |minor, program| {
        let version = Version::new(0, minor, 0);
        let core = home.version(&version).join("core");
        fs::create_dir_all(&core).unwrap();
        fs::copy(Path::new("/bin").join(program), core.join("coy")).unwrap();
        let mut held = home.hold(Duration::ZERO).unwrap();
        held.state.switch_to(&version, None);
        held.keep().unwrap();
        core.join("coy")
    };
    let previous = install(1, "echo");
    let current = install(2, "false");
    let before = fs::read(home.root().join("state.json")).unwrap();
    fs::remove_file(home.root().join("state.lock")).unwrap();
    let run = || Command::new(&link).current_dir(&root).args(["one two", "", "한글", "--help"]).output().unwrap();
    let failed = run();
    assert_eq!(failed.status.code(), Some(1));
    assert!(failed.stderr.is_empty() && failed.stdout.is_empty());
    fs::write(&current, b"#!/bin/sh\nexit 0\n").unwrap();
    assert_eq!(run().status.code(), Some(1), "a damaged program is not passed to a shell");
    fs::remove_file(current).unwrap();
    let earlier = run();
    assert!(earlier.status.success());
    assert_eq!(earlier.stdout, "one two  한글 --help\n".as_bytes());
    assert!(earlier.stderr.is_empty());
    fs::remove_file(previous).unwrap();
    let missing = run();
    assert_eq!(missing.status.code(), Some(1));
    assert_eq!(missing.stderr, format!("coy: nothing to start in {}\n", home.root().display()).as_bytes());
    assert_eq!(fs::read(home.root().join("state.json")).unwrap(), before);
    assert!(!home.root().join("state.lock").exists());
    fs::remove_dir_all(root).unwrap();
}
