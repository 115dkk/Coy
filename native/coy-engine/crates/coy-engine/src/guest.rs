//! The engine's process in the self test: one page on a frame channel, driven by the test's own process, and behind the same fence as an engine of
//! the core's. It has no core and no link, and tells what it measures on its standard output.
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use coy_engine_host::self_test::metrics::{CLOSE, emit, peak_bytes};
use coy_engine_host::self_test::pixels::LARGE;
use coy_engine_host::{Engine, EngineError, Page, Size, Tell, confine};
use coy_frame_channel::{FrameWriter, InputEvent};
use serde_json::json;
use url::Url;

use crate::adapter::ServoEngine;

pub fn run(name: &str, url: &str, profile: &Path) -> Result<(), EngineError> {
    let failed = |what: &str| EngineError(what.into());
    let confined = confine(profile, &[]).map_err(|_| failed("folders"))?;
    emit(match &confined.fence {
        Ok(how) => json!({"fence":{"holds":true,"how":how}}),
        Err(why) => json!({"fence":{"holds":false,"why":why}}),
    });
    let deadline = Instant::now() + Duration::from_secs(480);
    let mut writer = FrameWriter::create(&confined.folders.frames(), name, LARGE.0, LARGE.1).map_err(|_| failed("channel creation"))?;
    let (tx, rx) = mpsc::sync_channel(1);
    let mut engine = ServoEngine::new(profile, move || {
        let _ = tx.try_send(());
    });
    let url = Url::parse(url).map_err(|_| failed("fixture URL"))?;
    let mut page = engine.open(&url, Tell::default())?;
    let [vendor, renderer, version] = page.gl();
    emit(json!({"gl":{"vendor":vendor,"renderer":renderer,"version":version}}));
    page.visible(true);
    page.focus(true);
    let mut spin_by = Instant::now();
    let mut woken = true;
    'owner: loop {
        if Instant::now() >= deadline {
            return Err(failed("guest deadline"));
        }
        writer.heartbeat();
        for event in writer.drain_input() {
            match event {
                InputEvent::Ping { sent_at_micros: CLOSE } => break 'owner,
                InputEvent::Ping { sent_at_micros: id } => page.times.sample(id),
                InputEvent::Resize { width, height, scale_milli } => {
                    page.resize(Size { width, height, scale: scale_milli as f32 / 1000. });
                    woken = true;
                }
                other => {
                    page.input(other);
                    woken = true;
                }
            }
        }
        if woken || Instant::now() >= spin_by {
            let start = Instant::now();
            engine.turn();
            page.times.spin.add(start.elapsed());
            spin_by = start + page.pace().unwrap_or(Duration::from_millis(250));
        }
        page.paint(&mut writer)?;
        // The mapping has no wake primitive. Bound the time to the next input poll.
        let wait = spin_by.saturating_duration_since(Instant::now()).min(Duration::from_millis(8));
        woken = rx.recv_timeout(wait).is_ok();
    }
    drop(page);
    drop(engine);
    emit(json!({"closed":true,"peak_bytes":peak_bytes(),"drops":writer.dropped_input()}));
    Ok(())
}
