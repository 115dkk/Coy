//! What the changes and the diffs do with Git: each act as the calls of the core that it takes, and each refusal as a kind that has words of
//! its own or is told in Git's. What the core does, tried against it on 2026-12-23:
//! - A path is a pattern to Git, so `[id].ts` would also hit `i.ts`; `:(literal)` before it says that it is none. A list has 500 paths at most.
//! - `git/revertFile` deletes a new file for good. New files go to the bin of the system instead (`projectFs/trash`).
//! - The core switches a branch only in a project that it has a record of, which `project/create` makes for the folder of a session. With it
//!   comes a file in the folder (`.coy/project.id`), by which the core knows the project again. Git sees a new file in it and stashes it with
//!   the rest, so the core is asked to write it again after that.

use std::sync::Arc;

use coy_i18n::Arg;
use gpui_kit::{App, SharedString};
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, engine::Client};
use serde_json::{Value, json};

use super::super::folder::{FilePath, Folder};
use super::super::fs::{GitFile, Trouble};
use crate::connection::Core;
use crate::strings::{t, t_with};

/// How many paths the core takes at once.
const PATHS: usize = 500;
/// The file by which the core knows a project again.
const MARKER: &str = ".coy/project.id";

/// The path that Git takes for this file and for no other.
pub fn literal(path: &str) -> String {
    format!(":(literal){path}")
}

/// Which files an act is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Which {
    All,
    /// By the names that Git has for them, from the root of the repository on.
    These(Vec<String>),
}

impl Which {
    pub fn of<'a>(files: impl IntoIterator<Item = &'a GitFile>) -> Which {
        // A rename is one thing to a person and two files to Git.
        let both = |file: &'a GitFile| std::iter::once(&file.path).chain(file.old_path.as_ref().filter(|_| file.index == "R" || file.worktree == "R"));
        Which::These(files.into_iter().flat_map(both).cloned().collect())
    }

    fn lists(&self) -> Vec<Value> {
        match self {
            Which::All => vec![json!(["."])],
            Which::These(paths) => paths.chunks(PATHS).map(|paths| paths.iter().map(|path| literal(path)).collect()).collect(),
        }
    }
}

/// Something that is done to the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Stage(Which),
    Unstage(Which),
    /// Takes back what is not staged of files that Git follows, and puts new ones into the bin.
    Discard {
        followed: Which,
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
    Stash(String),
    StashApply(String),
    StashDrop(String),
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
    DeleteBranch(String),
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
            Act::Discard { followed, new } => {
                let back = |path: String| call("git/revertFile", json!({ "path": path, "untracked": false, "mode": "worktree" }));
                let back = match followed {
                    Which::All => vec![back(".".to_owned())],
                    Which::These(paths) => paths.iter().map(|path| back(literal(path))).collect(),
                };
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
            Act::Stash(message) => one("git/stash", json!({ "message": message })),
            Act::StashApply(stash) => one("git/stashApply", json!({ "ref": stash })),
            Act::StashDrop(stash) => one("git/stashDrop", json!({ "ref": stash })),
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
            Act::DeleteBranch(branch) => one("git/deleteBranch", json!({ "input": { "branch": branch } })),
            Act::Revert(hash) => one("git/revertCommit", json!({ "value": hash })),
            Act::CherryPick(hash) => one("git/cherryPickCommit", json!({ "value": hash })),
            Act::Ignore(path) => one("git/ignore", json!({ "path": path, "scope": "file" })),
            Act::Hunk { path, patch, unstage } => one("git/applyPatch", json!({ "path": path, "patch": patch, "reverse": unstage })),
        }
    }

    /// What was done before the act came to `step`, when that is worth knowing although the rest failed.
    pub fn committed(&self, done: usize) -> bool {
        match self {
            Act::Commit { all, .. } => done > usize::from(*all),
            Act::Amend(_) => done > 0,
            _ => false,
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
    /// The branch follows none on the remote yet.
    NoUpstream,
    SignIn,
    /// Git does not know whose commits these are.
    WhoAreYou,
    /// The remote has commits that are not here.
    RemoteIsAhead,
    Conflicts,
    /// The changes of the stash do not fit onto what is there.
    StashDoesNotFit,
    /// The core has no record of the project.
    NotKnown,
    Other(Trouble),
}

impl Refusal {
    fn of(error: &ClientError) -> Refusal {
        let data = if let ClientError::Rpc(body) = error { body.data.as_ref() } else { None };
        data.and_then(Refusal::told).unwrap_or_else(|| Refusal::Other(Trouble::of(error)))
    }

    /// From what the core says of it. Git has no codes, so what it prints is looked at, by the commands in it where it has some: they are
    /// the same in every language that it speaks. What is not known here is shown as Git wrote it.
    fn told(data: &Value) -> Option<Refusal> {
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
            "NO_REMOTE" => Refusal::NoRemote,
            "GIT_AUTH_REQUIRED" => Refusal::SignIn,
            "SEQUENCER_CONFLICT" => Refusal::Conflicts,
            _ if says("no commits yet") || says("do not have the initial commit") => Refusal::NoCommit,
            _ if says("git branch -D ") => Refusal::Unmerged,
            _ if says("git config --global user.") || says("empty ident name") => Refusal::WhoAreYou,
            _ if says("(fetch first)") || says("(non-fast-forward)") || says("git push --help") => Refusal::RemoteIsAhead,
            _ if says("git branch --set-upstream-to") => Refusal::NoUpstream,
            _ if says("Automatic merge failed") || says("unmerged files") || says("unresolved conflict") => Refusal::Conflicts,
            // Git says why on its other output, which the core does not pass on.
            _ if says("Command failed: git stash") => Refusal::StashDoesNotFit,
            _ => return None,
        })
    }

    /// One sentence for the person, and what Git said when there is more to it.
    pub fn words(&self, cx: &App) -> (SharedString, Option<SharedString>) {
        match self {
            Refusal::Elsewhere(path) => (t_with(cx, "This branch is already checked out in {{path}}.", &[("path", Arg::Str(path))]), None),
            Refusal::Other(Trouble::Said(said)) => (t(cx, "Git could not do it."), Some(said.clone())),
            Refusal::Other(trouble) => (trouble.words(cx), None),
            _ => (t(cx, self.key()), None),
        }
    }

    fn key(&self) -> &'static str {
        match self {
            Refusal::Dirty(_) => "The project folder has uncommitted changes. Commit or stash them before switching branches.",
            Refusal::Working => "Sessions or workers still use an affected folder. Finish or move them before continuing.",
            Refusal::Unmerged => "This branch has commits that are in no other branch. Merge it first, or delete it in the terminal.",
            Refusal::NoCommit => "There is no commit yet. Make the first one.",
            Refusal::NoRemote => "This repository has no remote. Add one in the terminal: git remote add origin <address>",
            Refusal::NoUpstream => "This branch is not on the remote yet. Push it first.",
            Refusal::SignIn => "The remote needs you to sign in. Do it once with Git in the terminal, then try again.",
            Refusal::WhoAreYou => "Git needs your name and your email address for the commit.",
            Refusal::RemoteIsAhead => "The remote has commits that are not here. Pull them first.",
            Refusal::Conflicts => "There are conflicts. Resolve them, then continue or abort.",
            Refusal::StashDoesNotFit => "The stash does not fit the files as they are now. It was kept.",
            Refusal::NotKnown => "Project is not available.",
            Refusal::Elsewhere(_) | Refusal::Other(_) => unreachable!("it has words of its own"),
        }
    }
}

/// How an act went: how many of its calls were made, and why it ended before the last.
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

async fn call(client: &Client, method: &str, params: Value) -> Result<Value, Refusal> {
    client.call_raw(method, params, CallOptions::default()).await.map_err(|error| {
        log::debug!("{method}: {error}");
        Refusal::of(&error)
    })
}

async fn run(client: &Arc<Client>, folder: &Folder, act: &Act) -> Outcome {
    let outcome = steps(client, folder, act).await;
    // Without a remote Git fetches nothing and says nothing, and of a pull it says only that the branch follows none.
    let unsure = match (act, &outcome.refused) {
        (Act::Fetch, None) => true,
        (Act::Pull | Act::Sync, Some(Refusal::NoUpstream)) => call(client, "git/fetch", json!({ "cwd": folder.path() })).await.is_ok(),
        _ => false,
    };
    if unsure && !has_remote(client, folder).await {
        return Outcome { done: 0, refused: Some(Refusal::NoRemote) };
    }
    outcome
}

/// The core looks for remotes once a minute, and the person may have added one just now, as we told them to. Then it has branches after a
/// fetch. When nobody knows, there is one.
async fn has_remote(client: &Client, folder: &Folder) -> bool {
    let ask = async |method| call(client, method, json!({ "cwd": folder.path() })).await;
    let any = |branches: Value| branches.as_array().is_some_and(|branches| branches.iter().any(|branch| branch["remote"] == true));
    ask("git/branches").await.map_or(true, any) || ask("git/status").await.map_or(true, |status| status["remote"] != false)
}

async fn steps(client: &Arc<Client>, folder: &Folder, act: &Act) -> Outcome {
    let cwd = json!(folder.path());
    // Git stashes nothing without a word when there is nothing, and what lay there before must not be taken for it.
    let stashes = async || call(client, "git/stashList", json!({ "cwd": cwd })).await.ok().and_then(|list| list.as_array().map(Vec::len));
    let mut stashed = false;
    let steps = act.steps(folder);
    let all = steps.len();
    for (done, step) in steps.into_iter().enumerate() {
        let before = if step.method == "git/stash" { stashes().await } else { None };
        if step.method == "git/stashPop" && !stashed {
            continue;
        }
        let method = step.method;
        let answer = match step.project {
            false => call(client, method, with(step.params, "cwd", cwd.clone())).await,
            true => switch(client, step, &cwd).await,
        };
        if let Err(refusal) = answer
            && !(method == "git/stashApply" && all_but_the_marker(&refusal))
        {
            // What was stashed for a switch comes back when the switch did not happen. When the connection was lost nobody knows whether
            // it did, and then nothing is moved about.
            if stashed && step_is_switch(act, done) && !matches!(refusal, Refusal::Other(Trouble::Unreachable | Trouble::Unknown)) {
                let _ = call(client, "git/stashPop", json!({ "cwd": cwd })).await;
            }
            return Outcome { done, refused: Some(refusal) };
        }
        if before.is_some() {
            stashed = stashes().await > before;
        }
        if method == "git/stashPop" {
            stashed = false;
        }
    }
    if stashed {
        // It does nothing in a folder that is no project of the core. The act was done also when this fails.
        let _ = call(client, "project/touch", json!({ "path": cwd })).await;
    }
    Outcome { done: all, refused: None }
}

/// A stash was applied but for the marker of the project, which is there again since. Git puts new files back last and goes on after one that
/// is in the way, so nothing else is missing.
fn all_but_the_marker(refusal: &Refusal) -> bool {
    let Refusal::Other(Trouble::Said(said)) = refusal else { return false };
    let mut in_the_way = said.lines().filter_map(|line| line.trim().strip_suffix(" already exists, no checkout")).peekable();
    in_the_way.peek().is_some() && in_the_way.all(|path| path == MARKER || path.ends_with(&format!("/{MARKER}")))
}

fn step_is_switch(act: &Act, step: usize) -> bool {
    matches!(act, Act::Switch { stash: true, .. } | Act::NewBranch { carry: true, .. }) && step == 1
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

    fn steps(act: Act) -> Vec<(&'static str, Value)> {
        act.steps(&Folder::new("/w/demo", None)).into_iter().map(|step| (step.method, step.params)).collect()
    }

    #[test]
    fn a_stash_that_only_lacks_the_marker_was_applied() {
        let said = |text: &str| all_but_the_marker(&Refusal::Other(Trouble::Said(text.to_owned().into())));
        let end = "error: could not restore untracked files from stash";
        assert!(said(&format!(".coy/project.id already exists, no checkout\n{end}")));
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
    fn a_rename_is_staged_with_both_of_its_names() {
        let file = |index: &str, old: Option<&str>| GitFile { path: "b".into(), index: index.into(), old_path: old.map(str::to_owned), ..GitFile::default() };
        assert_eq!(Which::of([&file("R", Some("a"))]), Which::These(vec!["b".into(), "a".into()]));
        assert_eq!(Which::of([&file("C", Some("a"))]), Which::These(vec!["b".into()]), "what was copied stays as it is");
    }

    #[test]
    fn new_files_go_to_the_bin_and_are_not_deleted() {
        let folder = Folder::new("/w/demo", None);
        let new = vec![FilePath::new(&folder, "새 파일.md"), FilePath::new(&folder, "/w/above.txt")];
        let act = Act::Discard { followed: Which::These(vec!["a.rs".into()]), new };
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
        assert_eq!([0, 1, 2, 3].map(|done| act.committed(done)), [false, false, true, true]);
        assert!(!Act::Push.committed(1));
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
        assert_eq!(failed("Command failed: git stash apply stash@{0}"), Some(Refusal::StashDoesNotFit));
        assert_eq!(failed("fatal: something else"), None);
        assert_eq!(told("NO_REMOTE", "No Git remote is configured"), Some(Refusal::NoRemote));
        assert_eq!(told("WORKTREE_UNSUPPORTED_REPO", "The repository has no commits yet; commit once first."), Some(Refusal::NoCommit));
        let dirty = json!({ "code": "WORKTREE_DIRTY", "message": "x", "detail": { "type": "worktreeDirty", "count": 1, "files": ["src/a.rs"] } });
        assert_eq!(Refusal::told(&dirty), Some(Refusal::Dirty(vec!["src/a.rs".into()])));
        let elsewhere = json!({ "code": "WORKTREE_BRANCH_OCCUPIED", "detail": { "path": "/w/other" } });
        assert_eq!(Refusal::told(&elsewhere), Some(Refusal::Elsewhere("/w/other".into())));
    }

    #[test]
    fn every_refusal_has_words_in_the_catalogs() {
        use Refusal::*;
        let strings = coy_i18n::Strings::new(coy_i18n::Locale::Ko);
        let all =
            [Dirty(Vec::new()), Working, Unmerged, NoCommit, NoRemote, NoUpstream, SignIn, WhoAreYou, RemoteIsAhead, Conflicts, StashDoesNotFit, NotKnown];
        let acts = [
            Act::Fetch,
            Act::Pull,
            Act::Push,
            Act::Sync,
            Act::Continue,
            Act::Amend(String::new()),
            Act::NewBranch { name: String::new(), at: None, carry: false },
        ];
        let keys = all.iter().map(Refusal::key).chain(acts.iter().map(Act::doing));
        let english: Vec<_> = keys.filter(|key| strings.t(key) == *key).collect();
        assert!(english.is_empty(), "{english:?}");
    }
}
