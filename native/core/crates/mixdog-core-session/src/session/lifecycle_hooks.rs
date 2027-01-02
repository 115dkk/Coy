//! The user hooks a session's life fires, as the session layer sees them. The bus and the
//! payloads are the host's (`mixdog-core` `run_host::lifecycle_hooks::BusLifecycleHooks`); a
//! session only says when:
//! - **`SessionStart`**: a runtime built its session (`thread/start`, the session tool), before anything else uses
//!   it, or a person cleared its context (`thread/contextClear`). The context the handlers add is
//!   stored ahead of the first user turn ([`session_start_rows`]). An earlier conversation that goes on ([`goes_on`]) starts with
//!   its runtime's first turn, whose prompt carries that context: a person may open a conversation only to read it.
//! - **`UserPromptSubmit`**: every turn, after its prompt row and before the model is asked. A
//!   block refuses the turn; added context rides the turn.
//! - **`Stop`**: a turn completed, after its final text.
//! - **`StopFailure`**: a turn ended any other way.
//! - **`SessionEnd`**: the session's runtime closes (an unload, the core's shutdown), or its context is cleared.
//! - **`CwdChanged`**: the session's folder moved; the session's MCP scope follows it.
//!
//! Every call takes the session's header as the caller holds it: the payload's `cwd`, permission
//! mode, effort and model are read from it.

use async_trait::async_trait;
use mixdog_core_api::ids::ThreadId;
use mixdog_store::schema::record::Header;
use serde_json::Value;
use serde_json::json;

/// What `UserPromptSubmit`'s handlers decided.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PromptVerdict {
    /// `promptDispatch.blocked === true`: the turn is refused.
    pub blocked: bool,
    pub reason: Option<String>,
    /// `promptDispatch.additionalContext`, one entry per handler that added some.
    pub context: Vec<String>,
}

#[async_trait]
pub trait LifecycleHooks: Send + Sync {
    /// `SessionStart` with its `source` (`startup`, `resume`, `clear`): the context the handlers add. Best-effort: a hook problem adds none.
    async fn session_start(&self, _thread: &ThreadId, _header: &Header, _source: &str) -> Vec<String> {
        Vec::new()
    }
    /// `UserPromptSubmit` for the turn's `prompt` (the input row's content). A hook failure
    /// decides nothing.
    async fn prompt_submit(&self, _thread: &ThreadId, _header: &Header, _prompt: &Value) -> PromptVerdict {
        PromptVerdict::default()
    }
    /// `StopFailure` with the failure's class (`stopFailureType`).
    async fn stop_failure(&self, _thread: &ThreadId, _header: &Header, _error_type: &str) {}
    /// `SessionEnd` with Node's reason (`clear`, `exit`, `other`).
    async fn session_end(&self, _thread: &ThreadId, _header: &Header, _reason: &str) {}
    /// `CwdChanged`, and the MCP reconcile that follows a moved folder (`onCwdChanged`); `header`
    /// carries the new `cwd`.
    async fn cwd_changed(&self, _thread: &ThreadId, _header: &Header) {}
}

/// For a core with no hook bus.
pub struct NoLifecycleHooks;

impl LifecycleHooks for NoLifecycleHooks {}

/// Whether a runtime goes on with an earlier conversation: one it `loaded`, or a new session made of another's history or of an
/// import. An agent's session starts with `SubagentStart` instead.
pub(super) fn goes_on(loaded: bool, header: &Header) -> bool {
    !super::close::is_worker(header) && (loaded || header.contains_key("inheritedFromSessionId") || header.contains_key("importOrigin"))
}

/// The rows `dispatchSessionStart` puts before the first user turn for the handlers' context
/// (joined with a blank line): the context as a `system-reminder` user message, then the context
/// ack (`contextAckMessage()`), so the next prompt stays its own message. `None` when the
/// handlers added nothing but whitespace.
pub fn session_start_rows(context: &[String]) -> Option<Vec<Value>> {
    let joined = context.join("\n\n");
    let context = mixdog_js::js_trim(&joined);
    if context.is_empty() {
        return None;
    }
    Some(vec![
        json!({ "role": "user", "content": format!("{START_CONTEXT}{context}\n</system-reminder>") }),
        json!({ "role": "assistant", "content": mixdog_protocol::message_class::CONTEXT_ACK, "meta": { "source": CONTEXT_ACK_SOURCE } }),
    ])
}

const START_CONTEXT: &str = "<system-reminder>\n# SessionStart Hook Context\n";
const CONTEXT_ACK_SOURCE: &str = "context-ack";

/// Whether a row of the model's context stands there before anybody has said something: an instruction, or one of [`session_start_rows`].
pub fn stands_before_the_first_turn(row: &Value) -> bool {
    match row.get("role").and_then(Value::as_str) {
        Some("system") => true,
        Some("user") => row.get("content").and_then(Value::as_str).is_some_and(|text| text.starts_with(START_CONTEXT)),
        Some("assistant") => row.pointer("/meta/source").and_then(Value::as_str) == Some(CONTEXT_ACK_SOURCE),
        _ => false,
    }
}

/// How long a closing runtime waits for its `SessionEnd` handlers (`withTeardownDeadline(.., 300)`):
/// a slow hook goes on by itself and never holds the close.
pub const SESSION_END_WAIT: std::time::Duration = std::time::Duration::from_millis(300);
