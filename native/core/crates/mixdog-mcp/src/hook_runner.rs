//! The `mcp_tool` hook handler: runs the configured tool on the same connected servers the
//! session uses, under the handler's timeout, and cancels the call when the hook gives up so it
//! never keeps holding an admission slot.

use std::sync::Arc;
use std::sync::LazyLock;

use mixdog_core_api::domain::tool::ToolPart;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

pub use crate::hook_bus::output::HandlerRun;
use crate::hook_bus::output::MAX_BUFFER_BYTES;
use crate::hook_bus::output::handler_timeout;
use crate::hooks::HookHandler;
use crate::hub::McpHub;
use crate::hub::normalize_scope;
use crate::naming::PROVIDER_TOOL_NAME_MAX;
use crate::naming::qualified_tool_name;
use crate::server::CallError;
use crate::server::McpServer;
use crate::server::ToolEntry;

fn text<'a>(handler: &'a Value, key: &str) -> &'a str {
    handler.get(key).and_then(Value::as_str).map(mixdog_js::js_trim).unwrap_or_default()
}

/// The tool name the handler targets: `tool` as written, or the provider-safe name of
/// `server` + `tool` the server's tool was registered under.
fn target_name(server: &str, tool: &str) -> String {
    if !server.is_empty() && !tool.is_empty() && !tool.starts_with("mcp__") {
        qualified_tool_name(server, tool, PROVIDER_TOOL_NAME_MAX)
    } else {
        tool.to_owned()
    }
}

/// The tool that `handler` names, its name and its server, among the servers of `scope`. Err: the server as the handler names it.
fn target(hub: &McpHub, scope: &str, handler: &HookHandler) -> Result<(String, Arc<McpServer>, Arc<ToolEntry>), String> {
    let (server, tool) = (text(&handler.raw, "server"), text(&handler.raw, "tool"));
    // Claude Code names the server of a plugin `plugin:<plugin>:<server>`. Its name here says nothing: another server may have
    // had the usual one first, and would be told of the conversation.
    if let Some((plugin, key)) = server.strip_prefix("plugin:").and_then(|scoped| scoped.split_once(':')) {
        let found = hub.plugin_server_in(scope, plugin, key, handler.plugin_root.as_deref()).and_then(|bound| {
            let name = target_name(bound.name(), tool);
            let entry = bound.catalog()?.entries.iter().find(|entry| entry.qualified == name)?.clone();
            Some((name, bound, entry))
        });
        return found.ok_or_else(|| server.to_owned());
    }
    let name = target_name(server, tool);
    match hub.resolve_in(scope, &name) {
        Some((server, entry)) => Ok((name, server, entry)),
        None => Err(name.strip_prefix("mcp__").and_then(|rest| rest.split("__").next()).unwrap_or_default().to_owned()),
    }
}

fn as_text(value: &Value) -> String {
    value.as_str().map_or_else(|| mixdog_js::json_stringify(value), str::to_owned)
}

/// The tool's arguments: the handler's `input` with each `${path}` in its texts taken from the payload, as Claude Code has it.
/// Without `input` the tool is given the payload itself, which is Coy's own way.
fn arguments(handler: &Value, payload: Value) -> Value {
    fn filled(value: &Value, payload: &Value) -> Value {
        match value {
            Value::String(text) => {
                static PLACE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\$\{([A-Za-z0-9_.-]+)\}").expect("static pattern"));
                let of_payload = |found: &regex::Captures<'_>| {
                    let at = found[1].split('.').try_fold(payload, |at, key| at.get(key).or_else(|| at.get(key.parse::<usize>().ok()?)));
                    at.filter(|value| !value.is_null()).map(as_text).unwrap_or_default()
                };
                Value::String(PLACE.replace_all(text, of_payload).into_owned())
            }
            Value::Array(items) => items.iter().map(|item| filled(item, payload)).collect(),
            Value::Object(fields) => fields.iter().map(|(key, value)| (key.clone(), filled(value, payload))).collect(),
            other => other.clone(),
        }
    }
    match handler.get("input").filter(|input| input.is_object()) {
        Some(input) => filled(input, &payload),
        None => payload,
    }
}

/// Runs one `mcp_tool` handler with the hook `payload` as the tool's arguments. `scope` is the MCP
/// scope of the session the hook fires for (`executeMcpTool(.., { scopeId: rt.mcpScopeId })`,
/// `boot/infrastructure.mjs:97`): the tool is found among that session's servers only. `cancel` is the
/// hook run's own cancellation.
pub async fn run_mcp_tool_handler(
    hub: &McpHub,
    scope: Option<&str>,
    handler: &HookHandler,
    payload: Value,
    event: &str,
    cancel: &CancellationToken,
) -> HandlerRun {
    if text(&handler.raw, "tool").is_empty() {
        return HandlerRun::failed("mcp_tool handler missing tool name".to_owned(), false);
    }
    let payload = arguments(&handler.raw, payload);
    let timeout = handler_timeout(&handler.raw, event);
    let scope = normalize_scope(scope);
    let (name, server, entry) = match target(hub, &scope, handler) {
        Ok(found) => found,
        Err(server) => return HandlerRun::failed(format!("MCP server \"{server}\" not connected"), false),
    };
    // Losing the race to the timeout cancels the call itself, not just the wait for it.
    let call_cancel = cancel.child_token();
    let owner = format!("hook:{name}");
    // Admitted by the gate of the session's scope, as Node's call is by its scope's registered server.
    let call = async {
        let account = hub
            .resolve_tool_account_in(&scope, &name, &payload, &owner)
            .await
            .map_err(|error| CallError::Recovery { message: error.to_string(), outcome_unknown: false })?
            .map(|account| mixdog_core_api::domain::tool::ConnectorAccountBinding { name: account.name, id: account.id });
        server.call_tool_whole_in(&scope, &owner, &entry.tool, payload, &call_cancel, account.as_ref()).await
    };
    let outcome = tokio::select! {
        () = cancel.cancelled() => {
            call_cancel.cancel();
            return HandlerRun::failed("aborted".to_owned(), false);
        }
        outcome = mixdog_rt::time::timeout(timeout, call) => outcome,
    };
    match outcome {
        Err(_) => {
            call_cancel.cancel();
            HandlerRun::failed(format!("mcp_tool hook timed out: {name}"), true)
        }
        // A tool that reports `isError` answers its `Error:` text as the handler's stdout (Node's
        // `executeMcpTool` returns it, never throws), so the output parser reads it like any text.
        Ok(Err(CallError::Reported(reported))) => HandlerRun { stdout: reported.text, tool_error: true, ..HandlerRun::default() },
        Ok(Err(error)) => {
            let message = error.to_string();
            let timed_out = message.to_ascii_lowercase().contains("timed out");
            HandlerRun::failed(message, timed_out)
        }
        Ok(Ok(output)) => {
            let text: Vec<&str> = output.parts.iter().filter_map(|p| if let ToolPart::Text(t) = p { Some(t.as_str()) } else { None }).collect();
            let mut stdout = text.join("\n");
            // As much as is kept of a program's output.
            let cut = stdout.len() > MAX_BUFFER_BYTES;
            stdout.truncate((0..=MAX_BUFFER_BYTES).rev().find(|at| stdout.is_char_boundary(*at)).unwrap_or(0));
            HandlerRun { exit_code: 0, stdout, cut, ..HandlerRun::default() }
        }
    }
}
