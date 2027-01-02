//! All page state stays on the host's thread. The core starts a new program if this one loses Gecko.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use coy_engine_host::self_test::reach::Part;
use coy_engine_host::{Choice, Cookie, Edit, Engine, EngineError, Extent, Facts, Files, Menu, Page, Painted, SameSite, Size, Tell, Then, keys};
use coy_frame_channel::{Damage, FrameWriter, InputEvent};
use memmap2::MmapRaw;
use serde_json::{Value, json};
use url::Url;

use crate::gecko::Child;
use crate::link::{Body, Link, Message, Wake};
use crate::proxy::Proxy;

const MAX: (u32, u32) = (3840, 2400);
const INITIAL: Size = Size { width: 1280, height: 900, scale: 1. };

fn failed(error: impl std::fmt::Display) -> EngineError {
    EngineError(error.to_string())
}

struct Picture {
    path: PathBuf,
    source: Option<Source>,
}

enum Source {
    Mapped(MmapRaw),
    File(fs::File),
}

fn can_map() -> bool {
    #[cfg(target_os = "linux")]
    {
        // Landlock first forbids shortening a shared file in version 3. On older kernels a mapped read could end the program with SIGBUS.
        // SAFETY: LANDLOCK_CREATE_RULESET_VERSION takes neither a pointer nor a size.
        unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<libc::c_void>(), 0usize, 1u32) >= 3 }
    }
    #[cfg(not(target_os = "linux"))]
    false
}

impl Source {
    fn read(&self, buffer: &mut [u8]) -> std::io::Result<()> {
        match self {
            Self::Mapped(map) => {
                if buffer.len() > map.len() {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
                // SAFETY: both mappings have room for these bytes and are distinct files. Only a raw pointer sees the changing source.
                unsafe { std::ptr::copy_nonoverlapping(map.as_ptr(), buffer.as_mut_ptr(), buffer.len()) };
                Ok(())
            }
            #[cfg(unix)]
            Self::File(file) => std::os::unix::fs::FileExt::read_exact_at(file, buffer, 0),
            #[cfg(windows)]
            Self::File(file) => {
                use std::os::windows::fs::FileExt;
                let mut at = 0;
                while at < buffer.len() {
                    let n = file.seek_read(&mut buffer[at..], at as u64)?;
                    if n == 0 {
                        return Err(std::io::ErrorKind::UnexpectedEof.into());
                    }
                    at += n;
                }
                Ok(())
            }
        }
    }
}

impl Picture {
    fn new(folder: &Path, id: u64) -> Result<Self, EngineError> {
        let path = folder.join(id.to_string());
        let file = OpenOptions::new().create_new(true).read(true).write(true).open(&path).map_err(failed)?;
        file.set_len(u64::from(MAX.0) * u64::from(MAX.1) * 4).map_err(failed)?;
        let source = if can_map() { Source::Mapped(memmap2::MmapOptions::new().map_raw_read_only(&file).map_err(failed)?) } else { Source::File(file) };
        Ok(Self { path, source: Some(source) })
    }

    fn copy(&self, writer: &mut FrameWriter, width: u32, height: u32, damage: Damage) -> Result<(), EngineError> {
        if width == 0 || height == 0 || width > MAX.0 || height > MAX.1 {
            return Err(failed("the picture does not fit"));
        }
        let buffer = writer.frame_buffer(width, height).map_err(failed)?;
        // The writer rotates slots. Each needs a whole picture even when the desktop will use only the damage.
        self.source.as_ref().ok_or_else(|| failed("the picture is closed"))?.read(buffer).map_err(failed)?;
        writer.publish(damage).map_err(failed)?;
        Ok(())
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        drop(self.source.take());
        let _ = fs::remove_file(&self.path);
    }
}

/// Gets the `count` of `done`.
type Answer = Box<dyn FnOnce(Option<u64>)>;

pub struct Gecko {
    child: Child,
    link: Rc<Link>,
    pages: HashMap<u64, Weak<View>>,
    last_question: u64,
    proof: u64,
    wake: Wake,
    lost: Option<&'static str>,
    /// Who waits for the scripts to say `done`, by the number of the request. A Gecko that ends takes them with it, and then so does the program.
    asked: HashMap<u64, Answer>,
    asks: u64,
}

impl Drop for Gecko {
    fn drop(&mut self) {
        self.child.finish(&self.link);
    }
}

impl Gecko {
    pub fn new(folder: &Path, profile: &Path, kind: coy_engine_fence::Kind, guest: Option<Part>, wake: Wake) -> Result<(Self, String), EngineError> {
        let link = Rc::new(Link::new(Proxy::new(guest), wake.clone()).map_err(failed)?);
        let (mut child, how) = Child::start(folder, profile, kind, &link)?;
        let deadline = Instant::now() + Duration::from_secs(if cfg!(windows) { 45 } else { 20 });
        loop {
            if child.ended() || link.closed() || Instant::now() >= deadline {
                return Err(failed("Gecko did not say it was ready"));
            }
            match link.heard.recv_timeout(Duration::from_millis(50)) {
                Ok(Message { body: Body::Ready { .. }, .. }) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Ok(_) => continue,
                Err(_) => return Err(failed("Gecko did not begin with ready")),
            }
        }
        #[cfg(target_os = "linux")]
        link.say(json!({"type":"fonts", "directories":coy_engine_fence::fonts::directories()}))?;
        Ok((Self { child, link, pages: HashMap::new(), last_question: 0, proof: 0, wake, lost: None, asked: HashMap::new(), asks: 0 }, how))
    }

    fn lost(&mut self, why: &'static str) {
        if self.lost.is_some() {
            return;
        }
        self.lost = Some(why);
        self.link.close();
        for page in self.pages.values().filter_map(Weak::upgrade) {
            page.tell.failed(why);
        }
    }
}

/// How many cookies go in one message, which may be no longer than 1 MiB. A browser keeps none that has more than 4 KiB.
const AT_ONCE: usize = 50;

fn in_words_of_the_scripts(cookie: &Cookie) -> Value {
    // The dot says that the cookie counts for all below the host.
    let host = cookie.domain.as_ref().map(|domain| format!(".{domain}")).or_else(|| cookie.url.host_str().map(str::to_owned));
    let same_site = cookie.same_site.map(|same_site| match same_site {
        SameSite::None => "none",
        SameSite::Lax => "lax",
        SameSite::Strict => "strict",
    });
    json!({"host":host,"path":cookie.path,"name":cookie.name,"value":cookie.value,"expires":cookie.expires,
        "secure":cookie.secure,"httpOnly":cookie.http_only,"sameSite":same_site})
}

impl Engine for Gecko {
    type Page = Tab;

    fn put(&mut self, cookies: Vec<Cookie>, then: Then<usize>) {
        self.asks += 1;
        let id = self.asks;
        let mut parts = cookies.chunks(AT_ONCE).peekable();
        while let Some(part) = parts.next() {
            let part: Vec<_> = part.iter().map(in_words_of_the_scripts).collect();
            if let Err(error) = self.link.say(json!({"type":"cookies","id":id,"cookies":part,"last":parts.peek().is_none()})) {
                return then(Err(error));
            }
        }
        if cookies.is_empty() {
            return then(Ok(0));
        }
        let count = |count: Option<u64>| count.and_then(|count| usize::try_from(count).ok()).ok_or_else(|| failed("Gecko did not take the cookies"));
        self.asked.insert(id, Box::new(move |answer| then(count(answer))));
    }

    fn forget(&mut self, site: &str, then: Then<()>) {
        self.asks += 1;
        if let Err(error) = self.link.say(json!({"type":"forget","id":self.asks,"site":site})) {
            return then(Err(error));
        }
        self.asked.insert(self.asks, Box::new(move |answer| then(answer.map(drop).ok_or_else(|| failed("Gecko did not forget all of the site")))));
    }

    fn ended(&self) -> Option<&str> {
        self.lost
    }

    fn open(&mut self, url: &Url, tell: Tell) -> Result<Tab, EngineError> {
        self.turn();
        if let Some(why) = self.lost {
            return Err(failed(why));
        }
        let id = self.link.next_page();
        let picture = Picture::new(&self.child.frames, id)?;
        self.link.say(json!({"type":"open","page":id,"url":url.as_str(),"frames":picture.path,"agent":tell.alone(),
            "width":INITIAL.width,"height":INITIAL.height,"scale":INITIAL.scale}))?;
        let view = Rc::new(View {
            tell,
            id,
            link: Rc::downgrade(&self.link),
            size: Cell::new(INITIAL),
            visible: Cell::default(),
            picture,
            pending: Cell::default(),
            capture: Cell::default(),
            last: Cell::default(),
            questions: RefCell::default(),
            elsewhere: Cell::default(),
            handled: Cell::default(),
            typed: Cell::default(),
        });
        self.pages.retain(|_, page| page.strong_count() != 0);
        self.pages.insert(id, Rc::downgrade(&view));
        Ok(Tab { view, modifiers: 0, clicks: 0, pressed: 0, typed: 0 })
    }

    fn connects(&mut self, url: &Url) -> Result<(), EngineError> {
        self.proof += 1;
        let id = self.proof;
        self.link.say(json!({"type":"connect","url":url.as_str(),"id":id}))?;
        let until = Instant::now() + Duration::from_secs(6);
        while !self.link.closed() && Instant::now() < until {
            match self.link.heard.recv_timeout(Duration::from_millis(50)) {
                Ok(Message { body: Body::Connected { id: answer, ok }, .. }) if answer == id => {
                    return if ok { Ok(()) } else { Err(failed("Gecko refused the connection")) };
                }
                Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            }
        }
        self.lost("Gecko did not answer connect");
        Err(failed("Gecko did not answer connect"))
    }

    fn prove(&mut self) -> Result<(), String> {
        coy_engine_host::prove(|url| self.connects(url))?;
        if self.link.closed() {
            return Err("Gecko ended before it proved its rule".into());
        }
        Ok(())
    }

    fn turn(&mut self) {
        if self.child.ended() {
            return self.lost("Gecko's process ended");
        }
        if self.link.closed() {
            return self.lost("the connection to Gecko ended");
        }
        for _ in 0..64 {
            match self.link.heard.try_recv() {
                Ok(Message { page: Some(page), body }) => {
                    if let Some(view) = self.pages.get(&page).and_then(Weak::upgrade) {
                        let _ = view.hear(body, &mut self.last_question, &self.link.proxy);
                    } else if matches!(body, Body::Closed) {
                        // Windows may have refused the first deletion while the scripts still had a mapping.
                        let _ = fs::remove_file(self.child.frames.join(page.to_string()));
                    }
                }
                Ok(Message { body: Body::Done { id, count }, .. }) => {
                    if let Some(then) = self.asked.remove(&id) {
                        then(count);
                    }
                }
                Ok(_) => continue,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => return self.lost("the connection to Gecko ended"),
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
    capture: Cell<Option<u64>>,
    last: Cell<u64>,
    elsewhere: Cell<bool>,
    /// The last of the agent's pointer events that the page has handled, and the last of its keys.
    handled: Cell<u64>,
    typed: Cell<u64>,
    questions: RefCell<HashMap<u64, u64>>,
}

impl View {
    fn say(&self, mut message: Value) {
        if let Some(link) = self.link.upgrade() {
            message["page"] = json!(self.id);
            if self.tell.agent_input() && self.tell.shared_web().is_some() {
                message["shared"] = json!(true);
            }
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
                if *id <= *last_question {
                    return Err(());
                }
                *last_question = *id;
                if self.questions.borrow().len() >= 64 {
                    self.say(json!({"type":"leave","id":id}));
                    return Ok(());
                }
            }
            _ => {}
        }
        match body {
            Body::Layout { .. } | Body::Ready { .. } | Body::Connected { .. } | Body::Done { .. } | Body::Closed => return Err(()),
            Body::Frame { number, capture, width, height, x, y, w, h } => {
                if width > MAX.0 || height > MAX.1 || number <= self.last.get() || self.pending.get().is_some() {
                    return Err(());
                }
                self.last.set(number);
                self.capture.set(capture);
                let size = self.size.get();
                if (self.visible.get() || capture.is_some()) && (width, height) == (size.width, size.height) {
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
            Body::Handled { number } => self.handled.set(self.handled.get().max(number)),
            Body::Typed { number } => self.typed.set(self.typed.get().max(number)),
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
            Body::Document { loaded, origin } => {
                tell.top(origin.and_then(|s| Url::parse(&s).ok()).as_ref());
                tell.document(loaded);
            }
            Body::Left => tell.top(None),
            Body::Origin { origin } => tell.top(origin.and_then(|s| Url::parse(&s).ok()).as_ref()),
            Body::Told { id, text, error } => tell.told(id, text.ok_or_else(|| error.unwrap_or_else(|| "Gecko did not answer".into()))),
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
    /// The number of the agent's last pointer event, and that of its last key.
    pressed: u64,
    typed: u64,
}

impl Drop for Tab {
    fn drop(&mut self) {
        self.view.say(json!({"type":"close"}));
    }
}

impl Page for Tab {
    fn sharing(&mut self, origin: Option<&str>) {
        self.view.say(json!({"type":"share","origin":origin,"web":self.view.tell.shared_web()}));
    }
    fn working(&mut self, on: bool, input: bool) {
        self.view.say(json!({"type":"working","on":on,"input":input}));
    }
    fn ask(&mut self, id: u64, script: coy_engine_host::Ask) {
        let message = json!({"type":"ask","id":id,"page":self.view.id,"text":script.text,"web":script.web});
        let result = self.view.link.upgrade().ok_or_else(|| failed("Gecko is gone")).and_then(|link| link.say(message));
        if let Err(error) = result {
            self.view.tell.told(id, Err(error.0));
        }
    }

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
        self.view.say(json!({"type":"visible","on":on,"alone":self.view.tell.alone()}));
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
    fn capture(&mut self, id: u64, writer: &mut FrameWriter) -> Result<Painted, EngineError> {
        if self.view.capture.get() == Some(id) && self.view.pending.get().is_some() {
            return self.paint(writer);
        }
        self.view.discard();
        self.view.say(json!({"type":"picture","capture":id}));
        Ok(Painted::Nothing)
    }
    fn paint(&mut self, writer: &mut FrameWriter) -> Result<Painted, EngineError> {
        let Some(damage) = self.view.pending.take() else {
            if self.view.tell.alone() {
                self.view.say(json!({"type":"picture"}));
            }
            return Ok(Painted::Nothing);
        };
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
        let mut message = match event {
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
            Resize { .. } | Ping { .. } | DialogEdit { .. } => return,
        };
        let agent = self.view.tell.agent_input();
        message["agent"] = json!(agent);
        // The pointer goes through the compositor, and a key straight to the page. So the one says nothing about the other.
        let last = match message["type"].as_str() {
            Some("pointer") if agent => Some(&mut self.pressed),
            Some("key") if agent => Some(&mut self.typed),
            _ => None,
        };
        if let Some(last) = last {
            *last += 1;
            message["number"] = json!(*last);
        }
        self.view.say(message);
    }
    fn settled(&self) -> bool {
        self.view.handled.get() >= self.pressed && self.view.typed.get() >= self.typed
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
            let frame = Picture::new(&folder, 1).unwrap();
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
        assert!(!folder.join("1").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_short_frame_is_an_error_where_the_fence_cannot_prevent_it() {
        let path = std::env::temp_dir().join(crate::link::random().unwrap());
        let file = fs::File::create_new(&path).unwrap();
        file.set_len(8).unwrap();
        let source = Source::File(file.try_clone().unwrap());
        source.read(&mut [0; 8]).unwrap();
        file.set_len(4).unwrap();
        assert_eq!(source.read(&mut [0; 8]).unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
        fs::remove_file(path).unwrap();
    }
}
