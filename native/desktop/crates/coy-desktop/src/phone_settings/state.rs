//! What the page Phone knows, and what it asks of the core because of it (`reach/*`), without a window. Every step of the page is
//! here: the person's presses and the core's news come in, and what goes out is the calls to make.
//!
//! The core tells some things only in passing, so the page keeps them:
//! - Whether a pairing is under way is in no answer, only in the news of it.
//! - Why a pairing could not start is in the state for a moment alone: while access is off, the port closes again at once.
//! - A state says not how new it is. The news come in their order, so an answer counts only when none came since its question.

use std::collections::VecDeque;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};

use mixdog_app_protocol::v2::reach::{
    PairingEnd, PairingState, PairingUpdate, ReachFirewall, ReachListenerFailure, ReachListening, ReachOutside, ReachOutsideReason, ReachOutsideSettings,
    ReachOutsideState, ReachPhoneState, ReachProblem, ReachProblemReason, ReachState,
};
use serde_json::{Value, json};

use crate::widgets::Weight;

pub const PORTS: std::ops::RangeInclusive<u16> = 1024..=65535;

/// The ports that a router can have open on its other side.
pub const OUTSIDE_PORTS: std::ops::RangeInclusive<u16> = 1..=65535;

/// The core says of every removal that the disk does not have it yet, and takes it back once it has. That is no alarm before it lasts.
pub const LASTS: Duration = Duration::from_secs(2);

/// Once the port is open, the core asks Windows whether its firewall lets phones in. A core that cannot tell says nothing.
pub const ANSWERS: Duration = Duration::from_millis(1_500);

/// A state as the core sends it.
pub struct Told {
    state: ReachState,
    /// It says how it stands with other networks. A core from before does not, and the state has a default in that place.
    outside: bool,
}

impl Told {
    pub fn read(value: Value) -> Result<Told, serde_json::Error> {
        let outside = value.get("outside").is_some();
        Ok(Told { state: serde_json::from_value(value)?, outside })
    }
}

/// How a phone in another network reaches this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// Coy asks the router for a port.
    Auto,
    /// The person has forwarded this port of the router.
    Forward(u16),
    /// The person knows the address, and the port with it.
    Fixed(String),
}

impl Way {
    /// As the core writes it; `None` for one that only a newer core knows.
    fn of(text: &str) -> Option<Way> {
        match text.split_once(' ') {
            None => (text == "auto").then_some(Way::Auto),
            Some(("forward", port)) => outside_port_of(port).map(Way::Forward),
            Some(("fixed", address)) => Some(Way::Fixed(address.to_owned())),
            Some(_) => None,
        }
    }

    pub fn kind(&self) -> Kind {
        match self {
            Way::Auto => Kind::Auto,
            Way::Forward(_) => Kind::Forward,
            Way::Fixed(_) => Kind::Fixed,
        }
    }
}

impl fmt::Display for Way {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Way::Auto => f.write_str("auto"),
            Way::Forward(port) => write!(f, "forward {port}"),
            Way::Fixed(address) => write!(f, "fixed {address}"),
        }
    }
}

/// The [`Way`] without what the person has to enter for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Auto,
    Forward,
    Fixed,
}

/// What is wrong with a fixed address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// It is no address and no name.
    Form,
    /// The port is missing.
    NoPort,
    Port,
    /// It leads nowhere from the Internet.
    Home,
}

/// How it stands with other networks, while phones may come in from there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing<'a> {
    /// `router`: it is asked for a port. Otherwise only the address is looked up.
    Opening {
        router: bool,
    },
    Open(&'a str),
    Closed(ReachOutsideReason),
}

/// A change of the settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Write {
    pub enabled: Option<bool>,
    pub port: Option<u16>,
    /// The core takes the switch and the way together alone.
    pub outside: Option<ReachOutsideSettings>,
    /// The page made it, not the person: one that fails is no news to them.
    pub aside: bool,
}

/// One call to the core.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Read,
    Write(Write),
    Start,
    Cancel(String),
    Rename {
        id: String,
        name: String,
    },
    Remove(String),
    /// The list without the phone that was removed, once more to the disk.
    StoreAgain(String),
}

impl Ask {
    /// The method and its params; `look` is how the pairing screen is to look.
    pub fn call(&self, look: impl FnOnce() -> Value) -> (&'static str, Value) {
        match self {
            Ask::Read => ("reach/read", json!({})),
            Ask::Write(write) => {
                let mut params = json!({});
                if let Some(enabled) = write.enabled {
                    params["enabled"] = json!(enabled);
                }
                if let Some(port) = write.port {
                    params["port"] = json!(port);
                }
                if let Some(outside) = &write.outside {
                    params["outside"] = json!(outside);
                }
                ("reach/write", params)
            }
            Ask::Start => ("reach/pairing/start", json!({ "look": look() })),
            Ask::Cancel(id) => ("reach/pairing/cancel", json!({ "pairingId": id })),
            Ask::Rename { id, name } => ("reach/phone/rename", json!({ "id": id, "name": name })),
            // While something is unwritten, the core takes a phone that it does not know for the wish to write it.
            Ask::Remove(id) | Ask::StoreAgain(id) => ("reach/phone/remove", json!({ "id": id })),
        }
    }
}

/// Why the core did not do it: its code (empty when it gave none), and its words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refusal {
    pub code: String,
    pub text: String,
}

/// How far the person is with another phone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Rest,
    /// Windows asks about the network when a program first opens a port, in a window that would come up behind the pairing screen. So
    /// access goes on before it.
    Opening,
    /// The port is open. The person answers Windows, if it asks, and goes on.
    Firewall,
    /// The core has been asked for the pairing screen.
    Starting,
    /// The pairing screen covers the desktop.
    Open(String),
}

/// Why no phone reaches this computer, or none could be paired.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Listener {
        why: ReachListenerFailure,
        port: u16,
        detail: String,
    },
    NoAddress,
    TooMany(usize),
    /// The pairing screen did not come up, or it went away.
    Screen(String),
    /// The core is on its way out.
    Stopping,
    Other(String),
}

/// What came of what the person did last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Trouble(Trouble),
    /// The person saw other numbers on the phone.
    Different,
    /// Nobody touched the pairing screen for ten minutes.
    Idle,
    /// Another window ended the pairing, or the core did, which is on its way out.
    Ended,
    Removed(String),
    AllRemoved,
    NotRemoved {
        name: String,
        detail: String,
    },
    NotRenamed(String),
    NotSaved(String),
}

/// What the person can do about it right there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remedy {
    OtherPort,
    /// The settings as they are, to the disk.
    SaveSettings,
    /// The same, where the page shows them for the first time.
    KeepSettings,
    StoreAgain,
    RemoveAll,
    /// The pages of Windows' settings where phones are let in.
    Firewall,
}

/// A line over the page. Its text is a key of the catalogs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub id: &'static str,
    pub weight: Weight,
    pub text: &'static str,
    pub args: Vec<(&'static str, String)>,
    /// The system's own words, for whoever opens them.
    pub detail: Option<String>,
    pub remedy: Option<Remedy>,
}

impl Notice {
    fn new(id: &'static str, weight: Weight, text: &'static str) -> Self {
        Notice { id, weight, text, args: Vec::new(), detail: None, remedy: None }
    }

    fn with(mut self, name: &'static str, value: impl ToString) -> Self {
        self.args.push((name, value.to_string()));
        self
    }

    fn detail(mut self, detail: &str) -> Self {
        self.detail = Some(detail.trim().to_owned()).filter(|detail| !detail.is_empty());
        self
    }

    fn remedy(mut self, remedy: Remedy) -> Self {
        self.remedy = Some(remedy);
        self
    }
}

#[derive(Debug, Default)]
pub struct Page {
    /// What the core said last; `None` until it did.
    held: Option<ReachState>,
    /// Counts the news of the state.
    news: u64,
    /// The core did not say how it stands, and its words for it.
    unread: Option<String>,
    step: Step,
    /// The last pairing that ended. The word of its end can come before the answer that names it.
    over: Option<String>,
    /// How the listener failed while this page waited for it.
    met: Option<Trouble>,
    said: Option<Said>,
    /// One is written after the other; the first is on its way.
    writes: VecDeque<Write>,
    /// The phones whose removal is on its way, with their names.
    removing: Vec<(String, String)>,
    /// All of them go.
    clearing: bool,
    /// Since when the port is open for the pairing that Windows is to be asked about first.
    opened: Option<Instant>,
    /// The firewall let nobody in while the pairing screen was up, as far as the core has said.
    shut: bool,
    /// So it ended without a phone. The port has closed since, and the core no longer says it.
    shut_out: bool,
    /// The pairing screen came up for the pairing that is under way.
    came_up: bool,
    /// The person ended it on this page.
    given_up: bool,
    /// Access was off before the person asked for a phone, and this page turned it on.
    lent: bool,
    /// The phone that was just paired.
    fresh: Option<String>,
    /// Since when the core says that a removal is not on the disk.
    unwritten: Option<Instant>,
    /// The phone of this page's own removal that the disk refused.
    unstored: Option<String>,
    /// Since when the core says that access is off and the disk does not have that.
    unsaved: Option<Instant>,
    /// The disk refused it to this page.
    refused_off: bool,
    /// The core speaks of other networks.
    knows_outside: bool,
    /// The person has chosen a fixed address and has not entered one yet that the core takes.
    entering: bool,
    /// What is wrong with the one that they entered.
    fault: Option<Fault>,
    /// Phones could come in from other networks since access is on, and no longer can.
    shut_outside: bool,
}

impl Page {
    // ── what it knows ──

    pub fn state(&self) -> Option<&ReachState> {
        self.held.as_ref()
    }

    pub fn news(&self) -> u64 {
        self.news
    }

    pub fn unread(&self) -> Option<&str> {
        self.unread.as_deref()
    }

    pub fn step(&self) -> &Step {
        &self.step
    }

    pub fn phones(&self) -> &[ReachPhoneState] {
        self.held.as_ref().map_or(&[], |held| &held.phones)
    }

    /// Whether access is on, or will be with what is on its way.
    pub fn enabled(&self) -> bool {
        let held = self.held.as_ref().is_some_and(|held| held.enabled);
        self.writes.iter().rev().find_map(|write| write.enabled).unwrap_or(held)
    }

    /// The port that holds, or will.
    pub fn port(&self) -> Option<u16> {
        let held = self.held.as_ref().map(|held| held.port);
        self.writes.iter().rev().find_map(|write| write.port).or(held)
    }

    /// The core keeps the port while a phone is on its way through it.
    pub fn port_is_free(&self) -> bool {
        self.held.is_some() && matches!(self.step, Step::Rest)
    }

    /// Whether phones may come in from other networks, and by which way, as the core writes it. Both as they will be with what is on its way.
    fn outside(&self) -> (bool, &str) {
        let waits = self.writes.iter().rev().find_map(|write| write.outside.as_ref()).map(|outside| (outside.on, outside.way.as_str()));
        waits.or_else(|| self.held.as_ref().map(|held| (held.outside.on, held.outside.way.as_str()))).unwrap_or((false, "auto"))
    }

    pub fn outside_on(&self) -> bool {
        self.outside().0
    }

    pub fn way(&self) -> Option<Way> {
        Way::of(self.outside().1)
    }

    /// The choice that is on: a fixed address also before there is one.
    pub fn kind(&self) -> Option<Kind> {
        if self.entering { Some(Kind::Fixed) } else { self.way().as_ref().map(Way::kind) }
    }

    pub fn is_entering(&self) -> bool {
        self.entering
    }

    pub fn fault(&self) -> Option<Fault> {
        self.fault
    }

    /// Other networks matter once a phone is paired and may come in at all.
    pub fn offers_outside(&self) -> bool {
        self.knows_outside && self.enabled() && !self.phones().is_empty()
    }

    pub fn standing(&self) -> Option<Standing<'_>> {
        let held = self.held.as_ref().filter(|_| self.offers_outside() && self.outside_on())?;
        // The core calls it a missing network when the port at home does not open. Why that is so stands over the page.
        if held.listener.state == ReachListening::Failed {
            return None;
        }
        // What the core said last is about the way before this one.
        let changes = self.writes.iter().any(|write| write.outside.is_some());
        Some(match (held.outside.state, &held.outside.address, held.outside.reason) {
            (ReachOutsideState::Open, Some(address), _) if !changes => Standing::Open(address),
            (ReachOutsideState::Closed, _, Some(reason)) if !changes => Standing::Closed(reason),
            _ => Standing::Opening { router: self.way() == Some(Way::Auto) },
        })
    }

    /// When a phone last came in from another network.
    pub fn last_came_at(&self) -> Option<u64> {
        self.held.as_ref()?.outside.last_came_at
    }

    /// No phone comes in from other networks, and what helps is another way.
    pub fn needs_another_way(&self) -> bool {
        matches!(self.standing(), Some(Standing::Closed(reason)) if reason != ReachOutsideReason::NoNetwork)
    }

    pub fn is_going(&self, id: &str) -> bool {
        self.removing.iter().any(|(going, _)| going == id)
    }

    pub fn is_fresh(&self, id: &str) -> bool {
        self.fresh.as_deref() == Some(id)
    }

    fn problem(&self) -> Option<&ReachProblem> {
        self.held.as_ref()?.problem.as_ref()
    }

    /// Whether another phone can be paired at all. The core refuses it without a list that it can write, and without the key that
    /// the phones it has know.
    pub fn takes_phones(&self) -> bool {
        let list = !self.problem().is_some_and(|problem| problem.reason == ReachProblemReason::PhonesUnreadable);
        self.held.is_some() && list && !matches!(self.trouble(), Some(Trouble::Listener { why: ReachListenerFailure::KeyLost, .. }))
    }

    /// When something that the disk does not have becomes an alarm, unless it comes to it before.
    pub fn alarm_at(&self) -> Option<Instant> {
        self.unwritten.into_iter().chain(self.unsaved).min().map(|since| since + LASTS)
    }

    // ── what the core says ──

    /// `reach/updated`.
    pub fn updated(&mut self, told: Told, now: Instant) -> Vec<Ask> {
        self.news += 1;
        self.take(told, now);
        self.go_on_opening(now)
    }

    /// When the firewall's answer has been waited for long enough.
    pub fn answer_due(&self) -> Option<Instant> {
        self.opened.map(|opened| opened + ANSWERS)
    }

    /// That time has come.
    pub fn waited(&mut self, now: Instant) -> Vec<Ask> {
        self.go_on_opening(now)
    }

    fn take(&mut self, Told { state, outside }: Told, now: Instant) {
        if let Some(trouble) = failure(&state) {
            if matches!(self.step, Step::Opening | Step::Starting) || matches!(self.step, Step::Open(_)) && !self.came_up {
                self.met = Some(trouble);
            } else if let Some(Said::Trouble(said @ Trouble::Listener { .. })) = &mut self.said {
                // The refusal may come first, and it does not say why.
                *said = trouble;
            }
        }
        match (state.listener.firewall, &self.step) {
            (Some(ReachFirewall::Allowed), _) => (self.shut, self.shut_out) = (false, false),
            // Before the pairing screen the person may not have answered Windows yet.
            (Some(ReachFirewall::Blocked), Step::Starting | Step::Open(_)) => self.shut = true,
            _ => {}
        }
        let unwritten = state.problem.as_ref().is_some_and(|problem| problem.reason == ReachProblemReason::PhonesUnwritten);
        self.unwritten = unwritten.then(|| self.unwritten.unwrap_or(now));
        // Off counts at once. Whoever turned it off for a phone that was stolen must hear that a restart would turn it on again. Without
        // a phone in the list nobody could come in then.
        let settings = state.problem.as_ref().is_some_and(|problem| problem.reason == ReachProblemReason::SettingsUnwritten);
        let unsaved = settings && !state.enabled && !state.phones.is_empty();
        self.unsaved = unsaved.then(|| self.unsaved.unwrap_or(now));
        self.refused_off &= unsaved;
        self.knows_outside = outside;
        let was_open = self.held.as_ref().is_some_and(|held| held.enabled && held.outside.on);
        self.shut_outside = state.enabled && !state.outside.on && (self.shut_outside || was_open);
        if state.problem.is_none() {
            self.unstored = None;
        }
        self.unread = None;
        self.held = Some(state);
    }

    /// `reach/pairing/updated`. It may be about a pairing that another window started, or one that this one lost sight of.
    pub fn pairing(&mut self, update: &PairingUpdate) -> Vec<Ask> {
        if update.state == PairingState::Open {
            (self.step, self.said, self.came_up) = (Step::Open(update.pairing_id.clone()), None, true);
            return Vec::new();
        }
        self.over = Some(update.pairing_id.clone());
        let ours = matches!(self.step, Step::Open(_) | Step::Starting);
        if ours {
            self.step = Step::Rest;
        }
        let (came_up, given_up) = (std::mem::take(&mut self.came_up), std::mem::take(&mut self.given_up));
        self.said = match update.reason {
            Some(PairingEnd::Different) => Some(Said::Different),
            Some(PairingEnd::Idle) => Some(Said::Idle),
            None => None,
            // It never came up. The page that asked for it hears why from the refusal, which may have come before; the others only this.
            Some(_) if !came_up && !ours => self.said.take(),
            // The person was at the screen, and knows.
            Some(PairingEnd::Left) => None,
            Some(_) if !came_up && !given_up => Some(Said::Trouble(self.met.take().unwrap_or(Trouble::Other(String::new())))),
            Some(PairingEnd::Screen) => Some(Said::Trouble(Trouble::Screen(String::new()))),
            Some(PairingEnd::Cancelled) => (!given_up).then_some(Said::Ended),
        };
        if let Some(phone) = &update.phone {
            self.fresh = Some(phone.id.clone());
            self.lent = false;
        }
        // Where the numbers were compared, a phone had come through.
        self.shut_out = std::mem::take(&mut self.shut) && update.phone.is_none() && update.reason != Some(PairingEnd::Different);
        self.close_if_empty()
    }

    /// The mark of the phone that was just paired has stood long enough.
    pub fn seen(&mut self, id: &str) {
        self.fresh.take_if(|fresh| fresh == id);
    }

    /// The answer to `ask`, which went out when the page had heard `news`.
    pub fn answered(&mut self, ask: &Ask, news: u64, answer: Result<Value, Refusal>, now: Instant) -> Vec<Ask> {
        if let Ok(value) = &answer
            && self.news == news
            && let Ok(told) = Told::read(value.clone())
        {
            self.take(told, now);
        }
        match (ask, answer) {
            (Ask::Read, Ok(_)) => {
                self.unread = None;
                self.close_if_empty()
            }
            (Ask::Read, Err(refusal)) => {
                self.unread = Some(refusal.text);
                Vec::new()
            }
            (Ask::Write(_), answer) => self.wrote(answer.err(), now),
            (Ask::Start, Ok(started)) => {
                let id = started["pairingId"].as_str().unwrap_or_default();
                if self.over.as_deref() != Some(id) {
                    (self.step, self.said) = (Step::Open(id.to_owned()), None);
                }
                Vec::new()
            }
            (Ask::Start, Err(refusal)) => {
                self.step = Step::Rest;
                self.said = Some(Said::Trouble(self.why_not_started(refusal)));
                self.close_if_empty()
            }
            // The word of its end comes for itself.
            (Ask::Cancel(_), Ok(_)) => Vec::new(),
            (Ask::Cancel(id), Err(_)) => {
                // It is over already, or the core is.
                if self.step == Step::Open(id.clone()) {
                    self.step = Step::Rest;
                }
                self.close_if_empty()
            }
            (Ask::Rename { .. }, answer) => {
                self.said = answer.err().map(|refusal| Said::NotRenamed(refusal.text));
                Vec::new()
            }
            (Ask::Remove(id), answer) => self.removed(id, answer.err()),
            (Ask::StoreAgain(id), answer) => {
                let refused = answer.err().is_some_and(|refusal| refusal.code != "noSuchPhone");
                self.unstored = refused.then(|| id.clone());
                Vec::new()
            }
        }
    }

    fn why_not_started(&mut self, refusal: Refusal) -> Trouble {
        // The end of the pairing may have come first, and has taken the reason.
        let met = self.met.take().or_else(|| match &self.said {
            Some(Said::Trouble(trouble @ Trouble::Listener { .. })) => Some(trouble.clone()),
            _ => None,
        });
        match refusal.code.as_str() {
            "listener" => {
                met.unwrap_or_else(|| Trouble::Listener { why: ReachListenerFailure::System, port: self.port().unwrap_or_default(), detail: refusal.text })
            }
            "noAddress" => Trouble::NoAddress,
            "tooManyPhones" => Trouble::TooMany(self.phones().len()),
            "screen" => Trouble::Screen(refusal.text),
            "stopping" => Trouble::Stopping,
            _ => Trouble::Other(refusal.text),
        }
    }

    fn wrote(&mut self, refusal: Option<Refusal>, now: Instant) -> Vec<Ask> {
        let write = self.writes.pop_front().unwrap_or_default();
        let mut asks = Vec::new();
        if let Some(refusal) = refusal {
            let off = refusal.code == "storage" && self.turns_off(&write);
            let by_hand = !write.aside;
            if off && let Some(held) = &mut self.held {
                // Access is off all the same, and the switch does not jump back. The refusal may come before the news of that.
                if write.enabled == Some(false) {
                    held.enabled = false;
                    self.refused_off = !held.phones.is_empty();
                }
                if let Some(outside) = write.outside.filter(|outside| !outside.on) {
                    self.shut_outside = held.enabled && (self.shut_outside || held.outside.on);
                    held.outside = ReachOutside { way: outside.way, last_came_at: held.outside.last_came_at, ..ReachOutside::default() };
                }
                if by_hand {
                    asks.push(Ask::Read);
                }
            } else if refusal.code == "way" && write.outside.as_ref().is_some_and(|outside| self.refused_way(&outside.way)) {
                // It is told below the field.
            } else if by_hand {
                self.said = Some(match refusal.code.as_str() {
                    "stopping" => Said::Trouble(Trouble::Stopping),
                    _ => Said::NotSaved(refusal.text),
                });
            }
            if self.step == Step::Opening {
                self.step = Step::Rest;
            }
        } else if write.outside.is_some_and(|outside| !outside.on) {
            // The disk has it. What it does not take later is something else.
            self.shut_outside = false;
        }
        match self.writes.front() {
            Some(next) => asks.push(Ask::Write(next.clone())),
            None => asks.extend(self.go_on_opening(now)),
        }
        asks
    }

    /// Whether it shuts phones out. The core does that at once, also when it cannot save it.
    fn turns_off(&self, write: &Write) -> bool {
        let shuts = |new: &ReachOutsideSettings, held: &ReachOutside| !new.on && (held.on || new.way == held.way);
        write.enabled == Some(false) || write.outside.as_ref().zip(self.held.as_ref()).is_some_and(|(new, held)| shuts(new, &held.outside))
    }

    /// The core does not take this way. Answers whether the person hears of it at the field, or has chosen another one since.
    fn refused_way(&mut self, refused: &str) -> bool {
        let held = self.held.as_ref().map_or("auto", |held| &held.outside.way);
        let mut chose_another = false;
        for next in self.writes.iter_mut().filter_map(|write| write.outside.as_mut()) {
            // The switch was pressed since, and goes with the way that holds.
            if next.way == refused { held.clone_into(&mut next.way) } else { chose_another = true }
        }
        let Some(Way::Fixed(address)) = Way::of(refused).filter(|_| !chose_another) else { return chose_another };
        self.fault = Some(if address.parse::<SocketAddr>().is_ok() { Fault::Home } else { Fault::Form });
        self.entering = true;
        true
    }

    /// The phone is out as soon as the core has heard of it, also when the disk refuses the change.
    fn removed(&mut self, id: &str, refusal: Option<Refusal>) -> Vec<Ask> {
        let name = self.removing.iter().position(|(going, _)| going == id).map(|at| self.removing.remove(at).1).unwrap_or_default();
        match refusal {
            Some(refusal) if !["storage", "noSuchPhone"].contains(&refusal.code.as_str()) && self.phones().iter().any(|phone| phone.id == id) => {
                self.clearing = false;
                self.said = Some(Said::NotRemoved { name, detail: refusal.text });
                return Vec::new();
            }
            Some(refusal) if refusal.code == "storage" => self.unstored = Some(id.to_owned()),
            _ => {}
        }
        if let Some(held) = &mut self.held {
            held.phones.retain(|phone| phone.id != id);
        }
        if !self.clearing {
            self.said = Some(Said::Removed(name));
        } else if self.removing.is_empty() {
            (self.clearing, self.said) = (false, Some(Said::AllRemoved));
        }
        self.close_if_empty()
    }

    // ── what the person does ──

    /// The link to the core is another one, or gone, and what was on its way with it.
    pub fn relink(&mut self) {
        *self = Page { news: self.news + 1, ..Page::default() };
    }

    /// News may have been missed, the end of a pairing too. Its word comes also when the page has let go of it.
    pub fn reread(&mut self) -> Ask {
        if matches!(self.step, Step::Open(_)) {
            self.step = Step::Rest;
        }
        Ask::Read
    }

    fn write(&mut self, write: Write) -> Vec<Ask> {
        self.writes.push_back(write.clone());
        if self.writes.len() == 1 { vec![Ask::Write(write)] } else { Vec::new() }
    }

    pub fn allow(&mut self, enabled: bool) -> Vec<Ask> {
        self.said = None;
        self.write(Write { enabled: Some(enabled), ..Write::default() })
    }

    pub fn set_port(&mut self, port: u16) -> Vec<Ask> {
        self.said = None;
        self.write(Write { port: Some(port), ..Write::default() })
    }

    /// The switch for other networks was pressed. It turns what the page shows, which is ahead of the core while a write is on its way: a
    /// second press counts from there.
    pub fn turn_outside(&mut self) -> Vec<Ask> {
        self.said = None;
        self.write_outside(!self.outside_on())
    }

    fn write_outside(&mut self, on: bool) -> Vec<Ask> {
        let way = self.outside().1.to_owned();
        self.write(Write { outside: Some(ReachOutsideSettings { on, way }), ..Write::default() })
    }

    /// One of the three ways. `port` and `address` stand in the fields. A way that needs a value goes to the core only with a good one.
    pub fn choose(&mut self, kind: Kind, port: &str, address: &str) -> Vec<Ask> {
        let way = match kind {
            Kind::Auto => Some(Way::Auto),
            Kind::Forward => outside_port_of(port).or(self.port()).map(Way::Forward),
            Kind::Fixed => address_of(address).ok().map(Way::Fixed),
        };
        (self.said, self.fault, self.entering) = (None, None, way.is_none());
        way.map(|way| self.go_by(way)).unwrap_or_default()
    }

    pub fn enter_address(&mut self, text: &str) -> Vec<Ask> {
        match address_of(text) {
            Ok(address) => self.go_by(Way::Fixed(address)),
            Err(fault) => {
                self.fault = Some(fault);
                Vec::new()
            }
        }
    }

    /// The person goes on typing.
    pub fn types_address(&mut self) {
        self.fault = None;
    }

    pub fn go_by(&mut self, way: Way) -> Vec<Ask> {
        (self.said, self.fault, self.entering) = (None, None, false);
        if self.way().as_ref() == Some(&way) {
            return Vec::new();
        }
        self.write(Write { outside: Some(ReachOutsideSettings { on: self.outside_on(), way: way.to_string() }), ..Write::default() })
    }

    /// Writes the settings as they are, which takes the place of a file that could not be read or written.
    pub fn save_settings(&mut self) -> Vec<Ask> {
        if self.may_open_again() { self.write_outside(false) } else { self.allow(self.enabled()) }
    }

    /// Another phone. `windows`: the system asks the person about the network, and does so once, before the first phone.
    pub fn connect(&mut self, windows: bool) -> Vec<Ask> {
        if self.step != Step::Rest || !self.takes_phones() {
            return Vec::new();
        }
        (self.said, self.met, self.opened) = (None, None, None);
        self.shut_out = false;
        if windows && self.phones().is_empty() {
            self.step = Step::Opening;
            self.lent = !self.enabled();
            return self.write(Write { enabled: Some(true), ..Write::default() });
        }
        self.start()
    }

    fn start(&mut self) -> Vec<Ask> {
        // The core says it anew only when it changes.
        self.shut = self.is_blocked();
        (self.came_up, self.given_up) = (false, false);
        self.step = Step::Starting;
        vec![Ask::Start]
    }

    /// The person has answered Windows, or it did not ask.
    pub fn go_on(&mut self) -> Vec<Ask> {
        if self.step != Step::Firewall {
            return Vec::new();
        }
        self.start()
    }

    pub fn cancel(&mut self) -> Vec<Ask> {
        match &self.step {
            Step::Opening | Step::Firewall => {
                self.step = Step::Rest;
                self.close_if_empty()
            }
            Step::Open(id) => {
                self.given_up = true;
                vec![Ask::Cancel(id.clone())]
            }
            Step::Rest | Step::Starting => Vec::new(),
        }
    }

    /// Another page is on the screen. What was said has been read.
    pub fn left(&mut self) -> Vec<Ask> {
        if matches!(self.step, Step::Opening | Step::Firewall) {
            self.step = Step::Rest;
        }
        (self.said, self.shut_out) = (None, false);
        (self.entering, self.fault) = (false, None);
        self.close_if_empty()
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Vec<Ask> {
        self.said = None;
        let name = name.trim();
        let same = self.phones().iter().any(|phone| phone.id == id && phone.name == name);
        if name.is_empty() || same { Vec::new() } else { vec![Ask::Rename { id: id.to_owned(), name: name.to_owned() }] }
    }

    /// It waits for nothing else that is on its way.
    pub fn remove(&mut self, id: &str) -> Vec<Ask> {
        self.said = None;
        let Some(phone) = self.phones().iter().find(|phone| phone.id == id && !self.is_going(id)) else { return Vec::new() };
        let going = (phone.id.clone(), phone.name.clone());
        self.removing.push(going);
        vec![Ask::Remove(id.to_owned())]
    }

    pub fn remove_all(&mut self) -> Vec<Ask> {
        let ids: Vec<String> = self.phones().iter().map(|phone| phone.id.clone()).collect();
        let asks: Vec<Ask> = ids.iter().flat_map(|id| self.remove(id)).collect();
        self.clearing = !asks.is_empty();
        asks
    }

    pub fn store_again(&mut self) -> Vec<Ask> {
        vec![Ask::StoreAgain(self.unstored.clone().unwrap_or_default())]
    }

    // ── what follows ──

    /// Once access is on, the port is open, or it is told why not. When the firewall lets phones in, Windows has nothing to ask.
    fn go_on_opening(&mut self, now: Instant) -> Vec<Ask> {
        if self.step != Step::Opening {
            self.opened = None;
            return Vec::new();
        }
        let listener = self.held.as_ref().filter(|held| held.enabled && self.writes.is_empty()).map(|held| &held.listener);
        match listener.map(|listener| (listener.state, listener.firewall)) {
            Some((ReachListening::Listening, Some(ReachFirewall::Allowed))) => {
                self.opened = None;
                self.start()
            }
            Some((ReachListening::Listening, None)) if now < *self.opened.get_or_insert(now) + ANSWERS => Vec::new(),
            Some((ReachListening::Listening, _)) => {
                (self.step, self.opened) = (Step::Firewall, None);
                Vec::new()
            }
            Some((ReachListening::Failed, _)) => {
                (self.step, self.opened) = (Step::Rest, None);
                self.said = self.held.as_ref().and_then(failure).map(Said::Trouble);
                self.close_if_empty()
            }
            _ => Vec::new(),
        }
    }

    /// Access without a phone serves nobody, and the page shows no switch for it then: it goes off. Only while the core vouches for the
    /// list: one that cannot be used may be put right, and its phones come in again as the person has it. What this page itself turned
    /// on for the pairing goes off in any case.
    ///
    /// Other networks go off too: otherwise the next phone that is paired at home would open a port to the Internet unasked.
    fn close_if_empty(&mut self) -> Vec<Ask> {
        let Some(held) = &self.held else { return Vec::new() };
        let sure = held.problem.as_ref().is_none_or(|problem| problem.reason == ReachProblemReason::PhonesUnwritten);
        let outside = (sure && self.outside_on()).then(|| ReachOutsideSettings { on: false, way: self.outside().1.to_owned() });
        if self.step == Step::Rest && held.phones.is_empty() && ((sure || self.lent) && self.enabled() || outside.is_some()) {
            self.lent = false;
            self.write(Write { enabled: Some(false), outside, aside: true, ..Write::default() })
        } else {
            Vec::new()
        }
    }

    // ── what it says ──

    /// What keeps phones out now, or kept the last one from being paired.
    fn trouble(&self) -> Option<Trouble> {
        // While a pairing opens the port, what comes of it is not known yet.
        let resting = matches!(self.step, Step::Rest);
        // A key that is lost is made anew once no phone knows the old one.
        let matters = |trouble: &Trouble| !matches!(trouble, Trouble::Listener { why: ReachListenerFailure::KeyLost, .. }) || !self.phones().is_empty();
        let now = self.held.as_ref().filter(|_| resting).and_then(failure).filter(matters);
        now.or_else(|| match &self.said {
            Some(Said::Trouble(trouble)) => Some(trouble.clone()),
            _ => None,
        })
    }

    fn is_blocked(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.listener.firewall == Some(ReachFirewall::Blocked))
    }

    /// The firewall of Windows lets no phone in. One that is there now shows that it does.
    fn is_shut(&self) -> bool {
        self.step == Step::Rest && (self.is_blocked() || self.shut_out) && !self.phones().iter().any(|phone| phone.connected)
    }

    /// A phone that was removed could come back.
    fn is_grave(&self, now: Instant) -> bool {
        self.unstored.is_some() || self.unwritten.is_some_and(|since| since + LASTS <= now)
    }

    /// Phones could come in again although access was turned off.
    fn is_unsaved(&self, now: Instant) -> bool {
        self.refused_off || self.unsaved.is_some_and(|since| since + LASTS <= now)
    }

    /// Phones could come in from other networks again although that was turned off, while those at home may. A pairing that could not save that
    /// it turned access on looks the same but for what went before.
    fn may_open_again(&self) -> bool {
        self.shut_outside && self.problem().is_some_and(|problem| problem.reason == ReachProblemReason::SettingsUnwritten)
    }

    /// What is wrong, the gravest first, and then what came of the last thing the person did.
    pub fn notices(&self, now: Instant) -> Vec<Notice> {
        use Weight::{Grave, Quiet, Warning};
        let mut notices = Vec::new();
        let problem = self.problem();
        if self.is_grave(now) {
            let detail = problem.filter(|problem| problem.reason == ReachProblemReason::PhonesUnwritten).map_or("", |problem| &problem.detail);
            let text = "A phone that was removed could get in again after Coy is restarted, because the change could not be saved. Check that the disk has \
                space, then save again.";
            notices.push(Notice::new("unwritten", Grave, text).detail(detail).remedy(Remedy::StoreAgain));
        }
        if self.is_unsaved(now) {
            let detail = problem.filter(|problem| problem.reason == ReachProblemReason::SettingsUnwritten).map_or("", |problem| &problem.detail);
            let text = "No phone can connect now, but this could not be saved, so phones could connect again after Coy is restarted. Check that the disk has \
                space, then save again.";
            notices.push(Notice::new("off-unsaved", Grave, text).detail(detail).remedy(Remedy::SaveSettings));
        }
        if self.may_open_again() {
            let text = "Phones cannot connect from other networks now, but this could not be saved, so they could connect again after Coy is restarted. \
                Check that the disk has space, then save again.";
            let detail = problem.map_or("", |problem| &problem.detail);
            notices.push(Notice::new("outside-unsaved", Grave, text).detail(detail).remedy(Remedy::SaveSettings));
        }
        if let Some(problem) = problem {
            let port = self.port().unwrap_or_default();
            let held_on = self.held.as_ref().is_some_and(|held| held.enabled);
            let notice = match problem.reason {
                ReachProblemReason::PhonesUnwritten => None,
                ReachProblemReason::PhonesDamaged => Some(Notice::new(
                    "damaged",
                    Warning,
                    "The list of paired phones is damaged, so none of them can connect. Connect your phones again. The damaged list is kept.",
                )),
                ReachProblemReason::PhonesUnreadable => Some(Notice::new(
                    "unreadable",
                    Warning,
                    "The list of paired phones cannot be read, so no phone can connect or be added. If a newer version of Coy was used on this computer, \
                    update Coy. Otherwise restart Coy.",
                )),
                ReachProblemReason::SettingsUnreadable => Some(
                    Notice::new(
                        "settings-unreadable",
                        Warning,
                        "The phone settings cannot be read, so the defaults are used: access is off, and the port is {{port}}.",
                    )
                    .with("port", port)
                    .remedy(Remedy::KeepSettings),
                ),
                // It has been told above, or is about to be.
                ReachProblemReason::SettingsUnwritten if !held_on || self.may_open_again() => None,
                ReachProblemReason::SettingsUnwritten => Some(
                    Notice::new(
                        "settings-unwritten",
                        Warning,
                        "Phones can connect now, but this setting could not be saved, so access will be off after Coy is restarted. Check that the disk has \
                        space, then save again.",
                    )
                    .remedy(Remedy::SaveSettings),
                ),
            };
            notices.extend(notice.map(|notice| notice.detail(&problem.detail)));
        }
        notices.extend(self.trouble().as_ref().map(told));
        if self.is_shut() {
            let text = "Windows Firewall keeps phones out of Coy on this network. In Windows Security, choose “Firewall & network protection”, then “Allow an \
                app through firewall”, and tick Coy for private networks. If this is your home network and Windows treats it as public, set it to private.";
            notices.push(Notice::new("firewall", Warning, text).remedy(Remedy::Firewall));
        }
        notices.extend(match &self.said {
            Some(Said::Different) => Some(Notice::new("different", Quiet, "The numbers differed, so no phone was connected.")),
            Some(Said::Idle) => Some(Notice::new("idle", Quiet, "Nothing was pressed for 10 minutes, so the pairing screen closed. No phone was connected.")),
            Some(Said::Ended) => Some(Notice::new("ended", Quiet, "The pairing was ended, so no phone was connected.")),
            Some(Said::AllRemoved) => Some(Notice::new("all-removed", Quiet, "All phones were removed. Connect them again now.")),
            Some(Said::NotRemoved { name, detail }) => {
                let text = "“{{name}}” could not be removed. Try again. To keep every phone out at once, turn off “Let phones connect”.";
                Some(Notice::new("not-removed", Warning, text).with("name", name).detail(detail))
            }
            Some(Said::NotRenamed(detail)) => Some(Notice::new("not-renamed", Warning, "The name could not be changed.").detail(detail)),
            Some(Said::NotSaved(detail)) => Some(Notice::new("not-saved", Warning, "The setting could not be saved.").detail(detail)),
            // The first is there already, and the second stands where the phone was.
            Some(Said::Trouble(_) | Said::Removed(_)) | None => None,
        });
        notices
    }

    /// The phone that was just removed, to be told where it was. Not while it could come back: then the notice of that has the word.
    pub fn just_removed(&self, now: Instant) -> Option<&str> {
        match &self.said {
            Some(Said::Removed(name)) if !self.is_grave(now) => Some(name),
            _ => None,
        }
    }
}

/// How the listener failed, when it did.
fn failure(state: &ReachState) -> Option<Trouble> {
    let listener = Some(&state.listener).filter(|listener| listener.state == ReachListening::Failed)?;
    let why = listener.reason.unwrap_or(ReachListenerFailure::System);
    Some(Trouble::Listener { why, port: state.port, detail: listener.detail.clone().unwrap_or_default() })
}

fn told(trouble: &Trouble) -> Notice {
    use Weight::Warning;
    match trouble {
        Trouble::Listener { why: ReachListenerFailure::PortTaken, port, .. } => {
            let text = "Another program uses port {{port}}, so phones cannot reach this computer. Close that program, or choose another port.";
            Notice::new("port-taken", Warning, text).with("port", port).remedy(Remedy::OtherPort)
        }
        Trouble::Listener { why: ReachListenerFailure::System, port, detail } => {
            let text =
                "Port {{port}} could not be opened, so phones cannot reach this computer. Choose another port. If that does not help, restart the computer.";
            Notice::new("port-closed", Warning, text).with("port", port).detail(detail).remedy(Remedy::OtherPort)
        }
        Trouble::Listener { why: ReachListenerFailure::KeyUnavailable, detail, .. } => {
            let text = "This computer's key could not be read from the system's password storage, so phones cannot connect. If the storage is locked, unlock \
                it, then try again.";
            Notice::new("key-unavailable", Warning, text).detail(detail)
        }
        Trouble::Listener { why: ReachListenerFailure::KeyLost, detail, .. } => {
            let text = "The key by which the paired phones know this computer is gone, so they cannot connect. Remove all phones, then connect them again.";
            Notice::new("key-lost", Warning, text).detail(detail).remedy(Remedy::RemoveAll)
        }
        Trouble::NoAddress => {
            let text = "This computer is not connected to a network. Connect it to the same network (Wi-Fi) as the phone, then try again.";
            Notice::new("no-address", Warning, text)
        }
        Trouble::TooMany(count) => {
            let text = "{{count}} phones are paired, and no more can be added. Remove one that you no longer use, then try again.";
            Notice::new("too-many", Warning, text).with("count", count)
        }
        Trouble::Screen(detail) => {
            let text = "The pairing screen could not be shown, so no phone was connected. Close programs that fill the whole screen, then try again. If that \
                does not help, restart Coy.";
            Notice::new("screen", Warning, text).detail(detail)
        }
        Trouble::Stopping => Notice::new("stopping", Warning, "Coy is shutting down, so no phone can be connected now. Start Coy again, then try again."),
        Trouble::Other(detail) => Notice::new("not-started", Warning, "The pairing could not be started. Try again.").detail(detail),
    }
}

/// Why no phone comes in from other networks, and what to do. All but the missing network name a choice by what is written on it.
pub fn closed(reason: ReachOutsideReason) -> Notice {
    let text = match reason {
        ReachOutsideReason::NoRouter => {
            "The router did not answer. Turn on UPnP in the router's settings, or forward a port yourself and choose “Port forwarding” below."
        }
        ReachOutsideReason::Refused => "The router refused to open a port. Forward one yourself in the router's settings, then choose “Port forwarding” below.",
        ReachOutsideReason::BehindAnother => {
            "Another router or your Internet provider stands in front of this router. If you have two routers, forward the port on both, then choose \
            “Port forwarding” below. Otherwise install a VPN such as Tailscale on this computer and on the phone."
        }
        ReachOutsideReason::NoNetwork => "This computer is not connected to a network.",
        ReachOutsideReason::PublicAddressUnavailable => "The public address could not be found. Enter it yourself under “Fixed address” below.",
    };
    Notice::new("outside-closed", Weight::Warning, text)
}

/// What was typed as a port that the core takes. A number that is out of the range is none: a port that is half typed must not become
/// another one.
pub fn port_of(text: &str) -> Option<u16> {
    text.trim().parse().ok().filter(|port| PORTS.contains(port))
}

/// The same for the port on the other side of the router.
pub fn outside_port_of(text: &str) -> Option<u16> {
    let text = text.trim();
    text.bytes().all(|byte| byte.is_ascii_digit()).then(|| text.parse().ok()).flatten().filter(|port| OUTSIDE_PORTS.contains(port))
}

/// What was typed as an address or a name with its port, by the rules of the core, which has the last word.
pub fn address_of(text: &str) -> Result<String, Fault> {
    let text = text.trim();
    let bare = text.strip_prefix('[').and_then(|text| text.strip_suffix(']')).unwrap_or(text);
    if let Ok(address) = text.parse::<SocketAddr>() {
        return match address {
            _ if address.port() == 0 => Err(Fault::Port),
            _ if is_home(address.ip()) => Err(Fault::Home),
            _ => Ok(address.to_string()),
        };
    }
    if bare.parse::<IpAddr>().is_ok() || is_name(text) {
        return Err(Fault::NoPort);
    }
    let (host, port) = text.rsplit_once(':').ok_or(Fault::Form)?;
    if !is_name(host) && host.parse::<Ipv4Addr>().is_err() {
        return Err(Fault::Form);
    }
    match outside_port_of(port) {
        Some(port) => Ok(format!("{host}:{port}")),
        None if port.is_empty() => Err(Fault::NoPort),
        None => Err(Fault::Port),
    }
}

/// A name of the network. One of digits alone would be an address that is none.
fn is_name(text: &str) -> bool {
    let is_label = |label: &str| {
        let letters = label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        letters && (1..=63).contains(&label.len()) && !label.starts_with('-') && !label.ends_with('-')
    };
    text.len() <= 253 && text.bytes().any(|byte| byte.is_ascii_alphabetic()) && text.split('.').all(is_label)
}

/// An address that means something at home alone, as far as people come upon them.
fn is_home(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => {
            let shared = matches!(ip.octets(), [100, 64..=127, ..]);
            shared || ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified()
        }
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local() || ip == Ipv6Addr::LOCALHOST || ip == Ipv6Addr::UNSPECIFIED,
    }
}

/// A port to offer in the place of one that another program has.
pub fn beside(port: u16) -> u16 {
    if port < *PORTS.end() { (port + 1).max(*PORTS.start()) } else { port - 1 }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    use super::*;

    const NOW: u64 = 1_790_000_000_000;

    fn phone(id: &str, name: &str) -> Value {
        json!({ "id": id, "name": name, "model": "", "pairedAt": NOW, "connected": false })
    }

    /// The core's state with `more` in the place of what it says when nobody has touched it.
    fn state(more: Value) -> Value {
        let mut state = json!({ "enabled": false, "port": 22690, "listener": { "state": "off", "addresses": [] }, "phones": [] });
        state.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        state
    }

    fn listening() -> Value {
        json!({ "state": "listening", "addresses": ["192.168.0.7:22690"] })
    }

    /// It listens, and the firewall of Windows has this to say.
    fn behind(firewall: &str) -> Value {
        json!({ "state": "listening", "addresses": ["192.168.0.7:22690"], "firewall": firewall })
    }

    fn failed(reason: &str) -> Value {
        json!({ "state": "failed", "reason": reason, "detail": "in its own words", "addresses": [] })
    }

    fn problem(reason: &str) -> Value {
        json!({ "reason": reason, "detail": "in its own words" })
    }

    fn at() -> Instant {
        Instant::now()
    }

    impl Page {
        /// The page has read `more` of the core.
        fn of(more: Value) -> (Page, Vec<Ask>) {
            let mut page = Page::default();
            assert_eq!(page.reread(), Ask::Read);
            let asks = page.hears(&Ask::Read, Ok(state(more)));
            (page, asks)
        }

        fn known(more: Value) -> Page {
            let (page, asks) = Page::of(more);
            assert_eq!(asks, []);
            page
        }

        /// The answer to a question that was asked just now.
        fn hears(&mut self, ask: &Ask, answer: Result<Value, Refusal>) -> Vec<Ask> {
            self.answered(ask, self.news, answer, at())
        }

        fn news_of(&mut self, more: Value) -> Vec<Ask> {
            self.updated(Told::read(state(more)).unwrap(), at())
        }

        fn pairing_is(&mut self, update: Value) -> Vec<Ask> {
            self.pairing(&serde_json::from_value(update).unwrap())
        }

        fn says(&self) -> Vec<&'static str> {
            self.notices(at()).iter().map(|notice| notice.id).collect()
        }
    }

    fn refused(code: &str) -> Refusal {
        Refusal { code: code.to_owned(), text: "in its own words".to_owned() }
    }

    fn started(id: &str) -> Result<Value, Refusal> {
        Ok(json!({ "pairingId": id }))
    }

    const OFF: Ask = Ask::Write(Write { enabled: Some(false), port: None, outside: None, aside: true });
    const ON: Ask = Ask::Write(Write { enabled: Some(true), port: None, outside: None, aside: false });

    // ── the state ──

    #[test]
    fn an_answer_counts_only_when_no_news_came_since_its_question() {
        let mut page = Page::known(json!({}));
        let before = page.news();
        page.news_of(json!({ "phones": [phone("a", "One")] }));
        page.answered(&Ask::Read, before, Ok(state(json!({}))), at());
        assert_eq!(page.phones().len(), 1, "the answer may be older than the news");
        page.hears(&Ask::Read, Ok(state(json!({ "phones": [phone("a", "One"), phone("b", "Two")] }))));
        assert_eq!(page.phones().len(), 2);
    }

    #[test]
    fn a_state_that_cannot_be_read_is_told_and_forgotten_with_the_next() {
        let mut page = Page::default();
        assert!(page.state().is_none() && page.unread().is_none(), "nobody has asked yet");
        page.hears(&Ask::Read, Err(refused("")));
        assert_eq!((page.unread(), page.state()), (Some("in its own words"), None));
        assert!(page.connect(false).is_empty(), "an older core can pair nobody");
        page.hears(&Ask::Read, Ok(state(json!({}))));
        assert!(page.unread().is_none() && page.state().is_some());
        page.relink();
        assert!(page.state().is_none(), "another core has other phones");
    }

    // ── pairing ──

    #[test]
    fn the_first_phone_takes_one_press_and_no_step_of_windows_elsewhere() {
        let mut page = Page::known(json!({}));
        assert_eq!(page.connect(false), [Ask::Start]);
        assert_eq!(page.connect(false), [], "a second press does nothing");
        assert_eq!(page.step(), &Step::Starting);
        page.hears(&Ask::Start, started("p"));
        assert_eq!(page.step(), &Step::Open("p".into()));
        page.pairing_is(json!({ "pairingId": "p", "state": "open" }));
        page.news_of(json!({ "enabled": true, "listener": listening(), "phones": [phone("a", "One")] }));
        let asks = page.pairing_is(json!({ "pairingId": "p", "state": "paired", "phone": { "id": "a", "name": "One", "model": "" } }));
        assert_eq!((asks, page.step()), (vec![], &Step::Rest), "access stays on for it");
        assert!(page.is_fresh("a") && page.says().is_empty());
        page.seen("b");
        assert!(page.is_fresh("a"));
        page.seen("a");
        assert!(!page.is_fresh("a"), "the mark goes after a moment");
    }

    #[test]
    fn windows_is_let_ask_before_the_screen_is_covered() {
        let mut page = Page::known(json!({}));
        assert_eq!(page.connect(true), [ON]);
        assert!(page.go_on().is_empty(), "not before the port is open");
        // The answer comes before the port does.
        assert_eq!(page.hears(&ON, Ok(state(json!({ "enabled": true })))), []);
        assert_eq!(page.step(), &Step::Opening);
        page.news_of(json!({ "enabled": true, "listener": behind("blocked") }));
        assert_eq!(page.step(), &Step::Firewall);
        assert_eq!(page.go_on(), [Ask::Start], "only this starts the pairing");
        assert_eq!(page.step(), &Step::Starting);
        // With a phone in the list Windows has been answered.
        let mut page = Page::known(json!({ "phones": [phone("a", "One")] }));
        assert_eq!(page.connect(true), [Ask::Start]);
    }

    #[test]
    fn the_port_may_open_before_the_answer_comes() {
        let mut page = Page::known(json!({}));
        page.connect(true);
        let asked = page.news();
        page.news_of(json!({ "enabled": true, "listener": behind("blocked") }));
        assert_eq!(page.step(), &Step::Opening, "the core may still refuse to keep the setting");
        page.answered(&ON, asked, Ok(state(json!({}))), at());
        assert_eq!(page.step(), &Step::Firewall);
    }

    #[test]
    fn where_the_firewall_lets_phones_in_windows_has_nothing_to_ask() {
        let mut page = Page::known(json!({}));
        page.connect(true);
        assert_eq!(page.hears(&ON, Ok(state(json!({ "enabled": true, "listener": listening() })))), []);
        assert_eq!(page.step(), &Step::Opening, "the core has yet to ask the firewall");
        assert_eq!(page.news_of(json!({ "enabled": true, "listener": behind("allowed") })), [Ask::Start]);
        assert_eq!(page.step(), &Step::Starting);
        page.hears(&Ask::Start, started("p"));
        assert_eq!(page.pairing_is(json!({ "pairingId": "p", "state": "ended", "reason": "left" })), [OFF]);
        assert!(page.says().is_empty());
        // The person allows it during the step. They go on when they are ready.
        page.news_of(json!({}));
        page.hears(&OFF, Ok(state(json!({}))));
        page.connect(true);
        page.hears(&ON, Ok(state(json!({ "enabled": true, "listener": behind("blocked") }))));
        assert_eq!(page.news_of(json!({ "enabled": true, "listener": behind("allowed") })), []);
        assert_eq!(page.step(), &Step::Firewall);
    }

    #[test]
    fn a_core_that_cannot_tell_is_not_waited_for_long() {
        let mut page = Page::known(json!({}));
        page.connect(true);
        assert_eq!(page.answer_due(), None, "the port is not open yet");
        page.hears(&ON, Ok(state(json!({ "enabled": true, "listener": listening() }))));
        let due = page.answer_due().unwrap();
        assert_eq!(page.waited(due - Duration::from_millis(1)), []);
        assert_eq!(page.step(), &Step::Opening);
        assert_eq!(page.waited(due), []);
        assert_eq!((page.step(), page.answer_due()), (&Step::Firewall, None));
        // Canceled meanwhile, the time says nothing any more.
        let mut page = Page::known(json!({}));
        page.connect(true);
        page.hears(&ON, Ok(state(json!({ "enabled": true, "listener": listening() }))));
        page.cancel();
        assert_eq!(page.waited(due + ANSWERS), []);
        assert_eq!((page.step(), page.answer_due()), (&Step::Rest, None));
    }

    #[test]
    fn a_firewall_that_keeps_phones_out_is_told_with_what_to_do() {
        let there = |connected: bool| json!([{ "id": "a", "name": "One", "model": "", "pairedAt": NOW, "connected": connected }]);
        let mut page = Page::known(json!({ "enabled": true, "listener": behind("blocked"), "phones": there(false) }));
        let notice = page.notices(at()).remove(0);
        assert_eq!((notice.id, notice.weight, notice.remedy), ("firewall", Weight::Warning, Some(Remedy::Firewall)));
        page.news_of(json!({ "enabled": true, "listener": behind("blocked"), "phones": there(true) }));
        assert!(page.says().is_empty(), "a phone that is there has come through");
        for listener in [behind("allowed"), listening()] {
            page.news_of(json!({ "enabled": true, "listener": listener, "phones": there(false) }));
            assert!(page.says().is_empty());
        }
    }

    /// The port closes with a pairing that brought no phone, and the core has nothing more to say of the firewall then.
    #[test]
    fn a_pairing_that_the_firewall_kept_phones_from_says_so_afterwards() {
        let ends = |firewall: &str, reason: &str| {
            let mut page = Page::known(json!({}));
            page.connect(true);
            page.hears(&ON, Ok(state(json!({ "enabled": true, "listener": behind("blocked") }))));
            assert!(page.says().is_empty(), "the person may not have answered Windows yet");
            page.go_on();
            page.hears(&Ask::Start, started("p"));
            page.news_of(json!({ "enabled": true, "listener": behind(firewall) }));
            assert!(page.says().is_empty());
            page.pairing_is(json!({ "pairingId": "p", "state": "ended", "reason": reason }));
            page.news_of(json!({}));
            page
        };
        let mut page = ends("blocked", "left");
        assert_eq!(page.says(), ["firewall"]);
        page.left();
        assert!(page.says().is_empty(), "it has been read");
        assert_eq!(ends("blocked", "idle").says(), ["firewall", "idle"]);
        assert_eq!(ends("blocked", "different").says(), ["different"], "a phone had come through");
        assert!(ends("allowed", "left").says().is_empty());
        let mut page = ends("blocked", "left");
        page.connect(true);
        assert!(page.says().is_empty(), "the next try begins anew");
    }

    #[test]
    fn access_goes_off_again_with_every_way_out_that_leaves_no_phone() {
        let open = json!({ "enabled": true, "listener": behind("blocked") });
        let at_the_firewall = || {
            let mut page = Page::known(json!({}));
            page.connect(true);
            page.hears(&ON, Ok(state(open.clone())));
            assert_eq!(page.step(), &Step::Firewall);
            page
        };
        let mut page = at_the_firewall();
        assert_eq!((page.cancel(), page.step()), (vec![OFF], &Step::Rest));
        assert_eq!(page.left(), [], "once is enough");
        assert_eq!(at_the_firewall().left(), [OFF], "another page is shown");
        for reason in ["left", "different", "idle", "cancelled", "screen"] {
            let mut page = at_the_firewall();
            page.go_on();
            page.hears(&Ask::Start, started("p"));
            assert_eq!(page.left(), [], "the pairing goes on whatever page is shown");
            assert_eq!(page.pairing_is(json!({ "pairingId": "p", "state": "ended", "reason": reason })), [OFF], "{reason}");
        }
        let mut page = at_the_firewall();
        page.go_on();
        assert_eq!(page.hears(&Ask::Start, Err(refused("noAddress"))), [OFF]);
        // Coy was closed in the middle of it.
        assert_eq!(Page::of(open).1, [OFF]);
        // With a phone it is the person's own.
        assert_eq!(Page::of(json!({ "enabled": true, "listener": listening(), "phones": [phone("a", "One")] })).1, []);
    }

    /// An empty list means nobody is paired only when the core vouches for it.
    #[test]
    fn access_stays_as_it_is_while_nobody_knows_who_is_paired() {
        let ends = ["left", "different", "idle", "cancelled", "screen"].map(|reason| json!({ "pairingId": "p", "state": "ended", "reason": reason }));
        let whatever_happens = |page: &mut Page| {
            let mut asks = page.left();
            asks.extend(page.cancel());
            asks.extend(ends.iter().flat_map(|end| page.pairing_is(end.clone())).collect::<Vec<_>>());
            asks.extend(page.hears(&Ask::Start, Err(refused("noAddress"))));
            asks.extend(page.hears(&Ask::Cancel("p".into()), Err(refused("noSuchPairing"))));
            asks.extend(page.waited(at()));
            asks.retain(|ask| matches!(ask, Ask::Write(_)));
            asks
        };
        assert_eq!(whatever_happens(&mut Page::default()), [], "before the first state");
        let mut page = Page::default();
        page.hears(&Ask::Read, Err(refused("")));
        assert_eq!(whatever_happens(&mut page), [], "the core did not say");
        for reason in ["phonesDamaged", "phonesUnreadable", "settingsUnreadable", "settingsUnwritten"] {
            let unsure = json!({ "enabled": true, "listener": listening(), "problem": problem(reason) });
            let (mut page, asks) = Page::of(unsure.clone());
            assert_eq!((asks, page.news_of(unsure), whatever_happens(&mut page)), (vec![], vec![], vec![]), "{reason}");
        }
        assert_eq!(whatever_happens(&mut Page::known(json!({}))), [], "and it is off already");
        // On Windows the page turns access on for the pairing. That much it takes back, also beside a damaged list, and no more.
        for (was_on, back) in [(false, vec![OFF]), (true, vec![])] {
            let damaged = |enabled: bool| json!({ "enabled": enabled, "listener": behind("blocked"), "problem": problem("phonesDamaged") });
            let mut page = Page::known(damaged(was_on));
            assert_eq!(page.connect(true), [ON]);
            page.hears(&ON, Ok(state(damaged(true))));
            assert_eq!(page.step(), &Step::Firewall);
            assert_eq!(page.cancel(), back, "access was on before: {was_on}");
        }
    }

    #[test]
    fn an_end_is_told_when_the_person_does_not_know_it() {
        let ends = [("left", vec![]), ("cancelled", vec!["ended"]), ("different", vec!["different"]), ("idle", vec!["idle"]), ("screen", vec!["screen"])];
        for (reason, told) in ends {
            let mut page = Page::known(json!({}));
            page.connect(false);
            page.hears(&Ask::Start, started("p"));
            page.pairing_is(json!({ "pairingId": "p", "state": "open" }));
            page.pairing_is(json!({ "pairingId": "p", "state": "ended", "reason": reason }));
            assert_eq!((page.step(), page.says()), (&Step::Rest, told), "{reason}");
            page.connect(false);
            assert!(page.says().is_empty(), "the next try begins anew");
        }
    }

    #[test]
    fn the_end_may_come_before_the_answer_that_names_the_pairing() {
        let mut page = Page::known(json!({}));
        page.connect(false);
        page.pairing_is(json!({ "pairingId": "p", "state": "open" }));
        page.pairing_is(json!({ "pairingId": "p", "state": "ended", "reason": "idle" }));
        page.hears(&Ask::Start, started("p"));
        assert_eq!((page.step(), page.says()), (&Step::Rest, vec!["idle"]));
    }

    #[test]
    fn a_pairing_of_another_window_is_seen_here_too() {
        let mut page = Page::known(json!({ "phones": [phone("a", "One")] }));
        page.pairing_is(json!({ "pairingId": "q", "state": "open" }));
        assert_eq!(page.step(), &Step::Open("q".into()));
        assert!(!page.port_is_free(), "the code names the port");
        assert_eq!(page.cancel(), [Ask::Cancel("q".into())]);
        page.hears(&Ask::Cancel("q".into()), Ok(json!({})));
        assert_eq!(page.step(), &Step::Open("q".into()), "until its screen is gone");
        page.pairing_is(json!({ "pairingId": "q", "state": "ended", "reason": "cancelled" }));
        assert_eq!((page.step(), page.port_is_free()), (&Step::Rest, true));
        assert!(page.says().is_empty(), "the person pressed it here");
    }

    #[test]
    fn a_pairing_whose_end_was_missed_does_not_stay_on_the_page() {
        let mut page = Page::known(json!({}));
        page.pairing_is(json!({ "pairingId": "p", "state": "open" }));
        page.hears(&Ask::Cancel("p".into()), Err(refused("noSuchPairing")));
        assert_eq!((page.step(), page.says()), (&Step::Rest, vec![]));
        page.pairing_is(json!({ "pairingId": "p", "state": "open" }));
        page.reread();
        assert_eq!(page.step(), &Step::Rest, "after the link was lost nobody knows");
        page.pairing_is(json!({ "pairingId": "p", "state": "ended", "reason": "different" }));
        assert_eq!(page.says(), ["different"], "and its end is still told");
    }

    /// The core ends every pairing that it has given an id to, also one that failed before its screen was there.
    #[test]
    fn a_pairing_that_never_came_up_leaves_nobody_waiting() {
        let failed_start = json!({ "pairingId": "p", "state": "ended", "reason": "screen" });
        let taken = |page: &mut Page| {
            page.news_of(json!({ "listener": failed("portTaken") }));
            page.news_of(json!({}));
        };
        // The window that asked is refused with the reason, before the end or after it.
        for refusal_first in [true, false] {
            let mut page = Page::known(json!({}));
            page.connect(false);
            taken(&mut page);
            if refusal_first {
                page.hears(&Ask::Start, Err(refused("listener")));
                page.pairing_is(failed_start.clone());
            } else {
                page.pairing_is(failed_start.clone());
                page.hears(&Ask::Start, Err(refused("listener")));
            }
            assert_eq!((page.step(), page.says()), (&Step::Rest, vec!["port-taken"]), "refusal first: {refusal_first}");
        }
        // The second window was given the same pairing, and gets no refusal.
        let mut page = Page::known(json!({}));
        page.connect(false);
        page.hears(&Ask::Start, started("p"));
        taken(&mut page);
        page.pairing_is(failed_start.clone());
        assert_eq!((page.step(), page.says()), (&Step::Rest, vec!["port-taken"]));
        for reason in ["screen", "cancelled"] {
            let mut page = Page::known(json!({}));
            page.connect(false);
            page.hears(&Ask::Start, started("p"));
            page.pairing_is(json!({ "pairingId": "p", "state": "ended", "reason": reason }));
            assert_eq!((page.step(), page.says()), (&Step::Rest, vec!["not-started"]), "{reason}");
        }
        // A window that has nothing to do with it says nothing.
        let mut page = Page::known(json!({}));
        page.pairing_is(failed_start);
        assert!(page.says().is_empty());
    }

    #[test]
    fn a_core_on_its_way_out_is_told_as_that() {
        let mut page = Page::known(json!({}));
        page.connect(false);
        page.pairing_is(json!({ "pairingId": "p", "state": "ended", "reason": "cancelled" }));
        page.hears(&Ask::Start, Err(refused("stopping")));
        assert_eq!((page.step(), page.says()), (&Step::Rest, vec!["stopping"]));
        page.connect(true);
        page.hears(&ON, Err(refused("stopping")));
        assert_eq!((page.step(), page.says()), (&Step::Rest, vec!["stopping"]));
    }

    #[test]
    fn why_a_pairing_could_not_start_stays_though_the_port_closes_again() {
        let mut page = Page::known(json!({}));
        page.connect(false);
        page.news_of(json!({ "listener": failed("portTaken") }));
        assert!(page.says().is_empty(), "the core may still get it");
        page.news_of(json!({}));
        page.hears(&Ask::Start, Err(refused("listener")));
        let notices = page.notices(at());
        assert_eq!((notices[0].id, notices[0].remedy, &notices[0].args), ("port-taken", Some(Remedy::OtherPort), &vec![("port", "22690".to_owned())]));
        let asks = page.set_port(beside(22690));
        assert_eq!(asks, [Ask::Write(Write { port: Some(22691), ..Write::default() })]);
        assert!(page.says().is_empty(), "with another port it is another matter");
        // The refusal may come before the news of why, which the core then takes back at once.
        let mut page = Page::known(json!({}));
        page.connect(false);
        page.hears(&Ask::Start, Err(refused("listener")));
        assert_eq!(page.says(), ["port-closed"]);
        page.news_of(json!({ "listener": failed("portTaken") }));
        page.news_of(json!({}));
        assert_eq!(page.says(), ["port-taken"]);
        // When the news was missed, the core's words are there still.
        let mut page = Page::known(json!({}));
        page.connect(false);
        page.hears(&Ask::Start, Err(refused("listener")));
        assert_eq!(page.notices(at())[0].detail.as_deref(), Some("in its own words"));
        for (code, told) in [("noAddress", "no-address"), ("tooManyPhones", "too-many"), ("screen", "screen"), ("stopping", "stopping"), ("", "not-started")] {
            page.connect(false);
            page.hears(&Ask::Start, Err(refused(code)));
            assert_eq!((page.says(), page.step()), (vec![told], &Step::Rest), "{code}");
        }
    }

    #[test]
    fn on_windows_a_port_that_does_not_open_is_told_in_place_of_the_step() {
        let mut page = Page::known(json!({}));
        page.connect(true);
        page.hears(&ON, Ok(state(json!({ "enabled": true }))));
        assert_eq!(page.news_of(json!({ "enabled": true, "listener": failed("portTaken") })), [OFF]);
        assert_eq!((page.step(), page.says()), (&Step::Rest, vec!["port-taken"]));
        page.hears(&OFF, Ok(state(json!({}))));
        assert_eq!(page.says(), ["port-taken"], "also when access is off again");
        page.connect(true);
        page.hears(&ON, Err(refused("storage")));
        assert_eq!((page.step(), page.says()), (&Step::Rest, vec!["not-saved"]));
    }

    // ── the phones ──

    #[test]
    fn a_phone_that_is_removed_is_out_and_is_told_to_be() {
        let mut page = Page::known(json!({ "enabled": true, "listener": listening(), "phones": [phone("a", "One"), phone("b", "Two")] }));
        page.allow(false);
        assert_eq!(page.remove("a"), [Ask::Remove("a".into())], "it does not wait for the switch");
        assert!(page.is_going("a") && page.remove("a").is_empty());
        let asked = page.news();
        // The core says at once that the disk does not have it yet, as it does each time.
        page.news_of(json!({ "phones": [phone("b", "Two")], "problem": problem("phonesUnwritten") }));
        assert!(page.says().is_empty(), "that is no alarm");
        page.news_of(json!({ "phones": [phone("b", "Two")] }));
        page.answered(&Ask::Remove("a".into()), asked, Ok(state(json!({ "phones": [phone("a", "One"), phone("b", "Two")] }))), at());
        assert_eq!((page.phones().len(), page.just_removed(at())), (1, Some("One")));
        assert!(page.says().is_empty());
        page.left();
        assert_eq!(page.just_removed(at()), None);
    }

    #[test]
    fn one_that_was_gone_already_is_out_as_well() {
        let mut page = Page::known(json!({ "phones": [phone("a", "One"), phone("b", "Two")] }));
        page.remove("a");
        page.hears(&Ask::Remove("a".into()), Err(refused("noSuchPhone")));
        assert_eq!((page.phones().len(), page.just_removed(at()), page.says()), (1, Some("One"), vec![]));
    }

    #[test]
    fn a_removal_that_never_reached_the_core_is_not_said_to_be_done() {
        let mut page = Page::known(json!({ "phones": [phone("a", "One")] }));
        page.remove("a");
        page.hears(&Ask::Remove("a".into()), Err(refused("")));
        assert_eq!((page.phones().len(), page.just_removed(at()), page.says()), (1, None, vec!["not-removed"]));
        assert!(!page.is_going("a"), "it can be tried again");
    }

    #[test]
    fn with_the_last_phone_access_goes_off() {
        let mut page = Page::known(json!({ "enabled": true, "listener": listening(), "phones": [phone("a", "One")] }));
        page.remove("a");
        page.news_of(json!({ "enabled": true, "listener": listening() }));
        assert_eq!(page.hears(&Ask::Remove("a".into()), Ok(state(json!({ "enabled": true, "listener": listening() })))), [OFF]);
        assert!(!page.enabled());
        assert_eq!(page.just_removed(at()), Some("One"));
        page.hears(&OFF, Err(refused("storage")));
        assert!(page.says().is_empty(), "the person did not ask for that");
    }

    #[test]
    fn a_removal_that_the_disk_does_not_take_is_an_alarm() {
        let mut page = Page::known(json!({ "phones": [phone("a", "One"), phone("b", "Two")] }));
        page.remove("a");
        page.news_of(json!({ "phones": [phone("b", "Two")], "problem": problem("phonesUnwritten") }));
        page.hears(&Ask::Remove("a".into()), Err(refused("storage")));
        assert_eq!((page.phones().len(), page.just_removed(at())), (1, None), "it is out, and nobody is told that it stays out");
        let notice = page.notices(at()).remove(0);
        assert_eq!((notice.id, notice.weight, notice.remedy), ("unwritten", Weight::Grave, Some(Remedy::StoreAgain)));
        // A problem of the settings takes the place of that of the phones in the state, and hides nothing here.
        page.news_of(json!({ "enabled": true, "phones": [phone("b", "Two")], "problem": problem("settingsUnwritten") }));
        assert_eq!(page.says(), ["unwritten", "settings-unwritten"]);
        assert_eq!(page.store_again(), [Ask::StoreAgain("a".into())]);
        page.hears(&Ask::StoreAgain("a".into()), Err(refused("storage")));
        assert_eq!(page.says()[0], "unwritten");
        page.hears(&Ask::StoreAgain("a".into()), Ok(state(json!({ "phones": [phone("b", "Two")] }))));
        assert!(page.says().is_empty());
        assert_eq!(page.just_removed(at()), Some("One"), "now it does");
    }

    #[test]
    fn what_another_window_could_not_store_is_an_alarm_once_it_lasts() {
        let mut page = Page::known(json!({ "phones": [phone("a", "One")] }));
        page.news_of(json!({ "problem": problem("phonesUnwritten") }));
        let alarm = page.alarm_at().unwrap();
        assert!(page.notices(alarm - Duration::from_millis(1)).is_empty());
        page.news_of(json!({ "problem": problem("phonesUnwritten") }));
        assert_eq!(page.alarm_at(), Some(alarm), "the same one goes on");
        assert_eq!(page.notices(alarm)[0].weight, Weight::Grave);
        assert_eq!(page.store_again(), [Ask::StoreAgain(String::new())], "any phone that the core does not know will do");
        page.news_of(json!({}));
        assert_eq!((page.alarm_at(), page.notices(alarm)), (None, vec![]));
    }

    #[test]
    fn a_new_name_goes_to_the_core_only_when_it_is_one() {
        let mut page = Page::known(json!({ "phones": [phone("a", "One")] }));
        assert_eq!(page.rename("a", "  "), []);
        assert_eq!(page.rename("a", " One "), []);
        let asks = page.rename("a", " Work phone ");
        assert_eq!(asks, [Ask::Rename { id: "a".into(), name: "Work phone".into() }]);
        page.hears(&asks[0], Err(refused("storage")));
        assert_eq!(page.says(), ["not-renamed"]);
        page.hears(&asks[0], Ok(state(json!({ "phones": [phone("a", "Work phone")] }))));
        assert_eq!((page.phones()[0].name.as_str(), page.says()), ("Work phone", vec![]));
    }

    // ── the switch and the port ──

    #[test]
    fn settings_are_written_one_after_the_other_and_shown_at_once() {
        let mut page = Page::known(json!({ "enabled": true, "listener": listening(), "phones": [phone("a", "One")] }));
        let off = Ask::Write(Write { enabled: Some(false), ..Write::default() });
        assert_eq!(page.allow(false), std::slice::from_ref(&off));
        let port = Ask::Write(Write { port: Some(4_000), ..Write::default() });
        assert_eq!(page.set_port(4_000), [], "it waits");
        assert_eq!((page.enabled(), page.port()), (false, Some(4_000)));
        assert_eq!(page.hears(&off, Ok(state(json!({ "phones": [phone("a", "One")] })))), std::slice::from_ref(&port));
        page.hears(&port, Err(refused("storage")));
        assert_eq!((page.port(), page.says()), (Some(22690), vec!["not-saved"]), "the one that holds is back");
    }

    /// Somebody turns access off for a phone that was stolen, and the disk is full.
    #[test]
    fn access_that_is_off_but_not_saved_is_an_alarm_and_the_switch_stays_off() {
        let one = json!([phone("a", "One")]);
        let off = Ask::Write(Write { enabled: Some(false), ..Write::default() });
        let unsaved = json!({ "phones": one, "problem": problem("settingsUnwritten") });
        for news_first in [true, false] {
            let mut page = Page::known(json!({ "enabled": true, "listener": listening(), "phones": one }));
            assert_eq!(page.allow(false), std::slice::from_ref(&off));
            if news_first {
                page.news_of(unsaved.clone());
            }
            assert_eq!(page.hears(&off, Err(refused("storage"))), [Ask::Read], "the core has the last word");
            assert!(!page.enabled(), "it does not jump back");
            let notice = page.notices(at()).remove(0);
            assert_eq!((notice.id, notice.weight, notice.remedy), ("off-unsaved", Weight::Grave, Some(Remedy::SaveSettings)));
            page.hears(&Ask::Read, Ok(state(unsaved.clone())));
            assert_eq!(page.says(), ["off-unsaved"], "once, and nothing beside it");
            assert_eq!(page.save_settings(), std::slice::from_ref(&off), "saved again as it is: off");
            page.hears(&off, Err(refused("storage")));
            assert_eq!(page.says(), ["off-unsaved"]);
            // The core tries by itself too.
            page.news_of(json!({ "phones": one }));
            assert!(page.says().is_empty() && !page.enabled());
        }
        // Another window sees it once it lasts, and the other way round it is no alarm.
        let mut page = Page::known(unsaved);
        let alarm = page.alarm_at().unwrap();
        assert!(page.notices(alarm - Duration::from_millis(1)).is_empty());
        assert_eq!(page.notices(alarm)[0].weight, Weight::Grave);
        page.news_of(json!({ "enabled": true, "listener": listening(), "phones": one, "problem": problem("settingsUnwritten") }));
        assert_eq!((page.says(), page.alarm_at()), (vec!["settings-unwritten"], None));
        // Without a phone in the list nobody could come in again.
        page.news_of(json!({ "problem": problem("settingsUnwritten") }));
        assert_eq!((page.alarm_at(), page.notices(at() + LASTS)), (None, vec![]));
    }

    #[test]
    fn a_half_typed_port_is_none() {
        assert_eq!(["226", "1023", "65536", "", "ab", "-1"].map(port_of), [None; 6]);
        assert_eq!([" 1024 ", "65535", "22690"].map(port_of), [Some(1024), Some(65535), Some(22690)]);
        assert_eq!([beside(22690), beside(65535)], [22691, 65534]);
    }

    // ── other networks ──

    /// Access is on, a phone is paired, and this is how it stands with other networks.
    fn at_home_and(outside: Value) -> Value {
        json!({ "enabled": true, "listener": listening(), "phones": [phone("a", "One")], "outside": outside })
    }

    fn off() -> Value {
        json!({ "on": false, "way": "auto", "state": "off" })
    }

    fn open(way: &str) -> Value {
        json!({ "on": true, "way": way, "state": "open", "address": "203.0.113.24:22690" })
    }

    fn sent(on: bool, way: &str) -> Ask {
        Ask::Write(Write { outside: Some(ReachOutsideSettings { on, way: way.into() }), ..Write::default() })
    }

    #[test]
    fn other_networks_are_offered_once_a_phone_may_come_in() {
        let page = Page::known(at_home_and(off()));
        assert_eq!((page.offers_outside(), page.outside_on(), page.standing(), page.kind()), (true, false, None, Some(Kind::Auto)));
        let mut page = Page::known(json!({ "outside": off() }));
        assert!(!page.offers_outside(), "nobody is paired");
        page.news_of(json!({ "phones": [phone("a", "One")], "outside": open("auto") }));
        assert!(!page.offers_outside() && page.outside_on(), "phones may not connect, and the value stays");
        page.allow(true);
        assert!(page.offers_outside(), "as soon as the switch above is pressed");
    }

    /// The state has a default for what an older core leaves out, and that says neither on nor off.
    #[test]
    fn an_older_core_is_asked_for_nothing_that_it_does_not_know() {
        let mut page = Page::known(json!({ "enabled": true, "listener": listening(), "phones": [phone("a", "One")] }));
        assert!(!page.offers_outside() && page.standing().is_none() && !page.needs_another_way());
        page.news_of(at_home_and(off()));
        assert!(page.offers_outside(), "a newer one took its place");
        page.news_of(json!({ "enabled": true, "listener": listening(), "phones": [phone("a", "One")] }));
        assert!(!page.offers_outside());
        let asks = [page.allow(false), page.set_port(4_000), page.hears(&Ask::Write(Write::default()), Err(refused("storage")))].concat();
        assert!(asks.iter().all(|ask| ask.call(|| json!({})).1.get("outside").is_none()), "{asks:?}");
    }

    #[test]
    fn the_switch_and_the_way_go_to_the_core_together() {
        let mut page = Page::known(at_home_and(off()));
        let on = page.turn_outside();
        assert_eq!(on[0].call(|| json!({})), ("reach/write", json!({ "outside": { "on": true, "way": "auto" } })));
        assert_eq!((page.outside_on(), page.standing()), (true, Some(Standing::Opening { router: true })), "it is told at once");
        assert_eq!(page.choose(Kind::Forward, "443", ""), [], "it waits");
        assert_eq!((page.kind(), page.standing()), (Some(Kind::Forward), Some(Standing::Opening { router: false })));
        let news = json!({ "on": true, "way": "auto", "state": "opening" });
        assert_eq!(page.hears(&on[0], Ok(state(at_home_and(news)))), [sent(true, "forward 443")], "with the switch as it is by then");
        // What the core says wins.
        page.news_of(at_home_and(open("fixed home.iptime.org:22690")));
        page.hears(&sent(true, "forward 443"), Ok(json!({})));
        assert_eq!((page.way(), page.standing()), (Some(Way::Fixed("home.iptime.org:22690".into())), Some(Standing::Open("203.0.113.24:22690"))));
    }

    #[test]
    fn two_quick_presses_are_two_presses() {
        let mut page = Page::known(at_home_and(off()));
        assert_eq!(page.turn_outside(), [sent(true, "auto")]);
        assert_eq!(page.turn_outside(), [], "one is written after the other");
        assert!(!page.outside_on());
        assert_eq!(page.hears(&sent(true, "auto"), Ok(state(at_home_and(open("auto"))))), [sent(false, "auto")]);
        assert!(!page.outside_on(), "it does not jump on in between");
        assert_eq!(page.hears(&sent(false, "auto"), Ok(state(at_home_and(off())))), [], "and that is all");
        assert_eq!((page.outside_on(), page.standing(), page.says()), (false, None, vec![]));
    }

    #[test]
    fn how_it_stands_is_what_the_core_says_of_the_way_that_is_chosen() {
        let standing = |outside: Value| Page::known(at_home_and(outside)).standing().map(|standing| format!("{standing:?}"));
        let is = |standing: Standing<'_>| Some(format!("{standing:?}"));
        assert_eq!(standing(off()), None);
        for (way, router) in [("auto", true), ("forward 443", false), ("fixed home.iptime.org:22690", false)] {
            assert_eq!(standing(json!({ "on": true, "way": way, "state": "opening" })), is(Standing::Opening { router }), "{way}");
        }
        assert_eq!(standing(open("auto")), is(Standing::Open("203.0.113.24:22690")));
        let reasons = [
            ("noRouter", ReachOutsideReason::NoRouter, true),
            ("refused", ReachOutsideReason::Refused, true),
            ("behindAnother", ReachOutsideReason::BehindAnother, true),
            ("publicAddressUnavailable", ReachOutsideReason::PublicAddressUnavailable, true),
            ("noNetwork", ReachOutsideReason::NoNetwork, false),
        ];
        for (name, reason, another_way) in reasons {
            let mut page = Page::known(at_home_and(json!({ "on": true, "way": "auto", "state": "closed", "reason": name })));
            assert_eq!((page.standing(), page.needs_another_way()), (Some(Standing::Closed(reason)), another_way), "{name}");
            assert!(page.says().is_empty(), "it stands below the switch and not over the page");
            page.choose(Kind::Forward, "", "");
            assert_eq!((page.standing(), page.needs_another_way()), (Some(Standing::Opening { router: false }), false), "that was the way before");
        }
        let mut page = Page::known(at_home_and(open("auto")));
        assert_eq!(page.last_came_at(), None);
        page.news_of(at_home_and(json!({ "on": true, "way": "auto", "state": "opening", "lastCameAt": NOW })));
        assert_eq!(page.last_came_at(), Some(NOW));
    }

    /// The core says of a port that another program has that there is no network.
    #[test]
    fn a_port_that_does_not_open_at_home_is_told_once() {
        let shut = json!({ "on": true, "way": "auto", "state": "closed", "reason": "noNetwork" });
        let page = Page::known(json!({ "enabled": true, "listener": failed("portTaken"), "phones": [phone("a", "One")], "outside": shut }));
        assert_eq!((page.offers_outside(), page.standing(), page.says()), (true, None, vec!["port-taken"]));
    }

    #[test]
    fn a_way_that_needs_a_value_waits_for_a_good_one() {
        let mut page = Page::known(at_home_and(open("auto")));
        assert_eq!(page.choose(Kind::Fixed, "", ""), []);
        assert_eq!((page.kind(), page.is_entering(), page.way()), (Some(Kind::Fixed), true, Some(Way::Auto)), "the way before goes on");
        assert_eq!(page.standing(), Some(Standing::Open("203.0.113.24:22690")));
        assert_eq!((page.enter_address("home.iptime.org"), page.fault()), (vec![], Some(Fault::NoPort)));
        page.types_address();
        assert_eq!(page.fault(), None, "the person is at it");
        assert_eq!(page.enter_address(" home.iptime.org:22690 "), [sent(true, "fixed home.iptime.org:22690")]);
        assert_eq!((page.kind(), page.is_entering()), (Some(Kind::Fixed), false));
        assert_eq!(page.enter_address("home.iptime.org:22690"), [], "the same again is no change");
        page.hears(&sent(true, "fixed home.iptime.org:22690"), Ok(state(at_home_and(open("fixed home.iptime.org:22690")))));
        // Back to it with one press, since the field has kept it.
        assert_eq!(page.choose(Kind::Auto, "", "home.iptime.org:22690"), [sent(true, "auto")]);
        page.hears(&sent(true, "auto"), Ok(state(at_home_and(open("auto")))));
        assert_eq!(page.choose(Kind::Fixed, "", "home.iptime.org:22690"), [sent(true, "fixed home.iptime.org:22690")]);
        // Whoever thinks better of it, or leaves the page, has changed nothing.
        for leaves in [|page: &mut Page| page.choose(Kind::Auto, "", ""), Page::left] {
            let mut page = Page::known(at_home_and(open("auto")));
            page.choose(Kind::Fixed, "", "");
            page.enter_address("home");
            assert_eq!((leaves(&mut page), page.kind(), page.fault()), (vec![], Some(Kind::Auto), None));
        }
    }

    #[test]
    fn a_forwarded_port_begins_with_the_one_of_the_page() {
        for (typed, port) in [("", 22690), ("0", 22690), ("443", 443)] {
            let mut page = Page::known(at_home_and(off()));
            assert_eq!(page.choose(Kind::Forward, typed, ""), [sent(false, &format!("forward {port}"))], "{typed:?}");
            assert!(!page.outside_on(), "a choice does not turn it on");
            assert_eq!(page.go_by(Way::Forward(port)), []);
        }
    }

    #[test]
    fn a_way_that_the_core_refuses_is_told_at_the_field() {
        let odd = "fixed 198.51.100.7:22690";
        let mut page = Page::known(at_home_and(open("auto")));
        page.choose(Kind::Fixed, "", "");
        assert_eq!(page.enter_address("198.51.100.7:22690"), [sent(true, odd)]);
        assert_eq!(page.hears(&sent(true, odd), Err(refused("way"))), []);
        assert_eq!((page.kind(), page.fault(), page.way()), (Some(Kind::Fixed), Some(Fault::Home), Some(Way::Auto)));
        assert!(page.says().is_empty(), "and nowhere else");
        assert_eq!(page.enter_address("198.51.100.7:22690"), [sent(true, odd)], "it can be tried again");
        // Turned off meanwhile: the core would refuse that too, and the port would stay open.
        page.turn_outside();
        assert_eq!(page.hears(&sent(true, odd), Err(refused("way"))), [sent(false, "auto")]);
        page.hears(&sent(false, "auto"), Ok(state(at_home_and(off()))));
        assert!(!page.outside_on());
        // Another choice since makes up for it.
        page.enter_address("198.51.100.7:22690");
        page.choose(Kind::Auto, "", "");
        assert_eq!(page.hears(&sent(false, odd), Err(refused("way"))), [sent(false, "auto")]);
        assert_eq!((page.kind(), page.fault(), page.says()), (Some(Kind::Auto), None, vec![]));
    }

    #[test]
    fn a_change_that_is_not_saved_goes_back_and_is_told() {
        let mut page = Page::known(at_home_and(off()));
        page.turn_outside();
        page.hears(&sent(true, "auto"), Err(refused("storage")));
        assert_eq!((page.outside_on(), page.says()), (false, vec!["not-saved"]));
        page.choose(Kind::Forward, "443", "");
        assert!(page.says().is_empty());
        page.hears(&sent(false, "forward 443"), Err(refused("storage")));
        assert_eq!((page.kind(), page.says()), (Some(Kind::Auto), vec!["not-saved"]));
        page.turn_outside();
        page.hears(&sent(true, "auto"), Err(refused("stopping")));
        assert_eq!((page.outside_on(), page.says()), (false, vec!["stopping"]));
    }

    /// The core shuts the way before it writes that down. Whoever turns it off must hear when a restart would open it again.
    #[test]
    fn other_networks_that_are_off_but_not_saved_are_an_alarm() {
        let mut unsaved = at_home_and(off());
        unsaved["problem"] = problem("settingsUnwritten");
        for order in [["news", "refusal"], ["refusal", "news"]] {
            let mut page = Page::known(at_home_and(open("auto")));
            assert_eq!(page.turn_outside(), [sent(false, "auto")]);
            for step in order {
                if step == "news" {
                    page.news_of(at_home_and(off()));
                    page.news_of(unsaved.clone());
                } else {
                    assert_eq!(page.hears(&sent(false, "auto"), Err(refused("storage"))), [Ask::Read], "the core has the last word");
                }
                assert!(!page.outside_on(), "it does not jump back");
            }
            let notice = page.notices(at()).remove(0);
            assert_eq!((notice.id, notice.weight, notice.remedy), ("outside-unsaved", Weight::Grave, Some(Remedy::SaveSettings)));
            assert_eq!(page.says(), ["outside-unsaved"], "phones at home may connect after a restart too, so nothing else is said");
            assert_eq!(page.save_settings(), [sent(false, "auto")]);
            page.hears(&sent(false, "auto"), Err(refused("storage")));
            assert_eq!(page.says(), ["outside-unsaved"], "once");
            page.news_of(at_home_and(off()));
            assert!(page.says().is_empty(), "the core tries by itself too");
        }
        // Once the disk has it, the same state is about something else, whether the news or the answer comes first.
        for news_first in [true, false] {
            let mut page = Page::known(at_home_and(open("auto")));
            page.turn_outside();
            if news_first {
                page.news_of(at_home_and(off()));
            }
            page.hears(&sent(false, "auto"), Ok(state(at_home_and(off()))));
            page.news_of(at_home_and(off()));
            page.news_of(unsaved.clone());
            assert_eq!(page.says(), ["settings-unwritten"], "news first: {news_first}");
        }
        // Another window has seen it go off. After a pairing the same state says something else.
        let mut page = Page::known(at_home_and(open("auto")));
        page.news_of(unsaved.clone());
        assert_eq!(page.says(), ["outside-unsaved"]);
        let mut page = Page::known(json!({ "phones": [phone("a", "One")], "outside": off() }));
        page.news_of(unsaved);
        assert_eq!(page.says(), ["settings-unwritten"]);
    }

    /// A port to the Internet is nothing that a pairing at home may bring back.
    #[test]
    fn other_networks_go_off_with_the_last_phone() {
        let both = |aside: bool| {
            let outside = Some(ReachOutsideSettings { on: false, way: "forward 443".into() });
            Ask::Write(Write { enabled: Some(false), port: None, outside, aside })
        };
        let empty = |enabled: bool| json!({ "enabled": enabled, "outside": open("forward 443") });
        for enabled in [true, false] {
            let (mut page, asks) = Page::of(empty(enabled));
            assert_eq!(asks, [both(true)], "access was on: {enabled}");
            assert_eq!(page.left(), [], "once is enough");
            page.hears(&asks[0], Err(refused("storage")));
            assert_eq!((page.enabled(), page.outside_on(), page.left(), page.says()), (false, false, vec![], vec![]));
        }
        let mut damaged = empty(true);
        damaged["problem"] = problem("phonesDamaged");
        assert_eq!(Page::of(damaged).1, [], "nobody knows whether it is empty");
        let mut page = Page::known(at_home_and(open("auto")));
        page.allow(false);
        assert!(page.outside_on(), "whoever only turns access off finds it as it was");
    }

    #[test]
    fn an_address_is_good_by_the_rules_of_the_core() {
        for (typed, sent) in [
            ("home.iptime.org:22690", "home.iptime.org:22690"),
            ("  8.8.8.8:443\n", "8.8.8.8:443"),
            ("[2606:4700::1]:1", "[2606:4700::1]:1"),
            ("a-b.Example:65535", "a-b.Example:65535"),
            ("home:00443", "home:443"),
        ] {
            assert_eq!(address_of(typed), Ok(sent.to_owned()), "{typed:?}");
        }
        let form = ["", " ", ":22690", "http://home.iptime.org:22690", ".a:7", "a..b:7", "-a:7", "a b:7", "1.2.3:7", "집.kr:7", "a:b:7"];
        let wrong = [
            (Fault::Form, form.as_slice()),
            (Fault::NoPort, &["home.iptime.org", "home.iptime.org:", "8.8.8.8", "2606:4700::1", "[2606:4700::1]"]),
            (Fault::Port, &["home:0", "8.8.8.8:0", "home:65536", "8.8.8.8:99999", "home:+7", "home:port", "home.iptime.org:22690/"]),
            (Fault::Home, &["192.168.0.7:22690", "10.0.0.1:1", "127.0.0.1:1", "100.64.1.5:22690", "[::1]:7", "[fd00::1]:7", "[fe80::1]:7"]),
        ];
        for (fault, texts) in wrong {
            for text in texts {
                assert_eq!(address_of(text), Err(fault), "{text:?}");
            }
        }
        let long = |letters: usize| format!("{}:1", vec!["a".repeat(letters); 4].join("."));
        assert!(address_of(&long(62)).is_ok() && address_of(&long(63)).is_err() && address_of(&format!("{}:1", "a".repeat(64))).is_err());
        assert_eq!(["1", " 443 ", "65535"].map(outside_port_of), [Some(1), Some(443), Some(65535)]);
        assert_eq!(["", "0", "65536", "+7", "-1", "4 3"].map(outside_port_of), [None; 6]);
    }

    #[test]
    fn a_way_is_read_as_the_core_writes_it() {
        for text in ["auto", "forward 443", "fixed home.iptime.org:22690"] {
            assert_eq!(Way::of(text).unwrap().to_string(), text);
        }
        // A newer core may have others. None of the three is on then, and the switch leaves it as it is.
        let mut page = Page::known(at_home_and(open("relay example.org")));
        assert_eq!((page.way(), page.kind()), (None, None));
        assert_eq!(page.turn_outside(), [sent(false, "relay example.org")]);
    }

    // ── what is wrong ──

    #[test]
    fn every_problem_says_what_to_do() {
        let phones = json!([phone("a", "One")]);
        let listener = |reason: &str| Page::known(json!({ "enabled": true, "listener": failed(reason), "phones": phones }));
        let of = |reason: &str| Page::known(json!({ "enabled": true, "listener": listening(), "phones": phones, "problem": problem(reason) }));
        let told = |page: &Page| page.notices(at()).into_iter().map(|notice| (notice.id, notice.weight, notice.remedy)).collect::<Vec<_>>();
        use Weight::Warning;
        assert_eq!(told(&listener("portTaken")), [("port-taken", Warning, Some(Remedy::OtherPort))]);
        assert_eq!(told(&listener("system")), [("port-closed", Warning, Some(Remedy::OtherPort))]);
        assert_eq!(told(&listener("keyUnavailable")), [("key-unavailable", Warning, None)]);
        assert_eq!(told(&listener("keyLost")), [("key-lost", Warning, Some(Remedy::RemoveAll))]);
        assert_eq!(told(&of("phonesDamaged")), [("damaged", Warning, None)]);
        assert_eq!(told(&of("phonesUnreadable")), [("unreadable", Warning, None)]);
        assert_eq!(told(&of("settingsUnreadable")), [("settings-unreadable", Warning, Some(Remedy::KeepSettings))]);
        assert_eq!(told(&of("settingsUnwritten")), [("settings-unwritten", Warning, Some(Remedy::SaveSettings))]);
        // Only what the core would do is offered.
        assert!(!listener("keyLost").takes_phones() && !of("phonesUnreadable").takes_phones());
        assert!(listener("portTaken").takes_phones() && listener("keyUnavailable").takes_phones() && of("phonesDamaged").takes_phones());
        assert_eq!(of("settingsUnwritten").save_settings(), [ON]);
        // Both at once are both told.
        let page = Page::known(json!({ "enabled": true, "listener": failed("portTaken"), "phones": phones, "problem": problem("settingsUnwritten") }));
        assert_eq!(page.says(), ["settings-unwritten", "port-taken"]);
    }

    #[test]
    fn a_lost_key_goes_with_all_the_phones_that_knew_it() {
        let mut page = Page::known(json!({ "enabled": true, "listener": failed("keyLost"), "phones": [phone("a", "One"), phone("b", "Two")] }));
        let asks = page.remove_all();
        assert_eq!(asks, [Ask::Remove("a".into()), Ask::Remove("b".into())]);
        page.news_of(json!({ "enabled": true, "listener": failed("keyLost"), "phones": [phone("b", "Two")] }));
        assert_eq!(page.hears(&asks[0], Ok(json!({}))), []);
        page.news_of(json!({ "enabled": true, "listener": failed("keyLost") }));
        assert_eq!((page.says(), page.takes_phones()), (vec![], true), "without a phone the lost key is no matter");
        assert_eq!(page.hears(&asks[1], Ok(json!({}))), [OFF]);
        page.news_of(json!({}));
        assert_eq!((page.says(), page.takes_phones()), (vec!["all-removed"], true), "the next one gets a new key");
        assert!(page.remove_all().is_empty() && !page.clearing);
    }

    /// Every text of a notice, and its args.
    #[test]
    fn every_notice_is_in_the_catalogs() {
        let why = [ReachListenerFailure::PortTaken, ReachListenerFailure::System, ReachListenerFailure::KeyUnavailable, ReachListenerFailure::KeyLost];
        let troubles = why.into_iter().map(|why| Trouble::Listener { why, port: 22690, detail: String::new() }).chain([
            Trouble::NoAddress,
            Trouble::TooMany(32),
            Trouble::Screen(String::new()),
            Trouble::Stopping,
            Trouble::Other(String::new()),
        ]);
        let text = String::new;
        let said = troubles.map(Said::Trouble).chain([
            Said::Different,
            Said::Idle,
            Said::Ended,
            Said::AllRemoved,
            Said::NotRemoved { name: "One".into(), detail: text() },
            Said::NotRenamed(text()),
            Said::NotSaved(text()),
        ]);
        let mut notices: Vec<Notice> = said.flat_map(|said| Page { said: Some(said), ..Page::default() }.notices(at())).collect();
        for reason in ["phonesDamaged", "phonesUnreadable", "settingsUnreadable", "settingsUnwritten"] {
            notices.extend(Page::known(json!({ "enabled": true, "problem": problem(reason) })).notices(at()));
        }
        notices.extend(Page { unstored: Some("a".into()), ..Page::default() }.notices(at()));
        notices.extend(Page { shut_out: true, ..Page::default() }.notices(at()));
        notices.extend(Page { refused_off: true, ..Page::default() }.notices(at()));
        let mut unsaved = at_home_and(off());
        unsaved["problem"] = problem("settingsUnwritten");
        notices.extend(Page { shut_outside: true, ..Page::known(unsaved) }.notices(at()));
        assert_eq!(notices.len(), 16 + 4 + 1 + 1 + 1 + 1);
        let ko = Strings::new(Locale::Ko);
        for notice in &notices {
            assert_ne!(ko.t(notice.text), notice.text, "{}", notice.id);
            let names: Vec<&str> = notice.text.split("{{").skip(1).filter_map(|rest| rest.split_once("}}")).map(|(name, _)| name).collect();
            assert_eq!(names, notice.args.iter().map(|(name, _)| *name).collect::<Vec<_>>(), "{}", notice.id);
        }
        // It names the switch by what is written beside it.
        let not_removed = notices.iter().find(|notice| notice.id == "not-removed").unwrap();
        assert!(ko.t(not_removed.text).contains(&*ko.t("Let phones connect")));
    }
}
