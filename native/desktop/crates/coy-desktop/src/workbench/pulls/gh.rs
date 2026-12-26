//! What is asked of GitHub, by way of the core and its `gh`: each question as the calls that it takes, and each refusal as a kind that has words
//! of its own or is told in GitHub's. What the core does, tried against it on 2026-12-26 with a stand-in for `gh`:
//! - `github/pr/view`, the lists, a checkout and a new request are of the repository that `gh` finds for the folder, and `github/request` is of the
//!   one that it is told. So the address of a request is held against the repository that a change would go to ([`look`]).
//! - `github/pr/view` is one start of `gh` and says the commit, the state and how many checks there are of each kind; the list of the checks is two
//!   for each hundred, and the lists of requests are four together. How often they are asked for is said in `follow.rs`.
//! - Only `github/request` is refused while GitHub is switched off in Coy. The lists come all the same, so the switch is asked for.
//! - Behind each refusal of a change it puts that the change was not tried again. That is true of all of them, and is left out.
//! - The checks are those that GitHub has as runs. What another service reports in the older way is only in the numbers.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui_kit::{App, SharedString};
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, engine::Client};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::super::changes_view::git;
use super::super::folder::Folder;
use super::super::fs::{GitStatus, Trouble};
use super::follow::Follow;
use super::model::{Category, Check, CheckRun, Detail, Entry, File, Repo, Tally, Way, address, in_order};
use crate::connection::Core;
use crate::strings::t;

/// How many things of a list GitHub gives at once, and how many pages are read. More than three thousand files it gives of no request.
pub const PAGE: usize = 100;
pub const FILE_PAGES: usize = 30;
const CHECK_PAGES: usize = 10;

/// Why something is not known or was not done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// GitHub's program is not on this computer.
    NoGh,
    SignIn,
    /// The folder belongs to no repository on GitHub.
    NoRemote,
    /// GitHub is switched off in Coy; `fixed` when an environment variable does it.
    Off {
        fixed: bool,
    },
    NoAnswer,
    /// GitHub takes no more questions for a while.
    TooOften,
    /// There is no such request, or the person may not see it.
    Gone,
    NoAccess,
    /// Something was pushed since the request was looked at.
    Moved,
    /// Something else of what the person has agreed to is not so any more.
    Changed,
    /// What GitHub said of the request did not fit together, because it is changing.
    Unsteady,
    /// Another branch than that of the form is checked out.
    OtherBranch,
    /// The repository does not allow this way to merge.
    NotThisWay,
    /// The branch has a request already.
    Exists,
    NoCommits,
    /// The change was sent, and no answer came.
    Unsure,
    /// GitHub's program could not be installed, for this reason in the core's words.
    NotInstalled(SharedString),
    /// It was, and the core does not find it.
    NotFoundYet,
    /// Git refused, or the core.
    Git(git::Refusal),
    /// In GitHub's words.
    Said(SharedString),
}

const NOT_TRIED_AGAIN: &str = "The write was not retried. Check the remote state before trying again.";

impl Refusal {
    pub fn of(error: &ClientError) -> Refusal {
        let data = if let ClientError::Rpc(body) = error { body.data.as_ref() } else { None };
        data.and_then(Refusal::told).unwrap_or_else(|| Refusal::Git(git::Refusal::of(error)))
    }

    /// `gh` has no codes, so what it prints is looked at. It speaks English whatever the system does.
    fn told(data: &Value) -> Option<Refusal> {
        let message = data["message"].as_str().unwrap_or_default();
        let is_change = message.contains(NOT_TRIED_AGAIN);
        let message = message.replace(NOT_TRIED_AGAIN, "");
        let says = |words: &str| message.contains(words);
        let status = |rest: &str| rest.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u16>().ok();
        let http = message.split("HTTP ").skip(1).filter_map(status).max();
        let refused = matches!(http, Some(400..=499)) || says("GraphQL:");
        Some(match data["code"].as_str().unwrap_or_default() {
            "FEATURE_DISABLED" => Refusal::Off { fixed: false },
            "INSTALL_UNSUPPORTED" | "INSTALL_UNAVAILABLE" | "INSTALL_FAILED" => Refusal::NotInstalled(message.trim().to_owned().into()),
            "INSTALL_NOT_VISIBLE" => Refusal::NotFoundYet,
            _ if is_change && http.is_some_and(|code| code >= 500) => Refusal::Unsure,
            _ if says("GitHub CLI is not installed") => Refusal::NoGh,
            // It advises to sign in there as well, so it comes first.
            _ if says("no git remotes found") || says("point to a known GitHub host") => Refusal::NoRemote,
            _ if says("gh auth login") || says("Bad credentials") || says("(HTTP 401)") => Refusal::SignIn,
            _ if says("but its response was unreadable") => Refusal::Unsure,
            _ if says("rate limit") => Refusal::TooOften,
            _ if says("Head branch was modified") || says("(HTTP 409)") => Refusal::Moved,
            _ if says("not allowed on this repository") => Refusal::NotThisWay,
            _ if says("already exists") && says("pull request") => Refusal::Exists,
            _ if says("No commits between") => Refusal::NoCommits,
            _ if says("Could not resolve to a") || says("(HTTP 404)") => Refusal::Gone,
            _ if says("Resource not accessible") || says("Must have admin rights") || says("must have push access") || says("(HTTP 403)") => Refusal::NoAccess,
            _ if !is_change && (says("error connecting to") || says("did not answer within") || says("i/o timeout") || says("no such host")) => {
                Refusal::NoAnswer
            }
            code if is_change || code == "COMMAND_FAILED" && data["domain"] == "github" => {
                // A checkout is done by Git, which has its own reasons.
                match git::Refusal::told(data) {
                    Some(refusal) => Refusal::Git(refusal),
                    None if says("not a git repository") => Refusal::Git(git::Refusal::Other(Trouble::NoRepository)),
                    None if is_change && !refused => Refusal::Unsure,
                    None => Refusal::Said(bare(&message).into()),
                }
            }
            _ => return None,
        })
    }

    /// One sentence for the person, and what GitHub said when there is more to it.
    pub fn words(&self, cx: &App) -> (SharedString, Option<SharedString>) {
        match self {
            Refusal::Git(refusal) => refusal.words(cx),
            Refusal::Said(said) | Refusal::NotInstalled(said) => (t(cx, self.key()), Some(said.clone()).filter(|said| !said.is_empty())),
            _ => (t(cx, self.key()), None),
        }
    }

    /// As long as this is so, nothing can be done with GitHub here.
    pub fn is_of_setup(&self) -> bool {
        matches!(self, Refusal::NoGh | Refusal::SignIn | Refusal::NoRemote | Refusal::Off { .. })
    }

    /// It may be otherwise in a while, without anybody doing something about it.
    pub fn may_pass(&self) -> bool {
        match self {
            Refusal::NoAnswer | Refusal::TooOften | Refusal::Unsteady | Refusal::Unsure | Refusal::Said(_) => true,
            Refusal::Git(git::Refusal::Other(trouble)) => matches!(trouble, Trouble::Unreachable | Trouble::Unknown | Trouble::Busy),
            _ => false,
        }
    }

    /// Of a change: nobody knows whether it was made.
    pub fn is_lost(&self) -> bool {
        matches!(self, Refusal::Unsure | Refusal::Git(git::Refusal::Other(Trouble::Unreachable | Trouble::Unknown)))
    }

    pub fn is_unreachable(&self) -> bool {
        matches!(self, Refusal::Git(git::Refusal::Other(Trouble::Unreachable)))
    }

    /// Its sentence, for one of those that are GitHub's.
    pub fn key(&self) -> &'static str {
        match self {
            Refusal::NoGh => "Coy needs GitHub CLI, GitHub's own program, to show pull requests. It is not installed.",
            Refusal::SignIn => "Sign in to GitHub to see the pull requests of this folder.",
            Refusal::NoRemote => "This folder belongs to no repository on GitHub.",
            Refusal::Off { fixed: false } => "GitHub is switched off in Coy. While it is on, the agents can use it as well.",
            Refusal::Off { fixed: true } => "The environment variable COY_FEATURE_GIT switches GitHub off in Coy.",
            Refusal::NoAnswer => "GitHub does not answer. Check the network connection.",
            Refusal::TooOften => "GitHub takes no more requests from this account for now. Try again later.",
            Refusal::Gone => "GitHub does not have this pull request, or you may not see it.",
            Refusal::NoAccess => "Your GitHub account may not do this in this repository.",
            Refusal::Moved => "Something was pushed since you looked, so nothing was merged. Below is how it stands now.",
            Refusal::Changed => "The pull request has changed since you were asked, so nothing was merged. Below is how it stands now.",
            Refusal::Unsteady => "The pull request is changing right now. Try again in a moment.",
            Refusal::OtherBranch => "Another branch is checked out now. Switch back to this one to open its pull request.",
            Refusal::NotThisWay => "This repository does not allow this way to merge. Choose another one in the menu.",
            Refusal::Exists => "This branch already has a pull request.",
            Refusal::NoCommits => "The branch has no new commits for a pull request.",
            Refusal::Unsure => "The connection was lost. It is not known whether the change was made.",
            Refusal::NotInstalled(_) => "GitHub CLI could not be installed. Get it from its page instead.",
            Refusal::NotFoundYet => "GitHub CLI is installed, but Coy does not find it yet. Quit Coy and start it again.",
            Refusal::Said(_) => "GitHub could not do it.",
            Refusal::Git(_) => unreachable!("it has words of its own"),
        }
    }
}

/// What `gh` says without its own name and the number of the protocol.
fn bare(message: &str) -> String {
    let line = |line: &str| {
        let line = line.trim();
        let line = line.strip_prefix("gh: ").or_else(|| line.strip_prefix("GraphQL: ")).unwrap_or(line);
        line.rsplit_once(" (HTTP ").map_or(line, |(line, _)| line).to_owned()
    };
    message.lines().map(line).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n")
}

pub type Answer<T> = Result<T, Refusal>;

/// What is known of the requests of a folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lists {
    pub categories: Vec<Category>,
    pub repo: Repo,
    /// The request of a branch that no list has, because it is over or there are too many, or that GitHub's program knows it to be of although it
    /// is one of somebody's copy.
    pub of_branch: Option<Entry>,
    /// The branch that this was looked for.
    pub branch: Option<String>,
}

/// A request as it is at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Looked {
    /// A look can turn into a full read, even when it was the timer that asked.
    pub all: bool,
    /// The commit that it was at before the rest was asked for.
    pub sha: String,
    pub detail: Detail,
    /// In the order of the list.
    pub checks: Vec<Check>,
    /// How many there were of each kind when they were listed.
    pub listed: Tally,
    pub repo: Repo,
}

/// What is needed for a new request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct New {
    pub base: String,
    pub head: String,
    pub title: String,
    pub body: String,
    pub draft: bool,
    /// The branch is pushed first.
    pub push: bool,
}

/// A change to a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// Merges this commit and no other, and only from this branch into that one.
    Merge {
        sha: String,
        way: Way,
        head: String,
        base: String,
    },
    Close,
    Checkout,
    Comment(String),
}

/// GitHub for a folder. Each call gives a future that any executor can await, and those that change something work on when it is
/// dropped.
#[derive(Clone)]
pub struct GitHub {
    core: Core,
    folder: Folder,
}

impl GitHub {
    pub fn new(core: Core, folder: Folder) -> GitHub {
        GitHub { core, folder }
    }

    fn run<T, W, F>(&self, work: W) -> impl Future<Output = Answer<T>> + Send + 'static + use<T, W, F>
    where
        T: Send + 'static,
        F: Future<Output = Answer<T>> + Send + 'static,
        W: FnOnce(Arc<Client>, String) -> F,
    {
        let answer = self.core.spawn(work(self.core.client.clone(), self.folder.path().to_owned()));
        async move { answer.await.unwrap_or(Err(Refusal::Git(git::Refusal::Other(Trouble::Unreachable)))) }
    }

    /// The same for what is only read: it ends when nobody waits for the answer any more.
    fn wanted<T, W, F>(&self, work: W) -> impl Future<Output = Answer<T>> + Send + 'static + use<T, W, F>
    where
        T: Send + 'static,
        F: Future<Output = Answer<T>> + Send + 'static,
        W: FnOnce(Arc<Client>, String) -> F,
    {
        let answer = self.core.spawn_while_wanted(work(self.core.client.clone(), self.folder.path().to_owned()));
        async move { answer.await.unwrap_or(Err(Refusal::Git(git::Refusal::Other(Trouble::Unreachable)))) }
    }

    /// The requests of the folder; `branch` is the one that is checked out, if it can have one.
    pub fn lists(&self, branch: Option<String>, before: Option<Arc<Lists>>) -> impl Future<Output = Answer<Lists>> + Send + 'static + use<> {
        self.wanted(async move |client, cwd| lists(&client, &cwd, branch, before.as_deref()).await)
    }

    pub fn look(&self, number: u64, repo: Option<Repo>) -> impl Future<Output = Answer<Looked>> + Send + 'static + use<> {
        self.wanted(async move |client, cwd| look(&client, &cwd, number, repo).await)
    }

    /// The same for one that is known, with no more calls than it takes.
    pub fn again(&self, known: Looked, follow: Arc<Mutex<Follow>>) -> impl Future<Output = Answer<Looked>> + Send + 'static + use<> {
        self.wanted(async move |client, cwd| again(&client, &cwd, &known, &follow, Instant::now()).await)
    }

    /// What comes after the first files, if they are still of that commit.
    pub fn files(&self, number: u64, repo: Repo, page: usize, sha: String) -> impl Future<Output = Answer<Vec<File>>> + Send + 'static + use<> {
        self.wanted(async move |client, cwd| files(&client, &cwd, number, &repo, page, &sha).await)
    }

    /// The names of the steps that failed, by the job.
    pub fn steps(&self, run: u64, repo: Repo) -> impl Future<Output = Answer<Vec<(u64, Vec<String>)>>> + Send + 'static + use<> {
        self.wanted(async move |client, cwd| steps_of(&client, &cwd, run, &repo).await)
    }

    /// All that a job has written.
    pub fn log(&self, job: u64, repo: Repo) -> impl Future<Output = Answer<String>> + Send + 'static + use<> {
        self.wanted(async move |client, cwd| {
            let answer = request(&client, &cwd, json!({ "action": "run.logs", "job": job }), &repo).await?;
            Ok(answer["data"].as_str().unwrap_or_default().to_owned())
        })
    }

    pub fn act(&self, number: u64, act: Act, repo: Repo) -> impl Future<Output = Answer<()>> + Send + 'static + use<> {
        self.run(async move |client, cwd| do_it(&client, &cwd, number, act, &repo).await)
    }

    /// Opens a request, and gives its number.
    pub fn open(&self, new: New) -> impl Future<Output = Answer<Entry>> + Send + 'static + use<> {
        self.run(async move |client, cwd| open(&client, &cwd, new).await)
    }

    /// Switches GitHub on in Coy.
    pub fn switch_on(&self) -> impl Future<Output = Answer<()>> + Send + 'static + use<> {
        self.run(async move |client, _| call(&client, "config/setBuiltinToolEnabled", json!({ "name": "git", "enabled": true })).await.map(drop))
    }

    /// Any question that is not about the folder.
    pub fn look_up(&self, method: &'static str, params: Value) -> impl Future<Output = Answer<Value>> + Send + 'static + use<> {
        self.wanted(async move |client, _| call(&client, method, params).await)
    }

    /// Anything else that is not about the folder. It is done also when nobody waits for the answer.
    pub fn ask(&self, method: &'static str, params: Value) -> impl Future<Output = Answer<Value>> + Send + 'static + use<> {
        self.run(async move |client, _| call(&client, method, params).await)
    }
}

async fn call(client: &Client, method: &str, params: Value) -> Answer<Value> {
    client.call_raw(method, params, CallOptions::default()).await.map_err(|error| {
        log::debug!("{method}: {error}");
        Refusal::of(&error)
    })
}

fn read<T: DeserializeOwned>(method: &str, answer: Value) -> Answer<T> {
    serde_json::from_value(answer).map_err(|error| Refusal::Git(git::Refusal::Other(Trouble::unread(method, &error))))
}

/// One of GitHub's own calls. With the name of the repository the core need not look for it.
async fn request(client: &Client, cwd: &str, mut input: Value, repo: &Repo) -> Answer<Value> {
    if !repo.name.is_empty() {
        (input["repo"], input["hostname"]) = (json!(repo.name), json!(repo.host));
    }
    call(client, "github/request", json!({ "cwd": cwd, "input": input })).await
}

async fn page_of<T: DeserializeOwned>(client: &Client, cwd: &str, input: Value, repo: &Repo) -> Answer<(Vec<T>, bool)> {
    let mut answer = request(client, cwd, input, repo).await?;
    let more = answer["hasMore"] == true;
    Ok((read("github/request", answer["data"].take())?, more))
}

/// The switch of GitHub in Coy.
async fn is_on(client: &Client) -> Answer<()> {
    let settings = call(client, "config/getToolModuleSettings", json!({})).await?;
    let git = &settings["git"];
    match git["enabled"] == true && git["installed"] == true {
        true => Ok(()),
        false => Err(Refusal::Off { fixed: git["localGitUnavailableCode"] == "envDisabled" }),
    }
}

/// The repository of that host and name, or else the one that the core finds for the folder.
async fn repo(client: &Client, cwd: &str, at: Option<(String, String)>) -> Answer<Repo> {
    let asked = at.map(|(host, name)| Repo { host, name, ..Repo::default() }).unwrap_or_default();
    let answer = request(client, cwd, json!({ "action": "repo.view" }), &asked).await?;
    let data = &answer["data"];
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let allowed = |way: &Way| {
        let key = match way {
            Way::Merge => "allow_merge_commit",
            Way::Squash => "allow_squash_merge",
            Way::Rebase => "allow_rebase_merge",
        };
        data[key] != false
    };
    Ok(Repo {
        name: text(&answer["repo"]),
        host: text(&answer["hostname"]),
        default_branch: text(&data["default_branch"]),
        url: text(&data["html_url"]),
        ways: Way::ALL.into_iter().filter(allowed).collect(),
        may_write: data["permissions"]["push"].as_bool(),
    })
}

/// `before` is what is known of the same folder. Of that the repository is not asked for again, nor the request of a branch that no list has.
async fn lists(client: &Client, cwd: &str, branch: Option<String>, before: Option<&Lists>) -> Answer<Lists> {
    is_on(client).await?;
    let categories: Vec<Category> = read("github/pr/list", call(client, "github/pr/list", json!({ "cwd": cwd })).await?)?;
    let at = categories.iter().flat_map(|list| &list.prs).find_map(|entry| address(&entry.url)).map(|(host, name, _)| (host, name));
    let before = before.filter(|before| at.as_ref().is_none_or(|(host, name)| before.repo.is(host, name)));
    let repo = match before {
        Some(before) => before.repo.clone(),
        None => repo(client, cwd, at).await?,
    };
    if let Some(before) = before.filter(|before| before.branch == branch && branch.is_some()) {
        // One that is in a list as well is as new as that.
        let now = |entry: &Entry| categories.iter().flat_map(|list| &list.prs).find(|other| other.number == entry.number).cloned();
        // A new one that is open takes the place of one that is over.
        let has_open = branch.as_ref().is_some_and(|branch| super::model::of_branch(&categories, branch).is_some());
        let of_branch = before.of_branch.clone().filter(|_| !has_open).map(|entry| now(&entry).unwrap_or(entry));
        return Ok(Lists { categories, repo, of_branch, branch });
    }
    let missing = branch.clone().filter(|branch| *branch != repo.default_branch && super::model::of_branch(&categories, branch).is_none());
    let of_branch = match missing {
        Some(branch) => of_branch(client, cwd, &branch).await,
        None => None,
    };
    Ok(Lists { categories, repo, of_branch, branch })
}

/// The request of the branch that is checked out, also one that is over; `None` when it has none or that cannot be known.
async fn of_branch(client: &Client, cwd: &str, branch: &str) -> Option<Entry> {
    let around = call(client, "git/requestContext", json!({ "cwd": cwd, "input": { "paths": [], "base": "" } })).await.ok()?;
    let number = around["pr"]["number"].as_u64().filter(|number| *number > 0)?;
    let detail: Detail = read("github/pr/view", call(client, "github/pr/view", json!({ "cwd": cwd, "value": number })).await.ok()?).ok()?;
    Some(detail.entry).filter(|entry| entry.head == branch)
}

async fn view(client: &Client, cwd: &str, number: u64) -> Answer<Detail> {
    read("github/pr/view", call(client, "github/pr/view", json!({ "cwd": cwd, "value": number })).await?)
}

/// Reads all of a request but the rest of its files. The core finds the repository of the folder by itself for some of the calls and is told it
/// for the others, so what comes counts only when it is of the repository that a change would go to, and all of it of the commit that was asked
/// for first. When something was pushed or the folder has another remote by now, it is read once more.
async fn look(client: &Client, cwd: &str, number: u64, known: Option<Repo>) -> Answer<Looked> {
    const TIMES: usize = 3;
    let mut known = known;
    for _ in 0..TIMES {
        let of = match known.take() {
            Some(repo) => repo,
            None => {
                let at = address(&view(client, cwd, number).await?.entry.url).map(|(host, name, _)| (host, name));
                repo(client, cwd, at).await?
            }
        };
        let first = request(client, cwd, json!({ "action": "pr.view", "number": number }), &of).await;
        let (detail, checks) = tokio::join!(view(client, cwd, number), checks(client, cwd, number, &of));
        let detail = detail?;
        match address(&detail.entry.url) {
            Some((host, name, its)) if its == number && of.is(&host, &name) => {}
            // What the other calls said, or that there is no such request, is of another repository.
            Some(_) => continue,
            None => {
                known = Some(of);
                continue;
            }
        }
        let (first, (checks, commits)) = (first?, checks?);
        let sha = first["data"]["head"]["sha"].as_str().unwrap_or_default().to_owned();
        if !sha.is_empty() && sha == detail.head_ref_oid && commits.iter().all(|commit| *commit == sha) {
            return Ok(Looked { all: true, sha, listed: detail.entry.checks, detail, checks, repo: of });
        }
        known = Some(of);
    }
    Err(Refusal::Unsteady)
}

/// Looks how a request that is known stands now, and reads no more of it than can have changed.
async fn again(client: &Client, cwd: &str, known: &Looked, follow: &Mutex<Follow>, now: Instant) -> Answer<Looked> {
    let number = known.detail.entry.number;
    let detail = view(client, cwd, number).await?;
    let is_of = address(&detail.entry.url).is_some_and(|(host, name, its)| its == number && known.repo.is(&host, &name));
    let (was, is) = (&known.detail.entry, &detail.entry);
    let whole = async |repo: Option<Repo>| {
        let looked = look(client, cwd, number, repo).await;
        followed(follow).has_listed(now);
        looked
    };
    if !is_of || detail.head_ref_oid != known.sha || (is.state(), &is.base, &is.head) != (was.state(), &was.base, &was.head) {
        return whole(is_of.then(|| known.repo.clone())).await;
    }
    let mut looked = Looked { all: false, detail, ..known.clone() };
    let wants = followed(follow).wants_checks(known, &looked.detail, now);
    if wants {
        let (checks, commits) = checks(client, cwd, number, &known.repo).await?;
        if commits.iter().any(|commit| *commit != known.sha) {
            return whole(Some(known.repo.clone())).await;
        }
        (looked.checks, looked.listed) = (checks, looked.detail.entry.checks);
        followed(follow).has_listed(now);
    }
    Ok(looked)
}

/// Nobody holds it across a call, and what a panic left in it is only numbers.
pub fn followed(follow: &Mutex<Follow>) -> std::sync::MutexGuard<'_, Follow> {
    follow.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The checks of the last commit in their order, and the commits that they say they are of.
async fn checks(client: &Client, cwd: &str, number: u64, repo: &Repo) -> Answer<(Vec<Check>, HashSet<String>)> {
    let (mut checks, mut commits) = (Vec::new(), HashSet::new());
    for page in 1..=CHECK_PAGES {
        let input = json!({ "action": "pr.checks", "number": number, "limit": PAGE, "page": page });
        let (some, more): (Vec<CheckRun>, _) = page_of(client, cwd, input, repo).await?;
        commits.extend(some.iter().map(|run| run.head_sha.clone()).filter(|commit| !commit.is_empty()));
        checks.extend(some.into_iter().map(Check::from));
        if !more {
            break;
        }
    }
    Ok((in_order(checks), commits))
}

/// Keep the extra pages together until the last call confirms the commit they belong to.
async fn files(client: &Client, cwd: &str, number: u64, repo: &Repo, first: usize, sha: &str) -> Answer<Vec<File>> {
    let mut files = Vec::new();
    for page in first..=FILE_PAGES {
        let input = json!({ "action": "pr.files", "number": number, "limit": PAGE, "page": page });
        let (some, more): (Vec<File>, _) = page_of(client, cwd, input, repo).await?;
        let last = !more || some.is_empty();
        files.extend(some);
        if last {
            break;
        }
    }
    let now = request(client, cwd, json!({ "action": "pr.view", "number": number }), repo).await?;
    match now["data"]["head"]["sha"].as_str() {
        Some(commit) if commit == sha => Ok(files),
        Some(_) => Err(Refusal::Moved),
        None => Err(Refusal::Unsteady),
    }
}

async fn steps_of(client: &Client, cwd: &str, run: u64, repo: &Repo) -> Answer<Vec<(u64, Vec<String>)>> {
    let (jobs, _): (Vec<Value>, _) = page_of(client, cwd, json!({ "action": "run.jobs", "id": run, "limit": PAGE }), repo).await?;
    Ok(jobs.iter().filter_map(|job| Some((job["id"].as_u64()?, failed_steps(job)))).collect())
}

/// A job that was stopped has a step that was, which is where it stood.
fn failed_steps(job: &Value) -> Vec<String> {
    let steps = job["steps"].as_array().map(Vec::as_slice).unwrap_or_default();
    let of = |wanted: &[&str]| -> Vec<String> {
        let failed = steps.iter().filter(|step| step["conclusion"].as_str().is_some_and(|went| wanted.contains(&went)));
        failed.filter_map(|step| step["name"].as_str()).map(super::model::identifier).collect()
    };
    let failed = of(&["failure", "timed_out"]);
    if failed.is_empty() { of(&["cancelled"]) } else { failed }
}

async fn do_it(client: &Client, cwd: &str, number: u64, act: Act, repo: &Repo) -> Answer<()> {
    if let Act::Merge { sha, head, base, .. } = &act {
        // GitHub holds on to the commit, and not to where it goes.
        let now = request(client, cwd, json!({ "action": "pr.view", "number": number }), repo).await?;
        let of = |side: &str, key: &str| now["data"][side][key].as_str().unwrap_or_default().to_owned();
        if (of("head", "ref"), of("base", "ref")) != (head.clone(), base.clone()) || now["data"]["state"] != "open" {
            return Err(Refusal::Changed);
        }
        if of("head", "sha") != *sha {
            return Err(Refusal::Moved);
        }
    }
    let input = match act {
        Act::Merge { sha, way, .. } => json!({ "action": "pr.merge", "number": number, "sha": sha, "method": way.method() }),
        Act::Close => json!({ "action": "pr.close", "number": number }),
        Act::Comment(body) => json!({ "action": "pr.comment", "number": number, "body": body }),
        Act::Checkout => return call(client, "github/pr/checkout", json!({ "cwd": cwd, "value": number })).await.map(drop),
    };
    request(client, cwd, input, repo).await.map(drop)
}

async fn open(client: &Client, cwd: &str, new: New) -> Answer<Entry> {
    let New { base, head, title, body, draft, push } = new;
    if push {
        // It is a push of whatever is checked out, so that is looked at right before it.
        let now: GitStatus = read("git/status", call(client, "git/status", json!({ "cwd": cwd })).await?)?;
        if now.detached || now.branch != head {
            return Err(Refusal::OtherBranch);
        }
        // As the view of the changes does it.
        git::call(client, "git/push", json!({ "cwd": cwd })).await.map_err(Refusal::Git)?;
    }
    let value = json!({ "base": base, "head": head, "title": title, "body": body, "draft": draft });
    read("github/pr/create", call(client, "github/pr/create", json!({ "cwd": cwd, "value": value })).await?)
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use std::time::Duration;

    use super::super::follow::{Steps, list_again};
    use super::*;
    use crate::connection::tests::{connected, sent};
    use crate::strings::tests::untranslated;

    fn told(message: &str) -> Option<Refusal> {
        Refusal::told(&json!({ "reason": "domainError", "domain": "github", "code": "COMMAND_FAILED", "message": message }))
    }

    /// What `gh` prints, in the shape in which the core hands it on. Its own sentences stand in the program. Those of GitHub's servers (what comes
    /// with a number of HTTP or after "GraphQL:") are written from memory, and no real answer was seen here.
    #[test]
    fn what_gh_prints_is_known_by_what_is_sure() {
        let change = |said: &str| told(&format!("{said}\n {NOT_TRIED_AGAIN}"));
        let to_sign_in = "To get started with GitHub CLI, please run:  gh auth login\nAlternatively, populate the GH_TOKEN environment variable";
        let elsewhere = "none of the git remotes configured for this repository point to a known GitHub host. To tell gh about a new GitHub host, please use `gh auth login`";
        for (said, refusal) in [
            ("GitHub CLI is not installed. Open Extensions → Plugin → Git & GitHub to install and connect it.", Refusal::NoGh),
            (to_sign_in, Refusal::SignIn),
            ("HTTP 401: Bad credentials (https://api.github.com/graphql)\nTry authenticating with:  gh auth login", Refusal::SignIn),
            (elsewhere, Refusal::NoRemote),
            ("no git remotes found\n", Refusal::NoRemote),
            ("error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com\n", Refusal::NoAnswer),
            ("GitHub CLI did not answer within 120 seconds.", Refusal::NoAnswer),
            ("GraphQL: API rate limit already exceeded for user ID 1. (repository)", Refusal::TooOften),
            ("GraphQL: Could not resolve to a PullRequest with the number of 9. (repository.pullRequest)", Refusal::Gone),
            ("fatal: not a git repository (or any of the parent directories): .git\n", Refusal::Git(git::Refusal::Other(Trouble::NoRepository))),
        ] {
            assert_eq!(told(said), Some(refusal), "{said}");
        }
        let in_the_way = "error: Your local changes to the following files would be overwritten by checkout:\n\tsettings.rs\nPlease commit your changes";
        for (said, refusal) in [
            ("gh: Head branch was modified. Review and try the merge again. (HTTP 409)", Refusal::Moved),
            ("gh: Squash merges are not allowed on this repository. (HTTP 405)", Refusal::NotThisWay),
            ("a pull request for branch \"x\" into branch \"main\" already exists:\nhttps://github.com/o/n/pull/3", Refusal::Exists),
            ("pull request create failed: GraphQL: No commits between main and x (createPullRequest)", Refusal::NoCommits),
            ("gh: Resource not accessible by integration (HTTP 403)", Refusal::NoAccess),
            ("error connecting to api.github.com", Refusal::Unsure),
            (in_the_way, Refusal::Git(git::Refusal::InTheWay)),
            (to_sign_in, Refusal::SignIn),
            (elsewhere, Refusal::NoRemote),
            ("fatal: not a git repository", Refusal::Git(git::Refusal::Other(Trouble::NoRepository))),
            ("unexpected EOF", Refusal::Unsure),
            ("connection reset by peer", Refusal::Unsure),
            ("TLS handshake timeout", Refusal::Unsure),
            ("gh: Bad Gateway (HTTP 502)", Refusal::Unsure),
            ("HTTP 500: GraphQL: something broke", Refusal::Unsure),
            ("Nobody knows what this means.", Refusal::Unsure),
            ("GraphQL: Not today", Refusal::Said("Not today".into())),
            ("gh: Not today (HTTP 499)", Refusal::Said("Not today".into())),
            ("HTTP 400: Bad request", Refusal::Said("HTTP 400: Bad request".into())),
            ("gh: Required status check \"ci\" is expected. (HTTP 405)", Refusal::Said("Required status check \"ci\" is expected.".into())),
        ] {
            assert_eq!(change(said), Some(refusal), "{said}");
        }
        assert_eq!(Refusal::told(&json!({ "domain": "github", "code": "FEATURE_DISABLED", "message": "x" })), Some(Refusal::Off { fixed: false }));
    }

    #[test]
    fn every_refusal_has_words_in_every_catalog() {
        use Refusal::*;
        let on = [NoGh, SignIn, NoRemote, Off { fixed: false }, Off { fixed: true }, NoAnswer, TooOften, Gone, NoAccess, Moved, NotThisWay, Exists];
        let more = [Changed, Unsteady, OtherBranch];
        let missing = untranslated(on.iter().chain(&more).chain(&[NoCommits, Unsure, NotInstalled("".into()), NotFoundYet, Said("".into())]).map(Refusal::key));
        assert!(missing.is_empty(), "{missing:#?}");
    }

    /// Does `work` with a core that answers a call with what `core` makes of its method and of what GitHub is asked for: the calls in their order,
    /// and what came of it.
    async fn played<T: Send + 'static, F: Future<Output = T> + Send + 'static>(
        work: impl FnOnce(Arc<Client>) -> F,
        core: impl Fn(&str, &Value) -> Result<Value, &'static str>,
    ) -> (Vec<(String, Value)>, T) {
        let (client, conn, _) = connected().await;
        let mut doing = tokio::spawn(work(client.clone()));
        let mut calls = Vec::new();
        loop {
            let call = tokio::select! {
                call = sent(&conn) => call,
                outcome = &mut doing => return (calls, outcome.unwrap()),
            };
            let (method, params) = (call["method"].as_str().unwrap().to_owned(), &call["params"]);
            let asked = if params["input"]["action"].is_null() { params.clone() } else { params["input"].clone() };
            conn.server_send(&match core(&method, &asked) {
                Ok(result) => json!({ "id": call["id"], "result": result }),
                Err(message) => {
                    let data = json!({ "reason": "domainError", "domain": "github", "code": "COMMAND_FAILED", "message": message });
                    json!({ "id": call["id"], "error": { "code": -32600, "message": "domainError", "data": data } })
                }
            });
            calls.push((method, asked));
        }
    }

    fn known() -> Repo {
        Repo { name: "o/n".into(), host: "github.com".into(), default_branch: "main".into(), ways: Way::ALL.into(), ..Repo::default() }
    }

    /// GitHub as it is at a moment.
    #[derive(Clone)]
    struct World {
        repo: &'static str,
        sha: String,
        base: &'static str,
        state: &'static str,
        status: &'static str,
        checks: Vec<Value>,
    }

    impl Default for World {
        fn default() -> World {
            World { repo: "o/n", sha: "a".repeat(40), base: "main", state: "OPEN", status: "BLOCKED", checks: Vec::new() }
        }
    }

    fn check(id: u64, status: &str, conclusion: Option<&str>) -> Value {
        // Each is the job of a run of its own.
        let url = format!("https://github.com/o/n/actions/runs/{id}/job/{id}");
        json!({ "id": id, "name": format!("c{id}"), "status": status, "conclusion": conclusion, "details_url": url })
    }

    impl World {
        fn entry(&self) -> Value {
            let count = |of: &dyn Fn(&Value) -> bool| self.checks.iter().filter(|check| of(check)).count();
            let (pending, passing) = (count(&|check| check["conclusion"].is_null()), count(&|check| check["conclusion"] == "success"));
            let total = self.checks.len();
            json!({ "number": 7, "title": format!("7 of {}", self.repo), "headRefName": "x", "baseRefName": self.base, "state": self.state,
                "url": format!("https://github.com/{}/pull/7", self.repo),
                "checks": { "total": total, "passing": passing, "pending": pending, "failing": total - passing - pending } })
        }

        fn answer(&self, method: &str, asked: &Value) -> Result<Value, &'static str> {
            let named = asked["repo"].as_str().unwrap_or(self.repo).to_owned();
            // Of another repository it knows that it is there, and that its seventh request is another one.
            let sha = if named.eq_ignore_ascii_case(self.repo) { self.sha.clone() } else { "f".repeat(40) };
            Ok(match (method, asked["action"].as_str()) {
                ("config/getToolModuleSettings", _) => json!({ "git": { "enabled": true, "installed": true } }),
                ("github/pr/list", _) => json!([{ "key": "all", "label": "x", "prs": [self.entry()] }]),
                ("git/requestContext", _) => json!({ "pr": null }),
                ("github/pr/view", _) => {
                    let mut detail = self.entry();
                    (detail["headRefOid"], detail["mergeStateStatus"], detail["mergeable"]) = (json!(self.sha), json!(self.status), json!("MERGEABLE"));
                    detail
                }
                (_, Some("repo.view")) => json!({ "repo": named, "hostname": "github.com", "data": { "default_branch": "main" } }),
                (_, Some("pr.view")) => {
                    json!({ "data": { "state": self.state.to_lowercase(), "head": { "sha": sha, "ref": "x" }, "base": { "ref": self.base } } })
                }
                (_, Some("pr.checks")) => {
                    let checks = self.checks.iter().map(|check| {
                        let mut check = check.clone();
                        check["head_sha"] = json!(sha);
                        check
                    });
                    json!({ "data": checks.collect::<Vec<_>>(), "hasMore": false })
                }
                (_, Some("run.jobs")) => {
                    let steps = json!([{ "name": "cargo test", "conclusion": "failure" }]);
                    json!({ "data": [{ "id": asked["id"], "steps": steps }], "hasMore": false })
                }
                (_, Some("pr.merge")) if asked["sha"] != sha.as_str() => {
                    return Err("gh: Head branch was modified. Review and try the merge again. (HTTP 409)");
                }
                (_, Some("pr.merge")) => json!({ "data": { "merged": true } }),
                _ => panic!("{method} {asked}"),
            })
        }
    }

    fn actions(calls: &[(String, Value)]) -> Vec<&str> {
        calls.iter().map(|(method, asked)| asked["action"].as_str().unwrap_or(method)).collect()
    }

    fn merge(sha: &str, base: &str) -> Act {
        Act::Merge { sha: sha.to_owned(), way: Way::Squash, head: "x".into(), base: base.into() }
    }

    #[tokio::test]
    async fn what_was_pushed_meanwhile_is_not_merged() {
        let (seen, world) = ("a".repeat(40), World { sha: "b".repeat(40), ..World::default() });
        let github = |method: &str, asked: &Value| world.answer(method, asked);
        let act = merge(&seen, "main");
        let (calls, answer) = played(async move |client| do_it(&client, "/w", 7, act, &known()).await, github).await;
        assert_eq!((answer, actions(&calls)), (Err(Refusal::Moved), vec!["pr.view"]), "nothing was sent");
        // Pushed in the moment between: GitHub refuses, for it is told which commit is meant, and nothing is tried again.
        let late = |method: &str, asked: &Value| {
            let now = if asked["action"] == "pr.view" { World { sha: seen.clone(), ..world.clone() } } else { world.clone() };
            now.answer(method, asked)
        };
        let act = merge(&seen, "main");
        let (calls, answer) = played(async move |client| do_it(&client, "/w", 7, act, &known()).await, late).await;
        let asked = json!({ "action": "pr.merge", "number": 7, "sha": "a".repeat(40), "method": "squash", "repo": "o/n", "hostname": "github.com" });
        assert_eq!((answer, &calls[1].1, calls.len()), (Err(Refusal::Moved), &asked, 2));
        // The document looks again, and then the new one is what the person sees and merges.
        let (_, looked) = played(async move |client| look(&client, "/w", 7, Some(known())).await, github).await;
        let act = merge(&looked.unwrap().sha, "main");
        assert_eq!(played(async move |client| do_it(&client, "/w", 7, act, &known()).await, github).await.1, Ok(()));
    }

    /// Nobody has looked since the question was asked: GitHub holds on to the commit and not to the branch that it goes into.
    #[tokio::test]
    async fn a_merge_into_another_branch_than_the_one_named_is_not_sent() {
        for world in [World { base: "release", ..World::default() }, World { state: "CLOSED", ..World::default() }] {
            let act = merge(&world.sha, "main");
            let github = |method: &str, asked: &Value| world.answer(method, asked);
            let (calls, answer) = played(async move |client| do_it(&client, "/w", 7, act, &known()).await, github).await;
            assert_eq!((answer, actions(&calls)), (Err(Refusal::Changed), vec!["pr.view"]));
        }
    }

    /// A request was open, and the folder got another remote.
    #[tokio::test]
    async fn a_request_is_shown_of_the_repository_that_a_merge_goes_to() {
        let world = World { repo: "o/other", sha: "b".repeat(40), ..World::default() };
        let github = |method: &str, asked: &Value| world.answer(method, asked);
        let (_, looked) = played(async move |client| look(&client, "/w", 7, Some(known())).await, github).await;
        let looked = looked.unwrap();
        assert_eq!((looked.repo.name.as_str(), looked.sha.as_str()), ("o/other", world.sha.as_str()));
        assert_eq!(looked.detail.entry.title, "7 of o/other");
        let before = Lists { repo: known(), ..Lists::default() };
        let (_, lists) = played(async move |client| lists(&client, "/w", None, Some(&before)).await, github).await;
        assert_eq!(lists.unwrap().repo.name, "o/other");
        // One whose address never fits is not shown.
        let nowhere = |method: &str, asked: &Value| {
            world.answer(method, asked).map(|mut answer| {
                if method == "github/pr/view" {
                    answer["url"] = json!("https://github.com/o/n");
                }
                answer
            })
        };
        assert_eq!(played(async move |client| look(&client, "/w", 7, Some(known())).await, nowhere).await.1, Err(Refusal::Unsteady));
    }

    /// A push between the first question and the others.
    #[tokio::test]
    async fn what_is_shown_is_all_of_one_commit() {
        let pushed = std::cell::Cell::new(false);
        let (before, after) = (World::default(), World { sha: "b".repeat(40), checks: vec![check(1, "queued", None)], ..World::default() });
        let github = |method: &str, asked: &Value| {
            let world = if pushed.replace(true) { &after } else { &before };
            world.answer(method, asked)
        };
        let (_, looked) = played(async |client| look(&client, "/w", 7, Some(known())).await, github).await;
        let looked = looked.unwrap();
        assert_eq!((looked.sha.as_str(), looked.detail.head_ref_oid.as_str(), looked.checks.len()), (after.sha.as_str(), after.sha.as_str(), 1));
        // The checks can be ahead of the rest as well.
        let ahead = |method: &str, asked: &Value| if asked["action"] == "pr.checks" { &after } else { &before }.answer(method, asked);
        assert_eq!(played(async |client| look(&client, "/w", 7, Some(known())).await, ahead).await.1, Err(Refusal::Unsteady));
    }

    #[tokio::test]
    async fn one_look_after_the_last_file_page_catches_a_push_between_pages() {
        let world = World::default();
        let github = |method: &str, asked: &Value| match asked["page"].as_u64() {
            Some(page) => Ok(json!({ "data": [{ "filename": format!("file-{page}") }], "hasMore": page == 2 })),
            None => world.answer(method, asked),
        };
        for sha in [world.sha.clone(), "b".repeat(40)] {
            let same = sha == world.sha;
            let (calls, answer) = played(async move |client| files(&client, "/w", 7, &known(), 2, &sha).await, github).await;
            assert_eq!(actions(&calls), ["pr.files", "pr.files", "pr.view"]);
            assert!(calls.iter().all(|(_, asked)| asked["repo"] == "o/n" && asked["number"] == 7));
            if same {
                assert_eq!(answer.unwrap().iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["file-2", "file-3"]);
            } else {
                assert_eq!(answer, Err(Refusal::Moved));
            }
        }
    }

    #[tokio::test]
    async fn all_pages_of_the_checks_are_read_after_the_commit() {
        let world = World::default();
        let github = |method: &str, asked: &Value| match asked["page"].as_u64() {
            Some(page) => {
                let one = |id| check(id, "completed", Some(if id == 150 { "failure" } else { "success" }));
                let ids = if page == 1 { 0..100 } else { 100..180 };
                Ok(json!({ "data": ids.map(one).collect::<Vec<_>>(), "hasMore": page == 1 }))
            }
            None => world.answer(method, asked),
        };
        let (calls, looked) = played(async |client| look(&client, "/w", 7, Some(known())).await, github).await;
        let looked = looked.unwrap();
        assert_eq!(calls[0].1["action"], "pr.view");
        assert_eq!((looked.checks.len(), looked.checks[0].name.as_str()), (180, "c150"), "all pages, and the one that failed first");
    }

    /// So many times the core starts `gh` for a call (`gh/pr.rs` and `gh/client.rs` in its `mixdog-scm`): once for each group of the list, for the
    /// checks once more to learn the commit, and once more for whatever does not name the repository.
    fn starts(method: &str, asked: &Value) -> u32 {
        match (method, asked["action"].as_str()) {
            ("github/pr/list", _) => 4,
            ("github/pr/view" | "git/requestContext", _) => 1,
            (_, Some(action)) => 1 + u32::from(action == "pr.checks") + u32::from(asked["repo"].is_null()),
            _ => 0,
        }
    }

    /// Follows a request with its list beside it for an hour, as the document and the view do: how often `gh` was started, how often it was looked
    /// at, and what is shown at the end.
    async fn an_hour(world: impl Fn(u64) -> World) -> (u32, usize, Looked, Steps) {
        let start = Instant::now();
        let (mut at, mut listed, mut count, mut looks) = (Duration::ZERO, Duration::ZERO, 0, 0);
        let follow = Mutex::new(Follow::new(start));
        let (mut lists_known, mut shown, mut steps): (Option<Lists>, Option<Looked>, _) = (None, None, Steps::default());
        while at < Duration::from_secs(3600) {
            let (now, world) = (start + at, world(at.as_secs()));
            let github = |method: &str, asked: &Value| world.answer(method, asked);
            let mut add = |calls: Vec<(String, Value)>| count += calls.iter().map(|(method, asked)| starts(method, asked)).sum::<u32>();
            if lists_known.is_none() || at - listed >= list_again(true) {
                let before = lists_known.take();
                // The branch here has a request in no list, which is looked for once.
                let (calls, answer) = played(async move |client| lists(&client, "/w", Some("mine".into()), before.as_ref()).await, github).await;
                (lists_known, listed) = (Some(answer.unwrap()), at);
                add(calls);
            }
            let (known, repo) = (shown.clone(), lists_known.as_ref().map(|lists| lists.repo.clone()));
            let (calls, answer) = match &known {
                None => played(async move |client| look(&client, "/w", 7, repo).await, github).await,
                Some(known) => {
                    let (known, mine) = (known.clone(), Arc::new(Mutex::new(follow.lock().unwrap().clone())));
                    let its = mine.clone();
                    let answer = played(async move |client| again(&client, "/w", &known, &its, now).await, github).await;
                    *follow.lock().unwrap() = mine.lock().unwrap().clone();
                    answer
                }
            };
            add(calls);
            let looked = answer.unwrap();
            while let Some(run) = steps.next(&looked.checks) {
                if known.is_some() && !follow.lock().unwrap().may_ask(now) {
                    break;
                }
                steps.begin(run, &looked.checks);
                let repo = looked.repo.clone();
                let (calls, answer) = played(async move |client| steps_of(&client, "/w", run, &repo).await, github).await;
                add(calls);
                steps.end(run, answer.unwrap());
            }
            looks += 1;
            let wait = follow.lock().unwrap().wait(Some(&looked), None, now);
            shown = Some(looked);
            let Some(wait) = wait else { break };
            at += wait;
        }
        (count, looks, shown.unwrap(), steps)
    }

    /// The limit is 240 starts in an hour for a request of a hundred checks that run, with its list.
    #[tokio::test]
    async fn an_hour_beside_checks_that_run_starts_gh_at_most_240_times() {
        let all = |of: &dyn Fn(u64) -> Value| (1..=100).map(of).collect::<Vec<_>>();
        // Nothing happens at all.
        let still = |_| World { checks: all(&|id| check(id, "in_progress", None)), ..World::default() };
        let (count, looks, ..) = an_hour(still).await;
        assert!(count <= 240 && looks >= 119, "{count} starts, {looks} looks");
        // At each look another one has ended, and every third has failed.
        let ends = |at: u64| {
            let one = |id: u64| match id * 34 <= at {
                true => check(id, "completed", Some(if id.is_multiple_of(3) { "failure" } else { "success" })),
                false => check(id, "in_progress", None),
            };
            World { checks: all(&one), status: if at < 900 { "UNKNOWN" } else { "BLOCKED" }, ..World::default() }
        };
        let (count, looks, shown, steps) = an_hour(ends).await;
        assert!(count <= 240 && looks >= 115, "{count} starts, {looks} looks");
        assert!(shown.checks.iter().all(|check| !check.went.goes_on()), "the last look is of all that has ended");
        assert!(!steps.of(3).is_empty(), "the first that failed says where");
    }

    /// While nothing changes, a look is one call, and what changes is read.
    #[tokio::test]
    async fn a_look_reads_what_has_changed_and_no_more() {
        let start = Instant::now();
        let world = World { checks: vec![check(1, "in_progress", None)], ..World::default() };
        let github = |method: &str, asked: &Value| world.answer(method, asked);
        let shown = played(async |client| look(&client, "/w", 7, Some(known())).await, github).await.1.unwrap();
        let at = async |after: u64, world: &World| {
            let (shown, follow) = (shown.clone(), Mutex::new(Follow::new(start)));
            let github = |method: &str, asked: &Value| world.answer(method, asked);
            let now = start + Duration::from_secs(after);
            let (calls, looked) = played(async move |client| again(&client, "/w", &shown, &follow, now).await, github).await;
            (actions(&calls).join(" "), looked.unwrap())
        };
        let (calls, looked) = at(30, &world).await;
        assert_eq!(calls, "github/pr/view");
        assert!(!looked.all);
        assert_eq!(at(300, &world).await.0, "github/pr/view pr.checks", "after five minutes all is read");
        let ended = World { checks: vec![check(1, "completed", Some("failure"))], ..world.clone() };
        let (calls, looked) = at(30, &ended).await;
        assert_eq!((calls.as_str(), looked.checks[0].went.has_failed()), ("github/pr/view pr.checks", true));
        let all = "github/pr/view pr.view github/pr/view pr.checks";
        for other in [World { sha: "b".repeat(40), ..world.clone() }, World { base: "release", ..world.clone() }, World { state: "MERGED", ..world.clone() }] {
            let (calls, looked) = at(30, &other).await;
            assert!(looked.all);
            assert_eq!((calls.as_str(), looked.sha, looked.detail.entry.base.as_str()), (all, other.sha.clone(), other.base));
        }
    }

    #[tokio::test]
    async fn the_request_of_a_branch_is_looked_for_where_no_list_has_it() {
        let github = |method: &str, asked: &Value| {
            let at = |number: u64| format!("https://github.com/o/n/pull/{number}");
            Ok(match method {
                "config/getToolModuleSettings" => json!({ "git": { "enabled": true, "installed": true } }),
                "github/pr/list" => json!([{ "key": "all", "label": "x", "prs": [
                    { "number": 1, "headRefName": "one", "state": "OPEN", "url": at(1) },
                    { "number": 5, "headRefName": "theirs", "state": "OPEN", "url": at(5), "isCrossRepository": true },
                ] }]),
                "git/requestContext" => json!({ "pr": { "number": 6 } }),
                "github/pr/view" => json!({ "number": asked["value"], "headRefName": "old", "state": "MERGED", "url": at(6) }),
                _ => json!({ "repo": "o/n", "hostname": "github.com", "data": { "default_branch": "main", "allow_squash_merge": false } }),
            })
        };
        let of = async |branch: &str, before: Option<Lists>| {
            let branch = Some(branch.to_owned());
            let (calls, lists) = played(async move |client| lists(&client, "/w", branch, before.as_ref()).await, github).await;
            (actions(&calls).contains(&"git/requestContext"), lists.unwrap())
        };
        let (asked, lists) = of("old", None).await;
        assert_eq!((asked, lists.of_branch.as_ref().map(|entry| (entry.number, entry.state.as_str()))), (true, Some((6, "MERGED"))));
        assert_eq!(lists.repo.ways, [Way::Merge, Way::Rebase]);
        assert!(!of("one", None).await.0 && !of("main", None).await.0, "a list has it, and the default branch has none");
        assert_eq!(of("other", None).await.1.of_branch, None, "that is another branch's by now");
        assert!(of("theirs", None).await.0, "somebody else's branch of that name says nothing of this one");
        let (asked, again) = of("old", Some(lists.clone())).await;
        assert_eq!((asked, again.of_branch), (false, lists.of_branch.clone()), "it is looked for once");
        // Somebody has opened a new one on GitHub since the last one was merged.
        let before =
            Lists { branch: Some("one".into()), of_branch: Some(Entry { head: "one".into(), state: "MERGED".into(), ..Entry::default() }), ..lists.clone() };
        assert_eq!(of("one", Some(before)).await.1.of_branch, None, "the one in the list is that of the branch");
        assert!(of("other", Some(lists)).await.0, "and again for another branch");
    }

    #[tokio::test]
    async fn a_feature_that_is_off_is_told_before_anything_is_asked() {
        let off = |code: Value| move |_: &str, _: &Value| Ok(json!({ "git": { "enabled": false, "installed": true, "localGitUnavailableCode": code } }));
        for (code, fixed) in [(Value::Null, false), (json!("envDisabled"), true)] {
            let (calls, answer) = played(async |client| lists(&client, "/w", None, None).await, off(code)).await;
            assert_eq!((calls.len(), answer), (1, Err(Refusal::Off { fixed })));
        }
    }

    #[tokio::test]
    async fn a_branch_that_is_not_on_github_is_pushed_first() {
        let new = |push| New { base: "main".into(), head: "x".into(), title: "T".into(), body: "B".into(), draft: true, push };
        let opened = json!({ "number": 9, "title": "T" });
        let on = |branch: &'static str| {
            let opened = opened.clone();
            move |method: &str, _: &Value| {
                Ok(match method {
                    "git/status" => json!({ "repository": true, "branch": branch }),
                    "git/push" => json!(""),
                    _ => opened.clone(),
                })
            }
        };
        let core = on("x");
        let methods = |calls: Vec<(String, Value)>| calls.into_iter().map(|(method, _)| method).collect::<Vec<_>>();
        let (calls, entry) = played(async move |client| open(&client, "/w", new(true)).await, &core).await;
        assert_eq!(entry.unwrap().number, 9);
        assert_eq!(calls[2].1["value"], json!({ "base": "main", "head": "x", "title": "T", "body": "B", "draft": true }));
        assert_eq!(methods(calls), ["git/status", "git/push", "github/pr/create"]);
        assert_eq!(methods(played(async move |client| open(&client, "/w", new(false)).await, &core).await.0), ["github/pr/create"]);
        // Without a push there is nothing that a request could be opened from.
        let refuses = |method: &str, asked: &Value| if method == "git/push" { Err("! [rejected] x -> x (fetch first)") } else { core(method, asked) };
        let (calls, answer) = played(async move |client| open(&client, "/w", new(true)).await, refuses).await;
        assert_eq!((methods(calls), answer), (vec!["git/status".to_owned(), "git/push".to_owned()], Err(Refusal::Git(git::Refusal::RemoteIsAhead))));
        // The push is one of whatever is checked out.
        let (calls, answer) = played(async move |client| open(&client, "/w", new(true)).await, on("other")).await;
        assert_eq!((methods(calls), answer), (vec!["git/status".to_owned()], Err(Refusal::OtherBranch)));
    }

    #[test]
    fn the_steps_that_failed_are_named() {
        let job = |steps: &[(&str, &str)]| json!({ "steps": steps.iter().map(|(name, went)| json!({ "name": name, "conclusion": went })).collect::<Vec<_>>() });
        assert_eq!(failed_steps(&job(&[("a", "success"), ("cargo\ntest", "failure"), ("b", "cancelled")])), ["cargo test"]);
        assert_eq!(failed_steps(&job(&[("a", "success"), ("b", "cancelled")])), ["b"]);
        assert!(failed_steps(&json!({})).is_empty());
    }
}
