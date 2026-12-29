//! Pages without an engine.
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use coy_engine_host::keys::{ALT, CONTROL, META};
use coy_engine_host::{
    Choice, Cookie, DialogKind, Edit, Engine, EngineError, Extent, Files, Menu, Missing, Page, Painted, Row, Shows, Size, Tell, Then, Why, pixels,
};
use coy_frame_channel::{Damage, FrameWriter, InputEvent};
use url::Url;

use super::draw::{CHOSEN, Canvas, INK, LETTER, MARK, PAPER, plain};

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

/// Leads to where this engine may not go, which the page learns only once it is there. No engine should do that, and the host has a second line for one
/// that does.
pub const REDIRECT: &str = "/redirect";
const LANDED: &str = "/landed";
/// There is no page below this, for the reason whose name comes next.
const MISSING: &str = "/missing/";

/// A page that is larger than any tab is there, as a site is that knows nothing of small windows. It says where it was pressed. The one at
/// `/wide/dark` is dark.
pub const WIDE: &str = "/wide";
pub const WIDE_SIZE: [f32; 2] = [1280., 4000.];

/// An address that is for the other engine: the web's for the one of this computer, and the other way round.
fn elsewhere(shows: Shows, path: &str) -> Option<Url> {
    let origin = if shows == Shows::Web { "http://localhost:3000" } else { "https://example.com" };
    Url::parse(origin).ok()?.join(path).ok()
}

fn missing(url: &Url) -> Option<Missing> {
    let why = url.path().strip_prefix(MISSING)?;
    let why = serde_json::from_value::<Why>(why.into()).unwrap_or(Why::Other);
    Some(Missing { at: url.origin().ascii_serialization(), why })
}

pub fn button(at: usize) -> [f32; 4] {
    [16., 104. + 38. * at as f32, 220., 30.]
}

/// What a person is asked with, in a second column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Thing {
    /// One of the lists of [`lists`].
    List(usize),
    File,
    Files,
    Folder,
    /// Links and a picture, for the right button.
    Link,
    LinkElsewhere,
    Picture,
}

pub const THINGS: [(Thing, &str); 9] = [
    (Thing::List(0), ""),
    (Thing::List(1), ""),
    (Thing::File, "FILE"),
    (Thing::Files, "PICTURES"),
    (Thing::Folder, "FOLDER"),
    (Thing::Link, "LINK"),
    (Thing::LinkElsewhere, "LINK ELSEWHERE"),
    (Thing::Picture, "PICTURE"),
    // At the foot of the page, where nothing fits below.
    (Thing::List(2), ""),
];

pub fn thing(at: usize, height: f32) -> [f32; 4] {
    if at + 1 == THINGS.len() { [16., height - 46., 90., 30.] } else { [252., 104. + 38. * at as f32, 220., 30.] }
}

/// A `<select>`: its rows, and whether several may be chosen.
pub struct List {
    rows: Vec<Row>,
    multiple: bool,
}

pub fn lists() -> [List; 3] {
    let row = |label: &str| Row { label: label.into(), ..Row::default() };
    let (heading, within) = (|label: &str| Row { heading: true, ..row(label) }, |label: &str| Row { within: true, ..row(label) });
    let places = vec![
        Row { chosen: true, ..row("어디든 좋아요") },
        heading("아시아"),
        within("대한민국"),
        within("일본"),
        Row { disabled: true, ..within("몽골 (매진)") },
        heading("Europe"),
        within("Deutschland"),
        within("France"),
        within("Llanfairpwllgwyngyllgogerychwyrndrobwllllantysiliogogoch, a village in Wales with the longest name of all"),
        row("Zebra"),
    ];
    let wishes = ["김치", "Käse", "Tomaten", "Oliven", "버섯", "Zwiebeln"].iter().enumerate();
    let wishes = wishes.map(|(at, label)| Row { chosen: at == 1, disabled: at == 3, ..row(label) }).collect();
    let years = (1900..2027).rev().map(|year| Row { chosen: year == 1990, ..row(&year.to_string()) }).collect();
    [List { rows: places, multiple: false }, List { rows: wishes, multiple: true }, List { rows: years, multiple: false }]
}

impl List {
    /// The numbers of the options that are chosen.
    pub fn chosen(&self) -> Vec<usize> {
        self.rows.iter().filter(|row| !row.heading).enumerate().filter(|(_, row)| row.chosen).map(|(at, _)| at).collect()
    }

    fn label(&self) -> String {
        let chosen = self.chosen();
        match (&chosen[..], self.multiple) {
            ([at], false) => self.rows.iter().filter(|row| !row.heading).nth(*at).map(|row| row.label.clone()).unwrap_or_default(),
            _ => format!("{} CHOSEN", chosen.len()),
        }
    }
}

#[derive(Default)]
pub struct StandIn {
    shows: Shows,
    /// Of each cookie that it was given its host and its name.
    jar: Vec<(String, String)>,
    /// What it has to say of them in its next turn, as an engine does that has to ask another process first.
    owes: Vec<Box<dyn FnOnce()>>,
    pages: Vec<Weak<RefCell<State>>>,
    #[cfg(test)]
    pub input: Option<std::sync::mpsc::Sender<InputEvent>>,
    #[cfg(test)]
    pub kept: bool,
}

impl StandIn {
    pub fn new(shows: Shows) -> Self {
        Self { shows, ..Self::default() }
    }
}

impl Engine for StandIn {
    type Page = Sheet;

    fn open(&mut self, url: &Url, tell: Tell) -> Result<Sheet, EngineError> {
        let mut state = State {
            shows: self.shows,
            #[cfg(test)]
            input: self.input.clone(),
            tell,
            touched: None,
            early: Cell::default(),
            history: Vec::new(),
            at: 0,
            size: Size { width: 1, height: 1, scale: 1. },
            loads_until: None,
            moves: false,
            step: 0,
            scroll: 0.,
            place: [0.; 2],
            percent: 100,
            told: Extent::default(),
            field: String::new(),
            marked: None,
            typing: false,
            all: false,
            cursor: "default",
            asked: None,
            dialogs: 0,
            lists: lists(),
            open: None,
            answer: String::new(),
            dirty: true,
            visible: false,
        };
        state.commit(url.clone());
        let state = Rc::new(RefCell::new(state));
        self.pages.retain(|page| page.strong_count() > 0);
        self.pages.push(Rc::downgrade(&state));
        Ok(Sheet(state))
    }

    /// It asks no server for anything, so it reaches none.
    fn connects(&mut self, _: &Url) -> Result<(), EngineError> {
        Err(EngineError("a stand-in does not connect".into()))
    }

    #[cfg(test)]
    fn keeps_at_once(&self) -> bool {
        self.kept
    }

    fn put(&mut self, cookies: Vec<Cookie>, then: Then<usize>) {
        let before = self.jar.len();
        self.jar.extend(cookies.into_iter().filter_map(|cookie| Some((cookie.domain.or(cookie.url.host_str().map(str::to_owned))?, cookie.name))));
        let put = self.jar.len() - before;
        self.owes.push(Box::new(move || then(Ok(put))));
    }

    fn forget(&mut self, site: &str, then: Then<()>) {
        self.jar.retain(|(host, _)| host != site && !host.ends_with(&format!(".{site}")));
        self.owes.push(Box::new(move || then(Ok(()))));
    }

    fn turn(&mut self) {
        self.owes.drain(..).for_each(|say| say());
        for page in self.pages.iter().filter_map(Weak::upgrade) {
            page.borrow_mut().tick();
        }
    }
}

pub struct Sheet(Rc<RefCell<State>>);

struct State {
    #[cfg(test)]
    input: Option<std::sync::mpsc::Sender<InputEvent>>,
    shows: Shows,
    tell: Tell,
    history: Vec<Url>,
    at: usize,
    size: Size,
    loads_until: Option<Instant>,
    moves: bool,
    step: usize,
    /// How far the stripes have moved.
    scroll: f32,
    /// What of a page that is larger than its room is in the left upper corner.
    place: [f32; 2],
    percent: u16,
    told: Extent,
    field: String,
    /// What the input method composes, which is not in the field yet.
    marked: Option<String>,
    /// The caret is in the field.
    typing: bool,
    /// All of the field's text is selected.
    all: bool,
    cursor: &'static str,
    asked: Option<u64>,
    dialogs: usize,
    lists: [List; 3],
    /// What the desktop shows of [`THINGS`], or the menu.
    open: Option<(u64, Option<Thing>)>,
    answer: String,
    dirty: bool,
    visible: bool,
    /// When the last event came.
    touched: Option<Instant>,
    /// How many questions the page at `/arriving` could not answer yet.
    early: Cell<u8>,
}

impl Page for Sheet {
    fn ask(&mut self, id: u64, script: coy_engine_host::Ask) {
        use serde_json::{Value, json};
        let state = self.0.borrow();
        let req: Value = serde_json::from_str(&script.text).unwrap_or_default();
        if req["text"] == "never" {
            return;
        }
        let value = match req["do"].as_str() {
            // Its first questions come while there is no document yet.
            Some(_) if state.history[state.at].path() == "/arriving" && state.early.get() < 3 => {
                state.early.set(state.early.get() + 1);
                return state.tell.told(id, Err("no document".into()));
            }
            Some("snapshot") => json!({"snapshotId":"s1","payload":{"elements":[{"ref":"e1"}]},"revision":1,"warnings":[]}),
            Some("mint") => json!({"count":1,"matches":[{"ref":"e1","role":"button","name":"Next"}]}),
            Some("revision") => json!({"revision":1,"observation":"one"}),
            Some("quiet") if !state.visible => json!({"render":0,"observation":"still"}),
            Some("call") if req["name"] == "ref-point-probe" => {
                let moves = state.history[state.at].path() == "/moving";
                json!({"x":if moves { id * 10 } else { 5 },"y":8})
            }
            Some("masks") if state.history[state.at].path() == "/no-masks" => json!(null),
            Some("masks") if state.history[state.at].path() == "/moving" => {
                json!({"rects":[
                    {"kind":"field","key":"a","x":if id.is_multiple_of(2) { 10 } else { 20 },"y":10,"width":4,"height":5},
                    {"kind":"frame","key":"b","x":27,"y":10,"width":4,"height":5},
                    {"kind":"field","key":"c","x":27,"y":40,"width":4,"height":5}
                ]})
            }
            Some("masks") => json!({"rects":[]}),
            Some("quiet") => json!({"render":id,"observation":"one","quietMs":500,"loading":false,"pendingFonts":0,"pendingImages":0,"mutations":1}),
            Some("read") if state.history[state.at].path() == "/round-trip" => {
                state.tell.top(None);
                state.tell.top(Some(&state.history[state.at]));
                json!({"payload":{"text":"not for this conversation"}})
            }
            Some("read") => json!({"payload":{"text":"a page"},"truncated":false}),
            Some("evaluate") if req["text"] == "popup" => {
                state.tell.open(&state.history[state.at]);
                json!(null)
            }
            Some("evaluate") if req["text"] == "dialog" => {
                state.tell.dialog(DialogKind::Confirm, "sure?".into(), None);
                json!(null)
            }
            // It has a value when it is asked for the second or third time.
            Some("evaluate") if req["text"] == "later" => return state.tell.told(id, Ok(json!({"pending":3}).to_string())),
            Some("settled") if req["id"] == 3 && !id.is_multiple_of(3) => return state.tell.told(id, Ok(json!({"pending":3}).to_string())),
            Some("settled") => json!("at last"),
            Some("evaluate") if req["text"] == "error" => return state.tell.told(id, Err("script failed".into())),
            _ => req,
        };
        state.tell.told(id, Ok(json!({"ok":value}).to_string()));
    }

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
        state.stands();
    }
    fn zoom(&mut self, percent: u16) {
        let mut state = self.0.borrow_mut();
        state.percent = percent;
        state.stands();
    }
    fn scroll_to(&mut self, x: f32, y: f32) {
        let mut state = self.0.borrow_mut();
        state.place = [x, y];
        state.stands();
        state.tell.extent(state.told);
    }
    fn input(&mut self, event: InputEvent) {
        #[cfg(test)]
        if let Some(sink) = &self.0.borrow().input {
            let _ = sink.send(event.clone());
        }
        let mut state = self.0.borrow_mut();
        state.touched = Some(Instant::now());
        state.input(event);
    }
    /// The page at `/slow` takes a while for each event, and the one at `/stuck` never gets to it.
    fn settled(&self) -> bool {
        let state = self.0.borrow();
        state.touched.is_none_or(|at| match state.history[state.at].path() {
            "/slow" => at.elapsed() >= LOAD,
            "/stuck" => false,
            _ => true,
        })
    }
    fn visible(&mut self, on: bool) {
        self.0.borrow_mut().visible = on;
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
    fn choose(&mut self, id: u64, options: Vec<usize>) {
        let mut state = self.0.borrow_mut();
        if let Some(Some(Thing::List(at))) = state.closes(id) {
            let rows = state.lists[at].rows.iter_mut().filter(|row| !row.heading).enumerate();
            rows.for_each(|(at, row)| row.chosen = options.contains(&at));
            state.answer = format!("CHOSEN {options:?}");
        }
    }
    fn pick(&mut self, id: u64, paths: Vec<PathBuf>) {
        let mut state = self.0.borrow_mut();
        if state.closes(id).is_some() {
            let names: Vec<_> = paths.iter().filter_map(|path| path.file_name()).map(|name| name.to_string_lossy()).collect();
            state.answer = format!("{}: {}", names.len(), names.join(" & "));
            state.tell.facts(|facts| facts.title = format!("Picked {}", names.join(" & ")));
        }
    }
    fn edit(&mut self, id: u64, edit: Edit) {
        let mut state = self.0.borrow_mut();
        if state.closes(id) != Some(None) {
            return;
        }
        if matches!(edit, Edit::Cut | Edit::Copy) {
            state.tell.copied(state.field.clone());
        }
        if edit == Edit::Cut {
            state.field.clear();
        }
        state.type_in(true);
        state.all = edit == Edit::SelectAll;
    }
    fn leave(&mut self, id: u64) {
        let mut state = self.0.borrow_mut();
        if state.closes(id).is_some() {
            state.answer = "LEFT".into();
        }
    }
    fn capture(&mut self, _id: u64, frames: &mut FrameWriter) -> Result<Painted, EngineError> {
        self.0.borrow_mut().dirty = true;
        self.paint(frames)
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
        let url = if url.path() == REDIRECT { elsewhere(self.shows, LANDED).unwrap_or(url) } else { url };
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

    fn is_wide(&self) -> bool {
        self.history[self.at].path().starts_with(WIDE)
    }

    /// How many logical pixels one of the page's own takes.
    fn zoom(&self) -> f32 {
        f32::from(self.percent) / 100.
    }

    /// The page stays within its room, and tells of the two if one has changed. A page that fits says nothing of it, unless the one before did not fit.
    fn stands(&mut self) {
        let view = [self.size.width, self.size.height].map(|pixels| pixels as f32 / self.size.scale / self.zoom());
        let whole = if self.is_wide() { [0, 1].map(|axis| WIDE_SIZE[axis].max(view[axis])) } else { view };
        self.place = [0, 1].map(|axis| self.place[axis].clamp(0., whole[axis] - view[axis]));
        let ([x, y], [width, height], [view_width, view_height]) = (self.place, whole, view);
        let extent = Extent { x, y, width, height, view_width, view_height, percent: self.percent };
        let before = std::mem::replace(&mut self.told, extent);
        let is_larger = |extent: &Extent| extent.width > extent.view_width || extent.height > extent.view_height;
        if before != extent && [before, extent].iter().any(is_larger) {
            self.tell.extent(extent);
        }
        self.dirty = true;
    }

    fn load(&mut self) {
        self.tell.top(Some(&self.history[self.at]));
        self.tell.document(true);
        self.loads_until = Some(Instant::now() + LOAD);
        self.place = [0.; 2];
        self.stands();
        self.type_in(false);
        for id in self.asked.take().into_iter().chain(self.open.take().map(|(id, _)| id)) {
            self.tell.gone(id);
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
        if self.history[self.at].path() == LANDED {
            // What a page that nobody may see could try before it is left.
            self.tell.copied("of the other side".into());
            self.asked = Some(self.tell.dialog(DialogKind::Confirm, "Who asks?".into(), None));
            self.opens(Some(Thing::File), |tell| tell.files(Files::default()));
        }
        if self.history[self.at].path() == "/crash" {
            self.tell.failed("the stand-in dies at this address");
        }
        self.dirty = true;
    }

    fn loaded(&mut self) {
        if self.loads_until.take().is_some() {
            let missing = missing(&self.history[self.at]);
            self.tell.facts(|facts| (facts.loading, facts.missing) = (false, missing));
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
            if self.all {
                self.field.clear();
            }
            self.field.push_str(text);
            self.type_in(true);
        }
    }

    /// Puts the caret into the field, behind its text, or takes it out.
    fn type_in(&mut self, on: bool) {
        if on {
            let text = plain(&self.field).len() + self.marked.as_deref().map_or(0, |marked| plain(marked).len());
            self.tell.caret(Some([FIELD[0] + 6. + text as f32 * LETTER.0, FIELD[1] + 6., 2., LETTER.1].map(|length| length * self.zoom())));
        } else if self.typing {
            self.tell.caret(None);
            self.marked = None;
        }
        (self.typing, self.all) = (on, false);
        self.dirty = true;
    }

    /// What was open under this number, which it is no more.
    fn closes(&mut self, id: u64) -> Option<Option<Thing>> {
        self.dirty = true;
        self.open.take_if(|(open, _)| *open == id).map(|(_, thing)| thing)
    }

    fn input(&mut self, event: InputEvent) {
        let over = |x: f32, y: f32| BUTTONS.into_iter().enumerate().find(|(at, _)| inside(button(*at), x, y)).map(|(_, (button, _))| button);
        let (zoom, [left, top]) = (self.zoom(), self.place);
        let event = match event {
            InputEvent::PointerMove { x, y } => InputEvent::PointerMove { x: x / zoom + left, y: y / zoom + top },
            InputEvent::PointerDown { x, y, button, clicks } => InputEvent::PointerDown { x: x / zoom + left, y: y / zoom + top, button, clicks },
            other => other,
        };
        if self.is_wide() {
            return self.input_wide(event);
        }
        let height = self.size.height as f32 / self.size.scale / zoom;
        let thing_at = |x: f32, y: f32| THINGS.into_iter().enumerate().find(|(at, _)| inside(thing(*at, height), x, y)).map(|(at, (kind, _))| (at, kind));
        match event {
            InputEvent::PointerMove { x, y } => {
                let kind = if inside(FIELD, x, y) {
                    "text"
                } else if over(x, y).is_some() || thing_at(x, y).is_some() {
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
                } else if let Some((at, kind)) = thing_at(x, y) {
                    self.press_thing(kind, thing(at, height));
                }
            }
            InputEvent::PointerDown { x, y, button: 2, .. } => {
                let writes = inside(FIELD, x, y);
                if writes != self.typing {
                    self.type_in(writes);
                }
                let kind = thing_at(x, y).map(|(_, kind)| kind);
                let beside = |path: &str| self.history[self.at].join(path).ok().map(String::from);
                let link = match kind {
                    Some(Thing::Link) => beside("/linked"),
                    Some(Thing::LinkElsewhere) => elsewhere(self.shows, "/linked").map(String::from),
                    _ => None,
                };
                let edits = [(Edit::Cut, writes && self.all), (Edit::Copy, writes && self.all), (Edit::SelectAll, writes && !self.field.is_empty())];
                let edits = edits.into_iter().filter(|(_, can)| *can).map(|(edit, _)| edit).collect();
                let picture = (kind == Some(Thing::Picture)).then(|| beside("/picture.png")).flatten();
                let [x, y] = [x, y].map(|length| length * zoom);
                self.opens(None, |tell| tell.menu(Menu { x, y, link, picture, writes, edits, ..Menu::default() }));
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

    fn input_wide(&mut self, event: InputEvent) {
        match event {
            InputEvent::PointerDown { x, y, button, .. } => {
                self.answer = format!("BUTTON {button} AT {x:.0} {y:.0}");
                self.dirty = true;
            }
            InputEvent::Scroll { dx, dy, .. } => {
                let zoom = self.zoom();
                self.place = [self.place[0] - dx / zoom, self.place[1] - dy / zoom];
                self.stands();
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
                if let Some(url) = elsewhere(self.shows, "/link") {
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

    fn press_thing(&mut self, kind: Thing, place: [f32; 4]) {
        let [x, y, width, height] = place.map(|length| length * self.zoom());
        let kinds = |kinds: &[&str]| kinds.iter().map(|&kind| kind.to_owned()).collect();
        match kind {
            Thing::List(at) => {
                let List { rows, multiple } = &self.lists[at];
                let choice = Choice { x, y, width, height, multiple: *multiple, rows: rows.clone(), ..Choice::default() };
                self.opens(Some(kind), |tell| tell.choice(choice).0);
            }
            Thing::File => self.opens(Some(kind), |tell| tell.files(Files::default())),
            Thing::Files => {
                let files = Files { multiple: true, kinds: kinds(&["png", "jpg", "jpeg", "webp", "gif"]), ..Files::default() };
                self.opens(Some(kind), |tell| tell.files(files));
            }
            Thing::Folder => self.opens(Some(kind), |tell| tell.files(Files { folder: true, ..Files::default() })),
            Thing::Link => {
                if let Ok(url) = self.history[self.at].join("/linked") {
                    self.go(&url);
                }
            }
            Thing::LinkElsewhere => self.press(Button::Elsewhere),
            Thing::Picture => {}
        }
    }

    /// Asks the desktop for one of these. The one before is over.
    fn opens(&mut self, kind: Option<Thing>, ask: impl FnOnce(&Tell) -> u64) {
        if let Some((id, _)) = self.open.take() {
            self.tell.gone(id);
        }
        self.open = Some((ask(&self.tell), kind));
    }

    /// Each address has its own.
    fn color(&self) -> [u8; 4] {
        let sum = self.history[self.at].as_str().bytes().fold(7u32, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte.into()));
        [130 + (sum % 90) as u8, 130 + (sum / 90 % 90) as u8, 130 + (sum / 8100 % 90) as u8, 255]
    }

    fn paint(&mut self, frames: &mut FrameWriter) -> Result<Painted, EngineError> {
        if !std::mem::take(&mut self.dirty) && !self.tell.alone() {
            return Ok(Painted::Nothing);
        }
        let Size { width, height, scale } = self.size;
        let failed = |error: coy_frame_channel::ChannelError| EngineError(error.to_string());
        let (scale, from) = (scale * self.zoom(), self.place);
        let mut canvas = Canvas { pixels: frames.frame_buffer(width, height).map_err(failed)?, width: width as usize, scale, from };
        if self.is_wide() {
            draw_wide(&mut canvas, &self.answer, self.history[self.at].path().ends_with("dark"));
            frames.publish(Damage::default()).map_err(failed)?;
            return Ok(Painted::Frame);
        }
        canvas.stripes(self.color(), self.step * 2 + self.scroll as usize);
        canvas.text(self.history[self.at].as_str(), 16., 20., INK);
        canvas.rect(FIELD, PAPER);
        let mut end = FIELD[0] + 6.;
        for (text, marked) in [(Some(&self.field), false), (self.marked.as_ref(), true)] {
            let Some(text) = text else { continue };
            let width = plain(text).len() as f32 * LETTER.0;
            if self.all {
                canvas.rect([end, FIELD[1] + 5., width, 20.], CHOSEN);
            }
            canvas.text(text, end, FIELD[1] + 8., INK);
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
        for (at, (kind, label)) in THINGS.into_iter().enumerate() {
            let place = thing(at, height as f32 / scale);
            canvas.rect(place, PAPER);
            let label = if let Thing::List(at) = kind { self.lists[at].label() } else { label.into() };
            let room = ((place[2] - 16.) / LETTER.0) as usize;
            canvas.text(&plain(&label).chars().take(room).collect::<String>(), place[0] + 8., place[1] + 8., INK);
        }
        canvas.text(&self.answer, 16., button(6)[1] + 8., INK);
        frames.publish(Damage::default()).map_err(failed)?;
        Ok(Painted::Frame)
    }
}

/// Something like the front page of a newspaper: a band across, four columns of cards, and one at the right end that a small tab does not show.
fn draw_wide(canvas: &mut Canvas<'_>, answer: &str, is_dark: bool) {
    const BAND: [u8; 4] = [92, 60, 28, 255];
    const LINE: [u8; 4] = [214, 208, 204, 255];
    const PICTURES: [[u8; 4]; 4] = [[196, 160, 104, 255], [120, 176, 128, 255], [110, 140, 214, 255], [180, 130, 170, 255]];
    let (page, ink) = if is_dark { ([23, 17, 13, 255], [230, 226, 220, 255]) } else { ([255; 4], INK) };
    canvas.pixels.as_chunks_mut::<4>().0.fill(page);
    canvas.rect([0., 0., WIDE_SIZE[0], 72.], BAND);
    canvas.text("THE WIDE PAGE", 24., 28., PAPER);
    canvas.text("SIGN IN", WIDE_SIZE[0] - 108., 28., PAPER);
    canvas.text(answer, 24., 90., MARK);
    for row in 0..14 {
        for column in 0..4 {
            let (x, y) = (24. + 312. * column as f32, 120. + 272. * row as f32);
            canvas.rect([x, y, 296., 150.], PICTURES[(row + column) % 4]);
            canvas.text(&format!("STORY {}-{}", row + 1, column + 1), x, y + 164., ink);
            for (line, width) in [296., 280., 180.].into_iter().enumerate() {
                canvas.rect([x, y + 194. + 18. * line as f32, width, 8.], LINE);
            }
        }
    }
    canvas.rect([0., WIDE_SIZE[1] - 64., WIDE_SIZE[0], 64.], BAND);
    canvas.text("THE END", 24., WIDE_SIZE[1] - 40., PAPER);
}

fn inside([left, top, width, height]: [f32; 4], x: f32, y: f32) -> bool {
    (left..left + width).contains(&x) && (top..top + height).contains(&y)
}
