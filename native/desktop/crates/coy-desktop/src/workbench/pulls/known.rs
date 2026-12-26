//! What is known of the pull requests of each folder, for whoever shows some of it: the list at the side, the changes, and a request that was
//! just merged. GitHub is asked once for all of them. Nobody asks by itself: a view that is shown does, and a view that is not shown has no
//! part in it, so a folder that nobody looks at costs nothing.
//!
//! An answer belongs to the folder that was asked about, because that has an entity of its own, and to the last question about it: a new
//! question takes the place of the one before, whose answer then finds nobody.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::*;

use super::super::folder::{Folder, FolderId};
use super::super::fs::GitStatus;
use super::gh::{Answer, GitHub, Lists, Refusal};
use super::model::{Entry, State, address, of_branch};
use crate::connection::Core;

#[derive(Default)]
struct Folders {
    core: Option<Core>,
    /// They stay as long as the program: what was known is shown at once when somebody comes back.
    known: HashMap<FolderId, Entity<Requests>>,
}

impl Global for Folders {}

/// The connection is there, or gone. What is on its way does not come any more.
pub(in crate::workbench) fn set_core(core: Option<Core>, cx: &mut App) {
    let same = |before: &Option<Core>| before.as_ref().map(|core| Arc::as_ptr(&core.client)) == core.as_ref().map(|core| Arc::as_ptr(&core.client));
    if same(&cx.default_global::<Folders>().core) {
        return;
    }
    cx.default_global::<Folders>().core = core;
    for requests in cx.global::<Folders>().known.values().cloned().collect::<Vec<_>>() {
        requests.update(cx, |requests, cx| {
            requests.turn.end();
            requests.reading = None;
            cx.notify();
        });
    }
}

/// What is known of the requests of a folder. Observe it, and have it [read](Requests::read).
pub fn requests(folder: &Folder, cx: &mut App) -> Entity<Requests> {
    if let Some(requests) = cx.default_global::<Folders>().known.get(&folder.id()) {
        return requests.clone();
    }
    let requests = cx.new(|_| Requests::new(folder.clone()));
    cx.global_mut::<Folders>().known.insert(folder.id(), requests.clone());
    requests
}

/// Which question is the last one. An answer to another one is late.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Turn {
    asked: usize,
    waits: bool,
}

impl Turn {
    /// A new question, by its number.
    pub(super) fn begin(&mut self) -> usize {
        (self.asked, self.waits) = (self.asked + 1, true);
        self.asked
    }

    /// Whether the answer to this question counts.
    pub(super) fn takes(&mut self, question: usize) -> bool {
        let counts = self.waits && question == self.asked;
        self.waits &= !counts;
        counts
    }

    /// Nobody waits any more.
    pub(super) fn end(&mut self) {
        self.waits = false;
    }

    pub(super) fn waits(&self) -> bool {
        self.waits
    }
}

/// What the answer hangs on in the folder: the branch that is checked out, and the address of the remote, for with another one the repository on
/// GitHub is another.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub branch: Option<String>,
    pub remote: String,
}

impl About {
    pub fn of(status: &GitStatus) -> About {
        let has_branch = !status.detached && !status.unborn && !status.branch.is_empty();
        About { branch: has_branch.then(|| status.branch.clone()), remote: status.remote_url.clone() }
    }
}

pub struct Requests {
    folder: Folder,
    lists: Option<Arc<Lists>>,
    /// What the lists are about.
    about: About,
    /// Why the last question was not answered. The lists stay as they were.
    refused: Option<Refusal>,
    /// When it was answered.
    at: Option<Instant>,
    turn: Turn,
    /// What is being asked about.
    reading: Option<(About, Task<()>)>,
    /// So many requests of the folder are shown as documents.
    beside: usize,
}

impl Requests {
    fn new(folder: Folder) -> Requests {
        Requests { folder, lists: None, about: About::default(), refused: None, at: None, turn: Turn::default(), reading: None, beside: 0 }
    }

    /// A request of the folder is shown as a document now, or no more.
    pub fn set_beside(&mut self, shown: bool) {
        self.beside = if shown { self.beside + 1 } else { self.beside.saturating_sub(1) };
    }

    pub fn has_beside(&self) -> bool {
        self.beside > 0
    }

    /// Whether GitHub has answered since then, and not with a refusal.
    pub fn has_answered_since(&self, then: Instant) -> bool {
        self.refused.is_none() && self.at.is_some_and(|at| at > then)
    }

    /// The question that is under way is this one.
    pub fn waits_for(&self, about: &About) -> bool {
        self.turn.waits() && self.reading.as_ref().is_some_and(|(asked, _)| asked == about)
    }

    pub fn lists(&self) -> Option<&Arc<Lists>> {
        self.lists.as_ref()
    }

    pub fn refused(&self) -> Option<&Refusal> {
        self.refused.as_ref()
    }

    pub fn is_reading(&self) -> bool {
        self.turn.waits()
    }

    /// Asks GitHub. A question that is under way gives way to this one. `anew` asks for the repository as well, and for the request of a branch that
    /// no list has.
    pub fn read(&mut self, about: About, anew: bool, cx: &mut Context<Self>) {
        let Some(core) = cx.global::<Folders>().core.clone() else { return };
        self.turn_to(&about);
        let before = self.lists.clone().filter(|_| !anew);
        let question = self.turn.begin();
        let asking = GitHub::new(core, self.folder.clone()).lists(about.branch.clone(), before);
        let task = cx.spawn(async move |this, cx| {
            let answer = asking.await;
            let _ = this.update(cx, |this, cx| {
                if this.turn.takes(question) {
                    this.take(answer, cx);
                }
            });
        });
        self.reading = Some((about, task));
        cx.notify();
    }

    /// With another remote, what is known is of another repository.
    fn turn_to(&mut self, about: &About) {
        if self.about.remote != about.remote {
            (self.lists, self.refused, self.at) = (None, None, None);
        }
        self.about = about.clone();
    }

    /// The same, unless it was answered for this branch a moment ago or is just being asked.
    pub fn read_if_older(&mut self, than: Duration, about: About, cx: &mut Context<Self>) {
        let is_fresh = self.about == about && self.at.is_some_and(|at| at.elapsed() < than);
        if !is_fresh && !self.waits_for(&about) {
            self.read(about, false, cx);
        }
    }

    fn take(&mut self, answer: Answer<Lists>, cx: &mut Context<Self>) {
        (self.at, self.reading) = (Some(Instant::now()), None);
        match answer {
            Ok(lists) => (self.lists, self.refused) = (Some(Arc::new(lists)), None),
            Err(refusal) => {
                // What stood there is another account's, or of a folder that has no such repository any more.
                if refusal.is_of_setup() {
                    self.lists = None;
                }
                self.refused = Some(refusal);
            }
        }
        cx.notify();
    }

    /// A request that is shown was read, so the list says the same of it without a question of its own.
    pub fn hear(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        let Some(lists) = &self.lists else { return };
        let now = with(lists, entry);
        if now != **lists {
            self.lists = Some(Arc::new(now));
            cx.notify();
        }
    }

    /// How it stands with the branch that is checked out.
    pub fn of(&self, status: Option<&GitStatus>) -> Branch<'_> {
        status.map_or(Branch::Unknown, |status| Branch::of(self.lists.as_deref(), status))
    }
}

/// The lists with what is known of one request by now. One that is over is in none of them, and is only that of its branch.
fn with(lists: &Lists, entry: &Entry) -> Lists {
    let mut lists = lists.clone();
    if !address(&entry.url).is_some_and(|(host, name, _)| lists.repo.is(&host, &name)) {
        return lists;
    }
    let is_over = matches!(entry.state(), State::Merged | State::Closed);
    for list in &mut lists.categories {
        list.prs.retain(|other| !is_over || other.number != entry.number);
        list.prs.iter_mut().filter(|other| other.number == entry.number).for_each(|other| *other = entry.clone());
    }
    let is_of_branch = match &lists.of_branch {
        Some(other) => other.number == entry.number,
        None => is_over && !entry.is_cross_repository && lists.branch.as_ref() == Some(&entry.head),
    };
    if is_of_branch {
        lists.of_branch = Some(entry.clone());
    }
    lists
}

/// What a branch has to do with requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Branch<'a> {
    /// It is not known yet, or there is no branch.
    Unknown,
    /// Others go into it.
    Default,
    /// It has none that is open, and can have one; or one that is over.
    Free(Option<&'a Entry>),
    Has(&'a Entry),
}

impl<'a> Branch<'a> {
    fn of(lists: Option<&'a Lists>, status: &GitStatus) -> Branch<'a> {
        let Some(lists) = lists.filter(|_| !status.detached && !status.unborn && !status.branch.is_empty()) else { return Branch::Unknown };
        // Somebody else's copy of the repository can have a request from a branch of that name.
        if status.branch == lists.repo.default_branch {
            return Branch::Default;
        }
        let of_branch = lists.of_branch.as_ref().filter(|entry| entry.head == status.branch);
        match of_branch.or_else(|| of_branch_in(lists, &status.branch)) {
            Some(entry) if matches!(entry.state(), State::Open | State::Draft) => Branch::Has(entry),
            over => Branch::Free(over),
        }
    }

    /// The one to show for it.
    pub fn entry(self) -> Option<&'a Entry> {
        match self {
            Branch::Has(entry) | Branch::Free(Some(entry)) => Some(entry),
            _ => None,
        }
    }
}

fn of_branch_in<'a>(lists: &'a Lists, branch: &str) -> Option<&'a Entry> {
    of_branch(&lists.categories, branch)
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::super::model::{Category, Repo};
    use super::*;

    /// "Ask, switch the branch, ask": the first answer comes last.
    #[test]
    fn a_late_answer_is_left_aside() {
        let mut turn = Turn::default();
        let (first, second) = (turn.begin(), turn.begin());
        assert!(!turn.takes(first) && turn.waits(), "another question was asked since");
        assert!(turn.takes(second) && !turn.waits());
        assert!(!turn.takes(second), "an answer comes once");
        let third = turn.begin();
        turn.end();
        assert!(!turn.takes(third), "the connection it was asked on is gone");
    }

    /// "Read, check another branch out": the answer for the first is not one for the second.
    #[test]
    fn another_branch_or_remote_is_another_question() {
        let status = GitStatus { branch: "one".into(), remote_url: "https://github.com/o/n".into(), ..GitStatus::default() };
        let one = About::of(&status);
        let two = About::of(&GitStatus { branch: "two".into(), ..status.clone() });
        let elsewhere = About::of(&GitStatus { remote_url: "https://github.com/o/m".into(), ..status.clone() });
        assert_eq!(About::of(&GitStatus { detached: true, ..status }).branch, None);
        let mut requests = Requests::new(Folder::new("/w", None));
        requests.turn_to(&one);
        (requests.lists, requests.at) = (Some(Arc::default()), Some(Instant::now()));
        requests.turn.begin();
        requests.reading = Some((one.clone(), Task::ready(())));
        assert!(requests.waits_for(&one) && !requests.waits_for(&two) && !requests.waits_for(&elsewhere));
        requests.turn_to(&two);
        assert!(requests.lists.is_some(), "the same repository");
        requests.turn_to(&elsewhere);
        assert!(requests.lists.is_none() && requests.at.is_none(), "what was known is of another one");
    }

    #[test]
    fn the_list_says_what_the_document_has_read() {
        let entry = |number: u64, state: &str| Entry {
            number,
            head: format!("b{number}"),
            state: state.into(),
            url: format!("https://github.com/o/n/pull/{number}"),
            ..Entry::default()
        };
        let repo = Repo { name: "o/n".into(), host: "github.com".into(), ..Repo::default() };
        let all = ["created", "all"].map(|key| Category { key: key.into(), prs: vec![entry(1, "OPEN"), entry(2, "OPEN")] });
        let lists = Lists { categories: all.into(), repo, branch: Some("b1".into()), of_branch: None };
        let titled = Entry { title: "New".into(), ..entry(1, "OPEN") };
        assert!(with(&lists, &titled).categories.iter().all(|list| list.prs[0].title == "New" && list.prs.len() == 2));
        let merged = with(&lists, &entry(1, "MERGED"));
        assert!(merged.categories.iter().all(|list| list.prs.len() == 1), "it is open no more");
        assert_eq!(merged.of_branch.map(|entry| entry.number), Some(1), "and is still that of the branch here");
        assert_eq!(with(&lists, &entry(2, "MERGED")).of_branch, None);
        let elsewhere = Entry { url: "https://github.com/o/m/pull/1".into(), ..entry(1, "MERGED") };
        assert_eq!(with(&lists, &elsewhere), lists);
    }

    #[test]
    fn a_folder_hears_of_its_own_requests_alone() {
        let ids = ["/w/one", "/w/two"].map(|path| Folder::new(path, None).id());
        assert_ne!(ids[0], ids[1]);
        assert_eq!(ids[0], Folder::new("/w/one/", Some("another session")).id(), "two sessions of a folder share what is known");
    }

    #[test]
    fn a_branch_can_have_a_request_unless_it_has_one_or_others_go_into_it() {
        let entry = |number, head: &str, state: &str| Entry { number, head: head.into(), state: state.into(), ..Entry::default() };
        let all = Category { key: "all".into(), prs: vec![entry(1, "one", "OPEN"), entry(2, "main", "OPEN")] };
        let repo = Repo { default_branch: "main".into(), ..Repo::default() };
        let lists = Lists { categories: vec![all], repo, of_branch: Some(entry(3, "old", "MERGED")), branch: None };
        let on = |branch: &str| GitStatus { branch: branch.into(), ..GitStatus::default() };
        let of = |status: &GitStatus| match Branch::of(Some(&lists), status) {
            Branch::Has(entry) => format!("has {}", entry.number),
            Branch::Free(over) => format!("free {:?}", over.map(|entry| entry.number)),
            other => format!("{other:?}"),
        };
        assert_eq!([of(&on("one")), of(&on("new")), of(&on("old"))], ["has 1", "free None", "free Some(3)"]);
        assert_eq!(of(&on("main")), "Default", "the one from there is of somebody else's copy");
        assert_eq!([of(&GitStatus { detached: true, ..on("abc") }), of(&GitStatus { unborn: true, ..on("new") })], ["Unknown", "Unknown"]);
        assert_eq!(Branch::of(None, &on("one")), Branch::Unknown);
    }
}
