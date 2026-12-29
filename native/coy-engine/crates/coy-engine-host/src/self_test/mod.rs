//! `coy-engine --self-test <folder>`: whether the engine paints a page without a window, takes keys and Korean, and how fast it is. The page
//! is one of the test's own, served on this computer, and the engine runs in a second process (`--guest`) that this one drives over a frame
//! channel. README.md says what the evidence means.
#![allow(clippy::print_stdout, reason = "it says how each step went, and its guest reports over a pipe")]

pub mod agent;
mod child;
mod fixture;
pub mod metrics;
pub mod pixels;
pub mod reach;
pub mod sign_in;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use coy_frame_channel::InputEvent;
use serde_json::{Value, json};

use child::{Data, Session};
use coy_page_link::Extent;
use fixture::Server;
use metrics::Order;
use pixels::{Hint, LARGE, SMALL};

pub type Probe<T> = Result<T, &'static str>;

const STEPS: [(&str, bool, u64); 17] = [
    ("start", true, 75),
    // The guest goes behind the fence as an engine does and tries each thing that it must not be able to do. A build whose fence does not hold,
    // or that has none, is noticed here.
    ("fence", true, 5),
    ("corners", true, 8),
    ("text", true, 5),
    // What Servo keeps switched off and the adapter switches on. GitHub is dead without the first of them.
    ("features", true, 6),
    ("pointer and keys", true, 16),
    ("Hangul", false, 40),
    // The faint words in an empty field are no selection, and the cursor stands before them.
    ("hint", true, 12),
    ("wheel", true, 10),
    // The bars of the desktop: the page tells how large it is, goes to a place, down and across, and is laid out at another size.
    ("extent", true, 40),
    ("speed", false, 85),
    ("resize and scale", false, 20),
    ("profile", true, 180),
    // What a person takes over from their own Firefox is there after the engine has ended, and gone after they have taken it away.
    ("signIn", true, 150),
    // A second guest, which shows the web, and a server of this computer that nobody may come to.
    ("reach", true, 60),
    ("agent", true, 90),
    ("memory", false, 1),
];

fn passed(results: &Value) -> bool {
    let Some(rows) = results["steps"].as_array() else {
        return false;
    };
    rows.len() == STEPS.len()
        && rows.iter().zip(STEPS).all(|(row, (name, needed, _))| {
            row["name"] == name && row["ok"].as_bool().is_some_and(|ok| ok || !needed) && row["ms"].is_u64() && row.get("detail").is_some()
        })
}

fn observation<T: Into<Value>>(result: Probe<T>) -> Value {
    match result {
        Ok(value) => value.into(),
        Err(e) => json!({"error":e}),
    }
}

fn pointer(s: &mut Session) -> Probe<()> {
    let start = s.reports.len();
    s.click(130., 200.)?;
    s.event(start, "click 130 200 field")?;
    for key in ["a", "b", "c"] {
        s.key(key)?;
    }
    s.event(start, "field input abc")?;
    let from = s.reports.len();
    s.key("Backspace")?;
    s.event(from, "field input ab")?;
    Ok(())
}

fn composition_ok(events: &[String], id: &str) -> bool {
    let prefix = format!("{id} ");
    let values: Vec<_> = events.iter().filter_map(|e| e.strip_prefix(&prefix)).collect();
    let composition: Vec<_> = values.iter().copied().filter(|s| s.starts_with("composition")).collect();
    composition == ["compositionstart ", "compositionupdate ㅎ", "compositionupdate 하", "compositionupdate 한", "compositionend 한"]
        && values.contains(&"input 한글")
        && values.last() == Some(&"value 한글")
}

fn compose(s: &mut Session, id: &str, y: u32) -> Probe<bool> {
    let start = s.reports.len();
    s.click(500., 280.)?;
    s.event(start, "cleared")?;
    s.click(130., y as f32)?;
    s.event(start, &format!("click 130 {y} {id}"))?;
    for text in ["ㅎ", "하", "한"] {
        s.send(InputEvent::ImeUpdate { text: text.into(), selection: None })?;
    }
    for text in ["한", "글"] {
        s.send(InputEvent::ImeCommit { text: text.into() })?;
    }
    // A read after the last input also catches text inserted twice.
    s.event(start, &format!("{id} input 한글"))?;
    s.click(500., 360.)?;
    s.event(start, "read")?;
    Ok(composition_ok(&s.reports[start..], id))
}

/// Servo 0.9 took the cursor in an empty field for a selection of everything, and painted the words that stand there as selected
/// (vendor/servo-script; seen on GitHub on 2026-12-29).
fn hint(s: &mut Session) -> Probe<()> {
    let start = s.reports.len();
    s.click(130., 524.)?;
    s.event(start, "click 130 524 hint")?;
    s.wait(4, |s| s.picture.hint().focused)?;
    // It comes with the focus, or not at all.
    s.wait(4, |s| s.picture.hint().cursor)?;
    let Hint { letters, selected, .. } = s.picture.hint();
    if letters < 60 {
        Err("the words are missing")
    } else if selected > 200 {
        Err("the words are painted as selected")
    } else {
        Ok(())
    }
}

fn wheel(s: &mut Session) -> Probe<u32> {
    let from = s.reports.len();
    let before = s.picture.marker(0);
    s.send(InputEvent::PointerMove { x: 750., y: 450. })?;
    s.send(InputEvent::Scroll { x: 750., y: 450., dx: 0., dy: -160. })?;
    let mut y = 0;
    s.wait(8, |s| {
        y = s.reports[from..].iter().rev().find_map(|e| e.strip_prefix("scroll ")?.parse::<u32>().ok()).unwrap_or(0);
        y > 0 && s.picture.marker(y) && !s.picture.marker(0)
    })?;
    if !before {
        return Err("marker missing before scroll");
    }
    Ok(y)
}

/// The page is asked by a script how large it is, for Servo does not say it. So this is where it shows whether that script still does with a new Servo
/// what the host takes it for.
fn extent(s: &mut Session) -> Probe<()> {
    let whole = Extent { x: 0., y: 0., width: 3000., height: 4000., view_width: SMALL.0 as f32, view_height: SMALL.1 as f32, percent: 100 };
    let stands = |s: &Session, wanted: Extent| s.extent == Some(wanted);
    s.order(Order::ScrollTo { x: 0, y: 0 })?;
    s.wait(5, |s| stands(s, whole) && s.picture.marker(0)).map_err(|_| "the extent was not told")?;
    s.order(Order::ScrollTo { x: 1000, y: 1200 })?;
    s.wait(5, |s| stands(s, Extent { x: 1000., y: 1200., ..whole }) && s.picture.far(1000, 1200)).map_err(|_| "it did not go to the place")?;
    // It stays there, and whoever asked hears of it all the same.
    s.extent = None;
    s.order(Order::ScrollTo { x: 1000, y: 1200 })?;
    s.wait(5, |s| s.extent.is_some()).map_err(|_| "there was no answer")?;
    s.send(InputEvent::Scroll { x: 750., y: 450., dx: -160., dy: 0. })?;
    s.wait(5, |s| s.extent.is_some_and(|extent| extent.x > 1000. && extent.y == 1200. && s.picture.far(extent.x as u32, 1200)))
        .map_err(|_| "the wheel did not go across")?;
    // There is no place beyond the last one.
    s.order(Order::ScrollTo { x: 9000, y: 9000 })?;
    s.wait(5, |s| stands(s, Extent { x: 1720., y: 3100., ..whole })).map_err(|_| "it did not stop at the end")?;
    s.order(Order::Zoom { percent: 200 })?;
    let twice = |extent: Extent| extent.percent == 200 && (extent.view_width, extent.view_height) == (640., 450.);
    s.wait(5, |s| s.extent.is_some_and(twice)).map_err(|_| "it was not laid out at another size")?;
    s.order(Order::Zoom { percent: 100 })?;
    s.order(Order::ScrollTo { x: 0, y: 0 })?;
    s.wait(5, |s| stands(s, whole) && s.picture.marker(0)).map_err(|_| "it did not come back")
}

fn resize(s: &mut Session, size: (u32, u32), scale_milli: u32) -> Probe<()> {
    s.send(InputEvent::Resize { width: size.0, height: size.1, scale_milli })?;
    s.wait(7, |s| s.picture.size == size)
}

fn css_matches(event: &str, dpr: f64) -> bool {
    let Some(values) = event.strip_prefix("resize ") else {
        return false;
    };
    let mut words = values.split_whitespace();
    let mut next = || words.next().and_then(|s| s.parse::<f64>().ok());
    let (Some(w), Some(h), Some(d)) = (next(), next(), next()) else {
        return false;
    };
    // Servo truncates fractional innerWidth/Height; some ports round to the nearest pixel.
    (w - 1000.0 / dpr).abs() < 1.0 && (h - 700.0 / dpr).abs() < 1.0 && (d - dpr).abs() < 0.001
}

fn scale(s: &mut Session, milli: u32, dpr: f64) -> Value {
    let start = s.reports.len();
    let result = resize(s, (1000, 700), milli)
        .and_then(|_| s.wait(7, |s| s.picture.scaled(milli) && s.picture.corners() && s.reports[start..].iter().any(|event| css_matches(event, dpr))));
    let sizes: Vec<_> = s.reports[start..].iter().filter(|e| e.starts_with("resize ")).collect();
    json!({"ok":result.is_ok(),"error":result.err(),"reports":sizes,"rgba":s.picture.samples()})
}

fn toggle(s: &mut Session, on: bool) -> Probe<()> {
    let start = s.reports.len();
    s.click(500., 200.)?;
    s.event(start, if on { "animation true" } else { "animation false" })
}

fn speed(s: &mut Session) -> (bool, Value) {
    let on = toggle(s, true);
    let small = observation(on.and_then(|_| s.measure(10)));
    let large = observation(resize(s, LARGE, 1000).and(on).and_then(|_| s.measure(10)));
    let off = toggle(s, false);
    let idle = observation(off.and_then(|_| {
        let settle = Instant::now() + Duration::from_millis(800);
        s.wait(2, |_| Instant::now() >= settle)?;
        s.measure(5)
    }));
    let ok = [&small, &large].iter().all(|v| v["p5_fps"].is_number()) && idle["frames"] == 0 && idle["guest"]["cpu_ms"].is_number();
    (ok, json!({"1280x900":small,"2560x1800":large,"idle":idle,"animation_on_error":on.err(),"animation_off_error":off.err()}))
}

fn storage(s: &mut Session) -> Probe<Value> {
    s.wait(35, |s| s.reports.iter().any(|e| e.starts_with("localStorage ")))?;
    let value = |prefix: &str| s.reports.iter().find_map(|e| e.strip_prefix(prefix));
    let cookies = value("cookie ").ok_or("no cookie report")?;
    let has = |name: &str| cookies.split(';').any(|c| c.trim() == name);
    Ok(json!({"persistent":has("persistent=yes"),"session":has("session=yes"),"crash":has("crash=yes"),
        "cookies_available":cookies!="unavailable", 
            "localStorage":match value("localStorage "){Some("saved")=>"saved", Some("null")=>"absent",_=>"unavailable"}}))
}

fn profile(s: &mut Session) -> (bool, Value) {
    let initial = observation(storage(s));
    let close = s.close();
    let restart = observation(s.launch(2).and_then(|_| storage(s)));
    let second = s.close();
    let dirty = observation(s.launch(3).and_then(|_| storage(s)));
    // A killed process cannot send its final high-water mark.
    let _ = s.sample();
    let killed = s.crash();
    let recovered = observation(s.launch(4).and_then(|_| storage(s)));
    let fourth = s.close();
    let ok = close.is_ok()
        && second.is_ok()
        && fourth.is_ok()
        && killed.is_ok()
        && initial["persistent"] == true
        && initial["session"] == true
        && initial["localStorage"] == "saved"
        && restart.get("error").is_none()
        && dirty["crash"] == true
        && recovered.get("error").is_none();
    (
        ok,
        json!({"set":initial,"close_ms":observation(close.map(|n|n as u64)),"after_close":restart,
        "second_close_ms":observation(second.map(|n|n as u64)),"before_kill":dirty,"kill_error":killed.err(),
        "after_kill":recovered,"fourth_close_ms":observation(fourth.map(|n|n as u64))}),
    )
}

fn step(name: &str, s: &mut Session, dir: &Path, ratio: fn(u32) -> f64) -> (bool, Value) {
    match name {
        "start" => {
            let start = Instant::now();
            let result = s.launch(1).and_then(|_| s.wait(70, |s| s.picture.size == SMALL && s.picture.corners()));
            let first = result.is_ok().then(|| start.elapsed().as_millis());
            (
                result.is_ok(),
                json!({"first_correct_ms":first,"gl":s.gl,"DISPLAY":std::env::var_os("DISPLAY").is_some(),
                "WAYLAND_DISPLAY":std::env::var_os("WAYLAND_DISPLAY").is_some(),"frame_error":result.err()}),
            )
        }
        "fence" => (s.fence["holds"] == true, s.fence.clone()),
        "corners" => {
            let saved = s.picture.size != (0, 0) && s.picture.save(&dir.join("first.png")).is_ok();
            (saved && s.picture.corners(), json!({"rgba":s.picture.samples(),"saved":saved}))
        }
        "text" => {
            let result = s.wait(4, |s| s.picture.text());
            (result.is_ok(), json!({"distinct_hangul_and_dark_latin":result.is_ok(),"error":result.err()}))
        }
        "features" => {
            let result = s.event(0, "features seen true left 301 height 50 fonts function");
            let said: Vec<_> = s.reports.iter().filter(|report| report.starts_with("features ")).collect();
            (result.is_ok(), json!({"error":result.err(),"said":said}))
        }
        "pointer and keys" => {
            let start = s.reports.len();
            let loaded = s.event(0, "load");
            let result = pointer(s);
            (result.is_ok(), json!({"load":loaded.is_ok(),"error":result.err(),"events":s.reports[start..]}))
        }
        "Hangul" => {
            let start = s.reports.len();
            let field = compose(s, "field", 200);
            let area = compose(s, "area", 280);
            (field == Ok(true) && area == Ok(true), json!({"field":observation(field),"area":observation(area),"events":s.reports[start..]}))
        }
        "hint" => {
            let result = hint(s);
            let saved = s.picture.save(&dir.join("hint.png")).is_ok();
            (result.is_ok(), json!({"error":result.err(),"picture":format!("{:?}", s.picture.hint()),"saved":saved}))
        }
        "wheel" => {
            let y = wheel(s);
            (y.is_ok(), json!({"scroll_y_with_marker":observation(y)}))
        }
        "extent" => {
            let result = extent(s);
            (result.is_ok(), json!({"error":result.err(),"last":s.extent}))
        }
        "speed" => speed(s),
        "resize and scale" => {
            let mut sizes = json!({});
            let mut ok = true;
            for (name, milli) in [("1.0", 1000), ("1.25", 1250), ("1.5", 1500), ("1.75", 1750), ("2.0", 2000)] {
                let result = scale(s, milli, ratio(milli));
                ok &= result["ok"] == true;
                sizes[name] = result;
            }
            (ok, sizes)
        }
        "profile" => profile(s),
        "signIn" => sign_in::run(s.deadline),
        "reach" => reach::reach(s.data, s.deadline),
        "agent" => match agent::run(&s.server.origin, s.deadline) {
            Err(error) => (false, json!({"error":error})),
            Ok(results) => {
                let mut all = true;
                for (index, name) in agent::STEPS.iter().enumerate() {
                    let step = &results.get(index);
                    let ok = step.is_some_and(|s| s["agent"] == *name && s["ok"] == true);
                    all &= ok;
                    println!("{name}: {}", step.map_or_else(|| "not reached".into(), |s| s["detail"].to_string()));
                }
                (all, json!({"steps":results}))
            }
        },
        "memory" => (s.peak > 0, json!({"peak_resident_bytes":s.peak})),
        _ => unreachable!(),
    }
}

pub fn run(dir: &Path) -> Probe<bool> {
    run_with_ratio(dir, |milli| f64::from(milli) / 1000.)
}

/// The device pixels per CSS pixel the engine should report for a screen scale in thousandths.
pub fn run_with_ratio(dir: &Path, ratio: fn(u32) -> f64) -> Probe<bool> {
    let end = Instant::now() + Duration::from_secs(480);
    fs::create_dir_all(dir).map_err(|_| "cannot create evidence directory")?;
    let path = dir.join("result.json");
    let server = Server::start();
    let data = Data::create();
    let mut session = server.as_ref().ok().zip(data.as_ref().ok()).map(|(server, data)| Session::new(server, data, end));
    let mut results = json!({"steps":[]});
    // Whoever looks for one fault names the steps by commas. The run fails all the same, for not all of them were gone through.
    let only = std::env::var("COY_SELF_TEST_STEPS").unwrap_or_default();
    let is_wanted = |name: &str| only.is_empty() || only.split(',').any(|one| one.trim() == name);
    for (name, needed, seconds) in STEPS.into_iter().filter(|(name, ..)| is_wanted(name)) {
        let start = Instant::now();
        let deadline = end.min(start + Duration::from_secs(seconds));
        let (ok, mut detail) = match session.as_mut() {
            Some(s) if start < end => {
                s.deadline = deadline;
                step(name, s, dir, ratio)
            }
            Some(_) => (false, json!({"error":"whole run deadline"})),
            None => (false, json!({"error":"fixture or temporary profile unavailable"})),
        };
        let expired = Instant::now() > deadline;
        if expired {
            detail["deadline_exceeded"] = json!(true);
        }
        let ok = ok && !expired;
        let ms = start.elapsed().as_millis();
        results["steps"].as_array_mut().expect("the steps are a list").push(json!({"name":name,"needed":needed,"ok":ok,"ms":ms,"detail":detail}));
        println!("{name} {} in {ms} ms.", if ok { "passed" } else { "failed" });
        fs::write(&path, serde_json::to_vec_pretty(&results).map_err(|_| "cannot write result")?).map_err(|_| "cannot write result")?;
    }
    let saved = fs::read(&path).map_err(|_| "cannot read result")?;
    let parsed = serde_json::from_slice(&saved).map_err(|_| "invalid result")?;
    Ok(passed(&parsed))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn result_requires_all_steps_but_only_needed_successes() {
        let mut result = json!({"steps":STEPS.map(|(name,needed,_)|json!({"name":name,"ok":needed,"ms":12,"detail":{}}))});
        let encoded = serde_json::to_vec(&result).unwrap();
        assert!(passed(&serde_json::from_slice(&encoded).unwrap()));
        result["steps"][0]["ok"] = json!(false);
        assert!(!passed(&result));
        result["steps"][0]["ok"] = json!(true);
        result["steps"].as_array_mut().unwrap().pop();
        assert!(!passed(&result));
    }
    #[test]
    fn fractional_css_size_is_not_physical_size() {
        assert!(css_matches("resize 666 466 1.5", 1.5));
        assert!(css_matches("resize 667 467 1.5", 1.5));
        assert!(!css_matches("resize 1000 700 1.5", 1.5));
        assert!(!css_matches("resize 667 467 1", 1.5));
    }
    #[test]
    fn duplicate_commit_fails_even_after_correct_input() {
        let mut events =
            ["compositionstart ", "compositionupdate ㅎ", "compositionupdate 하", "compositionupdate 한", "compositionend 한", "input 한글", "value 한글"]
                .map(|s| format!("area {s}"));
        assert!(composition_ok(&events, "area"));
        events[6].push('글');
        assert!(!composition_ok(&events, "area"));
    }
}
