//! The same steps as Servo, with the host's street and house in the proxy, never in a run for the core.
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use coy_engine_host::self_test::metrics::{CLOSE, Order, emit, peak_bytes};
use coy_engine_host::self_test::pixels::LARGE;
use coy_engine_host::self_test::reach::Part;
use coy_engine_host::{Engine, EngineError, Page, Painted, Size, Tell, ToDesktop, for_child};
use coy_frame_channel::{FrameWriter, InputEvent};
use serde_json::json;
use url::Url;

use crate::engine::Gecko;

pub fn run(part: Part, name: &str, url: &str, profile: &Path) -> Result<(), EngineError> {
    let shows = part.shows();
    let failed = |what: &str| EngineError(what.into());
    let (folders, _lock) = for_child(profile).map_err(|_| failed("folders"))?;
    let folder = std::env::var_os("COY_GECKO_DIR").ok_or_else(|| failed("set COY_GECKO_DIR to Gecko's folder"))?;
    let deadline = Instant::now() + Duration::from_secs(480);
    let (tx, rx) = mpsc::sync_channel(1);
    let (mut engine, how) = Gecko::new(
        Path::new(&folder),
        profile,
        coy_engine_fence::Kind::Gecko,
        Some(part),
        std::sync::Arc::new(move || {
            let _ = tx.try_send(());
        }),
    )?;
    emit(json!({"fence":{"holds":true,"how":how}}));
    let mut writer = FrameWriter::create(&folders.frames(), name, LARGE.0, LARGE.1).map_err(|_| failed("channel creation"))?;
    let mut times = coy_engine_host::self_test::metrics::Timings::default();
    if part == Part::Web {
        let proof = engine.prove();
        emit(json!({"proof":{"holds":proof.is_ok(),"why":proof.err()}}));
    }
    let url = Url::parse(url).map_err(|_| failed("fixture URL"))?;
    if let Some(done) = coy_engine_host::self_test::sign_in::guest(&mut engine, &url) {
        return done;
    }
    if part == Part::Here && url.query() == Some("agent") {
        let second = crate::link::random().map_err(|_| failed("second name"))?;
        let mut other = FrameWriter::create(&folders.frames(), &second, 1600, 1000).map_err(|_| failed("second channel"))?;
        return coy_engine_host::self_test::agent::gecko(&mut engine, &url, &mut writer, &mut other);
    }
    let tell = Tell::of(shows);
    let mut page = engine.open(&url, tell.clone())?;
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
                InputEvent::Ping { sent_at_micros: ping } => match Order::of(ping) {
                    Some(Order::ScrollTo { x, y }) => page.scroll_to(x.into(), y.into()),
                    Some(Order::Zoom { percent }) => page.zoom(percent),
                    None => times.sample(ping),
                },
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
            times.spin.add(start.elapsed());
            spin_by = start + page.pace().unwrap_or(Duration::from_millis(250));
        }
        let (facts, said) = tell.take();
        if let Some(missing) = facts.and_then(|facts| facts.missing) {
            emit(json!({"missing":missing}));
        }
        for message in said {
            match message {
                ToDesktop::Elsewhere { url } => emit(json!({"elsewhere":url})),
                ToDesktop::Extent(extent) => emit(json!({"extent":extent})),
                ToDesktop::Failed { why, .. } => return Err(EngineError(why)),
                _ => {}
            }
        }
        let before = Instant::now();
        if page.paint(&mut writer)? == Painted::Frame {
            times.paint.add(before.elapsed());
        }
        // The mapping has no wake primitive. Bound the time to the next input poll.
        let wait = spin_by.saturating_duration_since(Instant::now()).min(Duration::from_millis(8));
        woken = rx.recv_timeout(wait).is_ok();
    }
    drop(page);
    drop(engine);
    emit(json!({"closed":true,"peak_bytes":peak_bytes(),"drops":writer.dropped_input()}));
    Ok(())
}
