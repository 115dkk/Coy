//! What was staged, to be staged again. A stash that comes back brings the changes and not which of them were staged, and the core has no
//! way to ask Git for that. So it is looked at before the stash is made: a file that was staged whole is staged again, and of one that was
//! staged in part the patch is kept.

use mixdog_app_server_client::engine::Client;
use serde_json::{Value, json};

use super::super::diff::{Section, sections, spec};
use super::super::fs::{CONTEXT, GitFile, GitStatus};
use super::git::{Which, call, pattern};

pub struct Staged {
    /// The files that were staged as they are.
    whole: Which,
    parts: Vec<Part>,
}

/// What was staged of a file that has other changes too.
struct Part {
    names: Which,
    path: String,
    patch: String,
}

/// The files that are staged as they are, and those of which only a part is.
fn sorted(status: &GitStatus) -> (Vec<&GitFile>, Vec<&GitFile>) {
    // One that was deleted and made anew is told of twice.
    let anew = |file: &GitFile| status.files.iter().any(|other| other.untracked && other.path == file.path);
    status.files.iter().filter(|file| file.is_staged()).partition(|file| !file.is_unstaged() && !anew(file))
}

/// The patch that puts this back. There is none for a binary file, nor for a text that has lost some of its bytes on the way here.
fn part(file: &GitFile, patch: &str) -> Option<Part> {
    let section = sections(patch).into_iter().find(|section| section.path() == file.path)?;
    let whole = !section.binary && !section.combined && !section.hunks.is_empty() && section.is_text();
    whole.then(|| Part { names: Which::staged([file]), path: file.path.clone(), patch: Section::text(&section) })
}

impl Default for Staged {
    fn default() -> Staged {
        Staged { whole: Which::These(Vec::new()), parts: Vec::new() }
    }
}

impl Staged {
    pub async fn read(client: &Client, cwd: &Value) -> Staged {
        let status = call(client, "git/status", json!({ "cwd": cwd })).await.ok().and_then(|status| serde_json::from_value::<GitStatus>(status).ok());
        let Some(status) = status else { return Staged::default() };
        let (whole, some) = sorted(&status);
        let mut parts = Vec::new();
        for file in some {
            let patch = call(
                client,
                "git/diff",
                json!({ "cwd": cwd, "path": spec(file), "staged": true, "worktreeOnly": false, "untracked": false, "context": CONTEXT }),
            )
            .await;
            parts.extend(patch.ok().as_ref().and_then(|patch| patch["diff"].as_str()).and_then(|patch| part(file, patch)));
        }
        Staged { whole: Which::staged(whole), parts }
    }

    /// Stages it again. What cannot be stays there as a change that is not staged, and then the answer is `false`.
    pub async fn put_back(&self, client: &Client, cwd: &Value) -> bool {
        let ask = async |method: &str, mut params: Value| {
            params["cwd"] = cwd.clone();
            call(client, method, params).await.is_ok()
        };
        let mut all = true;
        for paths in self.whole.lists() {
            all &= ask("git/stage", json!({ "paths": paths })).await;
        }
        for Part { names, path, patch } in &self.parts {
            // Git stages a new file by itself when it comes back, with all that is in it.
            for paths in names.lists() {
                ask("git/unstage", json!({ "paths": paths })).await;
            }
            all &= ask("git/applyPatch", json!({ "path": pattern(path), "patch": patch, "reverse": false })).await;
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_other_changes_is_staged_in_part() {
        let file = |path: &str, index: &str, worktree: &str| GitFile {
            path: path.into(),
            index: index.into(),
            worktree: worktree.into(),
            untracked: index == "?",
            ..GitFile::default()
        };
        let files = vec![file("a", "M", " "), file("b", "M", "M"), file("c", " ", "M"), file("d", "D", " "), file("e", "D", " "), file("e", "?", "?")];
        let status = GitStatus { files, ..GitStatus::default() };
        let names = |files: Vec<&GitFile>| files.into_iter().map(|file| file.path.clone()).collect::<Vec<_>>();
        let (whole, some) = sorted(&status);
        assert_eq!((names(whole), names(some)), (vec!["a".to_owned(), "d".to_owned()], vec!["b".to_owned(), "e".to_owned()]));
    }

    #[test]
    fn a_patch_that_lost_bytes_puts_nothing_back() {
        let file = GitFile { path: "a".into(), index: "M".into(), ..GitFile::default() };
        let patch =
            |line: &str| format!("diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-x\n+y\ndiff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-x\n+{line}\n");
        assert_eq!(part(&file, &patch("한글")).unwrap().patch, "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-x\n+한글\n");
        assert!(part(&file, &patch("\u{fffd}\u{fffd}")).is_none());
        assert!(part(&file, "diff --git a/a b/a\nBinary files a/a and b/a differ\n").is_none());
    }
}
