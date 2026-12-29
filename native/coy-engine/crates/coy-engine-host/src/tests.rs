//! The host with the stand-in for an engine, a small core on the other side of a real connection, and desktops at the links.
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use coy_frame_channel::{FrameReader, InputEvent};
use coy_page_link::{Choice, DialogKind, Edit, Extent, Facts, Files, Menu, PageClient, Shows, ToDesktop, ToEngine};
use serde_json::{Value, json};

use crate::core::{Core, End};
use crate::host::{Host, LIMITS, Limits, queue};
use crate::start::Kind;
use crate::{Engine, EngineError, Start, Tell, Waker};

#[path = "../examples/stand-in/draw.rs"]
#[allow(dead_code, reason = "the example uses the rest")]
mod draw;
#[path = "../examples/stand-in/engine.rs"]
mod stand_in;
#[path = "../tests/support/mod.rs"]
mod support;

pub(crate) use stand_in::StandIn;
use stand_in::{BUTTONS, Button, FIELD, REDIRECT, THINGS, Thing, button, thing};
use support::{ATTACH, FakeCore, accept, follow, listen, listen_for};

const SOON: Duration = Duration::from_secs(30);
const HERE: &str = "http://localhost:3000/a";

/// A host on a thread. It is declared before its core, so that the core is dropped first and the host ends and takes its files along.
struct Running(Option<JoinHandle<End>>);

impl Running {
    fn end(mut self) -> End {
        self.0.take().unwrap().join().unwrap()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(host) = self.0.take() {
            let _ = host.join();
        }
    }
}

fn host<E: Engine>(limits: Limits, engine: impl FnOnce(Waker) -> E + Send + 'static) -> (Running, FakeCore) {
    host_that(Shows::Here, limits, engine)
}

fn host_that<E: Engine>(shows: Shows, limits: Limits, engine: impl FnOnce(Waker) -> E + Send + 'static) -> (Running, FakeCore) {
    host_kind(shows, None, limits, engine)
}

fn host_kind<E: Engine>(shows: Shows, kind: Option<&str>, limits: Limits, engine: impl FnOnce(Waker) -> E + Send + 'static) -> (Running, FakeCore) {
    let (listener, start) = listen_for(&support::data("none"), shows);
    let mut line: Value = serde_json::from_str(&start).unwrap();
    if let Some(kind) = kind {
        line["shows"] = json!(kind);
    }
    let start = Start::read(line.to_string().as_bytes()).unwrap();
    let host = thread::spawn(move || {
        let queue = queue();
        let waker = Waker::new(queue.0.clone());
        let engine = engine(waker.clone());
        let core = Core::connect(&start, queue.0.clone(), SOON, || {}).unwrap();
        Host::new(start.kind, engine, core, waker, queue, std::env::temp_dir(), limits).run()
    });
    let mut core = accept(&listener);
    if matches!(kind, Some("agent" | "agentGecko")) {
        core.claim(false, shows);
    } else {
        core.take_on(shows);
    }
    (Running(Some(host)), core)
}

fn stand_in(limits: Limits) -> (Running, FakeCore) {
    host(limits, |_| StandIn::default())
}

/// A window's side of one page.
struct Desktop {
    client: PageClient,
    said: Receiver<ToDesktop>,
    page: String,
    frames: FrameReader,
}

impl Desktop {
    fn at(answer: &Value) -> Self {
        let (client, incoming) = PageClient::connect(answer["address"].as_str().unwrap(), answer["token"].as_str().unwrap());
        let said = follow(incoming);
        let Ok(ToDesktop::Ready { page_id, frames, max_width, max_height }) = said.recv_timeout(SOON) else { panic!("not ready") };
        assert_eq!((page_id.as_str(), max_width, max_height), (answer["pageId"].as_str().unwrap(), LIMITS.frame.0, LIMITS.frame.1));
        assert_ne!(page_id, frames);
        let mut desktop = Self { client, said, page: page_id, frames: FrameReader::open(&std::env::temp_dir(), &frames).unwrap() };
        desktop.input(InputEvent::Resize { width: 640, height: 400, scale_milli: 1000 });
        desktop
    }

    fn say(&self, message: ToEngine) {
        self.client.send(&message).unwrap();
    }

    fn input(&mut self, event: InputEvent) {
        self.frames.send_input(&event).unwrap();
        self.client.input_waits(1).unwrap();
    }

    fn click(&mut self, [x, y, ..]: [f32; 4]) {
        self.input(InputEvent::PointerDown { x: x + 3., y: y + 3., button: 0, clicks: 1 });
        self.input(InputEvent::PointerUp { x: x + 3., y: y + 3., button: 0 });
    }

    fn press(&mut self, wanted: Button) {
        self.click(button(BUTTONS.iter().position(|(button, _)| *button == wanted).unwrap()));
    }

    fn press_thing(&mut self, wanted: Thing) {
        self.click(place(wanted));
    }

    fn right_click(&mut self, [x, y, ..]: [f32; 4]) {
        self.input(InputEvent::PointerDown { x: x + 3., y: y + 3., button: 2, clicks: 1 });
        self.input(InputEvent::PointerUp { x: x + 3., y: y + 3., button: 2 });
    }

    fn choice(&self) -> Choice {
        self.hears(|message| if let ToDesktop::Choice(choice) = message { Some(choice.clone()) } else { None })
    }

    fn files(&self) -> Files {
        self.hears(|message| if let ToDesktop::Files(files) = message { Some(files.clone()) } else { None })
    }

    fn menu(&self) -> Menu {
        self.hears(|message| if let ToDesktop::Menu(menu) = message { Some(menu.clone()) } else { None })
    }

    /// The next message that is wanted. Others are passed over.
    fn hears<T>(&self, wanted: impl Fn(&ToDesktop) -> Option<T>) -> T {
        let deadline = Instant::now() + SOON;
        loop {
            let message = self.said.recv_timeout(deadline.saturating_duration_since(Instant::now())).expect("what is wanted was not said");
            if let Some(found) = wanted(&message) {
                return found;
            }
        }
    }

    fn arrives(&self, url: &str) -> Facts {
        self.hears(|message| match message {
            ToDesktop::Facts(facts) if facts.url == url && !facts.loading => Some(facts.clone()),
            _ => None,
        })
    }

    fn extent(&self, wanted: impl Fn(&Extent) -> bool) -> Extent {
        self.hears(|message| match message {
            ToDesktop::Extent(extent) if wanted(extent) => Some(*extent),
            _ => None,
        })
    }

    fn elsewhere(&self) -> String {
        self.hears(|message| match message {
            ToDesktop::Elsewhere { url } => Some(url.clone()),
            _ => None,
        })
    }

    /// Waits until the page has been still for a while, and answers the number of its last frame.
    fn settles(&mut self) -> Option<u64> {
        let (mut last, mut since) = (None, Instant::now());
        while since.elapsed() < Duration::from_millis(250) {
            if let Some(frame) = self.frames.latest() {
                (last, since) = (Some(frame.seq), Instant::now());
            }
            thread::sleep(Duration::from_millis(5));
        }
        last
    }
}

fn place(wanted: Thing) -> [f32; 4] {
    thing(THINGS.iter().position(|(thing, _)| *thing == wanted).unwrap(), 400.)
}

/// The labels of the options that are chosen.
fn chosen(choice: &Choice) -> Vec<&str> {
    choice.rows.iter().filter(|row| row.chosen).map(|row| row.label.as_str()).collect()
}

#[test]
fn a_page_is_opened_shown_and_told_about() {
    let (host, mut core) = stand_in(LIMITS);
    let answer = core.attach(json!({"url": HERE}));
    assert_eq!(core.next_count(), 1);
    let mut desktop = Desktop::at(&answer);
    let facts = desktop.arrives(HERE);
    assert_eq!((facts.title.as_str(), facts.back, facts.forward), ("Stand-in localhost/a", false, false));
    assert!(facts.icon.unwrap().starts_with("data:image/png;base64,"));
    desktop.settles().unwrap();

    desktop.press(Button::Next);
    let facts = desktop.arrives("http://localhost:3000/page-1");
    assert_eq!((facts.back, facts.forward), (true, false));
    desktop.say(ToEngine::Back);
    assert!(desktop.arrives(HERE).forward);
    desktop.say(ToEngine::Forward);
    desktop.arrives("http://localhost:3000/page-1");
    desktop.say(ToEngine::Navigate { url: "http://127.0.0.1:8080/".into() });
    desktop.arrives("http://127.0.0.1:8080/");
    desktop.press(Button::NewTab);
    assert_eq!(desktop.hears(|message| if let ToDesktop::Open { url } = message { Some(url.clone()) } else { None }), "http://127.0.0.1:8080/tab");

    desktop.say(ToEngine::Close);
    assert_eq!(core.next_count(), 0);
    drop(core);
    assert_eq!(host.end(), End::Closed);
}

#[test]
fn a_page_that_is_larger_than_its_tab_tells_so_and_goes_where_it_is_told_to() {
    let (_host, mut core) = stand_in(LIMITS);
    let answer = core.attach(json!({"url": "http://localhost:3000/wide"}));
    let mut desktop = Desktop::at(&answer);
    let whole = Extent { x: 0., y: 0., width: 1280., height: 4000., view_width: 640., view_height: 400., percent: 100 };
    assert_eq!(desktop.extent(|extent| extent.view_width == 640.), whole);
    desktop.input(InputEvent::Scroll { x: 9., y: 9., dx: -30., dy: -120. });
    assert_eq!(desktop.extent(|_| true), Extent { x: 30., y: 120., ..whole });
    // Past the end, twice: whoever asked hears of it although the page has not moved.
    for _ in 0..2 {
        desktop.say(ToEngine::ScrollTo { x: 9999., y: 3600. });
        assert_eq!(desktop.extent(|_| true), Extent { x: 640., y: 3600., ..whole });
    }
    desktop.say(ToEngine::Zoom { percent: 50 });
    assert_eq!(desktop.extent(|_| true), Extent { x: 0., y: 3200., view_width: 1280., view_height: 800., percent: 50, ..whole });
    desktop.say(ToEngine::Zoom { percent: 1 });
    assert_eq!(desktop.extent(|_| true).percent, 25, "no size is smaller");
    // A desktop that comes back does not wait until something changes, and the size is still the one that it was told.
    let page = desktop.page.clone();
    drop(desktop);
    let back = Desktop::at(&core.attach(json!({"url": "http://localhost:3000/wide", "pageId": page})));
    assert_eq!(back.extent(|_| true).percent, 25);
    // The next page is no larger than its tab.
    back.say(ToEngine::Navigate { url: HERE.into() });
    let small = back.extent(|extent| extent.height < 4000.);
    assert_eq!((small.x, small.y, small.width, small.height), (0., 0., small.view_width, small.view_height));
}

#[test]
fn keys_the_input_method_and_the_clipboard_go_through_the_field() {
    let (_host, mut core) = stand_in(LIMITS);
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE})));
    desktop.input(InputEvent::PointerMove { x: FIELD[0] + 1., y: FIELD[1] + 1. });
    assert_eq!(desktop.hears(|message| if let ToDesktop::Cursor { kind } = message { Some(kind.clone()) } else { None }), "text");
    desktop.click(FIELD);
    let caret = |desktop: &Desktop| desktop.hears(|message| if let ToDesktop::Caret { x, .. } = message { Some(*x) } else { None });
    let empty = caret(&desktop);
    desktop.input(InputEvent::KeyDown { key: "a".into(), text: None, modifiers: 0 });
    assert!(caret(&desktop) > empty);
    // The names are the toolkit's: `backspace` is no text.
    for key in ["b", "backspace"] {
        desktop.input(InputEvent::KeyDown { key: key.into(), text: None, modifiers: 0 });
    }
    desktop.input(InputEvent::ImeUpdate { text: "하".into(), selection: None });
    desktop.input(InputEvent::ImeCommit { text: "한".into() });
    desktop.say(ToEngine::Paste { text: "글".into() });
    let copied = |desktop: &mut Desktop| {
        desktop.input(InputEvent::KeyDown { key: "c".into(), text: None, modifiers: crate::keys::CONTROL });
        desktop.hears(|message| if let ToDesktop::Copied { text } = message { Some(text.clone()) } else { None })
    };
    assert_eq!(copied(&mut desktop), "a한글");
    desktop.input(InputEvent::KeyDown { key: "b".into(), text: Some("B".into()), modifiers: crate::keys::SHIFT });
    assert_eq!(copied(&mut desktop), "a한글B");
    desktop.click(button(5));
    desktop.hears(|message| (*message == ToDesktop::CaretGone).then_some(()));
}

#[test]
fn an_address_elsewhere_goes_to_the_desktop_and_is_not_loaded() {
    let (_host, mut core) = stand_in(LIMITS);
    for (url, page) in [("https://example.com/", None), ("file:///etc/passwd", None), ("nonsense", None), ("http://localhost@example.com/", Some("unknown"))] {
        let answer = core.ask(ATTACH, json!({"url": url, "pageId": page}));
        assert_eq!(answer["error"]["code"], -32602, "{answer}");
    }
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE})));
    desktop.arrives(HERE);
    desktop.press(Button::Elsewhere);
    assert_eq!(desktop.elsewhere(), "https://example.com/link");
    desktop.say(ToEngine::Navigate { url: "https://example.com/typed".into() });
    assert_eq!(desktop.elsewhere(), "https://example.com/typed");
    for url in ["file:///etc/passwd", "nonsense", "javascript:alert(1)"] {
        desktop.say(ToEngine::Navigate { url: url.into() });
        assert_eq!(desktop.hears(|message| if let ToDesktop::Failed { url, .. } = message { Some(url.clone()) } else { None }), url);
    }
    // Nothing of all this moved the page.
    desktop.say(ToEngine::Reload);
    assert!(!desktop.arrives(HERE).back);
}

#[test]
fn a_page_that_lands_elsewhere_is_never_shown_there() {
    let (_host, mut core) = stand_in(LIMITS);
    // How often the web is named until the page stands still at an address of this computer, and that address.
    let returns = |desktop: &Desktop| {
        let mut named = Vec::new();
        loop {
            match desktop.said.recv_timeout(SOON).expect("the page does not come back") {
                ToDesktop::Elsewhere { url } => named.push(url),
                ToDesktop::Facts(facts) => {
                    assert!(!facts.url.contains("example.com") && !facts.title.contains("example.com"), "{facts:?}");
                    if !facts.loading {
                        return (named, facts.url);
                    }
                }
                ToDesktop::Copied { .. } | ToDesktop::Dialog(_) | ToDesktop::Files(_) => panic!("a page of the web was heard"),
                _ => {}
            }
        }
    };
    let landed = vec!["https://example.com/landed".to_owned()];
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE})));
    desktop.arrives(HERE);
    desktop.press(Button::Redirect);
    assert_eq!(returns(&desktop), (landed.clone(), HERE.into()));
    // The page takes input again.
    desktop.press(Button::Next);
    desktop.arrives("http://localhost:3000/page-1");
    // With nowhere to go back to. The page was led away before its desktop came, which hears of it all the same: nothing else explains the
    // empty page.
    let answer = core.attach(json!({"url": format!("http://localhost:3000{REDIRECT}")}));
    // The answer to this comes a turn later.
    core.attach(json!({"url": HERE}));
    let desktop = Desktop::at(&answer);
    assert_eq!(desktop.elsewhere(), landed[0]);
    desktop.say(ToEngine::Reload);
    desktop.arrives("about:blank");
}

#[test]
fn the_engine_of_the_web_shows_the_web_and_leaves_this_computer_to_the_other() {
    const WEB: &str = "https://example.com/a";
    let (_host, mut core) = host_that(Shows::Web, LIMITS, |_| StandIn::new(Shows::Web));
    for url in [HERE, "http://192.168.0.1/", "http://user@example.com/", "http://router/", "file:///etc/passwd"] {
        let answer = core.ask(ATTACH, json!({"url": url, "engine": "web"}));
        assert_eq!(answer["error"], json!({"code": -32602, "message": "the address is not one of the web"}), "{url}");
    }
    let mut desktop = Desktop::at(&core.attach(json!({"url": WEB, "engine": "web"})));
    desktop.arrives(WEB);
    desktop.press(Button::Next);
    desktop.arrives("https://example.com/page-1");
    desktop.press(Button::Elsewhere);
    assert_eq!(desktop.elsewhere(), "http://localhost:3000/link");
    for typed in ["http://127.0.0.1:8080/", "http://nas.local/", "https://user:secret@example.com/"] {
        desktop.say(ToEngine::Navigate { url: typed.into() });
        assert_eq!(desktop.elsewhere(), typed);
    }
    desktop.press(Button::NewTab);
    assert_eq!(desktop.hears(|message| if let ToDesktop::Open { url } = message { Some(url.clone()) } else { None }), "https://example.com/tab");
    // A page of this computer that the engine is at all the same is seen by nobody, and goes back.
    desktop.press(Button::Redirect);
    let mut named = None;
    loop {
        match desktop.said.recv_timeout(SOON).expect("the page does not come back") {
            ToDesktop::Elsewhere { url } => assert_eq!(named.replace(url), None),
            ToDesktop::Facts(facts) => {
                assert!(!facts.url.contains("localhost") && !facts.title.contains("localhost"), "{facts:?}");
                if named.is_some() && !facts.loading {
                    assert_eq!(facts.url, "https://example.com/page-1");
                    break;
                }
            }
            ToDesktop::Copied { .. } | ToDesktop::Dialog(_) | ToDesktop::Files(_) => panic!("a page of this computer was heard"),
            _ => {}
        }
    }
    assert_eq!(named.as_deref(), Some("http://localhost:3000/landed"));
    // The empty page is for either.
    desktop.say(ToEngine::Navigate { url: "about:blank".into() });
    desktop.arrives("about:blank");
}

#[test]
fn an_engine_takes_no_page_that_is_meant_for_the_other() {
    for (shows, url, other) in [(Shows::Here, HERE, json!("web")), (Shows::Web, "https://example.com/", json!("here"))] {
        let (_host, mut core) = host_that(shows, LIMITS, move |_| StandIn::new(shows));
        let answer = core.attach(json!({"url": url, "engine": shows}));
        // Nor the way back to a page of its own, for whoever asks takes it for one of the other's.
        for page in [None, Some(&answer["pageId"])] {
            let refused = core.ask(ATTACH, json!({"url": url, "engine": other, "pageId": page}));
            assert_eq!(refused["error"]["code"], -32602, "{refused}");
            assert!(refused["error"]["message"].as_str().unwrap().starts_with("this engine shows pages of "), "{refused}");
        }
        assert_eq!(core.ask(ATTACH, json!({"url": url, "engine": "both"}))["error"]["code"], -32602);
        // Whoever does not say means the one of this computer.
        let unsaid = core.ask(ATTACH, json!({"url": url}));
        assert_eq!(unsaid["result"].is_object(), shows == Shows::Here, "{unsaid}");
    }
}

#[test]
fn only_the_engine_of_this_computer_goes_on_without_a_fence() {
    let (fence, none) = (Ok("a wall".to_owned()), Err("no stones".to_owned()));
    for shows in [Shows::Here, Shows::Web] {
        assert_eq!(crate::said_of(&fence, shows).unwrap(), "INFO the engine is behind its fence: a wall");
    }
    assert!(crate::said_of(&none, Shows::Here).unwrap().starts_with("WARN "));
    assert!(crate::said_of(&none, Shows::Web).unwrap_err().contains("no stones"));
}

#[test]
fn a_dialog_waits_for_its_answer_and_outlives_its_desktop() {
    let (_host, mut core) = stand_in(LIMITS);
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE})));
    let dialog = |desktop: &Desktop| desktop.hears(|message| if let ToDesktop::Dialog(dialog) = message { Some(dialog.clone()) } else { None });
    desktop.press(Button::Dialog);
    let first = dialog(&desktop);
    assert_eq!((first.kind, first.value.as_ref()), (DialogKind::Alert, None));
    desktop.say(ToEngine::Answer { id: first.id, accept: true, text: None });
    desktop.press(Button::Dialog);
    let second = dialog(&desktop);
    assert_eq!(second.kind, DialogKind::Confirm);

    let page = desktop.page.clone();
    drop(desktop);
    let answer = core.attach(json!({"url": HERE, "pageId": page}));
    assert_eq!(answer["pageId"], json!(page));
    let mut desktop = Desktop::at(&answer);
    assert_eq!(dialog(&desktop), second);
    desktop.say(ToEngine::Reload);
    assert_eq!(desktop.hears(|message| if let ToDesktop::DialogGone { id } = message { Some(*id) } else { None }), second.id);
    desktop.press(Button::Dialog);
    let third = dialog(&desktop);
    assert_eq!((third.kind, third.value.as_deref()), (DialogKind::Prompt, Some("")));
}

#[test]
fn a_choice_is_taken_once_and_one_that_is_left_stays_as_it_was() {
    let (_host, mut core) = stand_in(LIMITS);
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE})));
    let list = Thing::List(0);
    desktop.press_thing(list);
    let first = desktop.choice();
    assert_eq!([first.x, first.y, first.width, first.height], place(list));
    assert_eq!((chosen(&first), first.multiple, first.rows[1].heading), (vec!["어디든 좋아요"], false, true));
    // The headings have no number.
    desktop.say(ToEngine::Choose { id: first.id, options: vec![1] });
    desktop.say(ToEngine::Choose { id: first.id, options: vec![2] });
    desktop.press_thing(list);
    let second = desktop.choice();
    assert_eq!(chosen(&second), ["대한민국"]);
    desktop.say(ToEngine::Leave { id: second.id });
    desktop.say(ToEngine::Choose { id: second.id, options: vec![2] });
    desktop.press_thing(list);
    assert_eq!(chosen(&desktop.choice()), ["대한민국"]);

    desktop.press_thing(Thing::List(1));
    let wishes = desktop.choice();
    assert_eq!((chosen(&wishes), wishes.multiple), (vec!["Käse"], true));
    desktop.say(ToEngine::Choose { id: wishes.id, options: vec![0, 5] });
    desktop.press_thing(Thing::List(1));
    let wishes = desktop.choice();
    assert_eq!(chosen(&wishes), ["김치", "Zwiebeln"]);
    // The page goes with the list open.
    desktop.say(ToEngine::Reload);
    assert_eq!(desktop.hears(|message| if let ToDesktop::DialogGone { id } = message { Some(*id) } else { None }), wishes.id);
}

#[test]
fn a_page_gets_the_files_that_were_picked_and_says_what_lies_under_the_pointer() {
    let (_host, mut core) = stand_in(LIMITS);
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE})));
    desktop.press_thing(Thing::Files);
    let files = desktop.files();
    assert_eq!((files.multiple, files.folder, files.kinds[0].as_str()), (true, false, "png"));
    desktop.say(ToEngine::Picked { id: files.id, paths: vec!["/a/one.png".into(), "/b/two.png".into()] });
    desktop.hears(|message| matches!(message, ToDesktop::Facts(facts) if facts.title == "Picked one.png & two.png").then_some(()));

    desktop.right_click(place(Thing::Link));
    let menu = desktop.menu();
    assert_eq!((menu.link.as_deref(), menu.picture, menu.writes, menu.edits), (Some("http://localhost:3000/linked"), None, false, vec![]));
    desktop.right_click(place(Thing::Picture));
    assert_eq!(desktop.menu().picture.as_deref(), Some("http://localhost:3000/picture.png"));
    desktop.right_click(FIELD);
    let menu = desktop.menu();
    assert_eq!((menu.writes, menu.edits), (true, vec![]));
    desktop.say(ToEngine::Leave { id: menu.id });
    desktop.say(ToEngine::Paste { text: "글".into() });
    desktop.right_click(FIELD);
    let menu = desktop.menu();
    assert_eq!(menu.edits, [Edit::SelectAll]);
    desktop.say(ToEngine::Edit { id: menu.id, edit: Edit::SelectAll });
    desktop.right_click(FIELD);
    let menu = desktop.menu();
    assert_eq!(menu.edits, [Edit::Cut, Edit::Copy, Edit::SelectAll]);
    desktop.say(ToEngine::Edit { id: menu.id, edit: Edit::Cut });
    assert_eq!(desktop.hears(|message| if let ToDesktop::Copied { text } = message { Some(text.clone()) } else { None }), "글");
}

#[test]
fn what_a_person_was_asked_ends_with_the_desktop_and_a_page_nobody_sees_asks_nothing() {
    let (_host, mut core) = stand_in(LIMITS);
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE})));
    desktop.press_thing(Thing::List(0));
    let lost = desktop.choice().id;
    let page = desktop.page.clone();
    drop(desktop);
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE, "pageId": page})));
    desktop.say(ToEngine::Visible { on: false });
    desktop.press_thing(Thing::File);
    // It is asked for and refused before anybody looks again.
    thread::sleep(Duration::from_millis(200));
    desktop.say(ToEngine::Visible { on: true });
    // The page has been told about both that they were left, so this one takes the place of none.
    desktop.press_thing(Thing::List(1));
    let asked = desktop.hears(|message| match message {
        ToDesktop::Choice(choice) => Some(choice.id),
        ToDesktop::Files(_) | ToDesktop::DialogGone { .. } => panic!("{message:?}"),
        _ => None,
    });
    assert!(asked > lost + 1, "{asked} {lost}");
}

#[test]
fn a_page_waits_for_its_desktop_and_then_goes() {
    let (_host, mut core) = stand_in(Limits { alone: Duration::from_millis(600), ..LIMITS });
    let answer = core.attach(json!({"url": HERE}));
    let desktop = Desktop::at(&answer);
    desktop.arrives(HERE);
    desktop.say(ToEngine::Navigate { url: "http://localhost:3000/b".into() });
    desktop.arrives("http://localhost:3000/b");
    assert_eq!(core.next_count(), 1);
    drop(desktop);
    // The address of the request is for a page that is gone. This one is where it was.
    let again = core.attach(json!({"url": HERE, "pageId": answer["pageId"]}));
    assert_eq!(again["pageId"], answer["pageId"]);
    assert_ne!(again["token"], answer["token"]);
    let desktop = Desktop::at(&again);
    assert!(desktop.arrives("http://localhost:3000/b").back);

    // Whoever comes last has the page.
    let page = answer["pageId"].clone();
    let taken = core.attach(json!({"url": HERE, "pageId": page}));
    assert!(matches!(desktop.said.recv_timeout(SOON), Err(mpsc::RecvTimeoutError::Disconnected)));
    drop(desktop);
    drop(Desktop::at(&taken));
    assert_eq!(core.next_count(), 0);
    let fresh = core.attach(json!({"url": HERE, "pageId": page}));
    assert_ne!(fresh["pageId"], page);
    assert_eq!(core.next_count(), 1);
    // Nobody comes for it.
    assert_eq!(core.next_count(), 0);
}

#[test]
fn only_a_page_that_is_seen_is_painted() {
    let (_host, mut core) = stand_in(LIMITS);
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE})));
    desktop.arrives(HERE);
    desktop.settles().unwrap();
    assert_eq!(desktop.settles(), None);
    desktop.press(Button::Move);
    let deadline = Instant::now() + SOON;
    let mut seen = 0;
    while seen < 10 {
        seen += u32::from(desktop.frames.latest().is_some());
        assert!(Instant::now() < deadline, "it does not move");
        thread::sleep(Duration::from_millis(2));
    }
    desktop.say(ToEngine::Visible { on: false });
    desktop.settles();
    assert_eq!(desktop.settles(), None);
    assert!(desktop.frames.writer_silence_micros() > 400_000);
    desktop.say(ToEngine::Visible { on: true });
    let deadline = Instant::now() + SOON;
    while desktop.frames.latest().is_none() {
        assert!(Instant::now() < deadline, "it is not painted again");
        thread::sleep(Duration::from_millis(2));
    }
    assert!(desktop.frames.writer_silence_micros() < 400_000);
}

#[test]
fn a_size_the_channel_cannot_hold_is_cut_and_numbers_that_are_none_are_dropped() {
    let (_host, mut core) = stand_in(LIMITS);
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE})));
    desktop.input(InputEvent::PointerDown { x: f32::NAN, y: f32::INFINITY, button: 0, clicks: 1 });
    desktop.input(InputEvent::Resize { width: 5000, height: 0, scale_milli: 0 });
    let deadline = Instant::now() + SOON;
    loop {
        if desktop.frames.latest().is_some_and(|frame| (frame.width, frame.height) == (LIMITS.frame.0, 1)) {
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(2));
    }
}

/// Counts the turns it gets.
struct Counting(StandIn, mpsc::Sender<()>);

impl Engine for Counting {
    type Page = stand_in::Sheet;
    fn open(&mut self, url: &url::Url, tell: Tell) -> Result<Self::Page, EngineError> {
        if url.path() == "/refused" { Err(EngineError("no context".into())) } else { self.0.open(url, tell) }
    }
    fn connects(&mut self, url: &url::Url) -> Result<(), EngineError> {
        self.0.connects(url)
    }
    fn turn(&mut self) {
        let _ = self.1.send(());
        self.0.turn();
    }
}

#[test]
fn an_engine_at_rest_sleeps_and_one_that_is_woken_gets_its_turn() {
    let (count, turns) = mpsc::channel();
    let (hand, waker) = mpsc::channel();
    let (_host, mut core) = host(LIMITS, move |waker| {
        hand.send(waker).unwrap();
        Counting(StandIn::default(), count)
    });
    let waker = waker.recv().unwrap();
    let counted = |time: u64| {
        while turns.try_recv().is_ok() {}
        thread::sleep(Duration::from_millis(time));
        turns.try_iter().count()
    };
    thread::sleep(Duration::from_millis(100));
    assert_eq!(counted(400), 0, "without a page");
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE})));
    desktop.arrives(HERE);
    desktop.settles();
    assert!((1..=3).contains(&counted(1000)), "with a page that is still, it only beats");
    desktop.say(ToEngine::Visible { on: false });
    thread::sleep(Duration::from_millis(100));
    assert_eq!(counted(1000), 0, "with a page nobody sees");
    for _ in 0..1000 {
        waker.wake();
    }
    thread::sleep(Duration::from_millis(100));
    assert!((1..1000).contains(&turns.try_iter().count()));
}

/// A page of the web that is still heard after it was left.
struct Echoing(StandIn, Option<Tell>, bool);

impl Engine for Echoing {
    type Page = stand_in::Sheet;
    fn open(&mut self, url: &url::Url, tell: Tell) -> Result<Self::Page, EngineError> {
        self.1 = Some(tell.clone());
        self.0.open(url, tell)
    }
    fn connects(&mut self, url: &url::Url) -> Result<(), EngineError> {
        self.0.connects(url)
    }
    fn turn(&mut self) {
        self.0.turn();
        if let Some(tell) = &self.1 {
            tell.facts(|facts| {
                self.2 |= facts.url.contains("example.com");
                if self.2 {
                    (facts.title, facts.loading) = ("Sign in".into(), true);
                }
            });
        }
    }
}

#[test]
fn a_page_of_the_web_that_was_left_gives_its_name_to_no_other() {
    let (_host, mut core) = host(LIMITS, |_| Echoing(StandIn::default(), None, false));
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE})));
    let title = desktop.arrives(HERE).title;
    desktop.press(Button::Redirect);
    desktop.elsewhere();
    thread::sleep(Duration::from_millis(500));
    let heard: Vec<Facts> = desktop.said.try_iter().filter_map(|message| if let ToDesktop::Facts(facts) = message { Some(facts) } else { None }).collect();
    let last = heard.last().expect("the page does not come back");
    assert_eq!((last.url.as_str(), last.title.as_str(), last.loading), (HERE, title.as_str(), false));
    assert!(heard.iter().all(|facts| facts.title != "Sign in"), "{heard:?}");
}

/// Every page has a new title at each turn, and asks for the next turn at once.
struct Restless(StandIn, Waker, Vec<Tell>, u32);

impl Engine for Restless {
    type Page = stand_in::Sheet;
    fn open(&mut self, url: &url::Url, tell: Tell) -> Result<Self::Page, EngineError> {
        self.2.push(tell.clone());
        self.0.open(url, tell)
    }
    fn connects(&mut self, url: &url::Url) -> Result<(), EngineError> {
        self.0.connects(url)
    }
    fn turn(&mut self) {
        self.3 += 1;
        for tell in &self.2 {
            tell.facts(|facts| facts.title = self.3.to_string());
            self.1.wake();
        }
        self.0.turn();
    }
}

#[test]
fn a_page_with_a_new_title_every_moment_is_heard_as_often_as_a_window_is_drawn() {
    let (_host, mut core) = host(LIMITS, |waker| Restless(StandIn::default(), waker, Vec::new(), 0));
    let mut desktop = Desktop::at(&core.attach(json!({"url": HERE})));
    desktop.settles();
    while desktop.said.try_recv().is_ok() {}
    thread::sleep(Duration::from_millis(500));
    let titles: Vec<u32> =
        desktop.said.try_iter().filter_map(|message| if let ToDesktop::Facts(facts) = message { facts.title.parse().ok() } else { None }).collect();
    assert!((5..=40).contains(&titles.len()), "{}", titles.len());
    // It had many more, and is still painted.
    assert!(titles.last().unwrap() - titles[0] > 10 * titles.len() as u32, "{titles:?}");
    desktop.press(Button::Next);
    desktop.arrives("http://localhost:3000/page-1");
    desktop.settles().unwrap();
}

#[test]
fn what_the_engine_cannot_do_is_an_answer() {
    let (count, _turns) = mpsc::channel();
    let (host, mut core) = host(Limits { pages: 1, ..LIMITS }, |_| Counting(StandIn::default(), count));
    let answer = core.ask("host/browser/pages/list", json!({"sessionId": "s"}));
    assert_eq!(answer["error"], json!({"code": -32601, "message": "not supported yet"}));
    assert_eq!(core.ask(ATTACH, json!({}))["error"]["code"], -32602);
    let refused = core.ask(ATTACH, json!({"url": "http://localhost/refused"}));
    assert_eq!(refused["error"], json!({"code": -32603, "message": "the page could not be opened: no context"}));
    core.attach(json!({"url": HERE}));
    assert_eq!(core.ask(ATTACH, json!({"url": HERE}))["error"]["message"], "too many pages are open");
    // A page that dies says so and stays: the person may go elsewhere with it.
    core.socket.close(None).unwrap();
    while core.socket.read().is_ok() {}
    assert_eq!(host.end(), End::Closed);
}

#[test]
fn a_core_that_does_not_take_the_engine_ends_it_with_the_reason() {
    let (listener, start) = listen(&support::data("none"));
    let start = Start::read(start.as_bytes()).unwrap();
    let (post, hear) = queue();
    let (late, too_late) = mpsc::channel();
    // Held on to, as the main loop does: Windows throws away what has arrived when a connection is given up, the reason among it.
    let _engine = {
        let connecting = thread::spawn(move || Core::connect(&start, post, Duration::from_millis(50), move || late.send(()).unwrap()).unwrap());
        let mut core = accept(&listener);
        let hello = core.read();
        core.write(json!({"id": hello["id"], "error": {"code": -32600, "message": "client is outdated"}}));
        connecting.join().unwrap()
    };
    let Ok(crate::host::Wake::Core(crate::core::FromCore::Ended(End::Refused(why)))) = hear.recv_timeout(SOON) else { panic!("it goes on") };
    assert!(why.contains("client is outdated"), "{why}");
    too_late.recv_timeout(SOON).expect("the last resort does not come");
}

#[test]
fn a_persons_page_is_gone_to_each_agent_request() {
    let (_host, mut core) = stand_in(LIMITS);
    let page = core.attach(json!({"url":HERE}));
    for method in crate::agent::serves(Kind::Agent).into_iter().filter(|method| *method != ATTACH && !method.contains("/signIns/")) {
        let reply = core.ask(method, json!({"pageId":page["pageId"],"expect":false}));
        assert_eq!(reply["error"]["code"], -32011, "{method}: {reply}");
    }
}

const PUT: &str = "host/browser/signIns/put";
const FORGET: &str = "host/browser/signIns/forget";

fn cookie(host: &str, name: &str) -> Value {
    json!({"url":format!("https://{host}/"),"name":name,"value":"secret-value","path":"/","expires":4_000_000_000_000u64,"secure":true,"httpOnly":true,
        "sameSite":"lax"})
}

#[test]
fn an_engine_of_the_web_takes_and_forgets_a_sign_in_before_any_page_is_open() {
    for kind in ["web", "gecko", "agent", "agentGecko"] {
        let (host, mut core) = host_kind(Shows::Web, Some(kind), LIMITS, |_| StandIn::new(Shows::Web));
        let mut wide = cookie("a.test", "user");
        wide["domain"] = json!("a.test");
        let cookies = [wide, cookie("www.a.test", "session"), cookie("b.test", "session")];
        assert_eq!(core.ask(PUT, json!({"cookies":cookies}))["result"], json!({"put":3}), "{kind}");
        assert_eq!(core.ask(FORGET, json!({"site":"a.test"}))["result"], json!({}));
        // The stand-in counts all that it has.
        assert_eq!(core.ask(PUT, json!({"cookies":[cookie("c.test", "session")]}))["result"], json!({"put":1}));
        assert_eq!(core.ask(PUT, json!({"cookies":[]}))["result"], json!({"put":0}));
        drop(core);
        assert_eq!(host.end(), End::Closed);
    }
}

#[test]
fn a_sign_in_that_cannot_be_read_is_not_quoted() {
    let (_host, mut core) = host_that(Shows::Web, LIMITS, |_| StandIn::new(Shows::Web));
    let mut broken = cookie("a.test", "user");
    broken["expires"] = json!("secret-value");
    let mut nowhere = cookie("a.test", "user");
    nowhere["url"] = json!("secret-value");
    for params in [json!({"cookies":[broken]}), json!({"cookies":[nowhere]}), json!({"cookies":"secret-value"}), json!({})] {
        let answer = core.ask(PUT, params);
        assert_eq!(answer["error"]["code"], -32602, "{answer}");
        assert!(!answer.to_string().contains("secret"), "{answer}");
    }
    assert_eq!(core.ask(FORGET, json!({}))["error"]["code"], -32602);
    let printed = format!("{:?}", serde_json::from_value::<crate::Cookie>(cookie("a.test", "user")).unwrap());
    assert!(!printed.contains("secret") && !printed.contains("user"), "{printed}");
}

#[test]
fn the_engine_for_this_computer_takes_no_sign_ins() {
    let (_host, mut core) = stand_in(LIMITS);
    for method in [PUT, FORGET] {
        assert_eq!(core.ask(method, json!({"cookies":[],"site":"a.test"}))["error"]["code"], -32601);
    }
}

/// The default of the seam: an engine that has not been told how says so, and the core does not wait for it.
#[test]
fn an_engine_that_cannot_says_so() {
    struct Without(StandIn);
    impl Engine for Without {
        type Page = <StandIn as Engine>::Page;
        fn open(&mut self, url: &url::Url, tell: Tell) -> Result<Self::Page, EngineError> {
            self.0.open(url, tell)
        }
        fn connects(&mut self, url: &url::Url) -> Result<(), EngineError> {
            self.0.connects(url)
        }
        fn turn(&mut self) {
            self.0.turn();
        }
    }
    let (_host, mut core) = host_that(Shows::Web, LIMITS, |_| {
        let engine = Without(StandIn::new(Shows::Web));
        assert!(!engine.keeps_at_once());
        engine
    });
    for (method, params) in [(PUT, json!({"cookies":[cookie("a.test", "user")]})), (FORGET, json!({"site":"a.test"}))] {
        assert_eq!(core.ask(method, params)["error"]["message"], "this engine takes no sign-ins");
    }
}

#[path = "agent/tests.rs"]
mod pages;

const SHARE: &str = "host/browser/page/share";
const UNSHARE: &str = "host/browser/page/unshare";

#[test]
fn sharing_a_tab_does_not_give_it_away() {
    let (_host, mut core) = stand_in(Limits { pages: 1, ..LIMITS });
    let page = core.attach(json!({"url":HERE}));
    let desktop = Desktop::at(&page);
    desktop.arrives(HERE);
    let id = &page["pageId"];
    for origin in ["http://localhost", "https://localhost:3000", "null", "about:blank", "blob:http://localhost:3000/x"] {
        assert_eq!(core.ask(SHARE, json!({"pageId":id,"origin":origin}))["error"]["code"], -32011);
    }
    let params = json!({"pageId":id,"origin":"http://localhost:3000"});
    let facts = core.ask(SHARE, params.clone())["result"]["facts"].clone();
    assert_eq!(facts["url"], HERE);
    assert_eq!(facts["actor"], "person");
    assert_eq!(core.ask(ATTACH, json!({"url":HERE}))["error"]["code"], -32603);
    for method in ["pages/close", "page/eval", "ref/call", "page/navigate"] {
        let p = json!({"pageId":id,"kind":"url","url":"http://localhost:4000/","expression":"1","expect":{"documentId":facts["documentId"]}});
        let reply = core.ask(&format!("host/browser/{method}"), p);
        assert_eq!(reply["error"]["code"], -32000, "{method}");
        assert!(reply["error"]["message"].as_str().unwrap().ends_with('.'));
    }
    let stale = core.ask("host/browser/page/sync", json!({"pageId":id,"expect":{"documentId":"old"}}));
    assert_eq!(stale["error"]["code"], -32010, "the runner knows by this code that the document is another one");
    let p = json!({"pageId":id,"asset":"page-geometry"});
    assert_eq!(core.ask("host/browser/page/eval", p)["result"]["value"]["name"], "page-geometry");
    let picture = core.ask("host/browser/screenshot", json!({"pageId":id,"format":"png"}));
    assert_eq!(picture["result"]["width"], 640);
    for _ in 0..2 {
        assert_eq!(core.ask(UNSHARE, json!({"pageId":id}))["result"], json!({}));
        assert_eq!(core.ask("host/browser/snapshot", json!({"pageId":id}))["error"]["code"], -32011);
    }
    assert_eq!(core.ask(SHARE, params)["result"]["facts"]["url"], HERE);
    desktop.say(ToEngine::Close);
    ended(&mut core, id, "closed");
    assert_eq!(core.next_count(), 1);
    assert_eq!(core.next_count(), 0);
    assert_eq!(core.ask(UNSHARE, json!({"pageId":id}))["result"], json!({}));
}

fn ended(core: &mut FakeCore, page: &Value, reason: &str) {
    loop {
        let frame = core.read();
        if frame["method"] == "host/browser/page/shareEnded" {
            assert_eq!(frame["params"], json!({"pageId":page,"reason":reason}));
            return;
        }
        assert!(frame["id"].is_null(), "{frame}");
    }
}

#[test]
fn a_trip_away_and_back_before_the_answer_ends_the_share() {
    let (_host, mut core) = stand_in(LIMITS);
    let page = core.attach(json!({"url":"http://localhost:3000/round-trip"}));
    let desktop = Desktop::at(&page);
    desktop.arrives("http://localhost:3000/round-trip");
    let id = &page["pageId"];
    let params = json!({"pageId":id,"origin":"http://localhost:3000"});
    assert_eq!(core.ask(SHARE, params.clone())["result"]["facts"]["pageId"], *id);
    core.write(json!({"id":"reading","method":"host/browser/page/read","params":{"pageId":id,"kind":"text"}}));
    ended(&mut core, id, "left");
    let reply = core.read();
    assert_eq!(reply["id"], "reading");
    assert_eq!(reply["error"]["code"], -32011);
    assert!(reply["error"]["data"].is_null() && reply["result"].is_null());
    assert_eq!(core.ask("host/browser/page/sync", params.clone())["error"]["code"], -32011);
    assert_eq!(core.ask(SHARE, params)["result"]["facts"]["pageId"], *id);
}

#[test]
fn a_person_interrupts_a_shared_batch_and_leaving_stops_the_next_one() {
    let (tx, rx) = mpsc::channel();
    let (_host, mut core) = host(LIMITS, move |_| {
        let mut engine = StandIn::default();
        engine.input = Some(tx);
        engine
    });
    let page = core.attach(json!({"url":HERE}));
    let mut desktop = Desktop::at(&page);
    desktop.arrives(HERE);
    let id = &page["pageId"];
    for key in [true, false] {
        let params = json!({"pageId":id,"origin":"http://localhost:3000"});
        let facts = core.ask(SHARE, params)["result"]["facts"].clone();
        let steps = json!([{"op":"type","text":"abc","delayMs":500}]);
        let params = json!({"pageId":id,"steps":steps,"expect":{"documentId":facts["documentId"]}});
        core.write(json!({"id":"keys","method":"host/browser/input/batch","params":params}));
        assert!(matches!(rx.recv_timeout(SOON), Ok(InputEvent::KeyDown { .. })));
        if key {
            desktop.input(InputEvent::KeyDown { key: "X".into(), text: None, modifiers: 0 });
            let mut held = false;
            loop {
                let frame = core.read();
                if frame["method"] == "host/browser/userInput" {
                    held = frame["params"]["held"] == true;
                }
                if frame["id"] == "keys" {
                    assert!(held);
                    assert_eq!(frame["result"]["outcome"], "userInput");
                    break;
                }
            }
            assert_eq!(core.ask(UNSHARE, json!({"pageId":id}))["result"], json!({}));
            rx.try_iter().for_each(drop);
        } else {
            desktop.say(ToEngine::Navigate { url: "http://localhost:3001/".into() });
            ended(&mut core, id, "left");
            let answer = core.read();
            assert_eq!(answer["id"], "keys");
            assert_eq!(answer["error"]["code"], -32011);
            desktop.arrives("http://localhost:3001/");
            assert!(rx.try_iter().all(|event| !matches!(event, InputEvent::KeyDown { .. })));
        }
    }
}

fn recording() -> (Running, FakeCore, mpsc::Receiver<InputEvent>) {
    let (tx, rx) = mpsc::channel();
    let (host, core) = host(LIMITS, move |_| {
        let mut engine = StandIn::default();
        engine.input = Some(tx);
        engine
    });
    (host, core, rx)
}

fn share(core: &mut FakeCore, page: &Value) -> Value {
    let answer = core.ask(SHARE, json!({"pageId":page["pageId"],"origin":"http://localhost:3000"}));
    assert!(answer["error"].is_null(), "{answer}");
    answer["result"]["facts"].clone()
}

fn hold_button(core: &mut FakeCore, facts: &Value, rx: &mpsc::Receiver<InputEvent>) {
    let steps = json!([{"op":"pointer","kind":"down","x":10,"y":12},{"op":"type","text":"ab","delayMs":1500}]);
    let params = json!({"pageId":facts["pageId"],"steps":steps,"expect":{"documentId":facts["documentId"]}});
    core.write(json!({"id":"batch","method":"host/browser/input/batch","params":params}));
    assert!(matches!(rx.recv_timeout(SOON), Ok(InputEvent::PointerDown { .. })));
    assert!(matches!(rx.recv_timeout(SOON), Ok(InputEvent::KeyDown { .. })));
}

#[test]
fn unsharing_releases_the_key_and_button_before_answering() {
    let (_host, mut core, rx) = recording();
    let page = core.attach(json!({"url":HERE}));
    let desktop = Desktop::at(&page);
    desktop.arrives(HERE);
    let facts = share(&mut core, &page);
    hold_button(&mut core, &facts, &rx);
    core.write(json!({"id":"end","method":UNSHARE,"params":{"pageId":page["pageId"]}}));
    loop {
        let answer = core.read();
        if answer["id"] == "batch" {
            assert_eq!(answer["error"]["code"], -32011);
            break;
        }
    }
    assert!(matches!(rx.try_recv(), Ok(InputEvent::KeyUp { key, .. }) if key == "a"));
    assert!(matches!(rx.try_recv(), Ok(InputEvent::PointerUp { button: 0, .. })));
}

#[test]
fn another_tabs_key_arrives_after_the_batch_releases_everything() {
    use InputEvent::*;
    let (_host, mut core, rx) = recording();
    let page = core.attach(json!({"url":HERE}));
    let desktop = Desktop::at(&page);
    desktop.arrives(HERE);
    let mut other = Desktop::at(&core.attach(json!({"url":HERE})));
    other.arrives(HERE);
    let facts = share(&mut core, &page);
    hold_button(&mut core, &facts, &rx);
    other.input(KeyDown { key: "p".into(), text: Some("p".into()), modifiers: 0 });
    assert!(matches!(rx.recv_timeout(SOON), Ok(KeyUp { key,.. }) if key == "a"));
    assert!(matches!(rx.recv_timeout(SOON), Ok(PointerUp { button: 0, .. })));
    assert!(matches!(rx.recv_timeout(SOON), Ok(KeyDown { key,.. }) if key == "p"));
    loop {
        let frame = core.read();
        if frame["id"] == "batch" {
            assert_eq!(frame["error"]["code"], -32000);
            assert_eq!(frame["error"]["message"], "The person is typing in another tab. Try this again in a moment.");
            break;
        }
    }
}

#[test]
fn a_question_already_open_when_shared_waits_for_the_person_alone() {
    let (_host, mut core) = stand_in(LIMITS);
    let page = core.attach(json!({"url":HERE}));
    let mut desktop = Desktop::at(&page);
    desktop.arrives(HERE);
    desktop.press(Button::Dialog);
    let id = desktop.hears(|m| if let ToDesktop::Dialog(d) = m { Some(d.id) } else { None });
    let facts = share(&mut core, &page);
    assert_eq!(facts["pendingDialog"]["message"], "The page asks for the 1. time.");
    assert_eq!(facts["pendingDialog"]["askedPerson"], true);
    for method in ["page/dialog/answer", "page/sync", "page/stop", "snapshot", "input/batch"] {
        let p = json!({"pageId":page["pageId"],"accept":true,"expect":{"documentId":facts["documentId"]},"stopOnDialog":false});
        let reply = core.ask(&format!("host/browser/{method}"), p);
        assert_eq!(reply["error"]["code"], -32000, "{reply}");
        let why = if method == "page/dialog/answer" {
            "The person was asked this. Only they can answer it."
        } else {
            "The page asks the person a question. Go on when they have answered it."
        };
        assert_eq!(reply["error"]["message"], why);
    }
    desktop.say(ToEngine::Answer { id, accept: false, text: None });
    loop {
        let frame = core.read();
        if frame["method"] == "host/browser/page/facts" && frame["params"]["facts"]["pendingDialog"].is_null() {
            break;
        }
    }
    let reply = core.ask("host/browser/page/sync", json!({"pageId":page["pageId"]}));
    assert!(reply["result"]["facts"]["pendingDialog"].is_null() && reply["error"].is_null());
    // What the agent has brought up is its own to answer, until the person begins to. For a second the page is still in their hands.
    thread::sleep(Duration::from_millis(1050));
    let at = button(BUTTONS.iter().position(|(button, _)| *button == Button::Dialog).unwrap());
    let steps = json!([{"op":"pointer","kind":"click","x":at[0] + 3.,"y":at[1] + 3.}]);
    let p = json!({"pageId":page["pageId"],"steps":steps,"expect":{"documentId":facts["documentId"]}});
    let result = core.ask("host/browser/input/batch", p)["result"].clone();
    assert_eq!((&result["outcome"], &result["facts"]["pendingDialog"]["askedPerson"]), (&json!("dialog"), &Value::Null), "{result}");
    let id = desktop.hears(|m| if let ToDesktop::Dialog(d) = m { Some(d.id) } else { None });
    desktop.input(InputEvent::DialogEdit { id });
    loop {
        let frame = core.read();
        if frame["params"]["facts"]["pendingDialog"]["askedPerson"] == true {
            break;
        }
    }
}

#[test]
fn a_blank_in_a_field_is_an_edit() {
    let (_host, mut core, _rx) = recording();
    let page = core.attach(json!({"url":HERE}));
    let mut desktop = Desktop::at(&page);
    desktop.arrives(HERE);
    desktop.click(FIELD);
    desktop.hears(|message| matches!(message, ToDesktop::Caret { .. }).then_some(()));
    desktop.input(InputEvent::KeyDown { key: "space".into(), text: Some(" ".into()), modifiers: 0 });
    let facts = share(&mut core, &page);
    thread::sleep(Duration::from_millis(1050));
    let p = json!({"pageId":page["pageId"],"kind":"reload","wait":false,"expect":{"documentId":facts["documentId"]}});
    let reply = core.ask("host/browser/page/navigate", p);
    assert_eq!(reply["error"]["message"], "The person has typed something on this page. Ask them before you leave it.");
}

#[test]
fn sharing_does_not_give_away_history_or_discard_the_persons_edits() {
    let (_host, mut core, rx) = recording();
    let page = core.attach(json!({"url":HERE}));
    let mut desktop = Desktop::at(&page);
    desktop.arrives(HERE);
    // To scroll and to submit is no loss when the page goes.
    for key in ["ArrowDown", "PageDown", "Enter", " "] {
        let text = (key.len() == 1).then(|| key.to_owned());
        desktop.input(InputEvent::KeyDown { key: key.into(), text, modifiers: 0 });
        assert!(matches!(rx.recv_timeout(SOON), Ok(InputEvent::KeyDown { .. })));
    }
    let facts = share(&mut core, &page);
    thread::sleep(Duration::from_millis(1050));
    let p = json!({"pageId":page["pageId"],"kind":"reload","wait":false,"expect":{"documentId":facts["documentId"]}});
    let reply = core.ask("host/browser/page/navigate", p);
    assert!(reply["error"].is_null(), "{reply}");
    core.ask(UNSHARE, json!({"pageId":page["pageId"]}));
    desktop.input(InputEvent::ImeCommit { text: "한".into() });
    assert!(matches!(rx.recv_timeout(SOON), Ok(InputEvent::ImeCommit { .. })));
    let facts = share(&mut core, &page);
    for kind in ["reload", "url", "back", "forward"] {
        let p = json!({"pageId":page["pageId"],"kind":kind,"url":HERE,"wait":false,"expect":{"documentId":facts["documentId"]}});
        let reply = core.ask("host/browser/page/navigate", p);
        let why = if matches!(kind, "back" | "forward") {
            "Go to an address of this site instead."
        } else {
            "The person has typed something on this page. Ask them before you leave it."
        };
        assert_eq!(reply["error"]["message"], why, "{kind}");
        assert_eq!(reply["error"]["code"], -32000);
    }
    let next = "http://localhost:3000/fresh";
    desktop.say(ToEngine::Navigate { url: next.into() });
    desktop.arrives(next);
    thread::sleep(Duration::from_millis(1050));
    let doc = core.ask("host/browser/page/sync", json!({"pageId":page["pageId"]}))["result"]["facts"]["documentId"].clone();
    let p = json!({"pageId":page["pageId"],"kind":"reload","wait":false,"expect":{"documentId":doc}});
    let reply = core.ask("host/browser/page/navigate", p);
    assert!(reply["error"].is_null(), "{reply}");
}

#[test]
fn an_agent_can_dismiss_the_question_its_click_opened_in_a_shared_tab() {
    let (_host, mut core) = stand_in(LIMITS);
    let page = core.attach(json!({"url":HERE}));
    let desktop = Desktop::at(&page);
    desktop.arrives(HERE);
    let facts = share(&mut core, &page);
    let [x, y, ..] = button(BUTTONS.iter().position(|(button, _)| *button == Button::Dialog).unwrap());
    let steps = json!([{"op":"pointer","kind":"click","x":x+3.,"y":y+3.}]);
    let expect = json!({"documentId":facts["documentId"]});
    let params = json!({"pageId":page["pageId"],"expect":expect,"steps":steps});
    let result = core.ask("host/browser/input/batch", params);
    assert_eq!(result["result"]["outcome"], "dialog", "{result}");
    let id = desktop.hears(|m| if let ToDesktop::Dialog(d) = m { Some(d.id) } else { None });
    let params = json!({"pageId":page["pageId"],"expect":expect,"accept":false});
    let answer = core.ask("host/browser/page/dialog/answer", params);
    assert_eq!(answer["result"]["answered"], true, "{answer}");
    desktop.hears(|m| matches!(m,ToDesktop::DialogGone{id:gone} if *gone == id).then_some(()));
}
