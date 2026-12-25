//! The rules of a task with a folder of its own, without a window: whether a project can give it one, what its branch is called, what it
//! would bring into the project, and what a question says before the folder is deleted.
//!
//! What the core does, tried against it on 2026-12-25:
//! - `dirty` of a folder in its list has the files in it that Git ignores, as long as no install makes them again. When a folder is
//!   deleted without force, it refuses for changed files and for commits, and not for those: it deletes them and says nothing.
//! - `unmerged` counts from the branch that the project was on when the task began. A task that went on with a branch that was there before
//!   has no such branch, and the count is 0 whatever is in it.
//! - A branch with commits that are nowhere else stays when its folder is deleted, also with force.

use std::collections::{HashMap, HashSet};

use coy_i18n::{Arg, Strings};
use mixdog_protocol::ThreadSummary;
use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;

use crate::workbench::changes_view::branches::as_name;
use crate::workbench::changes_view::model::{Commit, detached_at};
use crate::workbench::fs::GitStatus;

/// Where a task works that has a folder of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    /// The core's name of it.
    pub entry: String,
    pub folder: String,
    pub branch: Option<String>,
    /// The branch that the project was on when the task began.
    pub from: Option<String>,
    pub project: String,
}

impl Own {
    /// `None` for a session that works in its project's folder, or in none.
    pub fn of(session: &ThreadSummary) -> Option<Own> {
        let workspace = session.workspace.as_ref()?;
        let text = |key: &str| workspace[key].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
        Some(Own { entry: text("worktreeId")?, folder: text("cwd")?, branch: text("branch"), from: text("mergeTarget"), project: text("projectPath")? })
    }
}

/// The folder whose files a session works on.
pub fn works_in(session: &ThreadSummary) -> Option<String> {
    Own::of(session).map(|own| own.folder).or_else(|| session.project_path.clone())
}

/// Whether a task can have a folder of its own beside this project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Footing {
    /// Nobody has answered yet, or the answer did not come.
    Unknown,
    No(Why),
    Yes(Ground),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Network,
    NoGit,
    NoRepository,
    NoCommit,
}

/// What a new branch would begin at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ground {
    /// The branch that the project's folder is on; `Err` with the commit when it is on none.
    pub at: Result<String, String>,
    /// How many files are changed there and in no commit.
    pub changed: u64,
}

impl Footing {
    /// `git`: whether Git is installed. The core says of every folder that it is no repository when it is not.
    pub fn of(status: &GitStatus, git: bool, network: bool) -> Footing {
        match () {
            _ if network => Footing::No(Why::Network),
            _ if !git => Footing::No(Why::NoGit),
            _ if !status.repository => Footing::No(Why::NoRepository),
            _ if status.unborn => Footing::No(Why::NoCommit),
            _ => {
                let at = if status.detached { Err(detached_at(&status.branch).to_owned()) } else { Ok(status.branch.clone()) };
                Footing::Yes(Ground { at, changed: status.files.len() as u64 + status.untracked_omitted })
            }
        }
    }
}

impl Why {
    pub fn key(self) -> &'static str {
        match self {
            Why::Network => "This project is on a network drive. Only a project on this computer can have task folders.",
            Why::NoGit => "A task needs Git to work in a folder of its own. Install it on this computer, then try again.",
            Why::NoRepository => "A task needs a Git repository to work in a folder of its own. You can make one for this project under Changes.",
            Why::NoCommit => "This repository has no commit yet. Make the first one under Changes, then a task can work in a folder of its own.",
        }
    }

    /// It can be changed in the list of the changes.
    pub fn is_for_changes(self) -> bool {
        matches!(self, Why::NoRepository | Why::NoCommit)
    }
}

/// Whether a folder lies on another computer. `mounts` is what Linux says is mounted where (`/proc/mounts`).
pub fn is_far(folder: &str, windows: bool, mounts: &str) -> bool {
    if windows {
        return folder.starts_with(r"\\") && !folder.starts_with(r"\\?\") || folder.starts_with("//");
    }
    const FAR: [&str; 10] = ["nfs", "nfs4", "cifs", "smb3", "smbfs", "afs", "ceph", "9p", "fuse.sshfs", "fuse.davfs"];
    let within = |place: &str| place == "/" || folder.strip_prefix(place).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    let mounted = mounts.lines().filter_map(|line| {
        let mut fields = line.split(' ').skip(1);
        // A space in a name is written as its number.
        Some((fields.next()?.replace(r"\040", " "), fields.next()?))
    });
    mounted.filter(|(place, _)| within(place)).max_by_key(|(place, _)| place.len()).is_some_and(|(_, kind)| FAR.contains(&kind))
}

/// How a new task is to have its own folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    /// The name that the person gave to the branch. Without one it is made of the message.
    pub name: Option<String>,
    /// What is changed in the project and in no commit moves along.
    pub carry: bool,
    /// Nobody has asked for it for this task: where it cannot be, the task works in the project's folder.
    pub by_itself: bool,
    /// It goes on with this branch, in the folder that has it.
    pub branch: Option<String>,
    /// The person knows that the folder takes much room.
    pub large: bool,
}

/// How long a name that is proposed gets, in characters.
const LONGEST: usize = 32;
/// The core makes no longer one of its own.
const LONGEST_PLAIN: usize = 40;

/// Puts words together to a name as long as they fit; a first word that does not is cut.
fn joined(words: impl Iterator<Item = String>, longest: usize) -> String {
    let mut name = String::new();
    for word in words {
        let longer = if name.is_empty() { word } else { format!("{name}-{word}") };
        if longer.chars().count() > longest {
            if name.is_empty() {
                name = longer.chars().take(longest).collect();
            }
            break;
        }
        name = longer;
    }
    if name.is_empty() { "task".to_owned() } else { name }
}

/// The name as the core gives it when changes move along. It takes no other: small English letters, digits and hyphens.
pub fn plain(name: &str, prefix: &str) -> String {
    let own = name.strip_prefix(prefix).unwrap_or(name);
    let letters = own.nfkd().filter(|sign| !('\u{300}'..='\u{36f}').contains(sign)).flat_map(char::to_lowercase);
    let letters: String = letters.map(|sign| if sign.is_ascii_alphanumeric() { sign } else { ' ' }).collect();
    joined(letters.split_whitespace().map(str::to_owned), LONGEST_PLAIN)
}

/// Two branches cannot be there at once when one is the folder of the other, and Windows and macOS do not tell capitals from small letters.
pub fn is_taken(name: &str, branches: &[String]) -> bool {
    let name = name.to_lowercase();
    let within = |one: &str, other: &str| one.strip_prefix(other).is_some_and(|rest| rest.starts_with('/'));
    branches.iter().map(|branch| branch.to_lowercase()).any(|branch| branch == name || within(&branch, &name) || within(&name, &branch))
}

/// The name for the branch of a task that begins with this message: its first words behind the prefix that the person has set, and a number
/// where there is one like it.
pub fn proposed(message: &str, prefix: &str, branches: &[String], carry: bool) -> String {
    let line = message.lines().find(|line| line.chars().any(char::is_alphanumeric)).unwrap_or_default();
    let words = line.split(|sign: char| !sign.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase);
    let words = joined(words, LONGEST);
    let words = if carry { plain(&words, "") } else { as_name(&words).unwrap_or_else(|| "task".to_owned()) };
    let numbered = (2..).map(|number| format!("{prefix}{words}-{number}"));
    let mut names = std::iter::once(format!("{prefix}{words}")).chain(numbered);
    names.find(|name| !is_taken(name, branches)).unwrap_or_default()
}

/// The commits of the current branch that `target` does not have, the newest first, and whether these are all. `commits` is a part of the
/// history of all branches, in which a commit comes before those that it was made on.
pub fn brought<'a>(commits: &'a [Commit], target: &str) -> (Vec<&'a Commit>, bool) {
    let known: HashMap<&str, &Commit> = commits.iter().map(|commit| (commit.hash.as_str(), commit)).collect();
    // What leads to a commit, and where that goes on in what was not read.
    let line = |from: Option<&'a Commit>| {
        let (mut seen, mut beyond) = (HashSet::new(), HashSet::new());
        let mut next: Vec<&'a str> = from.map(|commit| commit.hash.as_str()).into_iter().collect();
        while let Some(hash) = next.pop() {
            match known.get(hash) {
                Some(commit) if seen.insert(hash) => next.extend(commit.parents.iter().map(String::as_str)),
                Some(_) => {}
                None => drop(beyond.insert(hash)),
            }
        }
        (seen, beyond)
    };
    let head = commits.iter().find(|commit| commit.is_head);
    let there = commits.iter().find(|commit| commit.refs.iter().any(|name| name == target || name.strip_prefix("refs/heads/") == Some(target)));
    let ((own, own_beyond), (others, others_beyond)) = (line(head), line(there));
    let missing = commits.iter().filter(|commit| own.contains(commit.hash.as_str()) && !others.contains(commit.hash.as_str())).collect();
    (missing, head.is_some() && there.is_some() && own_beyond.is_subset(&others_beyond))
}

/// A folder in the core's list of them (`project/listWorktrees`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Row {
    pub id: String,
    pub project_path: String,
    pub path: String,
    pub branch: Option<String>,
    pub state: String,
    pub merge_target: Option<String>,
    pub owner_session_id: Option<String>,
    /// Its session is still there.
    pub retained: bool,
    /// The sessions that came to it later.
    pub shared_session_ids: Vec<String>,
    pub owner_archived: Option<bool>,
    pub owner_title: Option<String>,
    /// Changed files, and those that Git ignores. `None` when Git could not say it.
    pub dirty: Option<u64>,
    pub ignored: Option<u64>,
    pub unmerged: Option<u64>,
    /// `None` when the folder is not there.
    pub size_bytes: Option<u64>,
    pub size_complete: bool,
}

impl Row {
    /// The sessions that work in it: the one that it was made for, as long as that is there, and those that came later.
    pub fn sessions(&self) -> impl Iterator<Item = &String> {
        self.owner_session_id.iter().filter(|_| self.retained).chain(&self.shared_session_ids)
    }
}

/// The first lines of the commits that only the current place of the folder leads to: no branch, no tag and no other name does. While a
/// branch is checked out there are none. `None` when that place is not among the commits that were read.
pub fn on_no_branch(commits: &[Commit]) -> Option<Vec<String>> {
    commits.iter().find(|commit| commit.is_head)?;
    let known: HashMap<&str, &Commit> = commits.iter().map(|commit| (commit.hash.as_str(), commit)).collect();
    let from = |starts: Vec<&str>| {
        let (mut seen, mut next) = (HashSet::new(), starts);
        while let Some(hash) = next.pop() {
            if seen.insert(hash.to_owned()) {
                next.extend(known.get(hash).into_iter().flat_map(|commit| commit.parents.iter().map(String::as_str)));
            }
        }
        seen
    };
    let named = from(commits.iter().filter(|commit| commit.refs.iter().any(|name| name != "HEAD")).map(|commit| commit.hash.as_str()).collect());
    let own = from(commits.iter().filter(|commit| commit.is_head).map(|commit| commit.hash.as_str()).collect());
    Some(commits.iter().filter(|commit| own.contains(&commit.hash) && !named.contains(&commit.hash)).map(|commit| commit.subject.clone()).collect())
}

/// Names, and how many there are beside them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub names: Vec<String>,
    pub more: u64,
}

impl Names {
    /// The first of them, where `count` says how many there are.
    fn first(names: impl Iterator<Item = String>, count: u64) -> Names {
        const NAMED: usize = 8;
        let names: Vec<String> = names.take(NAMED.min(usize::try_from(count).unwrap_or(NAMED))).collect();
        Names { more: count.saturating_sub(names.len() as u64), names }
    }

    pub fn count(&self) -> u64 {
        self.names.len() as u64 + self.more
    }
}

/// What a folder has that the project does not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holds {
    /// It is not there any more.
    Gone,
    /// Git could not say it.
    Unknown,
    /// The core began to delete it, or to make it, and did not come to the end.
    Unfinished,
    These {
        files: Names,
        ignored: Names,
        commits: Commits,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Commits {
    None,
    NotIn {
        target: String,
        count: u64,
    },
    /// The task went on with a branch that was there before, and nobody counts what is in it.
    OfBranch,
    /// The folder is on no branch, and nothing else leads to these.
    Nowhere(Names),
}

impl Holds {
    /// `changed` and `ignored` are the names of the files as far as they are known. How many there are, the core says.
    pub fn of(row: &Row, changed: impl IntoIterator<Item = String>, ignored: impl IntoIterator<Item = String>) -> Holds {
        if row.state != "ready" {
            return Holds::Unfinished;
        }
        if row.size_bytes.is_none() {
            return Holds::Gone;
        }
        let (Some(dirty), Some(unknown), Some(unmerged)) = (row.dirty, row.ignored, row.unmerged) else { return Holds::Unknown };
        let commits = match &row.merge_target {
            None => Commits::OfBranch,
            Some(_) if unmerged == 0 => Commits::None,
            Some(target) => Commits::NotIn { target: target.clone(), count: unmerged },
        };
        Holds::These { files: Names::first(changed.into_iter(), dirty.saturating_sub(unknown)), ignored: Names::first(ignored.into_iter(), unknown), commits }
    }

    /// What was found out about a folder that is on no branch: these commits go with it.
    pub fn with_commits_nowhere(self, subjects: Vec<String>) -> Holds {
        match self {
            // Another branch has them, which need not be the one that the core has written down.
            Holds::These { files, ignored, .. } if subjects.is_empty() => Holds::These { files, ignored, commits: Commits::OfBranch },
            Holds::These { files, ignored, .. } => {
                let count = subjects.len() as u64;
                Holds::These { files, ignored, commits: Commits::Nowhere(Names::first(subjects.into_iter(), count)) }
            }
            other => other,
        }
    }

    /// Something would be lost with it that is nowhere else.
    pub fn loses(&self) -> bool {
        self.loses_files() || matches!(self, Holds::These { commits: Commits::Nowhere(_), .. })
    }

    pub fn loses_files(&self) -> bool {
        match self {
            Holds::These { files, ignored, .. } => files.count() + ignored.count() > 0,
            Holds::Unknown => true,
            Holds::Gone | Holds::Unfinished => false,
        }
    }

    /// All that is in it is in the project, too, so nobody has to be asked.
    pub fn is_done_with(&self) -> bool {
        matches!(self, Holds::Gone) || !self.loses() && matches!(self, Holds::These { commits: Commits::None, .. })
    }

    /// The core refuses for these unless it is told that they were seen.
    pub fn needs_force(&self) -> bool {
        self.loses() || matches!(self, Holds::Gone | Holds::These { commits: Commits::NotIn { .. }, .. })
    }

    /// What is told before the folder is deleted: each a sentence, with the files that it is about.
    pub fn told(&self, branch: Option<&str>, strings: &Strings) -> Vec<(String, Names)> {
        let branch = branch.unwrap_or_default();
        let named = |key: &str| (strings.t_with(key, &[("branch", Arg::Str(branch))]), Names::default());
        match self {
            Holds::Gone => vec![named("The folder is not there any more, so only its entry goes. The branch {{branch}} stays.")],
            Holds::Unknown => vec![named("Git cannot say what is in this folder. Open it and look before you delete it: all that is in it is lost.")],
            Holds::Unfinished => vec![named("This folder was deleted only in part. The rest of it goes now.")],
            Holds::These { files, ignored, commits } => {
                let nowhere = match commits {
                    Commits::Nowhere(names) => names.clone(),
                    _ => Names::default(),
                };
                let lost = |key: &str, names: &Names| (names.count() > 0).then(|| (strings.t(key).into_owned(), names.clone()));
                let commits = match commits {
                    Commits::None | Commits::Nowhere(_) => None,
                    Commits::NotIn { target, count } => {
                        let args = [("target", Arg::Str(target)), ("count", Arg::Int(*count as i64)), ("branch", Arg::Str(branch))];
                        Some((strings.t_with("Commits that are not in {{target}}: {{count}}. They stay on the branch {{branch}}.", &args), Names::default()))
                    }
                    Commits::OfBranch => Some(named("The branch {{branch}} stays, with its commits.")),
                };
                let lost = [
                    lost("These commits are on no branch and are lost:", &nowhere),
                    lost("These files are in no commit and are lost:", files),
                    lost("Git ignores these files, and they are lost:", ignored),
                ];
                let told: Vec<_> = lost.into_iter().chain([commits]).flatten().collect();
                if told.is_empty() { vec![named("Nothing is lost. All that was done in this folder is in the project.")] } else { told }
            }
        }
    }

    /// The same in the few words of a list.
    pub fn short(&self, strings: &Strings) -> String {
        let count = |key: &str, count: u64| (count > 0).then(|| strings.t_with(key, &[("count", Arg::Int(count as i64))]));
        match self {
            Holds::Gone => strings.t("Folder unavailable").into_owned(),
            Holds::Unknown => strings.t("Git cannot say what is in it").into_owned(),
            Holds::Unfinished => strings.t("Deleted only in part").into_owned(),
            Holds::These { files, ignored, commits } => {
                let commits = match commits {
                    Commits::NotIn { target, count } => {
                        Some(strings.t_with("Commits not in {{target}}: {{count}}", &[("target", Arg::Str(target)), ("count", Arg::Int(*count as i64))]))
                    }
                    _ => None,
                };
                let files = [count("Uncommitted files: {{count}}", files.count()), count("Files that Git ignores: {{count}}", ignored.count())];
                let parts: Vec<String> = [commits].into_iter().chain(files).flatten().collect();
                match self {
                    _ if !parts.is_empty() => parts.join(" \u{b7} "),
                    Holds::These { commits: Commits::OfBranch, .. } => strings.t("No uncommitted files").into_owned(),
                    _ => strings.t("All of it is in the project").into_owned(),
                }
            }
        }
    }
}

/// Folders that an install or a build fills, which the core does not count among the files that are lost.
const MADE_AGAIN: [&str; 7] = ["node_modules", "target", ".venv", "venv", "__pycache__", ".coy", ".git"];

/// Whether an ignored name right in the folder is worth telling.
pub fn is_worth_telling(name: &str) -> bool {
    !MADE_AGAIN.contains(&name)
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::{Value, json};

    use super::*;
    use crate::strings::tests::untranslated;

    fn status(more: Value) -> GitStatus {
        let mut value = json!({ "repository": true, "root": "/w/demo", "branch": "main", "files": [] });
        for (key, field) in more.as_object().into_iter().flatten() {
            value[key] = field.clone();
        }
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_folder_knows_every_session_that_works_in_it() {
        let row = |retained: bool, shared: &[&str]| -> Row {
            serde_json::from_value(json!({ "id": "fix", "ownerSessionId": "first", "retained": retained, "sharedSessionIds": shared })).unwrap()
        };
        let sessions = |row: Row| row.sessions().cloned().collect::<Vec<_>>();
        assert_eq!(sessions(row(true, &[])), ["first"]);
        assert_eq!(sessions(row(false, &["second"])), ["second"], "the first was deleted, and another task went on there");
        assert_eq!(sessions(row(true, &["second"])), ["first", "second"]);
        assert!(sessions(row(false, &[])).is_empty());
    }

    #[test]
    fn a_session_has_a_folder_of_its_own_when_the_core_gave_it_one() {
        let session = |workspace: Value| -> ThreadSummary {
            let value = json!({ "id": "t", "title": "t", "preview": "", "updatedAt": 1, "messageCount": 0, "cwd": "/data/w/fix", "classification": "project",
                "projectPath": "/w/demo", "workspace": workspace });
            serde_json::from_value(value).unwrap()
        };
        let own = json!({ "projectPath": "/w/demo", "cwd": "/data/w/fix", "worktreeId": "fix", "branch": "fix", "mergeTarget": "main", "revision": 1 });
        let found = Own::of(&session(own.clone())).unwrap();
        assert_eq!((found.folder.as_str(), found.branch.as_deref(), found.from.as_deref()), ("/data/w/fix", Some("fix"), Some("main")));
        assert_eq!(works_in(&session(own)).as_deref(), Some("/data/w/fix"));
        // One that went back into the project's folder, and one whose workspace the core did not say.
        let back = session(json!({ "projectPath": "/w/demo", "cwd": "/w/demo", "worktreeId": null, "branch": "main" }));
        assert_eq!((Own::of(&back), works_in(&back).as_deref()), (None, Some("/w/demo")));
        assert_eq!(Own::of(&session(Value::Null)), None);
    }

    #[test]
    fn the_choice_is_offered_where_a_branch_can_begin_and_else_says_why_not() {
        let file = json!({ "path": "a.rs", "index": " ", "worktree": "M" });
        let ready = status(json!({ "files": [file, file], "untrackedOmitted": 3 }));
        assert_eq!(Footing::of(&ready, true, false), Footing::Yes(Ground { at: Ok("main".into()), changed: 5 }));
        let detached = status(json!({ "branch": "HEAD (6d375edd)", "detached": true }));
        assert_eq!(Footing::of(&detached, true, false), Footing::Yes(Ground { at: Err("6d375edd".into()), changed: 0 }));
        let none = GitStatus::default();
        assert_eq!(Footing::of(&none, true, false), Footing::No(Why::NoRepository));
        assert_eq!(Footing::of(&none, false, false), Footing::No(Why::NoGit), "without Git no folder is a repository");
        assert_eq!(Footing::of(&status(json!({ "unborn": true })), true, false), Footing::No(Why::NoCommit));
        assert_eq!(Footing::of(&ready, true, true), Footing::No(Why::Network));
        assert_eq!([Why::Network, Why::NoGit, Why::NoRepository, Why::NoCommit].map(Why::is_for_changes), [false, false, true, true]);
    }

    #[test]
    fn a_folder_on_another_computer_is_known_by_what_is_mounted_there() {
        let mounts = "/dev/sda1 / ext4 rw 0 0\nnas:/w /mnt/work nfs4 rw 0 0\n//nas/x /mnt/my\\040disk cifs rw 0 0\n/dev/sdb /mnt/work/local ext4 rw 0 0\n";
        let far = |folder| is_far(folder, false, mounts);
        assert!(far("/mnt/work/demo") && far("/mnt/work") && far("/mnt/my disk/demo"));
        assert!(!far("/home/me/demo") && !far("/mnt/work2") && !far("/mnt/work/local/demo"), "the nearest one counts");
        assert!(!is_far("/w", false, ""), "nothing is known");
        assert!(is_far(r"\\nas\work\demo", true, "") && is_far("//nas/work", true, ""));
        assert!(!is_far(r"C:\work", true, "") && !is_far(r"\\?\C:\work", true, ""));
    }

    #[test]
    fn a_branch_is_called_as_the_task_begins() {
        let named = |message: &str| proposed(message, "", &[], false);
        assert_eq!(named("Fix the login bug!"), "fix-the-login-bug");
        assert_eq!(named("\n  설정 화면에 글꼴 크기를 추가해 주세요\n자세한 내용은"), "설정-화면에-글꼴-크기를-추가해-주세요");
        assert_eq!(named("Fix the sign-in page so that it remembers people"), "fix-the-sign-in-page-so-that-it");
        assert_eq!(named(&"가".repeat(50)).chars().count(), LONGEST);
        assert_eq!(["", "...", "?!\n"].map(named), ["task", "task", "task"]);
        assert_eq!(proposed("설정 화면", "coy/", &[], false), "coy/설정-화면");
        assert_eq!(proposed("설정 화면 font", "coy/", &[], true), "coy/font", "what the core makes of it when changes move along");
    }

    #[test]
    fn a_name_that_is_taken_gets_a_number() {
        let branches = ["main", "Fix", "fix-2", "feature/x"].map(str::to_owned);
        assert_eq!(proposed("fix", "", &branches, false), "fix-3");
        assert_eq!(proposed("feature", "", &branches, false), "feature-2", "a branch cannot be the folder of another one");
        assert!(is_taken("feature/x/y", &branches) && !is_taken("feature/y", &branches) && !is_taken("features", &branches));
    }

    #[test]
    fn a_name_is_made_plain_as_the_core_makes_it() {
        assert_eq!(plain("Résumé  Déjà-vu: 42 things", ""), "resume-deja-vu-42-things");
        assert_eq!([plain("fix_login.page", ""), plain("설정", ""), plain("coy/Fix", "coy/")], ["fix-login-page", "task", "fix"]);
        assert_eq!(plain(&"z".repeat(60), ""), "z".repeat(40));
        assert_eq!(plain("fix-login", ""), "fix-login", "what is plain stays");
    }

    fn commit(hash: &str, parents: &[&str], refs: &[&str]) -> Commit {
        let (parents, refs) = (parents.iter().map(|it| (*it).to_owned()).collect(), refs.iter().map(|it| (*it).to_owned()).collect());
        Commit { hash: hash.into(), subject: hash.into(), is_head: refs == ["own".to_owned()], parents, refs, ..Commit::default() }
    }

    #[test]
    fn a_task_brings_the_commits_that_the_other_branch_does_not_have() {
        let names = |commits: &[Commit]| {
            let (missing, all) = brought(commits, "main");
            (missing.iter().map(|commit| commit.hash.clone()).collect::<Vec<_>>(), all)
        };
        // Another branch was taken over into main after this one began.
        let log = [
            commit("own2", &["own1"], &["own"]),
            commit("own1", &["base"], &[]),
            commit("merge", &["base", "other"], &["main"]),
            commit("other", &["base"], &["other"]),
            commit("base", &[], &[]),
        ];
        assert_eq!(names(&log), (vec!["own2".into(), "own1".into()], true));
        assert_eq!(names(&log[..4]), (vec!["own2".into(), "own1".into()], true), "both go on at the same commit, which was not read");
        assert_eq!(names(&log[..2]), (vec!["own2".into(), "own1".into()], false), "nobody has seen the other branch");
        // main was brought into this one.
        let log = [commit("mine", &["own1", "new"], &["own"]), commit("new", &["base"], &["main"]), commit("own1", &["base"], &[]), commit("base", &[], &[])];
        assert_eq!(names(&log), (vec!["mine".into(), "own1".into()], true));
        // All of it is there already.
        let log = [commit("merge", &["base", "tip"], &["main"]), commit("tip", &["base"], &["own"]), commit("base", &[], &[])];
        assert_eq!(names(&log), (vec![], true));
        assert_eq!(names(&[]), (vec![], false));
    }

    fn row(dirty: u64, ignored: u64, unmerged: u64) -> Row {
        let counts = json!({ "dirty": dirty, "ignored": ignored, "unmerged": unmerged, "sizeBytes": 10, "sizeComplete": true });
        let mut value = json!({ "id": "fix", "path": "/data/w/fix", "branch": "fix", "state": "ready", "mergeTarget": "main", "retained": true });
        value.as_object_mut().unwrap().extend(counts.as_object().unwrap().clone());
        serde_json::from_value(value).unwrap()
    }

    /// What the question says, a line for each sentence with its files behind it.
    fn said(holds: &Holds) -> Vec<String> {
        let told = holds.told(Some("fix"), &Strings::new(Locale::En));
        told.into_iter().map(|(line, names)| if names.count() == 0 { line } else { format!("{line} {} +{}", names.names.join(", "), names.more) }).collect()
    }

    fn holds(row: &Row, changed: &[&str], ignored: &[&str]) -> Holds {
        Holds::of(row, changed.iter().map(|it| (*it).to_owned()), ignored.iter().map(|it| (*it).to_owned()))
    }

    #[test]
    fn a_question_names_all_that_is_lost_and_what_stays() {
        let nothing = holds(&row(0, 0, 0), &[], &[]);
        assert_eq!(said(&nothing), ["Nothing is lost. All that was done in this folder is in the project."]);
        assert!(nothing.is_done_with() && !nothing.loses() && !nothing.needs_force());

        let commits = holds(&row(0, 0, 2), &[], &[]);
        assert_eq!(said(&commits), ["Commits that are not in main: 2. They stay on the branch fix."]);
        assert!(!commits.is_done_with() && !commits.loses() && commits.needs_force());

        // The core's count of changed files has the ignored ones in it.
        let all = holds(&row(5, 2, 1), &["a.rs", "b.rs"], &[".env.local"]);
        let lines = [
            "These files are in no commit and are lost: a.rs, b.rs +1",
            "Git ignores these files, and they are lost: .env.local +1",
            "Commits that are not in main: 1. They stay on the branch fix.",
        ];
        assert_eq!(said(&all), lines);
        assert!(all.loses() && all.needs_force() && !all.is_done_with());

        let ignored = holds(&row(1, 1, 0), &[], &[".env.local"]);
        assert_eq!(said(&ignored), ["Git ignores these files, and they are lost: .env.local +0"]);
        assert!(ignored.loses() && !ignored.is_done_with(), "the core would delete it without a word");
    }

    #[test]
    fn commits_that_only_a_folder_without_a_branch_leads_to_are_lost_with_it() {
        let commit = |hash: &str, parents: &[&str], refs: &[&str]| Commit { is_head: refs.contains(&"HEAD"), ..commit(hash, parents, refs) };
        let first = commit("a", &[], &["main"]);
        let kept = commit("b", &["a"], &["v1", "fix"]);
        let lost = [commit("d", &["c"], &["HEAD"]), commit("c", &["b"], &[]), kept.clone(), first.clone()];
        assert_eq!(on_no_branch(&lost).unwrap(), ["d", "c"]);
        assert!(on_no_branch(&[commit("b", &["a"], &["HEAD", "fix"]), first.clone()]).unwrap().is_empty(), "the branch leads to it");
        assert!(on_no_branch(&[commit("e", &["b"], &["later"]), commit("b", &["a"], &["HEAD"]), first]).unwrap().is_empty(), "a later commit does");
        assert_eq!(on_no_branch(&[kept]), None, "the place of the folder was not read, so nobody knows");

        let row = |unmerged: u64| Row {
            state: "ready".into(),
            size_bytes: Some(1),
            dirty: Some(0),
            ignored: Some(0),
            unmerged: Some(unmerged),
            merge_target: Some("main".into()),
            ..Row::default()
        };
        let holds = Holds::of(&row(2), [], []).with_commits_nowhere(on_no_branch(&lost).unwrap());
        assert!(holds.loses() && holds.needs_force() && !holds.is_done_with());
        let told = holds.told(Some("fix"), &Strings::new(Locale::En));
        assert_eq!(told.len(), 1, "nothing says that they stay: {told:?}");
        assert_eq!((told[0].0.as_str(), told[0].1.names.as_slice()), ("These commits are on no branch and are lost:", &["d".to_owned(), "c".to_owned()][..]));
        let elsewhere = Holds::of(&row(2), [], []).with_commits_nowhere(Vec::new());
        assert!(!elsewhere.loses() && !elsewhere.is_done_with());
    }

    #[test]
    fn what_nobody_can_count_is_not_called_nothing() {
        // A branch that was there before the task: the core says 0 commits, whatever is in it.
        let before = holds(&Row { merge_target: None, ..row(0, 0, 0) }, &[], &[]);
        assert_eq!(said(&before), ["The branch fix stays, with its commits."]);
        assert!(!before.is_done_with() && !before.loses());
        let unread = holds(&Row { dirty: None, ignored: None, unmerged: None, ..row(0, 0, 0) }, &[], &[]);
        assert_eq!(said(&unread), ["Git cannot say what is in this folder. Open it and look before you delete it: all that is in it is lost."]);
        assert!(unread.loses() && !unread.is_done_with());
        let gone = holds(&Row { size_bytes: None, ..row(0, 0, 3) }, &[], &[]);
        assert_eq!(said(&gone), ["The folder is not there any more, so only its entry goes. The branch fix stays."]);
        assert!(!gone.loses() && gone.needs_force());
        let partly = holds(&Row { state: "deleting".into(), ..row(0, 0, 0) }, &[], &[]);
        assert_eq!(said(&partly), ["This folder was deleted only in part. The rest of it goes now."]);
    }

    #[test]
    fn a_list_says_it_in_a_few_words() {
        let strings = Strings::new(Locale::En);
        let short = |row: &Row| holds(row, &[], &[]).short(&strings);
        assert_eq!(short(&row(0, 0, 0)), "All of it is in the project");
        assert_eq!(short(&row(3, 1, 2)), "Commits not in main: 2 · Uncommitted files: 2 · Files that Git ignores: 1");
        assert_eq!(short(&Row { merge_target: None, ..row(0, 0, 0) }), "No uncommitted files");
        assert_eq!(short(&Row { dirty: None, ..row(0, 0, 0) }), "Git cannot say what is in it");
    }

    #[test]
    fn eight_files_are_named_and_the_others_counted() {
        let names: Vec<String> = (0..12).map(|at| format!("{at}.rs")).collect();
        let Holds::These { files, .. } = Holds::of(&row(12, 0, 0), names, []) else { panic!() };
        assert_eq!((files.names.len(), files.more, files.count()), (8, 4, 12));
        // Those that the project gave along, and that are the same there, are in the list and not in the count.
        let Holds::These { ignored, .. } = Holds::of(&row(1, 1, 0), [], [".env".to_owned(), "keys".to_owned()]) else { panic!() };
        assert_eq!((ignored.names.len(), ignored.more), (1, 0));
    }

    #[test]
    fn the_words_are_in_the_catalogs() {
        let keys = [
            "The folder is not there any more, so only its entry goes. The branch {{branch}} stays.",
            "Git cannot say what is in this folder. Open it and look before you delete it: all that is in it is lost.",
            "This folder was deleted only in part. The rest of it goes now.",
            "Nothing is lost. All that was done in this folder is in the project.",
            "The branch {{branch}} stays, with its commits.",
            "These commits are on no branch and are lost:",
            "These files are in no commit and are lost:",
            "Git ignores these files, and they are lost:",
            "Uncommitted files: {{count}}",
            "Files that Git ignores: {{count}}",
        ];
        let why = [Why::Network, Why::NoGit, Why::NoRepository, Why::NoCommit].map(Why::key);
        let missing = untranslated(keys.into_iter().chain(why));
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
