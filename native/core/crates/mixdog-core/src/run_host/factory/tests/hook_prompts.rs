use super::*;
use mixdog_core_api::domain::mock::{MockAttempt, MockProvider};
use mixdog_core_api::domain::provider::{Content, ErrorResponse, Role};
use mixdog_mcp::hook_bus::{HookBus, HookCommon, ToolCall as HookCall};

struct Headers;
impl crate::run_host::process::SessionHeaders for Headers {
    fn header(&self, id: &str) -> Option<Arc<mixdog_store::schema::record::Header>> {
        assert_eq!(id, "thread");
        Some(Arc::new(json!({"provider":"openrouter","model":"conversation"}).as_object().unwrap().clone()))
    }
}

async fn bus(dir: &std::path::Path, providers: Arc<GatedProviders>, config: Value, models: &[&str]) -> Arc<HookBus> {
    let registry = Arc::new(mixdog_ai::registry::providers::ProviderRegistry::new(providers));
    let facts = crate::run_host::compaction_world::tests::facts_in(dir, registry).await;
    let bus = HookBus::new(dir.into(), mixdog_rt::testing::tokens().maintenance_io, Arc::new(MockProcessManager::default()), None, None, None, None);
    let mut snapshot = mixdog_ai::catalog::CatalogSnapshot::default();
    let id = ProviderId::from("openrouter");
    snapshot.models.insert(id.clone(), models.iter().map(|m| mixdog_ai::catalog::ModelRecord::new(id.clone(), *m)).collect());
    let tokens = mixdog_rt::testing::tokens();
    let io = mixdog_ai::oauth::CredentialIo { read: tokens.interactive_io, write: tokens.durability_io };
    let meta = mixdog_ai::catalog::ModelsDevSource::new(Arc::new(Offline), dir.into(), io);
    let catalog = Arc::new(mixdog_ai::catalog::CatalogService::cold_start(snapshot, vec![], meta).await);
    let runner = crate::run_host::hook_prompts::HookPrompts {
        headers: Arc::new(Headers),
        config: Arc::new(move || config.as_object().unwrap().clone()),
        facts,
        catalog,
    };
    assert!(bus.bind_prompt(Arc::new(runner)).is_ok());
    bus
}

async fn check(bus: &HookBus, dir: &std::path::Path, handler: Value, args: Value) -> Option<String> {
    let config = json!({"hooks":{"PreToolUse":[{"hooks":[handler]}]}});
    std::fs::write(dir.join("hooks.json"), config.to_string()).unwrap();
    let common = HookCommon { provider: Some("openrouter".into()), model: Some("conversation".into()), ..Default::default() };
    let call = HookCall { session_id: "thread", call_id: "call", name: "read", args: &args, cwd: dir, common: &common };
    bus.before_tool(&call).await.map(|answer| answer.reason.unwrap())
}

#[tokio::test]
async fn prompt_hook_interpolates_only_the_rule_and_sends_one_isolated_request() {
    let dir = tempfile::tempdir().unwrap();
    let provider = scripted(&[r#"{"ok":true}"#, r#"{"ok":true}"#]);
    let bus = bus(dir.path(), GatedProviders::new(vec![("openrouter", provider.clone())]), json!({}), &[]).await;
    for rule in [r"a $ARGUMENTS b $ARGUMENTS \$1.00", r"check \$ARGUMENTS"] {
        let answer = check(&bus, dir.path(), json!({"type":"prompt","prompt":rule}), json!({"path":"$ARGUMENTS","text":"한".repeat(9000)})).await;
        assert_eq!(answer, None);
    }
    {
        let requests = lock(&provider.requests);
        assert_eq!(requests.len(), 2);
        for (i, request) in requests.iter().enumerate() {
            assert_eq!(request.options.request_kind.as_deref(), Some("hook-prompt"));
            assert_eq!(request.options.usage_session_id.as_deref(), Some("thread"));
            assert!(request.tools.is_empty() && request.messages.len() == 2 && request.messages[0].role == Role::System);
            let Content::Text(user) = &request.messages[1].content else { panic!() };
            let user: &str = user;
            let data = if i == 0 {
                let (a, b) = user.strip_prefix("a ").unwrap().strip_suffix(" $1.00").unwrap().split_once(" b ").unwrap();
                assert_eq!(a, b);
                a
            } else {
                user.strip_prefix("check $ARGUMENTS\n").unwrap()
            };
            let event: Value = serde_json::from_str(data).unwrap();
            assert_eq!(event["tool_input"]["path"], "$ARGUMENTS");
            assert!(data.contains("[… 1000 characters omitted …]"));
        }
    }
    assert!(check(&bus, dir.path(), json!({"type":"prompt","prompt":"rule"}), json!({"command":"x".repeat(64001)})).await.unwrap().contains("too large"));
}

#[tokio::test]
async fn prompt_hook_asks_only_the_session_or_its_maintainer_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let yes = r#"{"ok":true}"#;
    let (own, maintainer, other) = (scripted(&[yes; 3]), scripted(&[yes; 2]), scripted(&[yes]));
    let providers = GatedProviders::new(vec![("openrouter", own.clone()), ("xai", maintainer.clone()), ("anthropic", other.clone())]);
    let mut config = json!({
        "default":{"provider":"anthropic","model":"haiku"},
        "enabledAgents":["maintainer"],
        "agents":{"maintainer":{"provider":"xai","model":"background","account":"bound"}}
    });
    let ask = |model: &str| json!({"type":"prompt","prompt":"rule","model":model});
    for (model, listed) in [("haiku", vec!["claude-haiku-4-5", "claude-haiku-3-5"]), ("exact", vec!["exact"]), ("haiku", vec!["gpt-5"])] {
        let b = bus(dir.path(), providers.clone(), config.clone(), &listed).await;
        assert_eq!(check(&b, dir.path(), ask(model), json!({})).await, None);
    }
    config["providers"] = json!({"openrouter":{"enabled":false}});
    let b = bus(dir.path(), providers.clone(), config.clone(), &["exact"]).await;
    assert_eq!(check(&b, dir.path(), ask("exact"), json!({})).await, None);
    config["providers"] = json!({"xai":{"enabled":false}});
    let b = bus(dir.path(), providers.clone(), config.clone(), &[]).await;
    assert_eq!(check(&b, dir.path(), ask("missing"), json!({})).await, None);
    config["providers"]["openrouter"] = json!({"enabled":false});
    let b = bus(dir.path(), providers, config, &[]).await;
    assert!(check(&b, dir.path(), ask("haiku"), json!({})).await.unwrap().contains("none was ready"));
    assert!(lock(&other.requests).is_empty());
    assert_eq!(lock(&own.requests).iter().map(|r| r.model.as_str()).collect::<Vec<_>>(), ["claude-haiku-4-5", "exact", "conversation"]);
    assert_eq!(lock(&maintainer.requests).len(), 2);
    assert!(lock(&maintainer.requests).iter().all(|r| r.model == "background" && r.options.account_pin.as_deref() == Some("bound")));
}

#[tokio::test]
async fn prompt_hook_never_retries_a_spent_limit_a_lost_connection_or_a_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let limited = Arc::new(MockProvider::new([MockAttempt::Rejected(ErrorResponse { status: Some(429), headers: vec![], body: vec![] })]));
    let refused = scripted_rounds(vec![vec![StreamEvent::Refusal("private".into())], vec![StreamEvent::ServedModel("other".into())]]);
    let providers = GatedProviders::new(vec![("openrouter", refused.clone()), ("xai", limited.clone())]);
    for (config, reasons) in [
        (json!({"enabledAgents":["maintainer"],"agents":{"maintainer":{"provider":"xai","model":"m"}}}), ["limit", "connection"]),
        (json!({}), ["refused", "rejected"]),
    ] {
        let b = bus(dir.path(), providers.clone(), config, &[]).await;
        for reason in reasons {
            let answer = check(&b, dir.path(), json!({"type":"prompt","prompt":"rule"}), json!({})).await.unwrap();
            assert!(answer.contains(reason) && !answer.contains("private"), "{answer}");
        }
    }
    assert_eq!(limited.attempts.load(std::sync::atomic::Ordering::Relaxed), 2);
    assert_eq!(lock(&refused.requests).len(), 2);
}

#[tokio::test]
async fn prompt_hook_timeout_and_drop_release_the_pending_request() {
    let dir = tempfile::tempdir().unwrap();
    let held = Arc::new(tokio::sync::Notify::new());
    let provider = Arc::new(HeldScripted(Arc::try_unwrap(scripted(&["wait"])).ok().unwrap(), held.clone(), 0));
    let b = bus(dir.path(), GatedProviders::new(vec![("openrouter", provider.clone())]), json!({}), &[]).await;
    let pending = check(&b, dir.path(), json!({"type":"prompt","prompt":"check"}), json!({}));
    {
        let mut pending = std::pin::pin!(pending);
        tokio::select! {
            _ = &mut pending => panic!("the hook did not wait"),
            _ = async { while Arc::strong_count(&held)==2 { tokio::task::yield_now().await; } } => ()
        }
    }
    assert_eq!(Arc::strong_count(&held), 2, "the unanswered stream was dropped");
    let provider = Arc::new(HeldScripted(Arc::try_unwrap(scripted(&["wait"])).ok().unwrap(), held.clone(), 0));
    let b = bus(dir.path(), GatedProviders::new(vec![("openrouter", provider.clone())]), json!({}), &[]).await;
    let answer = check(&b, dir.path(), json!({"type":"prompt","prompt":"check","timeout":0.1}), json!({})).await.unwrap();
    assert!(answer.contains("took longer than 0.1 s"), "{answer}");
    assert_eq!(lock(&provider.0.requests).len(), 1);
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prompt_hook_ends_the_turn_with_a_warning_and_no_follow_up() {
    for event in ["PreToolUse", "PostToolUse", "PostToolBatch"] {
        let provider = scripted_rounds(vec![
            vec![tool_call("one", "echo"), tool_use()],
            answer_events(r#"{"ok":false,"reason":"check the draft"}"#),
            answer_events("unexpected"),
        ]);
        let world = turn_world_full(
            provider.clone(),
            Arc::new(NoMcp),
            vec![],
            false,
            None,
            Some(vec![named("echo"), named("Skill")]),
            Arc::new(MockFileService::default()),
            true,
        )
        .await;
        let data = world.workspace.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let hooks = json!({"hooks":{(event):[{"hooks":[{"type":"prompt","prompt":"Check this"}]}]}});
        std::fs::write(data.join("hooks.json"), hooks.to_string()).unwrap();
        let (id, handle) = started_thread(&world, json!({"provider":"scripted","model":"m","tools":[{"name":"echo"}]})).await;
        settled_turn(&world, &id, &handle, "go", 1).await;
        let frames = world.rig.feeds.frames(id.as_str());
        let notices: Vec<_> = frames.iter().filter(|(_, m, p)| m == "item/completed" && p["item"]["kind"] == "notice").collect();
        assert!(notices.iter().any(|(_, _, p)| p.to_string().contains("check the draft") && p.to_string().contains("warn")), "{event}: {notices:?}");
        let requests = lock(&provider.requests);
        assert_eq!(requests.len(), 2, "{event}: only the turn and the hook");
        assert_eq!(requests[1].options.request_kind.as_deref(), Some("hook-prompt"));
        let result = world
            .rig
            .store
            .records(&id)
            .into_iter()
            .find_map(|(_, record)| match record {
                Record::Item(item) => match item.body {
                    Slot::Inline(body) if body["role"] == "tool" => Some(body),
                    _ => None,
                },
                _ => None,
            })
            .expect("the tool result is recorded");
        assert_eq!(result["content"].as_str().unwrap().starts_with("echo:"), event != "PreToolUse", "{event}: {result}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prompt_hook_can_give_the_reason_to_the_agent_instead() {
    for event in ["PreToolUse", "PostToolUse", "PostToolUseFailure"] {
        let provider = scripted_rounds(vec![
            vec![tool_call("one", "echo"), tool_use()],
            answer_events(r#"{"ok":false,"reason":"check the draft"}"#),
            answer_events("adjusted"),
        ]);
        let world = turn_world_full(
            provider.clone(),
            Arc::new(NoMcp),
            vec![],
            false,
            None,
            Some(vec![named("echo"), named("Skill")]),
            Arc::new(MockFileService::default()),
            true,
        )
        .await;
        let data = world.workspace.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let mut hooks = json!({"hooks":{(event):[{"hooks":[{"type":"prompt","prompt":"Check this","continueOnBlock":event!="PostToolUseFailure"}]}]}});
        if event == "PostToolUseFailure" {
            hooks["hooks"]["PreToolUse"] = json!([{"hooks":[{"type":"command"}]}]);
        }
        std::fs::write(data.join("hooks.json"), hooks.to_string()).unwrap();
        let (id, handle) = started_thread(&world, json!({"provider":"scripted","model":"m","tools":[{"name":"echo"}]})).await;
        settled_turn(&world, &id, &handle, "go", 1).await;
        let requests = lock(&provider.requests);
        assert_eq!(requests.len(), 3, "{event}");
        assert_eq!(requests[1].options.request_kind.as_deref(), Some("hook-prompt"));
        assert!(requests[2].messages.iter().any(|m| m.role == Role::Tool && matches!(&m.content,Content::Text(t) if t.contains("check the draft"))), "{event}");
    }
}
