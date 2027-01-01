use std::sync::Mutex;

use mixdog_core_api::mock::MockStatePublisher;

use super::*;
use crate::config::ConfigLanes;

#[derive(Default)]
struct Recorded(Mutex<Vec<Value>>);

#[async_trait]
impl SettingsEffects for Recorded {
    fn set_configured_shell(&self, command: &str) {
        self.0.lock().unwrap().push(json!(["setShell", command]));
    }
    async fn installed_shells(&self) -> Vec<String> {
        vec!["pwsh.exe".into(), "powershell.exe".into()]
    }
    fn note_prompt_cache_changed(&self) {
        self.0.lock().unwrap().push(json!(["promptCache"]));
    }
    fn note_cache_warming_enabled(&self, enabled: bool) {
        self.0.lock().unwrap().push(json!(["cacheWarming", enabled]));
    }
    async fn sync_developer_option(&self, id: &str) {
        self.0.lock().unwrap().push(json!(["syncDeveloper", id]));
    }
}

async fn settings(dir: &tempfile::TempDir, agent: &Value, shell_env: Option<String>) -> (Settings, Arc<Recorded>) {
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let path = dir.path().join("mixdog-config.json");
    std::fs::write(&path, serde_json::to_vec(&json!({ "agent": agent, "desktop": { "zoom": 1 } })).unwrap()).unwrap();
    let (config, _) = Config::open(path, Arc::new(MockStatePublisher::default()), lanes).await.unwrap();
    let effects = Arc::new(Recorded::default());
    let env: SettingsEnv = Arc::new(move |name| if name == "COY_SHELL" { shell_env.clone() } else { None });
    (Settings::new(config, effects.clone(), env), effects)
}

async fn reopen(dir: &tempfile::TempDir) -> Settings {
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let (config, _) = Config::open(dir.path().join("mixdog-config.json"), Arc::new(MockStatePublisher::default()), lanes).await.unwrap();
    Settings::new(config, Arc::new(Recorded::default()), Arc::new(|_| None)).with_data_dir(dir.path())
}

/// What is chosen about the prompt cache is stored whole, tells the warmer, and is there after a restart; a refused write
/// changes nothing.
#[tokio::test]
async fn the_prompt_caches_settings_are_stored_whole_and_a_refused_write_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (s, effects) = settings(&dir, &json!({ "compaction": { "auto": false } }), None).await;
    let first = json!({
        "keep": true, "share": 10, "before": "refresh", "whenStopped": "leave", "whenGone": "leave",
        "rule": "share", "beforeApplies": true, "whenStoppedApplies": true, "whenGoneApplies": true
    });
    assert_eq!(s.prompt_cache(), first);
    let changed = s.set_prompt_cache(&json!({ "share": 5, "whenStopped": "compact", "whenGone": "summarise" })).await.unwrap();
    assert_eq!((&changed["share"], &changed["whenGone"], &changed["whenGoneApplies"]), (&json!(5), &json!("summarise"), &json!(false)));
    assert_eq!((&changed["whenStopped"], &changed["whenStoppedApplies"]), (&json!("compact"), &json!(false)));
    assert_eq!(*effects.0.lock().unwrap(), vec![json!(["promptCache"])]);
    assert!(s.set_prompt_cache(&json!({ "keep": false, "share": 21 })).await.is_err());
    assert_eq!(reopen(&dir).await.prompt_cache(), changed);
    s.set_cache_warming_enabled(&json!(true)).await.unwrap();
    let off = s.set_prompt_cache(&json!({ "keep": false })).await.unwrap();
    assert_eq!((&off["rule"], &off["whenStoppedApplies"]), (&json!("off"), &json!(false)), "off is off, whatever was on before this setting");
}

#[tokio::test]
async fn an_older_prompt_cache_client_can_still_choose_a_summary_without_changing_when_renewal_stops() {
    use mixdog_app_protocol::v2::cache::{CacheBefore, CacheWhenStopped, PromptCacheChange, PromptCacheSettings};

    let dir = tempfile::tempdir().unwrap();
    let (s, _) = settings(&dir, &json!({ "promptCache": { "whenStopped": "headEdits" } }), None).await;
    let change: PromptCacheChange = serde_json::from_value(json!({ "before": "summary" })).unwrap();
    assert_eq!(json!(change), json!({ "before": "compact" }));
    let answer = s.set_prompt_cache(&json!(change)).await.unwrap();
    let settings: PromptCacheSettings = serde_json::from_value(answer).unwrap();
    assert_eq!(settings.before, CacheBefore::Compact);
    assert_eq!(settings.when_stopped, CacheWhenStopped::HeadEdits);
    assert!(!settings.when_stopped_applies, "it is kept, and counts again under the refresh");
}

#[test]
fn a_prompt_cache_answer_from_an_older_core_leaves_the_context_alone_when_renewal_stops() {
    use mixdog_app_protocol::v2::cache::{CacheBefore, CacheWhenStopped, PromptCacheSettings};

    let old = json!({
        "keep": true, "share": 10, "before": "summary", "whenGone": "leave",
        "rule": "share", "beforeApplies": true, "whenGoneApplies": true
    });
    let settings: PromptCacheSettings = serde_json::from_value(old).unwrap();
    assert_eq!(settings.before, CacheBefore::Compact);
    assert_eq!(settings.when_stopped, CacheWhenStopped::Leave);
    assert!(settings.when_stopped_applies);
}

/// The phone cannot look on the computer whose shell it changes.
#[tokio::test]
async fn the_shell_is_told_with_those_there_are() {
    let dir = tempfile::tempdir().unwrap();
    let (s, _) = settings(&dir, &json!({ "shell": { "command": "powershell.exe" } }), None).await;
    let told = s.system_shell_and_choices().await;
    assert_eq!((&told["command"], &told["installed"]), (&json!("powershell.exe"), &json!(["pwsh.exe", "powershell.exe"])));
}

#[test]
fn windows_offers_only_its_own_bash_beside_powershell() {
    let env: SettingsEnv = Arc::new(|_| None);
    let parse = |name: &str, available| shell_command(Some(&json!(name)), true, available);
    for name in ["bash", "bash.exe", r"C:\Git\bin\bash.exe", "wsl.exe", "cmd.exe"] {
        assert!(parse(name, true).is_err());
    }
    assert!(parse("coy-bash", false).is_err());
    assert!(shell_command(Some(&json!("coy-bash")), false, true).is_err());
    for (name, kind) in [("auto", "powershell"), ("pwsh.exe", "powershell"), ("coy-bash", "bash")] {
        let status = shell_config(parse(name, true).unwrap(), &env, true, true);
        assert_eq!(status["kind"], kind);
        assert_eq!(status["coyBashAvailable"], true);
    }
    assert_eq!(shell_config(String::new(), &env, true, false)["coyBashAvailable"], false);
    let named: SettingsEnv = Arc::new(|_| Some(" pwsh ".into()));
    let told = |command: &str, env: &SettingsEnv| {
        let status = shell_config(command.into(), env, true, true);
        ["command", "effective", "automatic"].map(|key| status[key].as_str().unwrap().to_owned())
    };
    assert_eq!(told("", &named), ["", "pwsh", "pwsh"]);
    assert_eq!(told("coy-bash", &env), ["coy-bash", "coy-bash", ""]);
}
