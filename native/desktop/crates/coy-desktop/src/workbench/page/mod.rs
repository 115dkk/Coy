//! A page as a document: what the agent is building on this computer, beside the conversation, and the web, unless
//! the person has switched that off ([`leads::web_is_open`]). Then an address elsewhere goes to their own browser (docs/adr/0009).
//!
//! The page is painted by the engine, a program of its own. The core gives a page and starts the engine for it; after that this document
//! speaks to the engine directly.
//!
//! **There are three engines, and a tab has a page of one of them** (docs/adr/0030, 0040): one shows pages of this computer, and two the web, the
//! standard one and Gecko. When the tab goes from one to another it lets go of the page that it has, and asks the core for one of the other engine.
//!
//! - `link.rs` asks the core for the page and has the thread that carries frames, input and words.
//! - `sheet.rs` is the page as an element, `input.rs` what a person does in it, `dialog.rs` what a script of it asks.
//! - `bars.rs` has the scroll bars over it, `zoom.rs` the size that it is shown at.
//! - `choice.rs` is the list of a `<select>`, `files.rs` the files that a page wants, `menu.rs` the menu of the right button.
//! - `picked.rs` brings files to where the engine can read them.
//! - `address.rs` reads and writes addresses, and finds out whether anybody answers at one. `field.rs` is the field that has them.
//! - `leads.rs` says whose an address is, and what becomes of one that a page's own engine does not show. `engines.rs` says which of the two that
//!   show the web has a site. `stations.rs` has the way back over a change of engines, `known.rs` the sites that do not work here.
//! - `agents.rs` knows the pages that agents have open, and `agent_tab.rs` has what is different about a tab with one of them (docs/adr/0055).
//! - `share.rs` has a tab of the person that they share with a conversation.
//! - `gecko.rs` knows how it stands with the Gecko engine, which is downloaded when somebody first wants it, and `turn.rs` asks for that and has
//!   the button for the other engine. `missing.rs` has the words for a page that could not be loaded.
//!
//! **A page is loaded when its tab is first shown**, and goes on while it is hidden: what was filled in is still there. Nothing is painted or
//! asked for meanwhile.

mod address;
mod agent_tab;
pub mod agents;
mod bars;
mod choice;
mod dialog;
pub mod engines;
mod field;
mod files;
pub mod gecko;
mod input;
mod known;
mod leads;
mod link;
mod menu;
mod missing;
mod picked;
pub(crate) mod share;
mod sheet;
mod stations;
pub mod turn;
mod zoom;

use std::collections::HashMap;
use std::future::poll_fn;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use base64::Engine as _;
use coy_i18n::Arg;
use coy_page_link::{Facts, Folders, Missing, Shows, ToDesktop, ToEngine, Typed, address_typed, at_home};
use futures_core::Stream;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::{ConnectionStatus, ProtocolClient};
use url::Url;

use super::document::{AnyDocument, Document, DocumentEvent, DocumentKey, Mark, Open};
use super::folder::Folder;
use super::keys;
use super::side::{band_button, reachable, small_button};
use crate::connection::Core;
use crate::fonts::{LargerText, SmallerText, UsualText};
use crate::prefs::Prefs;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::working_mark::WorkingMark;
pub use address::{in_code, in_output};
use agents::Agents;
use bars::{Bars, Shade};
use choice::List;
use dialog::Asked;
use engines::side_of;
use gecko::Gecko;
use known::{Lacks, Site};
pub use leads::open_the_web;
use leads::{Changes, Hand, Leads, engine_of, web_is_open};
use link::{Engine, NoPage, Order, Picture, Pipe, Stay, Told, Wanted, Way};
use menu::Offer;
use sheet::{Room, Sheet};
use stations::Stations;
use turn::in_its_place;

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
/// How long after the wish to throw away what pages have stored the end of an engine comes of that.
const CLEARS: Duration = Duration::from_secs(15);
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
    /// When the person had what pages have stored thrown away.
    clears: Option<Instant>,
}

impl Global for Known {}

/// What pages have stored is about to be thrown away, and the engines end for it. Pages that lose theirs now are loaded anew.
pub fn data_is_cleared(cx: &mut App) {
    cx.default_global::<Known>().clears = Some(Instant::now());
}

/// The connection to the core is another, or gone.
pub(super) fn set_core(core: Option<&Core>, cx: &mut App) {
    static SWEPT: Once = Once::new();
    let offered = core.is_some_and(link::is_offered);
    cx.default_global::<Known>().offered = offered;
    if offered {
        let engines = [Engine::Here, Engine::Web, Engine::Gecko, Engine::Agent, Engine::AgentGecko];
        SWEPT.call_once(|| engines.into_iter().filter_map(folders).for_each(|folders| picked::sweep(folders.picked())));
    }
}

/// The folders that this program and an engine have in common. The engine tells no path, and none that it told would be opened
/// (docs/adr/0029). The core of this computer has the same variables, so it knows the same data folder.
fn folders(engine: Engine) -> Option<Folders> {
    folders_in(&mixdog_launch::crash_capture::paths::data_dir()?, engine)
}

fn folders_in(data: &Path, engine: Engine) -> Option<Folders> {
    match engine {
        // As the core lays them out, beside the profile that it names to the program.
        Engine::Gecko => Folders::beside(&data.join("engine").join("gecko").join("profile")),
        Engine::Agent => Folders::beside(&data.join("engine").join("agent").join("profile")),
        Engine::AgentGecko => Folders::beside(&data.join("engine").join("agent-gecko").join("profile")),
        Engine::Here | Engine::Web => Some(Folders::of(data, side_of(engine))),
    }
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
    let key = key(url, cx);
    super::open(folder, Open::keep(key), window, cx);
}

fn key(url: Option<Url>, cx: &mut App) -> DocumentKey {
    static MADE: AtomicU64 = AtomicU64::new(1);
    let id = SharedString::from(format!("page-{}", MADE.fetch_add(1, Ordering::Relaxed)));
    cx.default_global::<Known>().at.insert(id.clone(), url);
    DocumentKey::Page { id }
}

/// Where a tab is, to come back to it when Coy starts again. A page of an agent comes back by its agent or not at all.
pub(super) fn address_of<'a>(id: &SharedString, cx: &'a App) -> Option<&'a Url> {
    if agents::tab_of(id).is_some() {
        return None;
    }
    cx.try_global::<Known>()?.at.get(id)?.as_ref()
}

pub(super) fn back_at(address: &str, cx: &mut App) -> Option<DocumentKey> {
    let url = Url::parse(address).ok().filter(|url| engine_of(url, web_is_open()).is_some())?;
    Some(key(Some(url), cx))
}

/// The address, if a link to it opens in a tab here. One to the web goes to the person's browser, where they are signed in.
pub fn shows(address: &str, cx: &App) -> Option<Url> {
    Url::parse(address).ok().filter(|url| is_offered(cx) && at_home(url))
}

/// The address, if it is one of the web and a tab can show it for whoever wants that.
pub fn shows_web(address: &str, cx: &App) -> Option<Url> {
    Url::parse(address).ok().filter(|url| is_offered(cx) && engine_of(url, web_is_open()) == Some(Shows::Web))
}

/// Goes where a link leads: to a tab for a page of this computer, and else to the person's browser. With `elsewhere` it is the browser for
/// every link.
pub fn follow(link: &str, elsewhere: bool, window: &mut Window, cx: &mut App) {
    match shows(link, cx).filter(|_| !elsewhere) {
        Some(url) => open_tab(url, window, cx),
        None => cx.open_url(link),
    }
}

/// Goes to the tab that shows the address already, or to a new one.
pub fn open_tab(url: Url, window: &mut Window, cx: &mut App) {
    let Some(folder) = super::here(cx) else { return cx.open_url(url.as_str()) };
    let known = &cx.global::<Known>().at;
    // That an agent looks at the page already is no reason to look at it with them.
    let theirs = |key: &DocumentKey| !agents::is_agents(key);
    let is_it = |key: &&DocumentKey| theirs(key) && matches!(key, DocumentKey::Page { id } if known.get(id).is_some_and(|at| at.as_ref() == Some(&url)));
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
    /// It is of a site that does not work here, so it is not loaded.
    Unfit(Site),
    /// The engine could not load it.
    Missing(Missing),
    /// It has died, for this reason in the engine's words.
    Died(SharedString),
    NoPage(NoPage),
}

/// What is said in the line below the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    /// What was typed is no address.
    NoAddress,
    /// An address that does not open here.
    Elsewhere(Url),
    /// The person has pressed a link to it, so it is in their browser now.
    Went(Url),
    /// The page wants a tab for an address, and nobody has pressed anything.
    Wants(Url),
    /// The page of the web wants to go to this computer, and nobody has pressed anything.
    Home(Url),
    /// The page of the web wants to go where neither engine does.
    Outside(Url),
    /// The page wants to go there once more, and the tab has gone to and fro by itself often enough.
    Stopped(Url),
    /// The paste did not get to the page.
    TooLong,
    /// What was picked for the page does not fit on the disk beside what is there.
    DiskFull,
    /// A file of this name was picked and cannot be read.
    Unread(SharedString),
    /// The tab is shared now, for this site.
    Shared(SharedString),
    /// It was shared for this one, and is no more.
    Unshared(SharedString),
    /// It could not be shared, with the sentence that says why.
    NotShared(&'static str),
}

impl Line {
    /// It is about where the page wanted to go. What the page does next makes it old.
    fn is_about_the_way(&self) -> bool {
        matches!(self, Line::Elsewhere(_) | Line::Went(_) | Line::Wants(_) | Line::Home(_) | Line::Outside(_) | Line::Stopped(_))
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
    engine: Engine,
    pipe: Pipe,
    /// The largest frame that the engine paints; `None` until it takes input.
    largest: Option<(u32, u32)>,
    /// The size that the page was told to have. A new one has the usual one, and one that is found again is told in any case.
    percent: u16,
    _hears: [Task<()>; 2],
}

pub struct PageDocument {
    id: SharedString,
    /// The tab is an agent's, by the core's name for it. The page in it is the agent's own, whichever engine has it.
    agents: Option<String>,
    folder: Folder,
    core: Option<Core>,
    state: State,
    /// Where it is, or is to go.
    url: Option<Url>,
    /// The engine that has the page, or is to have it.
    engine: Engine,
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
    bars: Bars,
    shade: Shade,
    /// The size that each site is shown at in this tab, and what is on its way to another one.
    sizes: zoom::Sizes,
    fitting: zoom::Fitting,
    turns: zoom::Turns,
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
    /// The person was told once that what does not open here opens in their browser.
    told_of_browser: bool,
    /// The site that the tab is shared for, as the core said last, and that it is the person who ends that now.
    shared_for: Option<SharedString>,
    begins_share: bool,
    ends_share: bool,
    /// Which of the presses on the button is the last.
    share_turn: u64,
    /// The way back over the change of engines, and how often pages have made such a change by themselves.
    stations: Stations,
    changes: Changes,
    /// The sites that do not work here and that the person wants to see all the same.
    anyway: Vec<&'static str>,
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
    _hears: Vec<Subscription>,
}

impl PageDocument {
    fn new(folder: Folder, id: SharedString, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> PageDocument {
        let agents = agents::tab_of(&id).map(str::to_owned);
        let theirs = agents.as_deref().and_then(|tab| agents::known(tab, cx));
        let (begins_at, engine, page) =
            theirs.map(|page| (Url::parse(&page.url).ok(), page.engine.unwrap_or_default(), Some(page.page_id.clone()))).unwrap_or_default();
        let url = cx.default_global::<Known>().at.entry(id.clone()).or_insert(begins_at).clone();
        let text = url.as_ref().map(|url| address::shown(url.as_str())).unwrap_or_default();
        let label = t(cx, "Address");
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(label).default_value(text));
        let focus = cx.focus_handle().tab_index(0).tab_stop(true);
        let gecko = Gecko::shared(cx);
        let hears = [
            cx.subscribe_in(&field, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.typed(window, cx),
                InputEvent::Blur => {
                    this.show_address(window, cx);
                    cx.notify();
                }
                InputEvent::Focus => cx.notify(),
                _ => {}
            }),
            cx.on_focus(&focus, window, Self::tell_keys),
            cx.on_blur(&focus, window, Self::tell_keys),
            cx.observe_window_activation(window, Self::tell_keys),
            cx.observe_in(&gecko, window, |this, _, window, cx| this.gecko_changes(window, cx)),
            cx.on_release({
                let id = id.clone();
                move |this: &mut Self, cx| {
                    this.has_icon(None, cx);
                    cx.default_global::<Known>().at.remove(&id);
                }
            }),
        ];
        let mut hears = Vec::from(hears);
        let all = Agents::shared(cx);
        hears.push(cx.observe_in(
            &all,
            window,
            |this, _, window, cx| {
                if this.agents.is_some() { this.agent_changes(window, cx) } else { this.share_changes(window, cx) }
            },
        ));
        // Whoever opens a tab for an address wants to go there.
        let mut hand = Hand::default();
        url.iter().for_each(|url| hand.leads_to(url));
        PageDocument {
            page,
            id,
            agents,
            folder,
            core,
            state: if url.is_some() { State::Comes { slow: false } } else { State::Blank },
            url,
            engine,
            facts: Facts::default(),
            icon: None,
            link: None,
            stay: None,
            asks_core: false,
            begun: false,
            shown: false,
            coming: None,
            asks: false,
            slow: None,
            checking: None,
            picture: None,
            bars: Bars::default(),
            shade: Shade::default(),
            sizes: zoom::Sizes::default(),
            fitting: zoom::Fitting::default(),
            turns: zoom::Turns::default(),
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
            shared_for: None,
            begins_share: false,
            ends_share: false,
            share_turn: 0,
            stations: Stations::default(),
            changes: Changes::default(),
            anyway: Vec::new(),
            asked: Vec::new(),
            list: None,
            offer: None,
            picking: None,
            dialog_is_open: false,
            bringing: None,
            brought: Vec::new(),
            eaten: None,
            hand,
            cursor: CursorStyle::Arrow,
            caret: None,
            composing: None,
            left: None,
            held: 0,
            hovered: false,
            modifiers: Modifiers::none(),
            _hears: hears,
        }
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn begun(&self) -> bool {
        self.begun
    }

    fn is_there(&self) -> bool {
        self.state == State::There
    }

    fn can_try_again(&self) -> bool {
        matches!(self.state, State::Silent | State::Missing(_) | State::Died(_) | State::NoPage(NoPage::Failed(_) | NoPage::NoAnswer))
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
            Typed::Nothing => self.tell(Line::NoAddress, cx),
            Typed::Here(url) | Typed::Elsewhere(url) if engine_of(&url, web_is_open()).is_some() => {
                self.focus.focus(window, cx);
                self.leads_on(url, window, cx);
            }
            Typed::Here(url) | Typed::Elsewhere(url) => self.tell(Line::Elsewhere(url), cx),
        }
    }

    /// The person leads the tab to an address. Another site gets the engine that is its own, and not the one that the tab has been with.
    fn leads_on(&mut self, url: Url, window: &mut Window, cx: &mut Context<Self>) {
        if self.agents.is_some() {
            // What its engine does not show is for a tab of the person's own.
            return if side_of(self.engine).takes(&url) { self.leads_to(url, window, cx) } else { start(&self.folder, Some(url), window, cx) };
        }
        if self.url.as_ref().is_none_or(|now| now.host() != url.host()) {
            self.engine = Engine::default();
        }
        self.leads_to(url, window, cx);
    }

    /// The person leads the tab there, and not the page.
    fn leads_to(&mut self, url: Url, window: &mut Window, cx: &mut Context<Self>) {
        if web_is_open() {
            // What they did in this page says nothing of the next one.
            self.hand = Hand::default();
            self.hand.leads_to(&url);
        }
        self.changes.forget();
        self.go(url, false, window, cx);
    }

    /// With `passing` the page that is there is no place to come back to: it has led on by itself, and would do it again.
    fn go(&mut self, url: Url, passing: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.line = None;
        if self.link.is_none() {
            // The page that the engine may have still is at another address.
            self.page = self.of_agent(cx).map(|page| page.page_id.clone());
        }
        self.is_at(url, window, cx);
        self.load_from(passing, window, cx);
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

    /// Loads the page where it is to be: goes there, or loads it anew when it is there already.
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_from(false, window, cx);
    }

    /// The person loads it anew.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(url) = &self.url {
            self.hand.leads_to(url);
        }
        self.load(window, cx);
    }

    /// First it is found out whether anybody of this computer answers, for the engine would show a page of its own about that, and it need not be
    /// started for it. On the web only the engine may ask.
    fn load_from(&mut self, passing: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = self.url.clone() else { return };
        self.leaves(window, cx);
        self.begun = true;
        if self.link.is_none() {
            // It may still be asked for the page at another address.
            self.leave_core();
        }
        (self.coming, self.checking, self.asks) = (None, None, false);
        if self.agents.is_some() {
            // It is there already, and whether it can be loaded the agent finds out as well.
            if !self.is_there() {
                self.comes(cx);
            }
            return self.enter(&url, passing, window, cx);
        }
        self.engine = self.engine_for(&url, cx);
        if let Some(site) = self.unfit(&url, cx) {
            return self.stands(State::Unfit(site), cx);
        }
        if self.engine == Engine::Gecko && !Gecko::stands(cx).may_be_ready() {
            return self.stands(State::NoPage(NoPage::WithoutGecko), cx);
        }
        if !self.is_there() {
            self.comes(cx);
        }
        if !at_home(&url) {
            return self.enter(&url, passing, window, cx);
        }
        let asking = {
            let url = url.clone();
            cx.background_spawn(async move { address::answers(&url) })
        };
        self.asks = true;
        cx.emit(DocumentEvent::Changed);
        self.coming = Some(cx.spawn_in(window, async move |this, cx| {
            let answers = asking.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.asks = false;
                cx.emit(DocumentEvent::Changed);
                if answers { this.enter(&url, passing, window, cx) } else { this.is_silent(cx) }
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

    /// The site of an address that is not loaded, because it does not work here. It stays loaded where the person has said so.
    fn unfit(&self, url: &Url, cx: &App) -> Option<Site> {
        // Gecko plays what lacks only video. What only a licensed program may play it shows to whoever has chosen it for that site.
        let shows = |site: &Site| self.engine == Engine::Gecko && (site.lacks == Lacks::Video || Prefs::get(cx).site_engines.wants_gecko(url));
        known::site(url).filter(|site| web_is_open() && !shows(site) && !self.anyway.contains(&site.name))
    }

    /// The engine that is to show an address in this tab.
    fn engine_for(&self, url: &Url, cx: &App) -> Engine {
        if self.agents.is_some() {
            return self.engine;
        }
        let stands = Gecko::stands(cx);
        let tab = engines::Tab {
            engine: self.engine,
            page: self.link.as_ref().map(|link| link.engine),
            anyway: known::site(url).is_some_and(|site| self.anyway.contains(&site.name)),
            stays: stands.may_be_ready(),
            open: web_is_open(),
        };
        tab.engine_for(url, &Prefs::get(cx).site_engines, stands.for_a_site())
    }

    /// Where the engine says that the page is, if that is an address that it may show. Both ends judge that, so that neither has to be believed.
    fn is_told(&self) -> Option<Url> {
        let engine = self.link.as_ref()?.engine;
        Url::parse(&self.facts.url).ok().filter(|url| side_of(engine).takes(url))
    }

    /// The page that the engine has still, while there is none where the person wanted to go from there.
    fn behind(&self) -> Option<Url> {
        self.is_told().filter(|url| (self.state == State::Silent || self.is_kept_away()) && self.url.as_ref() != Some(url))
    }

    /// The page is not loaded although somebody would answer, and what stands in its place says why.
    fn is_kept_away(&self) -> bool {
        matches!(self.state, State::Unfit(_) | State::NoPage(NoPage::WithoutGecko))
    }

    /// There is somebody to ask: the page goes, or the core is asked for one. If another engine shows the address, this page is let go of.
    fn enter(&mut self, url: &Url, passing: bool, window: &mut Window, cx: &mut Context<Self>) {
        // The page that was there may have told of itself while it was found out whether anybody answers.
        self.engine = self.engine_for(url, cx);
        let engine = self.engine;
        self.stations.go(engine, url, passing);
        if self.link.as_ref().is_none_or(|link| link.engine != engine) {
            if self.link.is_some() {
                self.let_go_of_page(window, cx);
                self.comes(cx);
                // It may have told of itself while it was found out whether anybody answers.
                self.is_at(url.clone(), window, cx);
            }
            return self.ask_core(engine, url.to_string(), window, cx);
        }
        let again = self.facts.url == url.as_str();
        self.say(if again { ToEngine::Reload } else { ToEngine::Navigate { url: url.to_string() } });
        // The engine says so too, once it gets to it. A page that keeps it busy may hold that up for long.
        self.facts.loading = true;
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    /// The tab goes on without this page, and does not come back to it: neither its engine nor the core has to keep it.
    fn let_go_of_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.say(ToEngine::Close);
        if let Some(engine) = self.link.as_ref().map(|link| link.engine) {
            self.hand.goes_over(side_of(engine), self.is_told().as_ref());
        }
        self.forget_picture();
        self.forget_page(window, cx);
        self.leave_core();
        self.page = None;
    }

    /// The page wants to go where its engine does not.
    fn wants_to_go(&mut self, url: Url, window: &mut Window, cx: &mut Context<Self>) {
        if self.agents.is_some() {
            // The tab stays with the agent's page. The person can have the other one in a tab of their own.
            return self.tell(if engine_of(&url, web_is_open()).is_some() { Line::Wants(url) } else { Line::Outside(url) }, cx);
        }
        let (Some(from), now) = (self.link.as_ref().map(|link| side_of(link.engine)), Instant::now()) else { return };
        // It says so once more while it is found out whether anybody answers there.
        if self.asks && self.url.as_ref() == Some(&url) {
            return;
        }
        match Leads::of(from, &url, web_is_open(), self.hand.leads_home(&url, now)) {
            Leads::Over => {
                if self.hand.leads(now) {
                    self.changes.forget();
                } else if !self.changes.one_more(now) {
                    return self.tell(Line::Stopped(url), cx);
                }
                self.go(url, self.hand.is_idle() && !self.facts.back, window, cx);
            }
            Leads::Home => self.tell(Line::Home(url), cx),
            Leads::BrowserIfAsked => self.tell(Line::Outside(url), cx),
            Leads::Browser => {
                if !self.hand.takes(now) {
                    return self.tell(Line::Elsewhere(url), cx);
                }
                cx.open_url(url.as_str());
                if !std::mem::replace(&mut self.told_of_browser, true) {
                    self.tell(Line::Went(url), cx);
                }
            }
            Leads::Nowhere => {}
        }
    }

    /// Has the core give a page, and keep it as this desktop's from then on.
    fn ask_core(&mut self, engine: Engine, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_core();
        let Some(core) = &self.core else { return self.has_no_page(NoPage::NotConnected, cx) };
        let (stay, mut told) = Stay::begin(core, Wanted { url, engine, page_id: self.page.clone() });
        let hears = cx.spawn_in(window, async move |this, cx| {
            while let Some(told) = told.recv().await {
                if this.update_in(cx, |this, window, cx| this.hear_core(told, engine, window, cx)).is_err() {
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

    fn hear_core(&mut self, told: Told, engine: Engine, window: &mut Window, cx: &mut Context<Self>) {
        match told {
            // The person is not to wait for nothing in particular. A page that is there does not need the core.
            Told::Waits => self.has_no_page(NoPage::NotConnected, cx),
            Told::Asks => {
                self.asks_core = true;
                if self.link.is_none() && !matches!(self.state, State::Comes { .. }) {
                    self.comes(cx);
                }
            }
            Told::Given(way) => self.attached(way, engine, window, cx),
            Told::Refused(why) => {
                match &why {
                    NoPage::Failed(words) => log::warn!("there is no page: {words}"),
                    // Somebody has removed it, and nobody here has heard of that.
                    NoPage::WithoutGecko => Gecko::shared(cx).update(cx, Gecko::read_again),
                    _ => {}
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

    fn attached(&mut self, way: Way, engine: Engine, window: &mut Window, cx: &mut Context<Self>) {
        self.asks_core = false;
        if self.link.is_some() && self.page.as_ref() == Some(&way.page_id) {
            // The engine has given up what was open, and tells of its questions once more.
            self.forget_open(window, cx);
        } else if self.link.is_some() {
            // It did not know the page any more, and this is another one.
            self.forget_page(window, cx);
            self.comes(cx);
        }
        let opened = folders(engine).ok_or_else(|| "nobody knows where Coy's folder is".to_owned());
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
        self.link = Some(Linked { engine, pipe, largest: None, percent: 0, _hears: hears });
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
                self.tell_size();
                self.tell_keys(window, cx);
            }
            ToDesktop::Facts(facts) => self.learn(facts, window, cx),
            ToDesktop::Cursor { kind } => {
                self.cursor = input::cursor(&kind);
                cx.notify();
            }
            ToDesktop::Caret { x, y, width, height } => self.take_text_at(Some(Bounds::new(point(px(x), px(y)), size(px(width), px(height)))), window, cx),
            ToDesktop::CaretGone => self.take_text_at(None, window, cx),
            ToDesktop::Extent(extent) => self.has_extent(extent, cx),
            // Both ends judge an address, so that neither has to be believed.
            ToDesktop::Open { url } => {
                let Ok(url) = Url::parse(&url) else { return };
                // As long as the web is closed, one of the web goes where a link to it does.
                if engine_of(&url, web_is_open()).is_none() {
                    return self.wants_to_go(url, window, cx);
                }
                if self.hand.takes(Instant::now()) { start(&self.folder, Some(url), window, cx) } else { self.tell(Line::Wants(url), cx) }
            }
            ToDesktop::Elsewhere { url } => {
                if let Ok(url) = Url::parse(&url) {
                    self.wants_to_go(url, window, cx);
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
        let told = self.is_told();
        if let Some(url) = told.as_ref().filter(|url| moved && self.is_for_gecko(url, cx)) {
            // It has come to a site that Gecko shows. The address before it is where one comes back to, unless that has led on by itself.
            self.say(ToEngine::Stop);
            let passing = self.hand.is_idle() && !before.back;
            return self.go(url.clone(), passing, window, cx);
        }
        if let Some(url) = &told {
            self.stations.is_at(url, self.facts.back);
        }
        // It may come to rest where it was, and not where the person sent it: that led elsewhere, or was given up. Where there is no page it was
        // never sent, and the page before that one may do what it likes.
        let rests = before.loading && !self.facts.loading && matches!(self.state, State::There | State::Comes { .. });
        if let Some(url) = told.filter(|_| moved || rests) {
            // What it wanted at the last one. But to the empty page it goes when it was led elsewhere and has nowhere to go back to, and then
            // the line is all that says so.
            if moved && url.scheme() != "about" {
                self.line = self.line.take().filter(|line| !line.is_about_the_way());
            }
            self.is_at(url.clone(), window, cx);
            if moved {
                self.fitting.give_up();
                self.tell_size();
                self.has_moved(&url, cx);
            }
        }
        // It loads by itself, by a link or a script or because it goes back. The engine does not say when nobody answers. Where the person
        // has sent it, that is known already.
        if self.facts.loading && (moved || !before.loading) && self.url.as_ref().is_some_and(|url| url.as_str() == self.facts.url) {
            self.check(cx);
        }
        self.is_missing(cx);
        cx.emit(DocumentEvent::Changed);
        cx.notify();
    }

    /// The engine is where a page should be and is not, or has come away from there. While it loads neither is known.
    fn is_missing(&mut self, cx: &mut Context<Self>) {
        match &self.facts.missing {
            Some(missing) if !self.facts.loading && matches!(self.state, State::There | State::Comes { .. } | State::Missing(_)) => {
                let missing = State::Missing(missing.clone());
                self.forget_picture();
                self.stands(missing, cx);
            }
            None if matches!(self.state, State::Missing(_)) => self.stands(State::There, cx),
            _ => {}
        }
    }

    /// The page has gone on by itself, to a site that does not work here or away from what is said in its place.
    fn has_moved(&mut self, url: &Url, cx: &mut Context<Self>) {
        self.engine = self.link.as_ref().map_or(self.engine, |link| link.engine);
        if let Some(site) = self.unfit(url, cx) {
            self.say(ToEngine::Stop);
            self.stands(State::Unfit(site), cx);
        } else if self.is_kept_away() || self.state == State::Silent && !at_home(url) {
            self.stands(State::There, cx);
        }
    }

    /// Whether a page of the standard engine has gone to a site that opens with Gecko. One of Gecko stays with that wherever it goes.
    fn is_for_gecko(&self, url: &Url, cx: &App) -> bool {
        self.link.as_ref().is_some_and(|link| link.engine == Engine::Web) && self.engine_for(url, cx) == Engine::Gecko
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
        let cleared = cx.default_global::<Known>().clears.is_some_and(|at| at.elapsed() < CLEARS);
        match end {
            End::WithTheCore => self.load(window, cx),
            // If the agent has closed its page, the core says so in a moment, and the tab goes. Else the page is there still.
            End::Alone if self.agents.is_some() => self.load(window, cx),
            // With Gecko go its pages, and none of them has crashed.
            End::Alone if cleared || self.engine == Engine::Gecko && !Gecko::stands(cx).may_be_ready() => {
                // The one it had is gone with the engine.
                self.page = None;
                self.load(window, cx);
            }
            End::Alone => self.dies(why, cx),
            _ => self.has_no_page(NoPage::NotConnected, cx),
        }
    }

    fn forget_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.link, self.caret, self.composing, self.held) = (None, None, None, 0);
        self.bars.forget();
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

    /// Tells the engine where a bar has put the page. That is asked for with each frame of the window, and so said no more often than that.
    fn tell_place(&self) {
        if let Some([x, y]) = self.bars.wishes(Instant::now()) {
            self.say(ToEngine::ScrollTo { x, y });
        }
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

    fn can_travel(&self, back: bool) -> bool {
        let in_page = if back { self.facts.back || self.behind().is_some() } else { self.facts.forward };
        in_page || self.stations.has(back)
    }

    fn travel(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Where a page is kept away, the one that its engine has still is the one to go back from.
        if let Some(link) = self.link.as_ref().filter(|_| self.behind().is_some() || if back { self.facts.back } else { self.facts.forward }) {
            self.engine = link.engine;
        }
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
            if self.state == State::Silent || self.is_kept_away() {
                self.stands(State::There, cx);
            }
        } else if let Some(station) = self.stations.travel(back) {
            self.leaves(window, cx);
            if self.link.is_some() {
                self.let_go_of_page(window, cx);
            }
            self.engine = station.engine;
            self.leads_to(station.url, window, cx);
        }
    }

    // The picture.

    /// Takes the newest frame if there is one, and gives back the one that it replaces.
    fn take_picture(&mut self, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let picture = self.link.as_ref()?.pipe.picture()?;
        if std::mem::replace(&mut self.shade, picture.shade) != picture.shade {
            // The bars were laid out before this frame was there.
            cx.notify();
        }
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

    fn bar(&self, app: &AppTheme, window: &Window, cx: &mut Context<Self>) -> Div {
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
            button("reload", Icon::new(gpui_kit::assets::IconName::RotateCw), "Reload", known, Self::reload, cx)
        };
        h_flex()
            .h(widgets::grown(BAR, app))
            .w_full()
            .flex_none()
            .px(px(8.))
            .gap(px(2.))
            .child(button("back", Icon::new(IconName::ArrowLeft), "Back", self.can_travel(true), |this, window, cx| this.travel(true, window, cx), cx))
            .child(button("forward", Icon::new(IconName::ArrowRight), "Forward", self.can_travel(false), |this, window, cx| this.travel(false, window, cx), cx))
            .child(load)
            .children(self.agent_sign(app, cx).or_else(|| self.share_sign(app, cx)))
            .child(self.address_field(app, window, cx))
            .children(self.size_buttons(app, cx))
            .children(self.turn_button(app, cx))
            .children(self.share_button(app, cx))
            .child(button("browser", Icon::new(IconName::ExternalLink), "Open in browser", known, |this, _, cx| this.browse(cx), cx))
    }

    /// What a person has to know, with what can be done about it.
    fn below_the_bar(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let line = self.line.as_ref()?;
        // A website that opened here if the person had not switched that off. They can have it from here, too.
        let off = |url: &Url| !web_is_open() && engine_of(url, true) == Some(Shows::Web);
        let words = match line {
            Line::NoAddress => t(cx, HINT),
            Line::Elsewhere(url) if off(url) => t(cx, "Your settings open websites in your browser."),
            Line::Elsewhere(_) => t(cx, "This address only opens in your browser."),
            Line::Went(url) if off(url) => t(cx, "Your settings open websites in your browser, so this one was opened there."),
            Line::Went(_) => t(cx, "This address only opens in your browser, so it was opened there."),
            Line::Wants(_) => t(cx, "The page wants to open another one."),
            Line::Home(_) => t(cx, "The page wants to go to a page of this computer."),
            Line::Outside(_) => t(cx, "The page wants to go to an address that only opens in your browser."),
            Line::Stopped(_) => t(cx, "The page was stopped because it kept going back and forth between the web and this computer."),
            Line::TooLong => t(cx, "This text is too long to be pasted into a page."),
            Line::DiskFull => t(cx, "The disk is full, or your share of it is used up. Free some space, then try again."),
            Line::Unread(name) => t_with(cx, "{{name}}: could not read file.", &[("name", Arg::Str(name))]),
            Line::Shared(site) => t_with(cx, share::MEANS, &[("site", Arg::Str(site))]),
            Line::Unshared(site) => t_with(cx, share::ENDED, &[("site", Arg::Str(site))]),
            Line::NotShared(why) => t(cx, why),
        };
        type Act = fn(&mut PageDocument, Url, &mut Window, &mut Context<PageDocument>);
        let browse: Act = |_, url, _, cx| cx.open_url(url.as_str());
        let (url, button) = match line {
            Line::Elsewhere(url) | Line::Outside(url) => (url, Some((t(cx, "Open in browser"), browse))),
            Line::Wants(url) => (url, Some((t(cx, "Open"), (|this, url, window, cx| start(&this.folder, Some(url), window, cx)) as Act))),
            Line::Home(url) | Line::Stopped(url) => (url, Some((t(cx, "Go there"), Self::leads_on as Act))),
            Line::Went(url) => (url, None),
            Line::NoAddress | Line::TooLong | Line::DiskFull | Line::Unread(_) => return Some(self.note(words, None, None, app, cx)),
            Line::Shared(_) | Line::Unshared(_) | Line::NotShared(_) => return Some(self.note(words, None, self.share_way(app, cx), app, cx)),
        };
        let here: Option<(SharedString, Act)> = off(url).then(|| {
            let open: Act = |this, url, window, cx| {
                Prefs::update(cx, |prefs| prefs.web_in_browser = false);
                open_the_web(true);
                this.leads_on(url, window, cx);
            };
            (t(cx, "Open here from now on"), open)
        });
        let ways = [here.map(|way| ("here", way)), button.map(|way| ("follow", way))].into_iter().flatten();
        let buttons: Vec<_> = ways
            .map(|(id, (label, act))| {
                let url = url.clone();
                widgets::button(id, label, Look::Plain, true, app).on_click(cx.listener(move |this, _, window, cx| {
                    this.put_away(window, cx);
                    act(this, url.clone(), window, cx);
                }))
            })
            .collect();
        let buttons = (!buttons.is_empty()).then(|| h_flex().max_w_full().flex_wrap().gap(px(6.)).children(buttons).into_any_element());
        Some(self.note(words, Some(address::shown(url.as_str()).into()), buttons, app, cx))
    }

    fn note(&self, words: SharedString, about: Option<SharedString>, button: Option<AnyElement>, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let cross = reachable(small_button("put-away", IconName::Close, t(cx, "Close"), true, app), app);
        let about = about.map(|about| div().id("about").w_full().truncate().text_color(app.text_muted).child(about.clone()).tooltip(says(about)));
        // In a narrow tab the buttons go below the words.
        let said = h_flex().flex_1().min_w_0().flex_wrap().gap_x(px(8.)).gap_y(px(6.));
        let said = said.child(v_flex().flex_1().min_w(px(180.)).child(words).children(about)).children(button);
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
            .child(said)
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
        let (words, why, buttons) = match &self.state {
            State::There | State::Comes { .. } => return None,
            State::Blank => (t(cx, HINT), None, Vec::new()),
            State::Unfit(site) => {
                let address = [("address", Arg::Str(site.name))];
                let words = match site.lacks {
                    Lacks::Video => t_with(cx, "Videos from {{address}} do not play here.", &address),
                    Lacks::Protected => t_with(cx, "Protected video and sound from {{address}} do not play here.", &address),
                };
                (words, None, self.ways_out(site, app, cx))
            }
            State::Silent => {
                let host = self.url.as_ref().and_then(|url| address::host(url.as_str())).unwrap_or_default();
                (t_with(cx, "Nothing answers at {{address}}", &[("address", Arg::Str(&host))]), None, vec![again("Try again", cx)])
            }
            State::Missing(missing) => return Some(self.instead_of(missing, app, cx)),
            State::Died(why) => {
                let ways = self.gecko_way(app, cx).into_iter().chain([again("Reload", cx)]).collect();
                (t(cx, "The page has crashed."), Some(why.clone()), ways)
            }
            State::NoPage(NoPage::WithoutGecko) => return Some(self.without_gecko(app, cx)),
            State::NoPage(NoPage::NotConnected) => (t(cx, "Not connected"), None, Vec::new()),
            State::NoPage(NoPage::NotInstalled) => (t(cx, "Coy was installed without the part that shows pages."), None, Vec::new()),
            State::NoPage(NoPage::Failed(why)) => (t(cx, "The part of Coy that shows pages did not start."), Some(why.clone()), vec![again("Try again", cx)]),
            State::NoPage(NoPage::NoAnswer) => (t(cx, "The part of Coy that shows pages did not answer."), None, vec![again("Try again", cx)]),
        };
        let words = div().id("words").max_w_full().text_center().child(words);
        let words = words.when_some(why.filter(|why| !why.is_empty()), |words, why| words.tooltip(says(why)));
        let column = v_flex().size_full().items_center().justify_center().gap(px(12.)).p(px(24.)).pb(px(24. + BAR));
        let column = column.text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_muted);
        let buttons = (!buttons.is_empty()).then(|| h_flex().flex_wrap().justify_center().gap(px(8.)).children(buttons));
        Some(column.child(words.max_w(px(420.))).children(buttons).into_any_element())
    }
}

impl PageDocument {
    /// What stands there for a page that could not be loaded.
    fn instead_of(&self, missing: &Missing, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let (what, more) = missing::words(missing.why);
        let host = address::host(&missing.at).unwrap_or_else(|| missing.at.clone());
        let again = missing::is_worth_a_try(missing.why);
        let browser = if again { Look::Plain } else { Look::Primary };
        let browser = widgets::button("browse", t(cx, "Open in browser"), browser, true, app).on_click(cx.listener(|this, _, _, cx| this.browse(cx)));
        let again = again.then(|| {
            widgets::button("again", t(cx, "Try again"), Look::Primary, true, app).on_click(cx.listener(|this, _, window, cx| {
                // The button goes with what it was for.
                this.focus.focus(window, cx);
                this.load(window, cx);
            }))
        });
        let buttons = again.into_iter().chain([browser]).map(IntoElement::into_any_element).collect();
        in_its_place(t_with(cx, what, &[("address", Arg::Str(&host))]), Some(t(cx, more)), None, buttons, app)
    }

    /// What can be done about a site that does not work here.
    fn ways_out(&self, site: &Site, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // Neither engine plays what is protected.
        let gecko = (site.lacks == Lacks::Video).then(|| self.gecko_way(app, cx)).flatten();
        let look = if gecko.is_some() { Look::Plain } else { Look::Primary };
        let browser = widgets::button("browse", t(cx, "Open in browser"), look, true, app).on_click(cx.listener(|this, _, _, cx| this.browse(cx)));
        let name = site.name;
        let anyway = widgets::button("anyway", t(cx, "Open here anyway"), Look::Plain, true, app).on_click(cx.listener(move |this, _, window, cx| {
            this.anyway.push(name);
            // The button goes with what it was for.
            this.focus.focus(window, cx);
            this.load(window, cx);
        }));
        gecko.into_iter().chain([browser.into_any_element(), anyway.into_any_element()]).collect()
    }

    /// Opens the address in the person's own browser.
    fn browse(&self, cx: &mut Context<Self>) {
        if let Some(url) = &self.url {
            cx.open_url(url.as_str());
        }
    }
}

/// What stands where there is no address yet, and is said of a text that is none.
const HINT: &str = "Type an address, such as example.com or localhost:3000.";

fn says(words: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| Tooltip::new(words.clone()).build(window, cx)
}

/// The picture in a `data:` address, which the engine makes a PNG of whatever the page had.
fn picture_of(address: &str) -> Option<Arc<Image>> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(address.strip_prefix("data:image/png;base64,")?).ok()?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
}

/// A title may have line breaks and be long; the tab cuts it.
pub(crate) fn one_line(title: &str) -> SharedString {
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
        // Before the tab is shown for the first time its engine has told nothing here.
        let known = self.of_agent(cx).filter(|_| self.link.is_none()).map(agents::title).filter(|title| !title.is_empty());
        if let Some(title) = known {
            return title;
        }
        let title = one_line(&self.facts.title);
        // A page that did not come has no title, and the one before it is not meant.
        if self.is_there() && !title.is_empty() {
            return title;
        }
        self.url.as_ref().and_then(|url| address::host(url.as_str())).map_or_else(|| t(cx, "New page"), SharedString::from)
    }

    fn icon(&self, _: &App) -> Icon {
        Icon::new(if self.agents.is_some() { IconName::Bot } else { IconName::Globe })
    }

    fn sign(&self, cx: &App) -> Option<AnyElement> {
        let loads = self.asks || self.bringing.is_some() || matches!(self.state, State::Comes { .. }) || self.facts.loading && self.is_there();
        let loads = self.shown && loads;
        if loads || self.agent_works(cx) {
            return Some(WorkingMark::new(AppTheme::global(cx).text_muted).with_size(Size::Size(px(15.))).into_any_element());
        }
        // Whose the tab is says more than whose the page is.
        let icon = self.icon.clone().filter(|_| self.is_there() && self.agents.is_none())?;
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
        match self.agents.clone() {
            Some(tab) => self.agents_tab_goes(&tab, window, cx),
            None => self.say(ToEngine::Close),
        }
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
            (Some(_), Some(link)) => {
                let told = Some(&self.facts.url).filter(|url| !url.is_empty()).cloned();
                self.ask_core(link.engine, told.or_else(|| self.url.as_ref().map(Url::to_string)).unwrap_or_default(), window, cx);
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                None => face.child(Sheet(cx.entity())).children(self.is_there().then(|| self.bars()).into_iter().flatten()).children(open),
            });
        v_flex()
            .id("page")
            .size_full()
            .bg(app.sheet)
            .on_action(cx.listener(|this, _: &ToAddress, window, cx| this.type_address(window, cx)))
            .on_action(cx.listener(|this, _: &Reload, window, cx| this.reload(window, cx)))
            .on_action(cx.listener(|this, _: &Back, window, cx| this.travel(true, window, cx)))
            .on_action(cx.listener(|this, _: &Forward, window, cx| this.travel(false, window, cx)))
            // Over a page these are for its size, and everywhere else for that of Coy's own text.
            .on_action(cx.listener(|this, _: &LargerText, _, cx| this.zoom(Some(true), cx)))
            .on_action(cx.listener(|this, _: &SmallerText, _, cx| this.zoom(Some(false), cx)))
            .on_action(cx.listener(|this, _: &UsualText, _, cx| this.zoom(None, cx)))
            .child(self.bar(&app, window, cx))
            .children(self.below_the_bar(&app, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .border_t_1()
                    .border_color(if self.agent_works(cx) { app.status_running } else { app.border_muted })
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
    fn a_link_that_the_engine_drops_for_the_next_one_is_no_crash() {
        let (ready, lost) = (ConnectionStatus::Ready { server_instance_id: "core".into() }, ConnectionStatus::Reconnecting { attempt: 0 });
        assert_eq!((End::of(true, Some(&ready)), End::of(false, Some(&ready))), (End::Renewed, End::Alone));
        assert_eq!((End::of(false, Some(&lost)), End::of(false, None)), (End::WithTheCore, End::NotConnected));
    }

    #[test]
    fn each_engine_has_folders_of_its_own() {
        let data = std::env::temp_dir().join("data");
        let of = |engine| folders_in(&data, engine).unwrap();
        // The core's `engine_process.rs`.
        let engine = data.join("engine");
        assert_eq!((of(Engine::Here).frames(), of(Engine::Web).frames()), (engine.join("frames"), engine.join("web").join("frames")));
        assert_eq!((of(Engine::Gecko).frames(), of(Engine::Gecko).picked()), (engine.join("gecko").join("frames"), engine.join("gecko").join("picked")));
    }

    #[test]
    fn what_can_be_typed_is_said_in_every_language() {
        assert_eq!(crate::strings::tests::untranslated([HINT]), [""; 0]);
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
