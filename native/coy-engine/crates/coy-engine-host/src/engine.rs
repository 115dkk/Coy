//! The seam an engine stands behind. All of it happens on the program's main thread, which Servo asks for.
use std::cell::{Cell, RefCell};
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::time::Duration;

use coy_frame_channel::{FrameWriter, InputEvent};
use coy_page_link::{Choice, Dialog, DialogKind, Edit, Extent, Facts, Files, Menu, Place, Shows, Side, ToDesktop, side};
use url::Url;

use crate::host::Wake;
use crate::sign_ins::{Cookie, NOT_HERE, Then};

/// Opens pages.
pub trait Engine {
    type Page: Page;

    /// Opens a page at an address that this engine shows. Its size comes with the first [`Page::resize`].
    fn open(&mut self, url: &Url, tell: Tell) -> Result<Self::Page, EngineError>;

    /// Opens a connection as the load of a page does, or as a page's web socket (`ws`) does, and closes it again. The engine of the web is asked for
    /// this computer's own addresses before it claims, and has to refuse them ([`crate::prove`]).
    fn connects(&mut self, url: &Url) -> Result<(), EngineError>;

    /// A child engine must also distinguish a refusal from the loss of its connection to the child.
    fn prove(&mut self) -> Result<(), String> {
        crate::prove(|url| self.connects(url))
    }

    /// Takes these into what all its pages know, whether or not one is open. `then` hears how many it has, only once they are on the disk.
    fn put(&mut self, _cookies: Vec<Cookie>, then: Then<usize>) {
        then(Err(EngineError(NOT_HERE.into())));
    }

    /// Cookies and storage of this site, and of all below it, go for good. `then` hears of success only once the change is on the disk.
    fn forget(&mut self, _site: &str, then: Then<()>) {
        then(Err(EngineError(NOT_HERE.into())));
    }

    /// Whether the self test may kill this program as soon as `put` or `forget` has answered, to see that it is on the disk. Not one that has
    /// Gecko beside it: Gecko would live on for a moment, and hold the profile that the next one needs.
    fn keeps_at_once(&self) -> bool {
        false
    }

    /// Works off what has come in. It is called after each wait of the main loop, whatever ended it.
    fn turn(&mut self);

    /// A permanent loss, after telling each page. Only the core may start the program again.
    fn ended(&self) -> Option<&str> {
        None
    }
}

/// One page. Dropping it closes it. What it has to say it says to the [`Tell`] it was opened with.
pub trait Page {
    /// The document is already open when sharing starts. On None, discard all state of this share.
    fn sharing(&mut self, _origin: Option<&str>) {}
    /// Temporarily prepare a hidden tab for painting or trusted input. Restore it when the work ends.
    fn working(&mut self, _on: bool, _input: bool) {}
    /// The answer comes by Tell::told, even if the document has gone away.
    fn ask(&mut self, id: u64, script: crate::Ask);
    /// Only for an address that this engine shows.
    fn navigate(&mut self, url: &Url);
    fn back(&mut self);
    fn forward(&mut self);
    fn reload(&mut self);
    fn stop(&mut self);
    fn resize(&mut self, size: Size);
    /// Lays the page out at this size, in percent. The size stays wherever the page goes.
    fn zoom(&mut self, percent: u16);
    /// Shows this place in the left upper corner, or the nearest that there is. The places are those of [`Extent`], and one is told afterwards in any
    /// case ([`Tell::extent`]).
    fn scroll_to(&mut self, x: f32, y: f32);
    /// Pointer, keys and the input method. Neither `Resize` nor `Ping` comes this way, and keys have the names of [`crate::keys`].
    fn input(&mut self, event: InputEvent);
    /// Whether the page has handled what came by [`Page::input`]. What an agent asks before that is answered from the page as it was. An engine
    /// that is not told says yes.
    fn settled(&self) -> bool {
        true
    }
    /// A page starts out hidden.
    fn visible(&mut self, on: bool);
    fn focus(&mut self, on: bool);
    /// Puts the text in where the caret is, as a person's paste.
    fn paste(&mut self, text: String);
    /// To [`Tell::dialog`], once.
    fn answer(&mut self, id: u64, accept: bool, text: Option<String>);
    /// To [`Tell::choice`]: of the options that were shown these are chosen from now on, by their numbers. The others are not, and one that was
    /// not shown stays as it is.
    fn choose(&mut self, id: u64, options: Vec<usize>);
    /// To [`Tell::files`]: the person has picked these.
    fn pick(&mut self, id: u64, paths: Vec<PathBuf>);
    /// To [`Tell::menu`]: do this with the text where the person has pressed.
    fn edit(&mut self, id: u64, edit: Edit);
    /// To each of the three, in place of its answer: the person has left it, and nothing changes.
    fn leave(&mut self, id: u64);
    /// Paints into the frame channel if there is something new. Only a page that is visible is asked.
    fn paint(&mut self, frames: &mut FrameWriter) -> Result<Painted, EngineError>;
    /// Publish a new frame for this request, even on a still page. Never reuse a previous publication.
    fn capture(&mut self, _id: u64, frames: &mut FrameWriter) -> Result<Painted, EngineError> {
        self.paint(frames)
    }
    /// How long after a turn of its engine the page wants the next, although nothing wakes the program: while it moves. None lets the program
    /// sleep.
    fn pace(&self) -> Option<Duration>;
}

/// A page's size in device pixels, and how many of them make a logical one.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Size {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Painted {
    Frame,
    Nothing,
}

/// What an engine could not do, in words for a log and for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineError(pub String);

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EngineError {}

/// Gives the engine a turn soon, from any thread. It never waits, and many calls before that turn are one.
#[derive(Clone)]
pub struct Waker {
    post: SyncSender<Wake>,
    woken: Arc<AtomicBool>,
}

impl Waker {
    pub(crate) fn new(post: SyncSender<Wake>) -> Self {
        Self { post, woken: Arc::default() }
    }

    pub fn wake(&self) {
        if !self.woken.swap(true, Ordering::AcqRel) {
            // A full queue is as good: the loop gives the engine its turn after emptying it.
            let _ = self.post.try_send(Wake::Engine);
        }
    }

    /// The turn begins: whoever wakes from now on asks for another.
    pub(crate) fn heard(&self) {
        self.woken.store(false, Ordering::Release);
    }
}

/// A page's title and a dialog's words are the page's own, and may be of any length.
const LONGEST_TITLE: usize = 1024;
const LONGEST_MESSAGE: usize = 16 * 1024;
/// So may its address be, of which a script may make a store for all that the page holds. No other program is started with a longer one, and
/// what is told of the page has to fit into a message of the link.
const LONGEST_ADDRESS: usize = 64 * 1024;
/// How many lines a list to choose from may have, how long each may be, and how many bytes all of them may take on the link, which passes on
/// no message of over a megabyte.
const MOST_ROWS: usize = 10_000;
const LONGEST_LABEL: usize = 300;
const LONGEST_LIST: usize = 900 * 1024;
/// How many endings of file names a page may name, and how long one may be. For every kind of picture there are some sixty.
const MOST_KINDS: usize = 1000;
const LONGEST_KIND: usize = 32;
/// How many windows and addresses elsewhere a page may ask for in one turn. A person wants one.
const LONGEST_ROW: usize = 8;

/// What a page says to whoever shows it. The host passes it on after the call it was said in.
#[derive(Clone, Default)]
pub struct Tell(Rc<Told>);

#[derive(Default)]
struct Told {
    /// By this every address is judged.
    shows: Shows,
    script: Option<crate::agent::script::Script>,
    shared: RefCell<Option<crate::agent::script::Script>>,
    top: RefCell<Option<String>>,
    left: Cell<bool>,
    serial: Cell<u64>,
    answers: RefCell<Vec<(u64, Result<String, String>)>>,
    document: Cell<u64>,
    edited: Cell<bool>,
    load: Cell<u64>,
    desktop: Cell<bool>,
    agent_input: Cell<bool>,
    facts: RefCell<Facts>,
    changed: Cell<bool>,
    said: RefCell<Vec<ToDesktop>>,
    /// The number of the last question.
    asked: Cell<u64>,
}

impl Tell {
    /// For a page of the engine that shows this.
    pub fn of(shows: Shows) -> Self {
        Self(Rc::new(Told { shows, ..Told::default() }))
    }

    pub(crate) fn agent(shows: Shows) -> Result<Self, EngineError> {
        Ok(Self(Rc::new(Told { shows, script: Some(crate::agent::script::Script::new(shows == Shows::Web)?), ..Told::default() })))
    }

    /// The engine reports each top document separately. Facts can be coalesced, but leaving and coming back cannot.
    pub fn top(&self, url: Option<&Url>) {
        let origin = url.filter(|url| matches!(url.scheme(), "http" | "https")).map(|url| url.origin().ascii_serialization());
        if self.0.shared.borrow().as_ref().is_some_and(|s| s.origin != origin) {
            self.0.left.set(true);
        }
        self.0.top.replace(origin);
    }
    pub(crate) fn left(&self) -> bool {
        self.0.left.get()
    }
    pub(crate) fn share(&self, origin: &str) -> bool {
        if self.0.script.is_some() || self.0.top.borrow().as_deref() != Some(origin) {
            return false;
        }
        let Ok(mut script) = crate::agent::script::Script::new(self.0.shows == Shows::Web) else { return false };
        script.origin = Some(origin.into());
        self.0.shared.replace(Some(script));
        true
    }
    pub(crate) fn unshare(&self) {
        self.0.shared.take();
        self.0.left.set(false);
        self.0.answers.take();
    }
    pub(crate) fn serial(&self) -> u64 {
        let id = self.0.serial.get() + 1;
        self.0.serial.set(id);
        id
    }
    pub fn shared_script(&self, start: bool) -> Option<String> {
        self.0.shared.borrow().as_ref().map(|s| if start { s.start() } else { s.end() })
    }
    pub fn shared_web(&self) -> Option<bool> {
        self.0.shared.borrow().as_ref().map(|_| self.0.shows == Shows::Web)
    }
    pub fn installation(&self) -> Option<String> {
        self.0.script.as_ref().map(|s| s.install())
    }
    pub fn alone(&self) -> bool {
        self.0.script.is_some() && !self.0.desktop.get()
    }
    pub fn agent_input(&self) -> bool {
        self.0.agent_input.get()
    }
    pub(crate) fn sending(&self, on: bool) {
        self.0.agent_input.set(on);
    }
    pub(crate) fn desktop(&self, on: bool) {
        self.0.desktop.set(on);
    }
    pub(crate) fn script(&self, request: &serde_json::Value) -> crate::Ask {
        self.0.script.as_ref().or(self.0.shared.borrow().as_ref()).expect("only agents ask").ask(request)
    }
    pub fn told(&self, id: u64, answer: Result<String, String>) {
        if self.0.script.is_none() && self.0.shared.borrow().is_none() {
            return;
        }
        let mut answers = self.0.answers.borrow_mut();
        if answers.len() < 16 {
            answers.push((id, answer));
        }
    }
    pub(crate) fn answers(&self) -> Vec<(u64, Result<String, String>)> {
        self.0.answers.take()
    }

    pub(crate) fn edited(&self) -> bool {
        self.0.edited.get()
    }
    pub(crate) fn mark_edit(&self) {
        self.0.edited.set(true);
    }

    /// A history push can leave even the address unchanged.
    pub fn document(&self, loaded: bool) {
        // The person may start sharing after they have already filled in the form.
        if loaded {
            self.0.edited.set(false);
        }
        if self.0.script.is_none() && self.0.shared.borrow().is_none() {
            return;
        }
        self.0.document.set(self.0.document.get() + 1);
        if loaded {
            self.0.load.set(self.0.load.get() + 1);
        }
        self.0.changed.set(true);
    }
    pub(crate) fn generation(&self) -> (u64, u64) {
        (self.0.document.get(), self.0.load.get())
    }

    /// Changes what is known of the page: its address once it is there, title, icon, history and whether it loads.
    pub fn facts(&self, change: impl FnOnce(&mut Facts)) {
        let mut facts = self.0.facts.borrow_mut();
        let before = facts.clone();
        change(&mut facts);
        if facts.missing.is_some() {
            self.top(None);
        } else if facts.url != before.url
            && self
                .0
                .shared
                .borrow()
                .as_ref()
                .and_then(|s| s.origin.as_deref())
                .is_some_and(|origin| !crate::agent::same_origin(&serde_json::json!(facts.url), origin))
        {
            self.0.left.set(true);
        }
        shorten(&mut facts.title, LONGEST_TITLE);
        shorten_address(&mut facts.url);
        self.0.changed.set(self.0.changed.get() || *facts != before);
    }

    /// Whether the page itself, not a frame in it, may go to an address: a link, a redirect, a script or a form. If not, the engine does not
    /// load it, and the desktop hears of what another engine or the person's browser shows.
    pub fn may_load(&self, url: &Url) -> bool {
        match self.0.shows.place(url) {
            Place::Here => return true,
            Place::Elsewhere => self.say(ToDesktop::Elsewhere { url: url.to_string() }),
            Place::Nowhere => {}
        }
        false
    }

    /// The page wants a new window for an address. The desktop makes a tab, and has the engine show it that the address belongs to.
    pub fn open(&self, url: &Url) {
        match side(url) {
            Side::Here | Side::Web => self.say(ToDesktop::Open { url: url.to_string() }),
            Side::Browser => self.say(ToDesktop::Elsewhere { url: url.to_string() }),
            Side::Nowhere => {}
        }
    }

    /// The pointer's shape by its CSS name.
    pub fn cursor(&self, kind: &str) {
        self.say(ToDesktop::Cursor { kind: kind.into() });
    }

    /// Where the page takes text, in logical pixels: left, top, width and height. None when it takes none.
    pub fn caret(&self, place: Option<[f32; 4]>) {
        self.say(place.map_or(ToDesktop::CaretGone, |[x, y, width, height]| ToDesktop::Caret { x, y, width, height }));
    }

    /// How large the page is and what of it is seen. An engine tells it when it has changed, and after [`Page::scroll_to`].
    pub fn extent(&self, extent: Extent) {
        self.say(ToDesktop::Extent(extent));
    }

    pub fn copied(&self, text: String) {
        self.say(ToDesktop::Copied { text });
    }

    /// A script waits for a person. The answer comes with the number this returns.
    pub fn dialog(&self, kind: DialogKind, mut message: String, mut value: Option<String>) -> u64 {
        shorten(&mut message, LONGEST_MESSAGE);
        if let Some(value) = &mut value {
            shorten(value, LONGEST_MESSAGE);
        }
        self.ask(|id| ToDesktop::Dialog(Dialog { id, kind, message, value }))
    }

    /// The person has pressed a list to choose from. The answer comes with the number this returns; its own `id` counts for nothing, nor does
    /// that of [`Tell::files`] and [`Tell::menu`]. The second number says how many options are shown: a page that has more than a person would
    /// ever read keeps the rest to itself.
    pub fn choice(&self, mut choice: Choice) -> (u64, usize) {
        choice.rows.truncate(MOST_ROWS);
        let mut bytes = 0;
        choice.rows.retain_mut(|row| {
            shorten(&mut row.label, LONGEST_LABEL);
            // Once one does not fit, none after it does, or the numbers would be those of others.
            bytes += serde_json::to_vec(row).map_or(LONGEST_LIST, |row| row.len() + 1);
            bytes <= LONGEST_LIST
        });
        let options = choice.rows.iter().filter(|row| !row.heading).count();
        (self.ask(|id| ToDesktop::Choice(Choice { id, ..choice })), options)
    }

    /// The page wants files.
    pub fn files(&self, mut files: Files) -> u64 {
        files.kinds.retain(|kind| kind.len() <= LONGEST_KIND);
        files.kinds.truncate(MOST_KINDS);
        self.ask(|id| ToDesktop::Files(Files { id, ..files }))
    }

    /// The person has pressed the right button, and the page leaves it to the desktop to show a menu.
    pub fn menu(&self, menu: Menu) -> u64 {
        let short = |address: Option<String>| address.filter(|address| address.len() <= LONGEST_ADDRESS);
        let (link, picture) = (short(menu.link), short(menu.picture));
        self.ask(|id| ToDesktop::Menu(Menu { id, link, picture, ..menu }))
    }

    fn ask(&self, question: impl FnOnce(u64) -> ToDesktop) -> u64 {
        let id = self.0.asked.get() + 1;
        self.0.asked.set(id);
        self.say(question(id));
        id
    }

    /// Nobody waits for the answer to this question any more. If the desktop has not heard of it yet, it never does.
    pub fn gone(&self, id: u64) {
        let mut said = self.0.said.borrow_mut();
        let before = said.len();
        said.retain(|message| question(message) != Some(id));
        if said.len() == before {
            said.push(ToDesktop::DialogGone { id });
        }
    }

    /// The page has died.
    pub fn failed(&self, why: &str) {
        self.top(None);
        let url = self.0.facts.borrow().url.clone();
        self.say(ToDesktop::Failed { url, why: why.into() });
    }

    /// A script that does nothing else can say things faster than they are passed on, so what waits must not grow with that. Of what is
    /// replaced by the next of its kind only the last is kept.
    fn say(&self, message: ToDesktop) {
        use ToDesktop::{Caret, CaretGone, Copied, Cursor, Elsewhere, Extent, Open};
        let mut said = self.0.said.borrow_mut();
        match &message {
            Cursor { .. } => said.retain(|other| !matches!(other, Cursor { .. })),
            Caret { .. } | CaretGone => said.retain(|other| !matches!(other, Caret { .. } | CaretGone)),
            Copied { .. } => said.retain(|other| !matches!(other, Copied { .. })),
            Extent(_) => said.retain(|other| !matches!(other, Extent(_))),
            Open { .. } | Elsewhere { .. } if said.iter().filter(|other| matches!(other, Open { .. } | Elsewhere { .. })).count() >= LONGEST_ROW => return,
            _ => {}
        }
        said.push(message);
    }

    /// Whether there is something to take.
    pub(crate) fn waits(&self) -> bool {
        self.0.changed.get() || !self.0.said.borrow().is_empty() || !self.0.answers.borrow().is_empty()
    }

    /// The facts if they have changed, and everything else since the last time. The host takes it, and whoever drives a page without one.
    pub fn take(&self) -> (Option<Facts>, Vec<ToDesktop>) {
        let facts = self.0.changed.replace(false).then(|| self.0.facts.borrow().clone());
        (facts, self.0.said.take())
    }
}

/// The number of the question that a message asks.
pub(crate) fn question(message: &ToDesktop) -> Option<u64> {
    match message {
        ToDesktop::Dialog(Dialog { id, .. }) | ToDesktop::Choice(Choice { id, .. }) | ToDesktop::Files(Files { id, .. }) | ToDesktop::Menu(Menu { id, .. }) => {
            Some(*id)
        }
        _ => None,
    }
}

fn shorten(text: &mut String, longest: usize) {
    text.truncate(text.floor_char_boundary(longest));
}

/// What is left of a long address is one that leads to the same server, if not to the same page.
fn shorten_address(text: &mut String) {
    if text.len() <= LONGEST_ADDRESS {
        return;
    }
    if let Ok(mut url) = Url::parse(text) {
        url.set_query(None);
        url.set_fragment(None);
        if url.as_str().len() > LONGEST_ADDRESS {
            url.set_path("");
        }
        *text = url.into();
    }
}

#[cfg(test)]
mod tests {
    use coy_page_link::Row;

    use super::*;

    #[test]
    fn a_page_goes_only_where_this_computer_serves_and_only_the_web_goes_to_the_browser() {
        let tell = Tell::default();
        let url = |text: &str| Url::parse(text).unwrap();
        assert!(tell.may_load(&url("http://localhost:3000/a")));
        assert!(!tell.may_load(&url("https://example.com/")));
        assert!(!tell.may_load(&url("file:///etc/passwd")));
        tell.open(&url("http://127.0.0.1/b"));
        tell.open(&url("https://example.com/c"));
        tell.open(&url("vscode://file/x"));
        let expected = [
            ToDesktop::Elsewhere { url: "https://example.com/".into() },
            ToDesktop::Open { url: "http://127.0.0.1/b".into() },
            ToDesktop::Open { url: "https://example.com/c".into() },
        ];
        assert_eq!(tell.take(), (None, expected.to_vec()));
    }

    #[test]
    fn a_page_of_the_web_does_not_go_to_this_computer_and_says_that_it_wanted_to() {
        let tell = Tell::of(Shows::Web);
        let url = |text: &str| Url::parse(text).unwrap();
        assert!(tell.may_load(&url("https://example.com/")) && tell.may_load(&url("about:blank")));
        for elsewhere in ["http://localhost:3000/a", "http://192.168.0.1/", "http://user@example.com/"] {
            assert!(!tell.may_load(&url(elsewhere)));
            assert_eq!(tell.take(), (None, vec![ToDesktop::Elsewhere { url: elsewhere.into() }]));
        }
        assert!(!tell.may_load(&url("file:///etc/passwd")));
        assert_eq!(tell.take(), (None, vec![]));
        for tab in ["https://example.com/tab", "http://localhost:3000/tab"] {
            tell.open(&url(tab));
            assert_eq!(tell.take().1, [ToDesktop::Open { url: tab.into() }], "and the page stays where it is");
        }
        tell.open(&url("http://192.168.0.1/"));
        assert_eq!(tell.take().1, [ToDesktop::Elsewhere { url: "http://192.168.0.1/".into() }]);
    }

    #[test]
    fn facts_are_told_when_they_change_and_a_page_cannot_make_them_long() {
        let tell = Tell::default();
        tell.facts(|facts| facts.title = "한".repeat(1000));
        tell.facts(|facts| facts.loading = true);
        let facts = tell.take().0.unwrap();
        assert_eq!((facts.title.len(), facts.loading), (1023, true));
        tell.facts(|facts| facts.loading = true);
        assert_eq!(tell.take(), (None, vec![]));
        let id = tell.dialog(DialogKind::Prompt, "x".repeat(20_000), Some("y".repeat(20_000)));
        let Some(ToDesktop::Dialog(dialog)) = tell.take().1.pop() else { panic!("no dialog") };
        assert_eq!((dialog.id, dialog.message.len(), dialog.value.unwrap().len()), (id, LONGEST_MESSAGE, LONGEST_MESSAGE));
        assert_ne!(tell.dialog(DialogKind::Alert, String::new(), None), id);
        let long = "x".repeat(2_000_000);
        for (url, expected) in [
            (format!("http://localhost:3000/a#{long}"), "http://localhost:3000/a"),
            (format!("http://localhost:3000/b?{long}"), "http://localhost:3000/b"),
            (format!("http://localhost:3000/{long}"), "http://localhost:3000/"),
        ] {
            tell.facts(|facts| facts.url = url);
            assert_eq!(tell.take().0.unwrap().url, expected);
        }
    }

    #[test]
    fn a_list_to_choose_from_always_fits_into_a_message_and_keeps_its_numbers() {
        let tell = Tell::default();
        let told = |rows: Vec<Row>| {
            let (id, options) = tell.choice(Choice { id: 77, multiple: true, rows, ..Choice::default() });
            let Some(message @ ToDesktop::Choice(_)) = tell.take().1.pop() else { panic!("no choice") };
            assert!(serde_json::to_vec(&message).unwrap().len() < coy_page_link::LONGEST_LINE);
            let ToDesktop::Choice(choice) = message else { unreachable!() };
            assert_eq!(choice.id, id);
            assert!(choice.multiple);
            (choice.rows, options)
        };
        let row = |label: &str| Row { label: label.into(), ..Row::default() };
        let (rows, options) = told(vec![Row { heading: true, ..row("g") }, Row { within: true, ..row("a") }, row(&"한".repeat(200))]);
        assert_eq!((rows.len(), options, rows[2].label.len()), (3, 2, LONGEST_LABEL));
        // Steam's years, and more than anybody reads.
        assert_eq!(told(vec![row("1990"); 120]).1, 120);
        assert_eq!(told(vec![row("1990"); 20_000]).1, MOST_ROWS);
        // Each of these takes six bytes for one on the link.
        let (rows, options) = told(vec![row(&"\u{1}".repeat(300)); 20_000]);
        assert!((400..MOST_ROWS).contains(&options) && rows.len() == options, "{options}");
    }

    #[test]
    fn what_a_page_wants_of_files_and_says_of_a_place_is_bounded() {
        let tell = Tell::default();
        let id = tell.files(Files { kinds: [vec!["x".repeat(33)], vec!["png".into(); 3000]].concat(), ..Files::default() });
        let Some(ToDesktop::Files(files)) = tell.take().1.pop() else { panic!("no files") };
        assert_eq!((files.id, files.kinds.len(), files.kinds[0].as_str()), (id, MOST_KINDS, "png"));
        let long = Some(format!("data:image/png;base64,{}", "A".repeat(LONGEST_ADDRESS)));
        let id = tell.menu(Menu { link: Some("http://localhost/".into()), picture: long, writes: true, ..Menu::default() });
        let menu = Menu { id, link: Some("http://localhost/".into()), writes: true, ..Menu::default() };
        assert_eq!(tell.take().1, [ToDesktop::Menu(menu)]);
    }

    #[test]
    fn a_question_that_is_taken_back_at_once_is_not_heard_of() {
        let tell = Tell::default();
        let first = tell.choice(Choice::default()).0;
        tell.gone(first);
        assert_eq!(tell.take(), (None, vec![]));
        let second = tell.menu(Menu::default());
        assert_ne!(first, second);
        tell.take();
        tell.gone(second);
        assert_eq!(tell.take().1, [ToDesktop::DialogGone { id: second }]);
    }

    #[test]
    fn a_page_that_says_things_without_end_makes_no_row_without_end() {
        let tell = Tell::default();
        for count in 0..1000 {
            tell.copied(format!("{count}"));
            tell.cursor(if count % 2 == 0 { "text" } else { "pointer" });
            tell.caret((count % 2 == 0).then_some([0.; 4]));
            tell.extent(Extent { y: count as f32, ..Extent::default() });
            tell.open(&Url::parse(&format!("http://localhost/{count}")).unwrap());
        }
        let said = tell.take().1;
        assert_eq!(said.len(), LONGEST_ROW + 4);
        assert_eq!(said.first(), Some(&ToDesktop::Open { url: "http://localhost/0".into() }), "the first is the one that was pressed");
        let extent = ToDesktop::Extent(Extent { y: 999., ..Extent::default() });
        for last in [ToDesktop::Copied { text: "999".into() }, ToDesktop::Cursor { kind: "pointer".into() }, ToDesktop::CaretGone, extent] {
            assert!(said.contains(&last), "{last:?}");
        }
    }
}
