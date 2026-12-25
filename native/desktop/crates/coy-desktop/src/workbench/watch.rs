//! What changes in a folder while it is looked at: the files (`fs/watch`) and what Git says of them (`git/watch`). There is one watch of
//! each kind for a folder, whoever looks at it. [`files`] and [`repository`] give the entity that has it; a view keeps that entity while
//! it is shown and lets go of it when it is not, and with the last holder the watch ends in the core.
//!
//! A watch can be lost: with the connection, with the folder, or because the system has no more of them. It is then made again when the
//! connection or the folder is back or the window comes to the front, and whoever holds it hears [`Change::Anything`], since nobody knows
//! what happened meanwhile. So one rule is enough for a view: read when you begin to hold it, and read again what a change touches.
//!
//! A folder that is not there cannot be watched, so the nearest one above it that is there is, without what is below it ([`Near`]). It costs
//! nothing until something is made there. The same small watch tells when a repository goes, or is made where there was none. What the
//! system does not tell is that a folder went with one above it: that is looked at when the window comes to the front.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::*;
use mixdog_app_server_client::{CallOptions, ClientError, ClientEvent, ConnectionStatus, ProtocolClient, RpcNotification, engine::Client};
use serde_json::{Value, json};
use tokio::sync::{broadcast::error::RecvError, mpsc};

use super::folder::{FilePath, Folder, FolderId};
use super::fs::{Answer, GitStatus, Trouble};
use crate::connection::Core;

/// What happened to the files.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// These were made, written, renamed or removed.
    Files(Rc<HashSet<FilePath>>),
    /// Something may have, and nobody can say what.
    Anything,
}

impl Change {
    /// Whether `path` may say something else now, or be gone: it or a folder on the way to it changed.
    pub fn touches(&self, path: &FilePath) -> bool {
        match self {
            Change::Files(changed) => changed.iter().any(|changed| path.is_within(changed) && !changed.as_str().is_empty() || path == changed),
            Change::Anything => true,
        }
    }

    /// Whether the list of what is in `folder` may be another now.
    pub fn lists_anew(&self, folder: &FilePath) -> bool {
        match self {
            Change::Files(changed) => changed.iter().any(|changed| changed == folder || changed.parent() == folder.as_str()),
            Change::Anything => true,
        }
    }
}

/// The files of a folder, watched. It emits each [`Change`].
pub struct Files {
    folder: Folder,
    all: bool,
    following: Option<Following>,
}

impl EventEmitter<Change> for Files {}

/// Git was asked anew, also when it says the same as before: which files it ignores may be another matter.
pub struct Asked;

impl EventEmitter<Asked> for Repository {}

/// What Git says of a folder, kept up to date. Observe it.
pub struct Repository {
    folder: Folder,
    known: Known,
    /// The folder as Git names it, whose repository's paths begin at `root`.
    real: Option<Arc<str>>,
    following: Option<Following>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Known {
    /// Nothing yet.
    Reading,
    /// The folder is in no repository.
    None,
    /// Git was asked and did not answer.
    Failed(Trouble),
    Status(Arc<GitStatus>),
}

impl Repository {
    pub fn known(&self) -> &Known {
        &self.known
    }

    pub fn status(&self) -> Option<&Arc<GitStatus>> {
        if let Known::Status(status) = &self.known { Some(status) } else { None }
    }

    /// How the workbench names a file that Git names from the root of the repository on.
    pub fn path(&self, git_path: &str) -> FilePath {
        let root = self.status().map(|status| status.root.as_str()).unwrap_or_default();
        path_of(&self.folder, self.real.as_deref(), root, git_path)
    }
}

/// Git follows the links on the way to a folder, and the person and the agent do not: a file is named by their way to it.
fn path_of(folder: &Folder, real: Option<&str>, root: &str, git_path: &str) -> FilePath {
    let whole = format!("{}/{git_path}", root.trim_end_matches('/'));
    let below = real.map(|real| FilePath::new(&Folder::new(real.to_owned(), None), &whole)).filter(|path| !path.is_elsewhere());
    FilePath::new(folder, below.as_ref().map_or(&whole, |path| path.as_str()))
}

/// A task that follows one thing in the core until it is dropped.
struct Following {
    /// Asks it to look again. Its end ends the watch in the core.
    again: mpsc::UnboundedSender<()>,
    _hear: Task<()>,
}

/// The watches that somebody holds.
#[derive(Default)]
struct Watches {
    core: Option<Core>,
    files: HashMap<(FolderId, bool), WeakEntity<Files>>,
    repositories: HashMap<FolderId, WeakEntity<Repository>>,
}

impl Global for Watches {}

/// The watch of the files in a folder and all that are below it.
pub fn files(folder: &Folder, cx: &mut App) -> Entity<Files> {
    watched(folder.clone(), true, cx)
}

/// The watch that hears of `path`: that of its folder, or for a file elsewhere one of the folder that it lies in.
pub fn files_with(folder: &Folder, path: &FilePath, cx: &mut App) -> Entity<Files> {
    if !path.is_elsewhere() {
        return files(folder, cx);
    }
    let parent = if path.parent().is_empty() { "/" } else { path.parent() };
    watched(Folder::new(parent.to_owned(), folder.thread()), false, cx)
}

fn watched(folder: Folder, all: bool, cx: &mut App) -> Entity<Files> {
    let key = (folder.id(), all);
    if let Some(files) = cx.default_global::<Watches>().files.get(&key).and_then(WeakEntity::upgrade) {
        return files;
    }
    let files = cx.new(|_| Files { folder, all, following: None });
    let watches = cx.global_mut::<Watches>();
    watches.files.retain(|_, files| files.upgrade().is_some());
    watches.files.insert(key, files.downgrade());
    files.update(cx, Files::follow);
    files
}

/// What Git says of a folder.
pub fn repository(folder: &Folder, cx: &mut App) -> Entity<Repository> {
    let key = folder.id();
    if let Some(repository) = cx.default_global::<Watches>().repositories.get(&key).and_then(WeakEntity::upgrade) {
        return repository;
    }
    let repository = cx.new(|_| Repository { folder: folder.clone(), known: Known::Reading, real: None, following: None });
    let watches = cx.global_mut::<Watches>();
    watches.repositories.retain(|_, repository| repository.upgrade().is_some());
    watches.repositories.insert(key, repository.downgrade());
    repository.update(cx, Repository::follow);
    repository
}

/// The connection is there, or gone: every watch is made again on the new one.
pub(super) fn set_core(core: Option<Core>, cx: &mut App) {
    // Another window has said so already.
    let same = |before: &Option<Core>| before.as_ref().map(|core| Arc::as_ptr(&core.client)) == core.as_ref().map(|core| Arc::as_ptr(&core.client));
    if same(&cx.default_global::<Watches>().core) {
        return;
    }
    cx.default_global::<Watches>().core = core;
    for files in held(|watches| watches.files.values().cloned().collect(), cx) {
        files.update(cx, Files::follow);
    }
    for repository in held(|watches| watches.repositories.values().cloned().collect(), cx) {
        repository.update(cx, Repository::follow);
    }
}

/// The window is in front again: what could not be watched is looked at.
pub(super) fn look_again(cx: &mut App) {
    for files in held(|watches| watches.files.values().cloned().collect(), cx) {
        files.read(cx).following.iter().for_each(Following::again);
    }
    for repository in held(|watches| watches.repositories.values().cloned().collect(), cx) {
        repository.read(cx).following.iter().for_each(Following::again);
    }
}

fn held<T: 'static>(all: impl FnOnce(&Watches) -> Vec<WeakEntity<T>>, cx: &mut App) -> Vec<Entity<T>> {
    all(cx.default_global::<Watches>()).iter().filter_map(WeakEntity::upgrade).collect()
}

impl Following {
    fn again(&self) {
        let _ = self.again.send(());
    }
}

impl Files {
    fn follow(&mut self, cx: &mut Context<Self>) {
        // The old watch ends before the new one begins to be made.
        self.following = None;
        let Some(core) = cx.global::<Watches>().core.clone() else { return };
        let (again, asked) = mpsc::unbounded_channel();
        let (tell, mut told) = mpsc::unbounded_channel();
        drop(core.spawn(follow_files(core.client.clone(), self.folder.path().to_owned(), self.all, asked, tell)));
        let _hear = cx.spawn(async move |this, cx| {
            while let Some(first) = told.recv().await {
                let mut paths = Some(HashSet::new());
                for batch in std::iter::once(first).chain(std::iter::from_fn(|| told.try_recv().ok())) {
                    match (&mut paths, batch) {
                        (Some(paths), Some(batch)) => paths.extend(batch),
                        _ => paths = None,
                    }
                }
                let heard = this.update(cx, |this, cx| {
                    let change = match paths {
                        Some(paths) => Change::Files(Rc::new(paths.iter().map(|path| FilePath::new(&this.folder, path)).collect())),
                        None => {
                            // The core does not say when a repository goes with its folder.
                            let repository = cx.global::<Watches>().repositories.get(&this.folder.id()).and_then(WeakEntity::upgrade);
                            if let Some(following) = repository.as_ref().and_then(|repository| repository.read(cx).following.as_ref()) {
                                following.again();
                            }
                            Change::Anything
                        }
                    };
                    cx.emit(change);
                });
                if heard.is_err() {
                    break;
                }
            }
        });
        self.following = Some(Following { again, _hear });
    }
}

impl Repository {
    fn follow(&mut self, cx: &mut Context<Self>) {
        self.following = None;
        let Some(core) = cx.global::<Watches>().core.clone() else { return };
        let (again, asked) = mpsc::unbounded_channel();
        let (tell, mut told) = mpsc::unbounded_channel();
        drop(core.spawn(follow_repository(core.client.clone(), self.folder.path().to_owned(), asked, tell)));
        let _hear = cx.spawn(async move |this, cx| {
            while let Some(first) = told.recv().await {
                let Some(answer) = std::iter::once(first).chain(std::iter::from_fn(|| told.try_recv().ok())).last() else { break };
                let heard = this.update(cx, |this, cx| {
                    let (known, real) = match answer {
                        Ok((status, real)) if status.repository => (Known::Status(Arc::new(status)), real),
                        Ok(_) | Err(Trouble::NoRepository) => (Known::None, None),
                        Err(trouble) => (Known::Failed(trouble), None),
                    };
                    if this.known != known {
                        (this.known, this.real) = (known, real);
                        cx.notify();
                    }
                    cx.emit(Asked);
                });
                if heard.is_err() {
                    break;
                }
            }
        });
        self.following = Some(Following { again, _hear });
    }
}

/// The absolute paths of a batch; `None` for anything.
type Batch = Option<Vec<String>>;

/// What a batch does to its watch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    Holds,
    /// The folder went, or another came in its place, which the watch does not see.
    Gone,
    /// The core has ended it, because somebody wants to have the folder for himself.
    Lost,
}

/// What a notification says of the watch `id` of `folder`; `None` when it is about something else.
fn batch_of(notification: &RpcNotification, id: &str, folder: &str) -> Option<(Batch, After)> {
    let params = notification.params.as_ref().filter(|params| notification.method == "fs/changed" && params["watchId"] == id)?;
    let paths: Vec<String> = params["changedPaths"].as_array().into_iter().flatten().filter_map(|path| path.as_str().map(str::to_owned)).collect();
    let kind = params["kind"].as_str().unwrap_or_default();
    Some(match kind {
        "lost" => (None, After::Lost),
        "overflow" => (None, After::Holds),
        "removed" | "renamed" if paths.iter().any(|path| path == folder.trim_end_matches(['/', '\\'])) => (None, After::Gone),
        _ => (Some(paths), After::Holds),
    })
}

/// Watches a folder until nobody asks any more.
async fn follow_files(client: Arc<Client>, path: String, all: bool, mut asked: mpsc::UnboundedReceiver<()>, tell: mpsc::UnboundedSender<Batch>) {
    let mut events = client.events();
    let mut watch: Option<String> = None;
    let mut near = Near::default();
    let mut make = true;
    // Whoever begins to hold a watch reads for itself, so the first one tells nothing.
    let mut tells = false;
    loop {
        if std::mem::take(&mut make) {
            watch = watch_folder(&client, &path, all).await;
            if watch.is_none() {
                near.look(&client, above(&path)).await;
                // It may have come before that watch was made.
                watch = watch_folder(&client, &path, all).await;
            }
            if watch.is_some() {
                near.end(&client).await;
            }
            if std::mem::replace(&mut tells, true) && tell.send(None).is_err() {
                break;
            }
        }
        tokio::select! {
            question = asked.recv() => match question {
                Some(()) => {
                    // When a folder above it gets another name, the watch goes along with what is watched and says nothing.
                    if watch.is_some() && real_path(&path).await.is_none() {
                        end_watch(&client, watch.take()).await;
                    }
                    make = watch.is_none();
                }
                None => break,
            },
            event = events.recv() => match event {
                Ok(ClientEvent::Notification(notification)) => {
                    if near.tells(&notification, &path, true) {
                        make = watch.is_none();
                        continue;
                    }
                    let Some((batch, after)) = watch.as_deref().and_then(|id| batch_of(&notification, id, &path)) else { continue };
                    if after != After::Holds {
                        end_watch(&client, watch.take()).await;
                        // The answer to that says that something happened.
                        make = after == After::Gone;
                        if make {
                            continue;
                        }
                    }
                    if tell.send(batch).is_err() {
                        break;
                    }
                }
                // The watches went with the connection that they were made on.
                Ok(ClientEvent::Status(ConnectionStatus::Ready { .. })) => (watch, near, make) = (None, Near::default(), true),
                Err(RecvError::Lagged(_)) => if tell.send(None).is_err() { break },
                Err(RecvError::Closed) => return,
                Ok(_) => {}
            }
        }
    }
    end_watch(&client, watch).await;
    near.end(&client).await;
}

/// Watches a folder, and says by which name; `None` when it cannot be watched.
async fn watch_folder(client: &Client, path: &str, all: bool) -> Option<String> {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let id = format!("coy-desktop-{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
    let params = json!({ "watchId": id, "path": path, "recursive": all });
    let made = open(client, "fs/watch", params, format!("fs:{id}")).await;
    made.inspect_err(|error| log::info!("a folder cannot be watched: {error}")).ok().map(|()| id)
}

async fn end_watch(client: &Client, id: Option<String>) {
    close(client, id.map(|id| ("fs/unwatch", json!({ "watchId": id }), format!("fs:{id}")))).await;
}

/// The folders on the way to this one, the nearest first.
fn above(folder: &str) -> impl Iterator<Item = &str> {
    let root = |folder: &str| folder.is_empty() || folder.ends_with(':');
    std::iter::successors(Some(folder.trim_end_matches(['/', '\\'])), |folder| Some(&folder[..folder.rfind(['/', '\\'])?]))
        .skip(1)
        .map(move |above| if root(above) { &folder[..above.len() + 1] } else { above })
}

/// The watch of the nearest folder that is there, without what is below it, for something that is not there yet, or that may go.
#[derive(Default)]
struct Near {
    /// Its name in the core, and the folder.
    watch: Option<(String, String)>,
}

impl Near {
    /// Watches the first of these folders that is there.
    async fn look(&mut self, client: &Client, folders: impl Iterator<Item = &str>) {
        for folder in folders {
            if self.watch.as_ref().is_some_and(|(_, watched)| watched == folder) {
                return;
            }
            if let Some(id) = watch_folder(client, folder, false).await {
                self.end(client).await;
                self.watch = Some((id, folder.to_owned()));
                return;
            }
        }
    }

    /// The folder itself could not be watched, most likely because it is not there.
    fn is_above(&self, folder: &str) -> bool {
        self.watch.as_ref().is_some_and(|(_, watched)| watched != folder)
    }

    async fn end(&mut self, client: &Client) {
        end_watch(client, self.watch.take().map(|(id, _)| id)).await;
    }

    /// Whether something happened that `folder` may have come with, or gone, or a repository in it. While one is followed it is no news that
    /// something was written to it: Git does that whenever it is asked. After this the watch may be of a folder that is gone itself, and is
    /// to be looked for again.
    fn tells(&mut self, notification: &RpcNotification, folder: &str, followed: bool) -> bool {
        let Some((id, watched)) = &self.watch else { return false };
        let Some((batch, after)) = batch_of(notification, id, watched) else { return false };
        if after != After::Holds {
            self.watch = None;
            return true;
        }
        let written = notification.params.as_ref().is_some_and(|params| params["kind"] == "modified");
        let repository = format!("{}/.git", folder.trim_end_matches(['/', '\\']));
        let leads = |changed: &String| leads_to(changed, folder) || !(followed && written) && leads_to(changed, &repository);
        batch.is_none_or(|paths| paths.iter().any(leads))
    }
}

/// Whether `folder` is what has changed, or lies in it.
fn leads_to(changed: &str, folder: &str) -> bool {
    !FilePath::new(&Folder::new(changed.to_owned(), None), folder).is_elsewhere()
}

/// The status that a notification brings on this feed, still as it came.
fn status_of<'a>(notification: &'a RpcNotification, root: &str) -> Option<&'a Value> {
    let params = notification.params.as_ref()?;
    match notification.method.as_str() {
        "feed/snapshot" if params["feedId"].as_str()?.strip_prefix("git:") == Some(root) => Some(&params["state"]),
        "git/status/updated" if params["key"] == root => Some(&params["value"]),
        _ => None,
    }
}

type Told = Answer<(GitStatus, Option<Arc<str>>)>;

async fn status(client: &Client, folder: &str) -> Answer<GitStatus> {
    let answer = client.call_raw("git/status", json!({ "cwd": folder }), CallOptions::default()).await.map_err(|error| Trouble::of(&error))?;
    serde_json::from_value(answer).map_err(|error| Trouble::unread("git/status", &error))
}

/// Follows what Git says of a folder until nobody asks any more.
async fn follow_repository(client: Arc<Client>, folder: String, mut asked: mpsc::UnboundedReceiver<()>, tell: mpsc::UnboundedSender<Told>) {
    let mut events = client.events();
    // The root that the feed is named by, while there is one.
    let mut watch: Option<String> = None;
    let mut near = Near::default();
    let mut make = true;
    let mut real: Option<Arc<str>> = None;
    loop {
        if std::mem::take(&mut make) {
            // Before it is asked, so that nothing is missed that happens right after the answer.
            near.look(&client, std::iter::once(folder.as_str()).chain(above(&folder))).await;
            let mut read = status(&client, &folder).await;
            if matches!(&read, Ok(status) if watch.as_ref().is_some_and(|root| *root != status.root)) {
                // It is gone, or another one is there now.
                close(&client, watch.take().map(|root| ("git/unwatch", json!({ "cwd": folder }), format!("git:{root}")))).await;
            }
            if let Ok(status) = &read
                && status.repository
                && watch.is_none()
            {
                real = real_path(&folder).await;
                match open(&client, "git/watch", json!({ "cwd": folder }), format!("git:{}", status.root)).await {
                    Ok(()) => watch = Some(status.root.clone()),
                    Err(error) => log::info!("a repository cannot be watched: {error}"),
                }
            }
            // To Git a folder that is gone is one without a repository. One that is there may only be impossible to watch.
            if matches!(&read, Ok(status) if !status.repository) && real_path(&folder).await.is_none() {
                // It went with a folder above it, of which its own watch says nothing.
                if !near.is_above(&folder) {
                    near.end(&client).await;
                    near.look(&client, above(&folder)).await;
                }
                read = Err(Trouble::Missing);
            }
            if tell.send(read.map(|status| (status, real.clone()))).is_err() {
                break;
            }
        }
        tokio::select! {
            question = asked.recv() => match question {
                // One question for all that were asked meanwhile.
                Some(()) => {
                    while asked.try_recv().is_ok() {}
                    make = true;
                }
                None => break,
            },
            event = events.recv() => match event {
                Ok(ClientEvent::Notification(notification)) => {
                    if near.tells(&notification, &folder, watch.is_some()) {
                        make = true;
                        continue;
                    }
                    let Some(value) = watch.as_deref().and_then(|root| status_of(&notification, root)) else { continue };
                    match serde_json::from_value::<GitStatus>(value.clone()) {
                        Ok(status) if status.repository => if tell.send(Ok((status, real.clone()))).is_err() { break },
                        // It was too long for a notification, or there is no repository any more. The feed says that also when the core was
                        // kept from looking, by a connection that was lost, and then nothing corrects it until something changes.
                        _ => make = true,
                    }
                }
                Ok(ClientEvent::Status(ConnectionStatus::Ready { .. })) => (watch, near, make) = (None, Near::default(), true),
                Err(RecvError::Lagged(_)) => make = true,
                Err(RecvError::Closed) => return,
                Ok(_) => {}
            }
        }
    }
    close(&client, watch.map(|root| ("git/unwatch", json!({ "cwd": folder }), format!("git:{root}")))).await;
    near.end(&client).await;
}

/// Where the links on the way to `folder` lead.
#[allow(clippy::disallowed_methods, reason = "asked on a thread for what waits")]
async fn real_path(folder: &str) -> Option<Arc<str>> {
    let folder = folder.to_owned();
    let real = tokio::task::spawn_blocking(move || std::fs::canonicalize(folder)).await.ok()?.ok()?;
    Some(real.to_string_lossy().trim_start_matches(r"\\?\").into())
}

/// Makes a watch and hears its feed: the client hands on what comes on a feed only when it was asked for by its name.
async fn open(client: &Client, method: &str, params: Value, feed: String) -> Result<(), ClientError> {
    let subscribed = async || {
        client.call_raw(method, params.clone(), CallOptions::default()).await?;
        client.call_raw("feed/subscribe", json!({ "feedId": feed }), CallOptions::default()).await.map(drop)
    };
    match subscribed().await {
        // The core may be taking away the feed of somebody else who has just gone, as when two windows lose their connections, and this one with
        // it. The next one is there to stay.
        Err(ClientError::Rpc(error)) if error.data.as_ref().is_some_and(|data| data["path"] == "feedId") => subscribed().await,
        answer => answer,
    }
}

/// Ends a watch: first the feed, so that the client looks for nothing more on it.
async fn close(client: &Client, watch: Option<(&'static str, Value, String)>) {
    let Some((method, params, feed)) = watch else { return };
    for (method, params) in [("feed/unsubscribe", json!({ "feedId": feed })), (method, params)] {
        if let Err(error) = client.call_raw(method, params, CallOptions::default()).await {
            log::debug!("{method}: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    // GPUI has a `test` of its own among the names that come with `super::*`.
    use std::prelude::v1::test;

    use super::*;
    use crate::connection::tests::{answered, connected};

    fn notification(method: &str, params: Value) -> RpcNotification {
        serde_json::from_value(json!({ "method": method, "params": params })).unwrap()
    }

    #[test]
    fn a_change_touches_a_file_by_every_folder_on_its_way() {
        let folder = Folder::new("/w/demo", None);
        let path = |path: &str| FilePath::new(&folder, path);
        let change = |paths: &[&str]| Change::Files(Rc::new(paths.iter().map(|it| path(it)).collect()));
        assert!(change(&["/w/demo/src/a.rs"]).touches(&path("src/a.rs")));
        assert!(change(&["/w/demo/src"]).touches(&path("src/a.rs")), "the folder was renamed or removed");
        assert!(!change(&["/w/demo/src/b.rs", "/w/demo/sr"]).touches(&path("src/a.rs")));
        assert!(change(&["/w/demo/src/a.rs"]).lists_anew(&path("src")) && !change(&["/w/demo/src/a.rs"]).lists_anew(&path("")));
        assert!(change(&["/w/demo/a.rs"]).lists_anew(&path("")) && change(&["/w/demo/src"]).lists_anew(&path("src")));
        assert!(Change::Anything.touches(&path("x")) && Change::Anything.lists_anew(&path("x")));
    }

    #[test]
    fn a_file_of_a_repository_is_named_by_the_way_that_the_person_went() {
        let path =
            |folder: &str, real: Option<&str>, root: &str, file: &str| path_of(&Folder::new(folder.to_owned(), None), real, root, file).as_str().to_owned();
        assert_eq!(path("/w/demo", Some("/w/demo"), "/w/demo", "src/a.rs"), "src/a.rs");
        assert_eq!(path("/w/demo/sub", Some("/w/demo/sub"), "/w/demo", "sub/b.txt"), "b.txt", "the repository begins higher up");
        assert_eq!(path("/w/demo/sub", Some("/w/demo/sub"), "/w/demo", "a.rs"), "/w/demo/a.rs");
        assert_eq!(path("/link", Some("/w/demo"), "/w/demo", "src/a.rs"), "src/a.rs", "the folder is a link");
        assert_eq!(path("/w/demo", None, "/w/demo", "a.rs"), "a.rs");
    }

    #[test]
    fn a_batch_belongs_to_its_watch() {
        let changed = |kind: &str, paths: Value| notification("fs/changed", json!({ "watchId": "w1", "changedPaths": paths, "kind": kind }));
        assert_eq!(batch_of(&changed("modified", json!(["/w/a"])), "w1", "/w"), Some((Some(vec!["/w/a".to_owned()]), After::Holds)));
        assert_eq!(batch_of(&changed("modified", json!(["/w/a"])), "w2", "/w"), None);
        assert_eq!(batch_of(&changed("overflow", json!([])), "w1", "/w"), Some((None, After::Holds)));
        assert_eq!(batch_of(&changed("lost", json!([])), "w1", "/w"), Some((None, After::Lost)));
        assert_eq!(batch_of(&changed("removed", json!(["/w", "/w/a"])), "w1", "/w/"), Some((None, After::Gone)));
        let snapshot = notification("feed/snapshot", json!({ "feedId": "git:/w", "state": { "repository": true } }));
        assert!(status_of(&snapshot, "/w").is_some() && status_of(&snapshot, "/w2").is_none());
        assert!(status_of(&notification("feed/snapshot", json!({ "feedId": "fs:/w", "state": {} })), "/w").is_none());
    }

    /// The method and the params of the next call, which is answered as a subscription.
    async fn subscribed(conn: &mixdog_app_server_client::mock::MockConn) -> (String, Value) {
        answered(conn, json!({ "subscription": { "id": "s", "mode": "snapshot", "epoch": "e", "startSeq": 1, "liveSeq": 1 } })).await
    }

    /// A folder that is there. Where one is not, that is looked at on the disk.
    fn there() -> String {
        std::env::temp_dir().to_string_lossy().trim_end_matches(['/', '\\']).to_owned()
    }

    #[tokio::test]
    async fn a_repository_that_is_gone_is_told_when_somebody_asks_again() {
        let (client, conn, _) = connected().await;
        let (again, asked) = mpsc::unbounded_channel();
        let (tell, mut told) = mpsc::unbounded_channel();
        let there = there();
        tokio::spawn(follow_repository(client, there.clone(), asked, tell));
        let is = |repository: bool, root: &str| json!({ "repository": repository, "root": root, "files": [] });
        let (method, params) = subscribed(&conn).await;
        assert_eq!((method.as_str(), &params["path"], &params["recursive"]), ("fs/watch", &json!(there), &json!(false)));
        assert_eq!(subscribed(&conn).await.0, "feed/subscribe");
        assert_eq!(answered(&conn, is(true, "/w/demo")).await, ("git/status".to_owned(), json!({ "cwd": there })));
        assert_eq!(subscribed(&conn).await.0, "git/watch");
        assert_eq!(subscribed(&conn).await, ("feed/subscribe".to_owned(), json!({ "feedId": "git:/w/demo" })), "named by the root");
        assert!(told.recv().await.unwrap().unwrap().0.repository);
        // After a lost connection the feed says that there is none, and there is.
        let feed = json!({ "id": "git:/w/demo", "epoch": "e", "seq": 1 });
        conn.server_send(&json!({ "method": "feed/snapshot", "params": { "feedId": "git:/w/demo", "state": is(false, "") }, "feed": feed }));
        assert_eq!(answered(&conn, is(true, "/w/demo")).await.0, "git/status");
        assert!(told.recv().await.unwrap().unwrap().0.repository);
        again.send(()).unwrap();
        assert_eq!(answered(&conn, is(false, "")).await.0, "git/status");
        assert_eq!(answered(&conn, json!({})).await.0, "feed/unsubscribe");
        assert_eq!(answered(&conn, json!({})).await.0, "git/unwatch");
        assert!(!told.recv().await.unwrap().unwrap().0.repository);
    }

    #[tokio::test]
    async fn a_feed_that_goes_with_somebody_else_is_asked_for_once_more() {
        let (client, conn, _) = connected().await;
        let opening = tokio::spawn(async move { open(&client, "git/watch", json!({ "cwd": "/w" }), "git:/w".into()).await.is_ok() });
        assert_eq!(answered(&conn, json!({})).await.0, "git/watch");
        let call = crate::connection::tests::sent(&conn).await;
        let data = json!({ "reason": "invalidParams", "path": "feedId", "expected": "the id of a live scoped feed" });
        conn.server_send(&json!({ "id": call["id"], "error": { "code": -32602, "message": "invalidParams", "data": data } }));
        assert_eq!((answered(&conn, json!({})).await.0, subscribed(&conn).await.0), ("git/watch".to_owned(), "feed/subscribe".to_owned()));
        assert!(opening.await.unwrap());
    }

    #[tokio::test]
    async fn a_watch_begins_with_its_feed_and_ends_with_its_holder() {
        let (client, conn, _) = connected().await;
        let (again, asked) = mpsc::unbounded_channel();
        let (tell, mut told) = mpsc::unbounded_channel();
        let there = there();
        let following = tokio::spawn(follow_files(client, there.clone(), true, asked, tell));
        let (method, params) = subscribed(&conn).await;
        assert_eq!((method.as_str(), &params["path"], &params["recursive"]), ("fs/watch", &json!(there), &json!(true)));
        let id = params["watchId"].as_str().unwrap().to_owned();
        let (method, params) = subscribed(&conn).await;
        assert_eq!((method.as_str(), &params["feedId"]), ("feed/subscribe", &json!(format!("fs:{id}"))));
        // There is nothing to look at again while the watch holds.
        again.send(()).unwrap();
        let changed = json!({ "watchId": id, "changedPaths": ["/w/a"], "kind": "modified" });
        conn.server_send(&json!({ "method": "fs/changed", "params": changed, "feed": { "id": format!("fs:{id}"), "epoch": "e", "seq": 1 } }));
        assert_eq!(told.recv().await, Some(Some(vec!["/w/a".to_owned()])));
        drop(again);
        assert_eq!(answered(&conn, json!({})).await.0, "feed/unsubscribe");
        assert_eq!(answered(&conn, json!({})).await, ("fs/unwatch".to_owned(), json!({ "watchId": id })));
        following.await.unwrap();
    }

    /// Refuses the next call, as the core does for a folder that is not there.
    async fn refused(conn: &mixdog_app_server_client::mock::MockConn) -> Value {
        let call = crate::connection::tests::sent(conn).await;
        let data = json!({ "reason": "domainError", "domain": "workspace", "code": "ENOENT", "message": "ENOENT: no such file or directory" });
        conn.server_send(&json!({ "id": call["id"], "error": { "code": -32600, "message": "domainError", "data": data } }));
        call["params"]["path"].clone()
    }

    /// What the core tells of the watch with this name.
    fn tells(conn: &mixdog_app_server_client::mock::MockConn, id: &str, seq: u64, kind: &str, paths: &[&str]) {
        let changed = json!({ "watchId": id, "changedPaths": paths, "kind": kind });
        conn.server_send(&json!({ "method": "fs/changed", "params": changed, "feed": { "id": format!("fs:{id}"), "epoch": "e", "seq": seq } }));
    }

    #[tokio::test]
    async fn a_folder_that_comes_back_is_watched_without_being_asked_for_all_the_time() {
        let (client, conn, _) = connected().await;
        let (_again, asked) = mpsc::unbounded_channel();
        let (tell, mut told) = mpsc::unbounded_channel();
        tokio::spawn(follow_files(client, "/w/gone/demo".to_owned(), true, asked, tell));
        assert_eq!([refused(&conn).await, refused(&conn).await], [json!("/w/gone/demo"), json!("/w/gone")]);
        let (_, near) = subscribed(&conn).await;
        assert_eq!((&near["path"], &near["recursive"]), (&json!("/w"), &json!(false)));
        assert_eq!(subscribed(&conn).await.0, "feed/subscribe");
        assert_eq!(refused(&conn).await, json!("/w/gone/demo"), "it may have come meanwhile");
        let id = near["watchId"].as_str().unwrap();
        // Something else happens there, then the folder on the way is made with all that is in it.
        tells(&conn, id, 1, "modified", &["/w/other"]);
        tells(&conn, id, 2, "renamed", &["/w/away", "/w/gone"]);
        let (_, params) = subscribed(&conn).await;
        assert_eq!((&params["path"], &params["recursive"]), (&json!("/w/gone/demo"), &json!(true)));
        assert_eq!(subscribed(&conn).await.0, "feed/subscribe");
        assert_eq!(answered(&conn, json!({})).await.0, "feed/unsubscribe");
        assert_eq!(answered(&conn, json!({})).await, ("fs/unwatch".to_owned(), json!({ "watchId": id })), "the small watch has done its work");
        assert_eq!(told.recv().await, Some(None), "nobody knows what is in it");
    }

    /// The core goes on watching such a folder under its old name, and answers as if nothing had happened.
    #[tokio::test]
    async fn a_folder_that_went_with_the_one_above_it_is_told_when_somebody_asks_again() {
        let gone = format!("{}/coy-no-such-folder/demo", there());
        let above = format!("{}/coy-no-such-folder", there());
        let ended = async |conn: &mixdog_app_server_client::mock::MockConn| {
            assert_eq!(answered(conn, json!({})).await.0, "feed/unsubscribe");
            assert_eq!(answered(conn, json!({})).await.0, "fs/unwatch");
        };

        let (client, conn, _) = connected().await;
        let (again, asked) = mpsc::unbounded_channel();
        let (tell, mut told) = mpsc::unbounded_channel();
        tokio::spawn(follow_files(client, gone.clone(), true, asked, tell));
        assert_eq!((subscribed(&conn).await.1["path"].clone(), subscribed(&conn).await.0.as_str()), (json!(gone), "feed/subscribe"));
        again.send(()).unwrap();
        ended(&conn).await;
        assert_eq!([refused(&conn).await, refused(&conn).await], [json!(gone), json!(above)]);
        assert_eq!((subscribed(&conn).await.1["path"].clone(), subscribed(&conn).await.0.as_str()), (json!(there()), "feed/subscribe"));
        assert_eq!(refused(&conn).await, json!(gone));
        assert_eq!(told.recv().await, Some(None));

        let (client, conn, _) = connected().await;
        let (_again, asked) = mpsc::unbounded_channel();
        let (tell, mut told) = mpsc::unbounded_channel();
        tokio::spawn(follow_repository(client, gone.clone(), asked, tell));
        assert_eq!((subscribed(&conn).await.1["path"].clone(), subscribed(&conn).await.0.as_str()), (json!(gone), "feed/subscribe"));
        assert_eq!(answered(&conn, json!({ "repository": false })).await.0, "git/status");
        ended(&conn).await;
        assert_eq!(refused(&conn).await, json!(above));
        assert_eq!((subscribed(&conn).await.1["path"].clone(), subscribed(&conn).await.0.as_str()), (json!(there()), "feed/subscribe"));
        assert_eq!(told.recv().await.unwrap().unwrap_err(), Trouble::Missing, "and not that it is in no repository");
    }

    #[test]
    fn a_repository_is_looked_for_when_its_place_changes() {
        let changed = |kind: &str, path: &str| notification("fs/changed", json!({ "watchId": "n", "changedPaths": [path], "kind": kind }));
        let tells =
            |kind: &str, path: &str, followed: bool| Near { watch: Some(("n".into(), "/w/demo".into())) }.tells(&changed(kind, path), "/w/demo", followed);
        assert!(tells("modified", "/w/demo/.git", false), "git init");
        assert!(!tells("modified", "/w/demo/.git", true), "Git writes there when it is asked");
        assert!(tells("removed", "/w/demo/.git", true) && tells("renamed", "/w/demo", true));
        assert!(!tells("modified", "/w/demo/a.rs", false) && !tells("removed", "/w/demo/.gitignore", true));
    }

    #[test]
    fn the_folders_on_the_way_are_known() {
        let ways = |folder: &str| above(folder).map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(ways("/w/demo/sub/"), ["/w/demo", "/w", "/"]);
        assert_eq!(ways("C:\\w\\demo"), ["C:\\w", "C:\\"]);
        assert_eq!(ways("/"), [""; 0]);
    }
}
