//! Sample over separate turns. An unloaded document or a quiet DOM alone is not a render checkpoint.
use super::*;

#[derive(Default)]
pub(super) struct Wait {
    pub navigating: bool,
    pub mutations: u64,
    document: Value,
    pub sample: Option<Value>,
    before: Option<(Value, u64)>,
    pub result: Option<Value>,
    evaluating: bool,
    /// Why the engine could not ask the page the last time.
    pub why: Option<String>,
    /// The model's script that has come to a promise, and the document that it runs in.
    pub script: Option<(Value, Value)>,
}

impl Wait {
    /// Where an element is counts once it is there twice, a frame apart: a menu that slides in is somewhere else when the press arrives.
    pub(super) fn rests(&mut self, p: &Value, answer: &mut Value) -> bool {
        let place = &answer["ok"];
        if !matches!(p["asset"].as_str(), Some("ref-point-probe" | "ref-rect")) || !place["x"].is_number() {
            return true;
        }
        let Some(before) = self.sample.replace(place.clone()) else { return false };
        let near = |key: &str| (before[key].as_f64().unwrap_or_default() - place[key].as_f64().unwrap_or_default()).abs() <= 2.;
        if !["x", "y", "width", "height"].into_iter().all(near) {
            answer["ok"] = json!({"error":"moving"});
        }
        true
    }
}

impl Agent {
    /// Only a confirmed frame on each side of the evaluation can prove that existing refs still apply.
    pub(super) fn checked_eval(&mut self, w: &mut Work, v: &mut View<'_, impl Page>, answer: Option<Value>) -> Progress {
        if w.wait.evaluating {
            let Some(response) = answer else { return Ok(None) };
            let result = script::answer("page/eval", &w.p, response, &mut self.snapshot, &self.facts["documentId"])?;
            if !result["exception"].is_null() {
                return Ok(Some(result));
            }
            w.wait.result = Some(result);
            w.wait.evaluating = false;
            w.wait.sample = None;
            w.next = Instant::now() + TICK;
            return Ok(None);
        }
        let Some(response) = answer else { return self.ask(w, v, json!({"do":"quiet"})) };
        let sample = script::answer("quiet", &w.p, response, &mut self.snapshot, &self.facts["documentId"])?;
        let rendered = w.wait.sample.as_ref().is_some_and(|last| last["render"] != sample["render"]);
        if !rendered {
            w.wait.sample = Some(sample);
            w.next = Instant::now() + TICK;
            return Ok(None);
        }
        if let Some(mut result) = w.wait.result.take() {
            if let Some((before, seq)) = w.wait.before.take()
                && before.is_string()
                && sample["observation"].is_string()
            {
                result["unchanged"] = json!(before == sample["observation"] && seq == self.seq && !w.interrupted);
            }
            return Ok(Some(result));
        }
        self.check(&w.p, false)?;
        if w.interrupted {
            return Err(Refusal::new(-32012, "the person holds the page"));
        }
        w.wait.before = Some((sample["observation"].clone(), self.seq));
        w.wait.evaluating = true;
        let request = script::request("page/eval", &w.p, &self.snapshot)?;
        self.ask(w, v, request)
    }

    pub(super) fn wait(&mut self, w: &mut Work, v: &mut View<'_, impl Page>, answer: Option<Value>) -> Progress {
        if w.method == "page/navigate" && !w.wait.navigating {
            let p = &w.p;
            match p["kind"].as_str() {
                Some("url") => {
                    let address = p["url"].as_str().ok_or_else(|| Refusal::invalid("expected a URL"))?;
                    let Some(url) = Url::parse(address).ok().filter(|url| v.shows.takes(url)) else {
                        let reason = "the address is outside this engine";
                        self.refused(address, reason);
                        return Ok(Some(json!({"refused":{"reason":reason}})));
                    };
                    v.page.navigate(&url);
                }
                Some("back") => v.page.back(),
                Some("forward") => v.page.forward(),
                Some("reload") => v.page.reload(),
                _ => return Err(Refusal::invalid("unknown navigation")),
            }
            w.wait.navigating = true;
            w.wait.document = self.facts["documentId"].clone();
            w.next = Instant::now() + TICK;
            return Ok(None);
        }
        if w.wait.navigating {
            if w.p["wait"] != true || !self.facts["fault"].is_null() {
                return Ok(Some(json!({})));
            }
            if self.facts["loading"] == true || self.facts["documentId"] == w.wait.document {
                w.next = Instant::now() + TICK;
                return Ok(None);
            }
        }
        let Some(response) = answer else { return self.ask(w, v, json!({"do":"quiet"})) };
        let sample = script::answer("quiet", &w.p, response, &mut self.snapshot, &self.facts["documentId"])?;
        w.wait.mutations = sample["mutations"].as_u64().unwrap_or_default();
        let quiet = sample["quietMs"].as_u64().is_some_and(|ms| ms >= w.p["quietMs"].as_u64().unwrap_or_default());
        let ready = sample["loading"] == false && self.facts["loading"] == false;
        let stable =
            w.wait.sample.as_ref().is_some_and(|last| {
                last["mutations"] == sample["mutations"] && last["document"] == self.facts["documentId"] && last["render"] != sample["render"]
            });
        if w.method == "page/domQuiet" && quiet && ready {
            return Ok(Some(json!({"quiet":true,"mutations":w.wait.mutations})));
        }
        if w.method != "page/domQuiet" && stable && ready && sample["pendingFonts"] == 0 && sample["pendingImages"] == 0 {
            return Ok(Some(if w.wait.navigating { json!({}) } else { json!({"reached":true}) }));
        }
        w.wait.sample = Some(json!({"mutations":w.wait.mutations,"render":sample["render"],"document":self.facts["documentId"]}));
        w.next = Instant::now() + TICK;
        Ok(None)
    }
}
