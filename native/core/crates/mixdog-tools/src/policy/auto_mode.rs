//! ADR 0013: an optional, per-call decision. Never a remembered grant.
use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use mixdog_protocol::ThreadId;
use mixdog_rt::{InLane, InteractiveIo, LaneToken};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoModeRules {
    pub environment: Vec<String>,
    pub allow: Vec<String>,
    pub soft_deny: Vec<String>,
    pub hard_deny: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JudgeFailurePolicy {
    #[default]
    Allow,
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoModeSettings {
    pub enabled: bool,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub timeout: Duration,
    pub on_failure: JudgeFailurePolicy,
    pub rules: AutoModeRules,
}

impl Default for AutoModeSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: None,
            model: None,
            effort: None,
            timeout: Duration::from_secs(20),
            on_failure: JudgeFailurePolicy::Allow,
            rules: AutoModeRules::default(),
        }
    }
}

pub struct JudgeCall<'a> {
    pub thread_id: &'a ThreadId,
    pub tool: &'a str,
    pub args: &'a Value,
    pub cwd: &'a Path,
    pub recent_user_text: &'a [String],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JudgeDecision {
    Allow { rule: Option<String>, reason: String },
    SoftDeny { rule: String, reason: String },
    HardDeny { rule: String, reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JudgeFailure {
    Refused(String),
    Timeout,
    Network(String),
    Quota(String),
    Unparsable(String),
    NotConfigured,
}

impl JudgeFailure {
    // Never copy a provider's raw error body into the transcript.
    pub(super) fn cause(&self) -> &'static str {
        match self {
            Self::Refused(_) => "provider refused the request",
            Self::Timeout => "timeout",
            Self::Network(_) => "network error",
            Self::Quota(_) => "quota or rate limit reached",
            Self::Unparsable(_) => "unparsable answer",
            Self::NotConfigured => "no judge provider or model configured",
        }
    }
}

#[async_trait]
pub trait Judge: Send + Sync {
    async fn judge(&self, call: JudgeCall<'_>, settings: &AutoModeSettings) -> Result<JudgeDecision, JudgeFailure>;
}

/// The calling thread, looked up only after the hook, binding and skip checks.
#[async_trait]
pub trait JudgeContext: Send + Sync {
    fn interactive_io(&self) -> Option<InteractiveIo>;
    async fn recent_user_text(&self, thread: &ThreadId) -> Vec<String>;
    async fn notice(&self, thread: &ThreadId, text: String);
}

/// A new file has no canonical path yet. Resolve its nearest existing ancestor,
/// never treating an inaccessible or dangling link as a missing component.
fn inside(lane: &InLane<InteractiveIo>, root: &Path, path: &Path) -> bool {
    let mut target = path;
    loop {
        match mixdog_fsio::symlink_metadata(lane, target) {
            Ok(_) => return mixdog_fsio::canonicalize(lane, target).is_ok_and(|real| real.starts_with(root)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let Some(parent) = target.parent() else { return false };
                target = parent;
            }
            Err(_) => return false,
        }
    }
}

/// Only accept unambiguous headers. In particular, never skip a salvaged or
/// quoted patch on the strength of a subset of its file names.
fn patch_paths(patch: &str) -> Option<Vec<&str>> {
    let mut lines = patch.trim_start_matches('\u{feff}').lines().peekable();
    let v4a = lines.peek()?.starts_with("*** ");
    let mut paths = Vec::new();

    while let Some(line) = lines.next() {
        if v4a {
            if line == "*** Begin Patch" || line == "*** End Patch" {
                continue;
            }
            if let Some(path) = ["*** Update File:", "*** Add File:", "*** Delete File:", "*** Move to:"].iter().find_map(|prefix| line.strip_prefix(prefix)) {
                paths.push(mixdog_js::js_trim(path));
            } else if paths.is_empty() || line.starts_with("***") {
                return None;
            }
        } else if let Some(names) = line.strip_prefix("diff --git ") {
            let (old, new) = names.split_once(' ')?;
            if new.contains(' ') {
                return None;
            }
            paths.push(old.strip_prefix("a/")?);
            paths.push(new.strip_prefix("b/")?);
        } else if line.starts_with("index ") || line.starts_with("new file mode ") || line.starts_with("deleted file mode ") {
            continue;
        } else if let Some(old) = line.strip_prefix("--- ") {
            let new = lines.next()?.strip_prefix("+++ ")?;
            for path in [mixdog_js::js_trim(old), mixdog_js::js_trim(new)] {
                if path != "/dev/null" {
                    paths.push(path.strip_prefix("a/").or_else(|| path.strip_prefix("b/")).unwrap_or(path));
                }
            }
        } else if paths.is_empty() || !line.starts_with([' ', '+', '-', '@', '\\']) || line.starts_with("---") || line.starts_with("+++") {
            return None;
        }
    }
    if paths.is_empty() || paths.iter().any(|p| p.is_empty() || p.contains(['\t', '\\', '\'', '"']) || p.ends_with("***")) {
        return None;
    }
    Some(paths)
}

pub(super) async fn workspace_edit(tool: &str, args: &Value, cwd: &Path, context: Option<&dyn JudgeContext>, cancel: &CancellationToken) -> bool {
    let mut base = cwd.to_path_buf();
    let paths = match tool {
        "write" | "edit" => {
            let mut paths = Vec::new();
            for key in ["file_path", "path"] {
                if let Some(value) = args.get(key).filter(|v| !v.is_null()) {
                    let Some(path) = value.as_str() else { return false };
                    paths.push(path);
                }
            }
            if paths.is_empty() {
                return false;
            }
            if args.get("op").is_some_and(|v| v == "move") || args.get("to").is_some() {
                let Some(to) = args.get("to").and_then(Value::as_str) else { return false };
                paths.push(to);
            }
            paths
        }
        "apply_patch" => {
            if let Some(raw) = args.get("base_path") {
                let Some(path) = raw.as_str().and_then(|p| crate::fs::result_root(cwd, p)) else { return false };
                base = path;
            }
            let Some(paths) = args.get("patch").and_then(Value::as_str).and_then(patch_paths) else { return false };
            paths
        }
        _ => return false,
    };
    let Some(io) = context.and_then(JudgeContext::interactive_io) else { return false };
    let mut targets = Vec::with_capacity(paths.len());
    for raw in paths {
        if crate::fs::common::url_as_path(raw.trim()) || raw.contains('\0') {
            return false;
        }
        let Some(path) = crate::fs::result_root(&base, raw) else { return false };
        if !path.starts_with(cwd) {
            return false;
        }
        targets.push(path);
    }
    let cwd = cwd.to_owned();
    let Ok(job) = io
        .submit_wait(cancel, move |lane| {
            let Ok(root) = mixdog_fsio::canonicalize(lane, &cwd) else { return false };
            targets.iter().all(|path| inside(lane, &root, path))
        })
        .await
    else {
        return false;
    };
    job.await.unwrap_or(false)
}
