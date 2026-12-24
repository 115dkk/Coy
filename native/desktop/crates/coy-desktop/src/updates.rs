//! Newer versions of Coy (docs/adr/0028): what is known of them, for the mark in the rail (`shell/update_mark.rs`) and the page About
//! ([`panel`]). [`state`] decides what happens, [`worker`] does it on a thread of its own, and [`start`] is about this process among the versions
//! that lie here.

pub mod panel;
pub mod start;
pub mod state;
#[cfg(feature = "updates-trial")]
mod trial;
pub mod words;
pub mod worker;

use std::sync::mpsc::{Sender, channel};

use gpui_kit::*;
use tokio::sync::mpsc::unbounded_channel;

use crate::connection::LinkStatus;
use crate::prefs::Prefs;
use crate::smoke;
use state::{Choice, Doing, Keeper, Kind, Mark, Seen};
use worker::{Brake, Computer, News, Wish, Worker};

pub use words::page_of;

/// What a restart waits for, the first that there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitsFor {
    /// The core cannot be heard, so nobody knows whether it works.
    Core,
    Tasks,
    /// A question or an approval is open.
    Answer,
    /// Commands that an agent has left running in the background.
    Commands,
    /// Another window, which would go on with the version that runs.
    Windows,
    /// The person is typing.
    Keys,
}

/// What a page asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdatesEvent {
    /// To start Coy again, once nothing is in the way.
    Restart,
    /// Not to do so after all.
    Stay,
}

pub struct Updates {
    seen: Seen,
    /// What a press on "Restart" would have to wait for now, and what the restart waits for that the person wants. The window says both.
    pub in_the_way: Option<WaitsFor>,
    pub waits: bool,
    wishes: Option<Sender<Wish>>,
    brake: Brake,
    /// The person has stopped the download, and what the thread still says of it is dropped.
    stopped: bool,
    _hears: Task<()>,
}

struct Shared(Entity<Updates>);

impl Global for Shared {}

impl EventEmitter<UpdatesEvent> for Updates {}

impl Updates {
    /// The one of this program, made when it is first asked for.
    pub fn of(cx: &mut App) -> Entity<Updates> {
        if let Some(shared) = cx.try_global::<Shared>() {
            return shared.0.clone();
        }
        let updates = cx.new(Updates::new);
        cx.set_global(Shared(updates.clone()));
        updates
    }

    fn new(cx: &mut Context<Self>) -> Self {
        let prefs = Prefs::get(cx).updates.clone();
        let here = start::here();
        let kind = here.map_or(Kind::NoRelease, |here| here.kind);
        let running = here.map_or_else(|| coy_release::Version::new(0, 0, 0), |here| here.version.clone());
        let mut updates = Updates {
            seen: Seen::new(kind, running.clone(), prefs.choice),
            in_the_way: None,
            waits: false,
            wishes: None,
            brake: Brake::default(),
            stopped: false,
            _hears: Task::ready(()),
        };
        #[cfg(feature = "updates-trial")]
        if let Some(scene) = trial::scene(&updates.seen) {
            updates.seen = scene;
            updates._hears = trial::follow(cx);
            return updates;
        }
        // The check of a release asks nobody.
        let Some(here) = here.filter(|here| here.kind != Kind::NoRelease && !smoke::active()) else { return updates };
        let computer = Computer::new(kind, here.home.clone());
        #[cfg(feature = "updates-trial")]
        let computer = computer.on_trial(trial::github());
        let (to, wishes) = channel();
        let (tell, mut news) = unbounded_channel();
        let brake = updates.brake.clone();
        let keeper = Keeper::new(kind, running, prefs, worker::Machine::now(&computer));
        let work = move || {
            Worker::new(computer, keeper, wishes, brake, move |news| {
                let _ = tell.send(news);
            })
            .run()
        };
        if let Err(error) = std::thread::Builder::new().name("coy-updates".into()).spawn(work) {
            log::warn!("updates: nobody looks for newer versions: {error}");
            return updates;
        }
        updates.wishes = Some(to);
        updates._hears = cx.spawn(async move |this, cx| {
            while let Some(news) = news.recv().await {
                if this.update(cx, |updates, cx| updates.hear(news, cx)).is_err() {
                    break;
                }
            }
        });
        updates
    }

    fn hear(&mut self, news: News, cx: &mut Context<Self>) {
        match news {
            News::Seen(seen) => {
                self.stopped &= seen.doing.can_be_stopped();
                let doing = if self.stopped { Doing::Nothing } else { seen.doing };
                // The thread hears of a choice when it is through with what it does.
                self.seen = Seen { doing, choice: self.seen.choice, ..*seen };
                cx.notify();
            }
            News::Taken(taken) => Prefs::update(cx, |prefs| prefs.updates.taken = Some(taken)),
            News::WentBack => cx.emit(UpdatesEvent::Restart),
        }
    }

    fn wish(&self, wish: Wish) {
        if let Some(wishes) = &self.wishes {
            let _ = wishes.send(wish);
        }
    }

    pub fn seen(&self) -> &Seen {
        &self.seen
    }

    pub fn mark(&self) -> Option<Mark> {
        self.seen.mark()
    }

    /// "Check now".
    pub fn look(&mut self, cx: &mut Context<Self>) {
        if self.seen.can_look() {
            // The press shows at once.
            self.seen.doing = Doing::Looking;
            self.wish(Wish::Look);
            cx.notify();
        }
    }

    /// "Download now".
    pub fn take(&mut self, cx: &mut Context<Self>) {
        if self.seen.can_take().is_some() {
            self.seen.doing = Doing::Downloading(0);
            self.wish(Wish::Take);
            cx.notify();
        }
    }

    /// Stops the download. What has come so far is kept for the next time.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if self.seen.doing.can_be_stopped() {
            self.stopped = true;
            self.seen.doing = Doing::Nothing;
            self.brake.pull();
            self.wish(Wish::Stop);
            cx.notify();
        }
    }

    pub fn choose(&mut self, choice: Choice, cx: &mut Context<Self>) {
        if self.seen.choice == choice {
            return;
        }
        if choice != Choice::ByItself {
            self.stop(cx);
        }
        self.seen.choice = choice;
        Prefs::update(cx, |prefs| prefs.updates.choice = choice);
        self.wish(Wish::Choose(choice));
        cx.notify();
    }

    /// Has the version before started from the next start on, which comes as soon as nothing is in the way.
    pub fn go_back(&mut self) {
        self.wish(Wish::GoBack);
    }

    /// How the start of this version goes, by what became of its core.
    ///
    /// It has arrived when its core has taken this desktop, and not before. A core of its own that cannot be started, or that ends while it
    /// starts, is the version's fault as long as it has never worked here: two such starts, and the starter goes back. Everything else says
    /// nothing about the version, since the one before would meet the same: a core of another Coy that is in the way, one that waits for a
    /// decision or that is slow, and any trouble on a computer where this version has worked before.
    pub fn link(&mut self, status: &LinkStatus) {
        let wish = match status {
            LinkStatus::Connecting | LinkStatus::Reconnecting { .. } => return,
            LinkStatus::Ready => Wish::Arrived,
            LinkStatus::Closed { own_core: true, .. } if !has_worked() => {
                start::is_known();
                return;
            }
            LinkStatus::Closed { .. } | LinkStatus::OtherVersion { .. } | LinkStatus::Replacing { .. } | LinkStatus::Exited { .. } => Wish::SaysNothing,
        };
        start::is_known();
        self.wish(wish);
    }

    /// Coy shows something that comes before any core, and waits for the person.
    pub fn asks_first(&self) {
        start::is_known();
        self.wish(Wish::SaysNothing);
    }
}

/// Whether this version has reached its core on this computer before.
fn has_worked() -> bool {
    let home = start::here().and_then(|here| here.home.as_ref());
    home.and_then(|home| home.state().ok()).is_some_and(|state| state.arrived().is_some())
}

/// What the check of a release leaves behind: a version that has reached its core has arrived, whoever started it.
pub fn arrived_in_a_check() {
    if let Some((here, home)) = start::here().and_then(|here| Some((here, here.home.as_ref()?)))
        && let Err(error) = home.arrived(&here.version)
    {
        eprintln!("coy-desktop: that this version works could not be written down: {error}");
    }
}
