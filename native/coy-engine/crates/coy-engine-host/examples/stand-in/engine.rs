//! Pages without an engine.
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use coy_engine_host::keys::{ALT, CONTROL, META};
use coy_engine_host::{DialogKind, Engine, EngineError, Page, Painted, Size, Tell, pixels};
use coy_frame_channel::{Damage, FrameWriter, InputEvent};
use url::Url;

use super::draw::{Canvas, INK, LETTER, MARK, PAPER, plain};

/// Long enough to see that a page loads.
const LOAD: Duration = Duration::from_millis(150);
const FRAME: Duration = Duration::from_millis(16);

pub const FIELD: [f32; 4] = [16., 56., 480., 30.];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Move,
    Next,
    Elsewhere,
    NewTab,
    /// Goes to [`REDIRECT`].
    Redirect,
    Dialog,
}

pub const BUTTONS: [(Button, &str); 6] = [
    (Button::Move, "MOVE"),
    (Button::Next, "NEXT PAGE"),
    (Button::Elsewhere, "ELSEWHERE"),
    (Button::NewTab, "NEW TAB"),
    (Button::Redirect, "REDIRECT"),
    (Button::Dialog, "DIALOG"),
];

/// Leads to the web, which the page learns only once it is there: so it is with a redirect in Servo.
pub const REDIRECT: &str = "/redirect";
const LANDED: &str = "https://example.com/landed";

pub fn button(at: usize) -> [f32; 4] {
    [16., 104. + 38. * at as f32, 220., 30.]
}

#[derive(Default)]
pub struct StandIn {
    pages: Vec<Weak<RefCell<State>>>,
}

impl Engine for StandIn {
    type Page = Sheet;

    fn open(&mut self, url: &Url, tell: Tell) -> Result<Sheet, EngineError> {
        let mut state = State {
            tell,
            history: Vec::new(),
            at: 0,
            size: Size { width: 1, height: 1, scale: 1. },
            loads_until: None,
            moves: false,
            step: 0,
            scroll: 0.,
            field: String::new(),
            marked: None,
            typing: false,
            cursor: "default",
            asked: None,
            dialogs: 0,
            answer: String::new(),
            dirty: true,
        };
        state.commit(url.clone());
        let state = Rc::new(RefCell::new(state));
        self.pages.retain(|page| page.strong_count() > 0);
        self.pages.push(Rc::downgrade(&state));
        Ok(Sheet(state))
    }

    fn turn(&mut self) {
        for page in self.pages.iter().filter_map(Weak::upgrade) {
            page.borrow_mut().tick();
        }
    }
}

pub struct Sheet(Rc<RefCell<State>>);

struct State {
    tell: Tell,
    history: Vec<Url>,
    at: usize,
    size: Size,
    loads_until: Option<Instant>,
    moves: bool,
    step: usize,
    scroll: f32,
    field: String,
    /// What the input method composes, which is not in the field yet.
    marked: Option<String>,
    /// The caret is in the field.
    typing: bool,
    cursor: &'static str,
    asked: Option<u64>,
    dialogs: usize,
    answer: String,
    dirty: bool,
}

impl Page for Sheet {
    fn navigate(&mut self, url: &Url) {
        self.0.borrow_mut().commit(url.clone());
    }
    fn back(&mut self) {
        self.0.borrow_mut().travel(-1);
    }
    fn forward(&mut self) {
        self.0.borrow_mut().travel(1);
    }
    fn reload(&mut self) {
        self.0.borrow_mut().load();
    }
    fn stop(&mut self) {
        self.0.borrow_mut().loaded();
    }
    fn resize(&mut self, size: Size) {
        let mut state = self.0.borrow_mut();
        state.size = size;
        state.dirty = true;
    }
    fn input(&mut self, event: InputEvent) {
        self.0.borrow_mut().input(event);
    }
    fn visible(&mut self, on: bool) {
        self.0.borrow_mut().dirty |= on;
    }
    fn focus(&mut self, _: bool) {}
    fn paste(&mut self, text: String) {
        self.0.borrow_mut().put(&text);
    }
    fn answer(&mut self, id: u64, accept: bool, text: Option<String>) {
        let mut state = self.0.borrow_mut();
        if state.asked.take_if(|asked| *asked == id).is_some() {
            state.answer = format!("{} {}", if accept { "YES" } else { "NO" }, text.unwrap_or_default());
            state.dirty = true;
        }
    }
    fn paint(&mut self, frames: &mut FrameWriter) -> Result<Painted, EngineError> {
        self.0.borrow_mut().paint(frames)
    }
    fn pace(&self) -> Option<Duration> {
        let state = self.0.borrow();
        (state.moves || state.loads_until.is_some()).then_some(FRAME)
    }
}

impl State {
    fn commit(&mut self, url: Url) {
        let url = if url.path() == REDIRECT { url.join(LANDED).unwrap_or(url) } else { url };
        self.history.truncate(self.at + 1);
        self.history.push(url);
        self.at = self.history.len() - 1;
        self.load();
    }

    fn travel(&mut self, by: isize) {
        if let Some(at) = self.at.checked_add_signed(by).filter(|at| *at < self.history.len()) {
            self.at = at;
            self.load();
        }
    }

    fn load(&mut self) {
        self.loads_until = Some(Instant::now() + LOAD);
        self.type_in(false);
        if let Some(id) = self.asked.take() {
            self.tell.dialog_gone(id);
        }
        let url = self.history[self.at].clone();
        let color = self.color();
        self.tell.facts(|facts| {
            facts.title = format!("Stand-in {}{}", url.host_str().unwrap_or_default(), url.path());
            facts.icon = pixels::icon(&[color[2], color[1], color[0], 255].repeat(256), 16, 16);
            facts.url = url.into();
            facts.loading = true;
            facts.back = self.at > 0;
            facts.forward = self.at + 1 < self.history.len();
        });
        if self.history[self.at].as_str() == LANDED {
            // What a page of the web may try before it is left.
            self.tell.copied("of the web".into());
            self.asked = Some(self.tell.dialog(DialogKind::Confirm, "Who asks?".into(), None));
        }
        if self.history[self.at].path() == "/crash" {
            self.tell.failed("the stand-in dies at this address");
        }
        self.dirty = true;
    }

    fn loaded(&mut self) {
        if self.loads_until.take().is_some() {
            self.tell.facts(|facts| facts.loading = false);
            self.dirty = true;
        }
    }

    fn tick(&mut self) {
        if self.loads_until.is_some_and(|until| until <= Instant::now()) {
            self.loaded();
        }
        if self.moves {
            self.step += 1;
            self.dirty = true;
        }
    }

    fn go(&mut self, url: &Url) {
        if self.tell.may_load(url) {
            self.commit(url.clone());
        }
    }

    fn put(&mut self, text: &str) {
        if self.typing {
            self.marked = None;
            self.field.push_str(text);
            self.type_in(true);
        }
    }

    /// Puts the caret into the field, behind its text, or takes it out.
    fn type_in(&mut self, on: bool) {
        if on {
            let text = plain(&self.field).len() + self.marked.as_deref().map_or(0, |marked| plain(marked).len());
            self.tell.caret(Some([FIELD[0] + 6. + text as f32 * LETTER.0, FIELD[1] + 6., 2., LETTER.1]));
        } else if self.typing {
            self.tell.caret(None);
            self.marked = None;
        }
        self.typing = on;
        self.dirty = true;
    }

    fn input(&mut self, event: InputEvent) {
        let over = |x: f32, y: f32| BUTTONS.into_iter().enumerate().find(|(at, _)| inside(button(*at), x, y)).map(|(_, (button, _))| button);
        match event {
            InputEvent::PointerMove { x, y } => {
                let kind = if inside(FIELD, x, y) {
                    "text"
                } else if over(x, y).is_some() {
                    "pointer"
                } else {
                    "default"
                };
                if std::mem::replace(&mut self.cursor, kind) != kind {
                    self.tell.cursor(kind);
                }
            }
            InputEvent::PointerDown { x, y, button: 0, .. } => {
                self.type_in(inside(FIELD, x, y));
                if let Some(button) = over(x, y) {
                    self.press(button);
                }
            }
            InputEvent::Scroll { dy, .. } => {
                self.scroll = (self.scroll - dy).max(0.);
                self.dirty = true;
            }
            InputEvent::KeyDown { key, modifiers, .. } if modifiers & (CONTROL | META) != 0 => {
                if matches!(key.as_str(), "c" | "x") && self.typing {
                    self.tell.copied(self.field.clone());
                    if key == "x" {
                        self.field.clear();
                        self.type_in(true);
                    }
                }
            }
            InputEvent::KeyDown { key, text, modifiers } if self.typing && modifiers & ALT == 0 => match key.as_str() {
                "Backspace" => {
                    self.field.pop();
                    self.type_in(true);
                }
                "Enter" => {
                    let mut url = self.history[self.at].clone();
                    url.query_pairs_mut().clear().append_pair("field", &self.field);
                    self.go(&url);
                }
                key if key.chars().count() == 1 => self.put(&text.unwrap_or_else(|| key.into())),
                _ => {}
            },
            InputEvent::ImeUpdate { text, .. } if self.typing => {
                self.marked = Some(text).filter(|text| !text.is_empty());
                self.type_in(true);
            }
            InputEvent::ImeCommit { text } => self.put(&text),
            InputEvent::ImeDismissed if self.typing => {
                self.marked = None;
                self.type_in(true);
            }
            _ => {}
        }
    }

    fn press(&mut self, button: Button) {
        let here = self.history[self.at].clone();
        let beside = |path: &str| here.join(path).ok();
        match button {
            Button::Move => self.moves = !self.moves,
            Button::Next => {
                if let Some(url) = beside(&format!("/page-{}", self.at + 1)) {
                    self.go(&url);
                }
            }
            Button::Elsewhere => {
                if let Ok(url) = Url::parse("https://example.com/link") {
                    self.go(&url);
                }
            }
            Button::NewTab => {
                if let Some(url) = beside("/tab") {
                    self.tell.open(&url);
                }
            }
            Button::Redirect => {
                if let Some(url) = beside(REDIRECT) {
                    self.go(&url);
                }
            }
            Button::Dialog => {
                if self.asked.is_none() {
                    let kind = [DialogKind::Alert, DialogKind::Confirm, DialogKind::Prompt][self.dialogs % 3];
                    self.dialogs += 1;
                    let value = (kind == DialogKind::Prompt).then(|| self.field.clone());
                    self.asked = Some(self.tell.dialog(kind, format!("The page asks for the {}. time.", self.dialogs), value));
                }
            }
        }
        self.dirty = true;
    }

    /// Each address has its own.
    fn color(&self) -> [u8; 4] {
        let sum = self.history[self.at].as_str().bytes().fold(7u32, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte.into()));
        [130 + (sum % 90) as u8, 130 + (sum / 90 % 90) as u8, 130 + (sum / 8100 % 90) as u8, 255]
    }

    fn paint(&mut self, frames: &mut FrameWriter) -> Result<Painted, EngineError> {
        if !std::mem::take(&mut self.dirty) {
            return Ok(Painted::Nothing);
        }
        let Size { width, height, scale } = self.size;
        let failed = |error: coy_frame_channel::ChannelError| EngineError(error.to_string());
        let mut canvas = Canvas { pixels: frames.frame_buffer(width, height).map_err(failed)?, width: width as usize, scale };
        canvas.stripes(self.color(), self.step * 2 + self.scroll as usize);
        canvas.text(self.history[self.at].as_str(), 16., 20., INK);
        canvas.rect(FIELD, PAPER);
        let mut end = FIELD[0] + 6.;
        for (text, marked) in [(Some(&self.field), false), (self.marked.as_ref(), true)] {
            let Some(text) = text else { continue };
            canvas.text(text, end, FIELD[1] + 8., INK);
            let width = plain(text).len() as f32 * LETTER.0;
            if marked {
                canvas.rect([end, FIELD[1] + 25., width, 2.], MARK);
            }
            end += width;
        }
        if self.typing {
            canvas.rect([end, FIELD[1] + 5., 2., 20.], MARK);
        }
        for (at, (kind, label)) in BUTTONS.into_iter().enumerate() {
            let place = button(at);
            canvas.rect(place, if kind == Button::Move && self.moves { MARK } else { PAPER });
            canvas.text(label, place[0] + 8., place[1] + 8., INK);
        }
        canvas.text(&self.answer, 252., button(5)[1] + 8., INK);
        frames.publish(Damage::default()).map_err(failed)?;
        Ok(Painted::Frame)
    }
}

fn inside([left, top, width, height]: [f32; 4], x: f32, y: f32) -> bool {
    (left..left + width).contains(&x) && (top..top + height).contains(&y)
}
