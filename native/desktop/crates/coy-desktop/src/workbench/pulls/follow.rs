//! When a request is read again, and how much of it, without a window and without a clock of its own. Each question costs the core one or more
//! starts of GitHub's program, and the person's account has so many questions in an hour, so what is asked is what can have changed:
//! - While checks run, a look every half minute. It is one start, and says the commit, the state and how many checks there are of each kind.
//! - The list of the checks, two starts for each hundred, when those numbers are others, and after five minutes in any case.
//! - All of it, when the commit, the state or the branch that it goes into is another one.
//!
//! What comes on top of the looks is paid from a [`Purse`], so that a request whose checks end one after another costs no more than one whose
//! checks all run: what cannot be paid now is read a little later.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::gh::{Looked, Refusal};
use super::model::{Check, Detail, Stand, stand};

/// How often it is looked at while checks run, and how long the first pause after an error is.
const AGAIN: Duration = Duration::from_secs(30);
/// The longest pause after errors in a row.
const LONGEST: Duration = Duration::from_secs(300);
/// GitHub needs a moment to find out whether something can be merged, and is asked so many times whether it knows.
const SOON: Duration = Duration::from_secs(4);
const TIMES: usize = 6;
/// So old the list of the checks gets.
const OLD: Duration = Duration::from_secs(300);
/// How often a list is read while checks run: beside a request that is shown, and alone.
const LIST_BESIDE: Duration = Duration::from_secs(300);
const LIST: Duration = Duration::from_secs(120);
/// So many starts can be paid at once, and so often there is one more.
const COINS: u32 = 10;
const COIN: Duration = Duration::from_secs(80);

pub fn after_failure(failed: u32) -> Duration {
    (AGAIN * 2_u32.pow(failed.saturating_sub(1).min(4))).min(LONGEST)
}

/// How old a list of requests gets while checks run.
pub fn list_again(beside: bool) -> Duration {
    if beside { LIST_BESIDE } else { LIST }
}

#[derive(Clone, Debug)]
struct Purse {
    coins: u32,
    /// When the last one came.
    since: Instant,
}

impl Purse {
    fn pay(&mut self, cost: u32, now: Instant) -> bool {
        let came = u32::try_from(now.saturating_duration_since(self.since).as_secs() / COIN.as_secs()).unwrap_or(COINS);
        self.since = if self.coins + came >= COINS { now } else { self.since + COIN * came };
        self.coins = (self.coins + came).min(COINS);
        let can = self.coins >= cost;
        self.coins -= if can { cost } else { 0 };
        can
    }
}

/// How a request that is shown is followed.
#[derive(Clone, Debug)]
pub struct Follow {
    purse: Purse,
    /// When the list of its checks was read.
    listed: Instant,
    /// The commit and the verdict that GitHub was asked about last, and how often in a row.
    asked: (String, String, String),
    times: usize,
    /// So many errors in a row.
    failed: u32,
}

impl Follow {
    pub fn new(now: Instant) -> Follow {
        Follow { purse: Purse { coins: COINS, since: now }, listed: now, asked: Default::default(), times: 0, failed: 0 }
    }

    /// The list of the checks was read.
    pub fn has_listed(&mut self, now: Instant) {
        self.listed = now;
    }

    /// Whether the list of the checks is to be read, after a look has said that it is still the same commit.
    pub fn wants_checks(&mut self, known: &Looked, detail: &Detail, now: Instant) -> bool {
        let checks = detail.entry.checks;
        let is_other = checks != known.listed;
        // Nobody looks again after the last one has ended, so this has to be read now.
        let is_last = is_other && checks.pending == 0;
        let cost = 2 * u32::try_from(known.checks.len().max(1).div_ceil(super::gh::PAGE)).unwrap_or(COINS);
        let wants = is_other || now.saturating_duration_since(self.listed) >= OLD;
        // More checks than can ever be paid at once are read when the purse is full.
        wants && (self.purse.pay(cost.min(COINS), now) || is_last)
    }

    /// Whether something small can be asked on top of the looks.
    pub fn may_ask(&mut self, now: Instant) -> bool {
        self.purse.pay(1, now)
    }

    /// How long to wait after an answer before the next look; `None` when nothing is to be expected any more. `known` is what is shown.
    pub fn wait(&mut self, known: Option<&Looked>, refusal: Option<&Refusal>, now: Instant) -> Option<Duration> {
        if let Some(refusal) = refusal {
            self.failed += u32::from(refusal.may_pass());
            return refusal.may_pass().then(|| after_failure(self.failed));
        }
        self.failed = 0;
        let known = known?;
        let verdict = (known.sha.clone(), known.detail.mergeable.clone(), known.detail.merge_state_status.clone());
        if self.asked != verdict {
            (self.asked, self.times) = (verdict, 0);
        }
        match stand(&known.detail, known.repo.may_write) {
            Stand::Over => None,
            Stand::Unknown if self.times < TIMES && (!runs(known) || self.purse.pay(1, now)) => {
                self.times += 1;
                Some(SOON)
            }
            _ => runs(known).then_some(AGAIN),
        }
    }
}

/// Some of its checks still run.
pub fn runs(looked: &Looked) -> bool {
    looked.detail.entry.checks.pending > 0 || looked.checks.iter().any(|check| check.went.goes_on())
}

/// The steps that failed, by the job. A run of GitHub tells those of all its jobs at once.
#[derive(Default)]
pub struct Steps {
    known: HashMap<u64, Vec<String>>,
    /// The jobs that were asked about.
    asked: HashSet<u64>,
    /// Which jobs were known when each run was asked.
    under_way: HashMap<u64, Vec<u64>>,
    failures: HashMap<u64, usize>,
    /// These runs wait for the next full read.
    later: HashSet<u64>,
}

/// So many runs are asked at the same time.
const RUNS: usize = 6;

impl Steps {
    pub fn of(&self, job: u64) -> &[String] {
        self.known.get(&job).map(Vec::as_slice).unwrap_or_default()
    }

    /// The next run to ask about its jobs that failed.
    pub fn next(&self, checks: &[Check]) -> Option<u64> {
        let mut failed = checks.iter().filter(|check| check.went.has_failed()).filter_map(|check| check.job);
        if self.under_way.len() >= RUNS {
            return None;
        }
        failed.find_map(|(run, job)| {
            let waits = self.under_way.contains_key(&run) || self.later.contains(&run);
            (!waits && !self.asked.contains(&job)).then_some(run)
        })
    }

    /// It is being asked now.
    pub fn begin(&mut self, run: u64, checks: &[Check]) {
        let failed = checks.iter().filter(|check| check.went.has_failed()).filter_map(|check| check.job);
        self.under_way.insert(run, failed.filter(|(of, _)| *of == run).map(|(_, job)| job).collect());
    }

    pub fn failed(&mut self, run: u64) {
        self.under_way.remove(&run);
        *self.failures.entry(run).or_default() += 1;
        self.later.insert(run);
    }

    pub fn read_all(&mut self) {
        self.later.retain(|run| self.failures[run] > 3);
    }

    pub fn end(&mut self, run: u64, steps: Vec<(u64, Vec<String>)>) {
        self.asked.extend(self.under_way.remove(&run).unwrap_or_default());
        self.failures.remove(&run);
        self.known.extend(steps.into_iter().filter(|(_, steps)| !steps.is_empty()));
    }

    /// What was being asked is not answered any more, and what is not known can be asked again.
    pub fn stop(&mut self) {
        self.under_way.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use gpui_kit::SharedString;

    use super::super::model::{Entry, Repo, Tally, Went};
    use super::*;

    fn looked(state: &str, status: &str, pending: u64) -> Looked {
        let entry = Entry { number: 7, state: state.into(), checks: Tally { total: 9, pending, passing: 9 - pending, failing: 0 }, ..Entry::default() };
        let detail = Detail { entry, merge_state_status: status.into(), mergeable: "MERGEABLE".into(), ..Detail::default() };
        Looked { all: true, sha: "a".into(), listed: detail.entry.checks, detail, checks: Vec::new(), repo: Repo::default() }
    }

    fn seconds(wait: Option<Duration>) -> Option<u64> {
        wait.map(|wait| wait.as_secs())
    }

    #[test]
    fn a_request_that_is_over_or_out_of_reach_is_not_asked_about_again() {
        let now = Instant::now();
        let mut follow = Follow::new(now);
        let open = looked("OPEN", "BLOCKED", 3);
        assert_eq!(seconds(follow.wait(Some(&open), None, now)), Some(30));
        for over in ["MERGED", "CLOSED"] {
            assert_eq!(follow.wait(Some(&looked(over, "UNKNOWN", 3)), None, now), None, "its checks run on, and nobody needs them");
        }
        for lasting in [Refusal::Gone, Refusal::NoAccess, Refusal::SignIn, Refusal::NoGh, Refusal::NoRemote, Refusal::Off { fixed: false }] {
            assert_eq!(follow.wait(Some(&open), Some(&lasting), now), None, "{lasting:?}");
        }
        let mut waits = |refusal: &Refusal| seconds(follow.wait(Some(&open), Some(refusal), now));
        assert_eq!([(); 6].map(|()| waits(&Refusal::NoAnswer)), [30, 60, 120, 240, 300, 300].map(Some));
        assert_eq!(seconds(follow.wait(Some(&open), None, now)), Some(30), "and then it goes on as before");
        assert_eq!(seconds(follow.wait(None, Some(&Refusal::TooOften), now)), Some(30), "also when nothing was read yet");
        assert_eq!(seconds(follow.wait(None, Some(&Refusal::Said(SharedString::from("HTTP 502"))), now)), Some(60));
    }

    #[test]
    fn github_is_asked_six_times_for_each_verdict_that_it_owes() {
        let now = Instant::now();
        let mut follow = Follow::new(now);
        let unknown = looked("OPEN", "UNKNOWN", 3);
        let mut waits = |looked: &Looked| seconds(follow.wait(Some(looked), None, now));
        let expected = [4, 4, 4, 4, 4, 4, 30, 30, 30, 30].map(Some);
        assert_eq!([(); 10].map(|()| waits(&unknown)), expected);
        let other = Looked { sha: "b".into(), ..unknown.clone() };
        assert_eq!(waits(&other), Some(4), "another commit");
        assert_eq!((waits(&looked("OPEN", "BLOCKED", 3)), waits(&other)), (Some(30), Some(4)), "it knew, and does not know any more");
        assert_eq!([(); 7].map(|()| waits(&looked("OPEN", "UNKNOWN", 0)))[6], None, "without checks nothing more is to come");
    }

    #[test]
    fn every_run_that_fails_is_asked_for_its_steps() {
        let failed = |run: u64, job: u64| Check {
            id: job,
            name: job.to_string(),
            went: Went::Failed,
            url: String::new(),
            job: Some((run, job)),
            title: None,
            took: None,
        };
        let mut steps = Steps::default();
        let mut checks: Vec<Check> = (1..=9).map(|run| failed(run, run * 10)).collect();
        let mut asked = Vec::new();
        while let Some(run) = steps.next(&checks) {
            steps.begin(run, &checks);
            asked.push(run);
        }
        assert_eq!(asked, [1, 2, 3, 4, 5, 6], "so many at the same time");
        steps.end(1, vec![(10, vec!["cargo test".into()])]);
        assert_eq!((steps.next(&checks), steps.of(10)), (Some(7), &["cargo test".to_owned()][..]));
        checks.push(failed(1, 11));
        assert_eq!(steps.next(&checks[9..]), Some(1), "another job of a run that was asked");
        steps.stop();
        assert_eq!(steps.next(&checks[1..]), Some(2), "the answer did not come");
    }

    #[test]
    fn missing_steps_are_tried_three_more_times_on_full_reads_only() {
        let check = Check { id: 1, name: "test".into(), went: Went::Failed, url: String::new(), job: Some((2, 1)), title: None, took: None };
        let checks = &[check];
        let mut steps = Steps::default();
        for _ in 0..=3 {
            assert_eq!(steps.next(checks), Some(2));
            steps.begin(2, checks);
            steps.failed(2);
            assert_eq!(steps.next(checks), None, "not right away");
            steps.read_all();
        }
        steps.stop();
        steps.read_all();
        assert_eq!(steps.next(checks), None, "no more tries");
        let mut steps = Steps::default();
        steps.begin(2, checks);
        steps.end(2, Vec::new());
        steps.read_all();
        assert_eq!(steps.next(checks), None, "an empty answer is an answer");
    }

    #[test]
    fn what_cannot_be_paid_is_asked_a_little_later() {
        let now = Instant::now();
        let mut purse = Purse { coins: COINS, since: now };
        assert!(purse.pay(8, now) && !purse.pay(4, now) && purse.pay(2, now));
        assert!(!purse.pay(1, now + COIN / 2) && purse.pay(1, now + COIN) && !purse.pay(1, now + COIN));
        assert!(!purse.pay(COINS + 1, now + COIN * 100) && purse.pay(COINS, now + COIN * 100), "it holds no more than that");
    }
}
