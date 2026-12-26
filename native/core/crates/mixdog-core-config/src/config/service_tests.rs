use mixdog_core_api::mock::MockStatePublisher;

use super::*;
use crate::config::ConfigLanes;
use crate::config::NoEffects;
use crate::config::SettingsEnv;

/// A setter's `TypeError` (Node `settings-builtin-tools-api.mjs` `installBuiltinFeature`) and its plain `Error`
/// (`heartbeat-interval.mjs` `requireHeartbeatIntervalMinutes`) reach the window as their message and no code, which
/// an `invalidParams` answer would not carry.
#[test]
fn a_setter_error_answers_its_message() {
    let type_error = "Built-in feature must be git, memory, office, tidy, localProvider, or acpAgents.";
    let error = "heartbeat interval must be one of 30, 60, 120, 240 minutes";
    for (thrown, text) in [(ToolModulesError::InvalidArgument(type_error.into()), type_error), (ToolModulesError::Failed(error.into()), error)] {
        match tool(Err(thrown)) {
            Err(CoreError::DomainError { code: None, message: Some(message), .. }) => assert_eq!(&*message, text),
            other => panic!("{other:?}"),
        }
    }
}

/// A config that cannot be written says which of the things that a person can do something about it is, and the system's words for it.
#[test]
fn a_write_that_fails_on_the_disk_has_a_code_for_its_cause() {
    // EACCES, EPERM and EROFS, ENOSPC, EBUSY and ETXTBSY, EIO.
    #[cfg(unix)]
    let causes = [("configNoAccess", vec![13, 1, 30]), ("configDiskFull", vec![28]), ("configInUse", vec![16, 26]), ("configFailed", vec![5])];
    // ACCESS_DENIED and WRITE_PROTECT, HANDLE_DISK_FULL and DISK_FULL, SHARING_VIOLATION and LOCK_VIOLATION, IO_DEVICE.
    #[cfg(windows)]
    let causes = [("configNoAccess", vec![5, 19]), ("configDiskFull", vec![39, 112]), ("configInUse", vec![32, 33]), ("configFailed", vec![1117])];
    for (wanted, errors) in causes {
        for errno in errors {
            let error = || std::io::Error::from_raw_os_error(errno);
            let step = mixdog_statefile::Step::Write;
            for error in [ConfigError::Io(error()), ConfigError::Publish(mixdog_statefile::PublishFailure { step, error: error() })] {
                let text = error.to_string();
                match core_error(error) {
                    CoreError::DomainError { code: Some(code), message: Some(message), .. } => assert_eq!((&*code, &*message), (wanted, text.as_str())),
                    other => panic!("{errno}: {other:?}"),
                }
            }
        }
    }
}

/// Another process that is at the file is waited for, and then told of.
#[tokio::test]
async fn a_write_beside_another_process_that_keeps_the_lock_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mixdog-config.json");
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let (config, _) = Config::open(&file, Arc::new(MockStatePublisher::default()), lanes).await.unwrap();
    // This process lives, and the name after its number is not the one it goes by.
    std::fs::write(mixdog_statefile::lock_path(&file), format!("{} 1 another\n", std::process::id())).unwrap();
    let edit = json!({ "path": "quotaAutoResume", "value": false });
    match value_write(&config, &edit, false).await {
        Err(CoreError::DomainError { code: Some(code), message: Some(message), .. }) => {
            assert_eq!(&*code, "configInUse");
            assert!(message.contains("atomic lock timeout"), "{message}");
        }
        other => panic!("{other:?}"),
    }
    std::fs::remove_file(mixdog_statefile::lock_path(&file)).unwrap();
    value_write(&config, &edit, false).await.expect("written once it is free");
}

/// `setProfile(input)`: the wire carries the object as the `input` param next to `opId`, and the
/// answer and a later `getProfile` show what it set.
#[tokio::test]
async fn set_profile_applies_the_input_param() {
    let dir = tempfile::tempdir().unwrap();
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let (config, _) = Config::open(dir.path().join("mixdog-config.json"), Arc::new(MockStatePublisher::default()), lanes).await.unwrap();
    let env: SettingsEnv = Arc::new(|_| None);
    let settings = Settings::new(config, Arc::new(NoEffects), env);

    let params = json!({ "opId": "op-1", "input": { "title": "Harness", "language": "en", "experienceLevel": "expert" } });
    let set = settings_call(&settings, "config/setProfile", &params, false).await.unwrap();
    assert_eq!((set["title"].as_str(), set["language"].as_str(), set["experienceLevel"].as_str()), (Some("Harness"), Some("en"), Some("expert")));
    assert_eq!(settings_call(&settings, "config/getProfile", &json!({}), false).await.unwrap(), set);
}
/// `setSystemShell(input)`: the desktop sends `{ opId, input: { command } }` (Node `input.command`),
/// not a flat `command`.
#[tokio::test]
async fn set_system_shell_applies_the_input_param() {
    let dir = tempfile::tempdir().unwrap();
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let (config, _) = Config::open(dir.path().join("mixdog-config.json"), Arc::new(MockStatePublisher::default()), lanes).await.unwrap();
    let env: SettingsEnv = Arc::new(|_| None);
    let settings = Settings::new(config, Arc::new(NoEffects), env);

    let params = json!({ "opId": "op-1", "input": { "command": "powershell.exe" } });
    let set = settings_call(&settings, "config/setSystemShell", &params, false).await.unwrap();
    assert_eq!(set["command"], "powershell.exe");
    assert_eq!(settings_call(&settings, "config/getSystemShell", &json!({}), false).await.unwrap()["command"], "powershell.exe");
}
/// `setWorktreeSettings(patch)` stores what Node's `saveConfigAndAdopt` stores (settings-worktree-api.mjs, "defaults are not
/// stored"): only the values that differ from the defaults, and no section once every value is back at its default.
#[tokio::test]
async fn set_worktree_settings_stores_only_what_differs_from_the_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mixdog-config.json");
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let (config, _) = Config::open(file.clone(), Arc::new(MockStatePublisher::default()), lanes).await.unwrap();
    let stored = || serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap()["agent"].get("worktree").cloned();

    let set = set_worktree_settings(&config, &json!({ "maxWorktrees": 5, "branchPrefix": "ft/" })).await.unwrap();
    assert_eq!((set["maxWorktrees"].as_u64(), set["branchPrefix"].as_str(), set["unusedDays"].as_u64()), (Some(5), Some("ft/"), Some(30)));
    assert_eq!(stored(), Some(json!({ "branchPrefix": "ft/", "maxWorktrees": 5 })));

    set_worktree_settings(&config, &json!({ "maxWorktrees": 15, "branchPrefix": "" })).await.unwrap();
    assert_eq!(stored(), None);
    assert_eq!(worktree_view(&config)["maxWorktrees"], 15);
}
/// Input audit #150: a paired phone writes only the config keys Node's relay methods wrote. Each write below is one the
/// desktop makes (it succeeds from a local connection); from a relay connection it is refused before anything is applied:
/// the file and every value stay as they were. The writes Node's relay made pass.
#[tokio::test]
async fn a_relay_write_outside_nodes_relay_methods_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mixdog-config.json");
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let (config, _) = Config::open(file.clone(), Arc::new(MockStatePublisher::default()), lanes).await.unwrap();
    value_write(&config, &json!({ "opId": "op-0", "path": "desktop.keepAwake", "value": false }), false).await.unwrap();
    let refused = [
        json!({ "path": "remote.enabled", "value": false }),
        json!({ "path": "desktop.browserPermissions", "value": { "defaults": { "camera": "allow" }, "sites": [] } }),
        json!({ "path": "desktop.browserCookieAutoImport", "value": { "enabled": false, "profileId": "" } }),
        json!({ "path": "desktop.notificationVolume", "value": 10 }),
        json!({ "path": "desktop.sessionAutoDeleteCheckpoints", "value": true, "announce": "desktop" }),
        json!({ "path": "desktop.activityRailPins", "value": ["sessions"], "mode": "initializeIfMissing" }),
        json!({ "path": "quotaAutoResume", "value": { "enabled": true } }),
        json!({ "path": "toolPolicy.mode", "value": "allow" }),
        json!({ "path": "notifications.devices.pc", "value": { "scope": "off" } }),
        // An announcement Node's relay never made: another scope, or `desktop` after a write that was no `updateSetting`.
        json!({ "path": "desktop.keepAwake", "value": true, "announce": "git" }),
        json!({ "path": "desktop.activityRailPins", "value": ["sessions"], "announce": "desktop" }),
    ];
    for edit in refused {
        let params = json!({ "opId": "op-1", "path": edit["path"], "value": edit["value"], "mode": edit.get("mode"), "announce": edit.get("announce") });
        let before = (std::fs::read(&file).unwrap(), config.full());
        match value_write(&config, &params, true).await {
            Err(CoreError::DomainError { code, .. }) => assert_eq!(code.as_deref(), Some("REMOTE_DESKTOP_ONLY"), "{edit}"),
            other => panic!("{edit}: a phone's write was not refused: {other:?}"),
        }
        assert_eq!((std::fs::read(&file).unwrap(), config.full()), before, "{edit}: the refused write changed the config");
        value_write(&config, &params, false).await.unwrap_or_else(|error| panic!("{edit}: the desktop's write failed: {error:?}"));
    }
    for edit in [
        json!({ "path": "desktop.keepAwake", "value": true }),
        // Coy: ADR 0042.
        json!({ "path": "desktop.sessionAutoDeleteDays", "value": 0 }),
        json!({ "path": "desktop.sessionAutoDeleteCheckpoints", "value": false }),
        json!({ "path": "autoMode", "value": { "enabled": true }, "mode": "mergePatch" }),
        json!({ "path": "agent.autoClear.enabled", "value": false }),
        json!({ "path": "desktop.activityRailPins", "value": ["sessions", "agents"] }),
        json!({ "path": "quotaAutoResume", "value": false }),
        json!({ "path": "notifications.devices.dev1", "value": { "scope": "off" }, "mode": "mergePatch" }),
        json!({ "path": "notifications.overrides", "value": { "target": { "kind": "session", "id": "s1" }, "setting": { "mode": "always" } }, "mode": "setConversation" }),
    ] {
        let params = json!({ "opId": "op-2", "path": edit["path"], "value": edit["value"], "mode": edit.get("mode") });
        value_write(&config, &params, true).await.unwrap_or_else(|error| panic!("{edit}: Node's relay wrote it: {error:?}"));
    }
}

/// `ui/providerModels/announce` tells every client the trimmed origin, once; an origin that is not a string, is blank or is longer than
/// 128 UTF-16 units is refused and tells no one.
#[tokio::test]
async fn a_provider_models_announcement_carries_the_trimmed_origin_and_a_bad_origin_announces_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let (config, _) = Config::open(dir.path().join("mixdog-config.json"), Arc::new(MockStatePublisher::default()), lanes).await.unwrap();
    let announced = Arc::new(std::sync::Mutex::new(Vec::<(String, Value)>::new()));
    let sink = announced.clone();
    config.announce_to(Arc::new(move |method, params| sink.lock().unwrap().push((method.to_owned(), params))));
    let origin = "o".repeat(128);
    announce_provider_models(&config, &json!({ "origin": format!("  {origin}  ") })).unwrap();
    assert_eq!(*announced.lock().unwrap(), vec![("ui/providerModels/changed".to_owned(), json!({ "origin": origin }))]);
    announced.lock().unwrap().clear();
    for bad in [json!("o".repeat(129)), json!("   "), json!(7)] {
        assert!(announce_provider_models(&config, &json!({ "origin": bad })).is_err(), "{bad}");
    }
    assert!(announced.lock().unwrap().is_empty());
}

#[tokio::test]
async fn session_auto_delete_checkpoints_writes_through_desktop_settings_path() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mixdog-config.json");
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let (config, _) = Config::open(file, Arc::new(MockStatePublisher::default()), lanes).await.unwrap();
    let path = mixdog_protocol::config::keys::DESKTOP_SESSION_AUTO_DELETE_CHECKPOINTS;

    let saved = value_write(&config, &json!({ "opId": "op-1", "path": path, "value": false, "announce": "desktop" }), false).await.unwrap();
    assert_eq!(saved["values"], json!([false]));
    assert_eq!(saved["config"]["desktop"]["sessionAutoDeleteCheckpoints"], json!(false));
    assert!(!config.session_auto_delete_checkpoints());

    match value_write(&config, &json!({ "opId": "op-2", "path": path, "value": "true", "announce": "desktop" }), false).await {
        Err(CoreError::InvalidParams { path: rejected, .. }) => assert_eq!(&*rejected, path),
        other => panic!("expected invalidParams, got {other:?}"),
    }
    for relay_params in [
        json!({ "opId": "op-r2", "path": path, "value": true, "announce": "desktop" }),
        json!({ "opId": "op-r3", "path": path, "value": true, "mode": "initializeIfMissing" }),
    ] {
        match value_write(&config, &relay_params, true).await {
            Err(CoreError::DomainError { code, .. }) => assert_eq!(code.as_deref(), Some("REMOTE_DESKTOP_ONLY"), "{relay_params}"),
            other => panic!("{relay_params}: expected REMOTE_DESKTOP_ONLY, got {other:?}"),
        }
    }
    assert!(!config.session_auto_delete_checkpoints());

    let restored = value_write(&config, &json!({ "opId": "op-3", "path": path, "value": true, "announce": "desktop" }), false).await.unwrap();
    assert_eq!(restored["values"], json!([null]));
    assert!(restored["config"]["desktop"].get("sessionAutoDeleteCheckpoints").is_none());
    assert!(config.session_auto_delete_checkpoints());
}
