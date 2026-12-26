//! What stands between a press and a change on GitHub. What can be done now is decided in one place ([`May`]), for the buttons, the keys and the
//! menu. What a question has named is held against what is known when it is answered ([`Named`]). And after a change whose answer was lost,
//! nothing is changed until it is known what came of it ([`Lost`]).

use super::gh::{Act, Looked, Refusal};
use super::model::{Stand, State, Way, stand};

/// What the person can do with a request now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct May {
    pub merge: bool,
    pub close: bool,
    pub check_out: bool,
    pub comment: bool,
}

/// What that hangs on.
#[derive(Clone, Copy, Default)]
pub struct Now<'a> {
    pub looked: Option<&'a Looked>,
    pub connected: bool,
    /// Something is on its way.
    pub busy: bool,
    /// The answer to a change was lost, and the state was not read since.
    pub lost: bool,
    /// Its branch is checked out.
    pub here: bool,
    /// There is a comment in the field.
    pub typed: bool,
}

impl May {
    pub fn of(now: &Now) -> May {
        let Some(looked) = now.looked.filter(|_| now.connected && !now.busy && !now.lost) else { return May::default() };
        let open = matches!(looked.detail.entry.state(), State::Open | State::Draft);
        May {
            merge: matches!(stand(&looked.detail, looked.repo.may_write), Stand::Ready | Stand::ReadyBut(_)),
            close: open && looked.repo.may_write != Some(false),
            check_out: open && !now.here,
            comment: now.typed,
        }
    }
}

/// What the form for a new request has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filled {
    pub connected: bool,
    pub busy: bool,
    pub lost: bool,
    /// The branch of the form is the one that is checked out.
    pub here: bool,
    pub base: bool,
    pub title: bool,
    /// The branch has a request already.
    pub had: bool,
    /// GitHub cannot be asked, for a reason that is set right elsewhere.
    pub setup: bool,
}

impl Filled {
    pub fn can_open(self) -> bool {
        self.connected && !self.busy && !self.lost && self.here && self.base && self.title && !self.had && !self.setup
    }
}

/// What the question before a merge or a close has named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    host: String,
    repo: String,
    number: u64,
    head: String,
    base: String,
    pub sha: String,
    pub way: Way,
}

impl Named {
    pub fn of(looked: &Looked, way: Way) -> Named {
        let (entry, repo) = (&looked.detail.entry, &looked.repo);
        let (host, name) = (repo.host.clone(), repo.name.clone());
        Named { host, repo: name, number: entry.number, head: entry.head.clone(), base: entry.base.clone(), sha: looked.sha.clone(), way }
    }

    pub fn refuse_close(&self, looked: Option<&Looked>, may: May) -> Option<Refusal> {
        let Some(looked) = looked.filter(|_| may.close) else { return Some(Refusal::Changed) };
        let entry = &looked.detail.entry;
        let same = self.host == looked.repo.host && self.repo == looked.repo.name && self.number == entry.number;
        (!same || self.head != entry.head || self.base != entry.base).then_some(Refusal::Changed)
    }

    pub fn act(&self) -> Act {
        Act::Merge { sha: self.sha.clone(), way: self.way, head: self.head.clone(), base: self.base.clone() }
    }

    /// Why it is not to be merged after all; `None` when all is as it was named and it can still be merged.
    pub fn refused(&self, looked: Option<&Looked>, way: Way, may: May) -> Option<Refusal> {
        let Some(now) = looked.map(|looked| Named::of(looked, way)) else { return Some(Refusal::Changed) };
        match now {
            _ if now == *self => (!may.merge).then_some(Refusal::Changed),
            // A push is the usual case, and is told as such.
            _ if (Named { sha: self.sha.clone(), ..now.clone() }) == *self => Some(Refusal::Moved),
            _ => Some(Refusal::Changed),
        }
    }
}

/// The last commit that a person has seen of a request, and of which repository that is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    repo: String,
    sha: String,
}

impl Seen {
    pub fn of(looked: &Looked) -> Seen {
        Seen { repo: looked.repo.key(), sha: looked.sha.clone() }
    }

    /// The same number is another request in another repository, of which nothing was seen before now.
    pub fn or_first(before: Option<Seen>, looked: &Looked) -> Seen {
        let now = Seen::of(looked);
        before.filter(|before| before.repo == now.repo).unwrap_or(now)
    }
}

/// Whether a commit has come after the last one that the person has seen. What is over can take no more of them.
pub fn is_news(seen: Option<&Seen>, looked: &Looked) -> bool {
    seen.is_some_and(|seen| *seen != Seen::of(looked)) && stand(&looked.detail, looked.repo.may_write) != Stand::Over
}

/// A change whose answer never came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lost {
    pub act: Act,
    /// The repository that it was sent to ([`super::model::Repo::key`]): the folder may have another remote by now.
    pub repo: String,
    /// So many comments said the same before.
    before: usize,
}

fn same(looked: Option<&Looked>, act: &Act) -> usize {
    let Act::Comment(text) = act else { return 0 };
    looked.map_or(0, |looked| looked.detail.timeline.iter().filter(|said| said.body.trim() == text.trim()).count())
}

impl Lost {
    pub fn new(act: Act, looked: Option<&Looked>) -> Lost {
        Lost { before: same(looked, &act), repo: looked.map(|looked| looked.repo.key()).unwrap_or_default(), act }
    }

    /// Whether the change was made, as far as the state shows it.
    pub fn was_made(&self, looked: &Looked) -> bool {
        let state = looked.detail.entry.state();
        match self.act {
            Act::Merge { .. } => state == State::Merged,
            Act::Close => matches!(state, State::Closed | State::Merged),
            Act::Comment(_) => same(Some(looked), &self.act) > self.before,
            // The folder shows it, and not GitHub.
            Act::Checkout => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::super::model::{Detail, Entry, Repo, Said, Tally};
    use super::*;

    fn looked(sha: &str) -> Looked {
        let entry = Entry { number: 7, head: "fix".into(), base: "main".into(), state: "OPEN".into(), ..Entry::default() };
        let detail = Detail { entry, mergeable: "MERGEABLE".into(), merge_state_status: "CLEAN".into(), head_ref_oid: sha.into(), ..Detail::default() };
        let repo = Repo { name: "o/n".into(), host: "github.com".into(), ways: Way::ALL.into(), may_write: Some(true), ..Repo::default() };
        Looked { all: true, sha: sha.into(), detail, checks: Vec::new(), listed: Tally::default(), repo }
    }

    fn now(looked: &Looked) -> Now<'_> {
        Now { looked: Some(looked), connected: true, ..Now::default() }
    }

    /// While the question stands there, the state is read again.
    #[test]
    fn what_the_question_named_is_what_is_merged_or_nothing() {
        let shown = looked("a");
        let named = Named::of(&shown, Way::Squash);
        let refused = |looked: &Looked, way| named.refused(Some(looked), way, May::of(&now(looked)));
        assert_eq!(refused(&shown, Way::Squash), None);
        assert_eq!(refused(&looked("b"), Way::Squash), Some(Refusal::Moved), "somebody has pushed");
        assert_eq!(refused(&shown, Way::Merge), Some(Refusal::Changed), "another way was chosen");
        let with = |change: fn(&mut Looked)| {
            let mut looked = shown.clone();
            change(&mut looked);
            refused(&looked, Way::Squash)
        };
        let changed = Some(Refusal::Changed);
        assert_eq!(with(|looked| looked.detail.entry.base = "release".into()), changed);
        assert_eq!(with(|looked| looked.detail.entry.head = "other".into()), changed);
        assert_eq!(with(|looked| looked.repo.name = "o/other".into()), changed);
        assert_eq!(with(|looked| looked.repo.host = "git.example".into()), changed);
        assert_eq!(with(|looked| looked.detail.merge_state_status = "BLOCKED".into()), changed, "it cannot be merged any more");
        assert_eq!(with(|looked| looked.detail.entry.state = "MERGED".into()), changed);
        assert_eq!(named.refused(None, Way::Squash, May::default()), changed, "the folder has another remote by now");
    }

    #[test]
    fn only_the_request_named_can_be_closed_even_after_a_push() {
        let named = Named::of(&looked("a"), Way::Merge);
        let with = |change: fn(&mut Looked)| {
            let mut shown = looked("b");
            change(&mut shown);
            named.refuse_close(Some(&shown), May::of(&now(&shown)))
        };
        assert_eq!(with(|_| {}), None);
        let changed = Some(Refusal::Changed);
        assert_eq!(with(|shown| shown.repo.name = "o/other".into()), changed);
        assert_eq!(with(|shown| shown.repo.host = "git.example".into()), changed);
        assert_eq!(with(|shown| shown.detail.entry.number = 8), changed);
        assert_eq!(with(|shown| shown.detail.entry.head = "other".into()), changed);
        assert_eq!(with(|shown| shown.detail.entry.base = "release".into()), changed);
        assert_eq!(with(|shown| shown.detail.entry.state = "CLOSED".into()), changed);
        assert_eq!(named.refuse_close(None, May::default()), changed);
    }

    /// An answer was lost, and what is shown is from before.
    #[test]
    fn nothing_is_changed_until_it_is_known_what_came_of_the_last_change() {
        let shown = looked("a");
        assert_eq!(May::of(&Now { typed: true, ..now(&shown) }), May { merge: true, close: true, check_out: true, comment: true });
        for nothing in [
            Now { lost: true, typed: true, ..now(&shown) },
            Now { busy: true, typed: true, ..now(&shown) },
            Now { connected: false, typed: true, ..now(&shown) },
            Now { connected: true, typed: true, ..Now::default() },
        ] {
            assert_eq!(May::of(&nothing), May::default());
        }
        let lost = |act: Act| Lost::new(act, Some(&shown));
        let merge = lost(Named::of(&shown, Way::Merge).act());
        let mut merged = shown.clone();
        merged.detail.entry.state = "MERGED".into();
        assert!(merge.was_made(&merged) && !merge.was_made(&shown));
        assert!(lost(Act::Close).was_made(&merged) && !lost(Act::Close).was_made(&shown));
        let mut said = shown.clone();
        said.detail.timeline.push(Said { body: "Good.\n".into(), ..Said::default() });
        assert!(lost(Act::Comment("Good.".into())).was_made(&said) && !lost(Act::Comment("Bad.".into())).was_made(&said));
        assert!(!Lost::new(Act::Comment("Good.".into()), Some(&said)).was_made(&said), "that one stood there before");
    }

    #[test]
    fn a_commit_that_nobody_has_seen_is_told_of() {
        let seen = Seen::or_first(None, &looked("a"));
        assert!(!is_news(None, &looked("a")) && !is_news(Some(&seen), &looked("a")) && is_news(Some(&seen), &looked("b")));
        assert_eq!(Seen::or_first(Some(seen.clone()), &looked("b")), seen, "it is not seen by being read");
        let mut merged = looked("b");
        merged.detail.entry.state = "MERGED".into();
        assert!(!is_news(Some(&seen), &merged));
        let mut elsewhere = looked("b");
        elsewhere.repo.name = "o/other".into();
        assert!(!is_news(Some(&Seen::or_first(Some(seen), &elsewhere)), &elsewhere), "that is another request of the same number");
    }

    /// A key does what the button does, and nothing where the button is off.
    #[test]
    fn a_form_can_be_sent_when_nothing_is_in_the_way() {
        let filled = Filled { connected: true, here: true, base: true, title: true, ..Filled::default() };
        assert!(filled.can_open());
        for off in [
            Filled { had: true, ..filled },
            Filled { setup: true, ..filled },
            Filled { busy: true, ..filled },
            Filled { lost: true, ..filled },
            Filled { here: false, ..filled },
            Filled { base: false, ..filled },
            Filled { title: false, ..filled },
            Filled { connected: false, ..filled },
        ] {
            assert!(!off.can_open(), "{off:?}");
        }
    }

    #[test]
    fn a_comment_can_be_written_on_a_request_that_is_over() {
        let mut over = looked("a");
        over.detail.entry.state = "CLOSED".into();
        assert_eq!(May::of(&Now { typed: true, ..now(&over) }), May { comment: true, ..May::default() });
        assert_eq!(May::of(&Now { here: true, ..now(&looked("a")) }), May { merge: true, close: true, ..May::default() });
    }
}
