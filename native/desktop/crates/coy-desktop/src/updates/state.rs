//! What this Coy knows of newer versions, and what it does next. It has no window, no network and no clock of its own: [`worker`](super::worker)
//! does what [`Keeper::todo`] says and tells it what came of that, and the screen draws what is [`Seen`].

use std::time::Duration;

use coy_release::{Answer, Asked, Error, Progress, Release, Version};
use serde::{Deserialize, Serialize};

use super::setup::Ended;

/// How long after the core was reached the first look comes: whoever starts Coy wants to work, and not to share the network with it.
pub const FIRST: Duration = Duration::from_secs(60);
/// By itself Coy downloads one version in this time. There are days with eight of them, each of 200 MB.
const A_DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// When it broke off, or something was in the way that may be gone soon.
const SOON: Duration = Duration::from_secs(10 * 60);
/// When nothing changes until the person does something.
const LATER: Duration = Duration::from_secs(4 * 60 * 60);
/// How often it is looked whether another window has brought a new version, and how often while one is at it. The first is also how late a
/// computer that has slept may find out that it is time.
const GLANCE: Duration = Duration::from_secs(10 * 60);
const GLANCE_WHILE_BUSY: Duration = Duration::from_secs(30);
/// So often a download may come down damaged before the person hears of it.
const TRIES: u32 = 3;

/// What the person wants of newer versions (Settings, About).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    /// They are downloaded, and the next start is of the new one. Where all accounts share Coy, the person has it put in first.
    #[default]
    ByItself,
    /// The rail says that there is one.
    Tell,
    /// Nobody is asked.
    Never,
}

/// The last version that was downloaded, or begun to be, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    pub version: String,
    /// Unix time in milliseconds.
    pub at: i64,
}

/// The part of the desktop's preferences that is about this.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdatePrefs {
    pub choice: Choice,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken: Option<Taken>,
    /// Nobody with an administrator's rights was there when this version was to be put in for all accounts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub without_rights: Option<String>,
}

impl UpdatePrefs {
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// What does not read, as from a later version, is as if it were not there. The other preferences are none the worse for it.
    pub fn leniently<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(from)?;
        let part = |name: &str| value.get(name).cloned().unwrap_or_default();
        Ok(Self {
            choice: serde_json::from_value(part("choice")).unwrap_or_default(),
            taken: serde_json::from_value(part("taken")).unwrap_or_default(),
            without_rights: serde_json::from_value(part("withoutRights")).unwrap_or_default(),
        })
    }
}

/// Where this Coy came from, which decides what it can do about a newer version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It lies in a home of this person's, and brings itself up to date.
    Installed,
    /// It lies in one that all accounts of the computer share. It downloads, and what has come is put in by the setup, with an administrator's
    /// rights and only when the person has pressed the button.
    Shared,
    /// Somebody unpacked an archive: it tells of a newer version.
    Unpacked,
    /// Built from the sources: no release is newer or older than it.
    NoRelease,
}

impl Kind {
    /// Whether it gets newer versions itself.
    pub fn downloads(self) -> bool {
        matches!(self, Kind::Installed | Kind::Shared)
    }
}

/// Two clocks. That of the day can be put forward or back, and the other one may stand still while the computer sleeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    /// Unix time in milliseconds.
    pub at: i64,
    /// Since the program began.
    pub since: Duration,
}

/// A moment to come, by whichever clock gets there first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Due(Now);

fn millis(time: Duration) -> i64 {
    i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
}

impl Due {
    fn after(now: Now, wait: Duration) -> Self {
        Self(Now { at: now.at.saturating_add(millis(wait)), since: now.since.saturating_add(wait) })
    }

    fn left(self, now: Now) -> Duration {
        let by_day = Duration::from_millis(self.0.at.saturating_sub(now.at).try_into().unwrap_or(0));
        by_day.min(self.0.since.saturating_sub(now.since))
    }

    fn is_over(self, now: Now) -> bool {
        self.left(now).is_zero()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Doing {
    #[default]
    Nothing,
    Looking,
    /// In percent.
    Downloading(u8),
    /// It is compared with its proof and unpacked.
    Installing,
}

/// What went wrong last, and with which version. Without one it was not even found out whether there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    pub version: Option<Version>,
    pub error: Error,
}

/// Coy's setup did not put this version in for all accounts. The number is the one that it ended with, if it got to its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotPutIn {
    pub version: Version,
    pub code: Option<i32>,
}

/// Which versions lie in the home: the one that is started next, and the one before it, as far as they can be started.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lies {
    pub current: Option<Version>,
    pub previous: Option<Version>,
    /// This one was downloaded for a home that all accounts share, and is newer than what they have.
    pub waiting: Option<Version>,
}

/// What the screen shows of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub kind: Kind,
    pub running: Version,
    pub choice: Choice,
    pub doing: Doing,
    /// The next start is of this one. After going back that is an older one.
    pub ready: Option<Version>,
    /// This one is downloaded, and has to be put in for all accounts with an administrator's rights.
    pub waiting: Option<Version>,
    /// That is being done, or the system asks for the rights.
    pub putting_in: bool,
    /// There were no rights when it was tried with the one that waits.
    pub without_rights: bool,
    pub not_put_in: Option<NotPutIn>,
    /// The setup could do nothing with the download of this version, so it comes once more.
    pub again: Option<Version>,
    /// The system that asks for the rights is Windows, which asks in its own way.
    pub windows: bool,
    /// The person can go back to this one.
    pub previous: Option<Version>,
    /// It is there and was not taken.
    pub newer: Option<Version>,
    /// When it will be, if nothing is in the way but that one was downloaded today.
    pub by_itself_at: Option<i64>,
    /// When GitHub last answered, and when it is asked again.
    pub looked_at: Option<i64>,
    pub again_at: Option<i64>,
    pub trouble: Option<Trouble>,
}

/// What the mark in the rail stands for. Without one there is nothing to be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The next start is of this version.
    Ready(Version),
    /// It can be put in for all accounts.
    Waiting(Version),
    /// It could be, but nobody was there who has the rights.
    WithoutRights(Version),
    /// It was to be put in, and is downloaded once more for that.
    Again(Version),
    /// The person wants to be told, and can have it.
    Offered(Version),
    /// Coy cannot take it itself.
    ByHand(Version),
    /// It could not be shown that this one is Coy's.
    Unproven(Version),
}

impl Mark {
    pub fn version(&self) -> &Version {
        match self {
            Mark::Ready(version) | Mark::Waiting(version) | Mark::WithoutRights(version) | Mark::Again(version) => version,
            Mark::Offered(version) | Mark::ByHand(version) | Mark::Unproven(version) => version,
        }
    }
}

impl Seen {
    pub fn new(kind: Kind, running: Version, choice: Choice) -> Self {
        Self {
            kind,
            running,
            choice,
            doing: Doing::Nothing,
            ready: None,
            waiting: None,
            putting_in: false,
            without_rights: false,
            not_put_in: None,
            again: None,
            windows: cfg!(windows),
            previous: None,
            newer: None,
            by_itself_at: None,
            looked_at: None,
            again_at: None,
            trouble: None,
        }
    }

    pub fn mark(&self) -> Option<Mark> {
        let failed = self.trouble.as_ref().filter(|trouble| trouble.version.is_some());
        if let Some(Trouble { version: Some(version), error: Error::Unproven }) = failed {
            return Some(Mark::Unproven(version.clone()));
        }
        if let Some(ready) = &self.ready {
            return Some(Mark::Ready(ready.clone()));
        }
        // Whoever has no administrator at hand is told once, and not every day.
        if let Some(waiting) = self.waiting.as_ref().filter(|_| !self.without_rights || self.putting_in) {
            return Some(Mark::Waiting(waiting.clone()));
        }
        let newer = self.newer.clone().filter(|_| matches!(self.doing, Doing::Nothing | Doing::Looking))?;
        let cannot = failed.is_some_and(|trouble| matches!(trouble.error, Error::NotWritable { .. } | Error::Unfit | Error::Damaged));
        if self.kind == Kind::Unpacked || cannot {
            return Some(Mark::ByHand(newer));
        }
        (self.choice == Choice::Tell).then_some(Mark::Offered(newer))
    }

    /// What whoever has pressed the button beside the mark hears, though there is no mark for it. It goes when they have read it.
    pub fn answer(&self) -> Option<Mark> {
        match (&self.waiting, &self.again) {
            _ if self.ready.is_some() || self.putting_in => None,
            (Some(waiting), _) if self.without_rights => Some(Mark::WithoutRights(waiting.clone())),
            (None, Some(again)) => Some(Mark::Again(again.clone())),
            _ => None,
        }
    }

    /// A press on "Check now" does something.
    pub fn can_look(&self) -> bool {
        self.kind != Kind::NoRelease && self.choice != Choice::Never && self.doing == Doing::Nothing
    }

    /// The version that a press on "Download now" would get. It is none where trying again changes nothing, or where another window is at it.
    pub fn can_take(&self) -> Option<&Version> {
        let vain = |trouble: &Trouble| matches!(trouble.error, Error::Unproven | Error::Unfit | Error::Busy);
        let vain = self.trouble.as_ref().is_some_and(vain);
        self.newer.as_ref().filter(|_| self.kind.downloads() && self.doing == Doing::Nothing && !vain)
    }

    /// The version that a press on "Install for all accounts" would put in. It is none while the setup is at it, this person's or another one's.
    pub fn can_put_in(&self) -> Option<&Version> {
        self.waiting.as_ref().filter(|_| !self.putting_in && !self.is_busy() && !self.doing.can_be_stopped())
    }

    /// Another program is at it.
    pub fn is_busy(&self) -> bool {
        self.trouble.as_ref().is_some_and(|trouble| trouble.error == Error::Busy)
    }

    /// The version whose news the person may want to read: one that comes, and that is known to be Coy's as far as it was looked at.
    pub fn news(&self) -> Option<&Version> {
        let unproven = self.trouble.as_ref().is_some_and(|trouble| trouble.error == Error::Unproven);
        let ready = self.ready.as_ref().filter(|ready| **ready > self.running);
        let comes = self.waiting.as_ref().or(self.newer.as_ref().filter(|_| !unproven));
        ready.or(comes.filter(|_| self.ready.is_none()))
    }
}

/// What is to be done next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Todo {
    Look,
    Take(Release),
    /// To see what lies in the home.
    Glance,
    Tidy,
    /// Nothing for so long, unless the person wants something.
    Wait(Duration),
}

pub struct Keeper {
    seen: Seen,
    /// The newer version, as GitHub has it.
    release: Option<Release>,
    taken: Option<Taken>,
    look: Option<Due>,
    glance: Due,
    tidy: Option<Due>,
    /// The person wants it now, whatever was downloaded today.
    wanted: bool,
    /// Nothing is taken before GitHub was asked again.
    rests: bool,
    /// This one is not taken without being asked for: it is not right, or the person has stopped it.
    refused: Option<Version>,
    /// How often this one came down damaged.
    damaged: Option<(Version, u32)>,
    /// How often the setup could do nothing with the download of this one. That it comes down whole in between puts nothing right.
    of_no_use: Option<(Version, u32)>,
    without_rights: Option<String>,
    /// The setup of this version cannot put that one in, though it lies there.
    unfit: Option<Version>,
}

impl Keeper {
    pub fn new(kind: Kind, running: Version, prefs: UpdatePrefs, now: Now) -> Self {
        Self {
            seen: Seen::new(kind, running, prefs.choice),
            release: None,
            taken: prefs.taken,
            look: None,
            glance: Due(now),
            tidy: None,
            wanted: false,
            rests: false,
            refused: None,
            damaged: None,
            of_no_use: None,
            without_rights: prefs.without_rights,
            unfit: None,
        }
    }

    pub fn seen(&self, now: Now) -> Seen {
        let mut seen = self.seen.clone();
        seen.again_at = self.look.map(|due| due.0.at);
        let waits_for_the_day = |release: &&Release| {
            let goes = seen.kind.downloads() && seen.choice == Choice::ByItself && seen.doing == Doing::Nothing;
            goes && !self.rests && self.refused.as_ref() != Some(&release.version)
        };
        seen.by_itself_at = self.release.as_ref().filter(waits_for_the_day).and_then(|release| self.day_ends(&release.version, now));
        seen
    }

    pub fn running(&self) -> &Version {
        &self.seen.running
    }

    // ── what is next ──

    pub fn todo(&self, now: Now) -> Todo {
        // The setup is copying what lies in the downloads, and another download would begin by taking that away.
        if self.seen.putting_in {
            return Todo::Wait(GLANCE);
        }
        let over = |due: Option<Due>| due.is_some_and(|due| due.is_over(now));
        // First, because another window may have downloaded today's version.
        if over(Some(self.glance)) {
            return Todo::Glance;
        }
        if let Some(release) = self.release.as_ref().filter(|release| self.takes(release, now)) {
            return Todo::Take(release.clone());
        }
        if over(self.look) {
            return Todo::Look;
        }
        if over(self.tidy) {
            return Todo::Tidy;
        }
        let dues = [self.look, Some(self.glance), self.tidy].into_iter().flatten().map(|due| due.left(now));
        let day = self.release.as_ref().and_then(|release| self.day_ends(&release.version, now));
        let day = day.map(|at| Duration::from_millis(at.saturating_sub(now.at).try_into().unwrap_or(0)));
        Todo::Wait(dues.chain(day).min().unwrap_or(GLANCE).max(Duration::from_millis(1)))
    }

    fn takes(&self, release: &Release, now: Now) -> bool {
        let by_itself = self.seen.choice == Choice::ByItself && self.refused.as_ref() != Some(&release.version) && !self.rests;
        self.seen.kind.downloads() && (self.wanted || by_itself && self.day_ends(&release.version, now).is_none())
    }

    /// When the day ends on which another version than this one was downloaded, if it has not ended yet. One that broke off goes on at any time.
    fn day_ends(&self, version: &Version, now: Now) -> Option<i64> {
        let taken = self.taken.as_ref().filter(|taken| taken.version != version.to_string())?;
        // A clock that has been wrong must not keep it from ever downloading again.
        let ends = taken.at.saturating_add(millis(A_DAY));
        (taken.at <= now.at && now.at < ends).then_some(ends)
    }

    // ── what the person wants ──

    /// "Check now".
    pub fn look_now(&mut self, now: Now) {
        if self.seen.kind == Kind::NoRelease || self.seen.choice == Choice::Never {
            return;
        }
        self.wanted = self.seen.choice == Choice::ByItself;
        self.release = None;
        self.look = Some(Due(now));
    }

    /// "Download now".
    pub fn take_now(&mut self) {
        self.wanted = self.release.is_some();
    }

    /// What was being downloaded, or was about to be, is not taken before the person wants it again.
    pub fn stop(&mut self) {
        self.wanted = false;
        self.refused = self.release.as_ref().map(|release| release.version.clone()).or(self.refused.take());
    }

    pub fn choose(&mut self, choice: Choice, now: Now) {
        let before = std::mem::replace(&mut self.seen.choice, choice);
        if self.seen.kind == Kind::NoRelease || before == choice {
            return;
        }
        if choice == Choice::Never {
            self.nothing_newer();
            self.look = None;
            self.wanted = false;
            self.seen.again = None;
        } else if before == Choice::Never {
            self.look = Some(Due(now));
        }
    }

    // ── what has happened ──

    /// The core took this version. From now on it looks by itself.
    pub fn reached(&mut self, now: Now) {
        if self.tidy.is_some() || self.seen.kind == Kind::NoRelease {
            return;
        }
        let first = Due::after(now, FIRST);
        self.tidy = Some(first);
        if self.seen.choice != Choice::Never && self.look.is_none() {
            self.look = Some(first);
        }
    }

    pub fn looks(&mut self) {
        self.seen.doing = Doing::Looking;
    }

    pub fn looked(&mut self, asked: Asked, now: Now) {
        self.seen.doing = Doing::Nothing;
        // The person may have thought better of it while GitHub was asked.
        if self.seen.choice == Choice::Never {
            return;
        }
        self.look = Some(Due::after(now, asked.again));
        self.glance = Due(now);
        match asked.answer {
            Answer::Newest => {
                self.seen.looked_at = Some(now.at);
                self.nothing_newer();
                self.wanted = false;
                self.seen.again = None;
            }
            Answer::Newer(release) => {
                self.seen.looked_at = Some(now.at);
                self.rests = false;
                // What was wrong with this one still is.
                let same = |trouble: &Trouble| trouble.version.as_ref() == Some(&release.version) && self.refused.as_ref() == Some(&release.version);
                if !self.seen.trouble.as_ref().is_some_and(same) {
                    self.seen.trouble = None;
                }
                self.seen.newer = Some(release.version.clone());
                self.release = Some(release);
            }
            Answer::Unknown(error) => {
                self.wanted = false;
                self.rests = true;
                self.seen.again = None;
                // That GitHub cannot be reached does not put a graver thing right.
                if self.seen.trouble.as_ref().is_none_or(|trouble| trouble.version.is_none() || self.refused != trouble.version) {
                    self.seen.trouble = Some(Trouble { version: None, error });
                }
            }
        }
    }

    pub fn takes_up(&mut self) {
        self.seen.doing = Doing::Downloading(0);
        self.seen.trouble = None;
        // Only one version lies in the downloads.
        self.seen.waiting = None;
        self.seen.not_put_in = None;
    }

    /// Gives back what is to be written down: the first bytes of a version count as that day's.
    pub fn goes_on(&mut self, release: &Release, progress: Progress, now: Now) -> Option<Taken> {
        let Progress::Downloading { done, of } = progress else {
            self.seen.doing = Doing::Installing;
            return None;
        };
        self.seen.doing = Doing::Downloading(u8::try_from(done.saturating_mul(100) / of.max(1)).unwrap_or(100).min(100));
        let version = release.version.to_string();
        if self.taken.as_ref().is_some_and(|taken| taken.version == version) {
            return None;
        }
        self.taken = Some(Taken { version, at: now.at });
        self.taken.clone()
    }

    pub fn took(&mut self, release: &Release, result: Result<(), Error>, now: Now) {
        self.seen.doing = Doing::Nothing;
        self.seen.again = None;
        self.wanted = false;
        self.glance = Due(now);
        let Err(error) = result else {
            self.nothing_newer();
            return;
        };
        self.rests = true;
        let version = release.version.clone();
        let (again, told) = match &error {
            Error::Stopped => {
                self.refused = Some(version.clone());
                (LATER, false)
            }
            Error::Unproven | Error::Unfit => {
                self.refused = Some(version.clone());
                (LATER, true)
            }
            Error::Damaged => {
                let before = self.damaged.take().filter(|(damaged, _)| *damaged == version).map_or(0, |(_, times)| times);
                self.damaged = Some((version.clone(), before + 1));
                let enough = before + 1 >= TRIES;
                if enough {
                    self.refused = Some(version.clone());
                }
                (if enough { LATER } else { SOON }, enough)
            }
            Error::NoRoom { .. } | Error::NotWritable { .. } => (LATER, true),
            Error::Busy | Error::Unreachable | Error::TooManyQuestions | Error::Clock => (SOON, true),
        };
        self.look = self.look.map(|_| Due::after(now, again));
        self.seen.trouble = told.then_some(Trouble { version: Some(version), error });
    }

    pub fn glanced(&mut self, lies: Lies, now: Now) {
        let ready = lies.current.filter(|current| *current != self.seen.running);
        let waiting = lies.waiting.filter(|waiting| self.unfit.as_ref() != Some(waiting));
        let new = [ready.as_ref().filter(|_| ready != self.seen.ready), waiting.as_ref().filter(|_| waiting != self.seen.waiting)];
        for brought in new.into_iter().flatten() {
            // If it was not this window, it was another one, and that was the version of the day for both.
            if *brought > self.seen.running && self.taken.as_ref().is_none_or(|taken| taken.version != brought.to_string()) {
                self.taken = Some(Taken { version: brought.to_string(), at: now.at });
            }
        }
        // The one that was at it is through, or has given up and left the download where it was.
        if self.seen.is_busy() && (new[0].is_some() || waiting.is_some()) {
            self.seen.trouble = None;
        }
        // In a shared home GitHub is asked what follows on the version of all accounts, and that is the one that waits, for as long as it does.
        let is_there = |release: &Release| [&ready, &waiting].into_iter().flatten().any(|there| *there == release.version);
        if self.release.as_ref().is_some_and(is_there) {
            self.nothing_newer();
            self.wanted = false;
        }
        if ready.is_some() || waiting.is_some() && self.seen.not_put_in.as_ref().is_some_and(|not| Some(&not.version) != waiting.as_ref()) {
            self.seen.not_put_in = None;
        }
        // While another version is ready, the one before it is the one that runs.
        self.seen.previous = lies.previous.filter(|previous| ready.is_none() && *previous != self.seen.running);
        self.seen.without_rights = waiting.as_ref().is_some_and(|waiting| self.without_rights.as_ref() == Some(&waiting.to_string()));
        self.seen.ready = ready;
        self.seen.waiting = waiting;
        self.glance = Due::after(now, if self.seen.is_busy() { GLANCE_WHILE_BUSY } else { GLANCE });
    }

    // ── a home that all accounts share ──

    /// The person has pressed the button: the setup is started, and the system asks for the rights.
    pub fn puts_in(&mut self) {
        self.seen.putting_in = true;
        self.seen.not_put_in = None;
    }

    /// The setup that was to put in `version` has ended. `lies` is what is there now. Gives back whether Coy is to start again, because the person
    /// wanted the version and it is there, whoever has put it in.
    pub fn has_put_in(&mut self, version: Version, ended: Ended, lies: Lies, now: Now) -> bool {
        self.seen.putting_in = false;
        self.glanced(lies, now);
        if ended != Ended::No && self.seen.ready.as_ref().is_some_and(|ready| *ready > self.seen.running) {
            return true;
        }
        // Another window has brought the next one meanwhile, and nothing is known of that.
        if self.seen.waiting.as_ref().is_some_and(|waiting| *waiting != version) {
            return false;
        }
        match ended {
            Ended::No => {}
            Ended::NoRights => {
                self.seen.without_rights = self.seen.waiting.is_some();
                self.without_rights = Some(version.to_string());
            }
            Ended::Busy => {
                self.seen.trouble = Some(Trouble { version: Some(version), error: Error::Busy });
                self.glance = Due::after(now, GLANCE_WHILE_BUSY);
            }
            Ended::Damaged => self.comes_again(version, Error::Damaged, now),
            Ended::Unproven => self.comes_again(version, Error::Unproven, now),
            Ended::Unfit => {
                self.unfit = Some(version.clone());
                self.seen.waiting = None;
                self.is_not_right(version, Error::Unfit, now);
            }
            // It says that the version is there, and it cannot be started.
            Ended::Well => self.seen.not_put_in = Some(NotPutIn { version, code: None }),
            Ended::Badly(code) => self.seen.not_put_in = Some(NotPutIn { version, code }),
        }
        false
    }

    /// The version for which there were no rights, to be written down.
    pub fn without_rights(&self) -> Option<&str> {
        self.without_rights.as_deref()
    }

    /// The download was of no use to the setup and is gone. The person wants the version, so it comes at once, but not for ever.
    fn comes_again(&mut self, version: Version, error: Error, now: Now) {
        self.seen.waiting = None;
        let before = self.of_no_use.take().filter(|(of_no_use, _)| *of_no_use == version).map_or(0, |(_, times)| times);
        self.of_no_use = Some((version.clone(), before + 1));
        if before + 1 >= TRIES {
            self.is_not_right(version, error, now);
        } else if self.seen.choice == Choice::Never {
            // GitHub is not to be asked.
            self.seen.not_put_in = Some(NotPutIn { version, code: None });
        } else {
            self.seen.again = Some(version);
            self.release = None;
            self.wanted = true;
            self.look = Some(Due(now));
        }
    }

    /// It is not taken again by itself, and what is wrong is told until something newer is there.
    fn is_not_right(&mut self, version: Version, error: Error, now: Now) {
        self.refused = Some(version.clone());
        self.seen.newer = Some(version.clone());
        self.seen.trouble = Some(Trouble { version: Some(version), error });
        // What can be had is known only after another look.
        self.look = self.look.map(|_| Due(now));
    }

    pub fn tidied(&mut self, now: Now) {
        self.tidy = Some(Due::after(now, LATER));
    }

    /// The person wanted to go back, and it did not happen.
    pub fn not_gone_back(&mut self, error: Error) {
        self.seen.trouble = Some(Trouble { version: None, error });
    }

    fn nothing_newer(&mut self) {
        self.release = None;
        self.refused = None;
        self.damaged = None;
        self.rests = false;
        self.seen.newer = None;
        self.seen.trouble = None;
    }
}

#[cfg(test)]
mod tests {
    use coy_release::{Asset, version};

    use super::*;

    const HOUR: Duration = Duration::from_secs(60 * 60);
    const NOON: i64 = 1_798_000_320_000;

    fn v(text: &str) -> Version {
        version(text).unwrap()
    }

    fn release(text: &str) -> Release {
        let asset = |ending: &str| Asset { name: format!("coy-{text}.{ending}"), size: 1_000 };
        Release { version: v(text), trial: true, archive: asset("tar.gz"), proof: asset("sigstore.json") }
    }

    fn newer(text: &str) -> Asked {
        Asked { answer: Answer::Newer(release(text)), again: LATER }
    }

    fn newest() -> Asked {
        Asked { answer: Answer::Newest, again: LATER }
    }

    fn unknown(error: Error) -> Asked {
        Asked { answer: Answer::Unknown(error), again: SOON }
    }

    /// A Coy with a clock that goes on when it is told to. What is to be done is done at once, and nothing comes of it but what a test says.
    struct Trial {
        keeper: Keeper,
        now: Now,
        lies: Lies,
    }

    impl Trial {
        fn of(kind: Kind, prefs: UpdatePrefs) -> Self {
            let now = Now { at: NOON, since: Duration::ZERO };
            let mut trial = Trial { keeper: Keeper::new(kind, v("0.1.0-pre.23"), prefs, now), now, lies: Lies::default() };
            trial.lies.current = Some(v("0.1.0-pre.23"));
            trial
        }

        /// One that has reached its core, a while ago.
        fn new(choice: Choice) -> Self {
            Self::begun(Kind::Installed, UpdatePrefs { choice, ..UpdatePrefs::default() })
        }

        fn begun(kind: Kind, prefs: UpdatePrefs) -> Self {
            let mut trial = Self::of(kind, prefs);
            trial.keeper.reached(trial.now);
            trial.go_on(FIRST);
            trial
        }

        /// One that all accounts share, with 0.1.0-pre.24 downloaded.
        fn shared(choice: Choice) -> Self {
            let mut trial = Self::begun(Kind::Shared, UpdatePrefs { choice, ..UpdatePrefs::default() });
            trial.looks(newer("0.1.0-pre.24"));
            trial.keeper.take_now();
            trial.takes("0.1.0-pre.24", Ok(()));
            trial.next();
            trial
        }

        /// The person presses the button, and the setup ends like this. What it leaves behind is in `lies`.
        fn puts_in(&mut self, ended: Ended) -> bool {
            let version = self.seen().can_put_in().cloned().expect("there is a button");
            self.keeper.puts_in();
            assert_eq!((self.seen().can_put_in(), self.seen().mark()), (None, Some(Mark::Waiting(version.clone()))));
            if ended == Ended::Well {
                self.is_there_for_all(&version.to_string());
            }
            self.keeper.has_put_in(version, ended, self.lies.clone(), self.now)
        }

        /// Somebody has put this version in for all accounts.
        fn is_there_for_all(&mut self, text: &str) {
            let waiting = self.lies.waiting.take().filter(|waiting| *waiting > v(text));
            self.lies = Lies { current: Some(v(text)), previous: self.lies.current.take(), waiting };
        }

        fn go_on(&mut self, time: Duration) {
            self.now = Now { at: self.now.at + millis(time), since: self.now.since + time };
        }

        /// What is next, but for a look into the home and tidying up, which are done.
        fn next(&mut self) -> Todo {
            loop {
                match self.keeper.todo(self.now) {
                    Todo::Glance => self.keeper.glanced(self.lies.clone(), self.now),
                    Todo::Tidy => self.keeper.tidied(self.now),
                    next => return next,
                }
            }
        }

        fn waits(&mut self) -> bool {
            matches!(self.next(), Todo::Wait(_))
        }

        #[track_caller]
        fn looks(&mut self, asked: Asked) {
            assert_eq!(self.next(), Todo::Look);
            self.keeper.looks();
            self.keeper.looked(asked, self.now);
        }

        /// Takes this version, with a first piece of it.
        #[track_caller]
        fn takes(&mut self, text: &str, result: Result<(), Error>) -> Option<Taken> {
            assert_eq!(self.next(), Todo::Take(release(text)));
            self.keeper.takes_up();
            let taken = self.keeper.goes_on(&release(text), Progress::Downloading { done: 420, of: 1_000 }, self.now);
            assert_eq!(self.seen().doing, Doing::Downloading(42));
            if result.is_ok() {
                self.lies = if self.seen().kind == Kind::Shared {
                    Lies { waiting: Some(v(text)), ..self.lies.clone() }
                } else {
                    Lies { current: Some(v(text)), previous: Some(v("0.1.0-pre.23")), waiting: None }
                };
            }
            self.keeper.took(&release(text), result, self.now);
            taken
        }

        fn seen(&self) -> Seen {
            self.keeper.seen(self.now)
        }

        fn mark(&mut self) -> Option<Mark> {
            self.next();
            self.seen().mark()
        }

        fn trouble(&self) -> Option<Error> {
            self.seen().trouble.map(|trouble| trouble.error)
        }
    }

    #[test]
    fn it_looks_a_while_after_the_core_was_reached_and_never_before() {
        let mut trial = Trial::of(Kind::Installed, UpdatePrefs::default());
        trial.go_on(10 * HOUR);
        assert!(trial.waits(), "there is no core");
        trial.keeper.reached(trial.now);
        assert!(trial.waits());
        trial.go_on(FIRST - Duration::from_secs(1));
        assert!(trial.waits());
        trial.go_on(Duration::from_secs(1));
        trial.looks(newest());
        assert_eq!((trial.seen().looked_at, trial.mark()), (Some(trial.now.at), None));
        // The link came back after it broke, which begins nothing anew.
        trial.keeper.reached(trial.now);
        trial.go_on(LATER - Duration::from_secs(1));
        assert!(trial.waits());
        trial.go_on(Duration::from_secs(1));
        trial.looks(newest());
    }

    #[test]
    fn a_new_version_is_downloaded_and_is_ready_until_the_next_start() {
        let mut trial = Trial::new(Choice::ByItself);
        trial.looks(newer("0.1.0-pre.24"));
        assert_eq!(trial.mark(), None, "nothing is to be done while it comes");
        assert_eq!(trial.takes("0.1.0-pre.24", Ok(())), Some(Taken { version: "0.1.0-pre.24".into(), at: trial.now.at }));
        assert!(trial.waits());
        assert_eq!(trial.mark(), Some(Mark::Ready(v("0.1.0-pre.24"))));
        assert_eq!(trial.seen().previous, None, "the version before it is the one that runs");
        // GitHub is asked what follows on the one that waits.
        trial.go_on(LATER);
        trial.looks(newest());
        assert_eq!(trial.mark(), Some(Mark::Ready(v("0.1.0-pre.24"))));
    }

    #[test]
    fn by_itself_it_downloads_one_version_a_day_and_says_when_the_next_one_comes() {
        let mut trial = Trial::new(Choice::ByItself);
        trial.looks(newer("0.1.0-pre.24"));
        trial.takes("0.1.0-pre.24", Ok(()));
        let day_ends = trial.now.at + millis(A_DAY);
        trial.go_on(LATER);
        trial.looks(newer("0.1.0-pre.25"));
        assert!(trial.waits());
        assert_eq!((trial.seen().newer, trial.seen().by_itself_at), (Some(v("0.1.0-pre.25")), Some(day_ends)));
        // A press gets it at once, after another look. This one was started again since.
        let taken = Some(Taken { version: "0.1.0-pre.24".into(), at: day_ends - millis(A_DAY) });
        let keeper = Keeper::new(Kind::Installed, v("0.1.0-pre.23"), UpdatePrefs { taken, ..UpdatePrefs::default() }, trial.now);
        let mut pressed = Trial { keeper, ..trial };
        pressed.keeper.look_now(pressed.now);
        pressed.looks(newer("0.1.0-pre.25"));
        pressed.takes("0.1.0-pre.25", Ok(()));
        assert_eq!(pressed.mark(), Some(Mark::Ready(v("0.1.0-pre.25"))));
    }

    #[test]
    fn the_day_goes_on_when_coy_is_started_again() {
        let taken = |hours: u32| Some(Taken { version: "0.1.0-pre.23".into(), at: NOON - millis(HOUR * hours) });
        let begun = |taken: Option<Taken>| {
            let mut trial = Trial::of(Kind::Installed, UpdatePrefs { taken, ..UpdatePrefs::default() });
            trial.keeper.reached(trial.now);
            trial.go_on(FIRST);
            trial.looks(newer("0.1.0-pre.24"));
            trial
        };
        let mut trial = begun(taken(20));
        // It wakes up for it, and not only when it looks the next time.
        let Todo::Wait(wait) = trial.next() else { panic!("a version was downloaded today") };
        assert!(wait <= 4 * HOUR);
        trial.go_on(4 * HOUR - FIRST);
        assert_eq!(trial.next(), Todo::Take(release("0.1.0-pre.24")));
        assert_eq!(begun(taken(25)).next(), Todo::Take(release("0.1.0-pre.24")));
        // A clock that was a year ahead when it was written down does not hold it up for a year.
        let ahead = Some(Taken { version: "0.1.0-pre.23".into(), at: NOON + millis(365 * 24 * HOUR) });
        assert_eq!(begun(ahead).next(), Todo::Take(release("0.1.0-pre.24")));
        // One that broke off is gone on with on the same day.
        let same = Some(Taken { version: "0.1.0-pre.24".into(), at: NOON - millis(HOUR) });
        assert_eq!(begun(same).next(), Todo::Take(release("0.1.0-pre.24")));
    }

    #[test]
    fn who_only_wants_to_be_told_is_told_and_downloads_when_they_press() {
        let mut trial = Trial::new(Choice::Tell);
        trial.looks(newer("0.1.0-pre.24"));
        assert!(trial.waits());
        assert_eq!(trial.mark(), Some(Mark::Offered(v("0.1.0-pre.24"))));
        trial.keeper.look_now(trial.now);
        trial.looks(newer("0.1.0-pre.24"));
        assert!(trial.waits(), "to check is not to download, for them");
        trial.keeper.take_now();
        trial.takes("0.1.0-pre.24", Ok(()));
        assert_eq!(trial.mark(), Some(Mark::Ready(v("0.1.0-pre.24"))));
    }

    #[test]
    fn who_wants_none_of_it_asks_nobody() {
        let mut trial = Trial::new(Choice::Never);
        trial.keeper.look_now(trial.now);
        trial.go_on(100 * HOUR);
        assert!(trial.waits());
        assert!(!trial.seen().can_look() && trial.seen().again_at.is_none());
        trial.keeper.choose(Choice::Tell, trial.now);
        trial.looks(newer("0.1.0-pre.24"));
        assert!(trial.mark().is_some());
        trial.keeper.choose(Choice::Never, trial.now);
        trial.go_on(100 * HOUR);
        assert!(trial.waits());
        assert_eq!(trial.mark(), None);
        // GitHub answers when the person has changed their mind.
        trial.keeper.choose(Choice::Tell, trial.now);
        assert_eq!(trial.next(), Todo::Look);
        trial.keeper.choose(Choice::Never, trial.now);
        trial.keeper.looked(newer("0.1.0-pre.24"), trial.now);
        assert_eq!((trial.mark(), trial.waits()), (None, true));
        trial.keeper.choose(Choice::ByItself, trial.now);
        trial.looks(newer("0.1.0-pre.24"));
        assert_eq!(trial.next(), Todo::Take(release("0.1.0-pre.24")));
    }

    #[test]
    fn a_coy_that_was_unpacked_tells_and_takes_nothing() {
        let mut trial = Trial::of(Kind::Unpacked, UpdatePrefs::default());
        trial.lies = Lies::default();
        trial.keeper.reached(trial.now);
        trial.go_on(FIRST);
        trial.looks(newer("0.1.0-pre.24"));
        trial.keeper.take_now();
        assert!(trial.waits());
        assert_eq!((trial.mark(), trial.seen().can_take()), (Some(Mark::ByHand(v("0.1.0-pre.24"))), None));
    }

    #[test]
    fn a_build_that_is_no_release_does_nothing() {
        let mut trial = Trial::of(Kind::NoRelease, UpdatePrefs::default());
        trial.keeper.reached(trial.now);
        trial.keeper.look_now(trial.now);
        trial.keeper.choose(Choice::Tell, trial.now);
        trial.go_on(100 * HOUR);
        assert!(trial.waits());
        assert_eq!(trial.mark(), None);
    }

    #[test]
    fn without_github_it_tries_again_soon_and_what_it_knew_stays() {
        let mut trial = Trial::new(Choice::Tell);
        trial.looks(unknown(Error::Unreachable));
        assert_eq!((trial.trouble(), trial.seen().looked_at), (Some(Error::Unreachable), None));
        trial.go_on(SOON);
        trial.looks(newer("0.1.0-pre.24"));
        assert_eq!(trial.trouble(), None);
        trial.go_on(LATER);
        let hour = Asked { again: HOUR, ..unknown(Error::TooManyQuestions) };
        trial.looks(hour);
        assert_eq!(trial.mark(), Some(Mark::Offered(v("0.1.0-pre.24"))));
        assert_eq!(trial.seen().again_at, Some(trial.now.at + millis(HOUR)));
    }

    #[test]
    fn a_download_that_broke_off_goes_on_after_another_look() {
        let mut trial = Trial::new(Choice::ByItself);
        trial.looks(newer("0.1.0-pre.24"));
        trial.takes("0.1.0-pre.24", Err(Error::Unreachable));
        assert_eq!((trial.trouble(), trial.waits(), trial.mark()), (Some(Error::Unreachable), true, None));
        trial.go_on(SOON);
        trial.looks(newer("0.1.0-pre.24"));
        assert_eq!(trial.takes("0.1.0-pre.24", Ok(())), None, "it is the same day's version");
        assert_eq!(trial.mark(), Some(Mark::Ready(v("0.1.0-pre.24"))));
    }

    #[test]
    fn a_damaged_download_is_tried_three_times_before_the_person_hears_of_it() {
        let mut trial = Trial::new(Choice::ByItself);
        for _ in 1..TRIES {
            trial.looks(newer("0.1.0-pre.24"));
            trial.takes("0.1.0-pre.24", Err(Error::Damaged));
            assert_eq!((trial.trouble(), trial.mark()), (None, None));
            trial.go_on(SOON);
        }
        trial.looks(newer("0.1.0-pre.24"));
        trial.takes("0.1.0-pre.24", Err(Error::Damaged));
        assert_eq!((trial.trouble(), trial.mark()), (Some(Error::Damaged), Some(Mark::ByHand(v("0.1.0-pre.24")))));
        // It does not go on for ever, and what is wrong is not forgotten by looking.
        trial.go_on(LATER);
        trial.looks(newer("0.1.0-pre.24"));
        assert_eq!((trial.waits(), trial.trouble()), (true, Some(Error::Damaged)));
        // The next version begins anew, on another day.
        trial.go_on(A_DAY);
        trial.looks(newer("0.1.0-pre.25"));
        trial.takes("0.1.0-pre.25", Err(Error::Damaged));
        assert_eq!(trial.trouble(), None);
    }

    #[test]
    fn what_is_not_proven_is_marked_and_not_tried_again_by_itself() {
        let mut trial = Trial::new(Choice::ByItself);
        trial.looks(newer("0.1.0-pre.24"));
        trial.takes("0.1.0-pre.24", Err(Error::Unproven));
        let marked = Some(Mark::Unproven(v("0.1.0-pre.24")));
        assert_eq!(trial.mark(), marked);
        assert_eq!((trial.seen().can_take(), trial.seen().news()), (None, None));
        trial.go_on(LATER);
        trial.looks(newer("0.1.0-pre.24"));
        assert_eq!((trial.waits(), trial.mark()), (true, marked.clone()));
        trial.go_on(LATER);
        trial.looks(unknown(Error::Unreachable));
        assert_eq!(trial.mark(), marked, "that GitHub is gone puts nothing right");
        // It counts for more than an older one that is ready.
        trial.lies.current = Some(v("0.1.0-pre.23.1"));
        trial.go_on(GLANCE);
        assert_eq!(trial.mark(), marked);
        trial.go_on(LATER);
        trial.looks(newest());
        assert_eq!(trial.mark(), Some(Mark::Ready(v("0.1.0-pre.23.1"))), "it was taken back");
    }

    #[test]
    fn what_only_the_person_can_put_right_is_tried_with_each_look() {
        let not_writable = Error::NotWritable { path: "/opt/coy".into(), why: std::io::ErrorKind::PermissionDenied };
        let no_room = Error::NoRoom { folder: "/home/a".into(), missing: 7 };
        for (error, mark) in [(not_writable, Some(Mark::ByHand(v("0.1.0-pre.24")))), (no_room, None)] {
            let mut trial = Trial::new(Choice::ByItself);
            trial.looks(newer("0.1.0-pre.24"));
            trial.takes("0.1.0-pre.24", Err(error.clone()));
            assert_eq!((trial.trouble(), trial.mark(), trial.waits()), (Some(error), mark, true));
            // Whoever has seen to it presses the button.
            trial.keeper.take_now();
            trial.takes("0.1.0-pre.24", Ok(()));
            assert_eq!((trial.trouble(), trial.mark()), (None, Some(Mark::Ready(v("0.1.0-pre.24")))));
        }
    }

    #[test]
    fn a_wrong_clock_is_found_out_again_soon_and_a_version_that_does_not_fit_is_left() {
        let mut trial = Trial::new(Choice::ByItself);
        trial.looks(unknown(Error::Clock));
        assert_eq!(trial.trouble(), Some(Error::Clock));
        trial.go_on(SOON);
        trial.looks(newer("0.1.0-pre.24"));
        trial.takes("0.1.0-pre.24", Err(Error::Clock));
        trial.go_on(SOON);
        trial.looks(newer("0.1.0-pre.24"));
        trial.takes("0.1.0-pre.24", Err(Error::Unfit));
        assert_eq!(trial.mark(), Some(Mark::ByHand(v("0.1.0-pre.24"))));
        trial.go_on(LATER);
        trial.looks(newer("0.1.0-pre.24"));
        assert!(trial.waits());
    }

    #[test]
    fn a_second_window_shows_what_the_first_one_has_brought() {
        let mut trial = Trial::new(Choice::ByItself);
        trial.looks(newer("0.1.0-pre.24"));
        trial.takes("0.1.0-pre.24", Err(Error::Busy));
        assert_eq!((trial.trouble(), trial.seen().can_take()), (Some(Error::Busy), None));
        let Todo::Wait(wait) = trial.next() else { panic!("the other one is at it") };
        assert!(wait <= GLANCE_WHILE_BUSY);
        trial.lies = Lies { current: Some(v("0.1.0-pre.24")), previous: Some(v("0.1.0-pre.23")), waiting: None };
        trial.go_on(GLANCE_WHILE_BUSY);
        assert_eq!((trial.mark(), trial.trouble()), (Some(Mark::Ready(v("0.1.0-pre.24"))), None));
        assert!(trial.waits());
        // The two of them download one version a day, also when this one asks what follows before it has seen that.
        let mut late = Trial::new(Choice::ByItself);
        late.next();
        late.lies = trial.lies.clone();
        late.looks(newer("0.1.0-pre.25"));
        assert!(late.waits());
        assert_eq!(late.seen().by_itself_at, Some(late.now.at + millis(A_DAY)));
        // Also one that was not busy with it itself finds it in time.
        let mut other = Trial::new(Choice::Never);
        assert_eq!(other.mark(), None);
        other.lies.current = Some(v("0.1.0-pre.24"));
        other.go_on(GLANCE);
        assert_eq!(other.mark(), Some(Mark::Ready(v("0.1.0-pre.24"))));
    }

    #[test]
    fn a_download_that_the_person_stops_does_not_come_back_by_itself() {
        let mut trial = Trial::new(Choice::ByItself);
        trial.looks(newer("0.1.0-pre.24"));
        trial.takes("0.1.0-pre.24", Err(Error::Stopped));
        trial.keeper.stop();
        assert_eq!((trial.trouble(), trial.waits(), trial.seen().by_itself_at), (None, true, None));
        trial.go_on(LATER);
        trial.looks(newer("0.1.0-pre.24"));
        assert!(trial.waits());
        trial.keeper.take_now();
        assert_eq!(trial.next(), Todo::Take(release("0.1.0-pre.24")));
        // Stopped before it began.
        trial.keeper.stop();
        assert!(trial.waits());
    }

    #[test]
    fn the_way_back_is_offered_while_there_is_one_and_leads_to_the_next_start() {
        let mut trial = Trial::new(Choice::ByItself);
        trial.lies.previous = Some(v("0.1.0-pre.22"));
        trial.looks(newest());
        trial.go_on(GLANCE);
        assert!(trial.waits());
        assert_eq!((trial.seen().previous, trial.mark()), (Some(v("0.1.0-pre.22")), None));
        trial.lies = Lies { current: Some(v("0.1.0-pre.22")), ..Lies::default() };
        trial.keeper.glanced(trial.lies.clone(), trial.now);
        assert_eq!((trial.seen().previous, trial.mark()), (None, Some(Mark::Ready(v("0.1.0-pre.22")))));
        assert_eq!(trial.seen().news(), None, "nothing is new in it");
        trial.keeper.not_gone_back(Error::Busy);
        assert_eq!(trial.trouble(), Some(Error::Busy));
    }

    #[test]
    fn a_computer_that_slept_or_whose_clock_was_changed_does_not_wait_too_long() {
        let mut trial = Trial::new(Choice::ByItself);
        trial.looks(newest());
        // Asleep for a night: only the clock of the day has gone on.
        trial.now.at += millis(9 * HOUR);
        assert_eq!(trial.next(), Todo::Look);
        trial.looks(newest());
        // Put back by a year.
        trial.now.at -= millis(365 * 24 * HOUR);
        trial.next();
        trial.go_on(LATER);
        assert_eq!(trial.next(), Todo::Look);
        let Todo::Wait(wait) = Trial::new(Choice::Never).next() else { panic!("nothing is to be done") };
        assert!(wait <= GLANCE, "it wakes up often enough to notice that");
    }

    #[test]
    fn a_choice_changes_what_happens_with_a_version_that_is_known() {
        let mut trial = Trial::new(Choice::Tell);
        trial.looks(newer("0.1.0-pre.24"));
        trial.keeper.choose(Choice::ByItself, trial.now);
        assert_eq!(trial.next(), Todo::Take(release("0.1.0-pre.24")));
        trial.keeper.choose(Choice::Tell, trial.now);
        assert!(trial.waits());
    }

    // ── a home that all accounts share ──

    #[test]
    fn in_a_shared_home_what_was_downloaded_waits_and_does_not_come_again() {
        let mut trial = Trial::shared(Choice::ByItself);
        let waits = Some(Mark::Waiting(v("0.1.0-pre.24")));
        assert_eq!((trial.mark(), trial.seen().ready, trial.seen().news()), (waits.clone(), None, Some(&v("0.1.0-pre.24"))));
        // GitHub names it for as long as not all accounts have it.
        for _ in 0..10 {
            trial.go_on(LATER);
            trial.looks(newer("0.1.0-pre.24"));
            assert!(trial.waits());
            assert_eq!((trial.mark(), trial.seen().newer, trial.seen().can_take()), (waits.clone(), None, None));
        }
        // Also when somebody asks for it.
        trial.keeper.look_now(trial.now);
        trial.looks(newer("0.1.0-pre.24"));
        trial.keeper.take_now();
        assert!(trial.waits());
        // A press that brought nothing does not count for the next version, which comes when the day is over.
        trial.go_on(LATER);
        trial.looks(newer("0.1.0-pre.25"));
        trial.takes("0.1.0-pre.25", Ok(()));
        assert_eq!(trial.mark(), Some(Mark::Waiting(v("0.1.0-pre.25"))));
        trial.go_on(LATER);
        trial.looks(newer("0.1.0-pre.26"));
        assert!(trial.waits(), "one a day");
    }

    #[test]
    fn what_waits_goes_when_the_next_version_is_downloaded() {
        let mut trial = Trial::shared(Choice::ByItself);
        trial.go_on(A_DAY);
        trial.looks(newer("0.1.0-pre.25"));
        assert_eq!(trial.next(), Todo::Take(release("0.1.0-pre.25")));
        trial.keeper.takes_up();
        assert_eq!((trial.seen().waiting, trial.seen().can_put_in(), trial.seen().mark()), (None, None, None));
        // It broke off, and only a part of it is there.
        trial.lies.waiting = None;
        trial.keeper.took(&release("0.1.0-pre.25"), Err(Error::Unreachable), trial.now);
        assert_eq!((trial.mark(), trial.trouble()), (None, Some(Error::Unreachable)));
    }

    #[test]
    fn it_still_waits_when_coy_is_started_again() {
        let taken = Some(Taken { version: "0.1.0-pre.24".into(), at: NOON - millis(HOUR) });
        let mut trial = Trial::of(Kind::Shared, UpdatePrefs { taken: taken.clone(), ..UpdatePrefs::default() });
        trial.lies.waiting = Some(v("0.1.0-pre.24"));
        assert_eq!(trial.mark(), Some(Mark::Waiting(v("0.1.0-pre.24"))));
        assert_eq!(trial.keeper.taken, taken, "the day began when it was downloaded");
        // Another window of this person has downloaded it meanwhile, for both.
        let mut other = Trial::begun(Kind::Shared, UpdatePrefs::default());
        other.looks(newest());
        other.lies.waiting = Some(v("0.1.0-pre.24"));
        other.go_on(GLANCE);
        assert_eq!(other.mark(), Some(Mark::Waiting(v("0.1.0-pre.24"))));
        other.go_on(LATER);
        other.looks(newer("0.1.0-pre.25"));
        assert!(other.waits());
    }

    #[test]
    fn whoever_has_it_put_in_gets_it_with_the_next_start() {
        let mut trial = Trial::shared(Choice::ByItself);
        assert!(trial.puts_in(Ended::Well));
        let seen = trial.seen();
        assert_eq!((seen.ready, seen.waiting, seen.putting_in), (Some(v("0.1.0-pre.24")), None, false));
        assert_eq!(trial.mark(), Some(Mark::Ready(v("0.1.0-pre.24"))));
    }

    #[test]
    fn whoever_says_no_finds_everything_as_it_was() {
        let mut trial = Trial::shared(Choice::ByItself);
        let before = trial.seen();
        assert!(!trial.puts_in(Ended::No));
        assert_eq!(trial.seen(), before);
        assert_eq!((trial.mark(), trial.seen().answer()), (Some(Mark::Waiting(v("0.1.0-pre.24"))), None));
        assert!(trial.puts_in(Ended::Well), "they may press it once more");
    }

    #[test]
    fn whoever_has_no_rights_is_told_once_for_each_version() {
        let mut trial = Trial::shared(Choice::ByItself);
        assert!(!trial.puts_in(Ended::NoRights));
        // Beside the mark it is said as long as that is open. The mark itself is gone.
        assert_eq!((trial.seen().answer(), trial.mark()), (Some(Mark::WithoutRights(v("0.1.0-pre.24"))), None));
        assert_eq!(trial.seen().can_put_in(), Some(&v("0.1.0-pre.24")), "About still has the button");
        // Not after a look either, and not after the next start.
        trial.go_on(LATER);
        trial.looks(newer("0.1.0-pre.24"));
        assert_eq!(trial.mark(), None);
        let without_rights = trial.keeper.without_rights().map(str::to_owned);
        assert_eq!(without_rights.as_deref(), Some("0.1.0-pre.24"));
        let mut next = Trial::begun(Kind::Shared, UpdatePrefs { without_rights, ..UpdatePrefs::default() });
        next.lies = trial.lies.clone();
        assert_eq!((next.mark(), next.seen().can_put_in()), (None, Some(&v("0.1.0-pre.24"))));
        // An administrator comes by.
        assert!(next.puts_in(Ended::Well));
        assert_eq!(next.mark(), Some(Mark::Ready(v("0.1.0-pre.24"))));
        // The next version is another one.
        trial.go_on(A_DAY);
        trial.looks(newer("0.1.0-pre.25"));
        trial.takes("0.1.0-pre.25", Ok(()));
        assert_eq!((trial.mark(), trial.seen().answer()), (Some(Mark::Waiting(v("0.1.0-pre.25"))), None));
    }

    #[test]
    fn whoever_wants_to_be_told_hears_of_the_next_version_also_without_rights_for_this_one() {
        let mut trial = Trial::shared(Choice::Tell);
        trial.puts_in(Ended::NoRights);
        trial.go_on(LATER);
        trial.looks(newer("0.1.0-pre.25"));
        assert_eq!(trial.mark(), Some(Mark::Offered(v("0.1.0-pre.25"))));
    }

    #[test]
    fn a_download_of_no_use_comes_again_three_times_at_most() {
        for (ended, error) in [(Ended::Damaged, Error::Damaged), (Ended::Unproven, Error::Unproven)] {
            for choice in [Choice::ByItself, Choice::Tell] {
                let mut trial = Trial::shared(choice);
                for _ in 1..TRIES {
                    trial.lies.waiting = None;
                    assert!(!trial.keeper.has_put_in(v("0.1.0-pre.24"), ended, trial.lies.clone(), trial.now));
                    assert_eq!((trial.seen().answer(), trial.seen().mark()), (Some(Mark::Again(v("0.1.0-pre.24"))), None));
                    trial.looks(newer("0.1.0-pre.24"));
                    trial.takes("0.1.0-pre.24", Ok(()));
                    assert_eq!((trial.mark(), trial.seen().again, trial.trouble()), (Some(Mark::Waiting(v("0.1.0-pre.24"))), None, None));
                }
                trial.lies.waiting = None;
                trial.keeper.has_put_in(v("0.1.0-pre.24"), ended, trial.lies.clone(), trial.now);
                let marked = if error == Error::Unproven { Mark::Unproven } else { Mark::ByHand }(v("0.1.0-pre.24"));
                assert_eq!((trial.trouble(), trial.mark()), (Some(error.clone()), Some(marked.clone())));
                trial.looks(newer("0.1.0-pre.24"));
                assert!(trial.waits());
                assert_eq!((trial.trouble(), trial.mark()), (Some(error.clone()), Some(marked)));
            }
        }
    }

    #[test]
    fn a_download_of_no_use_does_not_come_again_where_github_is_not_there_or_not_asked() {
        let mut trial = Trial::shared(Choice::Tell);
        trial.lies.waiting = None;
        trial.keeper.has_put_in(v("0.1.0-pre.24"), Ended::Damaged, trial.lies.clone(), trial.now);
        trial.looks(unknown(Error::Unreachable));
        assert_eq!((trial.seen().again, trial.trouble()), (None, Some(Error::Unreachable)));
        trial.go_on(SOON);
        trial.looks(newer("0.1.0-pre.24"));
        assert_eq!(trial.mark(), Some(Mark::Offered(v("0.1.0-pre.24"))));
        // Whoever has turned it off since.
        let mut trial = Trial::shared(Choice::ByItself);
        trial.keeper.choose(Choice::Never, trial.now);
        assert_eq!(trial.mark(), Some(Mark::Waiting(v("0.1.0-pre.24"))), "it is there all the same");
        trial.lies.waiting = None;
        trial.keeper.has_put_in(v("0.1.0-pre.24"), Ended::Damaged, trial.lies.clone(), trial.now);
        assert!(trial.waits());
        assert_eq!(trial.seen().not_put_in, Some(NotPutIn { version: v("0.1.0-pre.24"), code: None }));
    }

    #[test]
    fn while_another_setup_is_at_it_there_is_no_button() {
        let mut trial = Trial::shared(Choice::ByItself);
        assert!(!trial.puts_in(Ended::Busy));
        assert_eq!((trial.trouble(), trial.seen().can_put_in()), (Some(Error::Busy), None));
        let Todo::Wait(wait) = trial.next() else { panic!("the other one is at it") };
        assert!(wait <= GLANCE_WHILE_BUSY);
        // It has given up.
        trial.go_on(GLANCE_WHILE_BUSY);
        trial.next();
        assert_eq!((trial.trouble(), trial.seen().can_put_in()), (None, Some(&v("0.1.0-pre.24"))));
        // Or it was through before this one had begun.
        trial.keeper.puts_in();
        trial.is_there_for_all("0.1.0-pre.24");
        assert!(trial.keeper.has_put_in(v("0.1.0-pre.24"), Ended::Busy, trial.lies.clone(), trial.now));
        assert_eq!((trial.trouble(), trial.mark()), (None, Some(Mark::Ready(v("0.1.0-pre.24")))));
    }

    #[test]
    fn a_version_that_this_setup_cannot_put_in_is_got_by_hand() {
        let mut trial = Trial::shared(Choice::ByItself);
        assert!(!trial.puts_in(Ended::Unfit));
        let by_hand = (Some(Error::Unfit), Some(Mark::ByHand(v("0.1.0-pre.24"))));
        assert_eq!((trial.trouble(), trial.mark()), by_hand.clone());
        trial.looks(newer("0.1.0-pre.24"));
        assert!(trial.waits());
        assert_eq!((trial.trouble(), trial.mark(), trial.seen().can_put_in(), trial.seen().can_take()), (by_hand.0, by_hand.1, None, None));
    }

    #[test]
    fn whatever_else_went_wrong_is_told_until_the_next_try() {
        let mut trial = Trial::shared(Choice::ByItself);
        for code in [Some(14), Some(23), None] {
            assert!(!trial.puts_in(Ended::Badly(code)));
            assert_eq!(trial.seen().not_put_in, Some(NotPutIn { version: v("0.1.0-pre.24"), code }));
            assert_eq!(trial.mark(), Some(Mark::Waiting(v("0.1.0-pre.24"))));
        }
        trial.puts_in(Ended::No);
        assert_eq!(trial.seen().not_put_in, None);
        // The setup says that all is well, and the version is not there.
        assert!(!trial.keeper.has_put_in(v("0.1.0-pre.24"), Ended::Well, trial.lies.clone(), trial.now));
        assert!(trial.seen().not_put_in.is_some());
        trial.is_there_for_all("0.1.0-pre.24");
        trial.go_on(GLANCE);
        assert_eq!((trial.mark(), trial.seen().not_put_in), (Some(Mark::Ready(v("0.1.0-pre.24"))), None));
    }

    #[test]
    fn another_account_was_faster() {
        let mut trial = Trial::shared(Choice::ByItself);
        trial.is_there_for_all("0.1.0-pre.24");
        trial.go_on(GLANCE);
        assert_eq!((trial.mark(), trial.seen().can_put_in()), (Some(Mark::Ready(v("0.1.0-pre.24"))), None), "it takes no rights any more");
        // With an older one than this person has downloaded: that comes first, since nobody is asked for it.
        let mut trial = Trial::shared(Choice::ByItself);
        trial.is_there_for_all("0.1.0-pre.23.1");
        trial.go_on(GLANCE);
        assert_eq!((trial.mark(), trial.seen().waiting), (Some(Mark::Ready(v("0.1.0-pre.23.1"))), Some(v("0.1.0-pre.24"))));
        assert_eq!(trial.seen().news(), Some(&v("0.1.0-pre.23.1")));
        // It came after the last look, and the press finds it there.
        let mut trial = Trial::shared(Choice::ByItself);
        trial.keeper.puts_in();
        trial.is_there_for_all("0.1.0-pre.24");
        assert!(trial.keeper.has_put_in(v("0.1.0-pre.24"), Ended::Damaged, trial.lies.clone(), trial.now), "the download was tidied away");
        assert_eq!((trial.mark(), trial.seen().again), (Some(Mark::Ready(v("0.1.0-pre.24"))), None));
    }

    #[test]
    fn nothing_else_is_done_while_the_setup_is_at_it() {
        let mut trial = Trial::shared(Choice::ByItself);
        trial.go_on(A_DAY);
        trial.looks(newer("0.1.0-pre.25"));
        trial.keeper.puts_in();
        trial.go_on(100 * HOUR);
        assert!(matches!(trial.keeper.todo(trial.now), Todo::Wait(_)), "the next download would take away what is being copied");
        trial.keeper.has_put_in(v("0.1.0-pre.24"), Ended::No, trial.lies.clone(), trial.now);
        assert_eq!(trial.next(), Todo::Take(release("0.1.0-pre.25")));
    }

    #[test]
    fn whoever_went_back_is_offered_what_is_newer_than_the_version_of_all_accounts() {
        let mut trial = Trial::begun(Kind::Shared, UpdatePrefs::default());
        trial.lies.previous = Some(v("0.1.0-pre.22"));
        trial.looks(newest());
        trial.next();
        assert_eq!(trial.seen().previous, Some(v("0.1.0-pre.22")));
        // What waits does not take the way back away: it changes nothing here before somebody puts it in.
        trial.lies.waiting = Some(v("0.1.0-pre.24"));
        trial.go_on(GLANCE);
        trial.next();
        assert_eq!((trial.seen().previous, trial.mark()), (Some(v("0.1.0-pre.22")), Some(Mark::Waiting(v("0.1.0-pre.24")))));
        trial.lies = Lies { current: Some(v("0.1.0-pre.22")), previous: None, waiting: trial.lies.waiting.take() };
        trial.keeper.glanced(trial.lies.clone(), trial.now);
        assert_eq!((trial.mark(), trial.seen().news()), (Some(Mark::Ready(v("0.1.0-pre.22"))), None));
    }

    #[test]
    fn what_is_kept_is_read_again_and_what_does_not_read_is_left_out() {
        let kept = UpdatePrefs { choice: Choice::Tell, taken: None, without_rights: Some("0.1.0-pre.24".into()) };
        let json = serde_json::to_value(&kept).unwrap();
        assert_eq!(json, serde_json::json!({ "choice": "tell", "withoutRights": "0.1.0-pre.24" }));
        assert_eq!(UpdatePrefs::leniently(json).unwrap(), kept);
        let later = serde_json::json!({ "choice": "tell", "withoutRights": { "version": 7 } });
        assert_eq!(UpdatePrefs::leniently(later).unwrap(), UpdatePrefs { without_rights: None, ..kept });
    }
}
