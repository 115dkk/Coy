//! Page actions run in order. Reads can overlap, and stop, dialog answer, sync and close can still come through.
mod facts;
mod input;
mod picture;
pub(crate) mod script;
mod wait;

use crate::{
    Page, Size, Tell,
    core::{ATTACH, Core, INVALID_PARAMS, Refusal},
    sign_ins,
    start::Kind,
};
use coy_frame_channel::FrameWriter;
use coy_page_link::{Dialog, Shows};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use url::Url;

pub const SHARE: &str = "host/browser/page/share";
pub const UNSHARE: &str = "host/browser/page/unshare";

/// What an engine of this kind answers. That of the agents has no tab of a person's, and that for this computer takes no sign-ins.
pub fn serves(kind: Kind) -> Vec<&'static str> {
    let mut all = SERVES.to_vec();
    if !kind.agent() {
        all.extend([SHARE, UNSHARE]);
    }
    if kind.shows() == Shows::Web {
        all.extend(sign_ins::SERVES);
    }
    all
}

const SERVES: &[&str] = &[
    ATTACH,
    "host/browser/pages/close",
    "host/browser/page/navigate",
    "host/browser/page/stop",
    "host/browser/page/eval",
    "host/browser/page/read",
    "host/browser/page/domQuiet",
    "host/browser/page/renderCheckpoint",
    "host/browser/page/dialog/answer",
    "host/browser/page/sync",
    "host/browser/snapshot",
    "host/browser/revision",
    "host/browser/ref/call",
    "host/browser/ref/mint",
    "host/browser/input/batch",
    "host/browser/screenshot",
];
pub const SIZE: Size = Size { width: 1280, height: 800, scale: 1. };
const TICK: Duration = Duration::from_millis(20);
const LIMIT: Duration = Duration::from_secs(10);
/// How long a page may take to handle an event before the agent goes on without it. A page that has gone on to another handles it no more.
const HANDLED: Duration = Duration::from_secs(1);
type Reply = Result<Value, Refusal>;
type Progress = Result<Option<Value>, Refusal>;

impl Refusal {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), data: Value::Null }
    }
    pub fn gone() -> Self {
        Self::new(-32011, "the page is gone")
    }
    fn stale() -> Self {
        Self::new(-32013, "take a new snapshot")
    }
    pub(crate) fn failed(why: impl Into<String>) -> Self {
        Self::new(-32000, why)
    }
    fn invalid(why: impl Into<String>) -> Self {
        Self::new(INVALID_PARAMS, why)
    }
    fn refused(why: &str) -> Self {
        Self { data: json!({"reason":why}), ..Self::new(-32015, why) }
    }
}

pub struct View<'a, P> {
    pub page: &'a mut P,
    pub tell: &'a Tell,
    pub frames: &'a mut FrameWriter,
    pub dialogs: &'a mut Vec<Dialog>,
    pub shows: Shows,
    pub blocked: bool,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Keyboard {
    #[default]
    Free,
    Until(Instant),
    Busy,
}

#[derive(Default)]
pub struct Agent {
    pub origin: Option<String>,
    pub size: Size,
    pub facts: Value,
    seq: u64,
    document: u64,
    pending_facts: Option<usize>,
    generation: (u64, u64),
    snapshot: Value,
    dialogs: Vec<(u64, Value)>,
    attached: bool,
    buttons: std::collections::BTreeSet<u8>,
    owned: std::collections::BTreeSet<u64>,
    pub gone: Vec<u64>,
    hold: Option<(Instant, &'static str)>,
    dismiss: Option<Instant>,
    batch_input: bool,
    after_input: Option<Instant>,
    out: Vec<Value>,
    running: Vec<Work>,
    queue: VecDeque<Work>,
    control: VecDeque<Work>,
    serial: u64,
    console: u64,
    working: Option<(bool, Instant)>,
}

struct Work {
    id: Value,
    method: String,
    p: Value,
    start: Instant,
    next: Instant,
    end: Instant,
    waiting: Option<u64>,
    interrupted: bool,
    sent_in: Value,
    capture: Option<picture::Capture>,
    batch: input::Batch,
    wait: wait::Wait,
}
const WAIT: Duration = Duration::from_secs(20);
const QUEUE: usize = 16;

impl Work {
    fn reads(&self) -> bool {
        matches!(self.method.as_str(), "snapshot" | "revision" | "page/read" | "page/domQuiet" | "page/renderCheckpoint" | "screenshot")
    }
    /// When it has waited in the queue for too long.
    fn lapses(&self) -> Instant {
        match self.method == "input/batch" {
            true if self.interrupted => self.start,
            true => self.end,
            false => self.start + WAIT,
        }
    }

    fn start(&mut self, now: Instant) {
        self.end = now + (self.end - self.start);
        self.start = now;
        self.next = now;
    }

    fn new(id: Value, method: &str, p: Value) -> Self {
        let start = Instant::now();
        let timeout = p["timeoutMs"].as_u64().map(Duration::from_millis).unwrap_or(LIMIT).min(LIMIT);
        Self {
            id,
            method: method.trim_start_matches("host/browser/").into(),
            p,
            start,
            next: start,
            end: start + timeout,
            waiting: None,
            interrupted: false,
            sent_in: Value::Null,
            capture: None,
            batch: input::Batch::default(),
            wait: wait::Wait::default(),
        }
    }
}

impl Agent {
    pub fn request(&mut self, core: &mut Core, id: Value, method: &str, p: Value) {
        if let Err(error) = self.begin(id.clone(), method, p) {
            core.answer(&id, Err(error));
        }
    }
    /// A page that is gone ends the share in the core. So whatever is refused only because the tab is shared fails with another code.
    pub(crate) fn begin(&mut self, id: Value, method: &str, p: Value) -> Result<(), Refusal> {
        let w = Work::new(id, method, p);
        if self.person_question() {
            return Err(Self::question(&w));
        }
        if let Some(origin) = &self.origin {
            match w.method.as_str() {
                "pages/close" => return Err(Refusal::failed("Only the person can close a shared tab.")),
                "page/eval" | "ref/call" if w.p["asset"].as_str().is_none_or(str::is_empty) => {
                    return Err(Refusal::failed("Only built-in actions can run in a shared tab."));
                }
                "page/navigate" if matches!(w.p["kind"].as_str(), Some("back" | "forward")) => {
                    return Err(Refusal::failed("Go to an address of this site instead."));
                }
                "page/navigate" if w.p["kind"] == "url" && !same_origin(&w.p["url"], origin) => {
                    return Err(Refusal::failed("A shared tab cannot be sent to another site."));
                }
                _ => {}
            }
        }
        if self.queue.len() + self.control.len() >= QUEUE {
            return Err(Refusal::failed("the page request queue is full"));
        }
        if matches!(w.method.as_str(), "page/stop" | "page/dialog/answer" | "page/sync") {
            self.control.push_back(w);
        } else {
            self.queue.push_back(w);
        }
        Ok(())
    }
    fn person_question(&self) -> bool {
        self.origin.is_some() && self.dialogs.first().is_some_and(|(id, _)| self.owned.contains(id))
    }
    fn question(w: &Work) -> Refusal {
        Refusal::failed(if w.method == "page/dialog/answer" {
            "The person was asked this. Only they can answer it."
        } else {
            "The page asks the person a question. Go on when they have answered it."
        })
    }
    pub fn cancel(&mut self, id: &Value, page: &mut impl Page, tell: &Tell) {
        self.queue.retain(|w| w.id != *id);
        self.control.retain(|w| w.id != *id);
        if let Some(at) = self.running.iter().position(|w| w.id == *id) {
            self.running.remove(at).batch.release(page, tell);
        }
        if self.running.is_empty() {
            self.rest(page);
        }
    }
    pub fn yield_input(&mut self, page: &mut impl Page, tell: &Tell) -> Option<Value> {
        let at = self.running.iter().position(|w| w.method == "input/batch")?;
        let mut work = self.running.remove(at);
        work.batch.release(page, tell);
        self.rest(page);
        Some(work.id)
    }
    pub fn release(&mut self, page: &mut impl Page, tell: &Tell) {
        for work in &mut self.running {
            work.batch.release(page, tell);
        }
        self.rest(page);
    }
    fn rest(&mut self, page: &mut impl Page) {
        if std::mem::take(&mut self.batch_input) {
            self.after_input = Some(Instant::now() + Duration::from_millis(500));
        }
        if self.working.take().is_some() {
            page.working(false, false);
        }
    }
    pub fn close(&mut self, core: &mut Core) {
        for w in self.running.drain(..).chain(self.queue.drain(..)).chain(self.control.drain(..)) {
            core.answer(&w.id, Err(Refusal::gone()));
        }
    }
    pub fn busy(&self) -> bool {
        !self.running.is_empty() || !self.queue.is_empty() || !self.control.is_empty()
    }
    pub fn typing(&self) -> bool {
        self.running.iter().any(|w| w.method == "input/batch")
    }
    fn ready(&self, w: &Work, keyboard: Keyboard) -> bool {
        if w.method == "input/batch" && keyboard != Keyboard::Free {
            return false;
        }
        // A snapshot retires refs and a picture needs a private copy of the pixels.
        self.running.len() < QUEUE
            && self
                .running
                .iter()
                .all(|active| w.reads() && active.reads() && (active.method != w.method || !matches!(w.method.as_str(), "snapshot" | "screenshot")))
    }
    pub fn due(&self, keyboard: Keyboard) -> Option<Instant> {
        if let Some((_, until)) = self.working
            && until > Instant::now()
        {
            return Some(self.running.iter().map(|w| w.end).min().unwrap_or(until).min(until));
        }
        let front = self.queue.front().map(|w| {
            if self.ready(w, keyboard) {
                w.start
            } else if w.method == "input/batch"
                && let Keyboard::Until(at) = keyboard
            {
                at
            } else {
                w.lapses()
            }
        });
        [front, self.control.front().map(|w| w.start), self.dismiss, self.hold.map(|h| h.0)]
            .into_iter()
            .flatten()
            .chain(self.queue.iter().map(Work::lapses))
            .chain(self.running.iter().map(|w| w.end.min(w.next)))
            .min()
    }
    pub fn turn(&mut self, v: &mut View<'_, impl Page>, keyboard: Keyboard) -> Vec<(Value, Reply)> {
        let now = Instant::now();
        if let Some((_, reason)) = self.hold.take_if(|(at, _)| *at <= now) {
            self.notify_user(reason, false, None);
        }
        if self.person_question() {
            self.release(v.page, v.tell);
            return self
                .running
                .drain(..)
                .chain(self.queue.drain(..))
                .chain(self.control.drain(..))
                .map(|w| {
                    let refusal = Self::question(&w);
                    (w.id, Err(refusal))
                })
                .collect();
        }
        v.tell.sending(true);
        if self.dismiss.is_some_and(|at| at <= now)
            && let Some(dialog) = v.dialogs.first()
        {
            let id = dialog.id;
            v.dialogs.remove(0);
            self.gone.push(id);
            self.closed_dialog(id, false, true);
            v.page.answer(id, false, None);
        }
        let mut replies = Vec::new();
        while let Some(w) = self.control.pop_front() {
            let result = if self.person_question() { Err(Self::question(&w)) } else { self.control(&w, v) };
            replies.push((w.id, self.with_facts(result)));
        }
        // Whoever stands behind another one has a limit as well.
        let (lapsed, waiting) = std::mem::take(&mut self.queue).into_iter().partition::<VecDeque<_>, _>(|w| w.lapses() <= now);
        self.queue = waiting;
        for w in lapsed {
            let reply = if w.method == "input/batch" {
                let outcome = if w.interrupted { "userInput" } else { "cancelled" };
                self.with_facts(Ok(w.batch.result(outcome, w.start)))
            } else {
                Err(Refusal::failed("the page request waited too long"))
            };
            replies.push((w.id, reply));
        }
        while self.queue.front().is_some_and(|front| self.ready(front, keyboard)) {
            let mut w = self.queue.pop_front().expect("front present");
            if w.method != "input/batch" {
                w.start(now);
            }
            self.running.push(w);
        }
        let input = self.typing();
        if input || (self.origin.is_some() && !self.running.is_empty()) {
            if self.working.is_none_or(|(was, _)| was != input) {
                v.page.working(true, input);
                // The person's hidden page needs a turn in the compositor before a hit test can reach it. An agent's own is painted all the time.
                let wait = if self.origin.is_some() && self.facts["visible"] == false { Duration::from_millis(80) } else { Duration::ZERO };
                self.working = Some((input, now + wait));
            }
            if self.working.is_some_and(|(_, until)| now < until) && self.running.iter().all(|w| now < w.end && !w.interrupted) {
                v.tell.sending(false);
                return replies;
            }
        }
        let mut answers = v.tell.answers();
        for mut w in std::mem::take(&mut self.running) {
            let answer = answers.iter().position(|(id, _)| Some(*id) == w.waiting).map(|at| answers.swap_remove(at).1);
            let reply = match self.advance(&mut w, v, answer) {
                Ok(None) => {
                    self.running.push(w);
                    continue;
                }
                Ok(Some(value)) => {
                    let edited = w.p["edits"] == true
                        && (value["outcome"] == "completed"
                            || (w.method == "ref/call"
                                && value["exception"].is_null()
                                && value["value"]["error"].is_null()
                                && value["value"]["unchanged"] != true));
                    if edited && self.facts["actor"] != "agent" {
                        self.facts["actor"] = json!("agent");
                        self.changed();
                    }
                    self.with_facts(Ok(value))
                }
                Err(error) => Err(error),
            };
            // Nothing stays pressed after a batch, not even after one that was carried out to its end.
            w.batch.release(v.page, v.tell);
            replies.push((w.id, reply));
        }
        v.tell.sending(false);
        if self.running.is_empty() {
            self.rest(v.page);
        }
        replies
    }
    fn with_facts(&self, reply: Reply) -> Reply {
        reply.map(|mut value| {
            value["facts"] = self.facts.clone();
            value
        })
    }
    fn control(&mut self, w: &Work, v: &mut View<'_, impl Page>) -> Reply {
        self.check(&w.p, w.method == "page/dialog/answer")?;
        match w.method.as_str() {
            "page/sync" => Ok(json!({"consoleFloor":self.console})),
            "page/stop" => {
                v.page.stop();
                Ok(json!({}))
            }
            _ => {
                let Some(dialog) = v.dialogs.first() else { return Ok(json!({"answered":false})) };
                let id = dialog.id;
                if self.owned.contains(&id) {
                    return Err(Refusal::refused("the person has begun answering this dialog"));
                }
                let accept = w.p["accept"].as_bool().ok_or_else(|| Refusal::invalid("expected accept"))?;
                v.dialogs.remove(0);
                self.gone.push(id);
                self.closed_dialog(id, accept, false);
                v.page.answer(id, accept, w.p["promptText"].as_str().map(str::to_owned));
                Ok(json!({"answered":true}))
            }
        }
    }
    fn ask(&mut self, w: &mut Work, v: &mut View<'_, impl Page>, request: Value) -> Progress {
        self.serial = v.tell.serial();
        w.waiting = Some(self.serial);
        w.sent_in = self.facts["documentId"].clone();
        w.next = w.end;
        v.page.ask(self.serial, v.tell.script(&request));
        Ok(None)
    }
    fn advance(&mut self, w: &mut Work, v: &mut View<'_, impl Page>, answer: Option<Result<String, String>>) -> Progress {
        if self.person_question() {
            return Err(Self::question(w));
        }
        let now = Instant::now();
        let input = w.method == "input/batch";
        if input && w.interrupted {
            return Ok(Some(w.batch.result("userInput", w.start)));
        }
        if input && w.batch.done(&w.p) && self.dialogs.is_empty() && !v.blocked && self.facts["fault"].is_null() {
            if now < w.end && w.batch.waits(v.page, now) {
                w.next = now + input::BEAT;
                return Ok(None);
            }
            return Ok(Some(w.batch.result("completed", w.start)));
        }
        if v.blocked {
            return Err(Refusal::failed("the page is unavailable"));
        }
        if !self.facts["fault"].is_null() && w.method != "page/navigate" {
            return Err(Refusal::failed(self.facts["fault"].as_str().unwrap_or("the page could not load")));
        }
        if self.facts["crashed"] == true && w.method != "page/navigate" {
            return Err(Refusal::failed("the page stopped responding"));
        }
        if !self.dialogs.is_empty() {
            if input && w.waiting.is_none() && w.p["stopOnDialog"] == false && now < w.end {
                w.next = w.end;
                return Ok(None);
            }
            if input {
                return Ok(Some(w.batch.result("dialog", w.start)));
            }
            return Err(Refusal { data: json!({"dialog":self.facts["pendingDialog"]}), ..Refusal::new(-32014, "a dialog is open") });
        }
        if now >= w.end {
            if let Some(result) = w.wait.result.take() {
                return Ok(Some(result));
            }
            if input && w.waiting.is_none() {
                return Ok(Some(w.batch.result("cancelled", w.start)));
            }
            if w.waiting.is_none() || now.duration_since(w.start) < LIMIT {
                match w.method.as_str() {
                    "page/domQuiet" => return Ok(Some(json!({"quiet":false,"mutations":w.wait.mutations}))),
                    "page/renderCheckpoint" => return Ok(Some(json!({"reached":false}))),
                    _ => {}
                }
            }
            return Err(Refusal::failed(w.wait.why.take().unwrap_or_else(|| "the page did not answer in time".into())));
        }
        if answer.is_none() && now < w.next {
            return Ok(None);
        }
        if !w.wait.navigating && w.wait.result.is_none() && w.wait.script.is_none() && (w.waiting.is_none() || input) {
            if self.origin.is_some() && w.method == "page/navigate" && v.tell.edited() {
                return Err(Refusal::failed("The person has typed something on this page. Ask them before you leave it."));
            }
            self.check(&w.p, input || w.method == "page/navigate")?;
            if self.hold.is_some() && matches!(w.method.as_str(), "page/navigate" | "page/eval" | "ref/call" | "input/batch") {
                return Err(Refusal { data: json!({"until":null}), ..Refusal::new(-32012, "the person holds the page") });
            }
        }
        let answer = if let Some(answer) = answer {
            w.waiting = None;
            let replaced = w.sent_in != self.facts["documentId"];
            let waits = matches!(w.method.as_str(), "page/domQuiet" | "page/renderCheckpoint" | "page/navigate");
            // The document gave way to the next one in between, of which the engine may not have told yet. Who only looks, looks again.
            let looks = waits || matches!(w.method.as_str(), "snapshot" | "revision" | "page/read");
            if looks && (replaced || (answer.is_err() && (waits || now.duration_since(w.start) < HANDLED))) {
                w.wait.why = answer.err();
                w.wait.sample = None;
                w.next = now + TICK;
                return Ok(None);
            }
            if replaced && !matches!(w.method.as_str(), "page/eval" | "ref/call") {
                return Err(Refusal::failed("the document changed before the page answered"));
            }
            let text = answer.map_err(Refusal::failed)?;
            let mut response: Value = serde_json::from_str(&text).map_err(|_| Refusal::failed("the page did not answer with JSON"))?;
            if !response.is_object() {
                return Err(Refusal::failed("invalid page response"));
            }
            self.events(response["events"].take());
            if w.p["asset"].is_null() && matches!(w.method.as_str(), "page/eval" | "ref/call") {
                w.wait.script = response.get("pending").map(|id| (id.clone(), w.sent_in.clone()));
                if w.wait.script.is_some() {
                    w.next = now + TICK;
                    return Ok(None);
                }
            }
            Some(response)
        } else {
            None
        };
        if let Some((id, document)) = w.wait.script.clone() {
            if document != self.facts["documentId"] {
                return Err(Refusal::failed("the page went on before the script ended"));
            }
            return self.ask(w, v, json!({"do":"settled","id":id}));
        }
        match w.method.as_str() {
            "page/navigate" | "page/renderCheckpoint" | "page/domQuiet" => self.wait(w, v, answer),
            "page/eval" if w.p["checkUnchanged"] == true => self.checked_eval(w, v, answer),
            "input/batch" => self.input(w, v, answer),
            "screenshot" => self.picture(w, v, answer),
            _ => {
                if let Some(mut answer) = answer {
                    if w.method == "ref/call" && !w.wait.rests(&w.p, &mut answer) {
                        w.next = now + TICK;
                        return Ok(None);
                    }
                    let result = script::answer(&w.method, &w.p, answer, &mut self.snapshot, &self.facts["documentId"])?;
                    return Ok(Some(result));
                }
                let request = script::request(&w.method, &w.p, &self.snapshot)?;
                self.ask(w, v, request)
            }
        }
    }
    fn events(&mut self, items: Value) {
        for item in items.as_array().into_iter().flatten().take(32) {
            let Some(text) = item["text"].as_str() else { continue };
            self.console += 1;
            if item["kind"] == "exception" {
                self.event("Runtime.exceptionThrown", json!({"exceptionDetails":{"text":text}}));
            } else {
                self.event("Runtime.consoleAPICalled", json!({"type":item["kind"],"args":[{"type":"string","value":text}]}));
            }
        }
    }
}

pub fn same_origin(address: &Value, origin: &str) -> bool {
    address
        .as_str()
        .and_then(|text| Url::parse(text).ok())
        .is_some_and(|url| matches!(url.scheme(), "http" | "https") && url.origin().ascii_serialization() == origin)
}
