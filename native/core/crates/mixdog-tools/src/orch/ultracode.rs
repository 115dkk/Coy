//! `ultracode`: the head of a session starts, asks after and stops the runs of its scripts (ADR 0022). The runs are the
//! host's, behind [`UltracodePort`]; this module reads the call.

use std::sync::Arc;

use async_trait::async_trait;
use mixdog_core_api::domain::tool::SurfaceKind;
use mixdog_core_api::domain::tool::Tool;
use mixdog_core_api::domain::tool::ToolContext;
use mixdog_core_api::domain::tool::ToolError;
use mixdog_core_api::domain::tool::ToolOutcome;
use mixdog_core_api::domain::tool::ToolOutput;
use mixdog_core_api::domain::tool::ToolSpec;
use mixdog_protocol::JsonValue;
use serde_json::json;

use super::util::action_failed;
use super::util::clean;
use super::util::invalid;
use super::util::refused;
use super::util::spec_from_def;
use super::util::text_output;

/// A run to start, as the call names it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct RunCall {
    pub script: Option<String>,
    pub script_path: Option<String>,
    pub run_id: Option<String>,
    pub args: Option<JsonValue>,
    pub budget: Option<u64>,
}

/// What a call is answered with: the text, and the run it is about.
pub struct RunAnswer {
    pub text: String,
    pub run_id: String,
}

/// The runs of the session that calls. An error is one sentence for whoever wrote the call.
#[async_trait]
pub trait UltracodePort: Send + Sync {
    async fn run(&self, ctx: &ToolContext, call: RunCall) -> Result<RunAnswer, String>;
    async fn status(&self, ctx: &ToolContext, run_id: &str) -> Result<RunAnswer, String>;
    async fn stop(&self, ctx: &ToolContext, run_id: &str) -> Result<RunAnswer, String>;
}

pub struct UltracodeTool {
    spec: ToolSpec,
    port: Arc<dyn UltracodePort>,
}

impl UltracodeTool {
    pub fn new(port: Arc<dyn UltracodePort>) -> Self {
        Self { spec: spec_from_def(include_str!("defs/ultracode.json"), true, &[]), port }
    }
}

/// Whether a call changes anything: asking how a run stands does not.
pub fn ultracode_call_mutates(args: &JsonValue) -> bool {
    clean(args.get("action")) != "status"
}

#[allow(clippy::result_large_err, reason = "The contract of a tool's own errors.")]
fn run_call(args: &JsonValue) -> Result<RunCall, ToolError> {
    let text = |key: &str| Some(clean(args.get(key))).filter(|text| !text.is_empty());
    let given = |key: &str| args.get(key).filter(|value| !value.is_null());
    let budget = match given("budget") {
        None => None,
        Some(budget) => {
            Some(budget.as_u64().filter(|tokens| *tokens > 0).ok_or_else(|| invalid("budget", "ultracode: budget is a whole number of output tokens"))?)
        }
    };
    let call = RunCall {
        // As written: a line the errors name is the line of this text.
        script: args.get("script").and_then(JsonValue::as_str).filter(|script| !script.trim().is_empty()).map(str::to_owned),
        script_path: text("script_path"),
        run_id: text("run_id"),
        args: given("args").cloned(),
        budget,
    };
    if call.script.is_some() && call.script_path.is_some() {
        return Err(invalid("script_path", "ultracode: give script or script_path, not both"));
    }
    if call.script.is_none() && call.script_path.is_none() && call.run_id.is_none() {
        return Err(invalid("script", "ultracode: run needs script, script_path, or the run_id of a run to start again"));
    }
    Ok(call)
}

#[async_trait]
impl Tool for UltracodeTool {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    async fn call(&self, ctx: &ToolContext, args: JsonValue) -> ToolOutcome {
        if ctx.surface != SurfaceKind::Lead {
            return Err(refused("lead-only", "ultracode: only the head of a session conducts runs"));
        }
        let action = clean(args.get("action"));
        let answer = if action == "run" {
            self.port.run(ctx, run_call(&args)?).await
        } else if matches!(action.as_str(), "status" | "stop") {
            let run_id = clean(args.get("run_id"));
            if run_id.is_empty() {
                return Err(invalid("run_id", format!("ultracode: {action} needs a run_id")));
            }
            if action == "stop" { self.port.stop(ctx, &run_id).await } else { self.port.status(ctx, &run_id).await }
        } else {
            return Err(invalid("action", "ultracode: action must be run, status or stop"));
        };
        let RunAnswer { text, run_id } = answer.map_err(|why| action_failed("ultracode", format!("ultracode: {why}")))?;
        // By this the transcript shows the run where it was started.
        Ok(ToolOutput { meta: Some(json!({ "code": "ultracode", "runId": run_id })), explicit_success: true, ..text_output(text) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_names_its_script_once_and_its_budget_in_whole_tokens() {
        let call = run_call(&json!({ "script": "  x\n", "args": { "a": 1 }, "budget": 500 })).unwrap();
        assert_eq!(call, RunCall { script: Some("  x\n".into()), args: Some(json!({ "a": 1 })), budget: Some(500), ..RunCall::default() });
        assert_eq!(run_call(&json!({ "run_id": " ultra_1 " })).unwrap().run_id.as_deref(), Some("ultra_1"));
        for wrong in [
            json!({}),
            json!({ "script": " " }),
            json!({ "script": "x", "script_path": "y" }),
            json!({ "script": "x", "budget": "many" }),
            json!({ "script": "x", "budget": 0 }),
        ] {
            assert!(run_call(&wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn only_asking_after_a_run_changes_nothing() {
        assert!(!ultracode_call_mutates(&json!({ "action": "status" })));
        for action in ["run", "stop", ""] {
            assert!(ultracode_call_mutates(&json!({ "action": action })), "{action}");
        }
    }
}
