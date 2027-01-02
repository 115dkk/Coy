//! What the desktop's workbench asks of Git beyond the calls that Mixdog's panes had: the bytes of a file of a commit, which paths are
//! ignored, a diff with as many lines around it as are wanted, a stash to look at, and a new repository.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine;
use serde_json::Value;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::engine::Scm;
use crate::error::ScmFailure;
use crate::git::RunOptions;
use crate::inspect::history;
use crate::inspect::status::cached_git_root;
use crate::mutate::LITERAL;
use crate::mutate::stash_ref;
use crate::repo::on_lane;

/// The largest file of a commit that is given as bytes.
pub const BYTES_MAX: u64 = 20 * 1024 * 1024;
/// How much of it one answer holds. A client takes no message over 16 MB, and base64 makes a third more of it.
pub const PART_MAX: u64 = 4 * 1024 * 1024;
/// What a diff that is asked for with one of the calls here may be long, for the same reason.
const DIFF_MAX: u64 = 8 * 1024 * 1024;
/// Every line there is; Git takes no number of ten digits.
const CONTEXT_MAX: u64 = 1_000_000;
/// How many folders that belong to another repository, or lie behind a link, one question may name.
const FOREIGN_MAX: usize = 100;

/// What `git/diff` compares of one file, as [`Scm::git_diff`] takes it.
#[derive(Clone, Copy)]
pub struct FileDiff<'a> {
    pub path: &'a str,
    pub staged: bool,
    pub worktree_only: bool,
    pub untracked: bool,
}

impl Scm {
    /// `git/showFile` with `encoding: "base64"`: the part of the file from `offset` on. `size` is the whole, and `version` names its
    /// content, for a reader who takes several parts of `HEAD`. `null` when there is no such file, as without an encoding.
    pub async fn show_bytes(
        self: &Arc<Self>,
        cwd: &Path,
        cancel: &CancellationToken,
        rev: &str,
        path: &str,
        offset: u64,
        length: u64,
    ) -> Result<Value, ScmFailure> {
        let spec = format!("{rev}:{}\n", path.replace('\\', "/"));
        if path.contains('\n') {
            return Err(ScmFailure::invalid("path", "a name without a line end"));
        }
        // The line before the content is a hash, a word and a number.
        let options = RunOptions { input: Some(spec.into_bytes()), max_output: Some(BYTES_MAX + 256), ..RunOptions::read() };
        let too_large = || ScmFailure::refused("FILE_TOO_LARGE", "The file is larger than 20 MB.");
        let out = match self.git.outcome(cancel, cwd, &["cat-file", "--batch"], &options).await {
            Err(ScmFailure::OutputTooLarge { .. }) => return Err(too_large()),
            out => out?,
        };
        let Some((version, size, content)) = out.success().then(|| blob(&out.stdout)).flatten() else { return Ok(Value::Null) };
        if size > BYTES_MAX {
            return Err(too_large());
        }
        let begin = offset.min(size) as usize;
        let end = offset.saturating_add(length).min(size) as usize;
        let data = base64::engine::general_purpose::STANDARD.encode(&content[begin..end]);
        Ok(json!({ "encoding": "base64", "size": size, "version": version, "offset": begin, "data": data }))
    }

    /// `git/checkIgnore`: those of `paths` that Git ignores, as they were given. They begin at `cwd`. What Git tracks is not ignored,
    /// and neither is what lies in another repository or behind a link: Git refuses the whole question for one of those.
    pub async fn check_ignore(self: &Arc<Self>, cwd: &Path, cancel: &CancellationToken, paths: Vec<String>) -> Result<Value, ScmFailure> {
        self.open(cwd, cancel).await?;
        // With both words Git answers for every path in its order, so that the one it stopped at is known.
        let args = ["check-ignore", "--stdin", "-z", "--verbose", "--non-matching"];
        let mut ignored = Vec::new();
        let mut left = paths;
        let mut foreign_folders = 0;
        while !left.is_empty() {
            let input = left.iter().flat_map(|path| path.bytes().chain([0])).collect();
            let out = self.git.outcome(cancel, cwd, &args, &RunOptions { input: Some(input), ..RunOptions::read() }).await?;
            let text = out.stdout_text();
            // Source, line, pattern and path of each. A pattern that takes back an earlier one begins with "!".
            let fields: Vec<&str> = text.split('\0').collect();
            let (answers, _) = fields.as_chunks::<4>();
            let answered = answers.len();
            let ignores = |pattern: &str| !pattern.is_empty() && !pattern.starts_with('!');
            ignored.extend(answers.iter().filter(|[_, _, pattern, _]| ignores(pattern)).map(|[_, _, _, path]| (*path).to_owned()));
            if matches!(out.code, Some(0 | 1)) {
                break;
            }
            let failure = out.stderr_text();
            let folder = match failure.split_once("is in submodule '") {
                Some((_, name)) => name.trim_end().strip_suffix('\''),
                None if failure.contains("is beyond a symbolic link") => left.get(answered).and_then(|path| Some(path.rsplit_once('/')?.0)),
                None => None,
            };
            let Some(folder) = folder.filter(|_| answered < left.len() && foreign_folders < FOREIGN_MAX) else {
                return Err(ScmFailure::git(failure.trim()));
            };
            foreign_folders += 1;
            left = left[answered + 1..].iter().filter(|path| !path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))).cloned().collect();
        }
        Ok(json!({ "ignored": ignored }))
    }

    /// `git/diff` with `context`: `fullContext` says that the patch has every line of the file, so that there is nothing to unfold.
    pub async fn diff_with_context(self: &Arc<Self>, cwd: &Path, cancel: &CancellationToken, file: FileDiff<'_>, context: u64) -> Result<Value, ScmFailure> {
        let root = PathBuf::from(cached_git_root(&self.git, cancel, cwd).await?);
        if file.untracked {
            let patch = history::untracked_patch(&root, file.path);
            return Ok(json!({ "fullContext": !patch.is_empty(), "diff": patch }));
        }
        let base = match file {
            FileDiff { staged: true, .. } => Some("--cached".to_owned()),
            FileDiff { worktree_only: true, .. } => None,
            _ => Some(crate::phone_review::resolve_review_ref(&self.git, cancel, &root, "uncommitted").await?.1),
        };
        let options = RunOptions { max_output: Some(DIFF_MAX), ..RunOptions::read() };
        let patch = async |context: u64| {
            let around = format!("-U{context}");
            let mut args = vec!["--no-optional-locks", LITERAL, "diff"];
            args.extend(history::DISPLAY_DIFF_ARGS);
            args.push(&around);
            args.extend(base.as_deref());
            args.extend(["--", file.path]);
            self.git.text(cancel, &root, &args, &options).await
        };
        let context = context.min(CONTEXT_MAX);
        let shown = patch(context).await?;
        // Two parts have something between them. Of one part nothing is left out when a line more on each side changes nothing.
        let parts = shown.lines().filter(|line| line.starts_with("@@")).count();
        let full = parts == 1 && patch(context + 1).await.is_ok_and(|wider| wider == shown);
        Ok(json!({ "diff": shown, "fullContext": full }))
    }

    /// `git/stashDiff`: the patch of one stash, with the new files that went into it.
    pub async fn stash_diff(self: &Arc<Self>, cwd: &Path, cancel: &CancellationToken, reference: &str) -> Result<Value, ScmFailure> {
        let reference = stash_ref(reference)?;
        let repo = self.open(cwd, cancel).await?;
        let options = RunOptions { max_output: Some(DIFF_MAX), ..RunOptions::read() };
        let show = async |more: &[&str]| {
            let mut args = vec!["stash", "show", "--patch"];
            args.extend(history::DISPLAY_DIFF_ARGS);
            args.extend(more);
            args.push(&reference);
            self.git.text(cancel, repo.root()?, &args, &options).await
        };
        match show(&["--include-untracked"]).await {
            // A Git before 2.32 does not know the word.
            Err(ScmFailure::Command { .. }) => show(&[]).await,
            shown => shown,
        }
        .map(Value::String)
    }

    /// `git/init`. A project that was one before it was a repository has its marker already.
    pub async fn init(self: &Arc<Self>, cwd: &Path, cancel: &CancellationToken) -> Result<Value, ScmFailure> {
        let folder = cwd.to_path_buf();
        #[allow(clippy::disallowed_methods, reason = "lane job")]
        let there = on_lane(self.lane, cancel, move || folder.is_dir()).await?;
        if !there {
            // Git would not start, which reads as if it were not installed.
            return Err(ScmFailure::refused("ENOENT", "The folder does not exist."));
        }
        let said = self.git.run(cancel, cwd, &["init"]).await?;
        let folder = cwd.to_path_buf();
        let _ = on_lane(self.lane, cancel, move || mixdog_workspace::catalog::marker::exclude(&folder)).await?;
        Ok(json!(said))
    }
}

/// The hash, the size and the bytes that `cat-file --batch` answers for a file; `None` for anything else, or nothing.
fn blob(answer: &[u8]) -> Option<(String, u64, &[u8])> {
    let line = answer.iter().position(|byte| *byte == b'\n')?;
    let mut words = std::str::from_utf8(&answer[..line]).ok()?.rsplitn(3, ' ');
    let (size, kind, hash) = (words.next()?.parse::<u64>().ok()?, words.next()?, words.next()?);
    let content = answer.get(line + 1..)?.get(..usize::try_from(size).ok()?)?;
    (kind == "blob").then(|| (hash.to_owned(), size, content))
}
