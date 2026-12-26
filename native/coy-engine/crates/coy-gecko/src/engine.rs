//! All page state stays on the host's thread. A page keeps a weak link to its own run, never to the one after it.
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use coy_engine_host::self_test::reach::Part;
use coy_engine_host::{Choice, Edit, Engine, EngineError, Extent, Facts, Files, Menu, Page, Painted, Size, Tell, keys};
use coy_frame_channel::{Damage, FrameWriter, InputEvent};
use memmap2::MmapRaw;
use serde_json::{Value, json};
use url::Url;

use crate::gecko::{Child, frames};
use crate::link::{Body, Link, Message, Wake, random};
use crate::proxy::Proxy;

const MAX: (u32, u32) = (3840, 2400);
const INITIAL: Size = Size { width: 1280, height: 900, scale: 1. };

fn failed(error: impl std::fmt::Display) -> EngineError {
    EngineError(error.to_string())
}

struct Picture {
    path: PathBuf,
    map: MmapRaw,
}

impl Picture {
    fn new(folder: &Path) -> Result<Self, EngineError> {
        let path = folder.join(random().map_err(failed)?);
        let file = OpenOptions::new().create_new(true).read(true).write(true).open(&path).map_err(failed)?;
        file.set_len(u64::from(MAX.0) * u64::from(MAX.1) * 4).map_err(failed)?;
        let map = memmap2::MmapOptions::new().map_raw_read_only(&file).map_err(failed)?;
        Ok(Self { path, map })
    }

    fn copy(&self, writer: &mut FrameWriter, width: u32, height: u32, damage: Damage) -> Result<(), EngineError> {
        if width == 0 || height == 0 || width > MAX.0 || height > MAX.1 || (width * height * 4) as usize > self.map.len() {
            return Err(failed("the picture does not fit"));
        }
        let buffer = writer.frame_buffer(width, height).map_err(failed)?;
        // The writer rotates slots. Each needs a whole picture even when the desktop will use only the damage.
        // SAFETY: both mappings have room for these bytes and are distinct files. Only a raw pointer ever sees the changing source.
        unsafe {
            std::ptr::copy_nonoverlapping(self.map.as_ptr(), buffer.as_mut_ptr(), buffer.len());
        }
        writer.publish(damage).map_err(failed)?;
        Ok(())
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

struct Run {
    child: Child,
    link: Rc<Link>,
    pages: HashMap<u64, Weak<View>>,
    last_question: u64,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.child.finish(&self.link);
    }
}

pub struct Gecko {
    folder: PathBuf,
    profile: PathBuf,
    guest: Option<Part>,
    wake: Wake,
    run: Option<Run>,
    next: u64,
    restarts: VecDeque<Instant>,
}

impl Gecko {
    pub fn new(folder: &Path, profile: &Path, guest: Option<Part>, wake: Wake) -> Result<(Self, String), EngineError> {
        let mut engine = Self { folder: folder.into(), profile: profile.into(), guest, wake, run: None, next: 0, restarts: VecDeque::new() };
        let how = engine.start()?;
        Ok((engine, how))
    }

    fn start(&mut self) -> Result<String, EngineError> {
        let link = Rc::new(Link::new(Proxy::new(self.guest), self.wake.clone()).map_err(failed)?);
        let (mut child, how) = Child::start(&self.folder, &self.profile, &link)?;
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if child.ended() || link.closed() || Instant::now() >= deadline {
                return Err(failed("Gecko did not say it was ready"));
            }
            match link.heard.recv_timeout(Duration::from_millis(50)) {
                Ok(Message { body: Body::Ready { .. }, .. }) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                _ => return Err(failed("Gecko did not begin with ready")),
            }
        }
        self.run = Some(Run { child, link, pages: HashMap::new(), last_question: 0 });
        Ok(how)
    }

    fn lost(&mut self) {
        if let Some(run) = self.run.take() {
            run.link.close();
            for page in run.pages.values().filter_map(Weak::upgrade) {
                page.tell.failed("Gecko ended");
            }
        }
    }
}

impl Engine for Gecko {
    type Page = Tab;

    fn open(&mut self, url: &Url, tell: Tell) -> Result<Tab, EngineError> {
        self.turn();
        if self.run.is_none() {
            self.restarts.retain(|when| when.elapsed() < Duration::from_secs(60));
            if self.restarts.len() >= 3 {
                return Err(failed("Gecko has restarted three times in a minute"));
            }
            self.restarts.push_back(Instant::now());
            self.start()?;
            if self.guest.is_none() {
                self.prove().map_err(failed)?;
            }
        }
        let run = self.run.as_mut().ok_or_else(|| failed("Gecko ended"))?;
        self.next += 1;
        let id = self.next;
        let picture = Picture::new(&frames(&self.profile))?;
        run.link.say(json!({"type":"open","page":id,"url":url.as_str(),"frames":picture.path,
            "width":INITIAL.width,"height":INITIAL.height,"scale":INITIAL.scale}))?;
        let view = Rc::new(View {
            tell,
            id,
            link: Rc::downgrade(&run.link),
            size: Cell::new(INITIAL),
            visible: Cell::default(),
            picture,
            pending: Cell::default(),
            last: Cell::default(),
            questions: RefCell::default(),
            elsewhere: Cell::default(),
        });
        run.pages.retain(|_, page| page.strong_count() != 0);
        run.pages.insert(id, Rc::downgrade(&view));
        Ok(Tab { view, modifiers: 0, clicks: 0 })
    }

    fn connects(&mut self, url: &Url) -> Result<(), EngineError> {
        let run = self.run.as_mut().ok_or_else(|| failed("Gecko ended"))?;
        self.next += 1;
        let id = self.next;
        run.link.say(json!({"type":"connect","url":url.as_str(),"id":id}))?;
        let until = Instant::now() + Duration::from_secs(6);
        while !run.link.closed() && Instant::now() < until {
            match run.link.heard.recv_timeout(Duration::from_millis(50)) {
                Ok(Message { body: Body::Connected { id: answer, ok }, .. }) if answer == id => {
                    return if ok { Ok(()) } else { Err(failed("Gecko refused the connection")) };
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                _ => break,
            }
        }
        self.lost();
        Err(failed("Gecko did not answer connect"))
    }

    fn prove(&mut self) -> Result<(), String> {
        let result = coy_engine_host::prove(|url| self.connects(url));
        if result.is_err() || self.run.as_ref().is_none_or(|run| run.link.closed()) {
            self.lost();
            result?;
            return Err("Gecko ended before it proved its rule".into());
        }
        Ok(())
    }

    fn turn(&mut self) {
        let Some(run) = &mut self.run else { return };
        if run.link.closed() || run.child.ended() {
            return self.lost();
        }
        for _ in 0..64 {
            match run.link.heard.try_recv() {
                Ok(Message { page: Some(page), body }) if page <= self.next => {
                    // A last frame may be on its way when a page closes.
                    if let Some(view) = run.pages.get(&page).and_then(Weak::upgrade)
                        && view.hear(body, &mut run.last_question, &run.link.proxy).is_err()
                    {
                        return self.lost();
                    }
                }
                Err(TryRecvError::Empty) => return,
                _ => return self.lost(),
            }
        }
        (self.wake)();
    }
}

struct View {
    tell: Tell,
    link: Weak<Link>,
    id: u64,
    size: Cell<Size>,
    visible: Cell<bool>,
    picture: Picture,
    pending: Cell<Option<Damage>>,
    last: Cell<u64>,
    elsewhere: Cell<bool>,
    questions: RefCell<HashMap<u64, u64>>,
}

impl View {
    fn say(&self, mut message: Value) {
        if let Some(link) = self.link.upgrade() {
            message["page"] = json!(self.id);
            if link.say(message).is_err() {
                link.close();
            }
        }
    }

    fn seen(&self) {
        self.say(json!({"type":"seen","number":self.last.get()}));
    }

    fn discard(&self) {
        if self.pending.take().is_some() {
            self.seen();
        }
    }

    fn hear(&self, body: Body, last_question: &mut u64, proxy: &Proxy) -> Result<(), ()> {
        let tell = &self.tell;
        let ask = |id: u64, desktop: u64| {
            self.questions.borrow_mut().insert(desktop, id);
        };
        match &body {
            Body::Dialog { id, .. } | Body::Choice { id, .. } | Body::Files { id, .. } | Body::Menu { id, .. } => {
                if *id <= *last_question || self.questions.borrow().len() >= 64 {
                    return Err(());
                }
                *last_question = *id;
            }
            _ => {}
        }
        match body {
            Body::Ready { .. } | Body::Connected { .. } => return Err(()),
            Body::Frame { number, width, height, x, y, w, h } => {
                if width > MAX.0 || height > MAX.1 || number <= self.last.get() || self.pending.get().is_some() {
                    return Err(());
                }
                self.last.set(number);
                let size = self.size.get();
                if self.visible.get() && (width, height) == (size.width, size.height) {
                    self.pending.set(Some(Damage { x, y, width: w, height: h }));
                } else {
                    self.seen();
                }
            }
            Body::Facts { url, title, loading, back, forward, icon, mut missing } => {
                if let Some(m) = &mut missing {
                    if self.elsewhere.get() {
                        return Ok(());
                    }
                    if let Some(why) = proxy.reason(&Url::parse(&m.at).map_err(|_| ())?) {
                        m.why = why;
                    }
                }
                let icon = icon.filter(|s| s.starts_with("data:image/png;base64,"));
                tell.facts(|facts| *facts = Facts { url, title, loading, back, forward, icon, missing });
            }
            Body::Cursor { kind } => tell.cursor(&kind),
            Body::Caret { x, y, width, height } => tell.caret(x.and_then(|x| Some([x, y?, width?, height?]))),
            Body::Extent { x, y, width, height, view_width, view_height, percent } => {
                tell.extent(Extent { x, y, width, height, view_width, view_height, percent })
            }
            Body::Opens { url } => tell.open(&Url::parse(&url).map_err(|_| ())?),
            Body::Leads { url } => {
                let allowed = tell.may_load(&Url::parse(&url).map_err(|_| ())?);
                self.elsewhere.set(!allowed);
                if !allowed {
                    self.say(json!({"type":"stop"}));
                }
            }
            Body::Copied { text } => tell.copied(text),
            Body::Dialog { id, kind, message, value } => ask(id, tell.dialog(kind, message, value)),
            Body::Choice { id, x, y, width, height, multiple, rows } => ask(id, tell.choice(Choice { id, x, y, width, height, multiple, rows }).0),
            Body::Files { id, multiple, folder, kinds } => ask(id, tell.files(Files { id, multiple, folder, kinds })),
            Body::Menu { id, x, y, link, picture, writes, edits } => ask(id, tell.menu(Menu { id, x, y, link, picture, writes, edits })),
            Body::Gone { id } => self.questions.borrow_mut().retain(|desktop, script| {
                if *script == id {
                    tell.gone(*desktop);
                }
                *script != id
            }),
            Body::Failed { why } => tell.failed(&why),
        }
        Ok(())
    }

    fn reply(&self, id: u64, mut message: Value) {
        if let Some(script) = self.questions.borrow_mut().remove(&id) {
            message["id"] = json!(script);
            self.say(message);
        }
    }
}

pub struct Tab {
    view: Rc<View>,
    modifiers: u8,
    clicks: u8,
}

impl Drop for Tab {
    fn drop(&mut self) {
        self.view.say(json!({"type":"close"}));
    }
}

impl Page for Tab {
    fn navigate(&mut self, url: &Url) {
        self.view.elsewhere.set(false);
        self.view.say(json!({"type":"navigate","url":url.as_str()}));
    }
    fn back(&mut self) {
        self.view.say(json!({"type":"back"}));
    }
    fn forward(&mut self) {
        self.view.say(json!({"type":"forward"}));
    }
    fn reload(&mut self) {
        self.view.say(json!({"type":"reload"}));
    }
    fn stop(&mut self) {
        self.view.say(json!({"type":"stop"}));
    }
    fn resize(&mut self, size: Size) {
        if self.view.size.replace(size) != size {
            self.view.discard();
            self.view.say(json!({"type":"resize","width":size.width,"height":size.height,"scale":size.scale}));
        }
    }
    fn zoom(&mut self, percent: u16) {
        self.view.say(json!({"type":"zoom","percent":percent}));
    }
    fn scroll_to(&mut self, x: f32, y: f32) {
        self.view.say(json!({"type":"scrollTo","x":x,"y":y}));
    }
    fn visible(&mut self, on: bool) {
        self.view.visible.set(on);
        self.view.say(json!({"type":"visible","on":on}));
        if !on {
            self.view.discard();
        }
    }
    fn focus(&mut self, on: bool) {
        if !on {
            self.modifiers = 0;
        }
        self.view.say(json!({"type":"focus","on":on}));
    }
    fn paste(&mut self, text: String) {
        self.view.say(json!({"type":"paste","text":text}));
    }
    fn answer(&mut self, id: u64, accept: bool, text: Option<String>) {
        self.view.reply(id, json!({"type":"answer","accept":accept,"text":text}));
    }
    fn choose(&mut self, id: u64, options: Vec<usize>) {
        self.view.reply(id, json!({"type":"choose","options":options}));
    }
    fn pick(&mut self, id: u64, paths: Vec<PathBuf>) {
        self.view.reply(id, json!({"type":"picked","paths":paths}));
    }
    fn edit(&mut self, id: u64, edit: Edit) {
        self.view.reply(id, json!({"type":"edit","edit":edit}));
    }
    fn leave(&mut self, id: u64) {
        self.view.reply(id, json!({"type":"leave"}));
    }
    fn pace(&self) -> Option<Duration> {
        None
    }
    fn paint(&mut self, writer: &mut FrameWriter) -> Result<Painted, EngineError> {
        let Some(damage) = self.view.pending.take() else { return Ok(Painted::Nothing) };
        let size = self.view.size.get();
        let copied = self.view.picture.copy(writer, size.width, size.height, damage);
        self.view.seen();
        copied.map(|_| Painted::Frame)
    }
    fn input(&mut self, event: InputEvent) {
        use InputEvent::*;
        let bits = self.modifiers;
        let pointer = |kind: &str, x: f32, y: f32, button: u8, clicks: u8| {
            json!({"type":"pointer","kind":kind,"x":x,"y":y,
            "button":button,"clicks":clicks,"modifiers":bits})
        };
        self.view.say(match event {
            PointerMove { x, y } => pointer("move", x, y, 0, 0),
            PointerDown { x, y, button, clicks } => {
                self.clicks = clicks;
                pointer("down", x, y, button, clicks)
            }
            PointerUp { x, y, button } => pointer("up", x, y, button, self.clicks),
            // The channel says which way the paper moves, the DOM which way the reader goes.
            Scroll { x, y, dx, dy } => json!({"type":"wheel","x":x,"y":y,"dx":-dx,"dy":-dy,"modifiers":bits}),
            KeyDown { key, text, modifiers } => {
                self.modifiers = modifiers;
                json!({"type":"key","key":keys::name(&key),"down":true,"text":text,"modifiers":modifiers})
            }
            KeyUp { key, modifiers } => {
                self.modifiers = modifiers;
                json!({"type":"key","key":keys::name(&key),"down":false,"text":null,"modifiers":modifiers})
            }
            ImeUpdate { text, selection } => {
                let offset = |at: u32| text.get(..at as usize).map(|s| s.encode_utf16().count());
                let selection = selection.and_then(|(a, b)| Some([offset(a)?, offset(b)?]));
                json!({"type":"compose","text":text,"selection":selection})
            }
            ImeCommit { text } => json!({"type":"commit","text":text}),
            ImeDismissed => json!({"type":"commit","text":""}),
            Resize { .. } | Ping { .. } => return,
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use coy_frame_channel::FrameReader;
    #[test]
    fn a_changed_pixel_arrives_with_the_rest_of_the_picture_and_its_damage() {
        let folder = std::env::temp_dir().join(crate::link::random().unwrap());
        std::fs::create_dir(&folder).unwrap();
        {
            let frame = Picture::new(&folder).unwrap();
            let mut writer = FrameWriter::create(&folder, "test", 2, 1).unwrap();
            let mut reader = FrameReader::open(&folder, "test").unwrap();
            let damage = Damage { x: 1, y: 0, width: 1, height: 1 };
            use std::io::Write;
            std::fs::OpenOptions::new().write(true).open(&frame.path).unwrap().write_all(&[0, 1, 2, 3, 4, 5, 6, 7]).unwrap();
            assert!(frame.copy(&mut writer, u32::MAX, 1, damage).is_err());
            frame.copy(&mut writer, 2, 1, damage).unwrap();
            let shown = reader.latest().unwrap();
            assert_eq!(shown.damage, damage);
            assert_eq!(shown.bgra, &[0, 1, 2, 3, 4, 5, 6, 7]);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
