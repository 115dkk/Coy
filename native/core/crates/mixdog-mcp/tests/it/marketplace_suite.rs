#![allow(clippy::disallowed_methods, reason = "local marketplace fixtures on the test thread")]
use super::*;
use std::fs;
use std::path::Path;

fn write(root: &Path, file: &str, value: Value) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, value.to_string()).unwrap();
}
fn market(root: &Path, entries: Value) {
    write(root, ".claude-plugin/marketplace.json", json!({"name":"example","owner":{"name":"test"},"plugins":entries}))
}

#[tokio::test(flavor = "multi_thread")]
async fn broken_entries_are_visible_and_installing_a_subfolder_only_publishes_that_folder() {
    let (_temp, r) = registry();
    let root = r.base.join("catalog");
    market(
        &root,
        json!([
            {"name":"p","source":"./sub","strict":false,"version":"one"},
            {"name":"q","source":{"source":"npm","package":"example"}},
            {"name":"oops","source":"./../escape"},
            {"name":"absolute","source":"/etc"},
            {"name":"backslash","source":"./C:\\escape"},
            {"name":"bad","source":"./com1.json"},
            {"name":"unsafe","source":{"source":"github","repo":"owner/repo","ref":"--upload-pack"}},
            {"name":"malformed","source":{"source":"git-subdir","url":"owner/repo","path":"./sub","sha":"abcd"}},
            null
        ]),
    );
    write(&root, "sub/.mcp.json", json!({"mcpServers":{}}));
    let added = r.call("plugins/addPlugin", json!({"source":root})).await.unwrap();
    assert_eq!(added["action"], "selectPlugin");
    let rows = added["marketplace"]["plugins"].as_array().unwrap();
    assert_eq!(rows.len(), 9);
    assert!(rows[1..].iter().all(|p| p["installable"] == false && p["reason"].is_string()));
    let result = r.call("plugins/installMarketplacePlugin", json!({"marketplace":"example","plugin":"p"})).await.unwrap();
    assert!(!r.events().iter().any(|event| event.starts_with("connect:")));
    let folder = Path::new(result["plugin"]["root"].as_str().unwrap());
    assert!(folder.join(".claude-plugin/plugin.json").exists());
    assert!(!folder.join(".claude-plugin/marketplace.json").exists());
    assert!(!root.join("sub/.claude-plugin").exists());
    assert_eq!(result["status"]["plugins"][0]["marketplace"], "example");
    r.call("plugins/removeMarketplace", json!({"marketplace":"example"})).await.unwrap();
    assert!(folder.is_dir());
    assert!(root.is_dir());
    r.call("plugins/addMarketplace", json!({"source":root})).await.unwrap();
    r.call("plugins/removeMarketplace", json!({"marketplace":"example","removePlugins":true})).await.unwrap();
    assert!(!folder.exists());
    assert!(root.is_dir());
}

#[tokio::test(flavor = "multi_thread")]
async fn idle_update_preserves_old_version_on_error_and_reports_additions_until_acknowledged() {
    let (_temp, r) = registry();
    let root = r.base.join("market");
    market(&root, json!([{"name":"p","source":"./","version":"ignored"}]));
    let manifest = ".claude-plugin/plugin.json";
    write(&root, manifest, json!({"name":"p","version":"one"}));
    let result = r.call("plugins/addPlugin", json!({"source":root})).await.unwrap();
    let id = &result["plugin"]["id"];
    assert_eq!(result["action"], "installed");
    let status = || r.call("plugins/pluginsStatus", json!({}));
    write(&root, manifest, json!({"name":"p","version":"two"}));
    write(&root, "hooks/hooks.json", json!({"hooks":{"Stop":[{"hooks":[{"type":"command","command":"never run"}]}]}}));
    write(&root, ".mcp.json", json!({"mcpServers":{"new":{"command":"never run"}}}));
    let list = r.call("plugins/refreshMarketplaces", json!({})).await.unwrap();
    // Looking by hand is told, and does not put off the round that installs (`tick(3, …)` below).
    assert!(list["lastCheck"].as_i64().is_some_and(|at| at > 1_000_000_000_000));
    assert_eq!(list["marketplaces"][0]["plugins"][0]["updateAvailable"], true);
    assert_eq!(list["status"]["plugins"][0]["updateAvailable"], true);
    let tick = |time, idle| r.service.check_updates(time, Arc::new(move || idle));
    tick(1, true).await.unwrap();
    assert_eq!(status().await.unwrap()["plugins"][0]["version"], "one");
    r.call("plugins/setAutoUpdate", json!({"marketplace":"example","enabled":true})).await.unwrap();
    tick(2, false).await.unwrap();
    assert_eq!(status().await.unwrap()["plugins"][0]["version"], "one");
    fs::write(root.join(manifest), "{").unwrap();
    tick(3, true).await.unwrap();
    let old = status().await.unwrap();
    assert!(old["plugins"][0]["updateError"].is_string());
    assert_eq!(old["plugins"][0]["version"], "one");
    write(&root, manifest, json!({"name":"p","version":"two"}));
    tick(4, true).await.unwrap();
    assert_eq!(status().await.unwrap()["plugins"][0]["version"], "one");
    tick(86_400_003, true).await.unwrap();
    let next = status().await.unwrap();
    assert_eq!(next["plugins"][0]["version"], "two");
    assert_eq!(next["plugins"][0]["added"], json!(["hook:Stop", "mcp:new"]));
    assert!(next["plugins"][0]["updateError"].is_null());
    assert!(r.base.join("data/plugins/marketplaces.json.bak").is_file());
    r.call("plugins/acknowledgePluginUpdate", json!({"plugin":id})).await.unwrap();
    assert_eq!(status().await.unwrap()["plugins"][0]["added"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_installable_or_empty_repository_does_not_register_a_plugin() {
    let (_temp, r) = registry();
    let root = r.base.join("empty");
    fs::create_dir_all(&root).unwrap();
    assert!(r.call("plugins/addPlugin", json!({"source":root})).await.unwrap_err().contains("not a plugin"));
    market(&root, json!([]));
    assert_eq!(r.call("plugins/addPlugin", json!({"source":root})).await.unwrap()["action"], "noInstallablePlugins");
    assert!(!r.base.join("data/plugins/registry.json").exists());
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn links_cannot_turn_a_selected_subdirectory_into_an_external_copy() {
    let (_temp, r) = registry();
    let root = r.base.join("catalog");
    market(&root, json!([{"name":"p","source":"./sub"}]));
    fs::create_dir_all(root.join("sub")).unwrap();
    std::os::unix::fs::symlink(&r.base, root.join("sub/out")).unwrap();
    use std::os::unix::fs::symlink;
    write(&root, "other/skills/shared/SKILL.md", json!("shared"));
    write(&root, "other/.claude-plugin/plugin.json", json!({"name":"p","skills":"./skills"}));
    symlink("../other/skills", root.join("sub/skills")).unwrap();
    symlink("../other/.claude-plugin", root.join("sub/.claude-plugin")).unwrap();
    symlink("skills/shared/SKILL.md", root.join("sub/file")).unwrap();
    symlink("../../data", root.join("sub/escape")).unwrap();
    symlink("b", root.join("sub/a")).unwrap();
    symlink("a", root.join("sub/b")).unwrap();
    symlink(".", root.join("sub/loop")).unwrap();
    symlink("missing", root.join("sub/broken")).unwrap();
    let result = r.call("plugins/addPlugin", json!({"source":root})).await.unwrap();
    let folder = Path::new(result["plugin"]["root"].as_str().unwrap());
    for file in ["file", "skills/shared/SKILL.md"] {
        assert_eq!(fs::read_to_string(folder.join(file)).unwrap(), "\"shared\"");
        assert!(!folder.join(file).is_symlink());
    }
    for name in ["out", "escape", "a", "b", "loop", "broken"] {
        assert!(fs::symlink_metadata(folder.join(name)).is_err());
    }
    assert!(root.join("sub/skills").is_symlink());
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn linked_sources_have_a_bounded_chain_and_a_reason_when_unavailable() {
    let (_temp, r) = registry();
    let root = r.base.join("catalog");
    write(
        &root,
        ".claude-plugin/marketplace.json",
        json!({"name":"example","owner":{"name":"test"},"metadata":{"description":"from metadata"},"plugins":[
            {"name":"eight","source":"./link8"},{"name":"nine","source":"./link9"},{"name":"out","source":"./outside"}
        ]}),
    );
    write(&root, "link0/shared", json!(42));
    for i in 1..=9 {
        std::os::unix::fs::symlink(format!("link{}", i - 1), root.join(format!("link{i}"))).unwrap();
    }
    std::os::unix::fs::symlink("..", root.join("outside")).unwrap();
    let result = r.call("plugins/addMarketplace", json!({"source":root})).await.unwrap();
    assert_eq!(result["marketplace"]["description"], "from metadata");
    let rows = result["marketplace"]["plugins"].as_array().unwrap();
    assert_eq!(rows[0]["installable"], true);
    assert!(rows[1..].iter().all(|row| row["reason"].is_string()));
    let result = r.call("plugins/installMarketplacePlugin", json!({"marketplace":"example","plugin":"eight"})).await.unwrap();
    assert!(Path::new(result["plugin"]["root"].as_str().unwrap()).join("shared").is_file());
}

// GitRunner's default checkout is the real Git implementation. No legacy run calls are needed.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "downloads public marketplaces and plugins using Git"]
async fn real_marketplaces() {
    let (_temp, r) = registry();
    let cases: &[(&str, &[(&str, &str)])] = &[
        ("anthropics/claude-plugins-official", &[("agent-sdk-dev", "path"), ("aikido", "url")]),
        ("anthropics/skills", &[("document-skills", "path")]),
        ("anthropics/claude-code", &[("code-review", "git-subdir"), ("feature-dev", "git-subdir"), ("pr-review-toolkit", "git-subdir")]),
        ("obra/superpowers-marketplace", &[("superpowers", "url")]),
        ("wshobson/agents", &[]),
        ("115dkk/agent-skills", &[("115dkk-skills", "path")]),
        ("115dkk/good-korean-claude", &[("good-korean-claude", "path")]),
        ("115dkk/gpt-harness", &[("gpt-harness", "path")]),
    ];
    let mut failures = Vec::new();
    for (source, _) in cases {
        if let Err(e) = r.call("plugins/addMarketplace", json!({"source":source})).await {
            failures.push(format!("{source}: {e}"));
        }
    }
    let list = r.call("plugins/listMarketplaces", json!({})).await.unwrap();
    let markets = list["marketplaces"].as_array().unwrap();
    for market in markets {
        let entries = market["plugins"].as_array().unwrap();
        let available = entries.iter().filter(|e| e["installable"] == true).count();
        let mut reasons = std::collections::BTreeMap::new();
        for entry in entries.iter().filter(|e| e["installable"] != true) {
            *reasons.entry(entry["reason"].as_str().unwrap()).or_insert(0) += 1;
        }
        println!("{}: {} entries, {available} installable, {reasons:?}", market["source"], entries.len());
    }
    for (source, installs) in cases {
        let Some(market) = markets.iter().find(|m| m["source"] == *source) else { continue };
        for (name, kind) in *installs {
            match r.call("plugins/installMarketplacePlugin", json!({"marketplace":market["id"],"plugin":name})).await {
                Ok(reply) => {
                    let plugin = &reply["plugin"];
                    let spec = &plugin["pluginSource"];
                    let actual = if spec.is_string() { "path" } else { spec["source"].as_str().unwrap() };
                    assert_eq!(actual, *kind);
                    assert!(Path::new(plugin["root"].as_str().unwrap()).join(".claude-plugin/plugin.json").is_file());
                    println!("installed {source}: {name} ({kind})");
                }
                Err(e) => failures.push(format!("{source}/{name}: {e}")),
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    assert_eq!(markets.len(), cases.len());
    let (skills, roles) = components(&r).await;
    for name in ["code-review:code-review", "feature-dev:feature-dev", "pr-review-toolkit:review-pr"] {
        assert!(skills.iter().any(|s| s.name == name && !s.description.is_empty()), "{name}: {:?}", skills.iter().map(|s| &s.name).collect::<Vec<_>>());
    }
    for name in ["feature-dev:code-architect", "feature-dev:code-explorer", "pr-review-toolkit:code-reviewer"] {
        assert!(roles.iter().any(|r| r.id == name && !r.description.is_empty()), "{name}: {roles:?}");
    }
}

/// Set the three COY_TEST_* paths to trusted, local checkouts. Only edit the installed copies:
/// omit the model judge, and redirect both harness startup scripts to a scratch home.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires local plugin checkouts, bash and python3"]
async fn owner_marketplaces_run_real_command_hooks() {
    use mixdog_mcp::hook_bus::{HookBus, HookCommon, ToolCall};
    let (_temp, r) = registry();
    let install = |key: &str| r.call("plugins/addPlugin", json!({"source":std::env::var(key).unwrap()}));
    let ko = install("COY_TEST_KOREAN").await.unwrap();
    let harness = install("COY_TEST_HARNESS").await.unwrap();
    let skills = install("COY_TEST_SKILLS").await.unwrap();
    assert!(skills["status"]["plugins"].as_array().unwrap().iter().any(|p| p["name"] == "115dkk-skills" && p["skillCount"] == 4));
    let installed = |v: &Value| PathBuf::from(v["plugin"]["root"].as_str().unwrap());
    let korean = installed(&ko);
    let gpt = installed(&harness);
    assert!(gpt.join("bin/gpt-agent").is_file());
    assert!(!gpt.join("plugins").exists());
    let file = "hooks/hooks.json";
    let read = |path: &Path| serde_json::from_slice::<Value>(&fs::read(path.join(file)).unwrap()).unwrap();
    let mut hooks = read(&korean);
    let groups = hooks["hooks"]["PreToolUse"].as_array_mut().unwrap();
    groups.retain(|v| !v.to_string().contains("korean_judge.py"));
    assert_eq!(groups.len(), 2);
    fs::remove_file(korean.join("hooks/korean_judge.py")).unwrap();
    write(&korean, file, hooks);
    let mut hooks = read(&gpt);
    let commands = hooks["hooks"]["SessionStart"][0]["hooks"].as_array_mut().unwrap();
    assert_eq!(commands.len(), 2);
    let link = gpt.join("hooks/link-commands.sh");
    let script = fs::read_to_string(&link).unwrap();
    assert!(script.contains("/usr/local/bin"));
    fs::write(&link, script.replace("/usr/local/bin", "\"$HOME/bin\"")).unwrap();
    for command in commands {
        command["command"] = json!(format!(
            "HOME=\"${{CLAUDE_PLUGIN_DATA}}\" CONTEXT_GUARD_SETTINGS=\"${{CLAUDE_PLUGIN_DATA}}/settings.json\" {}",
            command["command"].as_str().unwrap()
        ));
    }
    write(&gpt, file, hooks);
    let data = r.base.join("data");
    let tokens = mixdog_rt::testing::tokens();
    let manager = Arc::new(mixdog_spawn::LocalProcessManager::new(tokens.spawn_io, Default::default()));
    let bus = HookBus::new(data.clone(), tokens.maintenance_io, manager, None, None, None, None);
    let cwd = &r.base;
    let common = HookCommon::default();
    let notes = bus.session_start("s", "startup", None, cwd, &common).await;
    assert!(notes.iter().any(|s| s.contains("context_1m_guard")), "{notes:?}");
    assert!(fs::read_dir(data.join("plugins/data")).unwrap().flatten().any(|e| e.path().join("bin/gpt-agent").is_symlink()));
    for (name, args, expected) in [
        ("write", json!({"path":"ko.md","contents":"한국어 — 문서"}), "em-dash"),
        ("edit", json!({"file_path":"ko.md","new_string":"한국어 — 문서"}), "em-dash"),
        ("edit", json!({"file_path":"ko.md","old_string":"본문","new_string":"한국어 — 문서"}), "em-dash"),
        ("edit", json!({"file_path":"ko.md","view":"A","edits":[{"after":0,"text":"한글 — 내용"},{"after":1,"text":"한글 — 둘"}]}), "em-dash"),
        ("ask_user", json!({"questions":[{"question":"한국어 — 질문","options":[]}]}), "질문 검사"),
    ] {
        let decision = bus.before_tool(&ToolCall { session_id: "s", call_id: "c", name, args: &args, cwd, common: &common }).await.unwrap();
        assert_eq!(decision.action, "deny");
        let reason = decision.reason.unwrap();
        assert!(reason.contains(expected), "{reason}");
        if args.get("edits").is_some() {
            assert!(reason.matches("대상 파일").count() == 2, "{reason}");
        }
    }
    let transcript = cwd.join("test.jsonl");
    fs::write(&transcript, "{\"t\":\"session\"}\n{\"t\":\"compacted\",\"messages\":[{\"role\":\"assistant\",\"content\":\"한국어 — 답변\"}]}\n").unwrap();
    let common = HookCommon { transcript_path: Some(transcript.to_string_lossy().into_owned()), ..common };
    let stop = bus.stop("s", cwd, &common, false, None).await;
    assert!(stop.blocked, "{stop:?}");
}

/// A repository whose default branch can move between calls. No network in the regular suite.
#[derive(Default)]
struct Snapshots(Mutex<u8>);
impl GitRunner for Snapshots {
    fn run(&self, _: &[String], _: Duration) -> Result<String, String> {
        unreachable!()
    }
    fn checkout(&self, source: &str, reference: Option<&str>, _: Option<&str>, dest: &Path) -> Result<String, String> {
        let n = *self.0.lock().unwrap();
        let commit = format!("{n:040x}");
        if source == "owner/market#stable" {
            market(
                dest,
                json!([
                    {"name":"sub","source":{"source":"git-subdir","url":"owner/other","path":"plugins/p","ref":"main"}},
                    {"name":"pinned","source":{"source":"github","repo":"owner/remote","sha":format!("{:040x}",1)}},
                    {"name":"url","source":{"source":"url","url":"https://example.org/p.git"}}
                ]),
            );
        } else if source == "owner/other" {
            assert_eq!(reference, Some("main"));
            write(dest, "plugins/p/.claude-plugin/plugin.json", json!({"name":"sub","version":"same"}));
            write(dest, "plugins/p/build.json", json!(n));
            write(dest, "other.json", json!(false));
        } else {
            write(dest, ".claude-plugin/plugin.json", json!({"name":"remote"}));
        }
        Ok(commit)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn git_sources_use_versions_then_revisions_and_never_publish_mismatched_pins() {
    let snapshots = Arc::new(Snapshots::default());
    let (_temp, r) = registry_with(snapshots.clone());
    let result = r.call("plugins/addMarketplace", json!({"source":"owner/market#stable"})).await.unwrap();
    assert_eq!(result["marketplace"]["plugins"].as_array().unwrap().len(), 3);
    assert!(r.base.join("data/plugins/marketplaces/example/.claude-plugin/marketplace.json").is_file());
    let install = |plugin: &str| r.call("plugins/installMarketplacePlugin", json!({"marketplace":"example","plugin":plugin}));
    assert!(install("pinned").await.unwrap_err().contains("sha"));
    let sub = install("sub").await.unwrap();
    let path = Path::new(sub["plugin"]["root"].as_str().unwrap());
    assert!(!path.join("other.json").exists());
    assert_eq!(sub["plugin"]["ref"], "main");
    let url = install("url").await.unwrap();
    let direct = r.call("plugins/addPlugin", json!({"source":"owner/direct"})).await.unwrap();
    let target = &direct["plugin"]["id"];
    r.call("plugins/setAutoUpdate", json!({"plugin":target,"enabled":true})).await.unwrap();
    r.call("plugins/setAutoUpdate", json!({"marketplace":"example","enabled":true})).await.unwrap();
    *snapshots.0.lock().unwrap() = 1;
    let list = r.call("plugins/refreshMarketplaces", json!({"marketplace":"example"})).await.unwrap();
    assert_eq!(list["marketplaces"][0]["plugins"][0]["updateAvailable"], false);
    assert_eq!(list["marketplaces"][0]["plugins"][2]["updateAvailable"], true);
    r.service.check_updates(1, Arc::new(|| true)).await.unwrap();
    let status = r.call("plugins/pluginsStatus", json!({})).await.unwrap();
    for id in [target, &url["plugin"]["id"]] {
        let row = status["plugins"].as_array().unwrap().iter().find(|row| row["id"] == *id).unwrap();
        assert_eq!(row["commit"], format!("{:040x}", 1));
    }
    assert_eq!(fs::read_to_string(path.join("build.json")).unwrap(), "0");
    assert!(install("pinned").await.is_ok());
}

async fn components(r: &Registry) -> (Vec<mixdog_mcp::skills::Skill>, Vec<mixdog_mcp::claude_components::PluginAgent>) {
    use mixdog_rt::LaneToken;
    let data = r.base.join("data");
    let admin = Arc::new(PluginAdmin::new(data.clone(), Arc::new(NoGit), Arc::new(|| {})));
    let roots = mixdog_mcp::mcp_glue::McpGlue::skill_roots(admin, r.base.join("shipped"));
    mixdog_rt::testing::tokens()
        .maintenance_io
        .submit(&mixdog_rt::CancellationToken::new(), move |lane| {
            (mixdog_mcp::skills::collect_skills(lane, &data, &roots(lane)).skills, mixdog_mcp::claude_components::agents(lane, &data))
        })
        .unwrap()
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn explicit_paths_replace_defaults_and_the_registry_controls_both_lists() {
    let (_dir, r) = registry();
    let root = r.base.join("custom");
    write(&root, ".claude-plugin/plugin.json", json!({"name":"demo","commands":["./extras/","./single/run.md"],"agents":"./team/private/person.md"}));
    for file in ["commands/no.md", "agents/no.md", "extras/db/go.md", "single/run.md", "team/private/person.md"] {
        write(&root, file, json!("placeholder"));
        fs::write(root.join(file), "Use these\ninstructions.\n\nNot in description.").unwrap();
    }
    let result = r.call("plugins/addPlugin", json!({"source":root})).await.unwrap();
    let status = &result["status"]["plugins"][0];
    assert_eq!((status["skillCount"].as_u64(), status["commandCount"].as_u64(), status["agentCount"].as_u64()), (Some(0), Some(2), Some(1)));
    assert!(status.get("warning").is_none());
    let (skills, agents) = components(&r).await;
    assert_eq!(skills.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["demo:db:go", "demo:run"]);
    assert_eq!(skills[0].description, "Use these instructions.");
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].id, "demo:person");
    let id = &result["plugin"]["id"];
    for enabled in [false, true] {
        r.call("plugins/setPluginEnabled", json!({"plugin":id,"enabled":enabled})).await.unwrap();
        let (skills, agents) = components(&r).await;
        assert_eq!((!skills.is_empty(), !agents.is_empty()), (enabled, enabled));
    }
    r.call("plugins/removePlugin", json!({"plugin":id})).await.unwrap();
    let (skills, agents) = components(&r).await;
    assert!(skills.is_empty() && agents.is_empty());
}
