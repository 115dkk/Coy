//! The stand-in as the core runs it: a program with a line on its standard input.
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

mod support;

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use coy_frame_channel::{FrameReader, InputEvent};
use coy_page_link::{PageClient, ToDesktop};

use serde_json::json;
use support::{accept, follow, listen, profile};

const SOON: Duration = Duration::from_secs(5);

/// Ends with the test, however that ends.
struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(profile());
    }
}

impl Program {
    fn start(line: &str) -> Self {
        let name = format!("examples/stand-in{}", std::env::consts::EXE_SUFFIX);
        let test = std::env::current_exe().unwrap();
        let program: PathBuf = test.ancestors().map(|folder| folder.join(&name)).find(|path| path.is_file()).expect("cargo test builds the examples");
        let mut child = Command::new(program).stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(line.as_bytes()).unwrap();
        Self(child)
    }

    /// Whether it ended well, and what it said.
    fn ends(&mut self) -> (bool, String) {
        let deadline = Instant::now() + SOON;
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                let mut said = String::new();
                self.0.stderr.take().unwrap().read_to_string(&mut said).unwrap();
                return (status.success(), said);
            }
            assert!(Instant::now() < deadline, "the program goes on");
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Processor time in milliseconds so far.
    #[cfg(target_os = "linux")]
    fn spent(&self) -> u64 {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", self.0.id())).unwrap();
        // User and system time, in hundredths of a second, behind the name in brackets.
        stat.rsplit_once(')').unwrap().1.split_whitespace().skip(11).take(2).map(|ticks| ticks.parse::<u64>().unwrap()).sum::<u64>() * 10
    }
}

#[test]
fn it_shows_a_page_rests_and_goes_with_its_core() {
    let (listener, line) = listen();
    // What an engine that was killed leaves behind. No program has this number.
    #[cfg(target_os = "linux")]
    let left = std::env::temp_dir().join(format!("coy-frames-engine-{}-test", u32::MAX));
    #[cfg(target_os = "linux")]
    std::fs::write(&left, "").unwrap();
    let mut program = Program::start(&line);
    let mut core = accept(&listener);
    core.take_on();
    #[cfg(target_os = "linux")]
    assert!(!left.exists());
    let answer = core.attach(json!({"url": "http://localhost:3000/"}));
    assert_eq!(core.next_count(), 1);
    let (client, incoming) = PageClient::connect(answer["address"].as_str().unwrap(), answer["token"].as_str().unwrap());
    let said = follow(incoming);
    let Ok(ToDesktop::Ready { frames: name, .. }) = said.recv_timeout(SOON) else { panic!("not ready") };
    let mut frames = FrameReader::open(&name).unwrap();
    frames.send_input(&InputEvent::Resize { width: 1280, height: 900, scale_milli: 1000 }).unwrap();
    client.input_waits(1).unwrap();
    let deadline = Instant::now() + SOON;
    while frames.latest().is_none() {
        assert!(Instant::now() < deadline, "nothing is painted");
        thread::sleep(Duration::from_millis(5));
    }
    #[cfg(target_os = "linux")]
    {
        thread::sleep(Duration::from_millis(500));
        let before = program.spent();
        thread::sleep(Duration::from_secs(2));
        assert!(program.spent() - before <= 40, "a still page took {} ms of 2 s", program.spent() - before);
    }
    drop(core);
    assert_eq!(program.ends(), (true, String::new()));
    drop(frames);
    assert!(FrameReader::open(&name).is_err(), "the frames are still there");
}

#[test]
fn it_ends_with_a_reason_without_a_core() {
    let (listener, line) = listen();
    drop(listener);
    for line in [line, "nonsense\n".into(), String::new()] {
        let (well, said) = Program::start(&line).ends();
        assert!(!well && !said.is_empty() && !said.contains("secret"), "{said}");
    }
}
