//! The real program and fence, with the host's core and a small program in Gecko's place.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

#[path = "../../coy-engine-host/tests/support/mod.rs"]
mod support;

use coy_frame_channel::{FrameReader, InputEvent};
use coy_page_link::{Folders, PageClient, Shows, ToDesktop, ToEngine};
use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{fs, thread};

struct Program(Child, PathBuf);
impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = fs::remove_dir_all(&self.1);
    }
}

#[test]
fn a_page_paints_takes_keys_and_closes_despite_bad_messages_and_too_many_questions() {
    exercise("close");
}

#[test]
fn losing_gecko_tells_the_page_and_ends_the_program() {
    exercise("kill");
}

#[test]
fn a_page_number_used_only_for_a_connection_proof_ends_the_program() {
    exercise("unknown");
}

fn exercise(action: &str) {
    let (mut program, listener, _other) = start(action);
    let folders = Folders::of(&program.1, Shows::Web);
    let deadline = Instant::now() + Duration::from_secs(35);
    let wait = || {
        assert!(Instant::now() < deadline, "the program did not answer");
        thread::sleep(Duration::from_millis(10));
    };
    let mut core = thread::scope(|scope| {
        let task = scope.spawn(|| support::accept(&listener));
        while !task.is_finished() {
            if program.0.try_wait().unwrap().is_some() || Instant::now() >= deadline {
                let _ = std::net::TcpStream::connect(listener.local_addr().unwrap());
                panic!("the program ended or did not claim");
            }
            wait();
        }
        task.join().unwrap()
    });
    core.socket.get_ref().set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    core.take_on();
    {
        let answer = core.attach(json!({"url":"https://www.example.com/","engine":"web"}));
        assert_eq!(core.next_count(), 1);
        let (client, incoming) = PageClient::connect(answer["address"].as_str().unwrap(), answer["token"].as_str().unwrap());
        let said = support::follow(incoming);
        let next = || said.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap();
        let ToDesktop::Ready { frames, .. } = next() else { panic!("not ready") };
        let mut channel = FrameReader::open(&folders.frames(), &frames).unwrap();
        channel.send_input(&InputEvent::Resize { width: 1280, height: 900, scale_milli: 1000 }).unwrap();
        client.input_waits(1).unwrap();
        loop {
            if let Some(frame) = channel.latest() {
                assert_eq!(&frame.bgra[..4], &[1, 2, 3, 255]);
                break;
            }
            wait();
        }
        channel.send_input(&InputEvent::KeyDown { key: "a".into(), text: Some("a".into()), modifiers: 0 }).unwrap();
        client.input_waits(1).unwrap();
        while !matches!(next(), ToDesktop::Copied { text } if text == "a") {}
        if action == "close" {
            client.send(&ToEngine::Reload).unwrap();
            let mut questions = 0;
            loop {
                match next() {
                    ToDesktop::Dialog(_) => questions += 1,
                    ToDesktop::Copied { text } if text == "left" => break,
                    ToDesktop::Failed { why, .. } => panic!("{why}"),
                    _ => {}
                }
            }
            assert_eq!(questions, 64);
            client.send(&ToEngine::Close).unwrap();
            assert_eq!(core.next_count(), 0);
            drop(core);
        } else {
            if action == "kill" {
                let id: i32 = fs::read_to_string(folders.profile().join("pid")).unwrap().parse().unwrap();
                assert!(id > 1);
                // SAFETY: this is the positive process number written by our stand-in.
                assert_eq!(unsafe { libc::kill(id, libc::SIGKILL) }, 0);
            } else {
                client.send(&ToEngine::Stop).unwrap();
            }
            while !matches!(next(), ToDesktop::Failed { .. }) {}
        }
    }
    while program.0.try_wait().unwrap().is_none() {
        wait();
    }
    assert_eq!(program.0.wait().unwrap().success(), action == "close");
    assert_eq!(folders.profile().join("closed").exists(), action == "close");
}

#[test]
fn a_child_that_does_not_answer_the_proof_never_claims() {
    let (mut program, listener, _other) = start("no-proof");
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(12);
    while program.0.try_wait().unwrap().is_none() {
        assert!(listener.accept().is_err(), "joined the core without proving the rule");
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!program.0.wait().unwrap().success());
}

fn start(test: &str) -> (Program, std::net::TcpListener, std::net::TcpListener) {
    let data = support::data(test);
    let install = data.join("install");
    fs::create_dir_all(&install).unwrap();
    let binary = std::env::current_exe().unwrap();
    let stand_in = binary.ancestors().map(|p| p.join("examples/gecko-stand-in")).find(|p| p.is_file()).unwrap();
    fs::copy(stand_in, install.join("firefox-bin")).unwrap();
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    fs::write(install.join("other"), other.local_addr().unwrap().to_string()).unwrap();
    fs::write(data.join("outside"), "private").unwrap();
    if test == "no-proof" {
        fs::write(install.join("no-proof"), "").unwrap();
    }
    let (listener, line) = support::listen_for(&data, Shows::Web);
    let mut start: Value = serde_json::from_str(&line).unwrap();
    start["gecko"] = json!(install);
    use std::os::unix::process::CommandExt;
    let mut command = Command::new(env!("CARGO_BIN_EXE_coy-gecko"));
    // SAFETY: only async-signal-safe system calls in the child before exec. The test runner's limit stays as it was.
    unsafe {
        command.pre_exec(|| {
            let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            if libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            limit.rlim_cur = limit.rlim_max.min(64);
            if libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = command.arg("--serve").stdin(Stdio::piped()).spawn().unwrap();
    let mut program = Program(child, data);
    writeln!(program.0.stdin.take().unwrap(), "{start}").unwrap();
    (program, listener, other)
}
