//! The files of a turn, and those of the project the session works in.

use std::collections::HashSet;

use coy_presentation::rewind;
use coy_presentation::settings::Say;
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

impl Connection {
    /// Takes back what the turn did to files, or does it `again`.
    pub async fn undo_changes(&self, session: &str, checkpoint: &str, again: bool) -> Result<UndoTold, PhoneError> {
        let client = self.inner.client().await?;
        let answer = rewind::change_turn(client, session.into(), checkpoint.into(), again).await;
        let done = answer.as_ref().is_ok_and(rewind::TurnFiles::done);
        let mut result = UndoTold { done, ..UndoTold::default() };
        if let Some(told) = rewind::turn_told(again, &answer) {
            result.says = Some(told.line);
            result.why = told.why;
            // The desktop puts a free-form explanation beneath the line. On the phone it belongs beside it, not in the file list.
            if let Err(why) = &answer
                && why.path().is_none()
            {
                result.why = result.why.or_else(|| told.about.into_iter().next().map(|item| item.name));
                return Ok(result);
            }
            for item in told.about {
                if item.name.own {
                    result.files.push(item.name.text);
                    result.reasons.extend(item.tag);
                } else {
                    result.note = Some(item.name);
                }
            }
        }
        Ok(result)
    }
}
