//! What is asked of GitHub, by way of the core and its `gh`: each question as the calls that it takes, and each refusal as a kind that has words
//! of its own or is told in GitHub's. What the core does, tried against it on 2026-12-26 with a stand-in for `gh`:
//! - It answers `github/pr/view` without the commit that the request is at. That comes from `github/request` with `pr.view`, which is asked
//!   first: whoever merges what they have seen then never merges more than that.
//! - Only `github/request` is refused while GitHub is switched off in Coy. The lists come all the same, so the switch is asked for.
//! - Behind each refusal of a change it puts that the change was not tried again. That is true of all of them, and is left out.
//! - The checks are those that GitHub has as runs. What another service reports in the older way is only in the numbers.

use std::sync::Arc;

use gpui_kit::{App, SharedString};
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, engine::Client};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::super::changes_view::git;
use super::super::folder::Folder;
use super::super::fs::Trouble;
use super::model::{Category, Check, CheckRun, Detail, Entry, File, Repo, Way, in_order};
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
        Some(match data["code"].as_str().unwrap_or_default() {
            "FEATURE_DISABLED" => Refusal::Off { fixed: false },
            "INSTALL_UNSUPPORTED" | "INSTALL_UNAVAILABLE" | "INSTALL_FAILED" => Refusal::NotInstalled(message.trim().to_owned().into()),
            "INSTALL_NOT_VISIBLE" => Refusal::NotFoundYet,
            _ if says("GitHub CLI is not installed") => Refusal::NoGh,
            // It advises to sign in there as well, so it comes first.
            _ if says("no git remotes found") || says("point to a known GitHub host") => Refusal::NoRemote,
            _ if says("gh auth login") || says("Bad credentials") || says("(HTTP 401)") => Refusal::SignIn,
            _ if says("error connecting to") || says("did not answer within") || says("i/o timeout") || says("no such host") => {
                if is_change {
                    Refusal::Unsure
                } else {
                    Refusal::NoAnswer
                }
            }
            _ if says("rate limit") => Refusal::TooOften,
            _ if says("Head branch was modified") || says("(HTTP 409)") => Refusal::Moved,
            _ if says("not allowed on this repository") => Refusal::NotThisWay,
            _ if says("already exists") && says("pull request") => Refusal::Exists,
            _ if says("No commits between") => Refusal::NoCommits,
            _ if says("Could not resolve to a") || says("(HTTP 404)") => Refusal::Gone,
            _ if says("Resource not accessible") || says("Must have admin rights") || says("must have push access") || says("(HTTP 403)") => Refusal::NoAccess,
            "COMMAND_FAILED" if data["domain"] == "github" => {
                // A checkout is done by Git, which has its own reasons.
                match git::Refusal::told(data) {
                    Some(refusal) => Refusal::Git(refusal),
                    None if says("not a git repository") => Refusal::Git(git::Refusal::Other(Trouble::NoRepository)),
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
    /// The request of a branch that no list has, because it is over or there are too many.
    pub of_branch: Option<Entry>,
}

/// A request as it is at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Looked {
    /// The commit that it was at before the rest was asked for.
    pub sha: String,
    pub detail: Detail,
    /// In the order of the list.
    pub checks: Vec<Check>,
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
    /// Merges this commit and no other.
    Merge {
        sha: String,
        way: Way,
    },
    Close,
    Checkout,
    Comment(String),
}

/// GitHub for a folder. Each call gives a future that any executor can await, and works on when it is dropped.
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

    /// The requests of the folder; `branch` is the one that is checked out, if it can have one.
    pub fn lists(&self, branch: Option<String>) -> impl Future<Output = Answer<Lists>> + Send + 'static + use<> {
        self.run(async move |client, cwd| lists(&client, &cwd, branch).await)
    }

    pub fn look(&self, number: u64, repo: Option<Repo>) -> impl Future<Output = Answer<Looked>> + Send + 'static + use<> {
        self.run(async move |client, cwd| look(&client, &cwd, number, repo).await)
    }

    /// One page of the files, and whether there are more.
    pub fn files(&self, number: u64, repo: Repo, page: usize) -> impl Future<Output = Answer<(Vec<File>, bool)>> + Send + 'static + use<> {
        self.run(async move |client, cwd| {
            let input = json!({ "action": "pr.files", "number": number, "limit": PAGE, "page": page });
            let (files, more) = page_of(&client, &cwd, input, &repo).await?;
            Ok((files, more))
        })
    }

    /// The names of the steps that failed, by the job.
    pub fn steps(&self, run: u64, repo: Repo) -> impl Future<Output = Answer<Vec<(u64, Vec<String>)>>> + Send + 'static + use<> {
        self.run(async move |client, cwd| {
            let (jobs, _): (Vec<Value>, _) = page_of(&client, &cwd, json!({ "action": "run.jobs", "id": run, "limit": PAGE }), &repo).await?;
            Ok(jobs.iter().filter_map(|job| Some((job["id"].as_u64()?, failed_steps(job)))).collect())
        })
    }

    /// All that a job has written.
    pub fn log(&self, job: u64, repo: Repo) -> impl Future<Output = Answer<String>> + Send + 'static + use<> {
        self.run(async move |client, cwd| {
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

    /// Any call that is not about the folder.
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

async fn repo(client: &Client, cwd: &str) -> Answer<Repo> {
    let answer = request(client, cwd, json!({ "action": "repo.view" }), &Repo::default()).await?;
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

async fn lists(client: &Client, cwd: &str, branch: Option<String>) -> Answer<Lists> {
    is_on(client).await?;
    let (categories, repo) = tokio::join!(call(client, "github/pr/list", json!({ "cwd": cwd })), repo(client, cwd));
    let (categories, repo): (Vec<Category>, _) = (read("github/pr/list", categories?)?, repo?);
    let missing = branch.filter(|branch| *branch != repo.default_branch && super::model::of_branch(&categories, branch).is_none());
    let of_branch = match missing {
        Some(branch) => of_branch(client, cwd, &branch).await,
        None => None,
    };
    Ok(Lists { categories, repo, of_branch })
}

/// The request of the branch that is checked out, also one that is over; `None` when it has none or that cannot be known.
async fn of_branch(client: &Client, cwd: &str, branch: &str) -> Option<Entry> {
    let around = call(client, "git/requestContext", json!({ "cwd": cwd, "input": { "paths": [], "base": "" } })).await.ok()?;
    let number = around["pr"]["number"].as_u64().filter(|number| *number > 0)?;
    let detail: Detail = read("github/pr/view", call(client, "github/pr/view", json!({ "cwd": cwd, "value": number })).await.ok()?).ok()?;
    Some(detail.entry).filter(|entry| entry.head == branch)
}

async fn look(client: &Client, cwd: &str, number: u64, known: Option<Repo>) -> Answer<Looked> {
    let of_folder = match known {
        Some(repo) => repo,
        None => repo(client, cwd).await?,
    };
    let first = request(client, cwd, json!({ "action": "pr.view", "number": number }), &of_folder).await?;
    let sha = first["data"]["head"]["sha"].as_str().unwrap_or_default().to_owned();
    let (detail, checks) = tokio::join!(call(client, "github/pr/view", json!({ "cwd": cwd, "value": number })), checks(client, cwd, number, &of_folder));
    Ok(Looked { sha, detail: read("github/pr/view", detail?)?, checks: checks?, repo: of_folder })
}

async fn checks(client: &Client, cwd: &str, number: u64, repo: &Repo) -> Answer<Vec<Check>> {
    let mut checks = Vec::new();
    for page in 1..=CHECK_PAGES {
        let input = json!({ "action": "pr.checks", "number": number, "limit": PAGE, "page": page });
        let (some, more): (Vec<CheckRun>, _) = page_of(client, cwd, input, repo).await?;
        checks.extend(some.into_iter().map(Check::from));
        if !more {
            break;
        }
    }
    Ok(in_order(checks))
}

/// A job that was stopped has a step that was, which is where it stood.
fn failed_steps(job: &Value) -> Vec<String> {
    let steps = job["steps"].as_array().map(Vec::as_slice).unwrap_or_default();
    let of = |wanted: &[&str]| -> Vec<String> {
        let failed = steps.iter().filter(|step| step["conclusion"].as_str().is_some_and(|went| wanted.contains(&went)));
        failed.filter_map(|step| step["name"].as_str()).map(super::model::one_line).collect()
    };
    let failed = of(&["failure", "timed_out"]);
    if failed.is_empty() { of(&["cancelled"]) } else { failed }
}

async fn do_it(client: &Client, cwd: &str, number: u64, act: Act, repo: &Repo) -> Answer<()> {
    let input = match act {
        Act::Merge { sha, way } => json!({ "action": "pr.merge", "number": number, "sha": sha, "method": way.method() }),
        Act::Close => json!({ "action": "pr.close", "number": number }),
        Act::Comment(body) => json!({ "action": "pr.comment", "number": number, "body": body }),
        Act::Checkout => return call(client, "github/pr/checkout", json!({ "cwd": cwd, "value": number })).await.map(drop),
    };
    request(client, cwd, input, repo).await.map(drop)
}

async fn open(client: &Client, cwd: &str, new: New) -> Answer<Entry> {
    let New { base, head, title, body, draft, push } = new;
    if push {
        // As the view of the changes does it.
        git::call(client, "git/push", json!({ "cwd": cwd })).await.map_err(Refusal::Git)?;
    }
    let value = json!({ "base": base, "head": head, "title": title, "body": body, "draft": draft });
    read("github/pr/create", call(client, "github/pr/create", json!({ "cwd": cwd, "value": value })).await?)
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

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
        let missing = untranslated(on.iter().chain(&[NoCommits, Unsure, NotInstalled("".into()), NotFoundYet, Said("".into())]).map(Refusal::key));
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

    #[tokio::test]
    async fn what_was_pushed_meanwhile_is_not_merged() {
        let (seen, now) = ("a".repeat(40), "b".repeat(40));
        // GitHub takes the commit that it is told, or refuses.
        let github = {
            let now = now.clone();
            move |_: &str, asked: &Value| match asked["action"].as_str() {
                Some("pr.merge") if asked["sha"] != now.as_str() => Err("gh: Head branch was modified. Review and try the merge again. (HTTP 409)"),
                Some("pr.merge") => Ok(json!({ "data": { "merged": true } })),
                Some("pr.view") => Ok(json!({ "data": { "head": { "sha": now } } })),
                Some("pr.checks") => Ok(json!({ "data": [], "hasMore": false })),
                _ => Ok(json!({ "number": 7, "state": "OPEN", "headRefName": "x" })),
            }
        };
        let merge = |sha: &str| Act::Merge { sha: sha.to_owned(), way: Way::Squash };
        let act = merge(&seen);
        let (calls, answer) = played(async move |client| do_it(&client, "/w", 7, act, &known()).await, &github).await;
        assert_eq!(answer, Err(Refusal::Moved));
        let asked = json!({ "action": "pr.merge", "number": 7, "sha": seen, "method": "squash", "repo": "o/n", "hostname": "github.com" });
        assert_eq!(calls, [("github/request".to_owned(), asked)], "it says which commit it means, and nothing is tried again");
        // The document looks again, and then the new one is what the person sees and merges.
        let (_, looked) = played(async move |client| look(&client, "/w", 7, Some(known())).await, &github).await;
        let act = merge(&looked.unwrap().sha);
        assert_eq!(played(async move |client| do_it(&client, "/w", 7, act, &known()).await, &github).await.1, Ok(()));
    }

    #[tokio::test]
    async fn the_commit_is_asked_for_before_what_is_shown_of_it() {
        let check =
            |id: usize| json!({ "id": id, "name": format!("c{id}"), "status": "completed", "conclusion": if id == 150 { "failure" } else { "success" } });
        let github = |method: &str, asked: &Value| match (method, asked["action"].as_str(), asked["page"].as_u64()) {
            (_, Some("pr.view"), _) => Ok(json!({ "data": { "head": { "sha": "abc" } } })),
            (_, Some("pr.checks"), Some(page)) => {
                let ids = if page == 1 { 0..100 } else { 100..180 };
                Ok(json!({ "data": ids.map(check).collect::<Vec<_>>(), "hasMore": page == 1 }))
            }
            _ => Ok(json!({ "number": 7, "title": "T", "headRefName": "x", "files": [{ "path": "a", "additions": 1, "deletions": 0 }], "changedFiles": 1 })),
        };
        let (calls, looked) = played(async |client| look(&client, "/w", 7, Some(known())).await, github).await;
        let looked = looked.unwrap();
        assert_eq!((calls[0].1["action"].as_str(), looked.sha.as_str()), (Some("pr.view"), "abc"));
        assert_eq!((looked.checks.len(), looked.checks[0].name.as_str()), (180, "c150"), "all pages, and the one that failed first");
        assert_eq!((looked.detail.entry.title.as_str(), looked.detail.files[0].path.as_str()), ("T", "a"));
    }

    #[tokio::test]
    async fn the_request_of_a_branch_is_looked_for_where_no_list_has_it() {
        let github = |method: &str, asked: &Value| {
            Ok(match method {
                "config/getToolModuleSettings" => json!({ "git": { "enabled": true, "installed": true } }),
                "github/pr/list" => json!([{ "key": "all", "label": "x", "prs": [{ "number": 1, "headRefName": "one", "state": "OPEN" }] }]),
                "git/requestContext" => json!({ "pr": { "number": 5 } }),
                "github/pr/view" => json!({ "number": asked["value"], "headRefName": "old", "state": "MERGED" }),
                _ => json!({ "repo": "o/n", "hostname": "github.com", "data": { "default_branch": "main", "allow_squash_merge": false } }),
            })
        };
        let of = async |branch: &str| {
            let branch = Some(branch.to_owned());
            let (calls, lists) = played(async move |client| lists(&client, "/w", branch).await, github).await;
            (calls.iter().any(|(method, _)| method == "git/requestContext"), lists.unwrap())
        };
        let (asked, lists) = of("old").await;
        assert_eq!((asked, lists.of_branch.map(|entry| (entry.number, entry.state))), (true, Some((5, "MERGED".into()))));
        assert_eq!(lists.repo.ways, [Way::Merge, Way::Rebase]);
        assert!(!of("one").await.0 && !of("main").await.0, "a list has it, and the default branch has none");
        assert_eq!(of("other").await.1.of_branch, None, "that is another branch's by now");
    }

    #[tokio::test]
    async fn a_feature_that_is_off_is_told_before_anything_is_asked() {
        let off = |code: Value| move |_: &str, _: &Value| Ok(json!({ "git": { "enabled": false, "installed": true, "localGitUnavailableCode": code } }));
        for (code, fixed) in [(Value::Null, false), (json!("envDisabled"), true)] {
            let (calls, answer) = played(async |client| lists(&client, "/w", None).await, off(code)).await;
            assert_eq!((calls.len(), answer), (1, Err(Refusal::Off { fixed })));
        }
    }

    #[tokio::test]
    async fn a_branch_that_is_not_on_github_is_pushed_first() {
        let new = |push| New { base: "main".into(), head: "x".into(), title: "T".into(), body: "B".into(), draft: true, push };
        let opened = json!({ "number": 9, "title": "T" });
        let core = |method: &str, _: &Value| Ok(if method == "git/push" { json!("") } else { opened.clone() });
        let methods = |calls: Vec<(String, Value)>| calls.into_iter().map(|(method, _)| method).collect::<Vec<_>>();
        let (calls, entry) = played(async move |client| open(&client, "/w", new(true)).await, core).await;
        assert_eq!(entry.unwrap().number, 9);
        assert_eq!(calls[1].1["value"], json!({ "base": "main", "head": "x", "title": "T", "body": "B", "draft": true }));
        assert_eq!(methods(calls), ["git/push", "github/pr/create"]);
        assert_eq!(methods(played(async move |client| open(&client, "/w", new(false)).await, core).await.0), ["github/pr/create"]);
        // Without a push there is nothing that a request could be opened from.
        let (calls, answer) = played(async move |client| open(&client, "/w", new(true)).await, |_, _| Err("! [rejected] x -> x (fetch first)")).await;
        assert_eq!((methods(calls), answer), (vec!["git/push".to_owned()], Err(Refusal::Git(git::Refusal::RemoteIsAhead))));
    }

    #[test]
    fn the_steps_that_failed_are_named() {
        let job = |steps: &[(&str, &str)]| json!({ "steps": steps.iter().map(|(name, went)| json!({ "name": name, "conclusion": went })).collect::<Vec<_>>() });
        assert_eq!(failed_steps(&job(&[("a", "success"), ("cargo\ntest", "failure"), ("b", "cancelled")])), ["cargo test"]);
        assert_eq!(failed_steps(&job(&[("a", "success"), ("b", "cancelled")])), ["b"]);
        assert!(failed_steps(&json!({})).is_empty());
    }
}
