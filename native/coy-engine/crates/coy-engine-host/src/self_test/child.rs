use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::BuildHasher;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use coy_frame_channel::{FrameReader, InputEvent};
use coy_page_link::{Extent, Folders, Shows};
use serde_json::Value;

use super::Probe;
use super::fixture::Server;
use super::metrics::{Arrivals, CLOSE, Order, read_message};
use super::pixels::Picture;
use super::reach::Part;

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

    /// A guest makes them.
    pub fn folders(&self, shows: Shows) -> Folders {
        Folders::of(&self.0, shows)
    }
}
impl Drop for Data {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A guest.
pub struct Process {
    child: Child,
    pub messages: Receiver<Value>,
    channel: String,
    reader: Option<FrameReader>,
    pub(super) deadline: Option<Instant>,
}

impl Process {
    /// `hosts` is a table of names for Servo, in place of asking anybody for them.
    pub fn start(part: Part, url: &str, profile: &Path, hosts: Option<&Path>) -> Probe<Self> {
        let channel = nonce();
        let mut guest = Command::new(std::env::current_exe().map_err(|_| "cannot locate executable")?);
        guest.arg("--guest").arg(part.name()).arg(&channel).arg(url).arg(profile);
        if let Some(hosts) = hosts {
            // A proxy would be asked for them otherwise.
            guest.env("HOST_FILE", hosts);
            for proxy in ["http_proxy", "HTTP_PROXY", "https_proxy", "HTTPS_PROXY"] {
                guest.env_remove(proxy);
            }
        }
        Self::spawn(guest, channel)
    }

    pub(super) fn spawn(mut guest: Command, channel: String) -> Probe<Self> {
        let mut child = guest.stdin(Stdio::null()).stderr(Stdio::inherit()).stdout(Stdio::piped()).spawn().map_err(|_| "spawn failed")?;
        let output = child.stdout.take().expect("the output is a pipe");
        let (send, messages) = mpsc::channel();
        let process = Self { child, messages, channel, reader: None, deadline: None };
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
        Ok(process)
    }

    /// The channel that it paints into, in the folder of its engine. None until it is there.
    pub fn reader(&mut self, frames: &Path) -> Option<&mut FrameReader> {
        if self.reader.is_none() {
            self.reader = FrameReader::open(frames, &self.channel).ok();
        }
        self.reader.as_mut()
    }

    pub fn has_ended(&mut self) -> Probe<bool> {
        Ok(self.child.try_wait().map_err(|_| "child status failed")?.is_some())
    }

    /// The next guest uses the same folder, so wait until this one is gone even after a kill.
    pub fn finish(&mut self, deadline: Instant, kill: bool) -> Probe<()> {
        if kill {
            if self.has_ended()? {
                return Err("guest exited before kill");
            }
            self.child.kill().map_err(|_| "kill failed")?;
        }
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait().map_err(|_| "child status failed")? {
                return match (kill, status.success()) {
                    (true, true) => Err("guest ended cleanly instead of being killed"),
                    (false, false) => Err("guest did not end well"),
                    _ => Ok(()),
                };
            }
            thread::sleep(deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(5)));
        }
        Err("guest exit deadline")
    }

    fn kill(&mut self) {
        if let Some(deadline) = self.deadline {
            // A missing reply may already have used all the time for this step.
            let _ = self.finish(deadline, true);
        } else if matches!(self.child.try_wait(), Ok(None)) && self.child.kill().is_ok() {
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
    pub(super) server: &'a Server,
    pub data: &'a Data,
    profile: PathBuf,
    frames: PathBuf,
    process: Option<Process>,
    /// What the reports of its page begin with.
    report_prefix: String,
    pub picture: Picture,
    pub reports: Vec<String>,
    pub gl: Value,
    /// What the guest says of its fence.
    pub fence: Value,
    /// What it said last of how large its page is and what of it is seen.
    pub extent: Option<Extent>,
    pub peak: u64,
    pub deadline: Instant,
    sample: Option<Value>,
    serial: u64,
    watchdog: bool,
    closed: bool,
}

impl<'a> Session<'a> {
    pub fn new(server: &'a Server, data: &'a Data, deadline: Instant) -> Self {
        let folders = data.folders(Shows::Here);
        Self {
            server,
            data,
            profile: folders.profile(),
            frames: folders.frames(),
            process: None,
            report_prefix: String::new(),
            picture: Picture::default(),
            reports: vec![],
            gl: Value::Null,
            fence: Value::Null,
            extent: None,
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
        self.extent = None;
        self.picture = Picture::default();
        self.watchdog = false;
        self.closed = false;
        self.report_prefix = format!("{run} ");
        self.process = Some(Process::start(Part::Here, &format!("{}/?{run}", self.server.origin), &self.profile, None)?);
        Ok(())
    }

    fn messages(&mut self) -> Probe<()> {
        let p = self.process.as_ref().ok_or("guest not running")?;
        for s in self.server.reports.try_iter().take(128) {
            if let Some(event) = s.strip_prefix(&self.report_prefix).filter(|e| safe_text(e)) {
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
            if let Some(extent) = data.get("extent") {
                self.extent = serde_json::from_value(extent.clone()).ok();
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
        if p.has_ended()? {
            return Err("guest exited unexpectedly");
        }
        if let Some(reader) = p.reader(&self.frames) {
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

    pub fn order(&mut self, order: Order) -> Probe<()> {
        self.send(InputEvent::Ping { sent_at_micros: order.ping() })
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
        self.process.take().ok_or("guest unavailable")?.finish(self.deadline, true)
    }
}
