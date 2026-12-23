#![allow(clippy::disallowed_methods, reason = "test setup")]
//! What the workbench of the desktop reads from the answers of `projectFs/*` and `project/*`.

use std::path::Path;

use mixdog_core_api::error::CoreError;
use serde_json::Value;
use serde_json::json;

use super::service::Env;
use super::service::call_local;
use super::service::env;

async fn ask(env: &Env, method: &'static str, params: Value) -> Result<Value, CoreError> {
    let mut all = json!({ "root": env.root.to_string_lossy() });
    all.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
    call_local(env, method, all).await
}

/// The code of a refusal, which has words for the log and for a person beside it.
fn code(answer: Result<Value, CoreError>) -> String {
    match answer {
        Err(CoreError::DomainError { code: Some(code), message: Some(message), .. }) if !message.is_empty() => code.to_string(),
        other => panic!("no refusal with a code and words: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_is_taken_not_possible_or_gone_is_refused_with_its_code() {
    let env = env();
    let create = |name: &str, directory: bool| ask(&env, "projectFs/create", json!({ "relDir": "", "name": name, "directory": directory }));
    assert_eq!(create("new", true).await.unwrap(), json!({}));
    assert_eq!(code(create("new", true).await), "EEXIST", "a folder that is there, as for a file");
    assert_eq!(code(create("a.txt", false).await), "EEXIST");
    assert_eq!(create("new/deep/er", true).await.unwrap(), json!({}), "the folders on the way may be there");
    assert_eq!(code(create("what?", false).await), "EINVAL");
    #[cfg(unix)]
    assert_eq!(code(create(&"n".repeat(300), true).await), "ENAMETOOLONG");
    assert_eq!(code(ask(&env, "projectFs/rename", json!({ "rel": "a.txt", "newName": "a:b" })).await), "EINVAL");
    assert_eq!(code(ask(&env, "projectFs/rename", json!({ "rel": "gone", "newName": "b" })).await), "ENOENT");
    assert_eq!(code(ask(&env, "projectFs/writeText", json!({ "rel": "gone", "content": "x", "expectedContent": "" })).await), "ENOENT");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_takes_the_name_it_is_given_and_otherwise_finds_one() {
    let env = env();
    let copy = |name: Value| ask(&env, "projectFs/copy", json!({ "rel": "a.txt", "targetDirRel": "src", "name": name }));
    assert_eq!(copy(json!(" b.txt ")).await.unwrap(), json!({ "name": "b.txt" }));
    assert_eq!(std::fs::read_to_string(env.root.join("src/b.txt")).unwrap(), "one\n");
    assert_eq!(code(copy(json!("b.txt")).await), "alreadyExists");
    for name in ["../b", "x/b", "..", ""] {
        assert_eq!(code(copy(json!(name)).await), "EINVAL", "{name}");
    }
    assert_eq!(copy(Value::Null).await.unwrap(), json!({ "name": "a.txt" }));
    assert_eq!(copy(Value::Null).await.unwrap(), json!({ "name": "a copy.txt" }));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_link_says_that_it_is_one_and_nothing_goes_through_it() {
    use std::os::unix::fs::symlink;
    let env = env();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("kept.txt"), "needle\n").unwrap();
    symlink(elsewhere.path(), env.root.join("folder-link")).unwrap();
    symlink("a.txt", env.root.join("file-link")).unwrap();
    symlink("nowhere", env.root.join("dead-link")).unwrap();
    let listed = ask(&env, "projectFs/listDir", json!({ "rel": "" })).await.unwrap();
    let entry = |name: &str| listed.as_array().unwrap().iter().find(|entry| entry["name"] == name).unwrap().clone();
    assert_eq!(entry("folder-link"), json!({ "name": "folder-link", "dir": true, "link": true }));
    assert_eq!(entry("file-link"), json!({ "name": "file-link", "dir": false, "link": true }));
    assert_eq!(entry("dead-link"), json!({ "name": "dead-link", "dir": false, "link": true }));
    assert_eq!(entry("src"), json!({ "name": "src", "dir": true }), "nothing new for what is no link");

    let found = ask(&env, "projectFs/searchText", json!({ "options": { "query": "needle" } })).await.unwrap();
    assert_eq!(found["matchCount"], 0);
    let refused = ask(&env, "projectFs/listDir", json!({ "rel": "folder-link" })).await;
    assert!(matches!(refused, Err(CoreError::PermissionDenied { .. })), "it leads out of the project: {refused:?}");

    std::fs::create_dir(env.root.join("holds")).unwrap();
    symlink("../src", env.root.join("holds/inner")).unwrap();
    ask(&env, "projectFs/copy", json!({ "rel": "holds", "targetDirRel": "", "name": "holds too" })).await.unwrap();
    assert_eq!(std::fs::read_link(env.root.join("holds too/inner")).unwrap(), Path::new("../src"), "the link is copied, not what it leads to");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_says_what_it_left_out() {
    let env = env();
    std::fs::File::create(env.root.join("large.log")).unwrap().set_len(2 * 1024 * 1024 + 1).unwrap();
    let found = ask(&env, "projectFs/searchText", json!({ "options": { "query": "one" } })).await.unwrap();
    assert_eq!((&found["matchCount"], &found["limitHit"]), (&json!(1), &json!(false)));
    assert_eq!((&found["filesLimitHit"], &found["skippedLarge"]), (&json!(false), &json!(1)));
    let narrowed = ask(&env, "projectFs/searchText", json!({ "options": { "query": "one", "include": "*.txt" } })).await.unwrap();
    assert_eq!(narrowed["skippedLarge"], 0, "nobody asked for that file");
}

#[tokio::test(flavor = "multi_thread")]
async fn git_never_sees_the_marker_of_a_project() {
    let env = env();
    let git = |folder: &Path, args: &[&str]| {
        let out = std::process::Command::new("git").current_dir(folder).args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let project = env.root.join("package");
    std::fs::create_dir(&project).unwrap();
    call_local(&env, "project/create", json!({ "path": project.to_string_lossy() })).await.unwrap();
    assert!(project.join(".coy/project.id").is_file());
    // It was a project before it was a repository.
    git(&env.root, &["init", "-q"]);
    let marked = |all: String| all.lines().any(|line| line.ends_with(".coy/project.id"));
    let new_files = || git(&env.root, &["status", "--porcelain", "--untracked-files=all"]);
    assert!(marked(new_files()));
    call_local(&env, "project/touch", json!({ "path": project.to_string_lossy() })).await.unwrap();
    assert!(!marked(new_files()));
    git(&env.root, &["add", "-A"]);
    assert!(!marked(git(&env.root, &["ls-files"])));
}
