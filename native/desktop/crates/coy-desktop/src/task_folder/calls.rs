//! What is asked of the core for the folders of tasks.
//!
//! What it does, tried against it on 2026-12-25:
//! - A new branch begins where the project's folder is. No call lets it begin elsewhere.
//! - Changes move along only into the folder of a session that is there already (`thread/requestWorktree`), and only under a name of small
//!   English letters. They leave the project's folder.
//! - A session that the core has not opened since it was started has no folder to it. To choose the branch that it is on already opens it
//!   and does nothing else.
//! - As long as the core runs in which a session worked, it holds its folder, also after the session was deleted. So a folder goes before its
//!   session does, or the session leaves it first.
//! - The files that Git ignores are deleted with a folder without a word. Their number is in the list, their names nowhere.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, engine::Client};
use mixdog_protocol::ThreadSummary;
use serde::Deserialize;
use serde_json::{Value, json};

use super::refusal::Refusal;
use super::rules::{self, Commits, Footing, Holds, Own, Row, Wanted, Why};
use crate::workbench::changes_view::branches::Branch;
use crate::workbench::changes_view::model::Commit;
use crate::workbench::fs::GitStatus;

pub type Answer<T> = Result<T, Refusal>;

async fn call(client: &Client, method: &'static str, params: Value) -> Answer<Value> {
    client.call_raw(method, params, CallOptions::default()).await.map_err(|error| {
        log::info!("{method}: {error}");
        Refusal::of(&error)
    })
}

fn read<T: for<'de> Deserialize<'de>>(method: &'static str, answer: Value) -> Answer<T> {
    serde_json::from_value(answer).map_err(|error| Refusal::of(&ClientError::ProtocolViolation(format!("{method}: {error}"))))
}

/// What the core's settings say of these folders. It has more: how many there may be, and for how long nobody uses one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// `worktree` when a new task has its own folder by itself.
    pub new_task_default: String,
    /// What stands before the name of each branch.
    pub branch_prefix: String,
    /// Folders whose work is all in the project go by themselves.
    pub auto_cleanup: bool,
}

impl Settings {
    pub fn by_itself(&self) -> bool {
        self.new_task_default == "worktree"
    }
}

/// Reads the settings, or changes those that `changed` names. The answer is what holds then.
pub async fn settings(client: Arc<Client>, changed: Option<Value>) -> Answer<Settings> {
    let (method, params) = match changed {
        Some(patch) => ("config/setWorktreeSettings", json!({ "patch": patch })),
        None => ("config/getWorktreeSettings", json!({})),
    };
    read(method, call(&client, method, params).await?)
}

/// Whether the folder is on another computer. It asks the system, which can take a moment, so not where the window is drawn.
#[allow(clippy::disallowed_methods, reason = "it runs beside the window, and the file is the system's own")]
pub fn is_far(folder: &str) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
        const REMOTE: u32 = 4;
        let drive: Vec<u16> = folder.get(..2).unwrap_or_default().encode_utf16().chain([u16::from(b'\\'), 0]).collect();
        // SAFETY: the text ends with a zero, and the call only reads it.
        rules::is_far(folder, true, "") || folder.as_bytes().get(1) == Some(&b':') && unsafe { GetDriveTypeW(drive.as_ptr()) } == REMOTE
    }
    #[cfg(not(windows))]
    rules::is_far(folder, false, &std::fs::read_to_string("/proc/mounts").unwrap_or_default())
}

/// What a task of its own folder would begin at, as Git says it now.
pub async fn footing(client: &Client, project: &str) -> Answer<Footing> {
    let status: GitStatus = read("git/status", call(client, "git/status", json!({ "cwd": project, "skipLineStats": true })).await?)?;
    let git = status.repository || call(client, "git/cliStatus", json!({})).await?["installed"] != false;
    Ok(Footing::of(&status, git, is_far(project)))
}

/// The names of the branches on this computer.
pub async fn branches(client: &Client, project: &str) -> Answer<Vec<String>> {
    let branches: Vec<Branch> = read("git/branches", call(client, "git/branches", json!({ "cwd": project })).await?)?;
    Ok(branches.into_iter().filter(|branch| !branch.remote).map(|branch| branch.name).collect())
}

/// Starts a task as `params` say (`thread/start`), in a folder of its own as `wanted`. `message` is what it begins with. When it does not
/// come to it, no session is left.
pub async fn start(client: Arc<Client>, mut params: Value, project: String, wanted: Wanted, message: String) -> Answer<ThreadSummary> {
    let mut carry = None;
    if let Some(branch) = &wanted.branch {
        params["draft"]["worktree"] = json!({ "branch": branch, "confirmLarge": wanted.large });
    } else {
        match footing(&client, &project).await? {
            Footing::Yes(ground) => {
                let prefix = settings(client.clone(), None).await?.branch_prefix;
                let moves = wanted.carry && ground.changed > 0;
                let name = match wanted.name {
                    Some(name) if moves => format!("{prefix}{}", rules::plain(&name, &prefix)),
                    Some(name) => name,
                    None => rules::proposed(&message, &prefix, &branches(&client, &project).await?, moves),
                };
                if moves {
                    carry = Some(rules::plain(&name, &prefix));
                } else {
                    params["draft"]["worktree"] = json!({ "branch": name, "create": true, "confirmLarge": wanted.large });
                }
            }
            Footing::No(_) | Footing::Unknown if wanted.by_itself => {}
            Footing::No(why) => return Err(Refusal::Not(why)),
            Footing::Unknown => return Err(Refusal::Not(Why::NoRepository)),
        }
    }
    let named = params["draft"]["worktree"]["branch"].as_str().map(str::to_owned);
    let started = call(&client, "thread/start", params).await.map_err(|refusal| match (refusal, named) {
        (Refusal::NameTaken(_), Some(name)) => Refusal::NameTaken(name),
        (refusal, _) => refusal,
    })?;
    let mut summary: ThreadSummary = read("thread/start", started["thread"].clone())?;
    let thread = summary.id.0.clone();
    if let Some(name) = carry {
        let input = json!({ "provision": true, "name": name, "carryChanges": "carry", "confirmLarge": wanted.large });
        if let Err(refusal) = call(&client, "thread/requestWorktree", json!({ "threadId": thread, "input": input })).await {
            let _ = call(&client, "thread/delete", json!({ "threadId": thread })).await;
            return Err(refusal);
        }
    }
    // The core says by itself where a session works only once something was said in it.
    let at = call(&client, "thread/getBranchMenu", json!({ "threadId": thread })).await.unwrap_or_default()["workspace"].take();
    if let Some(folder) = at["cwd"].as_str() {
        summary.cwd = folder.to_owned();
        summary.workspace = Some(at);
    }
    Ok(summary)
}

/// How taking a task's work over went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TakenOver {
    /// It is in this branch now.
    Into(String),
    /// These files were changed on both sides, so nothing was done.
    Conflicts(Vec<String>),
}

/// Brings the commits of a session's folder into `target`, which the project's folder is on.
pub async fn take_over(client: Arc<Client>, thread: String, target: String) -> Answer<TakenOver> {
    let input = json!({ "confirmed": true, "target": target });
    let answer = call(&client, "thread/mergeWorkspace", json!({ "threadId": thread, "input": input })).await?;
    Ok(match answer["merged"] == true {
        true => TakenOver::Into(answer["target"].as_str().unwrap_or(&target).to_owned()),
        false => TakenOver::Conflicts(answer["conflicts"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()),
    })
}

pub async fn list(client: &Client) -> Answer<Vec<Row>> {
    read("project/listWorktrees", call(client, "project/listWorktrees", json!({})).await?)
}

/// What is in a folder of the list that is nowhere else, with the names of the files.
pub async fn look(client: &Client, row: &Row) -> Holds {
    let holds = Holds::of(row, [], []);
    let Holds::These { files, ignored, commits } = &holds else { return holds };
    let status = call(client, "git/status", json!({ "cwd": row.path, "skipLineStats": true })).await;
    let status = status.and_then(|status| read::<GitStatus>("git/status", status));
    let changed = match &status {
        Ok(status) if files.count() > 0 => status.files.iter().map(|file| file.path.clone()).collect(),
        _ => Vec::new(),
    };
    let unknown = if ignored.count() > 0 { ignored_in(client, &row.path).await.unwrap_or_default() } else { Vec::new() };
    let all = Holds::of(row, changed, unknown);
    // The core names the branch that it once made also for a folder that has left it, and what was committed since is on none.
    match status {
        _ if *commits == Commits::None => all,
        Ok(status) if !status.detached => all,
        Ok(_) => {
            let commits = newest_commits(client, &row.path).await.unwrap_or_default();
            rules::on_no_branch(&commits).map_or(Holds::Unknown, |lost| all.with_commits_nowhere(lost))
        }
        Err(_) => Holds::Unknown,
    }
}

/// As many as the core gives at once, of all branches.
async fn newest_commits(client: &Client, folder: &str) -> Answer<Vec<Commit>> {
    read("git/log", call(client, "git/log", json!({ "cwd": folder, "skip": 0, "limit": 100 })).await?)
}

/// The files and folders right in this one that Git ignores. Those that lie deeper are only counted.
async fn ignored_in(client: &Client, folder: &str) -> Answer<Vec<String>> {
    let listed = call(client, "projectFs/listDir", json!({ "root": folder, "rel": "" })).await?;
    let names = listed.as_array().into_iter().flatten().filter_map(|entry| entry["name"].as_str());
    // The core takes no more of them with one call.
    let names: Vec<&str> = names.filter(|name| rules::is_worth_telling(name)).take(5_000).collect();
    let answer = call(client, "git/checkIgnore", json!({ "cwd": folder, "paths": names })).await?;
    Ok(answer["ignored"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect())
}

/// The folder of the list that has this name in the core, with what is in it.
pub async fn look_up(client: Arc<Client>, entry: String) -> Answer<(Row, Holds)> {
    let row = list(&client).await?.into_iter().find(|row| row.id == entry).ok_or(Refusal::FolderGone)?;
    let holds = look(&client, &row).await;
    Ok((row, holds))
}

/// The session that works in a folder, and the branch that the core has written down for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worker {
    pub thread: String,
    pub branch: String,
}

impl Worker {
    pub fn of(thread: &str, own: &Own) -> Option<Worker> {
        Some(Worker { thread: thread.to_owned(), branch: own.branch.clone()? })
    }
}

/// Has the core open the session of a folder.
async fn wake(client: &Client, worker: &Worker) -> Answer<()> {
    let input = json!({ "branch": worker.branch });
    call(client, "thread/selectBranch", json!({ "threadId": worker.thread, "input": input })).await.map(drop)
}

/// Deletes a folder of which the person was told `seen`. When there is something else in it by now, nothing is deleted. A session that
/// works in it goes on in the project's folder.
pub async fn delete(client: Arc<Client>, entry: String, worker: Option<Worker>, seen: Holds) -> Answer<()> {
    let (row, now) = look_up(client.clone(), entry).await?;
    if now != seen {
        return Err(Refusal::ChangedSince);
    }
    remove(&client, &row, worker.as_ref(), seen.needs_force()).await
}

/// A session of which nothing was kept, not even its first prompt, is in no list, but the core has it, and with it the folder. It counts
/// only when it works in this very folder: by its name the core would delete whatever folder it is in.
async fn owner_that_nobody_lists(client: &Client, row: &Row) -> Option<Worker> {
    let owner = row.owner_session_id.clone().filter(|_| row.retained)?;
    let at = call(client, "thread/getBranchMenu", json!({ "threadId": owner })).await.ok()?["workspace"].take();
    (at["worktreeId"] == row.id.as_str()).then_some(())?;
    Some(Worker { thread: owner, branch: at["branch"].as_str()?.to_owned() })
}

async fn remove(client: &Arc<Client>, row: &Row, worker: Option<&Worker>, force: bool) -> Answer<()> {
    let shared = !row.shared_session_ids.is_empty();
    let hidden = if worker.is_none() && !shared { owner_that_nobody_lists(client, row).await } else { None };
    if let Some(worker) = worker.or(hidden.as_ref()).filter(|_| !shared) {
        wake(client, worker).await?;
        return call(client, "project/removeWorktree", json!({ "threadId": worker.thread, "input": { "force": force } })).await.map(drop);
    }
    // Once a second session came to a folder, the core lets go of it only when none of them works there.
    for session in row.sessions().filter(|_| shared) {
        leave(client.clone(), session.clone(), row.project_path.clone()).await?;
    }
    let answer = call(client, "project/deleteWorktree", json!({ "input": { "entryId": row.id, "force": force } })).await?;
    // What could not be deleted is no failure to the core here.
    if answer["removed"]["removed"] == false { Err(Refusal::InPart) } else { Ok(()) }
}

/// Takes the folder away that was made for a task of which nothing came. It answers the branch when the folder stays, because something is in it
/// or the core does not let go of it: then the next task can go on there, and the session that has nothing in it is out of the way.
pub async fn take_away(client: Arc<Client>, thread: String, own: Own) -> Option<String> {
    let (branch, worker) = (own.branch.clone()?, Worker::of(&thread, &own));
    for _ in 0..12 {
        let (row, holds) = match look_up(client.clone(), own.entry.clone()).await {
            Ok(looked) => looked,
            Err(Refusal::FolderGone) => return None,
            Err(_) => break,
        };
        // Nor does it go from under another session that came to it.
        if !holds.is_done_with() || !row.shared_session_ids.is_empty() {
            break;
        }
        match remove(&client, &row, worker.as_ref(), false).await {
            Ok(()) => return None,
            // The turn that was stopped is still coming to its end.
            Err(Refusal::Working | Refusal::InUse | Refusal::Commands | Refusal::Held) => tokio::time::sleep(Duration::from_millis(300)).await,
            Err(_) => break,
        }
    }
    if leave(client.clone(), thread.clone(), own.project).await.is_ok() {
        let _ = call(&client, "thread/delete", json!({ "threadId": thread })).await;
    }
    Some(branch)
}

/// Has a session leave its folder, which stays as it is, for that of the project.
pub async fn leave(client: Arc<Client>, thread: String, project: String) -> Answer<()> {
    let status: GitStatus = read("git/status", call(&client, "git/status", json!({ "cwd": project, "skipLineStats": true })).await?)?;
    if status.detached || !status.repository {
        return Err(Refusal::NoBranch);
    }
    call(&client, "thread/selectBranch", json!({ "threadId": thread, "input": { "branch": status.branch } })).await.map(drop)
}

/// The folder of a session is gone: the core forgets it, and the session goes on in the project's folder, or in a new one that is made
/// `again` of its branch.
pub async fn go_on(client: Arc<Client>, worker: Worker, own: Own, again: bool) -> Answer<()> {
    let folder = own.folder;
    let there = tokio::task::spawn_blocking(move || is_there(&folder)).await.unwrap_or(true);
    if there {
        return Err(Refusal::ChangedSince);
    }
    let row = list(&client).await?.into_iter().find(|row| row.id == own.entry).unwrap_or_default();
    // Nothing can be lost with a folder that is not there, and its branch stays when it has commits that are nowhere else.
    if !row.shared_session_ids.is_empty() {
        // The core keeps the entry and the branch of a folder that is gone when the session it was made for is, too. The branch can be
        // had again only once Git has forgotten the folder, so what is left is the project's.
        leave(client, worker.thread, own.project).await?;
        return if again { Err(Refusal::InProjectNow) } else { Ok(()) };
    }
    remove(&client, &row, Some(&worker), true).await?;
    if again {
        let begun =
            call(&client, "thread/selectBranch", json!({ "threadId": worker.thread, "input": { "branch": worker.branch, "confirmLarge": true } })).await;
        // All that was in it was in the project, so the branch went with it, and begins anew there.
        if matches!(begun, Err(Refusal::BranchGone)) {
            let input = json!({ "branch": worker.branch, "create": true, "confirmLarge": true });
            return call(&client, "thread/selectBranch", json!({ "threadId": worker.thread, "input": input })).await.map(drop);
        }
        begun?;
    }
    Ok(())
}

#[allow(clippy::disallowed_methods, reason = "asked beside the window")]
fn is_there(folder: &str) -> bool {
    Path::new(folder).is_dir()
}
