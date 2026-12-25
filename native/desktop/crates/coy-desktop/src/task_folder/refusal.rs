//! Why the core did not make, take over or delete the folder of a task: each of its codes as a kind that has a sentence here, which says
//! what the person can do. What has none is a [`Trouble`] of the workbench, or told in Git's words.

use coy_i18n::{Arg, Strings};
use gpui_kit::SharedString;
use mixdog_app_server_client::ClientError;
use serde_json::Value;

use super::rules::Why;
use crate::strings::size;
use crate::workbench::fs::Trouble;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The project cannot give a task a folder of its own.
    Not(Why),
    /// The folder needs so many bytes, and the core wants to be told that this is meant.
    Large(u64),
    /// The disk has too little room: what is needed, and what is free.
    Full(u64, u64),
    NameTaken(String),
    BadName,
    /// The changes of the project cannot move along, for this reason in the words of the catalogs.
    Stays(&'static str),
    /// The task itself is at work.
    Working,
    /// Another one is, in the project's folder.
    InUse,
    /// A program that a task has started is.
    Commands,
    /// The core has the folder of a session that is gone.
    Held,
    /// The files of the task's folder that are in no commit.
    Uncommitted(Vec<String>),
    /// So many commits are not in the project.
    NotTakenOver(u64),
    /// The project's folder has changes that are in no commit.
    ProjectChanged(Vec<String>),
    /// The project is on this branch by now.
    ProjectMoved(String),
    /// The project is on no branch.
    NoBranch,
    /// The branch of the task is gone.
    BranchGone,
    /// The folder is.
    FolderGone,
    /// The folder is gone and cannot be made again, so the task works in the project's now.
    InProjectNow,
    /// The folder says something else than when the person was asked.
    ChangedSince,
    /// Something in the folder is in use, and it was deleted in part.
    InPart,
    Other(Trouble),
}

/// How much room a large folder takes.
pub const LARGE: &str = "The folder of this task takes about {{size}} on the disk.";

impl Refusal {
    pub fn of(error: &ClientError) -> Refusal {
        let data = if let ClientError::Rpc(body) = error { body.data.as_ref() } else { None };
        data.and_then(Refusal::told).unwrap_or_else(|| match Trouble::of(error) {
            Trouble::NoGit => Refusal::Not(Why::NoGit),
            trouble => Refusal::Other(trouble),
        })
    }

    fn told(data: &Value) -> Option<Refusal> {
        let (detail, message) = (&data["detail"], data["message"].as_str().unwrap_or_default());
        let (number, text) = (|key: &str| detail[key].as_u64().unwrap_or_default(), |key: &str| detail[key].as_str().unwrap_or_default());
        let files = || detail["files"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        Some(match data["code"].as_str().unwrap_or_default() {
            "WORKTREE_LARGE_REPO_CONFIRM" => Refusal::Large(number("estimateBytes")),
            "WORKTREE_DISK_INSUFFICIENT" => Refusal::Full(number("requiredBytes"), number("freeBytes")),
            "WORKTREE_DIRTY" if !text("reason").is_empty() => Refusal::Stays(stays(text("reason"), text("operation"))),
            "WORKTREE_DIRTY" => Refusal::Uncommitted(files()),
            "WORKTREE_UNMERGED" => Refusal::NotTakenOver(number("commits")),
            "WORKTREE_BUSY_JOBS" => match text("reason") {
                "folder-shell-jobs" => Refusal::Commands,
                "workspace-lease" => Refusal::Held,
                "folder-in-use" | "workspace-retained" => Refusal::InUse,
                _ => Refusal::Working,
            },
            "MERGE_TARGET_DIRTY" => Refusal::ProjectChanged(files()),
            "WORKTREE_TARGET_MISMATCH" => Refusal::ProjectMoved(if text("current").is_empty() { text("actual") } else { text("current") }.to_owned()),
            // The core says of a branch that is gone that the folder is missing.
            "WORKTREE_MISSING" if message.to_lowercase().contains("branch") => Refusal::BranchGone,
            "WORKTREE_MISSING" => Refusal::FolderGone,
            "WORKTREE_REVISION_CONFLICT" if message.contains("already exists") => Refusal::NameTaken(String::new()),
            "WORKTREE_REVISION_CONFLICT" => Refusal::ChangedSince,
            "WORKTREE_BRANCH_OCCUPIED" => Refusal::NameTaken(text("branch").to_owned()),
            "WORKTREE_REMOVAL_INCOMPLETE" => Refusal::InPart,
            "WORKTREE_UNSUPPORTED_REPO" if message.contains("no commits") => Refusal::Not(Why::NoCommit),
            "WORKTREE_UNSUPPORTED_REPO" if message.contains("not a git") => Refusal::Not(Why::NoRepository),
            "MERGE_FAILED" if text("reason") == "detached-head" => Refusal::NoBranch,
            "MERGE_FAILED" if text("reason") == "source-missing" => Refusal::BranchGone,
            _ if message == "Invalid branch name." => Refusal::BadName,
            // A code that is not known here is told in the core's words, which are English.
            code if ["WORKTREE_", "MERGE_"].iter().any(|kind| code.starts_with(kind)) => Refusal::Other(Trouble::Git(message.trim().to_owned().into())),
            _ => return None,
        })
    }

    /// One sentence for the person, and what somebody else said when there is more to it.
    pub fn words(&self, strings: &Strings) -> (SharedString, Option<SharedString>) {
        let own = |words: String| (SharedString::from(words), None);
        match self {
            Refusal::Large(bytes) => own(strings.t_with(LARGE, &[("size", Arg::Str(&size(*bytes)))])),
            Refusal::Full(needed, free) => own(strings.t_with(
                "The disk has too little room for the task’s folder: it needs {{needed}}, and {{free}} are free. Free some space, or work in \
                the project folder.",
                &[("needed", Arg::Str(&size(*needed))), ("free", Arg::Str(&size(*free)))],
            )),
            Refusal::NameTaken(name) if !name.is_empty() => {
                own(strings.t_with("There is already a branch “{{name}}”. Give the new one another name.", &[("name", Arg::Str(name))]))
            }
            Refusal::ProjectMoved(branch) => own(strings
                .t_with("The project folder is on {{branch}} now, so nothing was taken over. Look at it, then try again.", &[("branch", Arg::Str(branch))])),
            Refusal::InProjectNow => (own(strings.t(Refusal::FolderGone.key()).into_owned()).0, Some(strings.t(self.key()).into_owned().into())),
            Refusal::Other(trouble) => (strings.t(trouble.key()).into_owned().into(), trouble.detail()),
            _ => own(strings.t(self.key()).into_owned()),
        }
    }

    /// The files that it is about.
    pub fn files(&self) -> &[String] {
        if let Refusal::Uncommitted(files) | Refusal::ProjectChanged(files) = self { files } else { &[] }
    }

    fn key(&self) -> &'static str {
        match self {
            Refusal::Not(why) => why.key(),
            Refusal::NameTaken(_) => "There is already something with that name.",
            Refusal::BadName => "This name cannot be used for a branch.",
            Refusal::Stays(why) => why,
            Refusal::Working => "This task is still working. Wait until it is done, or stop it.",
            Refusal::InUse => "Another task is working in the project folder. Wait until it is done, then try again.",
            Refusal::Commands => "Background commands still use an affected folder. Wait for them or stop them first.",
            Refusal::Held => "Coy still has this folder open in the background. Restart the computer, then delete it.",
            Refusal::Uncommitted(_) => "The folder of this task has changes that are in no commit.",
            Refusal::NotTakenOver(_) => "The folder of this task has commits that are not in the project.",
            Refusal::ProjectChanged(_) => "The project folder has changes that are in no commit, so nothing was taken over. Commit or stash them there first.",
            Refusal::NoBranch => "The project folder is on no branch, so nothing can be taken over. Switch it to a branch first.",
            Refusal::BranchGone => "The branch of this task was deleted. Its files are still here, and the agent can bring the branch back.",
            Refusal::FolderGone => "The folder of this task is not there any more.",
            Refusal::InProjectNow => "The task goes on in the project folder.",
            Refusal::ChangedSince => "The folder has changed meanwhile. Look at it once more.",
            Refusal::InPart => "A program still uses a file in the folder, so it was deleted only in part. Close the program, then delete the folder again.",
            Refusal::Large(_) | Refusal::Full(..) | Refusal::ProjectMoved(_) | Refusal::Other(_) => unreachable!("it has words of its own"),
        }
    }
}

/// Why changes do not move along (`assertCarryable` of the core). These are Mixdog's sentences.
fn stays(reason: &str, operation: &str) -> &'static str {
    match (reason, operation) {
        ("operation-in-progress", "merge") => "A merge is in progress in the project folder. Finish or abort it, or leave the changes in the project folder.",
        ("operation-in-progress", "rebase") => "A rebase is in progress in the project folder. Finish or abort it, or leave the changes in the project folder.",
        ("operation-in-progress", _) => "A Git operation is in progress in the project folder. Finish or abort it, or leave the changes in the project folder.",
        ("unmerged-paths", _) => "The project folder has unresolved merge conflicts. Resolve them, or leave the changes in the project folder.",
        ("dirty-submodules", _) => "Submodules with changes can't be brought along. Commit or reset them, or leave the changes in the project folder.",
        ("nested-repository", _) => "Untracked nested repositories can't be brought along. Leave the changes in the project folder instead.",
        ("too-large", _) => "The untracked files are too large to bring along. Leave the changes in the project folder instead.",
        ("sparse-checkout" | "skip-worktree" | "assume-unchanged", _) => {
            "Files hidden from Git (sparse checkout, skip-worktree or assume-unchanged) can't be brought along. Leave the changes in the \
            project folder instead."
        }
        ("intent-to-add", _) => {
            "Files added with intent to add (git add -N) can't be brought along. Stage or unstage them, or leave the changes in the project folder."
        }
        ("filtered-paths", _) => {
            "Files that use a Git filter (such as Git LFS) can't be brought along exactly. Leave the changes in the project folder instead."
        }
        _ => "The changes could not move along. Leave them in the project folder, or try again.",
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::json;

    use super::*;
    use crate::strings::tests::untranslated;

    fn refused(code: &str, message: &str, detail: Value) -> Refusal {
        let data = json!({ "reason": "domainError", "domain": "worktree", "code": code, "message": message, "detail": detail });
        Refusal::of(&ClientError::Rpc(serde_json::from_value(json!({ "code": -32600, "message": "x", "data": data })).unwrap()))
    }

    /// What the core answered to each on 2026-12-25.
    #[test]
    fn every_refusal_of_the_core_is_known() {
        let full = json!({ "type": "worktreeDiskInsufficient", "requiredBytes": 76_108_864, "freeBytes": 6_291_456, "path": "/data/x" });
        assert_eq!(refused("WORKTREE_DISK_INSUFFICIENT", "Not enough", full), Refusal::Full(76_108_864, 6_291_456));
        let large = json!({ "type": "worktreeLargeRepoConfirm", "estimateBytes": 17, "thresholdBytes": 1 });
        assert_eq!(refused("WORKTREE_LARGE_REPO_CONFIRM", "large", large), Refusal::Large(17));
        assert_eq!(refused("WORKTREE_REVISION_CONFLICT", "Branch already exists.", Value::Null), Refusal::NameTaken(String::new()));
        let no_code = json!({ "reason": "domainError", "domain": "worktree", "message": "Invalid branch name." });
        assert_eq!(Refusal::told(&no_code), Some(Refusal::BadName));
        let missing = |message: &str| refused("WORKTREE_MISSING", message, json!({ "type": "worktreeMissing", "path": "/data/x" }));
        assert_eq!(missing("The managed worktree no longer exists."), Refusal::FolderGone);
        assert_eq!(["The local branch no longer exists.", "Branch does not exist."].map(missing), [Refusal::BranchGone, Refusal::BranchGone]);
        let busy = |reason: &str| refused("WORKTREE_BUSY_JOBS", "busy", json!({ "type": "worktreeBusyJobs", "reason": reason }));
        let busy = ["turn", "folder-in-use", "folder-shell-jobs", "workspace-lease"].map(busy);
        assert_eq!(busy, [Refusal::Working, Refusal::InUse, Refusal::Commands, Refusal::Held]);
        let dirty = |detail: Value| refused("WORKTREE_DIRTY", "The worktree has uncommitted changes.", detail);
        assert_eq!(dirty(json!({ "type": "worktreeDirty", "count": 1, "files": ["un.txt"] })), Refusal::Uncommitted(vec!["un.txt".into()]));
        assert!(
            matches!(dirty(json!({ "reason": "operation-in-progress", "operation": "merge" })), Refusal::Stays(why) if why.contains("merge is in progress"))
        );
        let target = json!({ "type": "mergeTargetDirty", "operation": "", "files": ["mine.txt"], "count": 1 });
        assert_eq!(refused("MERGE_TARGET_DIRTY", "dirty", target).files(), ["mine.txt"]);
        let moved = json!({ "type": "worktreeTargetMismatch", "target": "main", "current": "elsewhere" });
        assert_eq!(refused("WORKTREE_TARGET_MISMATCH", "moved", moved), Refusal::ProjectMoved("elsewhere".into()));
        let commits = json!({ "type": "worktreeUnmerged", "branch": "fix", "mergeTarget": "main", "commits": 3 });
        assert_eq!(refused("WORKTREE_UNMERGED", "unmerged", commits), Refusal::NotTakenOver(3));
        let unsupported = |message: &str| refused("WORKTREE_UNSUPPORTED_REPO", message, Value::Null);
        assert_eq!(unsupported("The repository has no commits yet; commit once first."), Refusal::Not(Why::NoCommit));
        assert_eq!(unsupported("The project folder is not a git repository."), Refusal::Not(Why::NoRepository));
        assert_eq!(
            refused("MERGE_FAILED", "git merge failed: hook said no", Value::Null),
            Refusal::Other(Trouble::Git("git merge failed: hook said no".into()))
        );
        let no_git = json!({ "code": -32600, "message": "x", "data": { "reason": "capabilityUnavailable", "capability": "git", "detail": "" } });
        assert_eq!(Refusal::of(&ClientError::Rpc(serde_json::from_value(no_git).unwrap())), Refusal::Not(Why::NoGit));
        assert_eq!(Refusal::of(&ClientError::ConnectionLost), Refusal::Other(Trouble::Unreachable));
    }

    #[test]
    fn each_has_a_sentence_in_every_language() {
        let strings = Strings::new(Locale::En);
        assert!(Refusal::Full(76_108_864, 6_291_456).words(&strings).0.contains("it needs 76 MB, and 6.3 MB are free"));
        let plain = [
            Refusal::NameTaken(String::new()),
            Refusal::BadName,
            Refusal::Working,
            Refusal::InUse,
            Refusal::Commands,
            Refusal::Held,
            Refusal::Uncommitted(Vec::new()),
            Refusal::NotTakenOver(1),
            Refusal::ProjectChanged(Vec::new()),
            Refusal::NoBranch,
            Refusal::BranchGone,
            Refusal::FolderGone,
            Refusal::InProjectNow,
            Refusal::ChangedSince,
            Refusal::InPart,
        ];
        let reasons = ["operation-in-progress", "unmerged-paths", "dirty-submodules", "nested-repository", "too-large", "skip-worktree", "intent-to-add"];
        let reasons =
            reasons.into_iter().chain(["filtered-paths", "carry-failed"]).flat_map(|reason| ["merge", "rebase", ""].map(|under| stays(reason, under)));
        let missing = untranslated(plain.iter().map(Refusal::key).chain(reasons).chain([LARGE]));
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
