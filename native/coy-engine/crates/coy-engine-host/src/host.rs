//! The main loop, and the pages with their links and frames.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use coy_frame_channel::{FrameWriter, InputEvent};
use coy_page_link::{Dialog, Facts, Heard, PageServer, Place, SendError, Shows, ToDesktop, ToEngine};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use crate::agent::{self, Agent};
use crate::core::{ATTACH, Core, End, FromCore, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, Refusal};
use crate::engine::{Engine, Page, Painted, Size, Tell, Waker, question};
use crate::keys;
use crate::sign_ins;
use crate::start::Kind;

/// Everything that ends the main loop's sleep.
pub(crate) enum Wake {
    Engine,
    /// Of the link of a page with this number. A page that gets a new link may still hear of the old one.
    Link {
        page: String,
        link: u64,
        heard: Heard,
    },
    Core(FromCore),
}

/// How many wakes may wait. Whoever has one more waits, all but the engine itself.
const QUEUE: usize = 1024;
/// How many are heard before the engine and the pages get their turn.
const ROUND: usize = 256;

pub(crate) struct Limits {
    /// How long a page without a desktop waits for one.
    pub alone: Duration,
    /// How often a visible page that does not change says that it lives. The frame channel asks for half a second.
    pub beat: Duration,
    pub pages: usize,
    /// The largest frame in device pixels. The channel's file has room for three of them, which costs nothing before they are painted.
    pub frame: (u32, u32),
}

pub(crate) const LIMITS: Limits = Limits { alone: Duration::from_secs(10), beat: Duration::from_millis(400), pages: 32, frame: (3840, 2400) };

/// How often a page is heard and painted at the most. A script can change its title a hundred thousand times a second, and each time it was
/// told would be work for the window that shows it.
const HEARD: Duration = Duration::from_millis(16);

/// How long after a page that nobody may see was left it may still be heard. It is not gone at once, and nothing tells whose title a title is.
const ECHO: Duration = Duration::from_secs(2);

/// The sizes that a page can be shown at, in percent.
const SIZES: RangeInclusive<u16> = 25..=500;

/// `about:blank`, where a page goes that has nowhere to go back to.
const NOWHERE: &str = "about:blank";

pub(crate) fn queue() -> (SyncSender<Wake>, Receiver<Wake>) {
    sync_channel(QUEUE)
}

pub(crate) struct Host<E: Engine> {
    /// Which of the two engines this is. Every address is judged by it.
    shows: Shows,
    kind: Kind,
    // Dropped in this order: the pages go before their engine.
    pages: BTreeMap<String, Held<E::Page>>,
    engine: E,
    core: Core,
    claimed: bool,
    waker: Waker,
    post: SyncSender<Wake>,
    hear: Receiver<Wake>,
    /// The folder of the frame channels, which a desktop finds by itself.
    frames: PathBuf,
    limits: Limits,
    links: u64,
    turned: Instant,
    /// Answers to requests that name no page.
    done: sign_ins::Answers,
}

#[derive(PartialEq, Eq)]
enum Owner {
    Person,
    Agent,
}

struct Held<P> {
    owner: Owner,
    composing: bool,
    quiet_at: Option<Instant>,
    zoom: u16,
    size: Size,
    agent: Option<Agent>,
    shows: Shows,
    page: P,
    tell: Tell,
    /// The name of the frame channel.
    name: String,
    frames: FrameWriter,
    /// Taken out of the channel and not yet given to the page, and how many were, since the desktop came.
    input: VecDeque<InputEvent>,
    taken: u64,
    /// The link that was opened last, with its number.
    link: Option<PageServer>,
    number: u64,
    /// When the page goes, while no desktop is there.
    until: Option<Instant>,
    visible: bool,
    /// When a still page says again that it lives.
    beat: Instant,
    /// When what it says is heard next.
    heard: Instant,
    /// The desktop has said how large it is. Before that there is nothing to paint it for.
    sized: bool,
    /// It cannot be painted until it is loaded anew.
    broken: bool,
    /// The address it is at and may not be at. Nobody sees it until it has left.
    astray: Option<String>,
    /// Until when it may still say what the page said that it has left.
    echo: Option<Instant>,
    // What a desktop that comes back has to be told again.
    facts: Facts,
    cursor: Option<ToDesktop>,
    caret: Option<ToDesktop>,
    extent: Option<ToDesktop>,
    dialogs: Vec<Dialog>,
    /// The choices, files and menus that are open on the desktop, by their numbers. They are for the person who has just pressed something, so
    /// one that comes back is not told of them again.
    open: Vec<u64>,
    /// Why there is no page to see, or not the one that was asked for, if it came about while no desktop was there.
    missed: Option<ToDesktop>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attach {
    /// Which of the two engines the desktop means.
    #[serde(default)]
    engine: Kind,
    #[serde(default)]
    agent: bool,
    url: String,
    #[serde(default)]
    page_id: Option<String>,
}

impl<E: Engine> Host<E> {
    pub fn new(kind: Kind, engine: E, core: Core, waker: Waker, (post, hear): (SyncSender<Wake>, Receiver<Wake>), frames: PathBuf, limits: Limits) -> Self {
        Self {
            shows: kind.shows(),
            kind,
            pages: BTreeMap::new(),
            engine,
            core,
            claimed: false,
            waker,
            post,
            hear,
            frames,
            limits,
            links: 0,
            turned: Instant::now(),
            done: Default::default(),
        }
    }

    /// Runs until the connection to the core ends.
    pub fn run(&mut self) -> End {
        loop {
            let mut next = match self.due() {
                // This holds a sender itself, so only a wake ends the wait.
                None => self.hear.recv().ok(),
                Some(at) => self.hear.recv_timeout(at.saturating_duration_since(Instant::now())).ok(),
            };
            let before = self.pages.len();
            for _ in 0..ROUND {
                match next.take() {
                    Some(Wake::Core(FromCore::Ended(end))) => return self.disconnected(end),
                    Some(wake) => self.take(wake),
                    None => break,
                }
                next = self.hear.try_recv().ok();
            }
            // The one that is one too many for this round.
            if let Some(Wake::Core(FromCore::Ended(end))) = next {
                return self.disconnected(end);
            } else if let Some(wake) = next {
                self.take(wake);
            }
            let now = Instant::now();
            self.pages.retain(|_, held| {
                if held.until.is_none_or(|until| until > now) {
                    return true;
                }
                // Expire the invitation, not the agent's page.
                held.link = None;
                held.until = None;
                held.owner == Owner::Agent
            });
            // For a desktop that forgets to ring.
            let late: Vec<_> = self.pages.iter().filter(|(_, held)| held.shown() && held.beat <= now).map(|(id, _)| id.clone()).collect();
            for page in late {
                self.take_input(&page, None);
            }
            self.waker.heard();
            self.engine.turn();
            for (id, answer) in self.done.take() {
                self.core.answer(&id, answer);
            }
            if let Some(why) = self.engine.ended() {
                let end = End::Refused(why.into());
                self.finish_pages();
                return end;
            }
            self.turned = Instant::now();
            for held in self.pages.values_mut() {
                held.tend(&self.limits);
            }
            let active: Vec<_> = self.pages.iter().filter(|(_, h)| h.agent.is_some()).map(|(id, _)| id.clone()).collect();
            for id in active {
                let keyboard = self.keyboard(&id);
                let held = self.pages.get_mut(&id).expect("open");
                held.drive(&mut self.core, keyboard);
            }
            if self.claimed && self.pages.len() != before {
                self.core.pages(self.pages.len());
            }
        }
    }

    fn disconnected(&mut self, end: End) -> End {
        for held in self.pages.values_mut() {
            held.unshare(&mut self.core, None);
        }
        end
    }

    fn finish_pages(&mut self) {
        // PageServer writes on another thread. Dropping it asks that thread to send the last messages and close its half.
        // Wait for the desktops to close theirs, but not for one that has stopped reading.
        let mut pending = BTreeSet::new();
        for held in self.pages.values_mut() {
            held.pass_on();
            held.unshare(&mut self.core, Some("closed"));
            if let Some(agent) = &mut held.agent {
                agent.flush(&mut self.core);
                agent.close(&mut self.core);
            }
            if held.attached() {
                pending.insert(held.number);
            }
        }
        self.pages.clear();
        let until = Instant::now() + Duration::from_secs(2);
        while !pending.is_empty() && Instant::now() < until {
            match self.hear.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Wake::Link { link, heard: Heard::Ended(_), .. }) => {
                    pending.remove(&link);
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }

    fn keyboard(&self, page: &str) -> agent::Keyboard {
        let mut until = Instant::now();
        let now = until;
        for (id, held) in &self.pages {
            if id == page {
                continue;
            }
            if held.composing || held.agent.as_ref().is_some_and(Agent::typing) {
                return agent::Keyboard::Busy;
            }
            if let Some(at) = held.quiet_at {
                until = until.max(at);
            }
        }
        if until > now { agent::Keyboard::Until(until) } else { agent::Keyboard::Free }
    }

    /// When something is to be done although nothing wakes the program.
    fn due(&self) -> Option<Instant> {
        self.pages
            .iter()
            .flat_map(|(id, held)| {
                let agent = held.agent.as_ref().and_then(|a| a.due(self.keyboard(id)));
                let moves = (held.shown() || held.tell.alone()).then(|| held.page.pace()).flatten().map(|pace| self.turned + pace);
                [held.until, held.shown().then_some(held.beat), moves, held.tell.waits().then_some(held.heard), agent]
            })
            .flatten()
            .min()
    }

    fn take(&mut self, wake: Wake) {
        match wake {
            // The turn comes after every wake.
            Wake::Engine | Wake::Core(FromCore::Ended(_)) => {}
            Wake::Core(FromCore::Resolved(id)) => {
                for held in self.pages.values_mut() {
                    if let Some(agent) = &mut held.agent {
                        agent.cancel(&id, &mut held.page, &held.tell);
                    }
                }
            }
            Wake::Core(FromCore::Claimed) => {
                self.claimed = true;
                self.core.pages(self.pages.len());
            }
            Wake::Core(FromCore::Asked { id, method, params }) => {
                if method == ATTACH {
                    let answer = self.attach(params);
                    self.core.answer(&id, answer);
                } else if !agent::serves(self.kind).contains(&method.as_str()) {
                    self.core.answer(&id, Err(Refusal::new(METHOD_NOT_FOUND, "not supported yet")));
                } else if sign_ins::SERVES.contains(&method.as_str()) {
                    let done = self.done.clone();
                    sign_ins::ask(&mut self.engine, &method, params, move |answer| done.borrow_mut().push((id, answer)));
                } else {
                    let page = params["pageId"].as_str().unwrap_or_default();
                    if method == agent::UNSHARE {
                        if let Some(held) = self.pages.get_mut(page) {
                            held.unshare(&mut self.core, None);
                        }
                        return self.core.answer(&id, Ok(json!({})));
                    }
                    let Some(held) = self.pages.get_mut(page) else {
                        return self.core.answer(&id, Err(Refusal::gone()));
                    };
                    held.pass_on();
                    held.check_share(&mut self.core);
                    if method == agent::SHARE {
                        let result = held.share(page, params["origin"].as_str().unwrap_or_default());
                        return self.core.answer(&id, result);
                    }
                    let Some(agent) = held.agent.as_mut() else { return self.core.answer(&id, Err(Refusal::gone())) };
                    if method == "host/browser/pages/close" && held.owner == Owner::Agent {
                        agent.release(&mut held.page, &held.tell);
                        agent.close(&mut self.core);
                        self.pages.remove(page);
                        self.core.answer(&id, Ok(json!({"closed":true})));
                    } else {
                        agent.request(&mut self.core, id, &method, params);
                    }
                }
            }
            Wake::Link { page, link, heard } => {
                let Some(held) = self.pages.get_mut(&page).filter(|held| held.number == link && held.link.is_some()) else {
                    return;
                };
                match heard {
                    Heard::Attached => held.greet(&page, &self.limits),
                    Heard::Said(ToEngine::Close) if held.owner == Owner::Person => {
                        held.unshare(&mut self.core, Some("closed"));
                        self.pages.remove(&page);
                    }
                    Heard::Said(ToEngine::Close) | Heard::Ended(_) => {
                        held.unshare(&mut self.core, Some("closed"));
                        held.detach(&self.limits);
                    }
                    Heard::Said(ToEngine::Input { sent }) => self.take_input(&page, Some(sent)),
                    Heard::Said(message) => {
                        if matches!(message, ToEngine::Focus { .. } | ToEngine::Paste { .. } | ToEngine::Edit { .. }) {
                            self.yield_others(&page);
                        }
                        self.pages.get_mut(&page).expect("attached").obey(message);
                    }
                }
            }
        }
    }

    fn yield_others(&mut self, page: &str) {
        for (id, held) in &mut self.pages {
            if id != page
                && let Some(agent) = &mut held.agent
            {
                agent.person_event();
                if let Some(request) = agent.yield_input(&mut held.page, &held.tell) {
                    self.core.answer(&request, Err(Refusal::failed("The person is typing in another tab. Try this again in a moment.")));
                }
            }
        }
    }

    /// Hands the page the first `sent` events since its desktop came, or all there are. What came later waits for its own word, because a
    /// paste may lie between.
    fn take_input(&mut self, page: &str, sent: Option<u64>) {
        let held = self.pages.get_mut(page).expect("attached");
        held.input.extend(held.frames.drain_input());
        loop {
            let held = self.pages.get_mut(page).expect("attached");
            if sent.is_some_and(|sent| held.taken >= sent) {
                return;
            }
            let Some(event) = held.input.pop_front() else {
                // The channel was full and has dropped the rest.
                held.taken = held.taken.max(sent.unwrap_or_default());
                return;
            };
            held.taken += 1;
            use InputEvent::*;
            if matches!(event, KeyDown { .. } | KeyUp { .. } | ImeUpdate { .. } | ImeCommit { .. } | ImeDismissed | PointerDown { .. } | PointerUp { .. }) {
                self.yield_others(page);
            }
            self.pages.get_mut(page).expect("attached").input(event, &self.limits);
        }
    }

    /// Opens a page, or the way back to one whose desktop has lost it.
    fn attach(&mut self, params: Value) -> Result<Value, Refusal> {
        let refuse = |code, message: String| Refusal::new(code, message);
        let failed = |error: &dyn std::fmt::Display| refuse(INTERNAL_ERROR, format!("the page could not be opened: {error}"));
        let asked: Attach = serde_json::from_value(params).map_err(|_| refuse(INVALID_PARAMS, "url (with pageId and engine) expected".into()))?;
        let ours = if self.shows == Shows::Web { "the web" } else { "this computer" };
        if asked.engine != self.kind {
            return Err(refuse(INVALID_PARAMS, format!("this engine shows pages of {ours}")));
        }
        if asked.agent && (asked.page_id.is_some() || (self.kind != Kind::Here && !self.kind.agent())) {
            return Err(Refusal::gone());
        }
        let agent_name = asked.page_id.as_ref().is_some_and(|id| id.starts_with("agent-"));
        let known = asked.page_id.filter(|id| self.pages.contains_key(id));
        if (agent_name || self.kind.agent()) && !asked.agent && known.is_none() {
            return Err(Refusal::gone());
        }
        let page = match &known {
            Some(id) => id.clone(),
            None if asked.agent => format!("agent-{}", random().map_err(|error| failed(&error))?),
            None => random().map_err(|error| failed(&error))?,
        };
        self.links += 1;
        let (number, post, name) = (self.links, self.post.clone(), page.clone());
        // Waiting in a thread of the link when the queue is full holds up that one desktop.
        let link = (!asked.agent)
            .then(|| {
                PageServer::start(move |heard| {
                    let _ = post.send(Wake::Link { page: name.clone(), link: number, heard });
                })
            })
            .transpose()
            .map_err(|error| failed(&error))?;
        // The core discards these two strings. Empty strings cannot name a listener or authenticate a desktop.
        let answer = match &link {
            Some(link) => json!({"pageId":page,"address":link.address().to_string(),"token":link.token()}),
            None => json!({"pageId":page,"address":"","token":""}),
        };
        let until = link.as_ref().map(|_| Instant::now() + self.limits.alone);
        if let Some(held) = known.and_then(|id| self.pages.get_mut(&id)) {
            // Whoever comes last has the page. The link before it closes as it is dropped.
            held.unshare(&mut self.core, Some("closed"));
            held.detach(&self.limits);
            (held.link, held.number, held.until) = (link, number, until);
            return Ok(answer);
        }
        let url = Url::parse(&asked.url).ok().filter(|url| self.shows.takes(url));
        let url = url.ok_or_else(|| refuse(INVALID_PARAMS, format!("the address is not one of {ours}")))?;
        let limit = if asked.agent { 24 } else { self.limits.pages };
        if self.pages.values().filter(|held| (held.owner == Owner::Agent) == asked.agent).count() >= limit {
            return Err(refuse(INTERNAL_ERROR, "too many pages are open".into()));
        }
        // Whoever knows the name could read the frames, so it is no other name of the page.
        let name = format!("engine-{}-{}", std::process::id(), random().map_err(|error| failed(&error))?);
        let frames = FrameWriter::create(&self.frames, &name, self.limits.frame.0, self.limits.frame.1).map_err(|error| failed(&error))?;
        let tell = if asked.agent { Tell::agent(self.shows).map_err(|error| failed(&error))? } else { Tell::of(self.shows) };
        let facts = Facts { url: url.to_string(), loading: true, ..Facts::default() };
        tell.facts(|known| known.clone_from(&facts));
        let opened = self.engine.open(&url, tell.clone()).map_err(|error| failed(&error))?;
        let mut held = Held {
            composing: false,
            quiet_at: None,
            owner: if asked.agent { Owner::Agent } else { Owner::Person },
            zoom: 100,
            size: agent::SIZE,
            agent: asked.agent.then(|| Agent::new(&page, &facts)),
            shows: self.shows,
            page: opened,
            tell,
            name,
            frames,
            input: VecDeque::new(),
            taken: 0,
            link,
            number,
            until,
            visible: false,
            beat: Instant::now(),
            heard: Instant::now(),
            sized: false,
            broken: false,
            astray: None,
            echo: None,
            facts,
            cursor: None,
            caret: None,
            extent: None,
            dialogs: Vec::new(),
            open: Vec::new(),
            missed: None,
        };
        if asked.agent {
            held.sized = true;
            held.page.resize(agent::SIZE);
            held.page.visible(true);
            held.page.focus(true);
        }
        self.pages.insert(page, held);
        Ok(answer)
    }
}

impl<P: Page> Held<P> {
    fn attached(&self) -> bool {
        self.link.is_some() && self.until.is_none()
    }

    fn detach(&mut self, limits: &Limits) {
        self.link = None;
        self.composing = false;
        self.until = (self.owner == Owner::Person).then(|| Instant::now() + limits.alone);
        self.leaves();
        self.tell.desktop(false);
        self.visible = false;
        self.page.visible(self.owner == Owner::Agent);
        self.page.focus(self.owner == Owner::Agent);
        if let Some(agent) = &mut self.agent {
            agent.desktop(false);
        }
    }

    fn share(&mut self, page: &str, origin: &str) -> Result<Value, Refusal> {
        if self.owner != Owner::Person
            || !self.attached()
            || self.broken
            || self.astray.is_some()
            || self.agent.is_some()
            || self.facts.missing.is_some()
            || !agent::same_origin(&json!(self.facts.url), origin)
            || !self.tell.share(origin)
        {
            return Err(Refusal::new(-32011, "the tab is not available to share at this origin"));
        }
        let mut agent = Agent::new(page, &self.facts);
        agent.origin = Some(origin.into());
        agent.size = self.size;
        agent.facts["actor"] = json!("person");
        agent.update(&self.facts, self.tell.generation());
        agent.desktop(true);
        agent.person(&ToEngine::Visible { on: self.visible });
        agent.person(&ToEngine::Zoom { percent: self.zoom });
        for dialog in &self.dialogs {
            agent.message(&ToDesktop::Dialog(dialog.clone()));
        }
        self.page.sharing(Some(origin));
        let result = json!({"facts":agent.facts});
        self.agent = Some(agent);
        Ok(result)
    }

    fn unshare(&mut self, core: &mut Core, reason: Option<&str>) {
        if self.owner != Owner::Person {
            return;
        }
        let Some(mut agent) = self.agent.take() else { return };
        agent.release(&mut self.page, &self.tell);
        self.page.sharing(None);
        self.tell.unshare();
        if let Some(reason) = reason {
            core.notify(json!({"method":"host/browser/page/shareEnded","params":{"pageId":agent.facts["pageId"],"reason":reason}}));
        }
        agent.close(core);
    }

    fn check_share(&mut self, core: &mut Core) {
        if self.tell.left() {
            self.unshare(core, Some("left"));
        }
    }

    fn drive(&mut self, core: &mut Core, keyboard: agent::Keyboard) {
        self.check_share(core);
        let Some(agent) = &mut self.agent else { return };
        let answer = agent.turn(
            &mut agent::View {
                page: &mut self.page,
                tell: &self.tell,
                frames: &mut self.frames,
                dialogs: &mut self.dialogs,
                shows: self.shows,
                blocked: self.astray.is_some() || self.broken,
            },
            keyboard,
        );
        if self.tell.left() {
            self.unshare(core, Some("left"));
            for (id, _) in answer {
                core.answer(&id, Err(Refusal::gone()));
            }
            return;
        }
        agent.flush(core);
        for id in std::mem::take(&mut agent.gone) {
            self.say(&ToDesktop::DialogGone { id });
        }
        for (id, result) in answer {
            core.answer(&id, result);
        }
    }

    /// Whether a person sees it: it has a desktop, which shows it.
    fn shown(&self) -> bool {
        self.visible && self.attached()
    }

    /// Answers whether the desktop hears it.
    fn say(&mut self, message: &ToDesktop) -> bool {
        // Without a desktop there is nobody to tell, and one that comes is told what still counts. It hears `ready` before all else.
        if !self.attached() {
            if matches!(message, ToDesktop::Elsewhere { .. } | ToDesktop::Failed { .. }) {
                self.missed = Some(message.clone());
            }
            return false;
        }
        let sent = self.link.as_ref().expect("attached").send(message);
        if sent == Err(SendError::TooLong) {
            eprintln!("a page said more than its link takes at once");
        }
        sent.is_ok()
    }

    /// The desktop has gone, and nobody answers what was open there.
    fn leaves(&mut self) {
        for id in std::mem::take(&mut self.open) {
            self.page.leave(id);
        }
    }

    /// Whether this one was open. It is answered once.
    fn closes(&mut self, id: u64) -> bool {
        let at = self.open.iter().position(|open| *open == id);
        at.map(|at| self.open.remove(at)).is_some()
    }

    fn show(&mut self, on: bool) {
        if self.visible != on {
            self.visible = on;
            self.tell.desktop(on);
            self.page.visible(on || self.owner == Owner::Agent);
        }
    }

    /// A desktop is there: it learns where the frames are and all that is known.
    fn greet(&mut self, id: &str, limits: &Limits) {
        self.until = None;
        if let Some(agent) = &mut self.agent {
            agent.desktop(true);
        }
        // What the one before it left. This one does not know the channel's name yet.
        self.frames.drain_input();
        self.input.clear();
        self.taken = 0;
        let (max_width, max_height) = limits.frame;
        self.say(&ToDesktop::Ready { page_id: id.into(), frames: self.name.clone(), max_width, max_height });
        self.say(&ToDesktop::Facts(self.facts.clone()));
        let known = [self.cursor.clone(), self.caret.clone(), self.extent.clone(), self.missed.take()].into_iter().flatten();
        for message in known.chain(self.dialogs.clone().into_iter().map(ToDesktop::Dialog)) {
            self.say(&message);
        }
        self.show(true);
        self.frames.heartbeat();
        self.beat = Instant::now() + limits.beat;
    }

    fn obey(&mut self, message: ToEngine) {
        if let Some(agent) = &mut self.agent {
            agent.person(&message);
        }
        match message {
            ToEngine::Navigate { url } => match Url::parse(&url).map(|url| (self.shows.place(&url), url)) {
                Ok((Place::Here, url)) => {
                    self.broken = false;
                    self.page.navigate(&url);
                }
                Ok((Place::Elsewhere, url)) => {
                    self.say(&ToDesktop::Elsewhere { url: url.into() });
                }
                Ok((Place::Nowhere, _)) | Err(_) => {
                    self.say(&ToDesktop::Failed { url, why: "this is no address of a page".into() });
                }
            },
            ToEngine::Back => self.page.back(),
            ToEngine::Forward => self.page.forward(),
            ToEngine::Reload => {
                self.broken = false;
                self.page.reload();
            }
            ToEngine::Stop => self.page.stop(),
            ToEngine::Visible { on } => self.show(on),
            ToEngine::Focus { on } => {
                if !on {
                    self.composing = false;
                }
                self.page.focus(on);
            }
            ToEngine::Paste { text } => {
                if self.astray.is_none() {
                    self.quiet_at = Some(Instant::now() + Duration::from_secs(1));
                    self.tell.mark_edit();
                    self.page.paste(text);
                }
            }
            ToEngine::Answer { id, accept, text } => {
                if let Some(at) = self.dialogs.iter().position(|dialog| dialog.id == id) {
                    self.dialogs.remove(at);
                    self.page.answer(id, accept, text);
                }
            }
            ToEngine::Choose { id, options } => {
                if self.closes(id) {
                    self.page.choose(id, options.into_iter().map(|option| option as usize).collect());
                }
            }
            ToEngine::Picked { id, paths } => {
                if self.closes(id) {
                    if !paths.is_empty() {
                        self.tell.mark_edit();
                    }
                    self.page.pick(id, paths.into_iter().map(PathBuf::from).collect());
                }
            }
            ToEngine::Edit { id, edit } => {
                if self.closes(id) {
                    self.page.edit(id, edit);
                }
            }
            ToEngine::Leave { id } => {
                if self.closes(id) {
                    self.page.leave(id);
                }
            }
            ToEngine::ScrollTo { x, y } => {
                if x.is_finite() && y.is_finite() && self.astray.is_none() {
                    self.page.scroll_to(x.max(0.), y.max(0.));
                }
            }
            ToEngine::Zoom { percent } => {
                self.zoom = percent.clamp(*SIZES.start(), *SIZES.end());
                self.page.zoom(self.zoom);
            }
            // Not for the page.
            ToEngine::Input { .. } | ToEngine::Close | ToEngine::Hello { .. } | ToEngine::Unknown => {}
        }
    }

    fn input(&mut self, event: InputEvent, limits: &Limits) {
        if let InputEvent::Resize { width, height, scale_milli } = event {
            self.sized = true;
            let scale = if scale_milli == 0 { 1. } else { scale_milli.clamp(250, 8000) as f32 / 1000. };
            let size = Size { width: width.clamp(1, limits.frame.0), height: height.clamp(1, limits.frame.1), scale };
            if let Some(agent) = &mut self.agent {
                agent.size = size;
            }
            self.size = size;
            self.page.resize(size);
        } else if matches!(event, InputEvent::DialogEdit { .. }) {
            if let Some(agent) = &mut self.agent {
                agent.touch(&event);
            }
        } else if let Some(event) = named(event)
            && self.astray.is_none()
        {
            if let Some(agent) = &mut self.agent {
                agent.touch(&event);
            }
            use InputEvent::*;
            if matches!(event, KeyDown { .. } | KeyUp { .. } | ImeUpdate { .. } | ImeCommit { .. } | ImeDismissed) {
                self.quiet_at = Some(Instant::now() + Duration::from_secs(1));
                if edits(&event, self.caret.is_some()) {
                    self.tell.mark_edit();
                }
                match &event {
                    ImeUpdate { text, .. } => self.composing = !text.is_empty(),
                    ImeCommit { .. } | ImeDismissed => self.composing = false,
                    _ => {}
                }
            }
            self.page.input(event);
        }
    }

    /// Passes on what the page said, paints it if a person sees it, and shows that it lives.
    fn tend(&mut self, limits: &Limits) {
        let now = Instant::now();
        if self.tell.waits() {
            // Nor is it painted before it was heard, for it may be where nobody is to see it.
            if self.heard > now && self.agent.as_ref().is_none_or(|agent| !agent.busy()) {
                return;
            }
            self.heard = now + HEARD;
        }
        self.pass_on();
        if !self.shown() || self.agent.as_ref().is_some_and(Agent::capturing) {
            return;
        }
        let painted = if self.broken || !self.sized || self.astray.is_some() { Ok(Painted::Nothing) } else { self.page.paint(&mut self.frames) };
        match painted {
            // A frame says as much.
            Ok(Painted::Frame) => {
                self.beat = now + limits.beat;
            }
            Ok(Painted::Nothing) => {}
            Err(error) => {
                self.broken = true;
                self.tell.failed(&error.0);
            }
        }
        if self.beat <= now {
            self.frames.heartbeat();
            self.beat = now + limits.beat;
        }
        self.pass_on();
    }

    fn pass_on(&mut self) {
        // Leaving an address may make the page say more. What it says after a few rounds waits for the next turn.
        for _ in 0..4 {
            let (facts, said) = self.tell.take();
            if facts.is_none() && said.is_empty() {
                return;
            }
            if let Some(facts) = facts {
                self.believe(facts);
            }
            for message in said {
                let opens = question(&message).filter(|_| !matches!(message, ToDesktop::Dialog(_)));
                if self.astray.is_some() && !matches!(message, ToDesktop::Failed { .. }) {
                    // Nobody sees who asks. A script that waits is told no.
                    if let ToDesktop::Dialog(dialog) = message {
                        self.page.answer(dialog.id, false, None);
                    } else if let Some(id) = opens {
                        self.page.leave(id);
                    }
                    continue;
                }
                if let Some(agent) = &mut self.agent {
                    agent.message(&message);
                    if !self.attached() && matches!(message, ToDesktop::Elsewhere { .. } | ToDesktop::Open { .. }) {
                        continue;
                    }
                }
                if let Some(id) = opens {
                    // The person has pressed something and gone to another tab.
                    if self.shown() && self.say(&message) {
                        self.open.push(id);
                    } else {
                        self.page.leave(id);
                    }
                    continue;
                }
                match &message {
                    ToDesktop::Cursor { .. } => self.cursor = Some(message.clone()),
                    ToDesktop::Caret { .. } => self.caret = Some(message.clone()),
                    ToDesktop::CaretGone => self.caret = None,
                    ToDesktop::Extent(_) => self.extent = Some(message.clone()),
                    ToDesktop::Dialog(dialog) => self.dialogs.push(dialog.clone()),
                    ToDesktop::DialogGone { id } => {
                        self.dialogs.retain(|dialog| dialog.id != *id);
                        self.closes(*id);
                    }
                    _ => {}
                }
                self.say(&message);
            }
        }
    }

    /// The second line. An engine asks before it loads an address, that of a redirect included, so none should ever be at one that is not for it. If
    /// it is, by a way that nobody has thought of, the page is not shown. It goes back where it came from, and the desktop hears of the address.
    fn believe(&mut self, mut facts: Facts) {
        let url = Url::parse(&facts.url).ok();
        if url.as_ref().is_some_and(|url| self.shows.takes(url)) {
            let now = Instant::now();
            if self.astray.take().is_some() {
                self.echo = Some(now + ECHO);
                if self.facts.url != facts.url {
                    self.facts = Facts { url: facts.url.clone(), ..Facts::default() };
                }
            }
            if self.facts.url == facts.url && self.echo.is_some_and(|until| until > now) {
                (facts.title, facts.icon, facts.loading) = (self.facts.title.clone(), self.facts.icon.clone(), false);
                self.tell.facts(|known| known.clone_from(&facts));
            }
            if let Some(agent) = &mut self.agent {
                agent.update(&facts, self.tell.generation());
            }
            self.facts = facts;
            self.say(&ToDesktop::Facts(self.facts.clone()));
            return;
        }
        if self.astray.as_ref() == Some(&facts.url) {
            return;
        }
        // Going back once is enough: a page that is elsewhere again has more than one step to take.
        if facts.back && self.astray.is_none() {
            self.page.back();
        } else if let Ok(nowhere) = Url::parse(NOWHERE) {
            self.page.navigate(&nowhere);
        }
        if self.astray.replace(facts.url).is_none()
            && let Some(url) = url.filter(|url| self.shows.place(url) == Place::Elsewhere)
        {
            self.say(&ToDesktop::Elsewhere { url: url.into() });
        }
    }
}

/// Whether the person may lose something with the page after this. Who scrolls or presses a button with a blank or Enter does not. In a field (`writes`)
/// these are a part of the text.
fn edits(event: &InputEvent, writes: bool) -> bool {
    match event {
        InputEvent::KeyDown { key, text, .. } => {
            matches!(key.as_str(), "Backspace" | "Delete")
                || (writes && matches!(key.as_str(), " " | "Enter"))
                || text.as_ref().is_some_and(|text| text.chars().any(|c| !c.is_control() && c != ' '))
        }
        InputEvent::ImeUpdate { .. } | InputEvent::ImeCommit { .. } => true,
        _ => false,
    }
}

/// An event as a page takes it. The channel's memory is the other program's too, so a number may be none.
fn named(event: InputEvent) -> Option<InputEvent> {
    use InputEvent::*;
    let finite = match &event {
        PointerMove { x, y } | PointerDown { x, y, .. } | PointerUp { x, y, .. } => x.is_finite() && y.is_finite(),
        Scroll { x, y, dx, dy } => [x, y, dx, dy].into_iter().all(|number| number.is_finite()),
        _ => true,
    };
    match event {
        KeyDown { key, text, modifiers } => Some(KeyDown { key: keys::name(&key).into(), text, modifiers }),
        KeyUp { key, modifiers } => Some(KeyUp { key: keys::name(&key).into(), modifiers }),
        Resize { .. } | Ping { .. } | DialogEdit { .. } => None,
        event => finite.then_some(event),
    }
}

/// A name nobody can guess, of the letters a frame channel's name may have.
pub(crate) fn random() -> Result<String, getrandom::Error> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
