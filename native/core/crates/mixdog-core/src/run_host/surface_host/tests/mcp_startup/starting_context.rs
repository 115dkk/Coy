use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn starting_context_does_not_wait_for_the_first_connect() {
    let (url, accepted, server) = spawn_stuck_server().await;
    let h = harness(vec![http_server_config("linear", &url)]);
    let cwd = h._artifacts.path();
    h.runtime.start_runtime(&cwd.to_string_lossy()).unwrap();
    accepted.wait().await;
    let preview = h.host.starting_context(cwd, "anthropic-oauth", "claude-opus-4-6", false).await.unwrap();
    let answer = preview.measure(None);
    assert_eq!(answer["waiting"], json!(["linear"]));
    assert!(answer["window"].is_null());
    assert!(!answer["parts"].as_array().unwrap().iter().any(|part| part["key"] == "mcp"));
    h.hub.close_all().await;
    server.abort();
}

struct Seat(Arc<dyn ThreadState>);
#[async_trait]
impl mixdog_core_session::session::NewThreadRoute for Seat {
    async fn adopt(&self, thread: &ThreadId, _: Option<&Route>) -> Result<Route, String> {
        Ok(AnthropicRoutes.route(thread))
    }
    async fn adopt_control(&self, thread: &ThreadId) -> Result<Route, String> {
        self.adopt(thread, None).await
    }
    async fn seat(&self, thread: &ThreadId) -> Result<(), String> {
        self.0.patch_header(thread, AnthropicRoutes.route(thread), vec![]).await.map_err(|e| format!("{e:?}"))
    }
}

struct Eager;
#[async_trait]
impl FeatureDenied for Eager {
    async fn denied(&self, _: Option<&Header>) -> Result<Vec<String>, String> {
        Ok(vec![])
    }
    async fn snapshot(&self, session: Option<&Header>) -> Result<GateSnapshot, String> {
        let loading =
            ["mcp__own__ping", "mcp__github__list", "mcp__github__read", "memory"].into_iter().map(|name| (name.to_owned(), ToolLoading::Eager)).collect();
        let on = session.is_some_and(mixdog_store::agent_mode::ultracode_on);
        Ok(GateSnapshot { loading, feature_only: (!on).then(|| "ultracode".to_owned()).into_iter().collect(), ..Default::default() })
    }
}

fn part<'a>(answer: &'a Value, key: &str) -> &'a Value {
    answer["parts"].as_array().unwrap().iter().find(|row| row["key"] == key).unwrap_or_else(|| panic!("missing {key}: {answer}"))
}

fn check_totals(answer: &Value) {
    let rows = answer["parts"].as_array().unwrap();
    let sum = |items: &[Value]| items.iter().map(|item| item["tokens"].as_u64().unwrap()).sum::<u64>();
    assert_eq!(sum(rows), answer["tokens"]);
    for row in rows {
        assert!(row["tokens"].as_u64().unwrap() > 0);
        if let Some(items) = row["items"].as_array() {
            assert_eq!(sum(items), row["tokens"]);
            assert!(items.is_sorted_by_key(|item| (std::cmp::Reverse(item["tokens"].as_u64().unwrap()), item["name"].as_str().unwrap().to_owned())));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[allow(clippy::disallowed_methods, reason = "test files on the test thread")]
async fn starting_context_prices_only_the_folders_and_models_own_files_and_servers() {
    use crate::run_host::prompt_rebuild::tests::{composer_with, style_plugin};
    let data = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let cwd = project.path();
    let file = cwd.join("AGENTS.md");
    let write = |path: PathBuf, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(file.clone(), "fileMarker");
    write(other.path().join("AGENTS.md"), "otherMarker");
    write(cwd.join(".coy/project.id"), "acme\n");
    write(data.path().join("projects/acme.md"), "---\nid: acme\nlabel: Acme\n---\nprojectMarker");
    write(data.path().join("prompt-layers/rules.md"), "---\nfamilies: claude\nplugins: pdf\n---\nmodelMarker");
    write(data.path().join("prompt-layers/skill.md"), "---\nfamilies: claude\nskill: plugin:pdf:forms\n---\nreplacedMarker");
    write(data.path().join("prompt-layers/general.md"), &format!("---\nenabled: false\n---\n{}", "Global sentence. ".repeat(100)));
    write(data.path().join("prompt-layers/switch.md"), "---\nfamilies: claude\nbase-on: layer/general\n---");
    write(data.path().join("prompt-layers/other.md"), "---\nfamilies: gpt\n---\notherLayerMarker");
    let mut composer = composer_with(data.path(), json!({"instructionFiles":"agents"}));
    let (skills, skill) = style_plugin(data.path());
    write(skill, "---\nname: forms\ndescription: manifestMarker\n---\nskillMarker");
    composer.skills = Arc::new(skills);
    let observed = composer.observed.clone();
    let (url, _, own) = spawn_mcp_http_server(vec![("ping", "ownMarker"), ("hidden", "deferredMarker")], None).await;
    let (remote, _, github) = spawn_mcp_http_server(vec![("list", "pluginMarker"), ("read", "pluginMarker2")], None).await;
    let mut plugin = http_server_config("github", &remote);
    plugin.plugin_id = Some("pdf".into());
    let h = configured_harness(vec![http_server_config("own", &url), plugin], None, |s| {
        s.prompt = Arc::new(composer);
        s.feature_denied = Arc::new(Eager);
        s.workflow = Arc::new(Catalog);
        s.pool = ["read", "memory", "agent", "ultracode"].map(builtin_tool).to_vec();
        Some(Arc::new(Seat(s.threads.clone())))
    });
    let scope = h.runtime.start_runtime(&h._artifacts.path().to_string_lossy()).unwrap();
    for name in ["own", "github"] {
        wait_server_ready(&h.hub, &scope, name).await;
    }
    let answer = h.host.starting_context(cwd, "anthropic-oauth", "claude-opus-4-6", false).await.unwrap().measure(Some(200_000));
    assert!(observed.take_requests().is_empty());
    assert_eq!(h.directory.residency_snapshot().loaded_sessions, 0);
    assert!(h.directory.stored_header(&ThreadId::from(PREVIEW_THREAD)).await.is_none());
    assert_eq!(answer["window"], 200_000);
    assert_eq!(answer["waiting"], json!([]));
    check_totals(&answer);
    let keys: Vec<_> = answer["parts"].as_array().unwrap().iter().map(|r| r["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["base", "model", "files", "project", "agents", "skills", "memory", "tools", "mcp"], "{answer}");
    assert!(!answer.to_string().contains("Marker") && !answer.to_string().contains("prefers tabs"));
    let layers = &part(&answer, "model")["items"];
    assert_eq!(layers.as_array().unwrap().len(), 2);
    assert!(!answer.to_string().contains("general.md"));
    std::fs::remove_file(data.path().join("prompt-layers/switch.md")).unwrap();
    let without = h.host.starting_context(cwd, "anthropic-oauth", "claude-opus-4-6", false).await.unwrap().measure(None);
    assert!(part(&answer, "base")["tokens"].as_u64() > part(&without, "base")["tokens"].as_u64());
    write(data.path().join("prompt-layers/switch.md"), "---\nfamilies: claude\nbase-on: layer/general\n---");
    assert_eq!(layers[0]["name"], "skill.md");
    assert_eq!(layers[1]["name"], "rules.md");
    assert_eq!(part(&answer, "files")["items"][0]["name"], json!(file));
    let servers = part(&answer, "mcp")["items"].as_array().unwrap();
    assert_eq!(servers.len(), 2);
    assert_eq!(servers[0]["name"], "github");
    assert_eq!(servers[0]["plugin"], "pdf");
    assert_eq!(servers[1]["name"], "own");
    assert!(servers[1].get("plugin").is_none());
    let next = h.host.starting_context(other.path(), "openai", "gpt-5", false).await.unwrap().measure(None);
    assert_eq!(part(&next, "files")["items"][0]["name"], json!(other.path().join("AGENTS.md")));
    assert_eq!(part(&next, "model")["items"][0]["name"], "other.md");
    assert!(!next.to_string().contains("github"));
    let on = h.host.starting_context(cwd, "anthropic-oauth", "claude-opus-4-6", true).await.unwrap().measure(None);
    assert!(part(&on, "base")["tokens"].as_u64() > part(&answer, "base")["tokens"].as_u64());
    assert!(part(&on, "tools").to_string().contains("ultracode"));
    assert!(!part(&answer, "tools").to_string().contains("ultracode"));
    write(
        file.clone(),
        "fileMarker\n\n---\n\n# Core Memory\n\n## /not-a-file/secretMarker\n\n---\n\n# Project Instructions\n\n---\n\n# Available Agents\n\nsecretMarker",
    );
    let changed = h.host.starting_context(cwd, "anthropic-oauth", "claude-opus-4-6", false).await.unwrap().measure(None);
    assert!(!changed.to_string().contains("Marker"));
    assert_eq!(part(&changed, "files")["items"].as_array().unwrap().len(), 1);
    assert!(part(&changed, "files")["tokens"].as_u64() > part(&answer, "files")["tokens"].as_u64());
    assert!(h.directory.loaded_ids().is_empty());
    h.hub.close_all().await;
    own.abort();
    github.abort();
}

struct Catalog;
#[async_trait]
impl WorkflowSurface for Catalog {
    async fn target(&self, header: &Header, id: &str, mode: Option<&str>) -> Result<WorkflowTarget, SurfaceFailure> {
        let mut target = PlainWorkflow.target(header, id, mode).await?;
        target.agent_catalog_context = "# Available Agents\n\n- Worker: agentMarker".into();
        target.pack_context = "# Workflow\n\nworkflowMarker".into();
        Ok(target)
    }
    async fn live_denied_tools(&self, _: &Header, _: &Value) -> Result<Vec<String>, SurfaceFailure> {
        Ok(vec![])
    }
    async fn internal_tools(&self, _: &Header) -> Result<Vec<Value>, SurfaceFailure> {
        Ok(vec![])
    }
    async fn orchestration_instructions(&self, _: &str) -> Result<String, SurfaceFailure> {
        Ok(String::new())
    }
}

/// As servers are by default: the prompt has a line for each, and their tools are loaded when they are needed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn starting_context_counts_the_line_of_a_server_for_that_server() {
    let (url, _, server) = spawn_mcp_http_server(vec![("list", "One."), ("read", "Two.")], None).await;
    let mut plugin = http_server_config("github", &url);
    plugin.plugin_id = Some("acme".into());
    let h = harness(vec![plugin]);
    let cwd = h._artifacts.path();
    let scope = h.runtime.start_runtime(&cwd.to_string_lossy()).unwrap();
    wait_server_ready(&h.hub, &scope, "github").await;
    let answer = h.host.starting_context(cwd, "anthropic-oauth", "claude-opus-4-6", false).await.unwrap().measure(None);
    check_totals(&answer);
    let servers = part(&answer, "mcp")["items"].as_array().unwrap();
    assert_eq!((servers.len(), &servers[0]["name"], &servers[0]["plugin"]), (1, &json!("github"), &json!("acme")), "{answer}");
    assert!(servers[0]["tokens"].as_u64().unwrap() < 60, "a line, and not the tools: {answer}");
    h.hub.close_all().await;
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[allow(clippy::disallowed_methods, reason = "test files on the test thread")]
async fn starting_context_matches_the_composition_of_thread_start() {
    let data = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let cwd = project.path();
    std::fs::write(cwd.join("AGENTS.md"), "Write tests.").unwrap();
    std::fs::create_dir(data.path().join("prompt-layers")).unwrap();
    std::fs::write(data.path().join("prompt-layers/all.md"), "Keep it short.").unwrap();
    std::fs::create_dir(data.path().join("projects")).unwrap();
    std::fs::write(data.path().join("projects/common.md"), "Use Rust.").unwrap();
    let h = configured_harness(vec![], None, |s| {
        let mut composer = crate::run_host::prompt_rebuild::tests::composer_with(data.path(), json!({"instructionFiles":"agents"}));
        composer.skills = Arc::new(crate::run_host::prompt_rebuild::tests::style_plugin(data.path()).0);
        s.prompt = Arc::new(composer);
        s.workflow = Arc::new(Catalog);
        s.pool = ["read", "memory", "agent"].map(builtin_tool).to_vec();
        Some(Arc::new(Seat(s.threads.clone())))
    });
    let preview = h.host.starting_context(cwd, "anthropic-oauth", "claude-opus-4-6", false).await.unwrap().measure(None);
    let id = start_thread(&h.directory, "op-compare", json!({"opId":"op-compare", "kind":"project", "projectPath":cwd})).await;
    let header = h.directory.stored_header(&id).await.unwrap();
    assert!(!header.contains_key("promptOrigins"));
    let status = crate::run_host::context_world::tests::new_thread_status(id, header).await;
    // The gauge counts the lines of the tools that are loaded later as a part of the prompt.
    for keys in [&["agents"][..], &["memory"], &["skills"], &["system", "tools", "mcp"]] {
        let of = |rows: &Value| -> f64 {
            let named = |row: &&Value| {
                let key = row["key"].as_str().unwrap();
                keys.contains(&key) || (keys.contains(&"system") && matches!(key, "base" | "model" | "files" | "project"))
            };
            rows.as_array().unwrap().iter().filter(named).map(|row| row["tokens"].as_f64().unwrap()).sum()
        };
        assert_eq!(of(&status["composition"]), of(&preview["parts"]), "{keys:?}: {preview} vs {}", status["composition"]);
    }
    h.hub.close_all().await;
}
