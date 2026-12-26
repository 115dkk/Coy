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
use super::model::{Entry, State, of_branch};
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
    let requests = cx.new(|_| Requests { folder: folder.clone(), lists: None, refused: None, at: None, turn: Turn::default(), reading: None });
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

pub struct Requests {
    folder: Folder,
    lists: Option<Arc<Lists>>,
    /// Why the last question was not answered. The lists stay as they were.
    refused: Option<Refusal>,
    /// When it was answered, and for which branch.
    at: Option<(Instant, Option<String>)>,
    turn: Turn,
    reading: Option<Task<()>>,
}

impl Requests {
    pub fn lists(&self) -> Option<&Arc<Lists>> {
        self.lists.as_ref()
    }

    pub fn refused(&self) -> Option<&Refusal> {
        self.refused.as_ref()
    }

    pub fn is_reading(&self) -> bool {
        self.turn.waits()
    }

    /// Asks GitHub. `branch` is the one that is checked out.
    pub fn read(&mut self, branch: Option<String>, cx: &mut Context<Self>) {
        let Some(core) = cx.global::<Folders>().core.clone() else { return };
        let question = self.turn.begin();
        let asking = GitHub::new(core, self.folder.clone()).lists(branch.clone());
        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = asking.await;
            let _ = this.update(cx, |this, cx| {
                if this.turn.takes(question) {
                    this.take(answer, branch, cx);
                }
            });
        }));
        cx.notify();
    }

    /// The same, unless it was answered for this branch a moment ago.
    pub fn read_if_older(&mut self, than: Duration, branch: Option<String>, cx: &mut Context<Self>) {
        let is_fresh = self.at.as_ref().is_some_and(|(at, of)| *of == branch && at.elapsed() < than);
        if !is_fresh && !self.turn.waits() {
            self.read(branch, cx);
        }
    }

    fn take(&mut self, answer: Answer<Lists>, branch: Option<String>, cx: &mut Context<Self>) {
        self.at = Some((Instant::now(), branch));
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

    /// How it stands with the branch that is checked out.
    pub fn of(&self, status: Option<&GitStatus>) -> Branch<'_> {
        status.map_or(Branch::Unknown, |status| Branch::of(self.lists.as_deref(), status))
    }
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
        let lists = Lists { categories: vec![all], repo, of_branch: Some(entry(3, "old", "MERGED")) };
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
