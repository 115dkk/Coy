//! A model answers a hook with a verdict, never with arbitrary command-hook output.
use super::output::{HandlerRun, MAX_BUFFER_BYTES, handler_timeout};
use crate::hooks::HookHandler;
use async_trait::async_trait;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptError {
    NoModel,
    Event,
    Unreadable,
    Timeout,
    Failed(&'static str),
}

#[async_trait]
pub trait PromptRunner: Send + Sync {
    async fn run(&self, prompt: &str, payload: &Value, model: Option<&str>, cancel: &CancellationToken) -> Result<String, PromptError>;
}

#[derive(serde::Deserialize)]
struct Verdict {
    ok: bool,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    impossible: bool,
}

fn read(text: &str) -> Option<Verdict> {
    if text.len() > MAX_BUFFER_BYTES {
        return None;
    }
    let raw = text.trim();
    let object = if let Some(fenced) = raw.strip_prefix("```") {
        let (language, body) = fenced.strip_suffix("```")?.split_once('\n')?;
        if !language.trim().is_empty() && !language.trim().eq_ignore_ascii_case("json") {
            return None;
        }
        body.trim()
    } else {
        raw
    };
    // Deserializing a struct alone would also accept a positional array.
    if !object.starts_with('{') {
        return None;
    }
    let answer: Verdict = serde_json::from_str(object).ok()?;
    (answer.ok || !answer.reason.trim().is_empty()).then_some(answer)
}

enum No {
    Ignore,
    Feedback,
    Stop,
}

fn on_no(event: &str, keep: bool, payload: &Value) -> Option<No> {
    Some(match event {
        "PermissionRequest" | "PermissionDenied" => No::Ignore,
        "Stop" | "SubagentStop" | "PostToolUseFailure" | "TaskCreated" => No::Feedback,
        "TaskCompleted" if payload["tool_name"] == "TaskUpdate" => No::Feedback,
        "PreToolUse" | "PostToolUse" | "TaskCompleted" | "TeammateIdle" => {
            if keep {
                No::Feedback
            } else {
                No::Stop
            }
        }
        "UserPromptSubmit" | "UserPromptExpansion" | "PostToolBatch" => No::Stop,
        _ => return None,
    })
}

pub(super) async fn run_prompt(
    runner: Option<&dyn PromptRunner>,
    handler: &HookHandler,
    payload: &Value,
    event: &str,
    cancel: &CancellationToken,
) -> HandlerRun {
    let failed = |error| HandlerRun { prompt_error: Some(error), ..HandlerRun::failed("", error == PromptError::Timeout) };
    let Some(no) = on_no(event, handler.raw["continueOnBlock"] == true, payload) else { return failed(PromptError::Event) };
    let Some(prompt) = handler.raw["prompt"].as_str().filter(|p| !p.trim().is_empty()) else { return HandlerRun::incomplete("prompt") };
    let Some(runner) = runner else { return failed(PromptError::NoModel) };
    let call = runner.run(prompt, payload, handler.raw["model"].as_str(), cancel);
    let text = match mixdog_rt::time::timeout(handler_timeout(&handler.raw, event), call).await {
        Err(_) => {
            cancel.cancel();
            return failed(PromptError::Timeout);
        }
        Ok(Err(error)) => return failed(error),
        Ok(Ok(text)) => text,
    };
    let Some(Verdict { ok, reason, impossible }) = read(&text) else { return failed(PromptError::Unreadable) };
    if ok || (impossible && matches!(event, "Stop" | "SubagentStop")) {
        return HandlerRun::default();
    }
    match no {
        No::Ignore => HandlerRun::default(),
        No::Stop => HandlerRun { stdout: json!({"continue":false,"stopReason":reason}).to_string(), ..Default::default() },
        No::Feedback if matches!(event, "PostToolUse" | "PostToolUseFailure") => {
            HandlerRun { stdout: json!({"decision":"block","reason":reason}).to_string(), ..Default::default() }
        }
        No::Feedback => HandlerRun { exit_code: 2, stderr: reason, ..Default::default() },
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "temporary hook configuration")]
mod tests {
    use super::super::output::parse_handler_output;
    use super::super::{Failure, HookBus, HookCommon, failure, output};
    use super::*;
    use mixdog_core_api::domain::mock::MockProcessManager;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Errors(Mutex<Vec<String>>);

    impl super::super::HookObserver for Errors {
        fn emit(&self, event: &str, payload: Value) {
            if event == "hook:error" {
                self.0.lock().unwrap().push(payload["error"].as_str().unwrap().into());
            }
        }
    }

    struct Answer(&'static str);

    #[async_trait]
    impl PromptRunner for Answer {
        async fn run(&self, _: &str, _: &Value, _: Option<&str>, _: &CancellationToken) -> Result<String, PromptError> {
            Ok(self.0.into())
        }
    }

    async fn verdict(event: &str, answer: &'static str, keep: bool, tool: &str) -> Result<output::Parsed, Failure> {
        let raw = json!({"type":"prompt", "prompt":"check", "continueOnBlock":keep});
        let handler = HookHandler {
            raw,
            source: Default::default(),
            plugin_root: None,
            plugin_id: None,
            plugin_data: None,
            dialect: Default::default(),
            untrusted: false,
        };
        let payload = json!({"hook_event_name":event,"tool_name":tool});
        let run = run_prompt(Some(&Answer(answer)), &handler, &payload, event, &CancellationToken::new()).await;
        match failure::of(&run, &handler, event, failure::OnFailure::Unsaid) {
            Some(failure) => Err(failure),
            None => Ok(parse_handler_output(&run, event)),
        }
    }

    #[tokio::test]
    async fn prompt_verdict_requires_one_object_and_a_reason_for_no() {
        let mut accepted = Vec::new();
        for answer in [
            "yes",
            "deny",
            "",
            "[]",
            "{}",
            r#"{"ok":1}"#,
            r#"{"ok":false}"#,
            r#"{"ok":false,"reason":" "}"#,
            r#"{"ok":false,"ok":true}"#,
            "```json\n{\"ok\":true}\n``` extra",
            r#"{"ok":true}{}"#,
        ] {
            match verdict("PreToolUse", answer, false, "").await {
                Err(f)
                    if f.why == "unreadable"
                        && failure::OnFailure::Unsaid.refuses("PreToolUse", &f)
                        && !failure::OnFailure::Continue.refuses("PreToolUse", &f) =>
                {
                    ()
                }
                result => accepted.push((answer, result)),
            }
        }
        assert!(accepted.is_empty(), "{accepted:?}");
        for yes in [r#"{"ok":true}"#, "```json\n{\"ok\":true}\n```", r#"{"ok":true,"continue":false,"decision":"block"}"#] {
            assert_eq!(verdict("PreToolUse", yes, false, "").await.unwrap(), output::Parsed::default());
        }
    }

    #[tokio::test]
    async fn prompt_no_stops_or_returns_the_reason_for_each_event() {
        let mut wrong = Vec::new();
        for (event, tool, ends, changeable) in [
            ("PreToolUse", "", true, true),
            ("PostToolUse", "", true, true),
            ("PostToolBatch", "", true, false),
            ("UserPromptSubmit", "", true, false),
            ("UserPromptExpansion", "", true, false),
            ("PostToolUseFailure", "", false, false),
            ("TaskCreated", "", false, false),
            ("TaskCompleted", "TaskUpdate", false, false),
            ("TaskCompleted", "", true, true),
            ("TeammateIdle", "", true, true),
            ("Stop", "", false, false),
            ("SubagentStop", "", false, false),
        ] {
            for keep in [false, true] {
                let parsed = verdict(event, "```json\n{\"ok\":false,\"reason\":\"wait\"}\n```", keep, tool).await.unwrap();
                if !parsed.block || parsed.reason.as_deref() != Some("wait") || parsed.prevent_continuation != (ends && !(keep && changeable)) {
                    wrong.push((event, tool, keep));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
        for event in ["PermissionRequest", "PermissionDenied"] {
            assert_eq!(verdict(event, r#"{"ok":false,"reason":"wait"}"#, true, "").await.unwrap(), output::Parsed::default());
        }
    }

    #[tokio::test]
    async fn prompt_impossible_only_allows_a_stop() {
        let no = r#"{"ok":false,"reason":"never","impossible":true}"#;
        for event in ["Stop", "SubagentStop"] {
            assert_eq!(verdict(event, no, false, "").await.unwrap(), output::Parsed::default());
        }
        assert!(verdict("PreToolUse", no, false, "").await.unwrap().prevent_continuation);
    }

    #[tokio::test]
    async fn prompt_does_not_spend_on_untrusted_projects_or_unsupported_events() {
        struct Never;
        #[async_trait]
        impl PromptRunner for Never {
            async fn run(&self, _: &str, _: &Value, _: Option<&str>, _: &CancellationToken) -> Result<String, PromptError> {
                panic!("must not ask a model");
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().join("project");
        std::fs::create_dir_all(cwd.join(".coy")).unwrap();
        let group = json!([{"hooks":[{"type":"prompt","prompt":"check"}]}]);
        std::fs::write(cwd.join(".coy/hooks.json"), json!({"hooks":{"Stop":group}}).to_string()).unwrap();
        std::fs::write(dir.path().join("hooks.json"), json!({"hooks":{"SessionStart":group}}).to_string()).unwrap();

        let errors = Arc::new(Errors::default());
        let bus = HookBus::new(
            dir.path().into(),
            mixdog_rt::testing::tokens().maintenance_io,
            Arc::new(MockProcessManager::default()),
            None,
            Some(Arc::new(Never)),
            Some(errors.clone()),
            None,
        );
        assert_eq!(bus.stop("s", &cwd, &HookCommon::default(), false, None).await.handlers_run, 0);
        assert!(errors.0.lock().unwrap().is_empty(), "waiting for the folder is not an error");
        bus.session_start("s", "startup", None, &cwd, &HookCommon::default()).await;
        assert!(errors.0.lock().unwrap().iter().any(|e| e.contains("cannot ask a model on SessionStart")));
        let failed = verdict("SessionStart", r#"{"ok":true}"#, false, "").await.unwrap_err();
        assert_eq!(failed.why, "promptEvent");
        assert!(failed.words.contains("cannot ask a model on SessionStart"));
    }
}
