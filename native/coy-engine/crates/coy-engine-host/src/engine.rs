//! The seam an engine stands behind. All of it happens on the program's main thread, which Servo asks for.
use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::time::Duration;

use coy_frame_channel::{FrameWriter, InputEvent};
use coy_page_link::{Dialog, DialogKind, Facts, Place, ToDesktop, place};
use url::Url;

use crate::host::Wake;

/// Opens pages.
pub trait Engine {
    type Page: Page;

    /// Opens a page at an address of this computer. Its size comes with the first [`Page::resize`].
    fn open(&mut self, url: &Url, tell: Tell) -> Result<Self::Page, EngineError>;

    /// Works off what has come in. It is called after each wait of the main loop, whatever ended it.
    fn turn(&mut self);
}

/// One page. Dropping it closes it. What it has to say it says to the [`Tell`] it was opened with.
pub trait Page {
    /// Only for an address of this computer.
    fn navigate(&mut self, url: &Url);
    fn back(&mut self);
    fn forward(&mut self);
    fn reload(&mut self);
    fn stop(&mut self);
    fn resize(&mut self, size: Size);
    /// Pointer, keys and the input method. Neither `Resize` nor `Ping` comes this way, and keys have the names of [`crate::keys`].
    fn input(&mut self, event: InputEvent);
    /// A page starts out hidden.
    fn visible(&mut self, on: bool);
    fn focus(&mut self, on: bool);
    /// Puts the text in where the caret is, as a person's paste.
    fn paste(&mut self, text: String);
    /// To [`Tell::dialog`], once.
    fn answer(&mut self, id: u64, accept: bool, text: Option<String>);
    /// Paints into the frame channel if there is something new. Only a page that is visible is asked.
    fn paint(&mut self, frames: &mut FrameWriter) -> Result<Painted, EngineError>;
    /// How long after a turn of its engine the page wants the next, although nothing wakes the program: while it moves. None lets the program
    /// sleep.
    fn pace(&self) -> Option<Duration>;
}

/// A page's size in device pixels, and how many of them make a logical one.
#[derive(Clone, Copy, Debug, PartialEq)]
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
/// How many windows and addresses of the web a page may ask for in one turn. A person wants one.
const LONGEST_ROW: usize = 8;

/// What a page says to whoever shows it. The host passes it on after the call it was said in.
#[derive(Clone, Default)]
pub struct Tell(Rc<Told>);

#[derive(Default)]
struct Told {
    facts: RefCell<Facts>,
    changed: Cell<bool>,
    said: RefCell<Vec<ToDesktop>>,
    dialogs: Cell<u64>,
}

impl Tell {
    /// Changes what is known of the page: its address once it is there, title, icon, history and whether it loads.
    pub fn facts(&self, change: impl FnOnce(&mut Facts)) {
        let mut facts = self.0.facts.borrow_mut();
        let before = facts.clone();
        change(&mut facts);
        shorten(&mut facts.title, LONGEST_TITLE);
        shorten_address(&mut facts.url);
        self.0.changed.set(self.0.changed.get() || *facts != before);
    }

    /// Whether the page itself, not a frame in it, may go to an address: a link, a redirect, a script or a form. If not, the engine does not
    /// load it, and the person's browser gets what belongs to the web.
    pub fn may_load(&self, url: &Url) -> bool {
        match place(url) {
            Place::Here => return true,
            Place::Elsewhere => self.say(ToDesktop::Elsewhere { url: url.to_string() }),
            Place::Nowhere => {}
        }
        false
    }

    /// The page wants a new window for an address.
    pub fn open(&self, url: &Url) {
        if self.may_load(url) {
            self.say(ToDesktop::Open { url: url.to_string() });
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

    pub fn copied(&self, text: String) {
        self.say(ToDesktop::Copied { text });
    }

    /// A script waits for a person. The answer comes with the number this returns.
    pub fn dialog(&self, kind: DialogKind, mut message: String, mut value: Option<String>) -> u64 {
        let id = self.0.dialogs.get() + 1;
        self.0.dialogs.set(id);
        shorten(&mut message, LONGEST_MESSAGE);
        if let Some(value) = &mut value {
            shorten(value, LONGEST_MESSAGE);
        }
        self.say(ToDesktop::Dialog(Dialog { id, kind, message, value }));
        id
    }

    /// The script waits no more, although nobody answered.
    pub fn dialog_gone(&self, id: u64) {
        self.say(ToDesktop::DialogGone { id });
    }

    /// The page has died.
    pub fn failed(&self, why: &str) {
        let url = self.0.facts.borrow().url.clone();
        self.say(ToDesktop::Failed { url, why: why.into() });
    }

    /// A script that does nothing else can say things faster than they are passed on, so what waits must not grow with that. Of what is
    /// replaced by the next of its kind only the last is kept.
    fn say(&self, message: ToDesktop) {
        use ToDesktop::{Caret, CaretGone, Copied, Cursor, Elsewhere, Open};
        let mut said = self.0.said.borrow_mut();
        match &message {
            Cursor { .. } => said.retain(|other| !matches!(other, Cursor { .. })),
            Caret { .. } | CaretGone => said.retain(|other| !matches!(other, Caret { .. } | CaretGone)),
            Copied { .. } => said.retain(|other| !matches!(other, Copied { .. })),
            Open { .. } | Elsewhere { .. } if said.iter().filter(|other| matches!(other, Open { .. } | Elsewhere { .. })).count() >= LONGEST_ROW => return,
            _ => {}
        }
        said.push(message);
    }

    /// Whether there is something to take.
    pub(crate) fn waits(&self) -> bool {
        self.0.changed.get() || !self.0.said.borrow().is_empty()
    }

    /// The facts if they have changed, and everything else since the last time.
    pub(crate) fn take(&self) -> (Option<Facts>, Vec<ToDesktop>) {
        let facts = self.0.changed.replace(false).then(|| self.0.facts.borrow().clone());
        (facts, self.0.said.take())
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
            ToDesktop::Elsewhere { url: "https://example.com/c".into() },
        ];
        assert_eq!(tell.take(), (None, expected.to_vec()));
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
    fn a_page_that_says_things_without_end_makes_no_row_without_end() {
        let tell = Tell::default();
        for count in 0..1000 {
            tell.copied(format!("{count}"));
            tell.cursor(if count % 2 == 0 { "text" } else { "pointer" });
            tell.caret((count % 2 == 0).then_some([0.; 4]));
            tell.open(&Url::parse(&format!("http://localhost/{count}")).unwrap());
        }
        let said = tell.take().1;
        assert_eq!(said.len(), LONGEST_ROW + 3);
        assert_eq!(said.first(), Some(&ToDesktop::Open { url: "http://localhost/0".into() }), "the first is the one that was pressed");
        for last in [ToDesktop::Copied { text: "999".into() }, ToDesktop::Cursor { kind: "pointer".into() }, ToDesktop::CaretGone] {
            assert!(said.contains(&last), "{last:?}");
        }
    }
}
