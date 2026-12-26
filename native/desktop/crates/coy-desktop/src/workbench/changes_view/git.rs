//! What the changes and the diffs do with Git: each act as the calls of the core that it takes, and each refusal as a kind that has words of
//! its own or is told in Git's. What the core does, tried against it on 2026-12-23:
//! - A path is a pattern to Git, so `[id].ts` would also hit `i.ts`; `:(literal)` before it says that it is none. A list has 500 paths at most.
//!   `git/applyPatch` knows no such word: there the signs of a pattern are escaped, or it leaves the file out and says nothing.
//! - `git/revertFile` deletes a new file for good. New files go to the bin of the system instead (`projectFs/trash`).
//! - The core switches a branch only in a project that it has a record of, which `project/create` makes for the folder of a session. With it
//!   comes a file in the folder (`.coy/project.id`), by which the core knows the project again (`is_marker`). Git sees a new file in it. It is
//!   kept out of a commit of everything, and stashed with the rest, so the core is asked to write it again after that.

use std::collections::HashSet;
use std::sync::Arc;

use coy_i18n::Arg;
use gpui_kit::{App, SharedString};
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, engine::Client};
use serde_json::{Value, json};

use super::super::folder::{FilePath, Folder};
use super::super::fs::{GitFile, GitStatus, Trouble, is_marker};
use super::model::{Group, Stash, ThisStash};
use super::staged::Staged;
use crate::connection::Core;
use crate::strings::{t, t_with};

/// How many paths the core takes at once.
const PATHS: usize = 500;

/// The path that Git takes for this file and for no other.
pub fn literal(path: &str) -> String {
    format!(":(literal){path}")
}

/// The pattern that fits this path and no other, for the call that has no other way to say it.
pub fn pattern(path: &str) -> String {
    path.chars().flat_map(|sign| "*?[\\".contains(sign).then_some('\\').into_iter().chain([sign])).collect()
}

/// Which files an act is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Which {
    All,
    /// By the names that Git has for them, from the root of the repository on.
    These(Vec<String>),
}

impl Which {
    /// What is staged of these files.
    pub fn staged<'a>(files: impl IntoIterator<Item = &'a GitFile>) -> Which {
        Which::These(names(files, |file| file.index == "R"))
    }

    /// What is not staged of these files. When the rename of one is staged, Git knows no file of the old name there any more, and refuses
    /// a whole list for one name that it does not know.
    pub fn unstaged<'a>(files: impl IntoIterator<Item = &'a GitFile>) -> Which {
        Which::These(names(files, |file| file.worktree == "R"))
    }

    pub(super) fn lists(&self) -> Vec<Value> {
        match self {
            Which::All => vec![json!(["."])],
            Which::These(paths) => paths.chunks(PATHS).map(|paths| paths.iter().map(|path| literal(path)).collect()).collect(),
        }
    }
}

/// The names of these files. A rename is one thing to a person and two files to Git, where that is what happened.
pub fn names<'a>(files: impl IntoIterator<Item = &'a GitFile>, renamed: impl Fn(&GitFile) -> bool) -> Vec<String> {
    files.into_iter().flat_map(|file| std::iter::once(&file.path).chain(file.old_path.as_ref().filter(|_| renamed(file)))).cloned().collect()
}

/// Something that is done to the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Stage(Which),
    Unstage(Which),
    /// Takes back what is not staged of files that Git follows, and puts new ones into the bin.
    Discard {
        followed: Vec<String>,
        /// These were all that had changed when the person was asked. One call does for all of them, as long as there are no others.
        whole: bool,
        new: Vec<FilePath>,
    },
    Commit {
        message: String,
        /// Everything is staged first.
        all: bool,
        push: bool,
    },
    /// Puts what is staged into the last commit, which gets this message unless it is empty.
    Amend(String),
    Fetch,
    Pull,
    Push,
    /// Pull, then push.
    Sync,
    Continue,
    Abort,
    /// Makes a repository of the folder.
    Init,
    Stash(String),
    StashApply(ThisStash),
    StashDrop(ThisStash),
    Switch {
        branch: String,
        remote: bool,
        /// Puts what is changed into the stash first.
        stash: bool,
    },
    NewBranch {
        name: String,
        /// The commit that it begins at; the current one when there is none.
        at: Option<String>,
        /// Takes along what is changed.
        carry: bool,
    },
    RenameBranch {
        from: String,
        to: String,
    },
    DeleteBranch {
        branch: String,
        /// Also one with commits that are in no other branch.
        force: bool,
    },
    Revert(String),
    CherryPick(String),
    /// Has Git overlook a new file from now on.
    Ignore(String),
    /// Stages a part of a file, or takes it out of what is staged.
    Hunk {
        path: String,
        patch: String,
        unstage: bool,
    },
}

/// One call of an act.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    method: &'static str,
    params: Value,
    /// The folder is named as a project is, not as Git's calls name it.
    project: bool,
}

impl Act {
    /// It cannot be taken back.
    pub fn loses(&self) -> bool {
        matches!(self, Act::Abort | Act::StashDrop(_) | Act::DeleteBranch { .. })
    }

    /// What is said while it is done.
    pub fn doing(&self) -> &'static str {
        match self {
            Act::Commit { .. } | Act::Amend(_) => "Committing…",
            Act::Fetch => "Fetching…",
            Act::Pull => "Pulling…",
            Act::Push => "Pushing…",
            Act::Sync => "Pulling and pushing…",
            Act::Switch { .. } | Act::NewBranch { .. } => "Switching the branch…",
            _ => "Working…",
        }
    }

    /// It talks to another computer, so it can take long.
    pub fn is_far(&self) -> bool {
        matches!(self, Act::Fetch | Act::Pull | Act::Push | Act::Sync | Act::Commit { push: true, .. })
    }

    /// The calls in their order. The first that fails ends it.
    fn steps(&self, folder: &Folder) -> Vec<Step> {
        let call = |method, params| Step { method, params, project: false };
        let one = |method, params| vec![call(method, params)];
        let switch = |input| Step { method: "project/selectProjectBranch", params: input, project: true };
        match self {
            Act::Stage(which) => which.lists().into_iter().map(|paths| call("git/stage", json!({ "paths": paths }))).collect(),
            Act::Unstage(which) => which.lists().into_iter().map(|paths| call("git/unstage", json!({ "paths": paths }))).collect(),
            Act::Discard { followed, whole, new } => {
                let back = |path: String| call("git/revertFile", json!({ "path": path, "untracked": false, "mode": "worktree" }));
                let back: Vec<_> = if *whole { vec![back(".".to_owned())] } else { followed.iter().map(|path| back(literal(path))).collect() };
                let trash = |path: &FilePath| {
                    let (root, rel) = match path.is_elsewhere() {
                        true => (if path.parent().is_empty() { "/" } else { path.parent() }, path.name()),
                        false => (folder.path(), path.as_str()),
                    };
                    call("projectFs/trash", json!({ "root": root, "rel": rel }))
                };
                back.into_iter().chain(new.iter().map(trash)).collect()
            }
            Act::Commit { message, all, push } => {
                let stage = all.then(|| call("git/stage", json!({ "paths": ["."] })));
                let push = push.then(|| call("git/push", json!({})));
                stage.into_iter().chain([call("git/commit", json!({ "message": message }))]).chain(push).collect()
            }
            Act::Amend(message) => one("git/amend", json!({ "message": message })),
            Act::Fetch => one("git/fetch", json!({})),
            Act::Pull => one("git/pull", json!({})),
            Act::Push => one("git/push", json!({})),
            Act::Sync => one("git/sync", json!({})),
            Act::Continue => one("git/continue", json!({})),
            Act::Abort => one("git/abortOperation", json!({})),
            Act::Init => one("git/init", json!({})),
            Act::Stash(message) => one("git/stash", json!({ "message": message })),
            Act::StashApply(stash) => one("git/stashApply", json!({ "ref": stash.name })),
            Act::StashDrop(stash) => one("git/stashDrop", json!({ "ref": stash.name })),
            Act::Switch { branch, remote, stash } => {
                let stash = stash.then(|| call("git/stash", json!({ "message": "" })));
                let mut input = json!({ "branch": branch });
                if *remote {
                    input["remote"] = json!(true);
                }
                stash.into_iter().chain([switch(input)]).collect()
            }
            Act::NewBranch { name, at, carry } => {
                let mut input = json!({ "branch": name, "create": true });
                if let Some(at) = at {
                    input["startPoint"] = json!(at);
                }
                let (stash, back) = (carry.then(|| call("git/stash", json!({ "message": "" }))), carry.then(|| call("git/stashPop", json!({}))));
                stash.into_iter().chain([switch(input)]).chain(back).collect()
            }
            Act::RenameBranch { from, to } => one("git/renameBranch", json!({ "input": { "branch": from, "nextBranch": to } })),
            Act::DeleteBranch { branch, force } => {
                let mut input = json!({ "branch": branch });
                if *force {
                    input["force"] = json!(true);
                }
                one("git/deleteBranch", json!({ "input": input }))
            }
            Act::Revert(hash) => one("git/revertCommit", json!({ "value": hash })),
            Act::CherryPick(hash) => one("git/cherryPickCommit", json!({ "value": hash })),
            Act::Ignore(path) => one("git/ignore", json!({ "path": path, "scope": "file" })),
            Act::Hunk { path, patch, unstage } => one("git/applyPatch", json!({ "path": pattern(path), "patch": patch, "reverse": unstage })),
        }
    }

    /// The message that is in a commit now, when the act came as far as that. The rest may have failed.
    pub fn committed(&self, done: usize) -> Option<&str> {
        match self {
            Act::Commit { message, all, .. } if done > usize::from(*all) => Some(message),
            Act::Amend(message) if done > 0 => Some(message),
            _ => None,
        }
    }
}

/// Why it was not done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// These files have changes that a switch would take along or lose.
    Dirty(Vec<String>),
    /// A session, an agent or a program works in the folder.
    Working,
    /// The branch is checked out in this other folder.
    Elsewhere(String),
    /// It is not in any other branch, and would be lost.
    Unmerged,
    NoCommit,
    NoRemote,
    /// There are several, and nobody said which one is meant.
    WhichRemote,
    /// The branch follows none on the remote yet.
    NoUpstream,
    SignIn,
    /// The remote cannot be reached, or there is none at its address. In Git's words.
    NoAnswer(SharedString),
    /// Git does not know whose commits these are.
    WhoAreYou,
    /// The remote has commits that are not here.
    RemoteIsAhead,
    Conflicts,
    /// Those of a stash, after which there is nothing to continue or to abort.
    StashConflicts,
    /// Files that are not committed would be written over, so nothing was done.
    InTheWay,
    /// There is nothing for the commit, or it is not staged.
    NothingToCommit,
    /// Another command of Git has the repository.
    Locked,
    /// A merge or the like has to come to its end first.
    UnderWay,
    /// It has come to its end by now.
    NothingUnderWay,
    /// A part of a file is not what it was when it was shown.
    ChangedSince,
    /// No branch can have the name.
    BadBranchName,
    /// The branch is checked out here or elsewhere, and cannot be deleted.
    InUse,
    BranchIsGone,
    CommitIsGone,
    /// The changes of the stash do not fit onto what is there.
    StashDoesNotFit,
    /// Somebody else has taken it away since it was looked at.
    StashIsGone,
    /// The switch was refused after the changes were put away, and they did not come back.
    LeftInStash,
    /// The branch was switched, and the changes came along, but not all that was staged is.
    NotStagedAgain,
    /// The core has no record of the project.
    NotKnown,
    /// What was to be saved first could not be.
    NotSaved,
    Other(Trouble),
}

impl Refusal {
    pub fn of(error: &ClientError) -> Refusal {
        let data = if let ClientError::Rpc(body) = error { body.data.as_ref() } else { None };
        data.and_then(Refusal::told).unwrap_or_else(|| Refusal::Other(Trouble::of(error)))
    }

    /// From what the core says of it. Git has no codes, so what it prints is looked at, by the commands in it where it has some; the core has
    /// it speak English, whatever the system speaks. It is what Git says on both of its outputs, and after a stash that is the whole
    /// status, so what is sure comes first here. What is not known is shown as Git wrote it ([`Trouble::Git`]).
    pub fn told(data: &Value) -> Option<Refusal> {
        let message = data["message"].as_str().unwrap_or_default();
        let says = |words: &str| message.contains(words);
        Some(match data["code"].as_str().unwrap_or_default() {
            "WORKTREE_DIRTY" => {
                let files = data["detail"]["files"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
                Refusal::Dirty(files)
            }
            "WORKTREE_BUSY_JOBS" => Refusal::Working,
            "WORKTREE_BRANCH_OCCUPIED" => Refusal::Elsewhere(data["detail"]["path"].as_str().unwrap_or_default().to_owned()),
            "WORKTREE_PROJECT_UNKNOWN" => Refusal::NotKnown,
            "WORKTREE_MISSING" => Refusal::Other(Trouble::Missing),
            "WORKTREE_DISK_INSUFFICIENT" => Refusal::Other(Trouble::Full),
            "NO_REMOTE" => Refusal::NoRemote,
            "AMBIGUOUS_REMOTE" => Refusal::WhichRemote,
            "GIT_AUTH_REQUIRED" => Refusal::SignIn,
            "SEQUENCER_CONFLICT" => Refusal::Conflicts,
            "OPERATION_IN_PROGRESS" => Refusal::UnderWay,
            "NO_OPERATION" => Refusal::NothingUnderWay,
            "DIRTY_WORKTREE" => Refusal::InTheWay,
            "PATCH_NOT_APPLIED" => Refusal::ChangedSince,
            "COMMIT_NOT_FOUND" | "COMMIT_AMBIGUOUS" => Refusal::CommitIsGone,
            _ if says("no commits yet") || says("do not have the initial commit") || says("nothing to amend") => Refusal::NoCommit,
            // Who wants no advice of Git does not get the command.
            _ if says("git branch -D ") || says("' is not fully merged") => Refusal::Unmerged,
            _ if says("git config --global user.") || says("empty ident name") => Refusal::WhoAreYou,
            _ if says("(fetch first)") || says("(non-fast-forward)") || says("git push --help") => Refusal::RemoteIsAhead,
            _ if says("git branch --set-upstream-to") => Refusal::NoUpstream,
            _ if says("CONFLICT (") || says("Automatic merge failed") || says("unmerged files") || says("unresolved conflict") => Refusal::Conflicts,
            _ if says(" would be overwritten by ") => Refusal::InTheWay,
            // It goes on with the rest, and what is in the way of a new file is not looked at before.
            _ if says("could not restore untracked files from stash") => {
                // The status comes after it, in which there is "no changes added to commit".
                if only_the_marker(message) {
                    return None;
                }
                Refusal::StashDoesNotFit
            }
            // Another lock, as that of a branch, has a name of its own, which Git says.
            _ if says("index.lock': File exists") => Refusal::Locked,
            _ if says("patch does not apply") || says("patch failed:") => Refusal::ChangedSince,
            _ if says("is not a valid branch name") => Refusal::BadBranchName,
            _ if says("a branch named '") && says("already exists") => Refusal::Other(Trouble::Taken),
            _ if says("cannot delete branch '") => Refusal::InUse,
            _ if says("error: branch '") && says("' not found") => Refusal::BranchIsGone,
            _ if says("log for 'stash' only has ") || says("is not a valid reference") || says("No stash entries found") => Refusal::StashIsGone,
            _ if says("unable to access '") || says("Could not read from remote repository") || says("Could not resolve host") => {
                Refusal::NoAnswer(message.trim().to_owned().into())
            }
            _ if says("nothing to commit") || says("no changes added to commit") || says("nothing added to commit") => Refusal::NothingToCommit,
            _ => return None,
        })
    }

    /// One sentence for the person, and what Git said when there is more to it.
    pub fn words(&self, cx: &App) -> (SharedString, Option<SharedString>) {
        match self {
            Refusal::Elsewhere(path) => (t_with(cx, "This branch is already checked out in {{path}}.", &[("path", Arg::Str(path))]), None),
            Refusal::Other(trouble) => (trouble.words(cx), trouble.detail()),
            Refusal::NoAnswer(said) => (t(cx, self.key()), Some(said.clone())),
            _ => (t(cx, self.key()), None),
        }
    }

    /// Whether it says that files have conflicts, which is no longer true once they are resolved.
    pub fn is_of_conflicts(&self) -> bool {
        matches!(self, Refusal::Conflicts | Refusal::StashConflicts)
    }

    fn key(&self) -> &'static str {
        match self {
            Refusal::Dirty(_) => "The project folder has uncommitted changes. Commit or stash them before switching branches.",
            Refusal::Working => "Sessions or workers still use an affected folder. Finish or move them before continuing.",
            Refusal::Unmerged => "Some commits of this branch were not merged. Those that are in no other branch are lost when it is deleted.",
            Refusal::NoCommit => "There is no commit yet. Make the first one.",
            Refusal::NoRemote => "This repository has no remote. Add one in the terminal: git remote add origin <address>",
            Refusal::WhichRemote => "This repository has several remotes. Say in the terminal which one this branch belongs to: git push -u <remote> <branch>",
            Refusal::NoUpstream => "This branch is not on the remote yet. Push it first.",
            Refusal::SignIn => "The remote needs you to sign in. Do it once with Git in the terminal, then try again.",
            Refusal::NoAnswer(_) => "The remote does not answer. Check the network connection and the address of the remote.",
            Refusal::WhoAreYou => "Git needs your name and your email address for the commit.",
            Refusal::RemoteIsAhead => "The remote has commits that are not here. Pull them first.",
            Refusal::Conflicts => "There are conflicts. Resolve them, then continue or abort.",
            Refusal::StashConflicts => "The stash was applied, and some files have conflicts now. Resolve them, then stage the files. The stash was kept.",
            Refusal::InTheWay => "Files here have changes that would be overwritten, so nothing was done. Commit or stash them, then try again.",
            Refusal::NothingToCommit => "There is nothing to commit. Stage the changes first.",
            Refusal::Locked => {
                "Another Git command is working in this repository. Try again in a moment. If none is running, delete the file index.lock in the .git folder."
            }
            Refusal::UnderWay => "A merge or a similar operation is not finished. Continue or abort it first.",
            Refusal::NothingUnderWay => "There is no operation to continue or abort any more.",
            Refusal::ChangedSince => super::super::diff::CHANGED,
            Refusal::BadBranchName => "This name cannot be used for a branch.",
            Refusal::InUse => "This branch is checked out, so it cannot be deleted. Switch to another branch first.",
            Refusal::BranchIsGone => "This branch is no longer there.",
            Refusal::CommitIsGone => "This commit is no longer there.",
            Refusal::StashDoesNotFit => "The stash does not fit the files as they are now. It was kept.",
            Refusal::StashIsGone => "This stash is no longer there. Look at the list again.",
            Refusal::LeftInStash => "The branch was not switched. Your changes are still in the stash.",
            Refusal::NotStagedAgain => "The branch was switched, but some changes that were staged are no longer staged. Look at them before you commit.",
            Refusal::NotKnown => "Project is not available.",
            Refusal::NotSaved => "The changes could not be saved, so nothing was committed.",
            Refusal::Elsewhere(_) | Refusal::Other(_) => unreachable!("it has words of its own"),
        }
    }
}

/// How an act went: how many of its calls were made, and why it ended before the last, or what did not come out as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub done: usize,
    pub refused: Option<Refusal>,
}

/// Git in a folder, by way of the core.
#[derive(Clone)]
pub struct Git {
    core: Core,
    folder: Folder,
}

impl Git {
    pub fn new(core: Core, folder: Folder) -> Git {
        Git { core, folder }
    }

    /// Does it. Each call goes on in the core once it was sent, also when nobody waits for the answer any more.
    pub fn act(&self, act: Act) -> impl Future<Output = Outcome> + Send + 'static + use<> {
        let (client, folder) = (self.core.client.clone(), self.folder.clone());
        let doing = self.core.spawn(async move { run(&client, &folder, &act).await });
        async move { doing.await.unwrap_or(Outcome { done: 0, refused: Some(Refusal::Other(Trouble::Unreachable)) }) }
    }

    /// Asks for something that changes nothing.
    pub fn ask(&self, method: &'static str, params: Value) -> impl Future<Output = Result<Value, Refusal>> + Send + 'static + use<> {
        let (client, folder) = (self.core.client.clone(), self.folder.clone());
        let asking = self.core.spawn(async move { call(&client, method, with(params, "cwd", json!(folder.path()))).await });
        async move { asking.await.unwrap_or(Err(Refusal::Other(Trouble::Unreachable))) }
    }

    /// Whose name stands at the commits.
    pub fn introduce(&self, name: String, email: String) -> impl Future<Output = Result<(), Refusal>> + Send + 'static + use<> {
        let client = self.core.client.clone();
        let writing = self.core.spawn(async move {
            for (key, value) in [("user.name", name), ("user.email", email)] {
                call(&client, "git/globalConfig/write", json!({ "key": key, "value": value })).await?;
            }
            Ok(())
        });
        async move { writing.await.unwrap_or(Err(Refusal::Other(Trouble::Unreachable))) }
    }
}

fn with(mut params: Value, key: &str, value: Value) -> Value {
    params[key] = value;
    params
}

pub(in crate::workbench) async fn call(client: &Client, method: &str, params: Value) -> Result<Value, Refusal> {
    client.call_raw(method, params, CallOptions::default()).await.map_err(|error| {
        log::debug!("{method}: {error}");
        Refusal::of(&error)
    })
}

async fn run(client: &Arc<Client>, folder: &Folder, act: &Act) -> Outcome {
    let outcome = steps(client, folder, act).await;
    // Of a pull without any remote Git says only that the branch follows none. A fetch knows better.
    if matches!((act, &outcome.refused), (Act::Pull | Act::Sync, Some(Refusal::NoUpstream)))
        && call(client, "git/fetch", json!({ "cwd": folder.path() })).await == Err(Refusal::NoRemote)
    {
        return Outcome { done: 0, refused: Some(Refusal::NoRemote) };
    }
    outcome
}

/// The act as it can be done now. What was meant by its place, or by there being nothing else, is looked at once more: a question may have
/// stood open for an hour, and agents work meanwhile.
async fn ready(client: &Client, cwd: &Value, act: &Act) -> Result<Act, Refusal> {
    let ask = async |method: &str| call(client, method, json!({ "cwd": cwd })).await;
    Ok(match act {
        Act::Discard { followed, whole: true, new } => {
            let whole = serde_json::from_value(ask("git/status").await?).is_ok_and(|status| are_all(followed, &status));
            Act::Discard { followed: followed.clone(), whole, new: new.clone() }
        }
        Act::StashApply(stash) | Act::StashDrop(stash) => {
            let stashes: Vec<Stash> = serde_json::from_value(ask("git/stashList").await?).unwrap_or_default();
            let stash = stash.found_in(&stashes).ok_or(Refusal::StashIsGone)?;
            if matches!(act, Act::StashDrop(_)) { Act::StashDrop(stash) } else { Act::StashApply(stash) }
        }
        // Git would say it only after the changes went into a stash.
        Act::NewBranch { name, .. } => {
            let branches = ask("git/branches").await?;
            let taken = branches.as_array().is_some_and(|branches| branches.iter().any(|branch| branch["remote"] != true && branch["name"] == name.as_str()));
            if taken {
                return Err(Refusal::Other(Trouble::Taken));
            }
            act.clone()
        }
        act => act.clone(),
    })
}

/// Whether nothing else goes back to what it was when the whole folder does. With conflicts Git takes nothing back for a whole folder.
fn are_all(names: &[String], status: &GitStatus) -> bool {
    let names: HashSet<&str> = names.iter().map(String::as_str).collect();
    Group::Conflicts.files(status).next().is_none() && Group::Changes.files(status).all(|file| names.contains(file.path.as_str()))
}

async fn steps(client: &Arc<Client>, folder: &Folder, act: &Act) -> Outcome {
    let cwd = json!(folder.path());
    let act = &match ready(client, &cwd, act).await {
        Ok(act) => act,
        Err(refusal) => return Outcome { done: 0, refused: Some(refusal) },
    };
    // Git stashes nothing without a word when there is nothing, and what lay there before must not be taken for it.
    let stashes = async || call(client, "git/stashList", json!({ "cwd": cwd })).await.ok().and_then(|list| list.as_array().map(Vec::len));
    let mut stashed = false;
    let mut staged = Staged::default();
    let mut whole = true;
    let steps = act.steps(folder);
    let all = steps.len();
    for (done, step) in steps.into_iter().enumerate() {
        let method = step.method;
        let mut before = None;
        if method == "git/stash" {
            if comes_back(act) {
                staged = Staged::read(client, &cwd).await;
            }
            before = stashes().await;
        }
        if method == "git/stashPop" && !stashed {
            continue;
        }
        let answer = match step.project {
            false if method == "git/stage" && step.params["paths"] == json!(["."]) => stage_all(client, &cwd).await,
            false => call(client, method, with(step.params, "cwd", cwd.clone())).await,
            true => switch(client, step, &cwd).await,
        };
        if let Err(mut refusal) = answer
            && !(method == "git/stashApply" && all_but_the_marker(&refusal))
        {
            // What was stashed for a switch comes back when the switch did not happen. When the connection was lost nobody knows whether
            // it did, and then nothing is moved about.
            if stashed && step_is_switch(act, done) && !matches!(refusal, Refusal::Other(Trouble::Unreachable | Trouble::Unknown)) {
                match call(client, "git/stashPop", json!({ "cwd": cwd })).await {
                    // Why it was not switched is what the person has to know first.
                    Ok(_) => drop(staged.put_back(client, &cwd).await),
                    Err(_) => refusal = Refusal::LeftInStash,
                }
            }
            if refusal == Refusal::Conflicts && matches!(method, "git/stashApply" | "git/stashPop") {
                refusal = Refusal::StashConflicts;
            }
            return Outcome { done, refused: Some(refusal) };
        }
        if before.is_some() {
            stashed = stashes().await > before;
        }
        if method == "git/stashPop" {
            stashed = false;
            whole = staged.put_back(client, &cwd).await;
        }
    }
    if stashed {
        // It does nothing in a folder that is no project of the core. The act was done also when this fails.
        let _ = call(client, "project/touch", json!({ "path": cwd })).await;
    }
    Outcome { done: all, refused: (!whole).then_some(Refusal::NotStagedAgain) }
}

/// Stages all that has changed, but not the core's marker, wherever in the repository there is one: only when Git follows it already.
async fn stage_all(client: &Client, cwd: &Value) -> Result<Value, Refusal> {
    call(client, "git/stage", json!({ "cwd": cwd, "paths": [".", ":(exclude,top,glob)**/.coy/project.id"] })).await?;
    let status: GitStatus = serde_json::from_value(call(client, "git/status", json!({ "cwd": cwd })).await?).unwrap_or_default();
    // One that Git does not follow is not in the list.
    let followed = Which::unstaged(status.files.iter().filter(|file| is_marker(&file.path) && file.is_unstaged()));
    for paths in followed.lists() {
        call(client, "git/stage", json!({ "cwd": cwd, "paths": paths })).await?;
    }
    Ok(Value::Null)
}

/// The changes are put away for a switch, and come back after it or when it is refused.
fn comes_back(act: &Act) -> bool {
    matches!(act, Act::Switch { stash: true, .. } | Act::NewBranch { carry: true, .. })
}

/// A stash was applied but for the marker of the project, which is there again since. Git puts new files back last and goes on after one that
/// is in the way, so nothing else is missing.
fn all_but_the_marker(refusal: &Refusal) -> bool {
    matches!(refusal, Refusal::Other(Trouble::Git(said)) if only_the_marker(said))
}

/// Git says that something is in the way of a stash, and it is the marker alone.
fn only_the_marker(said: &str) -> bool {
    let mut in_the_way = said.lines().filter_map(|line| line.trim().strip_suffix(" already exists, no checkout")).peekable();
    in_the_way.peek().is_some() && in_the_way.all(is_marker)
}

fn step_is_switch(act: &Act, step: usize) -> bool {
    comes_back(act) && step == 1
}

/// Switches the branch, for which the core has to know the folder as a project.
async fn switch(client: &Client, step: Step, cwd: &Value) -> Result<Value, Refusal> {
    let params = json!({ "input": with(step.params, "projectPath", cwd.clone()) });
    match call(client, step.method, params.clone()).await {
        Err(Refusal::NotKnown) => {
            call(client, "project/create", json!({ "path": cwd })).await?;
            call(client, step.method, params).await
        }
        answer => answer,
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;
    use crate::connection::tests::{connected, sent};
    use crate::strings::tests::untranslated;

    fn steps(act: Act) -> Vec<(&'static str, Value)> {
        act.steps(&Folder::new("/w/demo", None)).into_iter().map(|step| (step.method, step.params)).collect()
    }

    #[test]
    fn a_stash_that_only_lacks_the_marker_was_applied() {
        let said = |text: &str| {
            let data = json!({ "reason": "domainError", "domain": "git", "code": "COMMAND_FAILED", "message": text });
            let error = json!({ "code": -32600, "message": "domainError", "data": data });
            all_but_the_marker(&Refusal::of(&ClientError::Rpc(serde_json::from_value(error).unwrap())))
        };
        let end = "error: could not restore untracked files from stash";
        assert!(said(&format!(".coy/project.id already exists, no checkout\n{end}")));
        let status = "On branch main\nChanges not staged for commit:\n\tmodified:   a\n\nno changes added to commit (use \"git add\" and/or \"git commit -a\")";
        assert!(said(&format!(".coy/project.id already exists, no checkout\n{end}\n{status}")), "as Git 2.43 says it");
        assert!(said(&format!("sub/.coy/project.id already exists, no checkout\n{end}")));
        assert!(!said(&format!(".coy/project.id already exists, no checkout\nnew.md already exists, no checkout\n{end}")));
        assert!(!said(&format!("my.coy/project.id already exists, no checkout\n{end}")));
        assert!(!said(end));
        assert!(!all_but_the_marker(&Refusal::StashDoesNotFit));
    }

    #[test]
    fn a_name_with_brackets_is_no_pattern() {
        let act = Act::Stage(Which::These(vec!["app/[id]/page.tsx".into()]));
        assert_eq!(steps(act), [("git/stage", json!({ "paths": [":(literal)app/[id]/page.tsx"] }))]);
        let act = Act::Hunk { path: "app/[id]/page.tsx".into(), patch: "x".into(), unstage: false };
        assert_eq!(steps(act), [("git/applyPatch", json!({ "path": "app/\\[id]/page.tsx", "patch": "x", "reverse": false }))]);
        assert_eq!((pattern("새 파일.md"), pattern(r"a*?\b")), ("새 파일.md".to_owned(), r"a\*\?\\b".to_owned()));
        assert_eq!(steps(Act::Unstage(Which::All)), [("git/unstage", json!({ "paths": ["."] }))]);
    }

    #[test]
    fn many_files_go_in_lists_that_the_core_takes() {
        let paths: Vec<String> = (0..1201).map(|at| format!("{at}.txt")).collect();
        let sizes: Vec<usize> = steps(Act::Stage(Which::These(paths))).iter().map(|(_, params)| params["paths"].as_array().unwrap().len()).collect();
        assert_eq!(sizes, [500, 500, 201]);
        assert!(steps(Act::Stage(Which::These(Vec::new()))).is_empty());
    }

    #[test]
    fn a_rename_has_both_of_its_names_where_it_happened() {
        let file = |index: &str, worktree: &str| {
            let old_path = Some("a".to_owned());
            GitFile { path: "b".into(), index: index.into(), worktree: worktree.into(), old_path, ..GitFile::default() }
        };
        let (both, one) = (Which::These(vec!["b".into(), "a".into()]), Which::These(vec!["b".into()]));
        assert_eq!(Which::staged([&file("R", "M")]), both);
        assert_eq!(Which::unstaged([&file("R", "M")]), one, "the old name is known to nobody any more");
        assert_eq!(Which::unstaged([&file(" ", "R")]), both);
        assert_eq!(Which::staged([&file("C", " ")]), one, "what was copied stays as it is");
    }

    #[test]
    fn new_files_go_to_the_bin_and_are_not_deleted() {
        let folder = Folder::new("/w/demo", None);
        let new = vec![FilePath::new(&folder, "새 파일.md"), FilePath::new(&folder, "/w/above.txt")];
        let act = Act::Discard { followed: vec!["a.rs".into()], whole: false, new };
        assert_eq!(
            steps(act),
            [
                ("git/revertFile", json!({ "path": ":(literal)a.rs", "untracked": false, "mode": "worktree" })),
                ("projectFs/trash", json!({ "root": "/w/demo", "rel": "새 파일.md" })),
                ("projectFs/trash", json!({ "root": "/w", "rel": "above.txt" })),
            ]
        );
    }

    #[test]
    fn a_commit_that_was_made_is_known_although_the_push_failed() {
        let act = Act::Commit { message: "x".into(), all: true, push: true };
        assert_eq!(steps(act.clone()).iter().map(|(method, _)| *method).collect::<Vec<_>>(), ["git/stage", "git/commit", "git/push"]);
        assert_eq!([0, 1, 2, 3].map(|done| act.committed(done)), [None, None, Some("x"), Some("x")]);
        assert_eq!(Act::Push.committed(1), None);
    }

    #[test]
    fn a_branch_takes_the_changes_along() {
        let act = Act::NewBranch { name: "x".into(), at: Some("abc1".into()), carry: true };
        let expected = [
            ("git/stash", json!({ "message": "" })),
            ("project/selectProjectBranch", json!({ "branch": "x", "create": true, "startPoint": "abc1" })),
            ("git/stashPop", json!({})),
        ];
        assert_eq!(steps(act), expected);
        assert_eq!(steps(Act::Switch { branch: "origin/x".into(), remote: true, stash: false }).len(), 1);
    }

    #[test]
    fn a_branch_goes_with_its_commits_only_when_that_was_said() {
        let folder = Folder::new("/w", None);
        let input = |force| Act::DeleteBranch { branch: "one".into(), force }.steps(&folder)[0].params["input"].clone();
        assert_eq!([input(false), input(true)], [json!({ "branch": "one" }), json!({ "branch": "one", "force": true })]);
        assert!(Act::DeleteBranch { branch: "one".into(), force: true }.loses() && !Act::Init.loses());
    }

    #[test]
    fn a_refusal_is_told_in_words_where_it_is_known() {
        let told = |code: &str, message: &str| Refusal::told(&json!({ "reason": "domainError", "domain": "git", "code": code, "message": message }));
        let failed = |message: &str| told("COMMAND_FAILED", message);
        assert_eq!(
            failed("Author identity unknown\n\n*** Please tell me who you are.\n\nRun\n\n  git config --global user.email \"you\""),
            Some(Refusal::WhoAreYou)
        );
        assert_eq!(
            failed("error: the branch 'feature/one' is not fully merged.\nIf you are sure you want to delete it, run 'git branch -D feature/one'"),
            Some(Refusal::Unmerged)
        );
        assert_eq!(failed("To /tmp/remote.git\n ! [rejected]        main -> main (fetch first)\nerror: failed"), Some(Refusal::RemoteIsAhead));
        assert_eq!(
            failed("There is no tracking information for the current branch.\n\n    git branch --set-upstream-to=<remote>/<branch> main"),
            Some(Refusal::NoUpstream)
        );
        assert_eq!(failed("the hook says no"), None);
        assert_eq!(failed("fatal: cannot lock ref 'refs/heads/a': Unable to create '/w/.git/refs/heads/a.lock': File exists."), None);
        assert_eq!(told("NO_REMOTE", "No Git remote is configured"), Some(Refusal::NoRemote));
        assert_eq!(told("WORKTREE_UNSUPPORTED_REPO", "The repository has no commits yet; commit once first."), Some(Refusal::NoCommit));
        let dirty = json!({ "code": "WORKTREE_DIRTY", "message": "x", "detail": { "type": "worktreeDirty", "count": 1, "files": ["src/a.rs"] } });
        assert_eq!(Refusal::told(&dirty), Some(Refusal::Dirty(vec!["src/a.rs".into()])));
        for (code, refusal) in [
            ("PATCH_NOT_APPLIED", Refusal::ChangedSince),
            ("OPERATION_IN_PROGRESS", Refusal::UnderWay),
            ("NO_OPERATION", Refusal::NothingUnderWay),
            ("AMBIGUOUS_REMOTE", Refusal::WhichRemote),
            ("COMMIT_NOT_FOUND", Refusal::CommitIsGone),
            ("SEQUENCER_CONFLICT", Refusal::Conflicts),
        ] {
            assert_eq!(told(code, "x"), Some(refusal), "{code}");
        }
        let elsewhere = json!({ "code": "WORKTREE_BRANCH_OCCUPIED", "detail": { "path": "/w/other" } });
        assert_eq!(Refusal::told(&elsewhere), Some(Refusal::Elsewhere("/w/other".into())));
    }

    /// What Git says on its two outputs, as the core gave it on 2026-12-23. After a stash that is the whole status, too.
    #[test]
    fn what_git_prints_is_known_by_what_is_sure() {
        let failed = |message: &str| Refusal::told(&json!({ "reason": "domainError", "domain": "git", "code": "COMMAND_FAILED", "message": message }));
        let status =
            "On branch main\nChanges not staged for commit:\n\tmodified:   a.rs\n\nno changes added to commit (use \"git add\" and/or \"git commit -a\")";
        let after = |said: &str| failed(&format!("{said}\n{status}"));
        assert_eq!(after("Auto-merging a.rs\nCONFLICT (content): Merge conflict in a.rs"), Some(Refusal::Conflicts));
        let in_the_way = "error: Your local changes to the following files would be overwritten by merge:\n\ta.rs\nAborting";
        assert_eq!(after(in_the_way), Some(Refusal::InTheWay));
        assert_eq!(after("new.txt already exists, no checkout\nerror: could not restore untracked files from stash"), Some(Refusal::StashDoesNotFit));
        for (said, refusal) in [
            (status, Refusal::NothingToCommit),
            ("On branch main\nnothing to commit, working tree clean", Refusal::NothingToCommit),
            ("fatal: You have nothing to amend.", Refusal::NoCommit),
            ("You do not have the initial commit yet", Refusal::NoCommit),
            ("error: Committing is not possible because you have unmerged files.\nfatal: Exiting because of an unresolved conflict.", Refusal::Conflicts),
            ("fatal: Unable to create '/w/.git/index.lock': File exists.\n\nAnother git process seems to be running", Refusal::Locked),
            ("error: the branch 'one' is not fully merged.", Refusal::Unmerged),
            ("error: patch failed: a.rs:1\nerror: a.rs: patch does not apply", Refusal::ChangedSince),
            ("fatal: 'a b' is not a valid branch name", Refusal::BadBranchName),
            ("fatal: a branch named 'main' already exists", Refusal::Other(Trouble::Taken)),
            ("error: cannot delete branch 'main' used by worktree at '/w'", Refusal::InUse),
            ("error: branch 'nope' not found", Refusal::BranchIsGone),
            ("fatal: log for 'stash' only has 2 entries", Refusal::StashIsGone),
        ] {
            assert_eq!(failed(said), Some(refusal), "{said}");
        }
        let nowhere = "fatal: '/x.git' does not appear to be a git repository\nfatal: Could not read from remote repository.";
        assert_eq!(failed(nowhere), Some(Refusal::NoAnswer(nowhere.into())));
        let unreachable = "fatal: unable to access 'https://x/': Could not resolve host: x";
        assert_eq!(failed(unreachable), Some(Refusal::NoAnswer(unreachable.into())));
    }

    #[tokio::test]
    async fn a_pull_without_a_remote_says_so() {
        let data = |code: &str, message: &str| json!({ "reason": "domainError", "domain": "git", "code": code, "message": message });
        let follows_none = data("COMMAND_FAILED", "There is no tracking information\n\n    git branch --set-upstream-to=<remote>/<branch> main");
        for (fetch, refusal) in [(Err(data("NO_REMOTE", "x")), Refusal::NoRemote), (Ok(json!("")), Refusal::NoUpstream)] {
            let (client, conn, _) = connected().await;
            let pulling = tokio::spawn(async move { run(&client, &Folder::new("/w/demo", None), &Act::Pull).await });
            for (method, answer) in [("git/pull", Err(follows_none.clone())), ("git/fetch", fetch)] {
                let call = sent(&conn).await;
                assert_eq!(call["method"], method);
                conn.server_send(&match answer {
                    Ok(result) => json!({ "id": call["id"], "result": result }),
                    Err(data) => json!({ "id": call["id"], "error": { "code": -32600, "message": "domainError", "data": data } }),
                });
            }
            assert_eq!(pulling.await.unwrap(), Outcome { done: 0, refused: Some(refusal) });
        }
    }

    #[tokio::test]
    async fn a_stash_with_conflicts_leaves_nothing_to_continue() {
        let stashes: Vec<Stash> = serde_json::from_value(json!([{ "ref": "stash@{0}", "message": "WIP" }])).unwrap();
        let core = |method: &str, _: &Value| match method {
            "git/stashList" => Ok(json!([{ "ref": "stash@{0}", "message": "WIP" }])),
            _ => Err(json!({ "reason": "domainError", "domain": "git", "code": "COMMAND_FAILED", "message": "CONFLICT (content): Merge conflict in a" })),
        };
        assert_eq!(played(Act::StashApply(ThisStash::of(&stashes, 0).unwrap()), core).await.1.refused, Some(Refusal::StashConflicts));
    }

    #[tokio::test]
    async fn what_is_not_staged_again_is_told_of() {
        let stashed = std::cell::Cell::new(false);
        let core = |method: &str, params: &Value| match method {
            "git/applyPatch" => Err(json!({ "reason": "domainError", "domain": "git", "code": "PATCH_NOT_APPLIED", "message": "x" })),
            _ => repository(method, params, &stashed),
        };
        let outcome = played(Act::NewBranch { name: "free".into(), at: None, carry: true }, core).await.1;
        assert_eq!(outcome, Outcome { done: 3, refused: Some(Refusal::NotStagedAgain) });
    }

    /// Does it with a core that answers a call with what `core` makes of its method and its params: the calls in their order, and how it went.
    async fn played(act: Act, core: impl Fn(&str, &Value) -> Result<Value, Value>) -> (Vec<(String, Value)>, Outcome) {
        let (client, conn, _) = connected().await;
        // The line stays open as long as this one is there.
        let doer = client.clone();
        let mut doing = tokio::spawn(async move { super::steps(&doer, &Folder::new("/w/demo", None), &act).await });
        let mut calls = Vec::new();
        loop {
            let call = tokio::select! {
                call = sent(&conn) => call,
                outcome = &mut doing => return (calls, outcome.unwrap()),
            };
            let (method, mut params) = (call["method"].as_str().unwrap().to_owned(), call["params"].clone());
            for of_all in ["cwd", "opId"] {
                params.as_object_mut().unwrap().remove(of_all);
            }
            conn.server_send(&match core(&method, &params) {
                Ok(result) => json!({ "id": call["id"], "result": result }),
                Err(data) => json!({ "id": call["id"], "error": { "code": -32600, "message": "domainError", "data": data } }),
            });
            calls.push((method, params));
        }
    }

    /// Only the calls that change something.
    fn changes(calls: Vec<(String, Value)>) -> Vec<(String, Value)> {
        calls.into_iter().filter(|(method, _)| !["git/status", "git/stashList", "git/branches", "git/diff"].contains(&method.as_str())).collect()
    }

    fn done(calls: &[(&str, Value)]) -> Vec<(String, Value)> {
        calls.iter().map(|(method, params)| ((*method).to_owned(), params.clone())).collect()
    }

    #[tokio::test]
    async fn the_stash_that_was_meant_is_dropped_although_another_was_made() {
        let stash = |at: usize, message: &str| json!({ "ref": format!("stash@{{{at}}}"), "message": message });
        let seen: Vec<Stash> = serde_json::from_value(json!([stash(0, "On main: old")])).unwrap();
        let old = Act::StashDrop(ThisStash::of(&seen, 0).unwrap());
        let two = json!([stash(0, "On main: new"), stash(1, "On main: old")]);
        let (calls, outcome) = played(old.clone(), |method, _| Ok(if method == "git/stashList" { two.clone() } else { Value::Null })).await;
        assert_eq!((changes(calls), outcome.refused), (done(&[("git/stashDrop", json!({ "ref": "stash@{1}" }))]), None));
        let other = json!([stash(0, "On main: new")]);
        let (calls, outcome) = played(old, |_, _| Ok(other.clone())).await;
        assert_eq!((changes(calls), outcome.refused), (Vec::new(), Some(Refusal::StashIsGone)));
    }

    #[tokio::test]
    async fn what_changed_after_the_question_stays() {
        let changed = |names: &[&str]| json!({ "files": names.iter().map(|name| json!({ "path": name, "index": " ", "worktree": "M" })).collect::<Vec<_>>() });
        let all = || Act::Discard { followed: vec!["a".into(), "b".into()], whole: true, new: Vec::new() };
        let back = |path: &str| ("git/revertFile", json!({ "path": path, "untracked": false, "mode": "worktree" }));
        let (calls, _) = played(all(), |_, _| Ok(changed(&["a", "b"]))).await;
        assert_eq!(changes(calls), done(&[back(".")]));
        let (calls, _) = played(all(), |_, _| Ok(changed(&["a", "b", "later"]))).await;
        assert_eq!(changes(calls), done(&[back(":(literal)a"), back(":(literal)b")]));
    }

    #[tokio::test]
    async fn a_commit_of_everything_leaves_the_marker_of_the_core_out() {
        let commit = || Act::Commit { message: "x".into(), all: true, push: false };
        let all = ("git/stage", json!({ "paths": [".", ":(exclude,top,glob)**/.coy/project.id"] }));
        let made = ("git/commit", json!({ "message": "x" }));
        let marker = |index: &str| json!({ "files": [{ "path": ".coy/project.id", "index": index, "worktree": "M", "untracked": index == "?" }] });
        let (calls, _) = played(commit(), |_, _| Ok(marker("?"))).await;
        assert_eq!(changes(calls), done(&[all.clone(), made.clone()]));
        let (calls, _) = played(commit(), |_, _| Ok(marker(" "))).await;
        assert_eq!(changes(calls), done(&[all, ("git/stage", json!({ "paths": [":(literal).coy/project.id"] })), made]), "Git follows it");
    }

    /// A repository on `main` with `whole` staged as it is and `some` staged in part, whose first stash is the one that is made here.
    fn repository(method: &str, params: &Value, stashed: &std::cell::Cell<bool>) -> Result<Value, Value> {
        let patch = "diff --git a/some b/some\n--- a/some\n+++ b/some\n@@ -1 +1 @@\n-x\n+y\n";
        Ok(match method {
            "git/branches" => json!([{ "name": "main" }, { "name": "taken" }, { "name": "origin/free", "remote": true }]),
            "git/status" => json!({ "files": [{ "path": "whole", "index": "M", "worktree": " " }, { "path": "some", "index": "M", "worktree": "M" }] }),
            "git/diff" => json!({ "diff": patch, "fullContext": true }),
            "git/stashList" if stashed.get() => json!([{ "ref": "stash@{0}", "message": "WIP" }]),
            "git/stashList" => json!([]),
            "git/stash" | "git/stashPop" => {
                stashed.set(method == "git/stash");
                Value::Null
            }
            "project/selectProjectBranch" if params["input"]["branch"] == "refused" => {
                return Err(json!({ "reason": "domainError", "domain": "git", "code": "GIT_FAILED", "message": "fatal: no" }));
            }
            _ => Value::Null,
        })
    }

    #[tokio::test]
    async fn what_was_staged_is_staged_again_after_a_stash() {
        let carry = |name: &str| Act::NewBranch { name: name.into(), at: None, carry: true };
        let patch = repository("git/diff", &Value::Null, &Default::default()).unwrap()["diff"].clone();
        let again = |name: &str| {
            let input = json!({ "branch": name, "create": true, "projectPath": "/w/demo" });
            done(&[
                ("git/stash", json!({ "message": "" })),
                ("project/selectProjectBranch", json!({ "input": input })),
                ("git/stashPop", json!({})),
                ("git/stage", json!({ "paths": [":(literal)whole"] })),
                ("git/unstage", json!({ "paths": [":(literal)some"] })),
                ("git/applyPatch", json!({ "path": "some", "patch": patch, "reverse": false })),
            ])
        };
        for (name, refused) in [("free", false), ("refused", true)] {
            let stashed = std::cell::Cell::new(false);
            let (calls, outcome) = played(carry(name), |method, params| repository(method, params, &stashed)).await;
            assert_eq!((changes(calls), outcome.refused.is_some()), (again(name), refused), "{name}");
        }
    }

    #[tokio::test]
    async fn nothing_is_put_away_for_a_name_that_is_taken() {
        let stashed = std::cell::Cell::new(false);
        let act = Act::NewBranch { name: "taken".into(), at: None, carry: true };
        let (calls, outcome) = played(act, |method, params| repository(method, params, &stashed)).await;
        assert_eq!((changes(calls), outcome.refused), (Vec::new(), Some(Refusal::Other(Trouble::Taken))));
    }

    #[tokio::test]
    async fn changes_that_do_not_come_back_are_told_of() {
        let stashed = std::cell::Cell::new(false);
        let act = Act::Switch { branch: "refused".into(), remote: false, stash: true };
        let core = |method: &str, params: &Value| match method {
            "git/stashPop" => Err(json!({ "reason": "domainError", "domain": "git", "code": "COMMAND_FAILED", "message": "Command failed: git stash pop" })),
            _ => repository(method, params, &stashed),
        };
        assert_eq!(played(act, core).await.1.refused, Some(Refusal::LeftInStash));
    }

    #[test]
    fn every_refusal_has_words_in_every_catalog() {
        use Refusal::*;
        let all = [
            Dirty(Vec::new()),
            Working,
            Unmerged,
            NoCommit,
            NoRemote,
            WhichRemote,
            NoUpstream,
            SignIn,
            NoAnswer("".into()),
            WhoAreYou,
            RemoteIsAhead,
            Conflicts,
            StashConflicts,
            InTheWay,
            NothingToCommit,
            Locked,
            UnderWay,
            NothingUnderWay,
            ChangedSince,
            BadBranchName,
            InUse,
            BranchIsGone,
            CommitIsGone,
            StashDoesNotFit,
            StashIsGone,
            LeftInStash,
            NotStagedAgain,
            NotKnown,
            NotSaved,
        ];
        let acts = [
            Act::Fetch,
            Act::Pull,
            Act::Push,
            Act::Sync,
            Act::Continue,
            Act::Amend(String::new()),
            Act::NewBranch { name: String::new(), at: None, carry: false },
        ];
        let missing = untranslated(all.iter().map(Refusal::key).chain(acts.iter().map(Act::doing)));
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
