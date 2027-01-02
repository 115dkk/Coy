//! What the workbench asks of Git, through the service, in repositories of its own.
#![allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "test setup")]

use std::path::Path;
use std::path::PathBuf;

use mixdog_core_api::CoreError;
use mixdog_core_api::CoreRequest;
use mixdog_core_api::DomainService;
use mixdog_core_api::Reply;
use mixdog_core_api::call::CallContext;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::Method;
use serde_json::Value;
use serde_json::json;

use crate::golden_tests::git;
use crate::golden_tests::real_tempdir;
use crate::review_dispatch_tests::Log;
use crate::review_dispatch_tests::service_over;
use crate::service::ScmHandle;
use crate::testing::TestProcesses;

struct Desk {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    service: ScmHandle,
}

impl Desk {
    /// A repository with one commit: `a.txt`, thirty lines that are their numbers.
    fn new() -> Desk {
        let dir = real_tempdir();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "core.autocrlf", "false"]);
        git(&repo, &["config", "user.name", "Fixture"]);
        git(&repo, &["config", "user.email", "fixture@example.invalid"]);
        let desk = Desk { _dir: dir, repo, service: service_over(TestProcesses::shared(), Log::default()) };
        desk.write("a.txt", &numbers(30));
        git(&desk.repo, &["add", "."]);
        git(&desk.repo, &["commit", "-qm", "first"]);
        desk
    }

    fn write(&self, rel: &str, content: impl AsRef<[u8]>) {
        let file = self.repo.join(rel);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }

    async fn ask_in(&self, cwd: &Path, method: &'static str, params: Value) -> Result<Value, CoreError> {
        let mut all = json!({ "cwd": cwd });
        all.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
        let ctx = CallContext::connection(ConnectionId(1), mixdog_protocol::Origin::Local, Default::default());
        match self.service.call(CoreRequest { method: Method(method), params: all, op: None, ctx }).await? {
            Reply::Value(value) => Ok(value),
            Reply::Subscribe(_) => panic!("{method} answers a value"),
        }
    }

    async fn ask(&self, method: &'static str, params: Value) -> Result<Value, CoreError> {
        self.ask_in(&self.repo, method, params).await
    }
}

fn numbers(count: usize) -> String {
    (1..=count).map(|n| format!("{n}\n")).collect()
}

/// The code of a refusal and its words.
fn refused(answer: Result<Value, CoreError>) -> (String, String) {
    match answer {
        Err(CoreError::DomainError { code: Some(code), message: Some(message), .. }) => (code.to_string(), message.to_string()),
        other => panic!("no refusal with a code and words: {other:?}"),
    }
}

#[tokio::test]
async fn a_new_repository_does_not_show_the_marker_of_its_project() {
    let desk = Desk::new();
    let folder = desk.repo.parent().unwrap().join("fresh");
    assert_eq!(refused(desk.ask_in(&folder, "git/init", json!({})).await).0, "ENOENT", "not that Git were missing");
    std::fs::create_dir_all(folder.join(".coy")).unwrap();
    std::fs::write(folder.join(".coy/project.id"), "fresh\n").unwrap();
    let said = desk.ask_in(&folder, "git/init", json!({})).await.unwrap();
    assert!(said.as_str().unwrap().contains("Initialized empty Git repository"), "{said}");
    let status = desk.ask_in(&folder, "git/status", json!({})).await.unwrap();
    assert_eq!((&status["repository"], &status["files"]), (&json!(true), &json!([])));
}

#[tokio::test]
async fn git_says_which_paths_it_ignores() {
    let desk = Desk::new();
    let other = desk.repo.parent().unwrap().join("other");
    std::fs::create_dir(&other).unwrap();
    git(&other, &["init", "-q"]);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "x"]);
    git(&desk.repo, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", other.to_str().unwrap(), "sub"]);
    desk.write(".gitignore", "*.log\n!kept.log\nbuild/\n");
    desk.write(".git/info/exclude", "private\n");
    desk.write("tracked.log", "x");
    desk.write("folder/deep.log", "x");
    git(&desk.repo, &["add", "-f", "tracked.log"]);
    std::fs::create_dir(desk.repo.join("build")).unwrap();

    let mut paths = vec!["a.txt", "a.log", " spaced .log", "kept.log", "tracked.log", "private", "build", "folder/deep.log", "nowhere/b.log"];
    let mut ignored = vec!["a.log", " spaced .log", "private", "build", "folder/deep.log", "nowhere/b.log"];
    assert_eq!(desk.ask("git/checkIgnore", json!({ "paths": paths })).await.unwrap(), json!({ "ignored": ignored }));

    // Git gives up at a path of another repository, and at one behind a link. The rest is still answered.
    paths.splice(1..1, ["sub/b.log", "sub/more/c.log"]);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("folder", desk.repo.join("link")).unwrap();
        paths.splice(4..4, ["link/deep.log", "link/x"]);
    }
    paths.push("last.log");
    ignored.push("last.log");
    assert_eq!(desk.ask("git/checkIgnore", json!({ "paths": paths })).await.unwrap(), json!({ "ignored": ignored }));

    let below = desk.repo.join("folder");
    assert_eq!(desk.ask_in(&below, "git/checkIgnore", json!({ "paths": ["deep.log"] })).await.unwrap(), json!({ "ignored": ["deep.log"] }));
    assert_eq!(desk.ask("git/checkIgnore", json!({ "paths": [] })).await.unwrap(), json!({ "ignored": [] }));
    assert_eq!(desk.ask("git/checkIgnore", json!({ "paths": vec!["x.log"; 5_000] })).await.unwrap()["ignored"].as_array().unwrap().len(), 5_000);
    assert_eq!(refused(desk.ask("git/checkIgnore", json!({ "paths": vec!["x"; 5_001] })).await).1, "git paths are invalid.");
    assert_eq!(refused(desk.ask("git/checkIgnore", json!({ "paths": ["../x"] })).await).1, "git path is invalid.");
    let outside = desk.repo.parent().unwrap();
    assert_eq!(refused(desk.ask_in(outside, "git/checkIgnore", json!({ "paths": ["x"] })).await).0, "NOT_A_REPOSITORY");
}

#[tokio::test]
async fn an_earlier_picture_is_given_in_parts() {
    let desk = Desk::new();
    let picture: Vec<u8> = (0..=255).cycle().take(5_000_000).collect();
    desk.write("p.png", &picture);
    git(&desk.repo, &["add", "."]);
    git(&desk.repo, &["commit", "-qm", "picture"]);
    desk.write("p.png", "another");
    let part = |rev: &str, more: Value| {
        let mut params = json!({ "rev": rev, "path": "p.png", "encoding": "base64" });
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        desk.ask("git/showFile", params)
    };
    let bytes = |part: &Value| base64::Engine::decode(&base64::engine::general_purpose::STANDARD, part["data"].as_str().unwrap()).unwrap();
    let first = part("HEAD", json!({})).await.unwrap();
    assert_eq!((&first["encoding"], &first["size"], &first["offset"]), (&json!("base64"), &json!(5_000_000), &json!(0)));
    let mut whole = bytes(&first);
    assert_eq!(whole.len(), 4 * 1024 * 1024, "no answer is longer than a client takes");
    let second = part("HEAD", json!({ "offset": whole.len() })).await.unwrap();
    assert_eq!(second["version"], first["version"]);
    whole.extend(bytes(&second));
    assert!(whole == picture);
    assert_eq!(bytes(&part(":0", json!({ "offset": 1, "length": 3 })).await.unwrap()), [1, 2, 3]);
    assert_eq!(part("HEAD", json!({ "offset": 9_000_000 })).await.unwrap()["data"], "");
    assert_eq!(part("HEAD^", json!({})).await.unwrap_err().to_string(), "A commit hash is required.");
    let before = git(&desk.repo, &["rev-parse", "HEAD^"]);
    assert_eq!(part(&before, json!({})).await.unwrap(), Value::Null, "it was not there yet");
    assert!(matches!(part("HEAD", json!({ "length": 5_000_000 })).await, Err(CoreError::InvalidParams { .. })));
    assert!(desk.ask("git/showFile", json!({ "rev": "HEAD", "path": "a.txt" })).await.unwrap().is_string(), "as before without an encoding");

    desk.write("p.png", vec![0; 20 * 1024 * 1024 + 1]);
    git(&desk.repo, &["add", "."]);
    assert_eq!(refused(part(":0", json!({})).await).0, "FILE_TOO_LARGE");
}

#[tokio::test]
async fn a_diff_has_as_many_lines_around_it_as_are_asked_for() {
    let desk = Desk::new();
    desk.write("a.txt", numbers(30).replace("15\n", "fifteen\n"));
    let diff = |context: Value| desk.ask("git/diff", json!({ "path": "a.txt", "context": context }));
    let plain = diff(Value::Null).await.unwrap();
    assert_eq!(plain.as_str().unwrap().lines().filter(|line| line.starts_with(' ')).count(), 6, "the patch alone, as before");
    for (context, around, full) in [(0, 0, false), (1, 2, false), (14, 28, false), (15, 29, true), (u32::MAX, 29, true)] {
        let answer = diff(json!(context)).await.unwrap();
        let shown = answer["diff"].as_str().unwrap().lines().filter(|line| line.starts_with(' ')).count();
        assert_eq!((shown, &answer["fullContext"]), (around, &json!(full)), "context {context}");
    }
    desk.write("a.txt", numbers(30).replace("5\n", "five\n"));
    assert_eq!(diff(json!(1)).await.unwrap()["fullContext"], false, "several parts");
    desk.write("new.txt", "one\n");
    let new = desk.ask("git/diff", json!({ "path": "new.txt", "untracked": true, "context": 3 })).await.unwrap();
    assert_eq!((new["diff"].as_str().unwrap().contains("+one"), &new["fullContext"]), (true, &json!(true)));
}

/// The desktop and the phone send the names as Git tells them, without a sign of their own. Where that changes, nothing can be staged any more.
#[tokio::test]
async fn a_name_is_taken_as_it_is_and_from_the_top_of_the_repository() {
    let desk = Desk::new();
    // As a pattern the first one means the second.
    let (odd, like) = ("app/[id].txt", "app/i.txt");
    let all = |text: &str| [odd, like].map(|name| desk.write(name, text));
    all("one\n");
    git(&desk.repo, &["add", "."]);
    git(&desk.repo, &["commit", "-qm", "second"]);
    all("two\n");
    let below = desk.repo.join("app");
    let ask = |method: &'static str, params: Value| desk.ask_in(&below, method, params);
    let staged = || git(&desk.repo, &["diff", "--cached", "--name-only"]);
    let alone = |patch: &str| patch.contains("[id].txt") && !patch.contains("i.txt b");

    let patch = ask("git/diff", json!({ "path": odd, "worktreeOnly": true, "context": 3 })).await.unwrap()["diff"].as_str().unwrap().to_owned();
    assert!(alone(&patch), "{patch}");
    ask("git/stage", json!({ "paths": [odd] })).await.unwrap();
    assert_eq!(staged(), odd);
    ask("git/unstage", json!({ "paths": [odd] })).await.unwrap();
    assert_eq!(staged(), "");
    ask("git/applyPatch", json!({ "path": odd, "patch": patch })).await.unwrap();
    assert_eq!(staged(), odd);
    ask("git/stage", json!({ "paths": ["."] })).await.unwrap();
    assert_eq!(staged(), format!("{odd}\n{like}"));
    ask("git/commit", json!({ "message": "third" })).await.unwrap();
    let head = git(&desk.repo, &["rev-parse", "HEAD"]);
    let of_commit = async |path: &str| ask("git/showDiff", json!({ "hash": head, "path": path })).await.unwrap().as_str().unwrap().to_owned();
    assert!(alone(&of_commit(odd).await));
    assert!(of_commit(".").await.contains("i.txt b"), "all of it");
    all("three\n");
    ask("git/revertFile", json!({ "path": odd, "untracked": false, "mode": "worktree" })).await.unwrap();
    assert_eq!(git(&desk.repo, &["diff", "--name-only"]), like);
}

#[tokio::test]
async fn what_does_nothing_is_not_a_success() {
    let desk = Desk::new();
    desk.write("b [1].txt", "one\n");
    git(&desk.repo, &["add", "."]);
    git(&desk.repo, &["commit", "-qm", "second"]);
    desk.write("b [1].txt", "two\n");
    let patch = desk.ask("git/diff", json!({ "path": "b [1].txt" })).await.unwrap();
    let apply = |path: &str| desk.ask("git/applyPatch", json!({ "path": path, "patch": patch }));
    let (code, words) = refused(apply("a.txt").await);
    assert_eq!((code.as_str(), words.as_str()), ("PATCH_NOT_APPLIED", "The patch changes nothing in a.txt."));
    apply("b [1].txt").await.unwrap();
    assert_eq!(git(&desk.repo, &["diff", "--cached", "--name-only"]), "b [1].txt");
    // Below the top of the repository paths still begin there.
    git(&desk.repo, &["reset", "-q"]);
    std::fs::create_dir(desk.repo.join("folder")).unwrap();
    desk.ask_in(&desk.repo.join("folder"), "git/applyPatch", json!({ "path": "b [1].txt", "patch": patch })).await.unwrap();

    assert_eq!(refused(desk.ask("git/fetch", json!({})).await).0, "NO_REMOTE");
}

#[tokio::test]
async fn a_branch_with_work_of_its_own_is_deleted_only_by_force() {
    let desk = Desk::new();
    git(&desk.repo, &["checkout", "-q", "-b", "topic"]);
    git(&desk.repo, &["commit", "-q", "--allow-empty", "-m", "own"]);
    git(&desk.repo, &["checkout", "-q", "main"]);
    let delete = |input: Value| desk.ask("git/deleteBranch", json!({ "input": input }));
    let (_, words) = refused(delete(json!({ "branch": "topic" })).await);
    assert!(words.contains("not fully merged"), "{words}");
    delete(json!({ "branch": "topic", "force": true })).await.unwrap();
    assert_eq!(git(&desk.repo, &["branch", "--format=%(refname:short)"]), "main");
}

#[tokio::test]
async fn a_stash_is_shown_and_one_that_does_not_apply_names_the_conflict() {
    let desk = Desk::new();
    desk.write("a.txt", "changed\n");
    desk.write("new.txt", "fresh\n");
    desk.ask("git/stash", json!({ "message": "later" })).await.unwrap();
    let shown = desk.ask("git/stashDiff", json!({ "ref": "stash@{0}" })).await.unwrap();
    let shown = shown.as_str().unwrap();
    assert!(shown.contains("+changed") && shown.contains("+fresh"), "{shown}");
    assert!(desk.ask("git/stashDiff", json!({ "ref": "stash@{7}" })).await.is_err());
    assert!(desk.ask("git/stashDiff", json!({ "ref": "--help" })).await.is_err());

    desk.write("a.txt", "otherwise\n");
    git(&desk.repo, &["commit", "-qam", "meanwhile"]);
    let (_, words) = refused(desk.ask("git/stashApply", json!({ "ref": "stash@{0}" })).await);
    assert!(words.contains("CONFLICT (content): Merge conflict in a.txt"), "Git says it on stdout: {words}");
}

#[tokio::test]
async fn a_commit_without_changes_says_so() {
    let desk = Desk::new();
    let (_, words) = refused(desk.ask("git/commit", json!({ "message": "nothing" })).await);
    assert!(words.contains("nothing to commit"), "{words}");
}

/// Git's own words are English whatever the person speaks, and what the person's hooks see of the language otherwise stays.
#[cfg(unix)]
#[tokio::test]
async fn git_speaks_english_and_its_words_are_cut_and_cleaned_on_both_streams() {
    let desk = Desk::new();
    let hook = desk.repo.join(".git/hooks/pre-commit");
    let script = "#!/bin/sh\n\
        echo \"language=$LANGUAGE lc_all=${LC_ALL-unset}\"\n\
        head -c 200000 /dev/zero | tr '\\0' x\n\
        echo 'out https://me:hidden@example.org/x?token=hidden'\n\
        echo 'err https://me:hidden@example.org' >&2\n\
        [ \"$LANGUAGE\" = en ] || exit 0\n\
        exit 1\n";
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, script).unwrap();
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    git(&desk.repo, &["config", "core.hooksPath", ".git/hooks"]);
    desk.write("a.txt", "changed\n");
    git(&desk.repo, &["add", "."]);
    let (_, words) = refused(desk.ask("git/commit", json!({ "message": "x" })).await);
    assert!(words.contains("out https://[redacted]@example.org/x?token=[redacted]") && words.contains("err https://[redacted]@example.org"));
    assert!(!words.contains("hidden"));
    assert!(words.len() < 140_000, "{} bytes", words.len());
}
