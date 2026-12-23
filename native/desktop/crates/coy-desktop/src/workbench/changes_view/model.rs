//! What the list of the changes says, without a window: its groups and lines, the letter of a file, which commits belong to the branch, and
//! what the button for a commit offers.

use std::collections::{BTreeSet, HashSet};

use serde::Deserialize;

use super::super::fs::{GitFile, GitStatus};

/// The groups in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Conflicts,
    Staged,
    Changes,
    New,
    Stashes,
    History,
}

impl Group {
    pub const FILES: [Group; 4] = [Group::Conflicts, Group::Staged, Group::Changes, Group::New];

    pub fn label(self) -> &'static str {
        match self {
            Group::Conflicts => "Conflicts",
            Group::Staged => "Staged",
            Group::Changes => "Changes",
            Group::New => "New files",
            Group::Stashes => "Stashes",
            Group::History => "History",
        }
    }

    /// A file that is staged in part is in two of them.
    pub fn has(self, file: &GitFile) -> bool {
        match self {
            Group::Conflicts => file.conflicted,
            Group::Staged => file.is_staged(),
            Group::Changes => file.is_unstaged() && !file.untracked && !file.conflicted,
            Group::New => file.untracked,
            Group::Stashes | Group::History => false,
        }
    }

    pub fn files(self, status: &GitStatus) -> impl Iterator<Item = &GitFile> {
        status.files.iter().filter(move |file| self.has(file))
    }

    /// Where the file of this name stands now, if it is still in the group. While a menu or a question is open, others come and go before it.
    pub fn find(self, status: &GitStatus, name: &str) -> Option<usize> {
        status.files.iter().position(|file| file.path == name && self.has(file))
    }
}

/// What became of a file, as this group sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Became {
    Modified,
    Added,
    Deleted,
    Renamed,
    Conflicted,
}

impl Became {
    pub fn of(file: &GitFile, group: Group) -> Became {
        let letter = if group == Group::Staged { &file.index } else { &file.worktree };
        match (group, letter.as_str()) {
            (Group::Conflicts, _) => Became::Conflicted,
            (Group::New, _) => Became::Added,
            (_, letter) => Became::by_letter(letter),
        }
    }

    /// By the letter that Git has for it.
    pub fn by_letter(letter: &str) -> Became {
        match letter {
            "A" | "C" | "?" => Became::Added,
            "D" => Became::Deleted,
            "R" => Became::Renamed,
            "U" => Became::Conflicted,
            _ => Became::Modified,
        }
    }

    pub fn letter(self) -> &'static str {
        match self {
            Became::Modified => "M",
            Became::Added => "A",
            Became::Deleted => "D",
            Became::Renamed => "R",
            Became::Conflicted => "!",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Became::Modified => "Modified",
            Became::Added => "Added",
            Became::Deleted => "Deleted",
            Became::Renamed => "Renamed",
            Became::Conflicted => "Conflict",
        }
    }
}

/// How many lines came and went, as this group sees it.
pub fn counts(file: &GitFile, group: Group) -> (u64, u64) {
    match group {
        Group::Staged => (file.staged_additions, file.staged_deletions),
        // Git counts the marks of a conflict, which says nothing.
        Group::Conflicts => (0, 0),
        _ => (file.unstaged_additions, file.unstaged_deletions),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stash {
    /// `stash@{0}`: its place, which is another one's once one before it is gone.
    #[serde(rename = "ref")]
    pub name: String,
    pub message: String,
}

impl Stash {
    /// What the person wrote, or on which branch it was made when they wrote nothing. Git puts `On main: ` before the one and
    /// `WIP on main: 1a2b3c4 subject` for the other.
    pub fn words(&self) -> &str {
        self.message.strip_prefix("On ").and_then(|rest| Some(rest.split_once(": ")?.1)).filter(|words| !words.trim().is_empty()).unwrap_or(&self.message)
    }
}

/// One stash, however many are made after it. Git names them by their place, the newest first, so one that another program makes in the
/// meantime takes the name of this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThisStash {
    /// The name that it had when it was looked at.
    pub name: String,
    message: String,
    /// So many are older.
    older: usize,
}

impl ThisStash {
    pub fn of(stashes: &[Stash], at: usize) -> Option<ThisStash> {
        let Stash { name, message } = stashes.get(at)?.clone();
        Some(ThisStash { name, message, older: stashes.len() - 1 - at })
    }

    /// The same one with the name that it has in this list, when it is still in it.
    pub fn found_in(&self, stashes: &[Stash]) -> Option<ThisStash> {
        let at = stashes.len().checked_sub(self.older + 1)?;
        ThisStash::of(stashes, at).filter(|found| found.message == self.message)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Commit {
    pub hash: String,
    pub short_hash: String,
    pub subject: String,
    pub author: String,
    pub authored_at: String,
    pub is_head: bool,
    pub pushed: bool,
    pub parents: Vec<String>,
    pub refs: Vec<String>,
}

/// The commits that were read, newest first. The core reads those of every branch, and with them the three that a stash is made of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Log {
    commits: Vec<Commit>,
    /// How many the core was asked for, those that are not shown among them.
    asked: usize,
    /// There are none before these.
    pub ended: bool,
    /// Those that lead to the current commit.
    of_branch: HashSet<String>,
}

/// How many commits are read at once.
pub const PAGE: usize = 50;

impl Log {
    /// Where the next part begins.
    pub fn next(&self) -> usize {
        self.asked
    }

    /// Adds the part that was read from `skip` on. One that belongs elsewhere is left out: the list was begun anew meanwhile.
    pub fn add(&mut self, skip: usize, part: Vec<Commit>) {
        if skip != self.asked {
            return;
        }
        (self.asked, self.ended) = (skip + part.len(), part.len() < PAGE);
        let known: HashSet<String> = self.commits.iter().map(|commit| commit.hash.clone()).collect();
        let mut stashed: HashSet<String> = HashSet::new();
        for commit in part {
            if commit.refs.iter().any(|name| name == "refs/stash") {
                // After the commit that it was made on come what was staged and the new files.
                stashed.extend(commit.parents.iter().skip(1).cloned());
                continue;
            }
            if stashed.contains(&commit.hash) || known.contains(&commit.hash) {
                continue;
            }
            // A commit comes before those that it was made on.
            if commit.is_head || self.of_branch.contains(&commit.hash) {
                self.of_branch.extend(commit.parents.iter().cloned().chain([commit.hash.clone()]));
            }
            self.commits.push(commit);
        }
    }

    pub fn commits(&self) -> &[Commit] {
        &self.commits
    }

    pub fn is_of_branch(&self, commit: &Commit) -> bool {
        self.of_branch.contains(&commit.hash)
    }

    /// Whether to read on after so many parts: to have as many commits as are wanted, and to see more than are seen now. The next ones may all
    /// be of other branches, and then it goes on for a while.
    pub fn wants(&self, wanted: usize, seen: usize, all: bool, parts: usize) -> bool {
        !self.ended && (self.asked < wanted || parts < 10 && self.shown(all).count() <= seen)
    }

    /// The places of the commits that are shown: those of the branch, or all.
    pub fn shown(&self, all: bool) -> impl Iterator<Item = usize> {
        (0..self.commits.len()).filter(move |at| all || self.is_of_branch(&self.commits[*at]))
    }
}

/// A line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Group(Group, usize),
    /// Its place among the files that Git told.
    File(Group, usize),
    /// So many new files are not told.
    Omitted(u64),
    Stash(usize),
    Commit(usize),
    /// Reads more commits.
    More,
    /// One sentence in place of lines.
    Says(&'static str),
}

/// What a line is about, by which it is found again when the list was made anew.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowId {
    Group(Group),
    File(Group, String),
    Stash(String),
    Commit(String),
    More,
}

/// What the list is made of.
pub struct Parts<'a> {
    pub status: &'a GitStatus,
    /// `None` while they are not known.
    pub stashes: Option<&'a [Stash]>,
    pub log: Option<&'a Log>,
    pub all_branches: bool,
    pub closed: &'a BTreeSet<Group>,
}

impl Parts<'_> {
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::with_capacity(self.status.files.len() + 8);
        let open = |group: Group| !self.closed.contains(&group);
        for group in Group::FILES {
            let files = self.status.files.iter().enumerate().filter(|(_, file)| group.has(file)).map(|(at, _)| Row::File(group, at));
            let head = rows.len();
            rows.push(Row::Group(group, 0));
            rows.extend(files);
            let omitted = if group == Group::New { self.status.untracked_omitted } else { 0 };
            let count = rows.len() - head - 1 + omitted as usize;
            if omitted > 0 {
                rows.push(Row::Omitted(omitted));
            }
            match count {
                0 => rows.truncate(head),
                _ => {
                    rows[head] = Row::Group(group, count);
                    if !open(group) {
                        rows.truncate(head + 1);
                    }
                }
            }
        }
        if rows.is_empty() {
            rows.push(Row::Says(if self.status.unborn {
                "There is no commit yet, and nothing to commit."
            } else {
                "Nothing has changed since the last commit."
            }));
        }
        if let Some(stashes) = self.stashes.filter(|stashes| !stashes.is_empty()) {
            rows.push(Row::Group(Group::Stashes, stashes.len()));
            rows.extend((0..stashes.len()).filter(|_| open(Group::Stashes)).map(Row::Stash));
        }
        if !self.status.unborn {
            rows.push(Row::Group(Group::History, 0));
            if let Some(log) = self.log.filter(|_| open(Group::History)) {
                rows.extend(log.shown(self.all_branches).map(Row::Commit));
                if !log.ended {
                    rows.push(Row::More);
                }
            }
        }
        rows
    }

    pub fn id(&self, row: Row) -> Option<RowId> {
        Some(match row {
            Row::Group(group, _) => RowId::Group(group),
            Row::File(group, at) => RowId::File(group, self.status.files.get(at)?.path.clone()),
            Row::Stash(at) => RowId::Stash(self.stashes?.get(at)?.name.clone()),
            Row::Commit(at) => RowId::Commit(self.log?.commits().get(at)?.hash.clone()),
            Row::More => RowId::More,
            Row::Omitted(_) | Row::Says(_) => return None,
        })
    }
}

/// Where the mark goes with an arrow: to the next line that can have it, and it stays at the ends.
pub fn step(rows: &[Row], from: Option<usize>, down: bool) -> Option<usize> {
    let can = |at: &usize| !matches!(rows[*at], Row::Omitted(_) | Row::Says(_));
    let next = match (from, down) {
        (None, _) => (0..rows.len()).find(can),
        (Some(from), true) => (from + 1..rows.len()).find(can),
        (Some(from), false) => (0..from.min(rows.len())).rev().find(can),
    };
    next.or(from.filter(|from| *from < rows.len()))
}

/// What the button for a commit does, and what it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// What is staged.
    Staged,
    /// Nothing is staged, so all of it.
    All,
    /// Why there can be none now.
    Not(&'static str),
}

impl Offer {
    pub fn of(status: &GitStatus, message: &str) -> Offer {
        let any = |group: Group| group.files(status).next().is_some();
        if any(Group::Conflicts) {
            Offer::Not("Resolve conflicts before committing")
        } else if status.files.is_empty() {
            Offer::Not("Nothing has changed since the last commit.")
        } else if message.trim().is_empty() {
            Offer::Not("Write a message first.")
        } else if any(Group::Staged) {
            Offer::Staged
        } else {
            Offer::All
        }
    }
}

/// The file that takes the place of the one in this row when it leaves its group: the next of the group, or the one before the last.
pub fn beside(rows: &[Row], at: usize) -> Option<usize> {
    let Some(Row::File(group, _)) = rows.get(at) else { return None };
    let same = |at: &usize| matches!(rows.get(*at), Some(Row::File(other, _)) if other == group);
    Some(at + 1).filter(same).or_else(|| at.checked_sub(1).filter(same))
}

/// What is to be known of the repository before the first commit is made in it, or the next one.
pub fn stands(status: &GitStatus) -> Option<&'static str> {
    match status {
        // A rebase stands on no branch until it ends, and comes back to its own.
        status if status.detached && status.operation.is_empty() => Some("No branch is checked out. Create a branch here to keep the commits you make."),
        status if status.unborn && !status.files.is_empty() => Some("There is no commit yet. Make the first one."),
        _ => None,
    }
}

/// What is under way, in words. The core names it as Git's command.
pub fn under_way(operation: &str) -> &'static str {
    match operation {
        "merge" => "A merge is under way.",
        "rebase" => "A rebase is under way.",
        "cherry-pick" => "A cherry-pick is under way.",
        "revert" => "A revert is under way.",
        _ => "A Git operation is under way.",
    }
}

/// The hash in the core's name for a place without a branch: `HEAD (1a2b3c4d)`.
pub fn detached_at(branch: &str) -> &str {
    branch.split_once('(').and_then(|(_, rest)| rest.strip_suffix(')')).unwrap_or(branch)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, index: &str, worktree: &str) -> GitFile {
        let conflicted = index == "U";
        GitFile { path: path.into(), index: index.into(), worktree: worktree.into(), untracked: index == "?", conflicted, ..GitFile::default() }
    }

    fn status(files: Vec<GitFile>) -> GitStatus {
        GitStatus { repository: true, files, ..GitStatus::default() }
    }

    fn rows(status: &GitStatus, closed: &[Group]) -> Vec<Row> {
        let closed = closed.iter().copied().collect();
        Parts { status, stashes: None, log: None, all_branches: false, closed: &closed }.rows()
    }

    #[test]
    fn the_mark_goes_on_in_its_group() {
        let rows = [Row::Group(Group::Staged, 1), Row::File(Group::Staged, 0), Row::Group(Group::New, 2), Row::File(Group::New, 1), Row::File(Group::New, 2)];
        assert_eq!([1, 2, 3, 4, 9].map(|at| beside(&rows, at)), [None, None, Some(4), Some(3), None]);
    }

    #[test]
    fn a_file_that_is_staged_in_part_stands_in_two_groups() {
        let status = status(vec![file("a", "M", "M"), file("b", " ", "D"), file("c", "?", "?"), file("d", "U", "U")]);
        let expected = [
            Row::Group(Group::Conflicts, 1),
            Row::File(Group::Conflicts, 3),
            Row::Group(Group::Staged, 1),
            Row::File(Group::Staged, 0),
            Row::Group(Group::Changes, 2),
            Row::File(Group::Changes, 0),
            Row::File(Group::Changes, 1),
            Row::Group(Group::New, 1),
            Row::File(Group::New, 2),
            Row::Group(Group::History, 0),
        ];
        assert_eq!(rows(&status, &[]), expected);
        assert_eq!(rows(&status, &[Group::Conflicts, Group::Staged, Group::Changes])[..4], [expected[0], expected[2], expected[4], expected[7]]);
        assert_eq!(Became::of(&status.files[1], Group::Changes), Became::Deleted);
        assert_eq!(Became::of(&status.files[2], Group::New).letter(), "A");
    }

    #[test]
    fn files_that_the_core_leaves_out_are_counted() {
        let status = GitStatus { untracked_omitted: 7, ..status(vec![file("c", "?", "?")]) };
        assert_eq!(rows(&status, &[])[..3], [Row::Group(Group::New, 8), Row::File(Group::New, 0), Row::Omitted(7)]);
        assert_eq!(rows(&status, &[Group::New])[..2], [Row::Group(Group::New, 8), Row::Group(Group::History, 0)]);
    }

    #[test]
    fn a_folder_without_changes_says_so() {
        assert_eq!(rows(&status(Vec::new()), &[]), [Row::Says("Nothing has changed since the last commit."), Row::Group(Group::History, 0)]);
        let unborn = GitStatus { unborn: true, ..status(Vec::new()) };
        assert_eq!(rows(&unborn, &[]), [Row::Says("There is no commit yet, and nothing to commit.")]);
    }

    #[test]
    fn the_mark_passes_over_what_cannot_have_it() {
        let rows = [Row::Says(""), Row::Group(Group::New, 2), Row::File(Group::New, 0), Row::Omitted(1), Row::Group(Group::History, 0)];
        assert_eq!(step(&rows, None, true), Some(1));
        assert_eq!((step(&rows, Some(2), true), step(&rows, Some(4), true)), (Some(4), Some(4)));
        assert_eq!((step(&rows, Some(4), false), step(&rows, Some(1), false)), (Some(2), Some(1)));
        assert_eq!((step(&[], Some(3), true), step(&rows[..1], Some(9), false)), (None, None));
    }

    fn commit(hash: &str, parents: &[&str]) -> Commit {
        Commit { hash: hash.into(), parents: parents.iter().map(|parent| (*parent).into()).collect(), ..Commit::default() }
    }

    #[test]
    fn the_history_is_that_of_the_branch_without_what_a_stash_is_made_of() {
        let stash = Commit { refs: vec!["refs/stash".into()], ..commit("s", &["b", "i", "u"]) };
        let head = Commit { is_head: true, ..commit("b", &["a"]) };
        let mut log = Log::default();
        log.add(0, vec![stash, commit("u", &[]), commit("i", &["b"]), commit("other", &["a"]), head, commit("a", &["root"])]);
        let names = |log: &Log, all| log.shown(all).map(|at| log.commits()[at].hash.clone()).collect::<Vec<_>>();
        assert_eq!(names(&log, false), ["b", "a"]);
        assert_eq!(names(&log, true), ["other", "b", "a"]);
        assert!(log.ended && log.next() == 6);
        log.add(6, vec![commit("root", &[])]);
        assert_eq!(names(&log, false), ["b", "a", "root"], "the branch goes on in the next part");
        log.add(6, vec![commit("late", &[])]);
        assert_eq!(names(&log, true).len(), 4, "an answer to an older question is left out");
    }

    #[test]
    fn a_file_is_found_again_after_others_came_before_it() {
        let before = status(vec![file("i.tsx", " ", "M"), file("z", " ", "M")]);
        let after = status(vec![file("README.md", " ", "M"), file("i.tsx", " ", "M"), file("z", "M", " ")]);
        assert_eq!((Group::Changes.find(&before, "i.tsx"), Group::Changes.find(&after, "i.tsx")), (Some(0), Some(1)));
        assert_eq!((Group::Changes.find(&after, "z"), Group::Staged.find(&after, "z")), (None, Some(2)), "it was staged meanwhile");
    }

    #[test]
    fn a_stash_is_known_again_by_what_is_below_it() {
        let stash = |at: usize, message: &str| Stash { name: format!("stash@{{{at}}}"), message: message.into() };
        let seen = [stash(0, "On main: old"), stash(1, "On main: older")];
        let old = ThisStash::of(&seen, 0).unwrap();
        let name = |list: &[Stash]| old.found_in(list).map(|found| found.name);
        assert_eq!(name(&seen).as_deref(), Some("stash@{0}"));
        assert_eq!(name(&[stash(0, "On main: new"), stash(1, "On main: old"), stash(2, "On main: older")]).as_deref(), Some("stash@{1}"));
        assert_eq!(name(&[stash(0, "On main: older")]), None, "it was dropped");
        assert_eq!(name(&[stash(0, "On main: new"), stash(1, "On main: older")]), None, "another one is in its place");
        assert_eq!(name(&[]), None);
    }

    #[test]
    fn the_history_goes_on_until_there_is_something_to_see() {
        let mut log = Log::default();
        assert!(log.wants(PAGE, 0, false, 0));
        log.add(0, (0..PAGE).map(|at| commit(&format!("other{at}"), &[])).collect());
        assert!(log.wants(PAGE, 0, false, 1), "all of them are of another branch");
        assert!(!log.wants(PAGE, 0, true, 1) && !log.wants(PAGE, 0, false, 10));
        log.add(PAGE, vec![Commit { is_head: true, ..commit("head", &[]) }]);
        assert!(!log.wants(PAGE, 0, false, 2) && !log.wants(1000, 0, false, 2), "there are no more");
    }

    #[test]
    fn a_rebase_does_not_ask_for_a_branch() {
        let detached = GitStatus { detached: true, ..status(Vec::new()) };
        assert!(stands(&detached).is_some_and(|words| words.starts_with("No branch")));
        assert_eq!(stands(&GitStatus { operation: "rebase".into(), ..detached }), None);
        assert!(stands(&GitStatus { unborn: true, ..status(vec![file("a", "?", "?")]) }).is_some_and(|words| words.starts_with("There is no commit")));
        assert_eq!((stands(&status(Vec::new())), stands(&GitStatus { unborn: true, ..status(Vec::new()) })), (None, None));
    }

    #[test]
    fn a_commit_is_offered_when_it_can_be_made() {
        assert_eq!(Offer::of(&status(vec![file("a", "M", " "), file("b", " ", "M")]), "x"), Offer::Staged);
        assert_eq!(Offer::of(&status(vec![file("b", "?", "?")]), "x"), Offer::All);
        assert!(matches!(Offer::of(&status(vec![file("b", "?", "?")]), " \n"), Offer::Not(_)));
        assert!(matches!(Offer::of(&status(Vec::new()), "x"), Offer::Not(_)));
        assert!(matches!(Offer::of(&status(vec![file("a", "M", " "), file("d", "U", "U")]), "x"), Offer::Not(_)));
    }

    #[test]
    fn a_stash_is_called_what_the_person_wrote() {
        let words = |message: &str| Stash { name: String::new(), message: message.into() }.words().to_owned();
        assert_eq!(words("On main: for later: more"), "for later: more");
        assert_eq!(words("WIP on main: 1a2b3c4 first"), "WIP on main: 1a2b3c4 first");
        assert_eq!(detached_at("HEAD (5ef2de60)"), "5ef2de60");
    }

    #[test]
    fn the_words_are_in_the_catalogs() {
        let strings = coy_i18n::Strings::new(coy_i18n::Locale::Ko);
        let groups = [Group::Conflicts, Group::Staged, Group::Changes, Group::New, Group::Stashes, Group::History].map(Group::label);
        let became = [Became::Modified, Became::Added, Became::Deleted, Became::Renamed, Became::Conflicted].map(Became::label);
        let ways = ["merge", "rebase", "cherry-pick", "revert", ""].map(under_way);
        let offers = ["Resolve conflicts before committing", "Write a message first.", "Nothing has changed since the last commit."];
        let says = [
            "There is no commit yet, and nothing to commit.",
            "No branch is checked out. Create a branch here to keep the commits you make.",
            "There is no commit yet. Make the first one.",
        ];
        let all = groups.iter().chain(&became).chain(&ways).chain(&offers).chain(&says);
        let english: Vec<_> = all.filter(|key| strings.t(key) == **key).collect();
        assert!(english.is_empty(), "{english:?}");
    }
}
