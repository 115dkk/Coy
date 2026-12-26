//! Hooks that are programs (ADR 0039), started for real.
#![allow(clippy::disallowed_methods, reason = "the tests lay out their hooks and programs with blocking calls on the test thread")]

use serde_json::Value;
use serde_json::json;

/// What a tool of an MCP server is asked with: the payload, or the handler's `input` with the places in it filled from the payload.
#[tokio::test(flavor = "multi_thread")]
async fn a_tool_is_asked_with_the_input_that_its_handler_names() {
    use mixdog_mcp::hook_runner::run_mcp_tool_handler;
    let dir = tempfile::tempdir().unwrap();
    let (_bus, hub) = super::lifecycle_suite::wired(dir.path(), "Stop", None, &[json!("fine"), json!({"error": "no rules"})]).await;
    let ask = |raw: Value| {
        let handler = mixdog_mcp::hooks::HookHandler { raw, source: Default::default(), plugin_root: None, plugin_data: None, untrusted: false };
        let hub = hub.clone();
        async move {
            let payload = json!({"cwd": "/w", "tool_input": {"file_path": "a.rs", "edits": [{"n": 1}]}});
            run_mcp_tool_handler(&hub, None, &handler, payload, "PreToolUse", &tokio_util::sync::CancellationToken::new()).await
        }
    };
    let input = json!({"file": "${tool_input.file_path}", "in": ["${cwd}/x", "${tool_input.edits.0}"], "none": "<${no.such}>", "n": 3});
    let ran = ask(json!({"type": "mcp_tool", "server": "mock", "tool": "fixture_0", "input": input})).await;
    assert_eq!((ran.exit_code, ran.stdout.as_str(), ran.tool_error), (0, "fine", false));
    assert!(ask(json!({"type": "mcp_tool", "server": "mock", "tool": "fixture_1"})).await.tool_error);
    let seen = super::lifecycle_suite::received(&hub).await;
    assert_eq!(seen[0], json!({"file": "a.rs", "in": ["/w/x", "{\"n\":1}"], "none": "<>", "n": 3}));
    assert_eq!(seen[1]["cwd"], "/w");
    hub.close_all().await;
}
