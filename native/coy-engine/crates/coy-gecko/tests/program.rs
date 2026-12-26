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
fn a_page_paints_takes_keys_and_closes_and_a_lost_process_is_replaced() {
    let data = support::data("gecko");
    let folders = Folders::of(&data, Shows::Web);
    let install = data.join("install");
    fs::create_dir_all(&install).unwrap();
    let binary = std::env::current_exe().unwrap();
    let stand_in = binary.ancestors().map(|p| p.join("examples/gecko-stand-in")).find(|p| p.is_file()).unwrap();
    fs::copy(stand_in, install.join("firefox-bin")).unwrap();
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    fs::write(install.join("other"), other.local_addr().unwrap().to_string()).unwrap();
    fs::write(data.join("outside"), "private").unwrap();
    let (listener, line) = support::listen_for(&data, Shows::Web);
    let mut start: Value = serde_json::from_str(&line).unwrap();
    start["gecko"] = json!(install);
    let child = Command::new(env!("CARGO_BIN_EXE_coy-gecko")).arg("--serve").stdin(Stdio::piped()).spawn().unwrap();
    let mut program = Program(child, data);
    writeln!(program.0.stdin.take().unwrap(), "{start}").unwrap();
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
    for action in ["close", "kill", "nonsense", "close"] {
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
        if action != "close" {
            if action == "kill" {
                let id: i32 = fs::read_to_string(folders.profile().join("pid")).unwrap().parse().unwrap();
                assert!(id > 1);
                // SAFETY: this is the positive process number written by our stand-in.
                assert_eq!(unsafe { libc::kill(id, libc::SIGKILL) }, 0);
            } else {
                client.send(&ToEngine::Reload).unwrap();
            }
            while !matches!(next(), ToDesktop::Failed { .. }) {}
        }
        client.send(&ToEngine::Close).unwrap();
        assert_eq!(core.next_count(), 0);
    }
    drop(core);
    while program.0.try_wait().unwrap().is_none() {
        wait();
    }
    assert!(program.0.wait().unwrap().success());
    assert!(folders.profile().join("closed").exists());
}
