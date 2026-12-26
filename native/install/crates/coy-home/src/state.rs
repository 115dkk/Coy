//! `state.json`. Programs of different age read and write it: the starter stays for years, and after going back an older desktop finds what a
//! newer one wrote. So each looks only at the entries that it knows, takes one that it does not understand for one that is not there, and
//! leaves everything else as it found it.
//!
//! ```json
//! {
//!   "current": "0.2.0",
//!   "previous": "0.1.0",
//!   "made": 1798135435,
//!   "arrived": { "at": 1798139035, "by": 4711 },
//!   "starts": [4823],
//!   "failed": []
//! }
//! ```
//!
//! In a home that all accounts share it says only what an administrator has decided. `switched` is when that was, to the millionth of a second,
//! so the same version put in once more is another decision. Each person has the rest in a file of their own, which says by `for` what it was
//! made for:
//!
//! ```json
//! { "shared": true, "current": "0.2.0", "previous": "0.1.0", "made": 1798135435, "switched": 1798139035123456 }
//! { "for": { "current": "0.2.0", "switched": 1798139035123456 }, "current": "0.1.0", "failed": ["0.2.0"], "starts": [] }
//! ```
use crate::{Home, STARTER, disk, runs_in, version};
use semver::Version;
use serde_json::{Map, Value, json};
use std::fs::File;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// So many starts in a row that did not arrive, and the version before is started instead.
const ENOUGH: usize = 2;
/// More starts than this are not written down. The first one may be the one that is on its way, so somebody in a hurry must not get this far.
const REMEMBERED: usize = 64;
/// So long a version has to work before the one before it goes.
const PROBATION: u64 = 24 * 60 * 60;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State(Map<String, Value>);

/// When a version first reached its core, and which process did so last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub at: u64,
    pub by: u32,
}

/// What a starter is to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub version: Version,
    /// The version that should have been started, if it is another.
    pub instead_of: Option<Version>,
}

impl State {
    pub(crate) fn read(path: &Path) -> io::Result<Self> {
        match disk::read(path) {
            // No crash leaves half a file, so one that is no JSON was damaged by something else. What it said can be found out again: the
            // folders of the versions are there.
            Ok(bytes) => Ok(Self(serde_json::from_slice(&bytes).unwrap_or_default())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    /// The version that is to be started.
    pub fn current(&self) -> Option<Version> {
        self.version("current")
    }

    /// The version before, for as long as there is a way back to it.
    pub fn previous(&self) -> Option<Version> {
        self.version("previous")
    }

    /// Since when the current version works.
    pub fn arrived(&self) -> Option<Arrival> {
        let arrived = self.0.get("arrived")?;
        Some(Arrival { at: arrived.get("at")?.as_u64()?, by: arrived.get("by").and_then(number).unwrap_or(0) })
    }

    /// The versions that did not work here, or that the person went back from. Nobody gets them again without asking.
    pub fn failed(&self) -> Vec<Version> {
        self.list("failed").filter_map(|failed| version(failed.as_str()?)).collect()
    }

    /// The processes that were started for the current version and have not said that it arrived.
    pub fn starts(&self) -> Vec<u32> {
        self.list("starts").filter_map(number).collect()
    }

    /// The setup that the starter and the program for removing Coy came with. An older one leaves them as they are.
    pub fn setup(&self) -> Option<Version> {
        self.version("setup")
    }

    pub fn set_setup(&mut self, version: &Version) {
        self.set("setup", Some(version.clone()));
    }

    /// Whether this is what an administrator has decided for all accounts.
    pub fn is_shared(&self) -> bool {
        self.0.get("shared").and_then(Value::as_bool).unwrap_or(false)
    }

    pub(crate) fn share(&mut self) {
        self.0.insert("shared".into(), true.into());
    }

    fn switched(&self) -> Option<u64> {
        self.0.get("switched")?.as_u64()
    }

    /// Makes this the state of a person whose Coy an administrator keeps: if that has decided something new since, everything that is known here
    /// is about something else, and it begins anew. Until then the person's own word counts, as when they went back.
    pub(crate) fn follow(&mut self, everybody: &Self) {
        let made_for = self.0.get("for");
        let current = made_for.and_then(|made_for| version(made_for.get("current")?.as_str()?));
        let switched = made_for.and_then(|made_for| made_for.get("switched")?.as_u64());
        if made_for.is_some() && (current, switched) == (everybody.current(), everybody.switched()) {
            return;
        }
        ["current", "previous", "made", "arrived", "starts", "failed"].into_iter().for_each(|name| drop(self.0.remove(name)));
        for name in ["current", "previous", "made"] {
            self.0.extend(everybody.0.get(name).map(|value| (name.to_owned(), value.clone())));
        }
        let current = everybody.current().map(|current| current.to_string());
        self.0.insert("for".into(), json!({ "current": current, "switched": everybody.switched() }));
    }

    /// `version` is the one to be started from now on. `made` is when it was made, as its proof says: a clock that shows less is wrong.
    pub fn switch_to(&mut self, version: &Version, made: Option<u64>) {
        let before = self.current().filter(|before| before != version);
        // The way back leads to a version that worked. One that was never started, because the next one came first, is none. Where all accounts
        // share a home, nobody can say either of a version, and the one before is the way back.
        if before.is_some() && (self.is_shared() || self.arrived().is_some() || self.previous().is_none()) {
            self.set("previous", before);
        }
        self.begin(version);
        if let Some(made) = made {
            self.0.insert("made".into(), made.into());
        }
        if self.is_shared() {
            // Two decisions are never at the same time, whatever the clock says.
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_micros() as u64);
            let switched = self.switched().map_or(now, |before| now.max(before + 1));
            self.0.insert("switched".into(), switched.into());
            return;
        }
        let failed = self.failed().into_iter().filter(|failed| failed > version);
        self.set_failed(failed.collect());
    }

    /// Nobody gets this version again without asking. In a shared home somebody always asks, and it says nothing of that.
    pub fn not_again(&mut self, version: &Version) {
        if self.is_shared() {
            return;
        }
        let others = self.failed().into_iter().filter(|failed| failed != version);
        self.set_failed(others.chain([version.clone()]).collect());
    }

    /// Back to the version before, if its folder is there. The one that is left counts as failed: otherwise it would be the next update.
    pub fn go_back(&mut self, home: &Home) -> Option<Version> {
        let previous = self.previous().filter(|previous| home.has(previous))?;
        self.leave_for(&previous);
        Some(previous)
    }

    /// Away from the current version, which does not work: back, or where no way leads back, to another one that is there. That one may have
    /// failed before. But it may do better the next time, and the person has nothing else.
    fn give_up(&mut self, home: &Home) -> Option<Version> {
        self.go_back(home).or_else(|| {
            let left = self.current();
            let other = self.any(home, left.as_ref())?;
            self.leave_for(&other);
            self.set("previous", left);
            Some(other)
        })
    }

    fn leave_for(&mut self, version: &Version) {
        self.set_failed(self.failed().into_iter().filter(|failed| failed != version).collect());
        if let Some(left) = self.current() {
            self.not_again(&left);
        }
        self.begin(version);
    }

    /// The newest version that is there, and one that failed only if there is no other.
    fn any(&self, home: &Home, but: Option<&Version>) -> Option<Version> {
        let failed = self.failed();
        home.all().into_iter().filter(|version| Some(version) != but && home.has(version)).min_by_key(|version| failed.contains(version))
    }

    /// The way back is not needed any more.
    pub fn forget_previous(&mut self) {
        self.0.remove("previous");
    }

    /// Whether the current version has worked for a day, and also this time: while a start has not arrived, nobody knows. A clock that was put
    /// forward or back since, or that was wrong when the version arrived, shows a time that cannot be: then the day is not over.
    pub fn proved_itself(&self, now: u64) -> bool {
        self.starts().is_empty() && self.arrived().is_some_and(|arrived| self.can_be(arrived.at, now) && now - arrived.at >= PROBATION)
    }

    /// Which version a starter is to start now. Gives the current one up if it did not work twice in a row, and writes that down.
    pub fn next_start(&mut self, home: &Home) -> Option<Start> {
        let there = |version: Option<Version>| version.filter(|version| home.has(version));
        let (current, previous) = (self.current(), there(self.previous()));
        let Some(here) = there(current.clone()) else {
            // Nothing says that the current one is bad, only that it cannot be started: it is not written down as failed.
            let version = previous.or_else(|| self.any(home, None))?;
            if current.is_none() {
                self.switch_to(&version, None);
                // The state was lost, and with it whether this one works.
                self.set("previous", self.any(home, Some(&version)));
            }
            return Some(Start { version, instead_of: current });
        };
        let (folder, starter) = (home.version(&here), home.root().join(STARTER));
        // A process that is still on its way has not failed. The person may click again because it takes long. On Linux it may even be the
        // starter still, which becomes the desktop only when that has come from the disk.
        let is_on_its_way = |start| runs_in(start, &folder) || runs_in(start, &starter);
        let failed = self.starts().len() >= ENOUGH && !self.starts().into_iter().any(is_on_its_way);
        // And one that is there works, whatever became of those that were started beside it.
        if failed && !self.arrived().is_some_and(|arrived| runs_in(arrived.by, &folder)) && self.give_up(home).is_some() {
            return Some(Start { version: self.current()?, instead_of: Some(here) });
        }
        Some(Start { version: here, instead_of: None })
    }

    /// The process that was started for the current version, or 0 if it could not even be started.
    pub fn started(&mut self, process: u32) {
        let mut starts = self.starts();
        starts.push(process);
        let old = starts.len().saturating_sub(REMEMBERED);
        self.0.insert("starts".into(), json!(starts[old..]));
    }

    /// This one neither arrived nor failed.
    pub(crate) fn not_started(&mut self, process: u32) {
        let mut starts = self.starts();
        // Its own is the last one with this number. One before it may have had the same: Windows soon gives the number of a process that has
        // ended to another.
        if let Some(own) = starts.iter().rposition(|start| *start == process) {
            starts.remove(own);
        }
        self.0.insert("starts".into(), json!(starts));
    }

    pub(crate) fn arrive(&mut self, now: u64, by: u32) {
        let at = self.arrived().map(|arrived| arrived.at).filter(|&at| self.can_be(at, now)).unwrap_or(now);
        self.0.insert("arrived".into(), json!({ "at": at, "by": by }));
        self.0.remove("starts");
    }

    /// The version stands at its beginning: nothing is known of how it does here.
    fn begin(&mut self, version: &Version) {
        if self.previous().as_ref() == Some(version) {
            self.forget_previous();
        }
        self.set("current", Some(version.clone()));
        for of_the_one_before in ["arrived", "starts", "made"] {
            self.0.remove(of_the_one_before);
        }
    }

    /// Whether the version can have arrived `at` this time: after it was made, and not after now.
    fn can_be(&self, at: u64, now: u64) -> bool {
        at <= now && self.0.get("made").and_then(Value::as_u64).is_none_or(|made| made <= at)
    }

    fn version(&self, name: &str) -> Option<Version> {
        version(self.0.get(name)?.as_str()?)
    }

    fn list(&self, name: &str) -> impl Iterator<Item = &Value> {
        self.0.get(name).and_then(Value::as_array).into_iter().flatten()
    }

    fn set(&mut self, name: &str, version: Option<Version>) {
        if let Some(version) = version {
            self.0.insert(name.into(), version.to_string().into());
        }
    }

    #[cfg(test)]
    pub(crate) fn add_failed(&mut self, version: &str) {
        let mut failed = self.failed();
        failed.extend(crate::version(version));
        self.set_failed(failed);
    }

    fn set_failed(&mut self, failed: Vec<Version>) {
        self.0.insert("failed".into(), failed.iter().map(Version::to_string).collect::<Vec<_>>().into());
    }
}

fn number(value: &Value) -> Option<u32> {
    value.as_u64()?.try_into().ok()
}

/// The state while nobody else can change it.
#[derive(Debug)]
pub struct Held {
    pub state: State,
    path: PathBuf,
    _lock: File,
}

impl Held {
    pub(crate) fn new(lock: File, state: State, path: PathBuf) -> Self {
        Self { state, path, _lock: lock }
    }

    /// Writes the state down.
    pub fn keep(&self) -> io::Result<()> {
        let mut json = serde_json::to_vec_pretty(&self.state.0)?;
        json.push(b'\n');
        disk::write_whole(&self.path, &json)
    }
}
