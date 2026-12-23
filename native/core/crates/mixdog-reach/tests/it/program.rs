//! The real screen's port against a real child process: a shell script stands where a bundle has `coy-desktop`.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use mixdog_reach::PairingScreen as _;
use mixdog_reach::ScreenProgram;
use mixdog_reach::screen::FromScreen;
use mixdog_reach::screen::ToScreen;

use crate::bench::read;
use crate::bench::until;
use crate::phone::soon;

/// A bundle whose `coy-desktop` is `script`.
#[allow(clippy::disallowed_methods, reason = "a test builds the bundle the code under test starts from")]
fn bundle(script: &str) -> (tempfile::TempDir, ScreenProgram) {
    let bundle = tempfile::tempdir().unwrap();
    let program = bundle.path().join("coy-desktop");
    crate::bench::write(&program, &format!("#!/bin/sh\ncd \"$(dirname \"$0\")\"\n{script}\n"));
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let screen = ScreenProgram::of_core(&bundle.path().join("core").join("coyd"));
    (bundle, screen)
}

fn is_running(pid: &str) -> bool {
    mixdog_statefile::process_exists(pid.trim().parse().unwrap())
}

async fn pid_of(bundle: &Path) -> String {
    let file = bundle.join("pid");
    until("the program's start", || read(&file).is_some_and(|pid| pid.ends_with('\n'))).await;
    read(&file).unwrap()
}

/// The lines go to its input and come from its output, whatever it writes to its errors, and it knows what it was started as.
#[tokio::test(flavor = "multi_thread")]
async fn the_program_speaks_over_its_own_pipes() {
    let script = r#"
echo "$@" > arguments
echo 'a word for the log' >&2
echo '{"type":"ready"}'
while read -r line; do
  echo "$line" >> heard
  case "$line" in *intro*) echo '{"type":"start"}';; *bye*) exit 0;; esac
done"#;
    let (bundle, screen) = bundle(script);
    let mut link = screen.open().await.unwrap();
    assert_eq!(soon("ready", link.from.recv()).await, Some(FromScreen::Ready));
    link.stage.show().unwrap();
    link.to.send(ToScreen::Intro).await.unwrap();
    assert_eq!(soon("start", link.from.recv()).await, Some(FromScreen::Start));
    link.to.send(ToScreen::Bye).await.unwrap();
    assert_eq!(soon("its end", link.from.recv()).await, None);
    assert_eq!(read(&bundle.path().join("arguments")).as_deref(), Some("--pairing-screen\n"));
    assert_eq!(read(&bundle.path().join("heard")).as_deref(), Some("{\"type\":\"intro\"}\n{\"type\":\"bye\"}\n"));
}

/// Let go of, the program ends, even one that listens to nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_is_let_go_of_ends() {
    let (bundle, screen) = bundle("echo $$ > pid\nexec sleep 1000");
    let link = screen.open().await.unwrap();
    let pid = pid_of(bundle.path()).await;
    assert!(is_running(&pid));
    drop(link);
    until("the program's end", || !is_running(&pid)).await;
}

/// The end of its input is the sign that the core has gone.
#[tokio::test(flavor = "multi_thread")]
async fn the_programs_input_ends_with_the_core() {
    let (_bundle, screen) = bundle("while read -r line; do :; done\necho '{\"type\":\"leave\"}'");
    let mixdog_reach::screen::ScreenLink { to, mut from, stage } = screen.open().await.unwrap();
    drop(to);
    assert_eq!(soon("its last word", from.recv()).await, Some(FromScreen::Leave));
    drop(stage);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_program_there_is_no_screen() {
    let nowhere = tempfile::tempdir().unwrap();
    let error = ScreenProgram::of_core(&nowhere.path().join("core").join("coyd")).open().await.err().unwrap();
    assert!(error.contains("coy-desktop"), "{error}");
    let alone = ScreenProgram::of_core(Path::new("/usr/bin/coyd")).open().await.err().unwrap();
    assert!(alone.contains("bundle"), "{alone}");
}
