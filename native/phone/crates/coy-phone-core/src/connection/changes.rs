//! The files of a turn, and those of the project the session works in.

use std::collections::HashSet;

use coy_presentation::settings::Say;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClientExt};
use mixdog_protocol::{TurnEndChangeState, TurnEndChangeStatus, TurnEndChanges};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Connection, Place, find};
use crate::{Change, PhoneError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Became {
    Added,
    Changed,
    Deleted,
    Renamed,
}

/// A file that has changed. `added` and `removed` count its lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    /// What it was called before.
    pub before: Option<String>,
    pub became: Became,
    pub added: u64,
    pub removed: u64,
    pub binary: bool,
    /// The person has taken the change back.
    pub undone: bool,
}

/// What a turn changed, at its end. Only with a checkpoint can the core give its patches or take it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnChanges {
    pub checkpoint: Option<String>,
    pub files: Vec<ChangedFile>,
    pub can_undo: bool,
    pub can_reapply: bool,
}

impl TurnChanges {
    pub fn of(changes: &TurnEndChanges, checkpoint: Option<String>) -> Self {
        let name = |path: &str| relative(changes.root.as_deref(), path);
        let files: Vec<_> = changes
            .files
            .iter()
            .map(|file| ChangedFile {
                path: name(&file.path),
                before: file.old_path.as_deref().map(name),
                became: match file.status {
                    TurnEndChangeStatus::A => Became::Added,
                    TurnEndChangeStatus::M => Became::Changed,
                    TurnEndChangeStatus::D => Became::Deleted,
                    TurnEndChangeStatus::R => Became::Renamed,
                },
                added: file.additions,
                removed: file.deletions,
                binary: file.binary == Some(true),
                undone: file.state == Some(TurnEndChangeState::Reverted),
            })
            .collect();
        let can_undo = files.iter().any(|file| !file.undone);
        let can_reapply = files.iter().any(|file| file.undone);
        Self { checkpoint, files, can_undo, can_reapply }
    }
}

// These are paths on the computer, which may be running Windows.
fn relative(root: Option<&str>, path: &str) -> String {
    let Some(root) = root.filter(|root| !root.is_empty()) else { return path.into() };
    let prefix = format!("{}/", root.replace('\\', "/").trim_end_matches('/'));
    path.replace('\\', "/").strip_prefix(&prefix).unwrap_or(path).to_owned()
}

/// What has changed since the last commit. `left_out` counts files not in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectChanges {
    pub branch: Option<String>,
    pub files: Vec<ChangedFile>,
    pub left_out: u64,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Status {
    repository: bool,
    branch: Option<String>,
    files: Vec<GitFile>,
    untracked_omitted: u64,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct GitFile {
    path: String,
    old_path: Option<String>,
    index: String,
    worktree: String,
    conflicted: bool,
    untracked: bool,
    additions: u64,
    deletions: u64,
    binary: bool,
}

impl GitFile {
    // Keep Git's order within each group. A file in two groups appears at its first place.
    fn group(&self) -> u8 {
        if self.conflicted {
            0
        } else if self.untracked {
            3
        } else if self.index.trim().is_empty() {
            2
        } else {
            1
        }
    }

    fn marker(&self) -> bool {
        self.untracked && self.path.strip_suffix(".coy/project.id").is_some_and(|before| before.is_empty() || before.ends_with('/'))
    }

    fn changed(self) -> ChangedFile {
        let letter = if self.index.trim().is_empty() { &self.worktree } else { &self.index };
        let became = match letter.as_str() {
            _ if self.conflicted => Became::Changed,
            _ if self.untracked => Became::Added,
            "A" | "C" | "?" => Became::Added,
            "R" => Became::Renamed,
            "D" => Became::Deleted,
            _ => Became::Changed,
        };
        ChangedFile { path: self.path, before: self.old_path, became, added: self.additions, removed: self.deletions, binary: self.binary, undone: false }
    }
}

impl Connection {
    async fn status(&self, session: &str) -> Result<Option<(String, Status)>, PhoneError> {
        let Some(cwd) = Place::Session(session.into()).project(&self.inner).await? else { return Ok(None) };
        let client = self.inner.client().await?;
        let status: Status = match find::read(&client, "git/status", json!({ "cwd": cwd })).await {
            Err(PhoneError::Refused { code: Some(code), .. }) if code == "methodNotFound" => return Ok(None),
            result => result?,
        };
        if !status.repository {
            return Ok(None);
        }
        Ok(Some((cwd, status)))
    }

    /// `None` without a project, and where the folder is no repository.
    pub async fn project_changes(&self, session: &str) -> Result<Option<ProjectChanges>, PhoneError> {
        let Some((_, mut status)) = self.status(session).await? else { return Ok(None) };
        status.files.sort_by_key(GitFile::group);
        let mut seen = HashSet::new();
        let files = status.files.into_iter().filter(|file| !file.marker() && seen.insert(file.path.clone())).map(GitFile::changed).collect();
        Ok(Some(ProjectChanges { branch: status.branch.filter(|s| !s.is_empty()), files, left_out: status.untracked_omitted }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangesOf {
    Turn { session: String, checkpoint: String },
    Project { session: String },
}

impl Connection {
    /// The lines of one change. A binary file, a patch too large to send or one no longer kept has none.
    pub async fn change_of(&self, of: &ChangesOf, path: &str) -> Result<Option<Change>, PhoneError> {
        let (method, params, several) = match of {
            ChangesOf::Turn { session, checkpoint } => {
                let params = json!({ "scope": "turn", "threadId": session, "checkpointId": checkpoint, "patch": true, "path": path });
                ("review/diff/get", params, false)
            }
            ChangesOf::Project { session } => {
                let Some((cwd, status)) = self.status(session).await? else { return Ok(None) };
                let matching = status.files.iter().filter(|file| file.path == path && !file.marker() && !file.binary);
                let Some(file) = matching.min_by_key(|file| file.group()) else { return Ok(None) };
                // With neither half singled out Git compares the working file to HEAD. Only a local client can ask for `context`.
                let spec = file.old_path.as_deref().map_or_else(|| path.to_owned(), |old| common_folder(old, path));
                let params = json!({ "cwd": cwd, "path": spec, "staged": false, "worktreeOnly": false, "untracked": file.untracked });
                ("git/diff", params, file.old_path.is_some())
            }
        };
        let client = self.inner.client().await?;
        let answer: Value = match find::read(&client, method, params).await {
            Err(PhoneError::Refused { code: Some(code), .. })
                if matches!(code.as_str(), "OUTPUT_TOO_LARGE" | "itemTooLarge" | "methodNotFound" | "notInTurn") =>
            {
                return Ok(None);
            }
            result => result?,
        };
        let patch = answer.as_str().or_else(|| answer["patch"].as_str()).unwrap_or_default();
        let text = if several { renamed(patch, path) } else { Some(patch) };
        Ok(text.and_then(|text| Change::unified(text, path)))
    }
}

// Git needs both names to see a rename. The phone's call accepts just one literal path.
fn common_folder(old: &str, new: &str) -> String {
    let parts = old.split('/').zip(new.split('/')).take_while(|(a, b)| a == b).map(|(a, _)| a);
    let common = parts.collect::<Vec<_>>().join("/");
    if common.is_empty() { ".".into() } else { common }
}

fn renamed<'a>(patch: &'a str, path: &str) -> Option<&'a str> {
    patch.split("\ndiff --git ").find(|section| {
        let header = section.lines().take_while(|line| !line.starts_with("@@"));
        header.filter_map(|line| line.strip_prefix("+++ ")).any(|name| git_name(name).strip_prefix("b/") == Some(path))
    })
}

// Git can quote the bytes of a name in octal, in particular when it isn't in English.
fn git_name(name: &str) -> String {
    let name = name.split('\t').next().unwrap_or_default();
    let Some(quoted) = name.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else { return name.into() };
    let mut bytes = Vec::new();
    let mut rest = quoted.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        let Some(escaped) = rest.next() else { break };
        bytes.push(match escaped {
            b'0'..=b'3' => rest.by_ref().take(2).fold(escaped - b'0', |n, digit| (n << 3) | (digit & 7)),
            b'a' => 7,
            b'b' => 8,
            b't' => 9,
            b'n' => 10,
            b'v' => 11,
            b'f' => 12,
            b'r' => 13,
            other => other,
        });
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The desktop's line and its explanation. A complete change speaks for itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UndoTold {
    pub done: bool,
    pub says: Option<Say>,
    pub why: Option<Say>,
    pub files: Vec<String>,
    /// For a partial or unchanged result, one reason beside each file.
    pub reasons: Vec<Say>,
    /// What the core could not track, apart from the files it names.
    pub note: Option<Say>,
}

/// A turn's files as `review/diff/get`, `thread/revertTurnChanges` and `thread/reapplyTurnChanges` answer them.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct TurnFiles {
    status: String,
    revision: i64,
    can_undo: bool,
    can_reapply: bool,
    undo_result: Option<UndoResult>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct UndoResult {
    status: String,
    outcomes: Vec<FileOutcome>,
    not_covered_scopes: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct FileOutcome {
    path: String,
    status: String,
    excluded_reason: Option<String>,
}

impl Connection {
    /// Takes back what the turn did to files, or does it `again`.
    pub async fn undo_changes(&self, session: &str, checkpoint: &str, again: bool) -> Result<UndoTold, PhoneError> {
        let client = self.inner.client().await?;
        let asked = json!({ "scope": "turn", "threadId": session, "checkpointId": checkpoint });
        let method = if again { "thread/reapplyTurnChanges" } else { "thread/revertTurnChanges" };
        let couldnt = if again { "Couldn’t reapply" } else { "Couldn’t undo" };
        let mut stale = false;
        loop {
            let files: TurnFiles = match client.call_typed("review/diff/get", &asked, CallOptions::default()).await {
                Ok(files) => files,
                Err(error) => return Ok(refused(couldnt, &error)),
            };
            match files.status.as_str() {
                "ready" if if again { files.can_reapply } else { files.can_undo } => {}
                "pending" => return Ok(because(couldnt, Some("Record still being written"))),
                "missing" => return Ok(because("This turn’s change record is no longer kept.", None)),
                _ => return Ok(because(couldnt, Some("this change can’t be reverted"))),
            }
            // Another device may have changed the files. Read the new revision and check the offer again, just once.
            let params = json!({ "threadId": session, "checkpointId": checkpoint, "file": null, "revision": files.revision });
            let answer: Result<TurnFiles, _> = client.call_typed(method, &params, CallOptions::default()).await;
            match answer {
                Err(error) if !stale && code(&error) == Some("staleRevision") => stale = true,
                Err(error) => return Ok(refused(couldnt, &error)),
                Ok(files) => return Ok(told(files.undo_result, again)),
            }
        }
    }
}

fn because(line: &'static str, why: Option<&'static str>) -> UndoTold {
    UndoTold { says: Some(line.into()), why: why.map(Into::into), ..UndoTold::default() }
}

fn refused(line: &'static str, error: &ClientError) -> UndoTold {
    let mut told = because(line, cause(error));
    if let ClientError::Rpc(body) = error {
        if let Some(data) = &body.data {
            if let Some(path) = data["detail"]["path"].as_str() {
                told.files.push(path.into());
                return told;
            }
            let own = data["message"].as_str().or_else(|| data["expected"].as_str().filter(|_| data["reason"] == "invalidParams"));
            if told.why.is_none()
                && let Some(text) = own.filter(|text| !text.trim().is_empty())
            {
                told.why = Some(Say { text: text.into(), given: Vec::new(), own: true });
            }
        }
        if told.why.is_none() {
            told.why = Some("The core refused this and gave no reason.".into());
        }
    } else if told.why.is_none() {
        told.why = Some(Say { text: error.to_string(), given: Vec::new(), own: true });
    }
    told
}

/// The code by which the core names a refusal: the closest one it gives.
fn code(error: &ClientError) -> Option<&str> {
    let ClientError::Rpc(body) = error else { return None };
    let data = body.data.as_ref()?;
    let named = [&data["detail"]["reason"], &data["detail"]["cause"], &data["code"], &data["reason"]];
    named.into_iter().find_map(Value::as_str)
}

/// Why any of these calls was refused, after what did not happen; `None` for a cause that says nothing to a person.
fn cause(error: &ClientError) -> Option<&'static str> {
    if matches!(error, ClientError::ConnectionLost | ClientError::ClientClosed | ClientError::OpOutcomeUnknown { .. } | ClientError::OpNotApplied(_)) {
        return Some("connection lost");
    }
    Some(match code(error)? {
        "turnRunning" | "preconditionFailed" => "the turn is still running",
        "undoPending" => "another undo is running",
        "undoNotPending" => "it already ended",
        "undoAlreadyCut" => "the conversation was already cut",
        "pendingQueue" => "it is still queued",
        "midTurnSteer" => "it was sent during a turn",
        "agentAuthored" => "an agent wrote it",
        "changedAfterTurn" => "a file changed after this turn",
        "fileMissing" => "a file is missing",
        "fileAlreadyExists" => "a file already exists",
        "conflict" => "the changes conflict",
        "notARepo" => "not a Git repository",
        "rootUnavailable" => "the project folder is unavailable",
        "staleRevision" => "the card was out of date",
        "alreadyInState" => "already done",
        "notRevertable" => "this change can’t be reverted",
        _ => return None,
    })
}

const SHARED_FOLDER: &str = "Command changes in a folder shared with another session were not tracked and are not undone.";

fn told(result: Option<UndoResult>, again: bool) -> UndoTold {
    let Some(result) = result.filter(|r| r.status != "complete") else { return UndoTold { done: true, ..UndoTold::default() } };
    let mut told = UndoTold { done: result.status == "partial", ..UndoTold::default() };
    for outcome in result.outcomes {
        let why = outcome.excluded_reason.as_deref().and_then(excluded).or_else(|| left_alone(&outcome.status, again));
        if let Some(why) = why {
            told.files.push(outcome.path);
            told.reasons.push(why.into());
        }
    }
    told.says = Some(summary(told.done, again, told.files.len()));
    if result.not_covered_scopes.iter().any(|scope| scope == "shared_folder_command_changes") {
        told.note = Some(SHARED_FOLDER.into());
    }
    told
}

fn summary(some: bool, again: bool, count: usize) -> Say {
    let counted = |key: &'static str| Say { text: key.into(), given: vec![("count".into(), count.to_string())], own: false };
    match (some, again, count) {
        (true, false, 0) => "Partly undone".into(),
        (true, true, 0) => "Partly reapplied".into(),
        (true, false, _) => counted("Partly undone, and {{count}} files were left as they are"),
        (true, true, _) => counted("Partly reapplied, and {{count}} files were left as they are"),
        (false, false, 0) => "Nothing undone".into(),
        (false, true, 0) => "Nothing reapplied".into(),
        (false, false, _) => counted("Nothing was undone, and {{count}} files were left as they are"),
        (false, true, _) => counted("Nothing was reapplied, and {{count}} files were left as they are"),
    }
}

fn left_alone(status: &str, again: bool) -> Option<&'static str> {
    Some(match status {
        "left_untouched_changed_after_turn" if again => "changed after the undo",
        "left_untouched_changed_after_turn" => "changed after this turn",
        "left_untouched_conflict" => "conflicts with a later change",
        "left_untouched_over_budget" => "too large to keep for undo",
        "not_captured" => "not captured",
        _ => return None,
    })
}

fn excluded(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "over_size_limit" => "over the 2 MiB file limit",
        "ignored_rule_changed" => "ignore rules changed during the turn",
        "unreadable" => "unreadable at the time",
        "scan_failed" => "the scan failed",
        "capture_interrupted" => "interrupted",
        "budget_exceeded" => "over the undo storage limit",
        "unsafe_path" => "unsafe path or nested repository",
        "non_regular_file" => "not a regular file",
        _ => return None,
    })
}
