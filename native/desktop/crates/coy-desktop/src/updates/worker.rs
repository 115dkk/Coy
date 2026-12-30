//! The one thread that does everything about newer versions that takes time: it asks GitHub, downloads, unpacks and tidies up, and writes down
//! that this version arrived. [`state`](super::state) says what is next, and the screen hears what came of it.

#![allow(clippy::disallowed_methods, reason = "a thread of its own waits")]

use std::io;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use coy_release::{Asked, Error, GitHub, Home, Progress, Release, Stop, Version, Work};

use super::setup::Ended;
use super::state::{Choice, Doing, Keeper, Kind, Lies, Now, Seen, Taken, Todo};

/// While something is downloaded the screen hears of it this often at most.
const NEWS: Duration = Duration::from_millis(400);
/// What could not be written down is tried again after this time, then after twice as long, and so on.
const AGAIN: Duration = Duration::from_secs(5);
const AGAIN_AT_MOST: Duration = Duration::from_secs(10 * 60);

/// What the person or the window wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// To look now, and to download what is there if Coy does that by itself.
    Look,
    /// To download what is there.
    Take,
    /// Not to go on with that.
    Stop,
    Choose(Choice),
    /// To have the version before started from now on.
    GoBack,
    /// Nothing else is to be done while Coy's setup puts in what waits. The window has started it, and [`Wish::PutIn`] follows.
    PutsIn,
    /// The setup that was to put this version in has ended.
    PutIn(Version, Ended),
    /// The core took this version.
    Arrived,
    /// This start says nothing about the version, neither that it works nor that it does not.
    SaysNothing,
}

/// What the screen hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Seen(Box<Seen>),
    /// To be kept with the preferences.
    Taken(Taken),
    /// The next start is of the version before.
    WentBack,
    /// It is known what came of the setup.
    SetupEnded,
    /// The next start is of the version that the person has put in for all accounts.
    PutIn,
    /// Nobody was there with the rights for this version, which is to be kept as well.
    WithoutRights(String),
}

/// What the thread works with: this computer and GitHub, or those of a test.
pub trait Machine {
    fn now(&self) -> Now;
    fn lies(&mut self) -> Lies;
    fn look(&mut self, running: &Version) -> Asked;
    fn take(&mut self, release: &Release, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Error>;
    fn go_back(&mut self) -> Result<Option<Version>, Error>;
    /// Throws away what was downloaded.
    fn forget(&mut self);
    fn tidy(&mut self);
    fn arrived(&mut self, version: &Version) -> io::Result<()>;
    fn says_nothing(&mut self) -> io::Result<()>;
}

/// Ends the download that is under way, while the thread is busy with it and hears nothing.
#[derive(Clone, Default)]
pub struct Brake(Arc<Mutex<Braking>>);

#[derive(Default)]
struct Braking {
    stop: Option<Stop>,
    /// It was pulled when nothing went yet. What the person has just wished may not have begun, and does not begin then.
    pulled: bool,
}

impl Brake {
    fn held(&self) -> std::sync::MutexGuard<'_, Braking> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// [`Wish::Stop`] has to follow, which lets go of it.
    pub fn pull(&self) {
        let mut braking = self.held();
        braking.pulled = true;
        if let Some(stop) = braking.stop.take() {
            stop.stop();
        }
    }

    fn fit(&self) -> Stop {
        let stop = Stop::new();
        let mut braking = self.held();
        if braking.pulled {
            stop.stop();
        }
        braking.stop.insert(stop).clone()
    }

    fn let_go(&self) {
        self.held().pulled = false;
    }
}

/// How this start went, as long as it is not written down.
struct Owed {
    wish: Wish,
    at: Duration,
    wait: Duration,
}

pub struct Worker<M, T> {
    machine: M,
    keeper: Keeper,
    wishes: Receiver<Wish>,
    tell: T,
    brake: Brake,
    told: Option<Seen>,
    owed: Option<Owed>,
}

impl<M: Machine, T: FnMut(News)> Worker<M, T> {
    pub fn new(machine: M, keeper: Keeper, wishes: Receiver<Wish>, brake: Brake, tell: T) -> Self {
        Self { machine, keeper, wishes, tell, brake, told: None, owed: None }
    }

    /// Works until nobody can want anything any more.
    pub fn run(mut self) {
        while self.step(None) {}
    }

    /// Does one thing, or waits for the next: no longer than `patience`, if that is given. False when it is over.
    fn step(&mut self, patience: Option<Duration>) -> bool {
        // What the person wants comes first.
        match self.wishes.try_recv() {
            Ok(wish) => {
                self.grant(wish);
                return true;
            }
            Err(TryRecvError::Disconnected) => return false,
            Err(TryRecvError::Empty) => {}
        }
        self.pay();
        let now = self.machine.now();
        match self.keeper.todo(now) {
            Todo::Look => {
                self.keeper.looks();
                self.show();
                let asked = self.machine.look(self.keeper.running());
                self.keeper.looked(asked, self.machine.now());
                self.show();
            }
            Todo::Take(release) => self.take(&release),
            Todo::Glance => {
                let lies = self.machine.lies();
                self.keeper.glanced(lies, now);
                self.show();
            }
            Todo::Tidy => {
                self.machine.tidy();
                self.keeper.tidied(self.machine.now());
            }
            Todo::Wait(wait) => {
                let owed = self.owed.as_ref().map(|owed| owed.at.saturating_sub(now.since));
                let wait = [Some(wait), owed, patience].into_iter().flatten().min().unwrap_or(wait);
                match self.wishes.recv_timeout(wait) {
                    Ok(wish) => self.grant(wish),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return false,
                }
            }
        }
        true
    }

    fn show(&mut self) {
        let seen = self.keeper.seen(self.machine.now());
        if self.told.as_ref() != Some(&seen) {
            self.told = Some(seen.clone());
            (self.tell)(News::Seen(seen.into()));
        }
    }

    fn grant(&mut self, wish: Wish) {
        let now = self.machine.now();
        match wish {
            Wish::Look => self.keeper.look_now(now),
            Wish::Take => {
                self.keeper.take_now();
                // Do not put an idle offer between the press and the first bytes: that would look like a cancelled download.
                if matches!(self.keeper.todo(now), Todo::Take(_)) {
                    return;
                }
            }
            Wish::Stop => {
                self.brake.let_go();
                self.keeper.stop();
            }
            Wish::Choose(choice) => self.keeper.choose(choice, now),
            Wish::GoBack => {
                let went = self.machine.go_back();
                let lies = self.machine.lies();
                self.keeper.glanced(lies, now);
                match went {
                    Ok(Some(_)) => (self.tell)(News::WentBack),
                    // The day was over, and the version before is gone. The button goes with it.
                    Ok(None) => {}
                    Err(error) => self.keeper.not_gone_back(error),
                }
            }
            Wish::PutsIn => self.keeper.puts_in(),
            Wish::PutIn(version, ended) => self.has_put_in(version, ended, now),
            Wish::Arrived | Wish::SaysNothing => {
                if wish == Wish::Arrived {
                    self.keeper.reached(now);
                }
                // Once it has arrived, nothing takes that back.
                if self.owed.as_ref().is_none_or(|owed| owed.wish != Wish::Arrived) {
                    self.owed = Some(Owed { wish, at: now.since, wait: AGAIN });
                }
                self.pay();
            }
        }
        // The screen may have shown a press before anything came of it.
        self.told = None;
        self.show();
    }

    fn has_put_in(&mut self, version: Version, ended: Ended, now: Now) {
        let mut lies = self.machine.lies();
        // The setup does this itself, unless another window works in this person's folder. Otherwise the same file would be offered again.
        if matches!(ended, Ended::Damaged | Ended::Unproven) && lies.waiting.as_ref() == Some(&version) {
            self.machine.forget();
            lies = self.machine.lies();
        }
        let starts_again = self.keeper.has_put_in(version, ended, lies, now);
        (self.tell)(News::SetupEnded);
        if let Some(version) = self.keeper.without_rights().filter(|_| ended == Ended::NoRights) {
            (self.tell)(News::WithoutRights(version.to_owned()));
        }
        if starts_again {
            (self.tell)(News::PutIn);
        }
    }

    /// Writes down how this start went. If that cannot be done, the starter would take the version for one that does not work, so it is tried
    /// again.
    fn pay(&mut self) {
        let now = self.machine.now();
        let Some(mut owed) = self.owed.take_if(|owed| owed.at <= now.since) else { return };
        let version = self.keeper.running().clone();
        let written = if owed.wish == Wish::Arrived { self.machine.arrived(&version) } else { self.machine.says_nothing() };
        if let Err(error) = written {
            log::warn!("updates: how this start went is not written down: {error}");
            owed.at = now.since + owed.wait;
            owed.wait = (owed.wait * 2).min(AGAIN_AT_MOST);
            self.owed = Some(owed);
        }
    }

    fn take(&mut self, release: &Release) {
        self.keeper.takes_up();
        let stop = self.brake.fit();
        self.show();
        let clock = Instant::now();
        let mut last = Duration::ZERO;
        let (keeper, tell, told) = (&mut self.keeper, &mut self.tell, &mut self.told);
        // The clocks of the machine cannot be asked while it works.
        let begun = self.machine.now();
        let taken = self.machine.take(release, &stop, &mut |progress| {
            let since = clock.elapsed();
            let now = Now { at: begun.at.saturating_add(i64::try_from(since.as_millis()).unwrap_or(i64::MAX)), since: begun.since + since };
            let before = told.as_ref().map(|seen| seen.doing);
            if let Some(taken) = keeper.goes_on(release, progress, now) {
                tell(News::Taken(taken));
            }
            let seen = keeper.seen(now);
            // From one step to the next at once, and within one a few times a second.
            let steps = std::mem::discriminant(&seen.doing) != std::mem::discriminant(&before.unwrap_or_default());
            if Some(seen.doing) != before && (steps || since.saturating_sub(last) >= NEWS) {
                last = since;
                *told = Some(seen.clone());
                tell(News::Seen(seen.into()));
            }
        });
        if let Err(error) = &taken {
            log::info!("updates: {}: {error}", release.version);
        }
        let now = self.machine.now();
        self.keeper.took(release, taken, now);
        // What has come is shown at once: until then nothing newer is known, and that would be said.
        self.keeper.glanced(self.machine.lies(), now);
        self.show();
    }
}

/// This computer and GitHub.
pub struct Computer {
    kind: Kind,
    /// `None` for a Coy that lies in none.
    home: Option<Home>,
    github: GitHub,
    began: Instant,
    #[cfg(feature = "updates-trial")]
    trial: Option<coy_release::stand_in::StandIn>,
}

impl Computer {
    pub fn new(kind: Kind, home: Option<Home>) -> Self {
        Self {
            kind,
            home,
            github: GitHub::new(),
            began: Instant::now(),
            #[cfg(feature = "updates-trial")]
            trial: None,
        }
    }

    /// With the GitHub of a trial in place of the real one.
    #[cfg(feature = "updates-trial")]
    pub fn on_trial(mut self, trial: Option<coy_release::stand_in::StandIn>) -> Self {
        if let Some(trial) = trial {
            self.github = trial.github();
            self.trial = Some(trial);
        }
        self
    }

    fn work(&self, home: &Home) -> Result<Work, Error> {
        #[cfg(feature = "updates-trial")]
        if let Some(trial) = &self.trial {
            return trial.work(home);
        }
        Work::begin(home)
    }

    fn at_work<R>(&self, act: impl FnOnce(&Work) -> Result<R, Error>) -> Result<R, Error> {
        // Nobody asks for this where there is no home.
        let Some(home) = &self.home else { return Err(Error::Unfit) };
        act(&self.work(home)?)
    }
}

impl Machine for Computer {
    fn now(&self) -> Now {
        Now { at: crate::strings::now_ms(), since: self.began.elapsed() }
    }

    fn lies(&mut self) -> Lies {
        let Some((home, state)) = self.home.as_ref().and_then(|home| Some((home, home.state().ok()?))) else { return Lies::default() };
        let there = |version: Option<Version>| version.filter(|version| home.has(version));
        Lies { current: there(state.current()), previous: there(state.previous()), waiting: Work::waiting(home) }
    }

    fn look(&mut self, running: &Version) -> Asked {
        match &self.home {
            Some(home) if self.kind.downloads() => self.github.ask(home, running),
            _ => self.github.ask_from(running, &[]),
        }
    }

    fn take(&mut self, release: &Release, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Error> {
        self.at_work(|work| work.take(release, stop, seen))
    }

    fn go_back(&mut self) -> Result<Option<Version>, Error> {
        self.at_work(Work::go_back)
    }

    fn forget(&mut self) {
        let forgotten = self.at_work(|work| {
            work.forget_downloads();
            Ok(())
        });
        if let Err(error) = forgotten {
            log::info!("updates: what was downloaded stays: {error}");
        }
    }

    fn tidy(&mut self) {
        match self.at_work(Work::tidy) {
            Ok(left) if left.is_empty() => {}
            Ok(left) => log::info!("updates: left for the next time: {left:?}"),
            Err(error) => log::info!("updates: nothing was tidied up: {error}"),
        }
    }

    fn arrived(&mut self, version: &Version) -> io::Result<()> {
        self.home.as_ref().map_or(Ok(()), |home| home.arrived(version))
    }

    fn says_nothing(&mut self) -> io::Result<()> {
        self.home.as_ref().map_or(Ok(()), Home::left_to_another)
    }
}

impl Doing {
    /// Something comes down that can be stopped.
    pub fn can_be_stopped(self) -> bool {
        matches!(self, Doing::Downloading(_) | Doing::Installing)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;
    use std::sync::mpsc::{Sender, channel};

    use coy_release::{Answer, Asset, version};

    use super::*;
    use crate::updates::state::{FIRST, Mark, UpdatePrefs};

    fn v(text: &str) -> Version {
        version(text).unwrap()
    }

    fn release() -> Release {
        let asset = || Asset { name: String::new(), size: 1_000 };
        Release { version: v("0.1.0-pre.24"), trial: true, archive: asset(), proof: asset() }
    }

    /// A computer and a GitHub that do what a test has given them to do, and write down what they were asked for.
    #[derive(Default)]
    struct Given {
        since: Duration,
        done: Vec<String>,
        lies: Lies,
        answers: VecDeque<Answer>,
        takes: VecDeque<Result<(), Error>>,
        /// So many times nothing can be written down.
        locked: u32,
        /// Pulls the brake after the first piece.
        stops: Option<Brake>,
        /// All accounts share the home, so what is downloaded waits.
        shared: bool,
    }

    #[derive(Clone)]
    struct Fake(Rc<RefCell<Given>>);

    impl Fake {
        fn done(&self, what: impl Into<String>) {
            self.0.borrow_mut().done.push(what.into());
        }

        fn write(&self, what: &str) -> io::Result<()> {
            self.done(what);
            let mut given = self.0.borrow_mut();
            let locked = given.locked > 0;
            given.locked = given.locked.saturating_sub(1);
            if locked { Err(io::ErrorKind::WouldBlock.into()) } else { Ok(()) }
        }
    }

    impl Machine for Fake {
        fn now(&self) -> Now {
            let since = self.0.borrow().since;
            Now { at: 1_798_000_320_000 + since.as_millis() as i64, since }
        }
        fn lies(&mut self) -> Lies {
            self.0.borrow().lies.clone()
        }
        fn look(&mut self, running: &Version) -> Asked {
            self.done(format!("look from {running}"));
            Asked { answer: self.0.borrow_mut().answers.pop_front().unwrap_or(Answer::Newest), again: Duration::from_secs(4 * 60 * 60) }
        }
        fn take(&mut self, release: &Release, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Error> {
            self.done(format!("take {}", release.version));
            for done in 1..=1_000 {
                seen(Progress::Downloading { done, of: 1_000 });
                if let Some(brake) = self.0.borrow_mut().stops.take() {
                    brake.pull();
                }
                if stop.is_asked() {
                    return Err(Error::Stopped);
                }
            }
            seen(Progress::Checking { done: 1_000, of: 1_000 });
            seen(Progress::Unpacking { done: 1, of: 3_000 });
            let mut given = self.0.borrow_mut();
            let taken = given.takes.pop_front().unwrap_or(Ok(()));
            if taken.is_ok() {
                let there = if given.shared { &mut given.lies.waiting } else { &mut given.lies.current };
                *there = Some(release.version.clone());
            }
            taken
        }
        fn go_back(&mut self) -> Result<Option<Version>, Error> {
            self.done("go back");
            let mut given = self.0.borrow_mut();
            let previous = given.lies.previous.take();
            given.lies.current = previous.clone().or(given.lies.current.take());
            Ok(previous)
        }
        fn forget(&mut self) {
            self.done("forget");
            self.0.borrow_mut().lies.waiting = None;
        }
        fn tidy(&mut self) {
            self.done("tidy");
        }
        fn arrived(&mut self, version: &Version) -> io::Result<()> {
            self.write(&format!("{version} arrived"))
        }
        fn says_nothing(&mut self) -> io::Result<()> {
            self.write("says nothing")
        }
    }

    type News_ = Rc<RefCell<Vec<News>>>;

    struct Rig<T> {
        worker: Worker<Fake, T>,
        given: Rc<RefCell<Given>>,
        news: News_,
        to: Sender<Wish>,
        brake: Brake,
    }

    fn rig(choice: Choice, given: Given) -> Rig<impl FnMut(News)> {
        let (given, news, brake) = (Rc::new(RefCell::new(given)), News_::default(), Brake::default());
        let fake = Fake(given.clone());
        let kind = if given.borrow().shared { Kind::Shared } else { Kind::Installed };
        let keeper = Keeper::new(kind, v("0.1.0-pre.23"), UpdatePrefs { choice, ..UpdatePrefs::default() }, fake.now());
        let (to, wishes) = channel();
        let told = news.clone();
        let worker = Worker::new(fake, keeper, wishes, brake.clone(), move |news| told.borrow_mut().push(news));
        Rig { worker, given, news, to, brake }
    }

    impl<T: FnMut(News)> Rig<T> {
        /// Lets it work until `time` has gone by, with nothing left to do.
        fn work_for(&mut self, time: Duration) {
            let end = self.given.borrow().since + time;
            loop {
                for _ in 0..20 {
                    assert!(self.worker.step(Some(Duration::ZERO)));
                }
                let mut given = self.given.borrow_mut();
                if given.since >= end {
                    break;
                }
                given.since = (given.since + Duration::from_secs(5)).min(end);
            }
        }

        fn done(&self) -> Vec<String> {
            std::mem::take(&mut self.given.borrow_mut().done)
        }

        fn mark(&self) -> Option<Mark> {
            let news = self.news.borrow();
            news.iter().rev().find_map(|news| if let News::Seen(seen) = news { Some(seen.mark()) } else { None }).flatten()
        }
    }

    #[test]
    fn it_arrives_looks_downloads_and_tidies_up() {
        let mut rig = rig(Choice::ByItself, Given { answers: [Answer::Newer(release())].into(), ..Given::default() });
        rig.work_for(Duration::from_secs(30));
        assert_eq!(rig.done(), [""; 0], "nothing before the core was reached");
        rig.to.send(Wish::Arrived).unwrap();
        rig.work_for(Duration::ZERO);
        assert_eq!(rig.done(), ["0.1.0-pre.23 arrived"]);
        rig.work_for(FIRST);
        assert_eq!(rig.done(), ["look from 0.1.0-pre.23", "take 0.1.0-pre.24", "tidy"]);
        assert_eq!(rig.mark(), Some(Mark::Ready(v("0.1.0-pre.24"))));
        // A thousand pieces came in no time, and the screen was not asked to draw each of them.
        let news = rig.news.borrow();
        let loading = |news: &&News| matches!(news, News::Seen(seen) if matches!(seen.doing, Doing::Downloading(_)));
        assert!(news.iter().filter(loading).count() <= 3, "{news:?}");
        assert!(news.iter().any(|news| matches!(news, News::Seen(seen) if seen.doing == Doing::Installing)));
        assert_eq!(news.iter().filter(|news| matches!(news, News::Taken(taken) if taken.version == "0.1.0-pre.24")).count(), 1);
    }

    #[test]
    fn how_a_start_went_is_written_down_in_the_end() {
        let mut rig = rig(Choice::Never, Given { locked: 2, ..Given::default() });
        rig.to.send(Wish::SaysNothing).unwrap();
        rig.work_for(Duration::ZERO);
        rig.to.send(Wish::Arrived).unwrap();
        rig.work_for(Duration::from_secs(20));
        // The first could not be written, and the core came before it was tried again.
        assert_eq!(rig.done(), ["says nothing", "0.1.0-pre.23 arrived", "0.1.0-pre.23 arrived"]);
        rig.to.send(Wish::SaysNothing).unwrap();
        rig.work_for(Duration::from_secs(20));
        assert_eq!(rig.done(), ["says nothing"], "the core ended later, which is written down once");
    }

    #[test]
    fn a_download_ends_when_the_person_wants_it_to() {
        let mut rig = rig(Choice::ByItself, Given { answers: [Answer::Newer(release())].into(), ..Given::default() });
        rig.given.borrow_mut().stops = Some(rig.brake.clone());
        rig.to.send(Wish::Look).unwrap();
        rig.work_for(Duration::ZERO);
        assert_eq!(rig.done(), ["look from 0.1.0-pre.23", "take 0.1.0-pre.24"]);
        // As the window does it: the brake first, and then the wish.
        rig.to.send(Wish::Stop).unwrap();
        rig.work_for(Duration::from_secs(60));
        assert_eq!((rig.done(), rig.mark()), (vec![], None));
        // The person has pressed "Download now" and "Cancel" before anything came of it.
        rig.to.send(Wish::Take).unwrap();
        rig.brake.pull();
        rig.to.send(Wish::Stop).unwrap();
        rig.work_for(Duration::from_secs(60));
        assert_eq!(rig.done(), [""; 0]);
        // And the next press works again.
        rig.to.send(Wish::Take).unwrap();
        rig.work_for(Duration::ZERO);
        assert_eq!(rig.mark(), Some(Mark::Ready(v("0.1.0-pre.24"))));
    }

    #[test]
    fn going_back_has_the_older_version_started_next() {
        let lies = Lies { current: Some(v("0.1.0-pre.23")), previous: Some(v("0.1.0-pre.22")), waiting: None };
        let mut rig = rig(Choice::ByItself, Given { lies, ..Given::default() });
        rig.to.send(Wish::GoBack).unwrap();
        rig.work_for(Duration::ZERO);
        assert_eq!(rig.mark(), Some(Mark::Ready(v("0.1.0-pre.22"))));
        assert!(rig.news.borrow().contains(&News::WentBack));
        // There is no way back any more. Nothing is started again for that.
        rig.news.borrow_mut().clear();
        rig.to.send(Wish::GoBack).unwrap();
        rig.work_for(Duration::ZERO);
        assert!(!rig.news.borrow().contains(&News::WentBack));
    }

    /// A home that all accounts share, with 0.1.0-pre.24 downloaded, and nothing told yet.
    fn shared() -> Rig<impl FnMut(News)> {
        let lies = Lies { current: Some(v("0.1.0-pre.23")), ..Lies::default() };
        let mut rig = rig(Choice::ByItself, Given { shared: true, lies, answers: [Answer::Newer(release())].into(), ..Given::default() });
        rig.to.send(Wish::Look).unwrap();
        rig.work_for(Duration::ZERO);
        assert_eq!(rig.done(), ["look from 0.1.0-pre.23", "take 0.1.0-pre.24"]);
        rig
    }

    fn ends(ended: Ended) -> Wish {
        Wish::PutIn(v("0.1.0-pre.24"), ended)
    }

    #[test]
    fn what_was_downloaded_for_all_accounts_waits_and_nothing_is_called_the_newest_version_before() {
        let rig = shared();
        assert_eq!(rig.mark(), Some(Mark::Waiting(v("0.1.0-pre.24"))));
        let news = rig.news.borrow();
        let seen: Vec<_> = news.iter().filter_map(|news| if let News::Seen(seen) = news { Some(seen) } else { None }).collect();
        let from = seen.iter().position(|seen| matches!(seen.doing, Doing::Downloading(_))).unwrap();
        assert!(seen[from..].iter().all(|seen| seen.newer.is_some() || seen.waiting.is_some()), "{seen:?}");
    }

    #[test]
    fn the_setup_puts_it_in_and_coy_starts_again() {
        let mut rig = shared();
        rig.news.borrow_mut().clear();
        rig.to.send(Wish::PutsIn).unwrap();
        rig.work_for(Duration::from_secs(24 * 60 * 60));
        assert_eq!(rig.done(), [""; 0], "it waits for the setup, for as long as that takes");
        rig.given.borrow_mut().lies = Lies { current: Some(v("0.1.0-pre.24")), previous: Some(v("0.1.0-pre.23")), waiting: None };
        rig.to.send(ends(Ended::Well)).unwrap();
        rig.work_for(Duration::ZERO);
        assert_eq!(rig.mark(), Some(Mark::Ready(v("0.1.0-pre.24"))));
        let news = rig.news.borrow();
        let at = |what: &News| news.iter().position(|news| news == what);
        assert!(at(&News::SetupEnded).unwrap() < at(&News::PutIn).unwrap());
    }

    #[test]
    fn without_rights_that_is_kept_and_a_no_is_not() {
        let mut rig = shared();
        for (ended, kept) in [(Ended::No, false), (Ended::NoRights, true), (Ended::No, false)] {
            rig.news.borrow_mut().clear();
            rig.to.send(Wish::PutsIn).unwrap();
            rig.to.send(ends(ended)).unwrap();
            rig.work_for(Duration::ZERO);
            let news = rig.news.borrow();
            assert_eq!(news.contains(&News::WithoutRights("0.1.0-pre.24".into())), kept, "{ended:?}");
            assert!(news.contains(&News::SetupEnded) && !news.contains(&News::PutIn));
        }
        assert_eq!(rig.done(), [""; 0]);
    }

    #[test]
    fn a_download_of_no_use_goes_and_comes_again() {
        let mut rig = shared();
        rig.given.borrow_mut().answers = [Answer::Newer(release())].into();
        rig.to.send(Wish::PutsIn).unwrap();
        // The setup could not throw it away, because another window was at work in the same folder.
        rig.to.send(ends(Ended::Damaged)).unwrap();
        rig.work_for(Duration::ZERO);
        assert_eq!(rig.done(), ["forget", "look from 0.1.0-pre.23", "take 0.1.0-pre.24"]);
        assert_eq!(rig.mark(), Some(Mark::Waiting(v("0.1.0-pre.24"))));
        // Another window has brought the next version since. That one stays.
        rig.given.borrow_mut().lies.waiting = Some(v("0.1.0-pre.25"));
        rig.to.send(Wish::PutsIn).unwrap();
        rig.to.send(ends(Ended::Unproven)).unwrap();
        rig.work_for(Duration::ZERO);
        assert_eq!((rig.done(), rig.mark()), (vec![], Some(Mark::Waiting(v("0.1.0-pre.25")))));
    }

    #[test]
    fn it_ends_when_the_window_is_gone() {
        let rig = rig(Choice::Never, Given::default());
        drop(rig.to);
        rig.worker.run();
    }
}
