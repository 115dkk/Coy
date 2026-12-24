use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::BuildHasher;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use coy_frame_channel::{FrameReader, InputEvent};
use coy_page_link::Folders;
use serde_json::Value;

use super::Probe;
use super::fixture::Server;
use super::metrics::{Arrivals, CLOSE, read_message};
use super::pixels::Picture;

fn nonce() -> String {
    format!("coy-{:016x}", RandomState::new().hash_one(std::process::id()))
}

// Only fixture events and driver descriptions belong in the evidence.
fn safe_text(text: &str) -> bool {
    text.len() <= 256
        && !text.contains('\\')
        && !text.split_whitespace().any(|word| word.starts_with('/') || word.contains(":/") || word.matches('/').count() > 1)
        && !text.chars().any(char::is_control)
}

/// Coy's data folder for the length of the test.
pub struct Data(PathBuf);
impl Data {
    pub fn create() -> Probe<Self> {
        let path = std::env::temp_dir().join(nonce());
        let builder = &mut fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&path).map_err(|_| "profile creation failed")?;
        Ok(Self(path))
    }

    /// The guest makes it, and the folders beside it.
    fn profile(&self) -> PathBuf {
        self.0.join("engine").join("profile")
    }
}
impl Drop for Data {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Process {
    child: Child,
    messages: Receiver<Value>,
    channel: String,
    reader: Option<FrameReader>,
    report_prefix: String,
}

impl Process {
    fn kill(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) && self.child.kill().is_ok() {
            let _ = self.child.wait();
        }
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        self.kill();
        self.reader.take();
    }
}

pub struct Session<'a> {
    server: &'a Server,
    profile: PathBuf,
    frames: PathBuf,
    process: Option<Process>,
    pub picture: Picture,
    pub reports: Vec<String>,
    pub gl: Value,
    /// What the guest says of its fence.
    pub fence: Value,
    pub peak: u64,
    pub deadline: Instant,
    sample: Option<Value>,
    serial: u64,
    watchdog: bool,
    closed: bool,
}

impl<'a> Session<'a> {
    pub fn new(server: &'a Server, data: &Data, deadline: Instant) -> Self {
        Self {
            server,
            profile: data.profile(),
            frames: Folders::of_data(&data.0).frames(),
            process: None,
            picture: Picture::default(),
            reports: vec![],
            gl: Value::Null,
            fence: Value::Null,
            peak: 0,
            deadline,
            sample: None,
            serial: 0,
            watchdog: false,
            closed: false,
        }
    }

    pub fn launch(&mut self, run: u8) -> Probe<()> {
        self.process.take();
        if Instant::now() >= self.deadline {
            return Err("deadline before launch");
        }
        self.reports.clear();
        self.picture = Picture::default();
        self.watchdog = false;
        self.closed = false;
        let channel = nonce();
        let mut child = Command::new(std::env::current_exe().map_err(|_| "cannot locate executable")?)
            .arg("--guest")
            .arg(&channel)
            .arg(format!("{}/?{run}", self.server.origin))
            .arg(&self.profile)
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| "spawn failed")?;
        let output = child.stdout.take().expect("the output is a pipe");
        let (send, messages) = mpsc::channel();
        self.process = Some(Process { child, messages, channel, reader: None, report_prefix: format!("{run} ") });
        thread::Builder::new()
            .name("telemetry".into())
            .spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    if let Some(data) = read_message(&line)
                        && send.send(data).is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|_| "telemetry thread failed")?;
        Ok(())
    }

    fn messages(&mut self) -> Probe<()> {
        let p = self.process.as_ref().ok_or("guest not running")?;
        for s in self.server.reports.try_iter().take(128) {
            if let Some(event) = s.strip_prefix(&p.report_prefix).filter(|e| safe_text(e)) {
                self.reports.push(event.to_string());
            }
        }
        for data in p.messages.try_iter() {
            if let Some(gl) = data.get("gl") {
                self.gl = serde_json::json!({});
                for key in ["vendor", "renderer", "version"] {
                    self.gl[key] = match gl[key].as_str() {
                        Some(text) if safe_text(text) => Value::from(text),
                        _ => Value::Null,
                    };
                }
            }
            if let Some(fence) = data.get("fence") {
                self.fence = fence.clone();
            }
            if let Some(peak) = data["peak_bytes"].as_u64() {
                self.peak = self.peak.max(peak);
            }
            if data["id"].as_u64() == Some(self.serial) {
                self.sample = Some(data.clone());
            }
            if data["closed"] == true {
                self.closed = true;
            }
            if data["drops"].as_u64().unwrap_or(0) > 0 {
                return Err("input ring overflow");
            }
            if let Some(stage) = data["error"].as_str() {
                return Err(match stage {
                    "software context" => "software context creation failed",
                    "make current" => "make current failed",
                    "channel creation" => "channel creation failed",
                    "folders" => "the engine's folders cannot be made",
                    _ => "guest reported an error",
                });
            }
        }
        Ok(())
    }

    fn poll(&mut self, arrivals: Option<&mut Arrivals>) -> Probe<()> {
        self.messages()?;
        let p = self.process.as_mut().ok_or("guest not running")?;
        if p.child.try_wait().map_err(|_| "child status failed")?.is_some() {
            return Err("guest exited unexpectedly");
        }
        if p.reader.is_none() {
            p.reader = FrameReader::open(&self.frames, &p.channel).ok();
        }
        if let Some(reader) = &mut p.reader {
            if self.watchdog && reader.writer_silence_micros() > 5_000_000 {
                self.process.take();
                return Err("heartbeat stopped; guest killed");
            }
            if let Some(frame) = reader.latest() {
                self.watchdog = true;
                let at = Instant::now();
                let copy = self.picture.copy(frame);
                if let Some(arrivals) = arrivals {
                    arrivals.add(at, copy);
                }
            }
        }
        Ok(())
    }

    pub fn wait(&mut self, seconds: u64, mut ready: impl FnMut(&Self) -> bool) -> Probe<()> {
        let end = self.deadline.min(Instant::now() + Duration::from_secs(seconds));
        loop {
            self.poll(None)?;
            if ready(self) {
                return Ok(());
            }
            if Instant::now() >= end {
                if !self.watchdog && self.process.as_ref().and_then(|p| p.reader.as_ref()).is_none_or(|r| r.writer_silence_micros() > 5_000_000) {
                    self.process.take();
                    return Err("startup timeout; guest killed");
                }
                return Err("timed out waiting for observation");
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn event(&mut self, from: usize, expected: &str) -> Probe<()> {
        self.wait(4, |s| s.reports[from..].iter().any(|e| e == expected))
    }

    pub fn send(&mut self, event: InputEvent) -> Probe<()> {
        if Instant::now() >= self.deadline {
            return Err("step deadline");
        }
        self.process.as_mut().and_then(|p| p.reader.as_mut()).ok_or("channel unavailable")?.send_input(&event).map_err(|_| "input failed")
    }

    pub fn click(&mut self, x: f32, y: f32) -> Probe<()> {
        self.send(InputEvent::PointerMove { x, y })?;
        self.send(InputEvent::PointerDown { x, y, button: 0, clicks: 1 })?;
        self.send(InputEvent::PointerUp { x, y, button: 0 })
    }

    pub fn key(&mut self, key: &str) -> Probe<()> {
        self.send(InputEvent::KeyDown { key: key.into(), text: None, modifiers: 0 })?;
        self.send(InputEvent::KeyUp { key: key.into(), modifiers: 0 })
    }

    pub fn sample(&mut self) -> Probe<Value> {
        self.serial += 1;
        self.sample = None;
        self.send(InputEvent::Ping { sent_at_micros: self.serial })?;
        self.wait(5, |s| s.sample.is_some())?;
        self.sample.take().ok_or("no sample")
    }

    pub fn measure(&mut self, seconds: u64) -> Probe<Value> {
        let mut arrivals = Arrivals::default();
        let before = self.sample()?;
        let start = Instant::now();
        let end = start + Duration::from_secs(seconds);
        if end > self.deadline {
            return Err("not enough time for sample");
        }
        while Instant::now() < end {
            self.poll(Some(&mut arrivals))?;
            thread::sleep(Duration::from_millis(1));
        }
        let elapsed = start.elapsed();
        let after = self.sample()?;
        Ok(arrivals.result(elapsed, &before, after))
    }

    pub fn close(&mut self) -> Probe<u128> {
        let start = Instant::now();
        let end = self.deadline.min(start + Duration::from_secs(10));
        self.send(InputEvent::Ping { sent_at_micros: CLOSE })?;
        while Instant::now() < end {
            self.messages()?;
            if let Some(status) = self.process.as_mut().ok_or("guest not running")?.child.try_wait().map_err(|_| "cannot wait for guest")? {
                if !status.success() {
                    return Err("guest exit failed");
                }
                if self.closed {
                    self.process.take();
                    return Ok(start.elapsed().as_millis());
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        self.process.take();
        Err("shutdown timeout; guest killed")
    }

    pub fn crash(&mut self) -> Probe<()> {
        let mut p = self.process.take().ok_or("guest unavailable")?;
        if p.child.try_wait().map_err(|_| "status failed")?.is_some() {
            return Err("guest exited before kill");
        }
        p.child.kill().map_err(|_| "kill failed")?;
        p.child.wait().map_err(|_| "wait after kill failed")?;
        Ok(())
    }
}
