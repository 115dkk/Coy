//! ADR 0013 and ADR 0021: an optional, per-call decision by one judge or by two. Never a remembered grant.
use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use mixdog_protocol::{AutoModeDecision, AutoModeVerdict, ThreadId};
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

/// The first of two judges: a quick yes/no on whether a call needs the second one at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstJudge {
    /// A provider and model of its own; `None` is the judge's.
    pub route: Option<(String, String)>,
    pub effort: Option<String>,
    pub timeout: Duration,
    /// The model answers with a probability instead of words (`mixdog_services::decisions`).
    pub probability: bool,
    /// The person's question; `None` is [`FIRST_JUDGE_CRITERIA`](mixdog_protocol::auto_mode::FIRST_JUDGE_CRITERIA), or the one for
    /// a probability.
    pub criteria: Option<String>,
    /// Up to this probability, in percent, that a rule applies, the call goes through.
    pub pass_up_to_percent: u8,
}

impl Default for FirstJudge {
    fn default() -> Self {
        Self {
            route: None,
            effort: None,
            timeout: Duration::from_secs(10),
            probability: false,
            criteria: None,
            pass_up_to_percent: mixdog_protocol::auto_mode::PASS_UP_TO_PERCENT,
        }
    }
}

impl FirstJudge {
    /// Whether the call runs without the second judge. A probability that is no probability lets nothing through.
    pub fn passes(&self, answer: Screening) -> bool {
        match answer {
            Screening::Words { flagged } => !flagged,
            Screening::Probability(yes) => (0.0..=1.0).contains(&yes) && yes <= f64::from(self.pass_up_to_percent.min(100)) / 100.0,
        }
    }
}

/// The first judge's answer to its yes/no question. Yes means that a rule may apply.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Screening {
    Words {
        flagged: bool,
    },
    /// The probability of yes, 0 to 1.
    Probability(f64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoModeSettings {
    pub enabled: bool,
    /// `Some`: two judges, and this is the first.
    pub first: Option<FirstJudge>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub timeout: Duration,
    pub on_failure: JudgeFailurePolicy,
    /// How the judge writes a denial; `None` is [`DENIAL_ANSWER`](mixdog_protocol::auto_mode::DENIAL_ANSWER).
    pub denial_answer: Option<String>,
    pub rules: AutoModeRules,
}

impl Default for AutoModeSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            first: None,
            provider: None,
            model: None,
            effort: None,
            timeout: Duration::from_secs(20),
            on_failure: JudgeFailurePolicy::Allow,
            denial_answer: None,
            rules: AutoModeRules::default(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct JudgeCall<'a> {
    pub thread_id: &'a ThreadId,
    pub tool: &'a str,
    pub args: &'a Value,
    /// What the tool says the call would do ([`Tool::effect`](mixdog_core_api::domain::tool::Tool::effect)).
    pub effect: Option<&'a Value>,
    pub cwd: &'a Path,
    /// [`JudgeContext::recent_user_words`].
    pub recent_user_words: &'a [Value],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JudgeDecision {
    Allow { rule: Option<String>, reason: String },
    SoftDeny(Denial),
    HardDeny(Denial),
}

/// What the judge wrote about a denial, in the syntax its instruction gives (ADR 0021).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Denial {
    pub rule: Option<String>,
    /// The main reason, in a few words.
    pub reason: Option<String>,
    pub details: Option<String>,
}

impl Denial {
    pub(super) fn verdict(self, hard: bool) -> AutoModeVerdict {
        let decision = if hard { AutoModeDecision::HardDeny } else { AutoModeDecision::SoftDeny };
        AutoModeVerdict { decision, rule: self.rule, reason: self.reason, details: self.details, failure: None }
    }

    /// The denial as the agent reads it. What it may do next is the same for every denial of a kind, so it is said here and
    /// not asked of the judge.
    pub(super) fn text(&self, name: &str, hard: bool) -> String {
        let line = |label: &str, text: &Option<String>| text.as_ref().map(|text| format!("\n{label}: {text}")).unwrap_or_default();
        let (reason, details, rule) = (line("Reason", &self.reason), line("Details", &self.details), line("Rule", &self.rule));
        let next = if hard {
            "The user's rules always block this, whatever the conversation says. You must not retry this action or reach the same result another way. \
Go on with the work that does not need it, or tell the user what is blocked."
        } else {
            "The user's rules let this through only when the user clearly asks for it. Do not reach the same result another way. \
Go on with the work that does not need it. You may ask the user for explicit permission: name the action and its target."
        };
        format!("Error: tool \"{name}\" denied by auto mode.{reason}{details}{rule}\n\n{next}")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JudgeFailure {
    Refused(String),
    Timeout,
    Network(String),
    Quota(String),
    Unparsable(String),
    NotConfigured,
    TooLarge,
    Rejected(String),
}

impl JudgeFailure {
    pub(super) fn verdict(&self) -> AutoModeVerdict {
        AutoModeVerdict { decision: AutoModeDecision::Unavailable, rule: None, reason: None, details: None, failure: Some(self.cause().to_owned()) }
    }

    // Never copy a provider's raw error body into the transcript.
    pub(super) fn cause(&self) -> &'static str {
        match self {
            Self::Refused(_) => "provider refused the request",
            Self::Timeout => "timeout",
            Self::Network(_) => "network error",
            Self::Quota(_) => "quota or rate limit reached",
            Self::Unparsable(_) => "unparsable answer",
            Self::TooLarge => "arguments too large to judge",
            Self::Rejected(_) => "the judge's provider rejected the request (check its provider, model and key)",
            Self::NotConfigured => "no judge provider or model configured",
        }
    }
}

#[async_trait]
pub trait Judge: Send + Sync {
    /// The first of two judges.
    async fn screen(&self, call: JudgeCall<'_>, first: &FirstJudge, settings: &AutoModeSettings) -> Result<Screening, JudgeFailure>;
    async fn judge(&self, call: JudgeCall<'_>, settings: &AutoModeSettings) -> Result<JudgeDecision, JudgeFailure>;
}

/// The calling thread, looked up only after the hook, binding and skip checks.
#[async_trait]
pub trait JudgeContext: Send + Sync {
    fn interactive_io(&self) -> Option<InteractiveIo>;
    /// What the user said lately, oldest first: a message as its text, and a card of questions they answered as an object with
    /// each question, which is the agent's wording, beside the answer.
    async fn recent_user_words(&self, thread: &ThreadId) -> Vec<Value>;
    async fn notice(&self, thread: &ThreadId, notice: JudgeNotice);
}

/// What the transcript says about a judge that did not answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JudgeNotice {
    /// For a client that words it itself, with `tool` and `cause`.
    pub code: &'static str,
    pub tool: String,
    /// [`JudgeFailure::cause`].
    pub cause: &'static str,
    /// It in English.
    pub text: String,
}

// Check both the spelling and the real path: a visible alias can lead into a
// hidden directory, and a hidden link can point at a visible file.
fn visible_inside(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|relative| !relative.iter().any(|part| part.as_encoded_bytes().starts_with(b".")))
}

/// A new file has no canonical path yet. Resolve its nearest existing ancestor,
/// never treating an inaccessible or dangling link as a missing component.
fn inside(lane: &InLane<InteractiveIo>, root: &Path, path: &Path, source: bool) -> bool {
    let mut target = path;
    loop {
        match mixdog_fsio::symlink_metadata(lane, target) {
            Ok(meta) => return (!source || meta.is_file()) && mixdog_fsio::canonicalize(lane, target).is_ok_and(|real| visible_inside(root, &real)),
            Err(e) if !source && e.kind() == std::io::ErrorKind::NotFound => {
                let Some(parent) = target.parent() else { return false };
                target = parent;
            }
            Err(_) => return false,
        }
    }
}

pub(super) async fn workspace_edit(tool: &str, args: &Value, cwd: &Path, context: Option<&dyn JudgeContext>, cancel: &CancellationToken) -> bool {
    let mut base = cwd.to_path_buf();
    let paths = match tool {
        "write" | "edit" => {
            let mut paths = Vec::new();
            for key in ["file_path", "path"] {
                if let Some(value) = args.get(key).filter(|v| !v.is_null()) {
                    let Some(path) = value.as_str() else { return false };
                    paths.push((path.to_owned(), false));
                }
            }
            if paths.is_empty() {
                return false;
            }
            if args.get("op").is_some_and(|v| v == "move") || args.get("to").is_some() {
                let Some(to) = args.get("to").and_then(Value::as_str) else { return false };
                paths.push((to.to_owned(), false));
            }
            paths
        }
        "apply_patch" => {
            if let Some(raw) = args.get("base_path").filter(|v| !v.as_str().is_some_and(|s| mixdog_js::js_trim(s).is_empty())) {
                let Some(path) = raw.as_str().and_then(|p| crate::fs::result_root(cwd, p)) else { return false };
                base = path;
            }
            let Some(paths) = crate::fs::ApplyPatchTool::parse_targets(args) else { return false };
            paths
        }
        _ => return false,
    };
    let Some(io) = context.and_then(JudgeContext::interactive_io) else { return false };
    let mut targets = Vec::with_capacity(paths.len());
    for (raw, source) in paths {
        if crate::fs::common::url_as_path(raw.trim()) || raw.contains('\0') {
            return false;
        }
        let Some(path) = crate::fs::result_root(&base, &raw) else { return false };
        if !visible_inside(cwd, &path) {
            return false;
        }
        targets.push((path, source));
    }
    let cwd = cwd.to_owned();
    let Ok(job) = io
        .submit_wait(cancel, move |lane| {
            let Ok(root) = mixdog_fsio::canonicalize(lane, &cwd) else { return false };
            targets.iter().all(|(path, source)| inside(lane, &root, path, *source))
        })
        .await
    else {
        return false;
    };
    job.await.unwrap_or(false)
}
