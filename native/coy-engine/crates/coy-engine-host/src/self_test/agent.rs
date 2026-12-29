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

pub(super) const STEPS: [&str; 10] =
    ["agent open", "agent snapshot", "agent fill", "agent click", "agent type", "agent check", "agent choose", "agent read", "agent script", "agent picture"];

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
            if let Some((_, result)) = self.agent.turn(&mut view).pop() {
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
    let tell = Tell::agent(Shows::Here)?;
    let facts = Facts { url: url.to_string(), loading: true, ..Facts::default() };
    tell.facts(|known| known.clone_from(&facts));
    let mut page = engine.open(url, tell.clone())?;
    page.resize(SIZE);
    page.visible(true);
    page.focus(true);
    let mut driver = Driver { engine, page, tell, frames, agent: Agent::new("fixture", &facts) };
    let mut step = 0;
    if let Err(why) = driver.exercise(&mut step) {
        emit(json!({"agent":STEPS[step],"ok":false,"detail":{"error":why}}));
        return Err(EngineError(why));
    }
    Ok(())
}
