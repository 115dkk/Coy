//! Claiming a backup folder: a taken name and two racing claims get different folders.

use std::path::Path;
use std::sync::Arc;

use mixdog_core_api::mock::MockStatePublisher;

use super::*;
use crate::config::ConfigLanes;

pub(in crate::config) async fn open(dir: &Path) -> Config {
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let (config, _) = Config::open(dir.join("mixdog-config.json"), Arc::new(MockStatePublisher::default()), lanes).await.expect("opens");
    config
}

/// File work of a test runs as a job on the write lane, as the pass's own does.
pub(in crate::config) async fn lane<R: Send + 'static>(job: impl FnOnce(&InLane<DurabilityIo>) -> R + Send + 'static) -> R {
    super::super::on_lane(mixdog_rt::testing::tokens().durability_io, job).await.expect("lane job")
}

/// `path` written with `text`, its folder made first.
pub(in crate::config) async fn put(path: std::path::PathBuf, text: String) {
    lane(move |lane| {
        mixdog_statefile::create_dir_all(lane, path.parent().expect("parent")).expect("folder");
        mixdog_statefile::write_file_stepped(lane, &path, text.as_bytes(), &mixdog_statefile::Opts::default()).expect("file");
    })
    .await;
}

/// Two claims of the same name are given different folders (`mkdirSync` throwing `EEXIST` moves on to the next
/// name): a name already taken, and two claims racing for one name.
#[tokio::test]
async fn claims_that_collide_get_different_folders() {
    let dir = tempfile::tempdir().expect("dir");
    let parent = dir.path().to_path_buf();
    let taken = parent.join("defaults-separation-x");
    lane({
        let taken = taken.clone();
        move |lane| mixdog_statefile::create_dir_all(lane, &taken).expect("taken")
    })
    .await;
    let claimed = lane({
        let parent = parent.clone();
        move |lane| claim_dir(lane, &parent, "defaults-separation-x").expect("claim")
    })
    .await;
    assert_eq!(claimed, parent.join("defaults-separation-x-1"), "a taken name moves on to the next");

    let claim = |parent: std::path::PathBuf| lane(move |lane| claim_dir(lane, &parent, "defaults-separation-y").expect("claim"));
    let (first, second) = tokio::join!(claim(parent.clone()), claim(parent.clone()));
    assert_ne!(first, second, "two claims for one name never share a folder");
    let mut names: Vec<_> = [first, second].iter().map(|dir| dir.file_name().expect("name").to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["defaults-separation-y", "defaults-separation-y-1"]);
}

#[allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "reads test config and backup entries on the test thread")]
fn read_disk_json(dir: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(dir.join("mixdog-config.json")).expect("config file")).expect("valid json")
}

#[allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "counts test backups on the test thread")]
fn backup_count(dir: &Path) -> usize {
    let backups = dir.join("backups");
    if !backups.exists() { 0 } else { std::fs::read_dir(backups).expect("backups dir").count() }
}

const UPGRADE_MS: i64 = 1_800_000_000_123;

#[tokio::test]
async fn pre_v3_upgrade_stamps_the_version_once_without_a_backup() {
    let dir = tempfile::tempdir().expect("dir");
    put(dir.path().join("mixdog-config.json"), serde_json::to_string(&json!({ "defaultsVersion": 2, "agent": { "default": "workflow-lead" } })).unwrap()).await;

    let config = open(dir.path()).await;
    config.separate_defaults(UPGRADE_MS).await.expect("upgrade");

    let on_disk = read_disk_json(dir.path());
    assert_eq!(on_disk["defaultsVersion"], json!(3));
    assert!(on_disk["agent"].get("modules").is_none());
    assert_eq!(backup_count(dir.path()), 0);

    // The version marker alone does not need a backup.
    let restarted = open(dir.path()).await;
    restarted.separate_defaults(UPGRADE_MS + 60_000).await.expect("restart");
    assert!(read_disk_json(dir.path())["agent"].get("modules").is_none());
    assert_eq!(backup_count(dir.path()), 0);
}

#[tokio::test]
async fn fresh_install_stamps_the_version_on_first_write() {
    let dir = tempfile::tempdir().expect("dir");
    let config = open(dir.path()).await;
    config.separate_defaults(UPGRADE_MS).await.expect("fresh separate");
    assert!(config.separate_desktop_defaults_stamping(UPGRADE_MS, Some(UPGRADE_MS)).await.expect("desktop pass"));

    let on_disk = read_disk_json(dir.path());
    assert_eq!(on_disk["defaultsVersion"], json!(3));
    assert_eq!(mixdog_ai::effort::DEFAULT_EFFORT, "high");

    let restarted = open(dir.path()).await;
    restarted.separate_defaults(UPGRADE_MS + 60_000).await.expect("restart");
    assert_eq!(backup_count(dir.path()), 0);
}

/// Loading old flags must not change the chosen effort or stamp unrelated routes.
#[tokio::test]
async fn retired_route_keys_are_dropped_on_read_and_the_next_save() {
    let dir = tempfile::tempdir().expect("dir");
    put(
        dir.path().join("mixdog-config.json"),
        serde_json::to_string(&json!({
            "defaultsVersion": 3,
            "agent": {
                "autoEffortBase": "low",
                "workflowRoutes": { "lead": { "effortAuto": true, "fallbacks": [{ "autoEffort": false, "effort": "low" }] } },
                "maintenance": { "webhook": { "autoEffort": true } },
                "modules": { "autoEffort": { "enabled": true } },
                "default": "workflow-lead",
                "presets": [{ "id": "workflow-lead", "name": "WORKFLOW LEAD", "provider": "openai", "model": "gpt-5", "effort": "high", "effortAuto": true }],
                "agents": { "worker": { "provider": "openai", "model": "gpt-5", "effort": "medium", "autoEffort": true } },
                "modelSettings": { "openai/gpt-5": { "effort": "high", "effortAuto": false, "fast": false } }
            }
        }))
        .unwrap(),
    )
    .await;

    let config = open(dir.path()).await;
    let check = |agent: &Value| {
        let text = agent.to_string();
        for key in ["autoEffortBase", "effortAuto", "autoEffort"] {
            assert!(!text.contains(key), "retired key {key} in {text}");
        }
        assert_eq!(agent["presets"][0]["effort"], "high");
        assert_eq!(agent["agents"]["worker"]["effort"], "medium");
        assert_eq!(agent["workflowRoutes"]["lead"]["fallbacks"][0]["effort"], "low");
    };
    check(&Value::Object(config.agent()));
    assert!(read_disk_json(dir.path())["agent"].get("autoEffortBase").is_some());
    config
        .update_agent(|agent| {
            agent.insert("instructionFiles".into(), json!("off"));
            Ok(())
        })
        .await
        .expect("save");
    check(&read_disk_json(dir.path())["agent"]);
}
