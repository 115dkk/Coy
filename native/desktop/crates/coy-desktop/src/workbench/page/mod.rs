//! A page that a program of this computer serves, as a document: what the agent is building, beside the conversation. It is no browser for
//! the web. An address elsewhere goes to the person's own browser (docs/adr/0009).
//!
//! The page is painted by the engine, a program of its own. The core gives a page and starts the engine for it; after that this document
//! speaks to the engine directly.
//!
//! - `link.rs` asks the core for the page and has the thread that carries frames, input and words.
//! - `sheet.rs` is the page as an element, `input.rs` what a person does in it, `dialog.rs` what a script of it asks.
//! - `choice.rs` is the list of a `<select>`, `files.rs` the files that a page wants, `menu.rs` the menu of the right button.
//! - `picked.rs` brings files to where the engine can read them.
//! - `address.rs` reads and writes addresses, and finds out whether anybody answers at one.
//!
//! **A page is loaded when its tab is first shown**, and goes on while it is hidden: what was filled in is still there. Nothing is painted or
//! asked for meanwhile.

mod address;
mod choice;
mod dialog;
mod files;
mod input;
mod link;
mod menu;
mod picked;
mod sheet;

use std::collections::HashMap;
use std::future::poll_fn;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use base64::Engine as _;
use coy_i18n::Arg;
use coy_page_link::{Facts, Folders, Place, ToDesktop, ToEngine, Typed, address_typed, at_home, place};
use futures_core::Stream;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceEngine;
use mixdog_app_server_client::{ConnectionStatus, ProtocolClient};
use url::Url;

use super::document::{AnyDocument, Document, DocumentEvent, DocumentKey, Mark, Open};
use super::folder::Folder;
use super::keys;
use super::side::{band_button, reachable, small_button};
use crate::connection::Core;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::working_mark::WorkingMark;
pub use address::{in_code, in_output};
use choice::List;
use dialog::Asked;
use link::{NoPage, Order, Picture, Pipe, Stay, Told, Wanted, Way};
use menu::Offer;
use sheet::{Room, Sheet};

actions!(
    page,
    [
        /// Gives the keys to the address, all of it selected.
        ToAddress,
        /// Loads the page anew.
        Reload,
        /// Goes to the page before this one, and the one after it.
        Back,
        Forward
    ]
);

/// The height of the bar.
const BAR: f32 = 36.;
/// How long a person waits before they are told that it takes a while.
const SLOW: Duration = Duration::from_millis(300);
/// How long the page keeps a size while an edge is drawn. It lays itself out anew for each.
const KEEPS: Duration = Duration::from_millis(50);
/// How long after a click or a key what the page opens is taken for what the person wanted.
const FOLLOWS: Duration = Duration::from_secs(1);
/// The same of what it copies, and of a list, a menu and files that it asks the person with. A page that is busy copies late, and nothing would
/// say that the clipboard has not got it.
const LATELY: Duration = Duration::from_secs(5);
/// The connection to the core may have been lost together with the page, and says so a moment later.
const SETTLES: Duration = Duration::from_millis(300);

/// What there is to know of pages without asking one of them.
#[derive(Default)]
struct Known {
    /// The core has an engine.
    offered: bool,
    /// Where each page is, by the id in its key, and where one that is about to be made begins: a key has nothing but an id. A new tab has no
    /// address.
    at: HashMap<SharedString, Option<Url>>,
}

impl Global for Known {}

/// The connection to the core is another, or gone.
pub(super) fn set_core(core: Option<&Core>, cx: &mut App) {
    static SWEPT: Once = Once::new();
    let offered = core.is_some_and(link::is_offered);
    cx.default_global::<Known>().offered = offered;
    if let Some(folders) = folders().filter(|_| offered) {
        SWEPT.call_once(|| picked::sweep(folders.picked()));
    }
}

/// The folders that this program and the engine have in common. The engine tells no path, and none that it told would be opened
/// (docs/adr/0029). The core of this computer has the same variables, so it knows the same data folder.
fn folders() -> Option<Folders> {
    mixdog_launch::crash_capture::paths::data_dir().map(|data| Folders::of_data(&data))
}

/// Whether pages can be shown here at all.
pub fn is_offered(cx: &App) -> bool {
    cx.try_global::<Known>().is_some_and(|known| known.offered)
}

pub(super) fn open(folder: &Folder, id: SharedString, core: Option<Core>, window: &mut Window, cx: &mut App) -> AnyDocument {
    AnyDocument::new(cx.new(|cx| PageDocument::new(folder.clone(), id, core, window, cx)))
}

/// Opens an empty tab, with the caret where the address goes.
pub fn new(folder: &Folder, window: &mut Window, cx: &mut App) {
    start(folder, None, window, cx);
}

fn start(folder: &Folder, url: Option<Url>, window: &mut Window, cx: &mut App) {
    static MADE: AtomicU64 = AtomicU64::new(1);
    let id = SharedString::from(format!("page-{}", MADE.fetch_add(1, Ordering::Relaxed)));
    cx.default_global::<Known>().at.insert(id.clone(), url);
    super::open(folder, Open::keep(DocumentKey::Page { id }), window, cx);
}

/// The address, if a tab here shows it.
pub fn shows(address: &str, cx: &App) -> Option<Url> {
    Url::parse(address).ok().filter(|url| is_offered(cx) && at_home(url))
}

/// Goes where a link leads: to a tab for a page of this computer, the one that shows it already if there is one, and else to the person's
/// browser. With `elsewhere` it is the browser for every link.
pub fn follow(link: &str, elsewhere: bool, window: &mut Window, cx: &mut App) {
    let (Some(url), Some(folder)) = (shows(link, cx).filter(|_| !elsewhere), super::here(cx)) else { return cx.open_url(link) };
    let known = &cx.global::<Known>().at;
    let is_it = |key: &&DocumentKey| matches!(key, DocumentKey::Page { id } if known.get(id).is_some_and(|at| at.as_ref() == Some(&url)));
    match super::open_documents(cx).iter().find(is_it).cloned() {
        Some(open) => super::open(&folder, Open::keep(open), window, cx),
        None => start(&folder, Some(url), window, cx),
    }
}

/// How it stands with the page.
#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    /// A new tab without an address.
    Blank,
    /// It is on its way, and `slow` once a person would wonder.
    Comes {
        slow: bool,
    },
    There,
    /// No program listens at its address.
    Silent,
    /// It has died, for this reason in the engine's words.
    Died(SharedString),
    NoPage(NoPage),
}

/// What is said in the line below the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    /// What was typed is no address.
    NoAddress,
    /// An address of the web, which does not open here.
    Elsewhere(Url),
    /// The person has pressed a link to it, so it is in their browser now.
    Went(Url),
    /// The page wants a tab for an address, and nobody has pressed anything.
    Wants(Url),
    /// The paste did not get to the page.
    TooLong,
    /// What was picked for the page does not fit on the disk beside what is there.
    DiskFull,
    /// A file of this name was picked and cannot be read.
    Unread(SharedString),
}

/// The last click or key of the person in the page, which is good for one thing that the page opens, and for what it copies and asks.
#[derive(Default)]
struct Hand {
    at: Option<Instant>,
    /// The page has opened something for it.
    used: bool,
}

impl Hand {
    fn acts(&mut self) {
        *self = Self { at: Some(Instant::now()), used: false };
    }

    /// The button that went down comes up. What the page has opened in between was all of it.
    fn goes_on(&mut self) {
        self.at = self.at.map(|_| Instant::now());
    }

    fn within(&self, time: Duration, now: Instant) -> bool {
        self.at.is_some_and(|at| now.saturating_duration_since(at) <= time)
    }

    fn takes(&mut self, now: Instant) -> bool {
        !std::mem::replace(&mut self.used, true) && self.within(FOLLOWS, now)
    }

    fn was_there(&self, now: Instant) -> bool {
        self.within(LATELY, now)
    }
}

/// What it means that a link has ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// The core is asked for the next one, and the engine drops a link when it gives another.
    Renewed,
    /// With the core goes its engine. The page comes back with both.
    WithTheCore,
    /// The engine or the page has crashed.
    Alone,
    NotConnected,
}

impl End {
    fn of(asks_core: bool, status: Option<&ConnectionStatus>) -> End {
        match status {
            _ if asks_core => End::Renewed,
            Some(ConnectionStatus::Reconnecting { .. }) => End::WithTheCore,
            Some(ConnectionStatus::Ready { .. }) => End::Alone,
            Some(ConnectionStatus::Closed { .. }) | None => End::NotConnected,
        }
    }
}

/// The connection to the engine.
struct Linked {
    pipe: Pipe,
    /// The largest frame that the engine paints; `None` until it takes input.
    largest: Option<(u32, u32)>,
    _hears: [Task<()>; 2],
}

pub struct PageDocument {
    id: SharedString,
    folder: Folder,
    core: Option<Core>,
    state: State,
    /// Where it is, or is to go.
    url: Option<Url>,
    /// What the engine said last of the page.
    facts: Facts,
    icon: Option<Arc<Image>>,
    link: Option<Linked>,
    /// The engine's name for the page, to find it again.
    page: Option<String>,
    /// Keeps the page at the core, and hears what becomes of it there.
    stay: Option<(Stay, Task<()>)>,
    /// The core is asked for a link. If there is one already, the engine drops it when it gives the next, and that is no crash.
    asks_core: bool,
    /// It was to be loaded, so its tab was shown.
    begun: bool,
    shown: bool,
    /// What is on the way to its next state.
    coming: Option<Task<()>>,
    /// It is being found out whether anybody answers where the person wants to go.
    asks: bool,
    slow: Option<Task<()>>,
    /// Finds out whether anybody answers where the page has gone by itself.
    checking: Option<Task<()>>,
    picture: Option<Picture>,
    /// The room for the page, and what the engine was told of it.
    room: Option<Room>,
    told: Option<Room>,
    telling: Option<Task<()>>,
    /// Where the page begins in the window.
    origin: Point<Pixels>,
    focus: FocusHandle,
    /// Whether the engine knows that the page has the keys.
    has_keys: bool,
    /// Around the dialog.
    dialog_keys: FocusHandle,
    field: Entity<InputState>,
    line: Option<Line>,
    /// The person was told once that the web opens in their browser.
    told_of_browser: bool,
    asked: Vec<Asked>,
    /// The list that the person chooses from, and the menu of the right button. There is one of the two at the most.
    list: Option<List>,
    offer: Option<Offer>,
    /// The files that the page waits for, and whether the system's dialog is open, which may be for a page that has gone.
    picking: Option<u64>,
    dialog_is_open: bool,
    /// What was picked and is on its way to the page, and what is there. It goes with the page.
    bringing: Option<files::Coming>,
    brought: Vec<picked::Brought>,
    /// A key that went down in the list. The page does not hear that it comes up.
    eaten: Option<String>,
    hand: Hand,
    cursor: CursorStyle,
    /// Where the page takes text, from its own corner on.
    caret: Option<Bounds<Pixels>>,
    /// What the input method is composing.
    composing: Option<String>,
    /// What it was composing when the page lost the keys, and the page has got.
    left: Option<String>,
    /// The buttons that went down in the page, a bit for each.
    held: u8,
    hovered: bool,
    modifiers: Modifiers,
    _hears: [Subscription; 5],
}

impl PageDocument {
    fn new(folder: Folder, id: SharedString, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> PageDocument {
        let url = cx.default_global::<Known>().at.entry(id.clone()).or_default().clone();
        let text = url.as_ref().map(|url| address::shown(url.as_str())).unwrap_or_default();
        let label = t(cx, "Address");
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(label).default_value(text));
        let focus = cx.focus_handle().tab_index(0).tab_stop(true);
        let _hears = [
            cx.subscribe_in(&field, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.typed(window, cx),
                InputEvent::Blur => this.show_address(window, cx),
                _ => {}
            }),
            cx.on_focus(&focus, window, Self::tell_keys),
            cx.on_blur(&focus, window, Self::tell_keys),
            cx.observe_window_activation(window, Self::tell_keys),
            cx.on_release({
                let id = id.clone();
                move |this: &mut Self, cx| {
                    this.has_icon(None, cx);
                    cx.default_global::<Known>().at.remove(&id);
                }
            }),
        ];
        PageDocument {
            id,
            folder,
            core,
            state: if url.is_some() { State::Comes { slow: false } } else { State::Blank },
            url,
            facts: Facts::default(),
            icon: None,
            link: None,
            page: None,
            stay: None,
            asks_core: false,
            begun: false,
            shown: false,
            coming: None,
            asks: false,
            slow: None,
            checking: None,
            picture: None,
            room: None,
            told: None,
            telling: None,
            origin: Point::default(),
            focus,
            has_keys: false,
            dialog_keys: cx.focus_handle(),
            field,
            line: None,
            told_of_browser: false,
            asked: Vec::new(),
            list: None,
            offer: None,
            picking: None,
            dialog_is_open: false,
            bringing: None,
            brought: Vec::new(),
            eaten: None,
            hand: Hand::default(),
            cursor: CursorStyle::Arrow,
            caret: None,
            composing: None,
            left: None,
            held: 0,
            hovered: false,
            modifiers: Modifiers::none(),
            _hears,
        }
    }

    fn is_there(&self) -> bool {
        self.state == State::There
    }

    fn can_try_again(&self) -> bool {
        matches!(self.state, State::Silent | State::Died(_) | State::NoPage(NoPage::Failed(_) | NoPage::NoAnswer))
    }

    fn say(&self, message: ToEngine) {
        if let Some(link) = &self.link {
            link.pipe.say(message);
        }
    }

    fn stands(&mut self, state: State, cx: &mut Context<Self>) {
        if self.state != state {
            self.state = state;
            if !self.is_there() {
                self.leave_list(cx);
            }
            cx.emit(DocumentEvent::Changed);
            cx.notify();
        }
    }

    // The address.

    /// Enter in the field.
    fn typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.field.read(cx).value();
        // Of a long address the field has the beginning, and as long as that stands there the whole is meant.
        let still = self.url.clone().filter(|url| *address::shown(url.as_str()) == *text);
        match still.map_or_else(|| address_typed(&text), Typed::Here) {
            Typed::Here(url) => {
                self.focus.focus(window, cx);
                self.go(url, window, cx);
            }
            Typed::Elsewhere(url) => self.tell(Line::Elsewhere(url), cx),
            Typed::Nothing => self.tell(Line::NoAddress, cx),
        }
    }

    fn go(&mut self, url: Url, window: &mut Window, cx: &mut Context<Self>) {
        self.line = None;
        if self.link.is_none() {
            // The page that the engine may have still is at another address.
            self.page = None;
        }
        self.is_at(url, window, cx);
        self.load(window, cx);
    }

    fn is_at(&mut self, url: Url, window: &mut Window, cx: &mut Context<Self>) {
        if self.url.as_ref() != Some(&url) {
            cx.default_global::<Known>().at.insert(self.id.clone(), Some(url.clone()));
            self.url = Some(url);
            self.show_address(window, cx);
            cx.emit(DocumentEvent::Changed);
        }
    }

    /// Puts the page's address into the field, unless somebody types there.
    fn show_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = self.url.as_ref().filter(|_| !self.field.focus_handle(cx).is_focused(window)) else { return };
        let text = address::shown(url.as_str());
        self.field.update(cx, |field, cx| {
            if *field.value() != *text {
                field.set_value(text, window, cx);
            }
        });
    }

    fn type_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
    }

    fn tell(&mut self, line: Line, cx: &mut Context<Self>) {
        self.line = Some(line);
        cx.notify();
    }

    // The page.

    /// Loads the page where it is to be: goes there, or loads it anew when it is there already. First it is found out whether anybody
    /// answers, for the engine would show a page of its own about that, and it need not be started for it.
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = self.url.clone() else { return };
        self.leaves(window, cx);
        self.begun = true;
        if self.link.is_none() {
            // It may still be asked for the page at another address.
            self.leave_core();
        }
        if !self.is_there() {
            self.comes(cx);
        }
        let asking = {
            let url = url.clone();
            cx.background_spawn(async move { address::answers(&url) })
        };
        (self.checking, self.asks) = (None, true);
        cx.emit(DocumentEvent::Changed);
        self.coming = Some(cx.spawn_in(window, async move |this, cx| {
            let answers = asking.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.asks = false;
                cx.emit(DocumentEvent::Changed);
                if answers { this.enter(&url, window, cx) } else { this.is_silent(cx) }
            });
        }));
    }

    /// It takes a moment, and a person who still waits after that is told.
    fn comes(&mut self, cx: &mut Context<Self>) {
        self.forget_picture();
        self.stands(State::Comes { slow: false }, cx);
        self.slow = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLOW).await;
            let _ = this.update(cx, |this, cx| {
                if this.state == (State::Comes { slow: false }) {
                    this.stands(State::Comes { slow: true }, cx);
                }
            });
        }));
    }

    fn is_silent(&mut self, cx: &mut Context<Self>) {
        self.stands(State::Silent, cx);
    }

    /// The page that the engine has still, while nobody answers where the person wanted to go from there.
    fn behind(&self) -> Option<Url> {
        let url = Url::parse(&self.facts.url).ok().filter(|_| self.link.is_some() && self.state == State::Silent)?;
        (self.url.as_ref() != Some(&url) && at_home(&url)).then_some(url)
    }

    /// Somebody answers there: the page goes, or the core is asked for one.
    fn enter(&mut self, url: &Url, window: &mut Window, cx: &mut Context<Self>) {
        if self.link.is_none() {
            return self.ask_core(url.to_string(), window, cx);
        }
        let again = self.facts.url == url.as_str();
        self.say(if again { ToEngine::Reload } else { ToEngine::Navigate { url: url.to_string() } });
        // The engine says so too, once it gets to it. A page that keeps it busy may hold that up for long.
        self.facts.loading = true;
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    /// Has the core give a page, and keep it as this desktop's from then on.
    fn ask_core(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_core();
        let Some(core) = &self.core else { return self.has_no_page(NoPage::NotConnected, cx) };
        let (stay, mut told) = Stay::begin(core, Wanted { url, engine: BrowserSurfaceEngine::Here, page_id: self.page.clone() });
        let hears = cx.spawn_in(window, async move |this, cx| {
            while let Some(told) = told.recv().await {
                if this.update_in(cx, |this, window, cx| this.hear_core(told, window, cx)).is_err() {
                    return;
                }
            }
        });
        self.stay = Some((stay, hears));
    }

    /// The core is asked no more, and the page is no longer this desktop's for it.
    fn leave_core(&mut self) {
        (self.stay, self.asks_core) = (None, false);
    }

    fn hear_core(&mut self, told: Told, window: &mut Window, cx: &mut Context<Self>) {
        match told {
            // The person is not to wait for nothing in particular. A page that is there does not need the core.
            Told::Waits => self.has_no_page(NoPage::NotConnected, cx),
            Told::Asks => {
                self.asks_core = true;
                if self.link.is_none() && !matches!(self.state, State::Comes { .. }) {
                    self.comes(cx);
                }
            }
            Told::Given(way) => self.attached(way, window, cx),
            Told::Refused(why) => {
                if let NoPage::Failed(words) = &why {
                    log::warn!("there is no page: {words}");
                }
                self.has_no_page(why, cx);
            }
        }
    }

    /// The core gives none. One that has a link stays as long as that lives.
    fn has_no_page(&mut self, why: NoPage, cx: &mut Context<Self>) {
        self.asks_core = false;
        if self.link.is_none() {
            self.forget_picture();
            self.stands(State::NoPage(why), cx);
        }
    }

    fn attached(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        self.asks_core = false;
        if self.link.is_some() && self.page.as_ref() == Some(&way.page_id) {
            // The engine has given up what was open, and tells of its questions once more.
            self.forget_open(window, cx);
        } else if self.link.is_some() {
            // It did not know the page any more, and this is another one.
            self.forget_page(window, cx);
            self.comes(cx);
        }
        let opened = folders().ok_or_else(|| "nobody knows where Coy's folder is".to_owned());
        let opened = opened.and_then(|folders| Pipe::open(&way, folders.frames()).map_err(|error| error.to_string()));
        let (pipe, mut incoming, mut news) = match opened {
            Ok(opened) => opened,
            Err(why) => {
                self.link = None;
                self.leave_core();
                log::warn!("there is no page: {why}");
                return self.has_no_page(NoPage::Failed(why.into()), cx);
            }
        };
        let hears = [
            cx.spawn_in(window, async move |this, cx| {
                while let Some(message) = poll_fn(|cx| Pin::new(&mut incoming).poll_next(cx)).await {
                    if this.update_in(cx, |this, window, cx| this.hear(message, window, cx)).is_err() {
                        return;
                    }
                }
                let why = incoming.end().map(ToString::to_string).unwrap_or_default();
                cx.background_executor().timer(SETTLES).await;
                let _ = this.update_in(cx, |this, window, cx| this.lost(why, window, cx));
            }),
            cx.spawn(async move |this, cx| {
                while let Some(news) = news.recv().await {
                    if this.update(cx, |this, cx| this.hear_pipe(news, cx)).is_err() {
                        return;
                    }
                }
            }),
        ];
        (self.page, self.told, self.telling) = (Some(way.page_id), None, None);
        self.link = Some(Linked { pipe, largest: None, _hears: hears });
    }

    fn hear_pipe(&mut self, news: link::News, cx: &mut Context<Self>) {
        match news {
            link::News::Picture => {
                if matches!(self.state, State::Comes { .. }) {
                    self.stands(State::There, cx);
                }
                cx.notify();
            }
            link::News::NoFrames(why) => {
                log::warn!("the frames of a page cannot be read: {why}");
                self.dies(why, cx);
            }
            link::News::TooLong => self.tell(Line::TooLong, cx),
        }
    }

    fn hear(&mut self, message: ToDesktop, window: &mut Window, cx: &mut Context<Self>) {
        match message {
            ToDesktop::Ready { frames, max_width, max_height, .. } => {
                let Some(link) = &mut self.link else { return };
                link.largest = Some((max_width, max_height));
                link.pipe.order(Order::Frames(frames));
                self.has_keys = false;
                self.tell_shown();
                self.tell_room(cx);
                self.tell_keys(window, cx);
            }
            ToDesktop::Facts(facts) => self.learn(facts, window, cx),
            ToDesktop::Cursor { kind } => {
                self.cursor = input::cursor(&kind);
                cx.notify();
            }
            ToDesktop::Caret { x, y, width, height } => self.take_text_at(Some(Bounds::new(point(px(x), px(y)), size(px(width), px(height)))), window, cx),
            ToDesktop::CaretGone => self.take_text_at(None, window, cx),
            // Both ends judge an address, so that neither has to be believed.
            ToDesktop::Open { url } => {
                let Some(url) = Url::parse(&url).ok().filter(at_home) else { return };
                if self.hand.takes(Instant::now()) { start(&self.folder, Some(url), window, cx) } else { self.tell(Line::Wants(url), cx) }
            }
            ToDesktop::Elsewhere { url } => {
                let Some(url) = Url::parse(&url).ok().filter(|url| place(url) == Place::Elsewhere) else { return };
                if !self.hand.takes(Instant::now()) {
                    return self.tell(Line::Elsewhere(url), cx);
                }
                cx.open_url(url.as_str());
                if !std::mem::replace(&mut self.told_of_browser, true) {
                    self.tell(Line::Went(url), cx);
                }
            }
            // A page gets at the clipboard while somebody does something in it, and not at any time: what is pasted next may be a command.
            ToDesktop::Copied { text } => {
                if self.has_keys && self.hand.was_there(Instant::now()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            ToDesktop::Dialog(dialog) => {
                self.ask(dialog, window, cx);
                cx.emit(DocumentEvent::Changed);
            }
            ToDesktop::DialogGone { id } => {
                self.done_asking(id, window, cx);
                self.close_list(Some(id), cx);
                self.close_menu(Some(id), window, cx);
                self.forget_picking(Some(id));
            }
            ToDesktop::Choice(choice) => self.open_list(choice, window, cx),
            ToDesktop::Files(files) => self.pick_files(files, window, cx),
            ToDesktop::Menu(menu) => self.open_menu(menu, window, cx),
            ToDesktop::Failed { why, .. } => {
                self.leaves(window, cx);
                self.dies(why, cx);
            }
            ToDesktop::Unknown => {}
        }
    }

    /// What is known of the page now.
    fn learn(&mut self, facts: Facts, window: &mut Window, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.facts, facts);
        if before.icon != self.facts.icon {
            self.has_icon(self.facts.icon.as_deref().and_then(picture_of), cx);
        }
        let moved = before.url != self.facts.url;
        if let Some((stay, _)) = self.stay.as_ref().filter(|_| moved) {
            stay.is_at(&self.facts.url);
        }
        // It may come to rest where it was, and not where the person sent it: that led to the web, or was given up. Where nobody answers it was
        // never sent, and the page before that one may do what it likes.
        let rests = before.loading && !self.facts.loading && matches!(self.state, State::There | State::Comes { .. });
        if (moved || rests)
            && let Some(url) = Url::parse(&self.facts.url).ok().filter(at_home)
        {
            // What it wanted at the last one. But to the empty page it goes when it was led to the web and has nowhere to go back to, and then
            // the line is all that says so.
            if moved && url.scheme() != "about" {
                self.line = self.line.take().filter(|line| !matches!(line, Line::Elsewhere(_) | Line::Went(_) | Line::Wants(_)));
            }
            self.is_at(url, window, cx);
        }
        // It loads by itself, by a link or a script or because it goes back. The engine does not say when nobody answers. Where the person
        // has sent it, that is known already.
        if self.facts.loading && (moved || !before.loading) && self.url.as_ref().is_some_and(|url| url.as_str() == self.facts.url) {
            self.check(cx);
        }
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    /// GPUI keeps what it has made of a picture until it is told that nobody shows it, and a page may have a new icon many times a second.
    fn has_icon(&mut self, icon: Option<Arc<Image>>, cx: &mut App) {
        if let Some(icon) = &icon {
            icon.claim_asset(cx);
        }
        if let Some(before) = std::mem::replace(&mut self.icon, icon) {
            before.release_asset(cx);
        }
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        let Some(url) = Url::parse(&self.facts.url).ok().filter(at_home) else { return };
        let asking = cx.background_spawn(async move { address::answers(&url) });
        self.checking = Some(cx.spawn(async move |this, cx| {
            let answers = asking.await;
            let _ = this.update(cx, |this, cx| match (answers, &this.state) {
                (false, State::There | State::Comes { .. }) => this.is_silent(cx),
                (true, State::Silent) => this.stands(State::There, cx),
                _ => {}
            });
        }));
    }

    fn take_text_at(&mut self, caret: Option<Bounds<Pixels>>, window: &mut Window, cx: &mut Context<Self>) {
        self.caret = caret;
        if self.focus.is_focused(window) {
            // The window of the input method goes along.
            window.invalidate_character_coordinates();
        }
        cx.notify();
    }

    fn dies(&mut self, why: String, cx: &mut Context<Self>) {
        self.forget_picture();
        self.stands(State::Died(why.into()), cx);
    }

    /// The link has ended: the engine is gone, and the page with it, unless another link is on its way.
    fn lost(&mut self, why: String, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_page(window, cx);
        let end = End::of(self.asks_core, self.core.as_ref().map(|core| core.client.status()).as_ref());
        if end == End::Renewed {
            return self.comes(cx);
        }
        self.leave_core();
        match end {
            End::WithTheCore => self.load(window, cx),
            End::Alone => self.dies(why, cx),
            _ => self.has_no_page(NoPage::NotConnected, cx),
        }
    }

    fn forget_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.link, self.caret, self.composing, self.held) = (None, None, None, 0);
        self.cursor = CursorStyle::Arrow;
        self.facts = Facts::default();
        self.has_icon(None, cx);
        self.forget_open(window, cx);
        self.brought.clear();
    }

    /// What the page has asked and what is open for it goes, and the engine hears nothing of it.
    fn forget_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(id) = self.asked.first().map(Asked::id) {
            self.done_asking(id, window, cx);
        }
        self.close_list(None, cx);
        self.close_menu(None, window, cx);
        self.forget_picking(None);
    }

    // What the engine is told.

    fn tell_shown(&self) {
        if let Some(link) = &self.link {
            link.pipe.say(ToEngine::Visible { on: self.shown });
            link.pipe.order(Order::Shown(self.shown));
        }
    }

    /// Tells the engine how much room there is: at once, and then no sooner than it has kept the last size for a while.
    fn tell_room(&mut self, cx: &mut Context<Self>) {
        let Some((link, largest)) = self.link.as_ref().and_then(|link| Some((link, link.largest?))) else { return };
        let room = self.room.map(|room| room.within(largest));
        if self.telling.is_some() || room == self.told {
            return;
        }
        if let Some(room) = room {
            link.pipe.order(Order::Put(room.event()));
        }
        self.told = room;
        self.telling = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(KEEPS).await;
            let _ = this.update(cx, |this, cx| {
                this.telling = None;
                this.tell_room(cx);
            });
        }));
    }

    /// Whether the keys are the page's, or those of what it has opened.
    fn keys_are_here(&self, window: &Window) -> bool {
        self.focus.is_focused(window) || self.menu_has_keys(window)
    }

    /// Whether the person looks at the page and has just done something in it. What it asks them with comes of that and of nothing else.
    fn is_theirs(&self, window: &Window) -> bool {
        self.shown && self.is_there() && self.asked.is_empty() && self.has_keys && self.keys_are_here(window) && self.hand.was_there(Instant::now())
    }

    /// The person turns to something else than the list or the menu.
    fn leave_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_list(cx);
        if self.offer.is_some() {
            self.leave_menu(window, cx);
        }
    }

    fn tell_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.has_the_keys(window.is_window_active() && self.keys_are_here(window), window, cx);
    }

    fn has_the_keys(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.link.is_some() && std::mem::replace(&mut self.has_keys, on) != on {
            if on {
                self.left = None;
            } else {
                // Before the engine hears of it, for then it takes the list back itself.
                self.leave_open(window, cx);
                self.let_go();
            }
            self.say(ToEngine::Focus { on });
            cx.notify();
        }
    }

    fn can_go_back(&self) -> bool {
        self.facts.back || self.behind().is_some()
    }

    fn travel(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(url) = self.behind().filter(|_| back) {
            self.is_at(url, window, cx);
            self.stands(State::There, cx);
            // It may have asked something meanwhile.
            if self.focus.is_focused(window) {
                self.focus_handle(cx).focus(window, cx);
            }
            return;
        }
        let can = if back { self.facts.back } else { self.facts.forward };
        if can {
            self.leaves(window, cx);
            self.say(if back { ToEngine::Back } else { ToEngine::Forward });
            // The engine may have that page still, and shows it though nobody answers any more. If it has to load it, that is found out then.
            if self.state == State::Silent {
                self.stands(State::There, cx);
            }
        }
    }

    // The picture.

    /// Takes the newest frame if there is one, and gives back the one that it replaces.
    fn take_picture(&mut self) -> Option<Arc<RenderImage>> {
        let picture = self.link.as_ref()?.pipe.picture()?;
        self.picture.replace(picture).map(|before| before.image)
    }

    /// What was seen is not seen any more. The window takes back the room that a frame has when it draws the next time without it.
    fn forget_picture(&mut self) {
        self.picture = None;
        if let Some(link) = &self.link {
            drop(link.pipe.picture());
        }
    }

    // How it is drawn.

    fn bar(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let button = |id: &'static str, icon: Icon, label: &str, enabled: bool, act: fn(&mut Self, &mut Window, &mut Context<Self>), cx: &mut Context<Self>| {
            if !enabled {
                let faint = div().size(px(28.)).flex_none().flex().items_center().justify_center().text_color(app.icon_muted).opacity(0.4);
                return faint.child(icon.size(px(16.))).into_any_element();
            }
            let button = band_button(id, icon, super::with_keys(t(cx, label), label), app);
            button.on_click(cx.listener(move |this, _, window, cx| act(this, window, cx))).into_any_element()
        };
        let known = self.url.is_some();
        let loads = self.facts.loading && self.link.is_some() && matches!(self.state, State::There | State::Comes { .. });
        // Each has a name of its own, or the one that the pointer rests on would keep the words of the other.
        let load = if loads {
            button("stop", Icon::new(IconName::Close), "Stop loading", true, |this, _, _| this.say(ToEngine::Stop), cx)
        } else {
            button("reload", Icon::new(gpui_kit::assets::IconName::RotateCw), "Reload", known, Self::load, cx)
        };
        let browser = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(url) = &this.url {
                cx.open_url(url.as_str());
            }
        };
        let field = div()
            .id("address")
            .flex_1()
            .min_w(px(80.))
            .h(px(28.))
            .mx(px(4.))
            .rounded(app.radius_md)
            .bg(app.bg_base)
            .border_1()
            .border_color(app.border_muted)
            // The first click takes the whole address, and the next one a place in it.
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                if event.button == MouseButton::Left && !this.field.focus_handle(cx).is_focused(window) {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.type_address(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                // From a new tab there is nowhere to go back to.
                if this.url.is_some() {
                    this.line = this.line.take().filter(|line| !matches!(line, Line::NoAddress | Line::Elsewhere(_)));
                    this.focus_handle(cx).focus(window, cx);
                    cx.notify();
                }
            }))
            .child(Input::new(&self.field).aria_label(t(cx, "Address")).appearance(false).bordered(false).h(px(26.)).text_size(app.font_ui));
        h_flex()
            .h(px(BAR))
            .w_full()
            .flex_none()
            .px(px(8.))
            .gap(px(2.))
            .child(button("back", Icon::new(IconName::ArrowLeft), "Back", self.can_go_back(), |this, window, cx| this.travel(true, window, cx), cx))
            .child(button("forward", Icon::new(IconName::ArrowRight), "Forward", self.facts.forward, |this, window, cx| this.travel(false, window, cx), cx))
            .child(load)
            .child(field)
            .child(button("browser", Icon::new(IconName::ExternalLink), "Open in browser", known, browser, cx))
    }

    /// What a person has to know, with what can be done about it.
    fn below_the_bar(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line = self.line.as_ref()?;
        let words = match line {
            Line::NoAddress => t(cx, HINT),
            Line::Elsewhere(_) => t(cx, "Only pages of this computer open here."),
            Line::Went(_) => t(cx, "Only pages of this computer open here, so this one opened in your browser."),
            Line::Wants(_) => t(cx, "The page wants to open another one."),
            Line::TooLong => t(cx, "This text is too long to be pasted into a page."),
            Line::DiskFull => t(cx, "The disk is full, or your share of it is used up. Free some space, then try again."),
            Line::Unread(name) => t_with(cx, "{{name}}: could not read file.", &[("name", Arg::Str(name))]),
        };
        let (Line::Elsewhere(url) | Line::Went(url) | Line::Wants(url)) = line else { return Some(self.note(words, None, None, app, cx)) };
        let label = match line {
            Line::Elsewhere(_) => Some("Open in browser"),
            Line::Wants(_) => Some("Open"),
            _ => None,
        };
        let button = label.map(|label| {
            let url = url.clone();
            let button = widgets::button("follow", t(cx, label), Look::Plain, true, app);
            button.on_click(cx.listener(move |this, _, window, cx| {
                this.put_away(window, cx);
                if at_home(&url) { start(&this.folder, Some(url.clone()), window, cx) } else { cx.open_url(url.as_str()) }
            }))
        });
        Some(self.note(words, Some(address::shown(url.as_str()).into()), button.map(IntoElement::into_any_element), app, cx))
    }

    fn note(&self, words: SharedString, about: Option<SharedString>, button: Option<AnyElement>, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let cross = reachable(small_button("put-away", IconName::Close, t(cx, "Close"), true, app), app);
        h_flex()
            .w_full()
            .flex_none()
            .gap(px(8.))
            .pl(px(12.))
            .pr(px(8.))
            .py(px(6.))
            .bg(app.surface_plate)
            .text_size(app.font_meta)
            .line_height(app.line_meta)
            .text_color(app.text)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(words)
                    .children(about.map(|about| div().id("about").w_full().truncate().text_color(app.text_muted).child(about.clone()).tooltip(says(about)))),
            )
            .children(button)
            .child(cross.on_click(cx.listener(|this, _, window, cx| this.put_away(window, cx))))
            .into_any_element()
    }

    /// The list or the menu, with all of the page behind it. A press beside it is for that alone, and goes no further but with the right button,
    /// which wants the menu of another place.
    fn open(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.list.is_none() && self.offer.is_none() {
            return None;
        }
        let around = div()
            .id("around")
            .absolute()
            .inset_0()
            .occlude()
            .on_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                window.prevent_default();
                this.leave_open(window, cx);
                if event.button != MouseButton::Left {
                    this.pressed(event, window, cx);
                }
            }))
            // A press elsewhere in the window goes on to where it was meant for.
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.leave_list(cx)))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                this.leave_open(window, cx);
                this.scrolled(event, window, cx);
            }));
        Some(around.children(self.list(app, cx)).children(self.menu()).into_any_element())
    }

    fn put_away(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.line = None;
        // What was pressed goes away with the line, and its keys with it.
        if !self.field.focus_handle(cx).is_focused(window) {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    /// What stands in the place of a page that cannot be seen.
    fn instead(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let again = |label: &str, cx: &mut Context<Self>| {
            let button = widgets::button("again", t(cx, label), Look::Plain, true, app).on_click(cx.listener(|this, _, window, cx| {
                // The button goes with what it was for.
                this.focus.focus(window, cx);
                this.load(window, cx);
            }));
            button.into_any_element()
        };
        let (words, why, button) = match &self.state {
            State::There | State::Comes { .. } => return None,
            State::Blank => (t(cx, HINT), None, None),
            State::Silent => {
                let host = self.url.as_ref().and_then(|url| address::host(url.as_str())).unwrap_or_default();
                (t_with(cx, "Nothing answers at {{address}}", &[("address", Arg::Str(&host))]), None, Some(again("Try again", cx)))
            }
            State::Died(why) => (t(cx, "The page has crashed."), Some(why.clone()), Some(again("Reload", cx))),
            State::NoPage(NoPage::NotConnected) => (t(cx, "Not connected"), None, None),
            State::NoPage(NoPage::NotInstalled) => (t(cx, "Coy was installed without the part that shows pages."), None, None),
            State::NoPage(NoPage::Failed(why)) => (t(cx, "The part of Coy that shows pages did not start."), Some(why.clone()), Some(again("Try again", cx))),
            State::NoPage(NoPage::NoAnswer) => (t(cx, "The part of Coy that shows pages did not answer."), None, Some(again("Try again", cx))),
        };
        let words = div().id("words").max_w_full().text_center().child(words);
        let words = words.when_some(why.filter(|why| !why.is_empty()), |words, why| words.tooltip(says(why)));
        let column = v_flex().size_full().items_center().justify_center().gap(px(12.)).p(px(24.)).pb(px(24. + BAR));
        let column = column.text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_muted);
        Some(column.child(words.max_w(px(420.))).children(button).into_any_element())
    }
}

/// What stands where there is no address yet, and is said of a text that is none.
const HINT: &str = "Type the address of a page that runs on this computer, such as localhost:3000.";

fn says(words: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| Tooltip::new(words.clone()).build(window, cx)
}

/// The picture in a `data:` address, which the engine makes a PNG of whatever the page had.
fn picture_of(address: &str) -> Option<Arc<Image>> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(address.strip_prefix("data:image/png;base64,")?).ok()?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
}

/// A title may have line breaks and be long; the tab cuts it.
fn one_line(title: &str) -> SharedString {
    title.split_whitespace().collect::<Vec<_>>().join(" ").into()
}

impl EventEmitter<DocumentEvent> for PageDocument {}

impl Focusable for PageDocument {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.asking() {
            Some(asked) => asked.keys(cx),
            None if self.state == State::Blank => self.field.focus_handle(cx),
            None => self.focus.clone(),
        }
    }
}

impl Document for PageDocument {
    fn title(&self, cx: &App) -> SharedString {
        let title = one_line(&self.facts.title);
        // A page that did not come has no title, and the one before it is not meant.
        if self.is_there() && !title.is_empty() {
            return title;
        }
        self.url.as_ref().and_then(|url| address::host(url.as_str())).map_or_else(|| t(cx, "New page"), SharedString::from)
    }

    fn icon(&self, _: &App) -> Icon {
        Icon::new(IconName::Globe)
    }

    fn sign(&self, cx: &App) -> Option<AnyElement> {
        let loads = self.asks || self.bringing.is_some() || matches!(self.state, State::Comes { .. }) || self.facts.loading && self.is_there();
        let loads = self.shown && loads;
        if loads {
            return Some(WorkingMark::new(AppTheme::global(cx).text_muted).with_size(Size::Size(px(15.))).into_any_element());
        }
        let icon = self.icon.clone().filter(|_| self.is_there())?;
        Some(img(icon).size(px(15.)).flex_none().rounded(px(2.)).into_any_element())
    }

    fn tooltip(&self, _: &App) -> Option<SharedString> {
        self.url.as_ref().map(|url| address::shown(url.as_str()).into())
    }

    fn mark(&self, _: &App) -> Option<Mark> {
        // A script waits for the person.
        (!self.shown && self.asking().is_some()).then_some(Mark::News)
    }

    fn closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.say(ToEngine::Close);
        (self.coming, self.checking, self.link) = (None, None, None);
        self.leave_core();
        self.forget_picking(None);
        self.brought.clear();
        if let Some(picture) = self.picture.take() {
            cx.drop_image(picture.image, Some(window));
        }
    }

    fn shown(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = shown;
        if !shown {
            self.leave_open(window, cx);
        }
        self.tell_shown();
        if shown && !self.begun {
            self.load(window, cx);
        }
        cx.emit(DocumentEvent::Changed);
    }

    fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        self.leave_core();
        match (&self.core, &self.link) {
            _ if !self.begun => {}
            (Some(_), None) => self.load(window, cx),
            // The new connection knows nothing of the page yet.
            (Some(_), Some(_)) => {
                let told = Some(&self.facts.url).filter(|url| !url.is_empty()).cloned();
                self.ask_core(told.or_else(|| self.url.as_ref().map(Url::to_string)).unwrap_or_default(), window, cx);
            }
            (None, None) => {
                (self.coming, self.asks) = (None, false);
                self.has_no_page(NoPage::NotConnected, cx);
            }
            // A page that is there does not need the core.
            (None, Some(_)) => {}
        }
    }
}

impl Render for PageDocument {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let slow = (self.state == State::Comes { slow: true }).then(|| {
            let words = h_flex().gap(px(8.)).text_size(app.font_ui).text_color(app.text_muted);
            let words = words.child(WorkingMark::new(app.text_muted)).child(t(cx, "Loading page"));
            h_flex().absolute().inset_0().justify_center().pb(px(BAR)).child(words)
        });
        let instead = self.instead(&app, cx);
        let open = self.open(&app, cx);
        let face = div()
            .id("face")
            .relative()
            .size_full()
            .track_focus(&self.focus)
            // Only a page that is there has a use for every key.
            .when(self.is_there(), |face| face.key_context(keys::PAGE_FACE))
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, window, _| this.modifiers_changed(event.modifiers, window)))
            .map(|face| match instead {
                Some(instead) => face.child(instead),
                None => face.child(Sheet(cx.entity())).children(open),
            });
        v_flex()
            .id("page")
            .size_full()
            .bg(app.sheet)
            .on_action(cx.listener(|this, _: &ToAddress, window, cx| this.type_address(window, cx)))
            .on_action(cx.listener(|this, _: &Reload, window, cx| this.load(window, cx)))
            .on_action(cx.listener(|this, _: &Back, window, cx| this.travel(true, window, cx)))
            .on_action(cx.listener(|this, _: &Forward, window, cx| this.travel(false, window, cx)))
            .child(self.bar(&app, cx))
            .children(self.below_the_bar(&app, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .border_t_1()
                    .border_color(app.border_muted)
                    .child(face)
                    .children(slow)
                    .children(self.dialog(&app, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_click_is_good_for_one_thing_and_for_a_second() {
        let mut hand = Hand::default();
        let now = Instant::now;
        assert!(!hand.takes(now()), "nobody has pressed anything");
        hand.acts();
        assert!(hand.takes(now()) && !hand.takes(now()), "the page tries twice");
        hand.acts();
        assert!(!hand.takes(now() + FOLLOWS + Duration::from_millis(1)), "it comes too late");
        // The page has opened something when the button went down, and tries again when it comes up.
        hand.acts();
        assert!(hand.takes(now()));
        hand.goes_on();
        assert!(!hand.takes(now()));
        hand.acts();
        hand.goes_on();
        assert!(hand.takes(now()));
    }

    #[test]
    fn a_page_copies_only_for_somebody() {
        let mut hand = Hand::default();
        assert!(!hand.was_there(Instant::now()), "nobody has pressed anything");
        hand.acts();
        assert!(hand.takes(Instant::now()) && hand.was_there(Instant::now()), "what it has opened does not count");
        assert!(hand.was_there(Instant::now() + FOLLOWS * 2), "it was busy");
        assert!(!hand.was_there(Instant::now() + LATELY * 2), "that was for something else");
    }

    #[test]
    fn a_link_that_the_engine_drops_for_the_next_one_is_no_crash() {
        let (ready, lost) = (ConnectionStatus::Ready { server_instance_id: "core".into() }, ConnectionStatus::Reconnecting { attempt: 0 });
        assert_eq!((End::of(true, Some(&ready)), End::of(false, Some(&ready))), (End::Renewed, End::Alone));
        assert_eq!((End::of(false, Some(&lost)), End::of(false, None)), (End::WithTheCore, End::NotConnected));
    }

    #[test]
    fn a_title_is_one_line() {
        assert_eq!(one_line("  Shop \n\t – 장바구니 "), "Shop – 장바구니");
        assert_eq!(one_line(" \n"), "");
    }

    #[test]
    fn an_icon_is_a_picture_and_nothing_else() {
        assert!(picture_of("data:image/png;base64,iVBORw0KGgo=").is_some());
        for other in ["data:image/svg+xml;base64,PHN2Zz4=", "data:image/png;base64,***", "http://localhost/favicon.png"] {
            assert!(picture_of(other).is_none(), "{other}");
        }
    }
}
