//! A step can be several turns. Keep the release separate even when the requested delay is zero.
use super::*;
use crate::keys::{self, ALT, CONTROL, META, SHIFT};
use coy_frame_channel::InputEvent::{self, *};
use std::collections::VecDeque;

/// Between two events at the least.
pub(super) const BEAT: Duration = Duration::from_millis(4);
/// Of a text that is typed without a pause so many events go at once, and the next as soon as the page has handled them, however long it takes: what a
/// slow page has yet to handle cannot be taken back when the person stops the agent. One by one, a page of text took longer than a request may.
const BURST: usize = 64;

#[derive(Default)]
pub(super) struct Batch {
    events: VecDeque<InputEvent>,
    releases: Vec<InputEvent>,
    guard: Option<Value>,
    sent: Option<Instant>,
    delay: u64,
    completed: usize,
    keys: u32,
    mouse: u32,
}

/// The bits of the modifiers that the runner names, in the words that it takes from a model as well.
fn modifier(name: &str) -> Option<u8> {
    Some(match name.trim_matches(' ').to_ascii_lowercase().as_str() {
        "shift" => SHIFT,
        "alt" | "option" => ALT,
        "meta" | "command" | "cmd" => META,
        "control" | "ctrl" => CONTROL,
        // The shortcut key of the computer that the page is on.
        "controlormeta" => SHORTCUT,
        _ => return None,
    })
}
const SHORTCUT: u8 = if cfg!(target_os = "macos") { META } else { CONTROL };

fn modifiers(step: &Value) -> Result<u8, Refusal> {
    if step["modifiers"].is_null() {
        return Ok(0);
    }
    let names = step["modifiers"].as_array().ok_or_else(|| Refusal::invalid("expected modifiers"))?;
    names.iter().try_fold(0, |bits, name| Ok(bits | name.as_str().and_then(modifier).ok_or_else(|| Refusal::invalid("unknown modifier"))?))
}

/// What a model may press: one character, or a key by its name, behind the modifiers that are held (`Control+Shift+p`, `Enter`, `+`). The core reads
/// the same name to ask the person before Enter and Space, and strips what JavaScript calls white space. No more than that may be stripped here.
fn chord(raw: &str) -> Result<(String, u8), Refusal> {
    let unknown = || {
        Refusal::invalid(format!(
            "unsupported key {raw:?}; use a character, F1 to F24, or one of {}, with Control, Alt, Shift or Meta before it (Control+a)",
            NAMED.join(", ")
        ))
    };
    let raw = if raw == " " { "Space" } else { raw.trim_matches(' ') };
    let (held, key) = match raw.strip_suffix('+') {
        Some(held) => (held.strip_suffix('+').unwrap_or(held), "+"),
        None => raw.rsplit_once('+').unwrap_or(("", raw)),
    };
    let mut bits = 0;
    for name in held.split('+').filter(|name| !name.trim_matches(' ').is_empty()) {
        bits |= modifier(name).ok_or_else(unknown)?;
    }
    let key = key.trim_matches(' ');
    let mut letters = key.chars();
    if let (Some(letter), None) = (letters.next(), letters.next())
        && !letter.is_control()
    {
        // As on a keyboard: a letter with Shift is its capital, and `Control+A` names the key and no Shift. Which sign another key has with Shift
        // depends on the keyboard.
        let letter = match bits {
            0 => letter.into(),
            held if held & SHIFT != 0 => letter.to_uppercase().collect(),
            _ => letter.to_lowercase().collect(),
        };
        return Ok((letter, bits));
    }
    let lower = key.to_ascii_lowercase();
    let known = NAMED.iter().find(|name| name.eq_ignore_ascii_case(key)).copied().or(match lower.as_str() {
        "return" | "numpadenter" => Some("Enter"),
        "spacebar" => Some("Space"),
        "esc" => Some("Escape"),
        "up" => Some("ArrowUp"),
        "down" => Some("ArrowDown"),
        "left" => Some("ArrowLeft"),
        "right" => Some("ArrowRight"),
        _ => None,
    });
    match known {
        Some("Space") => Ok((" ".into(), bits)),
        Some(name) => Ok((name.into(), bits)),
        None => {
            let name = keys::name(&lower);
            if name.starts_with('F') && name != lower { Ok((name.into(), bits)) } else { Err(unknown()) }
        }
    }
}
const NAMED: [&str; 15] = [
    "Enter",
    "Tab",
    "Escape",
    "Backspace",
    "Delete",
    "Insert",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "PageUp",
    "PageDown",
    "Home",
    "End",
    "Space",
];

fn coord(v: &Value) -> Result<f32, Refusal> {
    v.as_f64().filter(|x| x.abs() <= 1e8).map(|x| x as f32).ok_or_else(|| Refusal::invalid("expected a coordinate"))
}

impl Batch {
    fn pressed(&mut self, event: &InputEvent) {
        match event {
            ImeUpdate { .. } if !self.releases.contains(&ImeDismissed) => self.releases.push(ImeDismissed),
            ImeCommit { .. } | ImeDismissed => self.releases.retain(|event| *event != ImeDismissed),
            KeyDown { key, .. } => self.releases.push(KeyUp { key: key.clone(), modifiers: 0 }),
            KeyUp { key, .. } => self.releases.retain(|e| !matches!(e, KeyUp {key:k,..} if k == key)),
            PointerDown { x, y, button, .. } => self.releases.push(PointerUp { x: *x, y: *y, button: *button }),
            PointerUp { button, .. } => self.releases.retain(|e| !matches!(e, PointerUp {button:b,..} if b == button)),
            PointerMove { x, y } => {
                for event in &mut self.releases {
                    if let PointerUp { x: a, y: b, .. } = event {
                        (*a, *b) = (*x, *y);
                    }
                }
            }
            _ => {}
        }
    }
    pub fn release(&mut self, page: &mut impl Page, tell: &Tell) {
        tell.sending(true);
        for event in self.releases.drain(..).rev() {
            page.input(event);
        }
        tell.sending(false);
    }
    /// The page has yet to handle the last event.
    pub(super) fn waits(&self, page: &impl Page, now: Instant) -> bool {
        self.sent.is_some_and(|at| now.duration_since(at) < HANDLED) && !page.settled()
    }
    pub fn done(&self, p: &Value) -> bool {
        self.completed > 0 && p["steps"].as_array().is_some_and(|steps| steps.len() == self.completed)
    }
    pub fn result(&self, outcome: &str, start: Instant) -> Value {
        json!({"outcome":outcome,"completedSteps":self.completed,"timing":{"keyEvents":self.keys,"mouseEvents":self.mouse,
            "inputMs":start.elapsed().as_secs_f64()*1000.}})
    }
    fn key(&mut self, key: &str, modifiers: u8) -> Result<(), Refusal> {
        let key = keys::name(key);
        if key.is_empty() || key.len() > 128 {
            return Err(Refusal::invalid("invalid key"));
        }
        if matches!(key, "Paste" | "Cut" | "Copy")
            || (modifiers & (CONTROL | META) != 0 && matches!(key.to_ascii_lowercase().as_str(), "v" | "x" | "c" | "insert"))
            || (modifiers & SHIFT != 0 && matches!(key, "Insert" | "Delete"))
        {
            return Err(Refusal::refused("clipboard commands are not available"));
        }
        let text = (key.chars().count() == 1 && modifiers & (CONTROL | META) == 0).then(|| key.into());
        self.events.push_back(KeyDown { key: key.into(), text, modifiers });
        self.events.push_back(KeyUp { key: key.into(), modifiers: 0 });
        Ok(())
    }
    fn expand(&mut self, step: &Value, zoom: f32) -> Result<(), Refusal> {
        self.delay = 0;
        let bits = modifiers(step)?;
        match step["op"].as_str() {
            Some("type" | "insertText") => {
                let text = step["text"].as_str().ok_or_else(|| Refusal::invalid("expected text"))?;
                if step["op"] == "insertText" {
                    self.events.push_back(ImeCommit { text: text.into() });
                } else {
                    self.delay = step["delayMs"].as_u64().unwrap_or(0);
                    if text.len() > 65536 {
                        return Err(Refusal::invalid("too many keys"));
                    }
                    for c in text.chars() {
                        let mut bytes = [0; 4];
                        self.key(
                            match c {
                                '\n' | '\r' => "Enter",
                                '\t' => "Tab",
                                _ => c.encode_utf8(&mut bytes),
                            },
                            0,
                        )?;
                    }
                }
            }
            Some("press") => {
                let count = step["repeat"].as_u64().unwrap_or(1);
                if !(1..=10000).contains(&count) {
                    return Err(Refusal::invalid("invalid repeat count"));
                }
                let (key, held) = chord(step["key"].as_str().unwrap_or_default())?;
                for _ in 0..count {
                    self.key(&key, bits | held)?;
                }
            }
            Some("pointer") => {
                let (x, y) = (coord(&step["x"])? * zoom, coord(&step["y"])? * zoom);
                let button = match step["button"].as_str().unwrap_or("left") {
                    "left" => 0,
                    "middle" => 1,
                    "right" => 2,
                    _ => return Err(Refusal::invalid("invalid button")),
                };
                let mut held = 0;
                let names = [(CONTROL, "Control"), (ALT, "Alt"), (SHIFT, "Shift"), (META, "Meta")];
                for (bit, name) in names {
                    if bits & bit != 0 {
                        held |= bit;
                        self.events.push_back(KeyDown { key: name.into(), text: None, modifiers: held });
                    }
                }
                let down = |clicks| PointerDown { x, y, button, clicks };
                let up = || PointerUp { x, y, button };
                let kind = step["kind"].as_str().unwrap_or_default();
                if !step["hitGuard"].is_null() {
                    self.guard = Some(step["hitGuard"].clone());
                }
                match kind {
                    "move" | "hover" => self.events.push_back(PointerMove { x, y }),
                    "wheel" => {
                        let delta = |v: &Value| if v.is_null() { Ok(0.) } else { coord(v).map(|n| -n * zoom) };
                        self.events.push_back(Scroll { x, y, dx: delta(&step["deltaX"])?, dy: delta(&step["deltaY"])? });
                    }
                    "click" | "tap" | "dblclick" => {
                        self.events.extend([PointerMove { x, y }, down(1), up()]);
                        if kind == "dblclick" {
                            self.events.extend([down(2), up()]);
                        }
                    }
                    "down" => self.events.push_back(down(1)),
                    "up" => self.events.push_back(up()),
                    "dragTo" | "swipe" => {
                        let (tx, ty) = (coord(&step["toX"])? * zoom, coord(&step["toY"])? * zoom);
                        self.events.extend([PointerMove { x, y }, down(1)]);
                        for i in 1..=10 {
                            let t = i as f32 / 10.;
                            self.events.push_back(PointerMove { x: x + (tx - x) * t, y: y + (ty - y) * t });
                        }
                        self.events.push_back(PointerUp { x: tx, y: ty, button });
                    }
                    _ => return Err(Refusal::invalid("unknown pointer action")),
                }
                for (bit, name) in names.into_iter().rev() {
                    if bits & bit != 0 {
                        held &= !bit;
                        self.events.push_back(KeyUp { key: name.into(), modifiers: held });
                    }
                }
            }
            _ => return Err(Refusal::invalid("unknown input step")),
        }
        Ok(())
    }
}

impl Agent {
    pub(super) fn input(&mut self, w: &mut Work, v: &mut View<'_, impl Page>, answer: Option<Value>) -> Progress {
        let steps = w.p["steps"].as_array().ok_or_else(|| Refusal::invalid("expected input steps"))?;
        let zoom = self.facts["zoom"].as_f64().unwrap_or(1.) as f32;
        let b = &mut w.batch;
        if b.completed == steps.len() {
            return Ok(Some(b.result("completed", w.start)));
        }
        if b.events.is_empty() {
            b.expand(&steps[b.completed], zoom)?;
        }
        let approaching = matches!(b.events.front(), Some(PointerMove { .. })) && matches!(b.events.get(1), Some(PointerDown { .. }));
        if let Some(guard) = &b.guard
            && !approaching
            && !matches!(b.events.front(), Some(KeyDown { .. }))
        {
            if answer.is_none() && b.waits(v.page, Instant::now()) {
                w.next = Instant::now() + BEAT;
                return Ok(None);
            }
            let step = &steps[b.completed];
            if let Some(answer) = answer {
                let same = |key: &str| answer["ok"][key].as_f64().zip(step[key].as_f64()).is_some_and(|(a, b)| (a - b).abs() < 0.5);
                if !same("x") || !same("y") {
                    return Ok(Some(b.result("hitGuard", w.start)));
                }
                b.guard = None;
            } else {
                let Ok(short) = script::element(guard, &self.snapshot) else { return Ok(Some(b.result("hitGuard", w.start))) };
                let probe = json!({"do":"call","ref":short,"snapshotId":self.snapshot,"name":"ref-point-probe"});
                return self.ask(w, v, probe);
            }
        }
        let mut delay = BEAT;
        let types = steps[b.completed]["op"] == "type";
        if types && b.sent.is_some() && !v.page.settled() {
            w.next = Instant::now() + BEAT;
            return Ok(None);
        }
        for _ in 0..if types && b.delay == 0 { BURST } else { 1 } {
            let Some(event) = b.events.pop_front() else { break };
            if matches!(event, KeyUp { .. }) {
                delay = Duration::from_millis(b.delay.min(10000)).max(BEAT);
            }
            if matches!(event, KeyDown { .. } | KeyUp { .. } | ImeCommit { .. }) {
                b.keys += 1;
            } else {
                b.mouse += 1;
            }
            b.pressed(&event);
            self.batch_input = true;
            // Enter can send a form or bring up a question, and what follows it is not for that.
            let enter = matches!(&event, KeyUp { key, .. } if key == "Enter");
            v.tell.sending(true);
            v.page.input(event);
            v.tell.sending(false);
            b.sent = Some(Instant::now());
            if enter {
                break;
            }
        }
        if b.events.is_empty() {
            b.completed += 1;
        }
        w.next = Instant::now() + delay;
        Ok(None)
    }
}
