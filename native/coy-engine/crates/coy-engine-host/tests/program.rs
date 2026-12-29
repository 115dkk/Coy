//! The stand-in as the core runs it: a program with a line on its standard input.
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

mod support;

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use coy_frame_channel::{FrameReader, InputEvent};
use coy_page_link::{Folders, PageClient, Shows, ToDesktop};

use serde_json::json;
use support::{accept, data, follow, listen, listen_for};

const SOON: Duration = Duration::from_secs(30);

/// What it says first, for the core's log. Only where a system has no fence for it does it go on without one.
const BEHIND: &str = "INFO the engine is behind its fence: ";

/// Ends with the test, however that ends, and its data folder goes with it.
struct Program(Child, PathBuf);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

impl Program {
    fn start(line: &str, data: PathBuf) -> Self {
        let name = format!("examples/stand-in{}", std::env::consts::EXE_SUFFIX);
        let test = std::env::current_exe().unwrap();
        let program: PathBuf = test.ancestors().map(|folder| folder.join(&name)).find(|path| path.is_file()).expect("cargo test builds the examples");
        let mut child = Command::new(program).stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(line.as_bytes()).unwrap();
        Self(child, data)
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
    let data = data("a-page");
    let folders = Folders::of_data(&data);
    let (listener, line) = listen(&data);
    // What an engine that was killed leaves behind.
    let left = folders.frames().join("coy-frames-engine-1-left");
    std::fs::create_dir_all(folders.frames()).unwrap();
    std::fs::write(&left, "").unwrap();
    let mut program = Program::start(&line, data);
    let mut core = accept(&listener);
    core.take_on(Shows::Here);
    assert!(!left.exists());
    #[cfg(target_os = "linux")]
    assert!(folders.profile().join("own-cache/fonts.conf").is_file());
    let answer = core.attach(json!({"url": "http://localhost:3000/"}));
    assert_eq!(core.next_count(), 1);
    let (client, incoming) = PageClient::connect(answer["address"].as_str().unwrap(), answer["token"].as_str().unwrap());
    let said = follow(incoming);
    let Ok(ToDesktop::Ready { frames: name, .. }) = said.recv_timeout(SOON) else { panic!("not ready") };
    let mut frames = FrameReader::open(&folders.frames(), &name).unwrap();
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
    let (well, said) = program.ends();
    assert!(well && said.starts_with(BEHIND) && said.trim_end().lines().count() == 1, "{said}");
    drop(frames);
    assert!(FrameReader::open(&folders.frames(), &name).is_err(), "the frames are still there");
}

/// As the core starts them. The two have a folder of Coy's in common and nothing else.
#[test]
fn two_engines_run_side_by_side_and_each_has_its_own_folders() {
    let data = data("two");
    let engines = [Shows::Here, Shows::Web].map(|shows| {
        let (listener, line) = listen_for(&data, shows);
        let program = Program::start(&line, data.clone());
        let mut core = accept(&listener);
        core.take_on(shows);
        (shows, core, program)
    });
    let mut frames = Vec::new();
    let mut engines = engines.map(|(shows, mut core, program)| {
        let url = if shows == Shows::Web { "https://example.com/" } else { "http://localhost:3000/" };
        let answer = core.attach(json!({"url": url, "engine": shows}));
        let (client, incoming) = PageClient::connect(answer["address"].as_str().unwrap(), answer["token"].as_str().unwrap());
        let said = follow(incoming);
        let Ok(ToDesktop::Ready { frames: name, .. }) = said.recv_timeout(SOON) else { panic!("not ready") };
        FrameReader::open(&Folders::of(&data, shows).frames(), &name).unwrap();
        frames.push(name);
        (core, program, client)
    });
    assert!(FrameReader::open(&Folders::of(&data, Shows::Here).frames(), &frames[1]).is_err(), "the web's frames are in the other's folder");
    for (core, program, _) in &mut engines {
        core.socket.close(None).unwrap();
        while core.socket.read().is_ok() {}
        let (well, said) = program.ends();
        // On a system without a fence the second one does not get as far as this.
        assert!(well && said.starts_with(BEHIND), "{said}");
    }
}

#[cfg(windows)]
#[test]
fn only_the_web_stops_when_windows_cannot_fence_the_engine() {
    for shows in [Shows::Here, Shows::Web] {
        let data = data("no-fence");
        let (listener, line) = listen_for(&data, shows);
        drop(listener);
        // A directory in place of the lock prevents the fence from setting rights.
        std::fs::create_dir_all(data.join("engine/engine-rights.lock")).unwrap();
        let (_, said) = Program::start(&line, data).ends();
        if shows == Shows::Here {
            assert!(said.contains("WARN the engine has no fence"), "{said}");
        } else {
            assert!(said.contains("without one it does not show the web"), "{said}");
        }
    }
}

#[test]
fn it_ends_with_a_reason_without_a_core() {
    let data = data("no-core");
    let (listener, line) = listen(&data);
    drop(listener);
    for line in [line, "nonsense\n".into(), String::new()] {
        let (well, said) = Program::start(&line, data.clone()).ends();
        assert!(!well && !said.replace(BEHIND, "").is_empty() && !said.contains("secret"), "{said}");
    }
}
