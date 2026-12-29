//! The engine's process in the self test: one page on a frame channel, driven by the test's own process, and behind the same fence as an engine of
//! the core's. It has no core and no link, and tells what it measures on its standard output.
use std::net::IpAddr;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use coy_engine_host::self_test::metrics::{CLOSE, Order, emit, peak_bytes};
use coy_engine_host::self_test::pixels::LARGE;
use coy_engine_host::self_test::reach::{Part, STREET};
use coy_engine_host::{Engine, EngineError, Page, Size, Tell, ToDesktop, confine, prove};
use coy_frame_channel::{FrameWriter, InputEvent};
use serde_json::json;
use url::Url;

use crate::adapter::ServoEngine;

/// The rule of the guest that shows the web. The pages of the test lie on this computer, so one address of it is let through. This and the guest
/// without a rule are the only engines that have another rule than their own, and nothing that the core or a page says leads here.
fn lets_the_test_through(address: IpAddr) -> bool {
    address == IpAddr::V4(STREET) || coy_engine_reach::lets_through(address)
}

pub fn run(part: Part, name: &str, url: &str, profile: &Path) -> Result<(), EngineError> {
    let shows = part.shows();
    let failed = |what: &str| EngineError(what.into());
    let confined = confine(profile, shows, &[]).map_err(|_| failed("folders"))?;
    emit(match &confined.fence {
        Ok(how) => json!({"fence":{"holds":true,"how":how}}),
        Err(why) => json!({"fence":{"holds":false,"why":why}}),
    });
    let deadline = Instant::now() + Duration::from_secs(480);
    let mut writer = FrameWriter::create(&confined.folders.frames(), name, LARGE.0, LARGE.1).map_err(|_| failed("channel creation"))?;
    let (tx, rx) = mpsc::sync_channel(1);
    let rule = (part == Part::Web).then_some(lets_the_test_through as fn(IpAddr) -> bool);
    let mut engine = ServoEngine::with_rule(rule, shows, profile, move || {
        let _ = tx.try_send(());
    })?;
    if part == Part::Web {
        let proof = prove(|url| engine.connects(url));
        emit(json!({"proof":{"holds":proof.is_ok(),"why":proof.err()}}));
    }
    let url = Url::parse(url).map_err(|_| failed("fixture URL"))?;
    if let Some(done) = coy_engine_host::self_test::sign_in::guest(&mut engine, &url) {
        return done;
    }
    if part == Part::Here && url.query() == Some("agent") {
        return coy_engine_host::self_test::agent::guest(&mut engine, &url, &mut writer);
    }
    let tell = Tell::of(shows);
    let mut page = engine.open(&url, tell.clone())?;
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
                InputEvent::Ping { sent_at_micros: ping } => match Order::of(ping) {
                    Some(Order::ScrollTo { x, y }) => page.scroll_to(x.into(), y.into()),
                    Some(Order::Zoom { percent }) => page.zoom(percent),
                    None => page.times.sample(ping),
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
            page.times.spin.add(start.elapsed());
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
                _ => {}
            }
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
