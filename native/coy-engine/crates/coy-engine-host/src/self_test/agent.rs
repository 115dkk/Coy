//! Exercise the same driver as the core, in a fenced guest without a desktop.
use super::{
    Probe,
    child::{Data, Process},
    metrics::emit,
    reach::Part,
};
use crate::{
    Engine, EngineError, Page, Tell,
    agent::{Agent, SIZE, View},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use coy_frame_channel::FrameWriter;
use coy_page_link::{Facts, Shows, ToDesktop};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use url::Url;

pub(super) const STEPS: [&str; 11] = [
    "agent open",
    "agent snapshot",
    "agent fill",
    "agent click",
    "agent type",
    "agent check",
    "agent choose",
    "agent read",
    "agent script",
    "agent picture",
    "shared tab",
];

pub(super) fn run(origin: &str, deadline: Instant) -> Probe<Vec<Value>> {
    let data = Data::create()?;
    let profile = data.folders(Shows::Here).profile();
    let mut guest = Process::start(Part::Here, &format!("{origin}/?agent"), &profile, None)?;
    let mut results = Vec::new();
    loop {
        if Instant::now() >= deadline {
            return Err("agent guest deadline");
        }
        match guest.messages.recv_timeout(Duration::from_millis(50)) {
            Ok(message) if message["agent"].is_string() => results.push(message),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            _ => {}
        }
    }
    while !guest.has_ended()? {
        if Instant::now() >= deadline {
            return Err("agent guest did not end");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(results)
}

struct Driver<'a, E: Engine> {
    engine: &'a mut E,
    page: E::Page,
    tell: Tell,
    agent: Agent,
    frames: &'a mut FrameWriter,
}
impl<E: Engine> Driver<'_, E> {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.agent.begin(json!(1), method, params).map_err(|e| e.message)?;
        let mut dialogs = Vec::new();
        loop {
            self.engine.turn();
            if self.tell.left() {
                return Err("left".into());
            }
            let (facts, said) = self.tell.take();
            if let Some(facts) = facts {
                self.agent.update(&facts, self.tell.generation());
            }
            for message in said {
                if let ToDesktop::Failed { why, .. } = message {
                    return Err(why);
                }
                self.agent.message(&message);
            }
            let mut view = View { page: &mut self.page, tell: &self.tell, frames: self.frames, dialogs: &mut dialogs, shows: Shows::Here, blocked: false };
            if let Some((_, result)) = self.agent.turn(&mut view, crate::agent::Keyboard::Free).pop() {
                return result.map_err(|e| e.message);
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }
    fn exercise(&mut self, step: &mut usize) -> Result<(), String> {
        let record = |n: &mut usize, detail: Value| {
            emit(json!({"agent":STEPS[*n],"ok":true,"detail":detail}));
            *n += 1;
        };
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let result = self.call("page/sync", json!({}))?;
            if !result["facts"]["fault"].is_null() {
                return Err("fixture could not load".into());
            }
            if result["facts"]["loading"] == false && result["facts"]["title"] == "Coy frame probe" {
                break;
            }
            if Instant::now() >= end {
                return Err("the fixture did not finish loading".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let checkpoint = self.call("page/renderCheckpoint", json!({"timeoutMs":3000}))?;
        if checkpoint["reached"] != true {
            return Err("no render checkpoint".into());
        }
        record(step, json!({"size":[SIZE.width,SIZE.height]}));
        let snapshot = self.call("snapshot", json!({"mode":"full"}))?;
        let elements = snapshot["payload"]["elements"].as_array().ok_or("no snapshot elements")?;
        let find = |tag: &str, name: &str| {
            elements
                .iter()
                .find(|e| e["tag"] == tag && (name.is_empty() || e["name"] == name))
                .map(|e| e["ref"].clone())
                .ok_or_else(|| format!("missing {tag} {name}"))
        };
        let field = find("input", "")?;
        let agree = find("input", "Agree")?;
        let button = find("button", "Read")?;
        let select = find("select", "")?;
        let id = &snapshot["snapshotId"];
        let expect = json!({"documentId":snapshot["documentId"],"snapshotId":id});
        record(step, json!({"elements":elements.len(),"field":field,"button":button,"select":select}));
        let call = |target: &Value, asset: &str, args: Value| json!({"snapshotId":id,"ref":target,"asset":asset,"assetArgs":args,"expect":expect});
        let filled = self.call("ref/call", call(&field, "fill-ref", json!(["violet"])))?;
        if !filled["value"]["error"].is_null() || !filled["exception"].is_null() {
            return Err(format!("fill failed: {filled}"));
        }
        record(step, filled["value"].clone());
        let point = self.press(&expect, &button, vec![])?;
        self.text("clicked violet")?;
        record(step, point);
        // As the core types: over all that is there.
        let focused = self.call("ref/call", call(&field, "focus-ref", json!([])))?;
        if !focused["value"]["error"].is_null() {
            return Err(format!("focus failed: {focused}"));
        }
        let over =
            vec![json!({"op":"press","key":"a","modifiers":["ControlOrMeta"]}), json!({"op":"press","key":"Backspace"}), json!({"op":"type","text":"Teal 3"})];
        self.press(&expect, &button, over)?;
        self.text("clicked Teal 3")?;
        record(step, json!("clicked Teal 3"));
        // It stands below the screen, and is asked for its state without a wait.
        let point = self.press(&expect, &agree, vec![])?;
        let state = self.call("ref/call", call(&agree, "read-checked", json!([])))?;
        if state["value"]["checked"] != true {
            return Err(format!("the box pressed at {point} is not ticked: {}", state["value"]));
        }
        record(step, point);
        let chosen = self.call("ref/call", call(&select, "select-native", json!([["green"]])))?;
        if !chosen["value"]["error"].is_null() || !chosen["exception"].is_null() {
            return Err(format!("selection failed: {chosen}"));
        }
        record(step, chosen["value"].clone());
        self.text("clicked Teal 3 chose green")?;
        record(step, json!("clicked Teal 3 chose green"));
        // A script of the model's own, and one that ends later.
        for (text, wanted) in [("6 * 7", 42), ("(async () => { await new Promise(r => setTimeout(r, 30)); return 6 * 8 })()", 48)] {
            let said = self.call("page/eval", json!({"expression":text}))?;
            if said["value"] != wanted {
                return Err(format!("the script gave {said}"));
            }
        }
        record(step, json!([42, 48]));
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let picture = self.call("screenshot", json!({"format":"png"}))?;
            let bytes = STANDARD.decode(picture["data"].as_str().ok_or("no picture")?).map_err(|_| "invalid base64")?;
            let image = image::load_from_memory(&bytes).map_err(|_| "invalid PNG")?.to_rgb8();
            if image.dimensions() != (SIZE.width, SIZE.height) {
                return Err("wrong picture size".into());
            }
            let color = image.get_pixel(20, 20).0;
            if color == [0x29, 0xb8, 0x5c] {
                record(step, json!({"rgb":color,"bytes":bytes.len()}));
                return Ok(());
            }
            if Instant::now() >= end {
                return Err(format!("expected green, saw {color:?}"));
            }
        }
    }
    /// A click where the element is found, after these steps.
    fn press(&mut self, expect: &Value, target: &Value, mut steps: Vec<Value>) -> Result<Value, String> {
        let id = &expect["snapshotId"];
        let probe = json!({"snapshotId":id,"ref":target,"asset":"ref-point-probe","assetArgs":[],"expect":expect});
        let point = self.call("ref/call", probe)?["value"].take();
        steps.push(json!({"op":"pointer","kind":"click","x":point["x"],"y":point["y"],"hitGuard":{"snapshotId":id,"ref":target}}));
        let result = self.call("input/batch", json!({"steps":steps,"expect":expect,"stopOnDialog":true,"timeoutMs":5000}))?;
        if result["outcome"] == "completed" { Ok(point) } else { Err(format!("input failed at {point}: {}", result["outcome"])) }
    }
    fn text(&mut self, wanted: &str) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            let result = self.call("page/read", json!({"kind":"text"}))?;
            let text = result["payload"]["text"].as_str().ok_or("missing page text")?;
            if text.contains(wanted) {
                return Ok(());
            }
            if Instant::now() >= end {
                return Err(format!("expected {wanted}, got {text}"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

pub fn guest(engine: &mut impl Engine, url: &Url, frames: &mut FrameWriter) -> Result<(), EngineError> {
    exercise(engine, url, frames, None)
}

pub fn gecko(engine: &mut impl Engine, url: &Url, frames: &mut FrameWriter, other: &mut FrameWriter) -> Result<(), EngineError> {
    exercise(engine, url, frames, Some(other))
}

fn exercise(engine: &mut impl Engine, url: &Url, frames: &mut FrameWriter, other: Option<&mut FrameWriter>) -> Result<(), EngineError> {
    let tell = Tell::agent(Shows::Here)?;
    let facts = Facts { url: url.to_string(), loading: true, ..Facts::default() };
    tell.facts(|known| known.clone_from(&facts));
    let mut page = engine.open(url, tell.clone())?;
    page.resize(SIZE);
    page.visible(true);
    page.focus(true);
    let mut driver = Driver { engine, page, tell, frames, agent: Agent::new("fixture", &facts) };
    let mut step = 0;
    let result = driver.exercise(&mut step);
    drop(driver);
    let result = result.and_then(|()| shared(engine, url, frames)).and_then(|()| {
        if let Some(other) = other {
            for own in [false, true] {
                two_tabs(engine, url, frames, other, own).map_err(|e| format!("two tabs (own={own}): {e}"))?;
            }
        }
        Ok(())
    });
    if let Err(why) = result {
        emit(json!({"agent":STEPS[step],"ok":false,"detail":{"error":why}}));
        return Err(EngineError(why));
    }
    emit(json!({"agent":STEPS[step],"ok":true,"detail":"masked, filled, typed, clicked, left, shared again and stopped"}));
    Ok(())
}

fn shared(engine: &mut impl Engine, url: &Url, frames: &mut FrameWriter) -> Result<(), String> {
    use coy_frame_channel::InputEvent::*;
    let mut url = url.clone();
    url.set_query(Some("share"));
    let tell = Tell::of(Shows::Here);
    let mut page = engine.open(&url, tell.clone()).map_err(|e| e.0)?;
    let size = crate::Size { width: 1200, height: 750, scale: 1.25 };
    page.resize(size);
    page.visible(true);
    page.focus(true);
    loaded(engine, &mut page, &tell, frames, "Coy frame probe")?;
    clicked(engine, &mut page, &tell, frames, (130., 360.), "Password focused")?;
    for key in ["i", "r", "i", "s"] {
        page.input(KeyDown { key: key.into(), text: Some(key.into()), modifiers: 0 });
        page.input(KeyUp { key: key.into(), modifiers: 0 });
    }
    let facts = loaded(engine, &mut page, &tell, frames, "Password ready")?;
    page.focus(false);
    page.visible(false);
    let origin = url.origin().ascii_serialization();
    if !tell.share(&origin) {
        return Err("the loaded page could not be shared".into());
    }
    page.sharing(Some(&origin));
    let mut agent = Agent::new("shared", &facts);
    agent.origin = Some(origin);
    agent.size = size;
    agent.person(&coy_page_link::ToEngine::Visible { on: false });
    let mut d = Driver { engine, page, tell, frames, agent };
    let snapshot = d.call("snapshot", json!({"mode":"full"}))?;
    let elements = snapshot["payload"]["elements"].as_array().ok_or("no shared elements")?;
    if snapshot.to_string().contains("iris") || !elements.iter().any(|el| el["sensitive"] == true && el["filled"] == true) {
        return Err("the password was not private".into());
    }
    let picture = d.call("screenshot", json!({"format":"png"}))?;
    let bytes = STANDARD.decode(picture["data"].as_str().ok_or("no picture")?).map_err(|_| "invalid base64")?;
    let image = image::load_from_memory(&bytes).map_err(|_| "invalid PNG")?.to_rgb8();
    if image.dimensions() != (size.width, size.height)
        || image.get_pixel(162, 450).0 != [0; 3]
        || image.get_pixel(20, 20).0 != [0xe0, 0x23, 0x45]
        || picture["covered"]["fields"] != 1
    {
        return Err("wrong shared picture or password mask".into());
    }
    let id = &snapshot["snapshotId"];
    let expect = json!({"documentId":snapshot["documentId"],"snapshotId":id});
    let field = elements.iter().find(|el| el["tag"] == "input" && el["sensitive"] != true).ok_or("no field")?;
    let p = json!({"ref":field["ref"],"snapshotId":id,"asset":"fill-ref","assetArgs":["blue"],"expect":expect});
    d.call("ref/call", p)?;
    for (name, typing) in [("Read", true), ("Leave", false)] {
        let target = elements.iter().find(|el| el["name"] == name).ok_or("missing target")?;
        let p = json!({"ref":target["ref"],"snapshotId":id,"asset":"ref-point-probe","expect":expect});
        let point = d.call("ref/call", p)?;
        let mut steps = Vec::new();
        if typing {
            steps.push(json!({"op":"type","text":"z"}));
        }
        steps.push(json!({"op":"pointer","kind":"click","x":point["value"]["x"],"y":point["value"]["y"]}));
        let answer = d.call("input/batch", json!({"steps":steps,"expect":expect}));
        if typing {
            if answer?["outcome"] != "completed" {
                return Err("typing failed".into());
            }
            d.text("clicked bluez")?;
        } else if answer.is_err() && !d.tell.left() {
            return Err("the link failed".into());
        }
    }
    d.page.visible(true);
    let next = loaded(d.engine, &mut d.page, &d.tell, d.frames, "Coy frame probe")?;
    if !d.tell.left() || d.call("snapshot", json!({})).is_ok() {
        return Err("still shared after leaving".into());
    }
    d.page.sharing(None);
    d.tell.unshare();
    let origin = Url::parse(&next.url).map_err(|_| "bad next address")?.origin().ascii_serialization();
    if !d.tell.share(&origin) {
        return Err("could not share again".into());
    }
    d.page.sharing(Some(&origin));
    d.agent = Agent::new("shared", &next);
    d.agent.origin = Some(origin);
    d.agent.update(&next, d.tell.generation());
    d.text("Coy")?;
    d.page.sharing(None);
    d.tell.unshare();
    Ok(())
}

fn loaded<E: Engine>(engine: &mut E, page: &mut E::Page, tell: &Tell, frames: &mut FrameWriter, title: &str) -> Result<Facts, String> {
    let end = Instant::now() + Duration::from_secs(10);
    let mut ready = None;
    let mut painted = false;
    while Instant::now() < end {
        engine.turn();
        painted |= page.paint(frames).map_err(|e| e.0)? == crate::Painted::Frame;
        if let (Some(facts), _) = tell.take() {
            if facts.missing.is_some() {
                return Err("missing document".into());
            }
            if facts.title == title && !facts.loading {
                ready = Some(facts);
            }
        }
        if painted && let Some(facts) = ready.take() {
            return Ok(facts);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Err(format!("did not see {title}"))
}

/// Clicks there until the page says that it has arrived. An engine asks what it has painted last where a click goes, and that can still be the
/// page before its script has added the field.
fn clicked<E: Engine>(engine: &mut E, page: &mut E::Page, tell: &Tell, frames: &mut FrameWriter, at: (f32, f32), title: &str) -> Result<(), String> {
    use coy_frame_channel::InputEvent::*;
    let (x, y) = at;
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        for event in [PointerMove { x, y }, PointerDown { x, y, button: 0, clicks: 1 }, PointerUp { x, y, button: 0 }] {
            page.input(event);
        }
        let again = Instant::now() + Duration::from_millis(500);
        while Instant::now() < again {
            engine.turn();
            page.paint(frames).map_err(|e| e.0)?;
            if tell.take().0.is_some_and(|facts| facts.title == title) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    Err(format!("did not see {title}"))
}

fn two_tabs<E: Engine>(engine: &mut E, url: &Url, frames: &mut FrameWriter, other: &mut FrameWriter, own: bool) -> Result<(), String> {
    use coy_frame_channel::InputEvent::*;
    let mut url = url.clone();
    url.set_query(Some("keys"));
    let open = |engine: &mut E, frames: &mut FrameWriter| -> Result<_, String> {
        let tell = if own { Tell::agent(Shows::Here).map_err(|e| e.0)? } else { Tell::of(Shows::Here) };
        let mut page = engine.open(&url, tell.clone()).map_err(|e| e.0)?;
        page.resize(SIZE);
        page.visible(true);
        page.focus(true);
        let facts = loaded(engine, &mut page, &tell, frames, "Coy frame probe")?;
        Ok((page, tell, facts))
    };
    let (mut page, tell, facts) = open(engine, frames)?;
    if !own {
        page.focus(false);
        page.visible(false);
    }
    let (mut person, theirs, _) = open(engine, other)?;
    clicked(engine, &mut person, &theirs, other, (130., 440.), "Password focused")?;
    let mut agent = Agent::new("typing", &facts);
    if !own {
        let origin = url.origin().ascii_serialization();
        if !tell.share(&origin) {
            return Err("could not share".into());
        }
        page.sharing(Some(&origin));
        agent.origin = Some(origin);
        agent.person(&coy_page_link::ToEngine::Visible { on: false });
    }
    agent.update(&facts, tell.generation());
    let steps = json!([{"op":"pointer","kind":"click","x":130,"y":200},{"op":"type","text":"ab","delayMs":2500}]);
    let params = json!({"steps":steps,"expect":{"documentId":agent.facts["documentId"]}});
    agent.begin(json!(1), "input/batch", params).map_err(|e| e.message)?;
    let mut dialogs = Vec::new();
    let mut sent = false;
    let mut first = String::new();
    let mut second = String::new();
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        engine.turn();
        person.paint(other).map_err(|e| e.0)?;
        if let (Some(facts), _) = tell.take() {
            agent.update(&facts, tell.generation());
            first = facts.title;
        }
        if let (Some(facts), _) = theirs.take() {
            second = facts.title;
        }
        if !sent && first == "Agent released a" {
            // Exercise Gecko's own routing even if the first key arrives before the host has restored focus.
            person.input(KeyDown { key: "h".into(), text: Some("h".into()), modifiers: 0 });
            person.input(KeyUp { key: "h".into(), modifiers: 0 });
            if agent.yield_input(&mut page, &tell) != Some(json!(1)) {
                return Err("batch did not yield".into());
            }
            for key in ["u", "n", "t", "e", "r", "2"] {
                person.input(KeyDown { key: key.into(), text: Some(key.into()), modifiers: 0 });
                person.input(KeyUp { key: key.into(), modifiers: 0 });
            }
            person.paste("-paste-".into());
            person.input(ImeUpdate { text: "하".into(), selection: None });
            person.input(ImeCommit { text: "한".into() });
            sent = true;
        }
        if sent && first == "Agent released a" && second == "Password complete" {
            if !own {
                page.sharing(None);
                tell.unshare();
            }
            return Ok(());
        }
        let mut view = View { page: &mut page, tell: &tell, frames, dialogs: &mut dialogs, shows: Shows::Here, blocked: false };
        if !agent.turn(&mut view, crate::agent::Keyboard::Free).is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    Err(format!("wrong input or missing release: {first:?}, {second:?}"))
}
