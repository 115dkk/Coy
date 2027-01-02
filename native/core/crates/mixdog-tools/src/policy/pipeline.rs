//! The approval pipeline of one tool call (T §1.2 steps 2–4):
//! `forbidden commands → PreToolUse hook → account → auto mode → human gate → approval → connector approval`.
//!
//! The person's lists of commands (ADR 0031) come first: a forbidden command meets no hook, no judge and no card, and it is looked for
//! again in what a hook makes of the call. A line whose every command is allowed skips auto mode, and the list answers what the gate
//! would ask. What the gate or a hook denies stays denied.
//!
//! Which calls ask by default is the gate's rule ([`super::gate`]); this file
//! orders the layers, asks through the session's [`ApprovalGate`], records the
//! answer and stores what the person chose to remember. Only the optional
//! judge has a configurable failure policy; a call cancelled while it waits
//! returns `Cancelled`.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use mixdog_core_api::domain::approval::ActionKind;
use mixdog_core_api::domain::approval::ApprovalAsk;
use mixdog_core_api::domain::approval::ApprovalGate;
use mixdog_core_api::domain::approval::ApprovalKind;
use mixdog_core_api::domain::tool::Provenance;
use mixdog_core_api::domain::tool::ShellLanguage;
use mixdog_core_api::domain::tool::Tool;
use mixdog_core_api::domain::tool::ToolError;
use mixdog_core_api::domain::tool::ToolErrorCode;
use mixdog_protocol::ApprovalRemember;
use mixdog_protocol::ApprovalResolution;
use mixdog_protocol::COMMAND_RULE_META;
use mixdog_protocol::HumanGateResponse;
use mixdog_protocol::ThreadId;
use mixdog_protocol::ToolCallId;
use mixdog_protocol::command_rules::CommandRuleHit;
use mixdog_protocol::command_rules::refusal_text;
use serde_json::Value;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::action::GrantKey;
use super::action::kind_name;
use super::auto_mode::{Judge, JudgeCall, JudgeContext, JudgeDecision, JudgeFailure, JudgeFailurePolicy, JudgeNotice, workspace_edit};
use super::card::CardEnricher;
use super::card::PAYLOAD_BYTES;
use super::card::apply_edited_args;
use super::command_rules::Judgement;
use super::command_rules::Reading;
use super::command_rules::Shell;
use super::command_rules::judge;
use super::gate::AskPlan;
use super::gate::AskRequest;
use super::gate::GateAudit;
use super::gate::GateCall;
use super::gate::GateCx;
use super::gate::GateVerdict;
use super::gate::HookAction;
use super::gate::OUTBOUND_APPROVAL_REASON;
use super::gate::PolicySettings;
use super::gate::SessionFacts;
use super::gate::decide;
use super::gate::judged_kinds;
use super::gate::unanswered_hook_ask;
use super::grants::GrantStore;
use super::grants::SESSION_GRANTED_DECISION;
use super::offer::Caller;
use super::offer::Card;
use super::offer::offered_scopes;
use super::offer::row_fields;
use super::run_policy::RUN_FORBIDDEN_REASON;
use super::run_policy::forbidden_in_run;
use super::session_grants::SessionGrants;
use super::surface::SessionSurface;

/// `ask_user` and `handoff_user` are themselves the user prompt; they never
/// go through the ordinary approval gate.
const USER_PROMPT_TOOLS: [&str; 2] = ["ask_user", "handoff_user"];

pub const CONNECTOR_APPROVAL_REASON: &str = "This connector tool is set to ask before it runs for this agent.";

/// A hook call as the hook runner sees it.
pub struct HookCall<'a> {
    pub call_id: &'a ToolCallId,
    pub thread_id: &'a ThreadId,
    pub name: &'a str,
    pub args: &'a Value,
    pub cwd: &'a Path,
}

/// A PreToolUse decision. `name` and `args` take effect on `Ask` and `Rewrite`.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct HookDecision {
    pub action: HookAction,
    pub reason: Option<String>,
    pub name: Option<String>,
    pub args: Option<Value>,
}

/// A hook that could not decide (spawn failure, timeout, bad output).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HookFailure(pub String);

#[async_trait]
pub trait PreToolHook: Send + Sync {
    async fn pre_tool(&self, call: &HookCall<'_>) -> Result<Option<HookDecision>, HookFailure>;

    /// Only a hook that explicitly handles the question itself runs before this prompt.
    async fn pre_question(&self, _call: &HookCall<'_>) -> Result<Option<HookDecision>, HookFailure> {
        Ok(None)
    }
}

/// The registry, as far as the policy needs it: the tool a name resolves to. An MCP tool resolves
/// against `scope`, the calling session's MCP scope (`session.mcpScopeId`); a session that holds none
/// resolves no MCP tool, and no other session's server is ever consulted.
pub trait ToolResolver: Send + Sync {
    fn resolve(&self, scope: Option<&str>, name: &str) -> Option<Arc<dyn Tool>>;

    /// One reading of the servers' published catalogs, as a judgement `(name, owner)`: whether `owner` (the server recorded with the
    /// stored definition of the MCP tool `name`) has withdrawn it (published a catalog without it). A server that is down or a scope
    /// that moved withdraws nothing. Every judgement of the result is made against the same reading, whatever a server publishes
    /// after it.
    fn withdrawal(&self) -> Withdrawal {
        Arc::new(|_, _| false)
    }
}

/// A judgement `(name, owner)` of whether an MCP tool's recorded owner has withdrawn it ([`ToolResolver::withdrawal`]).
pub type Withdrawal = Arc<dyn Fn(&str, &str) -> bool + Send + Sync>;

pub struct CallAccount {
    pub binding: mixdog_core_api::domain::tool::ConnectorAccountBinding,
    pub label: String,
}

#[async_trait]
pub trait AccountResolver: Send + Sync {
    async fn resolve_account(&self, name: &str, args: &Value) -> Result<Option<CallAccount>, String>;
}

/// Per-agent connector tool permissions.
#[async_trait]
pub trait ConnectorPermissions: Send + Sync {
    /// Whether the agent set the connector tool to `needs_approval`.
    fn needs_approval(&self, connector_agent_id: &str, tool: &str) -> bool;
    /// Whether the agent's connector policy sets the tool to `disabled`
    /// (`agentMcpToolPermission`; a tool of a server it does not mount counts).
    fn disabled(&self, connector_agent_id: &str, tool: &str) -> bool;
    /// Whether the project the thread runs in switched the connector tool off.
    fn project_disabled(&self, thread: &ThreadId, tool: &str) -> bool;
    /// The stable identity of a tool: for a connector tool its connector and
    /// tool name, whichever of the connector's accounts serves the call, so it
    /// survives a reconnect and reads the same on every surface; any other
    /// tool is its own name. What a remembered approval is keyed by.
    fn tool_identity(&self, tool: &str) -> String {
        tool.to_owned()
    }
    /// Saves "always allow" for the bot's own entry of the tool; false when it
    /// could not be saved.
    async fn allow_always(&self, bot_id: &str, tool: &str) -> bool;
    /// Brings the agent's connector policy and the project policy up to date
    /// with their files before they are read (Node reads them stat-checked,
    /// `cachedRead`); with `tool`, the tool about to be called, only when it is
    /// a connector tool. Permissions held in memory have nothing to read.
    async fn refresh(&self, _connector_agent_id: &str, _tool: Option<&str>) {}
}

pub struct AuthorizeRequest<'a> {
    pub call_id: &'a ToolCallId,
    pub thread_id: &'a ThreadId,
    pub name: &'a str,
    pub args: Value,
    pub cwd: &'a Path,
    pub facts: &'a SessionFacts,
    pub surface: &'a SessionSurface,
    /// The name the call has in the schema when routing renamed it.
    pub schema_name: Option<&'a str>,
    pub settings: PolicySettings,
    /// The connector account the call is bound to; the card names it.
    pub account: Option<&'a str>,
    pub session_grants: &'a SessionGrants,
    pub tools: &'a dyn ToolResolver,
    pub approvals: &'a dyn ApprovalGate,
    pub cancel: &'a CancellationToken,
}

/// The call as it will run.
#[derive(Clone, PartialEq, Debug)]
pub struct Authorized {
    pub name: String,
    pub args: Value,
    /// The arguments the user changed on the approval card, as they run.
    pub user_edits: serde_json::Map<String, Value>,
    /// "Always allow" for a connector tool was chosen but could not be saved:
    /// this call runs, the next one asks again.
    pub allow_not_saved: bool,
    pub auto_approved: bool,
}

#[cfg(feature = "policy-observer")]
type PolicyObserver = dyn Fn(&mut GateVerdict) + Send + Sync;

pub struct ToolPolicy {
    judge: Option<Arc<dyn Judge>>,
    judge_context: Option<Arc<dyn JudgeContext>>,
    /// The threads that were told why the first judge does not answer, and the cause they were told.
    first_judge_told: Mutex<HashMap<ThreadId, &'static str>>,
    hook: Option<Arc<dyn PreToolHook>>,
    store: Arc<dyn GrantStore>,
    connectors: Arc<dyn ConnectorPermissions>,
    enricher: Option<Arc<dyn CardEnricher>>,
    /// Development only (`policy-observer`): told the gate's verdict of every call the pipeline judges, before it acts on it,
    /// and may replace it (a replay presenting a recorded gate the product's own sessions cannot produce).
    #[cfg(feature = "policy-observer")]
    observer: Option<Arc<PolicyObserver>>,
}

/// How many threads [`ToolPolicy::first_judge_failed`] remembers before it starts over.
const FIRST_JUDGE_TOLD_THREADS: usize = 256;

fn denied(name: &str, code: ToolErrorCode, detail: &str) -> ToolError {
    ToolError::new(code, format!("Error: tool \"{name}\" denied{detail}"))
}

fn denied_by_hook(name: &str, decision: &HookDecision) -> ToolError {
    let reason = decision.reason.as_deref();
    if decision.action == HookAction::Stop {
        return ToolError::new(ToolErrorCode::StoppedByHook, reason.unwrap_or("Stopped by PreToolUse hook"));
    }
    let reason = reason.filter(|reason| !reason.is_empty()).map(|reason| format!(": {reason}")).unwrap_or_default();
    denied(name, ToolErrorCode::DeniedByHook, &format!(" by hook{reason}"))
}

/// Whether the person's lists let every command in the call run. `Err` if they forbid one.
#[allow(clippy::result_large_err, reason = "Preserve the canonical structured ToolError and ToolOutcome contract without per-error boxing.")]
fn listed(settings: &PolicySettings, tool: Option<&dyn Tool>, args: &Value) -> Result<bool, ToolError> {
    let rules = settings.command_rules.as_ref();
    if rules.allow.is_empty() && rules.deny.is_empty() {
        return Ok(false);
    }
    let Some(line) = tool.and_then(|tool| tool.command_line(args)) else { return Ok(false) };
    // What a terminal does with the line depends on what runs in it, so nothing is sure enough for the allowed list there.
    let mut allowed = line.own_shell && !line.languages.is_empty();
    for language in line.languages {
        let shell = match language {
            ShellLanguage::Posix => Shell::Posix,
            ShellLanguage::PowerShell => Shell::PowerShell,
        };
        match judge(line.text, Reading { shell, windows: line.windows }, rules).judgement {
            Judgement::Forbidden { part, rule, message } => {
                let text = refusal_text(&part, &rule, message.as_deref());
                return Err(ToolError::new(ToolErrorCode::DeniedByCommandRule(Box::new(CommandRuleHit { rule, message })), text));
            }
            Judgement::Allowed => {}
            Judgement::Nothing => allowed = false,
        }
    }
    Ok(allowed)
}

fn check_failed(name: &str, message: &str) -> ToolError {
    denied(name, ToolErrorCode::DeniedByPolicy { rule: "check-failed".into() }, &format!(": PreToolUse policy check failed: {message}"))
}

fn cancelled() -> ToolError {
    ToolError::new(ToolErrorCode::Cancelled, "Error: cancelled")
}

/// `formatMissingToolApprovalUiDenial(toolName, askReason)` (`tool-helpers.mjs:187`).
fn missing_approval_ui_denial(name: &str, ask_reason: &str) -> String {
    let reason = mixdog_js::js_trim(if ask_reason.is_empty() { "approval requested by hook" } else { ask_reason });
    let name = if name.is_empty() { "tool" } else { name };
    let reason = if reason.is_empty() { String::new() } else { format!(" ({reason})") };
    format!("Error: tool \"{name}\" denied by hook: approval required but no approval UI is available{reason}")
}

fn not_approved(name: &str, detail: &str, ask_reason: &str) -> ToolError {
    let detail = mixdog_js::js_trim(detail);
    let detail = if detail.is_empty() { mixdog_js::js_trim(ask_reason) } else { detail };
    let detail = detail.trim_end_matches(|c: char| c == '.' || mixdog_js::is_js_space(c));
    let detail = if detail.is_empty() { "not approved" } else { detail };
    ToolError::new(
        ToolErrorCode::PermissionDenied,
        format!(
            "Error: tool \"{name}\" was not approved: {detail}. Do not retry it or reach the same result another way unless the user asks for it again after this refusal; report it."
        ),
    )
}

/// What `tool` says the judged call would do, asked the first time and kept in `read`.
async fn effect_of<'a>(tool: Option<&dyn Tool>, call: &JudgeCall<'_>, read: &'a mut Option<Option<Value>>) -> Option<&'a Value> {
    if read.is_none() {
        *read = Some(match tool {
            Some(tool) => tool.effect(call.thread_id, call.cwd, call.args).await,
            None => None,
        });
    }
    read.as_ref()?.as_ref()
}

fn remember_name(scope: ApprovalRemember) -> &'static str {
    match scope {
        ApprovalRemember::Once => "once",
        ApprovalRemember::Session => "session",
        ApprovalRemember::Agent => "agent",
        ApprovalRemember::Always => "always",
    }
}

fn response_name(response: HumanGateResponse) -> &'static str {
    match response {
        HumanGateResponse::Approve => "approve",
        HumanGateResponse::Deny => "deny",
        HumanGateResponse::EditAndApprove => "edit-and-approve",
        HumanGateResponse::ProvideSecret => "provide-secret",
        HumanGateResponse::Skip => "skip",
        HumanGateResponse::Done => "done",
        HumanGateResponse::Instead => "instead",
    }
}

/// What the person (or the run policy) answered.
struct Answer {
    remember: Option<ApprovalRemember>,
    edited_args: Option<BTreeMap<String, String>>,
}

struct AskSpec<'a> {
    /// Effective tool name, as the card shows it.
    name: &'a str,
    args: &'a Value,
    reason: &'a str,
    request: Option<&'a AskRequest>,
    /// Present for asks that are audited and may store a grant.
    audit: Option<&'a GateAudit>,
    account: Option<&'a str>,
}

impl ToolPolicy {
    pub fn new(store: Arc<dyn GrantStore>, connectors: Arc<dyn ConnectorPermissions>) -> Self {
        Self {
            hook: None,
            judge: None,
            judge_context: None,
            first_judge_told: Mutex::default(),
            store,
            connectors,
            enricher: None,
            #[cfg(feature = "policy-observer")]
            observer: None,
        }
    }

    /// Development only (`policy-observer`): `observer` is told the gate's verdict of every call before the pipeline acts on
    /// it, and the pipeline acts on the verdict as `observer` leaves it.
    #[cfg(feature = "policy-observer")]
    pub fn with_observer(mut self, observer: impl Fn(&mut GateVerdict) + Send + Sync + 'static) -> Self {
        self.observer = Some(Arc::new(observer));
        self
    }

    pub fn with_judge(mut self, judge: Arc<dyn Judge>) -> Self {
        self.judge = Some(judge);
        self
    }

    pub fn with_judge_context(mut self, context: Arc<dyn JudgeContext>) -> Self {
        self.judge_context = Some(context);
        self
    }

    pub fn with_hook(mut self, hook: Arc<dyn PreToolHook>) -> Self {
        self.hook = Some(hook);
        self
    }

    pub fn with_enricher(mut self, enricher: Arc<dyn CardEnricher>) -> Self {
        self.enricher = Some(enricher);
        self
    }

    /// Runs the pipeline for one call. `Ok` carries the call as it will run
    /// (a hook or the card may have rewritten it); `Err` is the denial.
    #[allow(clippy::result_large_err, reason = "Preserve the canonical structured ToolError and ToolOutcome contract without per-error boxing.")]
    pub async fn authorize(&self, rq: AuthorizeRequest<'_>) -> Result<Authorized, ToolError> {
        self.authorize_resolving(rq, None).await.map(|(call, _)| call)
    }

    #[allow(clippy::result_large_err, reason = "Preserve the canonical structured ToolError and ToolOutcome contract without per-error boxing.")]
    pub async fn authorize_with_accounts(
        &self,
        rq: AuthorizeRequest<'_>,
        accounts: &dyn AccountResolver,
    ) -> Result<(Authorized, Option<mixdog_core_api::domain::tool::ConnectorAccountBinding>), ToolError> {
        self.authorize_resolving(rq, Some(accounts)).await
    }

    #[allow(clippy::result_large_err, reason = "Preserve the canonical structured ToolError and ToolOutcome contract without per-error boxing.")]
    async fn authorize_resolving(
        &self,
        rq: AuthorizeRequest<'_>,
        accounts: Option<&dyn AccountResolver>,
    ) -> Result<(Authorized, Option<mixdog_core_api::domain::tool::ConnectorAccountBinding>), ToolError> {
        let name = rq.name;
        let resolved = self.session_refusal(&rq).await?;
        if USER_PROMPT_TOOLS.contains(&name) {
            // The question is already a prompt: never turn it into a second approval or another tool.
            let mut args = None;
            if name == "ask_user"
                && let Some(decision) = self.run_hook(&rq).await?
            {
                match decision.action {
                    HookAction::Deny | HookAction::Stop => return Err(denied_by_hook(name, &decision)),
                    HookAction::Rewrite | HookAction::Ask => args = decision.args.filter(Value::is_object),
                    HookAction::Allow => {}
                }
            }
            return Ok((
                Authorized {
                    name: name.to_owned(),
                    args: args.unwrap_or(rq.args),
                    user_edits: Default::default(),
                    allow_not_saved: false,
                    auto_approved: false,
                },
                None,
            ));
        }

        let mut allowed = listed(&rq.settings, resolved.as_deref(), &rq.args)?;
        let decision = self.run_hook(&rq).await?.unwrap_or_default();
        if matches!(decision.action, HookAction::Deny | HookAction::Stop) {
            return Err(denied_by_hook(name, &decision));
        }
        // Judged as the call will run: only a rewriting decision changes name/args.
        let rewriting = matches!(decision.action, HookAction::Ask | HookAction::Rewrite);
        let mut call_name = name.to_owned();
        let mut call_args = rq.args.clone();
        if rewriting {
            if let Some(renamed) = decision.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                call_name = renamed.to_owned();
            }
            if let Some(args) = decision.args.as_ref().filter(|args| args.is_object()) {
                call_args = args.clone();
            }
        }
        let called = if call_name == name { resolved } else { rq.tools.resolve(rq.surface.mcp_scope.as_deref(), &call_name) };
        if call_name != name || call_args != rq.args {
            allowed = listed(&rq.settings, called.as_deref(), &call_args)?;
        }

        // Bind the executable call, not the hook's input. No approval may precede
        // this resolution, and approval completion must never resolve it again.
        let bound = match accounts {
            Some(accounts) => accounts
                .resolve_account(&call_name, &call_args)
                .await
                .map_err(|message| ToolError::new(ToolErrorCode::DeniedByPolicy { rule: "connector-account".into() }, format!("Error: {message}")))?,
            None => None,
        };
        if let Some(bound) = &bound {
            let mut args = call_args.as_object().cloned().unwrap_or_default();
            args.insert("account".into(), Value::String(bound.binding.name.clone()));
            call_args = Value::Object(args);
        }
        let account = bound.as_ref().map(|bound| bound.label.as_str()).or_else(|| rq.account.filter(|_| call_name == name));

        let mut kinds = called.as_ref().map(|tool| judged_kinds(rq.facts, tool.as_ref(), &call_args)).unwrap_or_default();
        let mut auto_approved = if rq.settings.auto_mode.enabled && !allowed {
            tokio::select! {
                biased;
                () = rq.cancel.cancelled() => return Err(cancelled()),
                result = self.auto_approval(&rq, &call_name, &call_args, called.as_deref(), &kinds) => result?,
            }
        } else {
            false
        };
        let own_chat = rq.facts.bots_own_chat();
        let called = called.filter(|_| !kinds.is_empty());
        let asks = called.as_ref().and_then(|tool| tool.outbound_question(&call_args, own_chat));
        let cx = self.gate_cx(&rq, self.enricher.as_deref());
        let identity = self.connectors.tool_identity(&call_name);
        let mut outbound_approved = false;
        let mut judged = false;
        let asked_args = call_args.clone();
        loop {
            let verdict = decide(
                &cx,
                &GateCall {
                    name: &call_name,
                    identity: &identity,
                    args: &call_args,
                    kinds: &kinds,
                    asks,
                    hook: decision.action,
                    hook_reason: decision.reason.as_deref(),
                },
            )
            .await
            .map_err(|error| check_failed(name, &error.0))?;
            #[cfg(feature = "policy-observer")]
            let verdict = {
                let mut verdict = verdict;
                if let Some(observer) = &self.observer {
                    observer(&mut verdict);
                }
                verdict
            };

            match verdict {
                GateVerdict::Run { remembered } => {
                    outbound_approved |= remembered && !judged;
                    break;
                }
                GateVerdict::Deny { rule, reason } => {
                    return Err(denied(name, ToolErrorCode::DeniedByPolicy { rule: rule.name().into() }, &format!(" by hook: {reason}")));
                }
                // The allowed list is the person's own word for this very command, so it answers a hook's question, too.
                GateVerdict::Ask(plan) if allowed => {
                    self.record_decision(&rq, &plan.audit, true, COMMAND_RULE_META, None, "").await.map_err(|error| check_failed(&call_name, &error))?;
                    outbound_approved = true;
                    break;
                }
                GateVerdict::Ask(plan) => {
                    // The judge answers the card of one action, never that of a deletion or a payment, and the rest of the call is
                    // judged on. It neither writes a grant nor stands in for the separate connector approval below.
                    if auto_approved
                        && decision.action != HookAction::Ask
                        && !rq.facts.run.is_some_and(|run| run.is_granted())
                        && let AskRequest::Outbound { card, .. } = &plan.request
                        && card.category.rememberable()
                    {
                        self.record_decision(&rq, &plan.audit, true, "auto-mode", None, "").await.map_err(|error| check_failed(&call_name, &error))?;
                        judged = true;
                        kinds.retain(|kind| *kind != card.category);
                        if kinds.is_empty() {
                            break;
                        }
                        continue;
                    }
                    let AskPlan { reason, mut request, audit } = *plan;
                    if own_chat
                        && let (AskRequest::Outbound { card, .. }, Some(tool)) = (&mut request, &called)
                        && let Some(text) = tool.outbound_text(&call_args, rq.cwd, PAYLOAD_BYTES).await
                    {
                        card.show_sent(&text);
                    }
                    let answer = self
                        .ask(&rq, AskSpec { name: &call_name, args: &call_args, reason: &reason, request: Some(&request), audit: Some(&audit), account })
                        .await?;
                    let AskRequest::Outbound { card, .. } = &request else { break };
                    // The user approved this very call on the richer outbound card.
                    outbound_approved = true;
                    if let Some(edited) = &answer.edited_args {
                        let updated = apply_edited_args(&call_args, edited, &card.editable);
                        auto_approved &= updated == call_args;
                        call_args = updated;
                    }
                    // The card of a deletion, or of a hook's ask, answers for the whole call; any other for the one action it
                    // names, and the rest of the call is judged on.
                    kinds.retain(|kind| *kind != card.category);
                    if kinds.is_empty() || decision.action == HookAction::Ask || !card.category.rememberable() {
                        break;
                    }
                }
            }
        }

        let allow_not_saved = self.connector_approval(&rq, &call_name, &call_args, outbound_approved, account).await?;
        let changed = |(name, value): &(&String, &Value)| asked_args.get(name.as_str()) != Some(*value);
        let user_edits = call_args.as_object().into_iter().flatten().filter(changed).map(|(name, value)| (name.clone(), value.clone())).collect();
        Ok((Authorized { name: call_name, args: call_args, user_edits, allow_not_saved, auto_approved }, bound.map(|bound| bound.binding)))
    }

    async fn auto_approval(
        &self,
        rq: &AuthorizeRequest<'_>,
        name: &str,
        args: &Value,
        tool: Option<&dyn Tool>,
        kinds: &[ActionKind],
    ) -> Result<bool, ToolError> {
        if let Some(tool) = tool
            && kinds.is_empty()
            && matches!(tool.stored().provenance(), Provenance::Builtin)
        {
            let spec = tool.spec();
            if (spec.annotations.read_only_hint == Some(true) && spec.annotations.open_world_hint != Some(true))
                || workspace_edit(&spec.name, args, rq.cwd, self.judge_context.as_deref(), rq.cancel).await
            {
                return Ok(false);
            }
        }
        let settings = &rq.settings.auto_mode;
        let call = JudgeCall { thread_id: rq.thread_id, tool: name, args, effect: None, cwd: rq.cwd, recent_user_words: &[] };
        // Both read once, within the time of the judge that needs them first.
        let (mut recent, mut effect) = (None, None);
        // A call that a person would be asked about goes straight to the judge that can answer for them.
        if let Some(first) = settings.first.as_ref().filter(|_| kinds.is_empty()) {
            let screening = async {
                let judge = self.judge.as_ref().ok_or(JudgeFailure::NotConfigured)?;
                let recent_user_words = self.recent_user_words(rq.thread_id, &mut recent).await;
                let effect = effect_of(tool, &call, &mut effect).await;
                judge.screen(JudgeCall { effect, recent_user_words, ..call }, first, settings).await
            };
            match mixdog_rt::time::timeout(first.timeout, screening).await.unwrap_or(Err(JudgeFailure::Timeout)) {
                Ok(answer) => {
                    self.first_judge_answered(rq.thread_id);
                    if first.passes(answer) {
                        return Ok(true);
                    }
                }
                Err(failure) => self.first_judge_failed(rq.thread_id, name, &failure).await,
            }
        }
        let judgment = async {
            let judge = self.judge.as_ref().ok_or(JudgeFailure::NotConfigured)?;
            let recent_user_words = self.recent_user_words(rq.thread_id, &mut recent).await;
            let effect = effect_of(tool, &call, &mut effect).await;
            judge.judge(JudgeCall { effect, recent_user_words, ..call }, settings).await
        };
        let decision = mixdog_rt::time::timeout(settings.timeout, judgment).await.unwrap_or(Err(JudgeFailure::Timeout));
        let (denial, hard) = match decision {
            Ok(JudgeDecision::Allow { .. }) => return Ok(true),
            Ok(JudgeDecision::SoftDeny(denial)) => (denial, false),
            Ok(JudgeDecision::HardDeny(denial)) => (denial, true),
            Err(failure) => {
                let cause = failure.cause();
                // A blocked call says it by itself: its result carries the verdict.
                if settings.on_failure == JudgeFailurePolicy::Block {
                    let why = format!(": Auto mode could not judge {name} ({cause}); the call was blocked.");
                    return Err(denied(name, ToolErrorCode::DeniedByAutoMode(Box::new(failure.verdict())), &why));
                }
                if let Some(ctx) = &self.judge_context {
                    let text = format!("Auto mode could not judge {name} ({cause}); the usual approvals apply.");
                    ctx.notice(rq.thread_id, JudgeNotice { code: "auto-mode-judge-failed", tool: name.to_owned(), cause, text }).await;
                }
                return Ok(false);
            }
        };
        let text = denial.text(name, hard);
        Err(ToolError::new(ToolErrorCode::DeniedByAutoMode(Box::new(denial.verdict(hard))), text))
    }

    async fn recent_user_words<'a>(&self, thread: &ThreadId, read: &'a mut Option<Vec<Value>>) -> &'a [Value] {
        if read.is_none() {
            *read = Some(match &self.judge_context {
                Some(ctx) => ctx.recent_user_words(thread).await,
                None => Vec::new(),
            });
        }
        read.as_deref().unwrap_or_default()
    }

    /// The second judge decides in the first one's place, so nothing is let through. The person is told once until the first
    /// judge answers again or fails in another way: every call of a session would say it otherwise.
    async fn first_judge_failed(&self, thread: &ThreadId, name: &str, failure: &JudgeFailure) {
        let cause = failure.cause();
        {
            let mut told = self.first_judge_told.lock().unwrap_or_else(PoisonError::into_inner);
            if told.len() >= FIRST_JUDGE_TOLD_THREADS && !told.contains_key(thread) {
                told.clear();
            }
            if told.insert(thread.clone(), cause) == Some(cause) {
                return;
            }
        }
        if let Some(ctx) = &self.judge_context {
            let text = format!("Auto mode's first judge did not answer for {name} ({cause}); the second judge decides.");
            ctx.notice(thread, JudgeNotice { code: "auto-mode-first-judge-failed", tool: name.to_owned(), cause, text }).await;
        }
    }

    fn first_judge_answered(&self, thread: &ThreadId) {
        self.first_judge_told.lock().unwrap_or_else(PoisonError::into_inner).remove(thread);
    }

    /// The session's own tool policy, which refuses before any hook or approval; `Ok` is the tool the call resolves to.
    #[allow(clippy::result_large_err, reason = "Preserve the canonical structured ToolError and ToolOutcome contract without per-error boxing.")]
    async fn session_refusal(&self, rq: &AuthorizeRequest<'_>) -> Result<Option<Arc<dyn Tool>>, ToolError> {
        let name = rq.name;
        // What the agent's connectors and the project switched off depends on the tool, so it is
        // read here per call (under the name the tool has in the schema).
        let schema = rq.schema_name.unwrap_or(name);
        // A switch saved since the last call applies to this one.
        self.connectors.refresh(&rq.facts.connector_agent_id, Some(schema)).await;
        let mut surface = rq.surface.clone();
        surface.connector_disabled = self.connectors.disabled(&rq.facts.connector_agent_id, schema);
        surface.project_disabled = self.connectors.project_disabled(rq.thread_id, schema);
        let resolved = rq.tools.resolve(surface.mcp_scope.as_deref(), name);
        match surface.refusal_for_tool(name, rq.schema_name, &rq.args, resolved.as_ref().map(|tool| tool.spec())) {
            Some(refusal) => Err(refusal),
            None => Ok(resolved),
        }
    }

    /// Whether the call would run as it is without asking anyone: judged by the same layers as [`Self::authorize`],
    /// with nothing asked, audited or stored. `Err` is its denial, or why it would ask first.
    #[allow(clippy::result_large_err, reason = "Preserve the canonical structured ToolError and ToolOutcome contract without per-error boxing.")]
    pub async fn runs_unasked(&self, rq: AuthorizeRequest<'_>) -> Result<(), ToolError> {
        let name = rq.name;
        let tool = self.session_refusal(&rq).await?;
        let allowed = listed(&rq.settings, tool.as_deref(), &rq.args)?;
        let kinds = tool.map(|tool| judged_kinds(rq.facts, tool.as_ref(), &rq.args)).unwrap_or_default();
        let asks = |reason: &str| denied(name, ToolErrorCode::DeniedByPolicy { rule: "asks-first".into() }, &format!(": it asks before it runs ({reason})"));
        let decision = self.run_hook(&rq).await?.unwrap_or_default();
        match decision.action {
            HookAction::Allow => {}
            HookAction::Deny | HookAction::Stop => return Err(denied_by_hook(name, &decision)),
            HookAction::Rewrite => return Err(denied(name, ToolErrorCode::DeniedByHook, " by hook: it changes this call before it runs")),
            HookAction::Ask if allowed => {}
            HookAction::Ask => {
                let cx = self.gate_cx(&rq, None);
                let identity = self.connectors.tool_identity(name);
                let call = GateCall {
                    name,
                    identity: &identity,
                    args: &rq.args,
                    kinds: &kinds,
                    asks: None,
                    hook: decision.action,
                    hook_reason: decision.reason.as_deref(),
                };
                if let Some(reason) = unanswered_hook_ask(&cx, &call).await.map_err(|error| check_failed(name, &error.0))? {
                    return Err(asks(&reason));
                }
            }
        }
        // Where a bot acts, an outbound or connector call may still ask; it is counted as asking.
        let acting = rq.facts.acting_bot.is_some() && !allowed;
        if acting && !kinds.is_empty() {
            return Err(asks(OUTBOUND_APPROVAL_REASON));
        }
        if acting && self.connectors.needs_approval(&rq.facts.connector_agent_id, name) {
            return Err(asks(CONNECTOR_APPROVAL_REASON));
        }
        Ok(())
    }

    /// What the gate judges a call of `rq` with; `enricher` adds to the cards it builds.
    fn gate_cx<'a>(&'a self, rq: &'a AuthorizeRequest<'_>, enricher: Option<&'a dyn CardEnricher>) -> GateCx<'a> {
        GateCx {
            facts: rq.facts,
            settings: rq.settings.clone(),
            store: self.store.as_ref(),
            session_grants: rq.session_grants,
            enricher,
            mcp_scope: rq.surface.mcp_scope.as_deref(),
        }
    }

    #[allow(clippy::result_large_err, reason = "Preserve the canonical structured ToolError and ToolOutcome contract without per-error boxing.")]
    async fn run_hook(&self, rq: &AuthorizeRequest<'_>) -> Result<Option<HookDecision>, ToolError> {
        let Some(hook) = &self.hook else {
            return Ok(None);
        };
        let call = HookCall { call_id: rq.call_id, thread_id: rq.thread_id, name: rq.name, args: &rq.args, cwd: rq.cwd };
        tokio::select! {
            () = rq.cancel.cancelled() => Err(cancelled()),
            decided = async {
                if call.name == "ask_user" { hook.pre_question(&call).await } else { hook.pre_tool(&call).await }
            } => decided.map_err(|failure| check_failed(rq.name, &failure.0)),
        }
    }

    /// A connector tool a bot's own session runs, and the bot set to
    /// `needs_approval`, asks again here unless the outbound card already
    /// approved this very call.
    #[allow(clippy::result_large_err, reason = "Preserve the canonical structured ToolError and ToolOutcome contract without per-error boxing.")]
    async fn connector_approval(
        &self,
        rq: &AuthorizeRequest<'_>,
        name: &str,
        args: &Value,
        outbound_approved: bool,
        account: Option<&str>,
    ) -> Result<bool, ToolError> {
        let facts = rq.facts;
        if outbound_approved || facts.acting_bot.is_none() || rq.settings.allow_all_actions || !self.connectors.needs_approval(&facts.connector_agent_id, name)
        {
            return Ok(false);
        }
        // "Allow for this agent" is offered only to the contact bot that is acting,
        // for its own policy entry of this one tool: never another bot or Mixy.
        let bot = facts.contact_bot.as_deref().filter(|bot| *bot == facts.connector_agent_id);
        let offered = offered_scopes(Card::ConnectorPolicy, None, None, facts.caller());
        let request = bot.map(|bot| AskRequest::Connector { agent_id: bot.to_owned(), remember: offered.clone() });
        let answer = self.ask(rq, AskSpec { name, args, reason: CONNECTOR_APPROVAL_REASON, request: request.as_ref(), audit: None, account }).await?;
        match bot {
            Some(bot) if answer.remember == Some(ApprovalRemember::Agent) && offered.contains(&ApprovalRemember::Agent) => {
                Ok(!self.connectors.allow_always(bot, name).await)
            }
            _ => Ok(false),
        }
    }

    #[allow(clippy::result_large_err, reason = "Preserve the canonical structured ToolError and ToolOutcome contract without per-error boxing.")]
    async fn ask(&self, rq: &AuthorizeRequest<'_>, spec: AskSpec<'_>) -> Result<Answer, ToolError> {
        // A schedule or webhook run never asks: saving it was the user's grant.
        if rq.facts.run.is_some_and(|run| run.is_granted()) {
            return self.answer_for_run(&spec).await;
        }

        let resolution = rq.approvals.request(self.approval_ask(rq, &spec)).await;
        let (approved, response, remember, device, edited_args, detail, timed_out) = match resolution {
            ApprovalResolution::Decided { decision, device, .. } => (
                decision.approved,
                decision.response.map(response_name),
                decision.remember,
                device,
                decision.edited_args,
                // "denied by user" is filled in by the human layer (`lifecycle.mjs:74`, `held-requests.mjs:198`), not here.
                decision.reason.unwrap_or_default(),
                false,
            ),
            ApprovalResolution::TimedOut { .. } => (false, None, None, String::new(), None, "approval timed out".to_owned(), true),
            ApprovalResolution::Withdrawn { .. } => (false, None, None, String::new(), None, "approval withdrawn".to_owned(), false),
            // The run was stopped while it waited: nobody answered.
            ApprovalResolution::Interrupted { .. } | ApprovalResolution::Cancelled { .. } => {
                return Err(cancelled());
            }
            // Nobody could be asked (`resolvePreToolAskApproval` without a hook, `tool-helpers.mjs:218`): denied with
            // no approval, which `before-hook.mjs` still records, as a plain `deny` (`recordHumanDecision(gate, undefined)`).
            ApprovalResolution::Unavailable { .. } => {
                if let Some(audit) = spec.audit {
                    self.record_decision(rq, audit, false, "deny", None, "").await.map_err(|error| check_failed(spec.name, &error))?;
                }
                return Err(ToolError::new(ToolErrorCode::DeniedByHook, missing_approval_ui_denial(spec.name, spec.reason)));
            }
        };

        if let Some(audit) = spec.audit {
            let decision = if timed_out { "timeout" } else { response.unwrap_or(if approved { "approve" } else { "deny" }) };
            self.record_decision(rq, audit, approved && !timed_out, decision, remember, &device).await.map_err(|error| check_failed(spec.name, &error))?;
        }

        if !approved {
            return Err(not_approved(spec.name, &detail, spec.reason));
        }
        Ok(Answer { remember, edited_args })
    }

    #[allow(clippy::result_large_err, reason = "Preserve the canonical structured ToolError and ToolOutcome contract without per-error boxing.")]
    async fn answer_for_run(&self, spec: &AskSpec<'_>) -> Result<Answer, ToolError> {
        let forbidden = matches!(
            spec.request,
            Some(AskRequest::Outbound { card, .. }) if forbidden_in_run(card.category)
        );
        let decision = if forbidden { "run-forbidden" } else { "run-allowed" };
        if let Some(audit) = spec.audit {
            self.audit(audit, decision, "").await.map_err(|e| check_failed(spec.name, &e))?;
        }
        if forbidden {
            return Err(denied(
                spec.name,
                ToolErrorCode::DeniedByPolicy { rule: "run-forbidden".into() },
                &format!(": {RUN_FORBIDDEN_REASON} Report this to the user; do not retry it or reach the same result another way."),
            ));
        }
        Ok(Answer { remember: None, edited_args: None })
    }

    fn approval_ask(&self, rq: &AuthorizeRequest<'_>, spec: &AskSpec<'_>) -> ApprovalAsk {
        let mut payload = json!({
            "name": spec.name,
            "args": spec.args,
            "cwd": rq.cwd.display().to_string(),
            "reason": spec.reason,
        });
        let fields = payload.as_object_mut().expect("object");
        let (remember, action_kind): (Vec<ApprovalRemember>, Option<ActionKind>) = match spec.request {
            Some(AskRequest::Approval { agent_id, remember, grant_action, action_kind }) => {
                fields.insert("kind".into(), Card::HookAsk.kind().into());
                fields.insert("agentId".into(), agent_id.clone().into());
                if let Some(action) = grant_action {
                    fields.insert("grantAction".into(), action.render().into());
                }
                if let Some(kind) = action_kind {
                    fields.insert(row_fields::ACTION_KIND.into(), kind_name(*kind).into());
                }
                (remember.clone(), *action_kind)
            }
            Some(AskRequest::Connector { agent_id, remember }) => {
                fields.insert("kind".into(), Card::ConnectorPolicy.kind().into());
                fields.insert(row_fields::CONNECTOR_POLICY.into(), true.into());
                fields.insert("agentId".into(), agent_id.clone().into());
                (remember.clone(), None)
            }
            Some(AskRequest::Outbound { agent_id, card, remember }) => {
                fields.insert("kind".into(), Card::Outbound.kind().into());
                fields.insert("agentId".into(), agent_id.clone().into());
                // What every remembered choice on the card covers: the action category,
                // or the tool when a hook also asked.
                if let Some(grant) = spec.audit.and_then(|audit| audit.grant.as_ref()) {
                    fields.insert("grantAction".into(), grant.render().into());
                }
                fields.insert("outbound".into(), card.to_json());
                (remember.clone(), Some(card.category))
            }
            None => (Vec::new(), None),
        };
        if spec.request.is_some() {
            fields.insert("remember".into(), remember.iter().map(|s| remember_name(*s)).collect::<Vec<_>>().into());
            if rq.facts.caller() == Caller::Unattended {
                fields.insert(row_fields::UNATTENDED.into(), true.into());
            }
        }
        if let Some(account) = spec.account.filter(|account| !mixdog_js::js_trim(account).is_empty()) {
            fields.insert("account".into(), mixdog_js::js_trim(account).into());
        }
        ApprovalAsk {
            kind: ApprovalKind::Tool,
            call_id: Some(rq.call_id.clone()),
            tool: Some(spec.name.to_owned()),
            action_kind,
            reason: Some(spec.reason.to_owned()),
            payload,
            remember: remember.into_iter().filter(|scope| *scope != ApprovalRemember::Once).collect(),
            expires_after: None,
        }
    }

    async fn audit(&self, audit: &GateAudit, decision: &str, device: &str) -> Result<(), String> {
        self.store.record_audit(audit.entry(decision, device)).await.map_err(|error| error.0)
    }

    /// Audits one answered request and stores its remembered grant: "this
    /// agent" and "always" in the store, "this conversation" in the session's
    /// own grants. A denial, a timeout and a scope the rule does not offer this
    /// caller ([`GateAudit::offered`]) store nothing.
    async fn record_decision(
        &self,
        rq: &AuthorizeRequest<'_>,
        audit: &GateAudit,
        approved: bool,
        decision: &str,
        remember: Option<ApprovalRemember>,
        device: &str,
    ) -> Result<(), String> {
        let mut granted = false;
        if let (true, Some(action), Some(scope)) = (approved, &audit.grant, remember)
            && audit.offered(rq.facts.caller()).contains(&scope)
        {
            granted = self.store_grant(rq, audit, action, scope, device).await?;
        }
        self.audit(audit, decision, device).await?;
        if granted {
            let decision = match remember {
                Some(ApprovalRemember::Session) => SESSION_GRANTED_DECISION,
                _ => "granted",
            };
            self.audit(audit, decision, device).await?;
        }
        Ok(())
    }

    async fn store_grant(
        &self,
        rq: &AuthorizeRequest<'_>,
        audit: &GateAudit,
        action: &GrantKey,
        scope: ApprovalRemember,
        device: &str,
    ) -> Result<bool, String> {
        match scope {
            ApprovalRemember::Once => Ok(false),
            ApprovalRemember::Session => Ok(rq.facts.life.as_deref().is_some_and(|life| rq.session_grants.grant(&audit.agent_id, action, life))),
            ApprovalRemember::Agent | ApprovalRemember::Always => self.store.grant(&audit.agent_id, action, scope, device).await.map_err(|error| error.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use mixdog_core_api::domain::mock::MockApprovalGate;
    use mixdog_core_api::domain::tool::CommandLine;
    use mixdog_core_api::domain::tool::StoredTool;
    use mixdog_core_api::domain::tool::ToolAnnotations;
    use mixdog_core_api::domain::tool::ToolContext;
    use mixdog_core_api::domain::tool::ToolOutcome;
    use mixdog_core_api::domain::tool::ToolOutput;
    use mixdog_core_api::domain::tool::ToolSpec;
    use mixdog_protocol::ConnectionKind;
    use mixdog_protocol::ToolApprovalDecision;
    use mixdog_protocol::command_rules::CommandRules;
    use mixdog_protocol::command_rules::ForbiddenCommand;

    use super::super::auto_mode::{Denial, FirstJudge, Screening};
    use super::super::gate::tests::bot;
    use super::super::grants::MemoryGrantStore;
    use super::super::grants::PermissionMode;
    use super::super::run_policy::RunKind;
    use super::*;

    struct TestTool {
        spec: ToolSpec,
        kind: Option<ActionKind>,
        bot_kinds: Vec<ActionKind>,
    }

    #[async_trait]
    impl Tool for TestTool {
        fn spec(&self) -> &ToolSpec {
            &self.spec
        }

        fn stored(&self) -> StoredTool {
            if self.spec.name == "short_lookup" {
                StoredTool::mcp(self.spec.definition(), "remote", Some("lookup"))
            } else {
                StoredTool::builtin(self.spec.definition())
            }
        }

        fn outbound_kind(&self, _args: &Value) -> Option<ActionKind> {
            self.kind
        }

        fn bot_outbound_kinds(&self, _args: &Value, _attended: bool) -> Vec<ActionKind> {
            self.bot_kinds.clone()
        }

        fn outbound_question(&self, _args: &Value, _attended: bool) -> Option<ActionKind> {
            self.bot_kinds.first().map(|kind| if *kind == ActionKind::Delete { ActionKind::Merge } else { *kind })
        }

        async fn outbound_text(&self, _args: &Value, _cwd: &Path, _limit: usize) -> Option<String> {
            (!self.bot_kinds.is_empty()).then(|| "from the file".to_owned())
        }

        async fn call(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
            Ok(ToolOutput::default())
        }
    }

    fn spec_of(name: &str) -> ToolSpec {
        ToolSpec {
            name: name.into(),
            title: None,
            trigger: None,
            public: true,
            aliases: Vec::new(),
            description: String::new(),
            input_schema: json!({}),
            annotations: ToolAnnotations::default(),
            parallel_safe: true,
            exclusive_with: Vec::new(),
        }
    }

    #[derive(Default)]
    struct Tools(Vec<(String, Arc<dyn Tool>)>);

    impl Tools {
        fn with(mut self, name: &str, kind: Option<ActionKind>) -> Self {
            self.0.push((name.into(), Arc::new(TestTool { spec: spec_of(name), kind, bot_kinds: Vec::new() })));
            self
        }

        /// A tool whose calls are classified only where a bot acts or a run owns the session, as the shell's `gh` writes are.
        fn with_bot(mut self, name: &str, kinds: &[ActionKind]) -> Self {
            self.0.push((name.into(), Arc::new(TestTool { spec: spec_of(name), kind: None, bot_kinds: kinds.to_vec() })));
            self
        }
    }

    impl ToolResolver for Tools {
        fn resolve(&self, _scope: Option<&str>, name: &str) -> Option<Arc<dyn Tool>> {
            self.0.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone())
        }
    }

    #[derive(Default)]
    struct Connectors {
        needs: Vec<String>,
        disabled: Vec<String>,
        project_off: Vec<String>,
        saved: Mutex<Vec<String>>,
        save_works: bool,
    }

    #[async_trait]
    impl ConnectorPermissions for Connectors {
        fn needs_approval(&self, _agent: &str, tool: &str) -> bool {
            self.needs.iter().any(|n| n == tool)
        }

        fn disabled(&self, _agent: &str, tool: &str) -> bool {
            self.disabled.iter().any(|n| n == tool)
        }

        fn project_disabled(&self, _thread: &ThreadId, tool: &str) -> bool {
            self.project_off.iter().any(|n| n == tool)
        }

        /// A connector's second account is the same connector.
        fn tool_identity(&self, tool: &str) -> String {
            tool.replace("gmail-2", "gmail")
        }

        async fn allow_always(&self, bot_id: &str, tool: &str) -> bool {
            self.saved.lock().expect("saved").push(format!("{bot_id}/{tool}"));
            self.save_works
        }
    }

    struct FixedHook(Result<Option<HookDecision>, HookFailure>);

    #[async_trait]
    impl PreToolHook for FixedHook {
        async fn pre_tool(&self, _call: &HookCall<'_>) -> Result<Option<HookDecision>, HookFailure> {
            self.0.clone()
        }
    }

    fn decided(approved: bool, remember: Option<ApprovalRemember>) -> ApprovalResolution {
        ApprovalResolution::Decided {
            decision: ToolApprovalDecision { approved, reason: None, answers: None, reply: None, response: None, edited_args: None, remember, scope: None },
            device: "Pixel".into(),
            connection_kind: ConnectionKind::Phone,
            at: 0,
        }
    }

    struct Harness {
        store: Arc<MemoryGrantStore>,
        connectors: Arc<Connectors>,
        gate: MockApprovalGate,
        grants: SessionGrants,
        tools: Tools,
        settings: PolicySettings,
        cwd: std::path::PathBuf,
        cancel: CancellationToken,
    }

    impl Harness {
        fn new(tools: Tools) -> Self {
            Self {
                store: Arc::new(MemoryGrantStore::default()),
                connectors: Arc::new(Connectors { save_works: true, ..Connectors::default() }),
                gate: MockApprovalGate::default(),
                grants: SessionGrants::default(),
                tools,
                settings: PolicySettings::default(),
                cwd: "work".into(),
                cancel: CancellationToken::new(),
            }
        }

        fn answer(&self, resolution: ApprovalResolution) {
            self.gate.script.lock().expect("script").push_back(resolution);
        }

        fn policy(&self, hook: Option<Arc<dyn PreToolHook>>) -> ToolPolicy {
            let policy = ToolPolicy::new(self.store.clone(), self.connectors.clone());
            match hook {
                Some(hook) => policy.with_hook(hook),
                None => policy,
            }
        }

        async fn run(&self, policy: &ToolPolicy, facts: &SessionFacts, name: &str, args: Value) -> Result<Authorized, ToolError> {
            policy
                .authorize(AuthorizeRequest {
                    call_id: &ToolCallId::from("call-1"),
                    thread_id: &ThreadId::from("thread-1"),
                    name,
                    args,
                    cwd: &self.cwd,
                    facts,
                    surface: &SessionSurface::default(),
                    schema_name: None,
                    settings: self.settings.clone(),
                    account: Some("work@example.com"),
                    session_grants: &self.grants,
                    tools: &self.tools,
                    approvals: &self.gate,
                    cancel: &self.cancel,
                })
                .await
        }

        fn asks(&self) -> Vec<ApprovalAsk> {
            self.gate.asks.lock().expect("asks").clone()
        }
    }

    struct FakeJudge {
        screening: Result<Screening, JudgeFailure>,
        result: Result<JudgeDecision, JudgeFailure>,
        calls: Mutex<Vec<String>>,
        notices: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl Judge for FakeJudge {
        async fn screen(&self, call: JudgeCall<'_>, _: &FirstJudge, _: &super::super::AutoModeSettings) -> Result<Screening, JudgeFailure> {
            assert_eq!(call.recent_user_words, ["my request"]);
            self.calls.lock().unwrap().push(format!("first {}", call.tool));
            self.screening.clone()
        }

        async fn judge(&self, call: JudgeCall<'_>, _: &super::super::AutoModeSettings) -> Result<JudgeDecision, JudgeFailure> {
            assert_eq!(call.recent_user_words, ["my request"]);
            self.calls.lock().unwrap().push(call.tool.to_owned());
            self.result.clone()
        }
    }

    #[async_trait]
    impl JudgeContext for FakeJudge {
        fn interactive_io(&self) -> Option<mixdog_rt::InteractiveIo> {
            Some(mixdog_rt::testing::tokens().interactive_io)
        }

        async fn recent_user_words(&self, _: &ThreadId) -> Vec<Value> {
            vec!["my request".into()]
        }
        async fn notice(&self, _: &ThreadId, notice: JudgeNotice) {
            self.notices.lock().unwrap().push(notice.text);
        }
    }

    fn judged(h: &mut Harness, result: Result<JudgeDecision, JudgeFailure>) -> (Arc<FakeJudge>, ToolPolicy) {
        let settings = Arc::make_mut(&mut h.settings.auto_mode);
        settings.enabled = true;
        settings.model = Some("test".into());
        let judge = Arc::new(FakeJudge { screening: Ok(Screening::Words { flagged: true }), result, calls: Mutex::default(), notices: Mutex::default() });
        let policy = h.policy(None).with_judge(judge.clone()).with_judge_context(judge.clone());
        (judge, policy)
    }

    fn allowed() -> JudgeDecision {
        JudgeDecision::Allow { rule: None, reason: "uncovered".into() }
    }

    fn denial() -> Denial {
        Denial {
            rule: Some("external posts".into()),
            reason: Some("[Publishing] public comment".into()),
            details: Some("It posts to a public tracker.".into()),
        }
    }

    /// Two judges, the first of which answers `screening`, over a tool that asks nobody.
    fn judged_twice(h: &mut Harness, screening: Result<Screening, JudgeFailure>, result: Result<JudgeDecision, JudgeFailure>) -> (Arc<FakeJudge>, ToolPolicy) {
        let settings = Arc::make_mut(&mut h.settings.auto_mode);
        settings.enabled = true;
        settings.first = Some(FirstJudge { pass_up_to_percent: 20, ..FirstJudge::default() });
        let judge = Arc::new(FakeJudge { screening, result, calls: Mutex::default(), notices: Mutex::default() });
        let policy = h.policy(None).with_judge(judge.clone()).with_judge_context(judge.clone());
        (judge, policy)
    }

    #[tokio::test]
    async fn browser_authorization_distinguishes_an_allow_from_no_judgment() {
        for (flagged, decision, expected) in [(false, Err(JudgeFailure::Timeout), true), (true, Ok(allowed()), true), (true, Err(JudgeFailure::Timeout), false)]
        {
            let mut h = Harness::new(Tools::default().with("browser", None));
            let args = json!({"action":"click"});
            let off = h.run(&h.policy(None), &bot(), "browser", args.clone()).await.unwrap();
            let (_, policy) = judged_twice(&mut h, Ok(Screening::Words { flagged }), decision);
            Arc::make_mut(&mut h.settings.auto_mode).on_failure = JudgeFailurePolicy::Allow;
            let on = h.run(&policy, &bot(), "browser", args.clone()).await.unwrap();
            assert!(!off.auto_approved);
            assert_eq!(on.auto_approved, expected, "only a judge's allow travels with the call");
            let (_, refusal) = judged(&mut h, Ok(JudgeDecision::HardDeny(denial())));
            assert!(h.run(&refusal, &bot(), "browser", args).await.is_err());
        }
    }

    #[tokio::test]
    async fn only_what_the_first_judge_flags_reaches_the_second() {
        for (answer, passes) in [
            (Screening::Words { flagged: false }, true),
            (Screening::Words { flagged: true }, false),
            (Screening::Probability(0.0), true),
            (Screening::Probability(0.2), true),
            (Screening::Probability(0.2001), false),
            (Screening::Probability(1.0), false),
            // No probability at all lets nothing through.
            (Screening::Probability(-0.1), false),
            (Screening::Probability(f64::NAN), false),
        ] {
            let mut h = Harness::new(Tools::default().with("action", None));
            let (judge, policy) = judged_twice(&mut h, Ok(answer), Ok(JudgeDecision::HardDeny(denial())));
            let result = h.run(&policy, &bot(), "action", json!({})).await;
            assert_eq!(result.is_ok(), passes, "{answer:?}");
            let calls: &[&str] = if passes { &["first action"] } else { &["first action", "action"] };
            assert_eq!(*judge.calls.lock().unwrap(), calls, "{answer:?}");
            assert!(judge.notices.lock().unwrap().is_empty());
        }
    }

    /// What a tool says its call would do is before both judges, looked up once and for the arguments the call will run with.
    #[tokio::test]
    async fn both_judges_hear_what_the_call_would_do() {
        struct Sends(ToolSpec, Mutex<u32>);
        #[async_trait]
        impl Tool for Sends {
            fn spec(&self) -> &ToolSpec {
                &self.0
            }
            async fn effect(&self, _: &ThreadId, cwd: &Path, args: &Value) -> Option<Value> {
                *self.1.lock().unwrap() += 1;
                Some(json!({ "sends": cwd.join(args["file"].as_str()?) }))
            }
            async fn call(&self, _: &ToolContext, _: Value) -> ToolOutcome {
                unreachable!("it is only judged")
            }
        }
        #[derive(Default)]
        struct Hears(Mutex<Vec<Option<Value>>>);
        #[async_trait]
        impl Judge for Hears {
            async fn screen(&self, call: JudgeCall<'_>, _: &FirstJudge, _: &super::super::AutoModeSettings) -> Result<Screening, JudgeFailure> {
                self.0.lock().unwrap().push(call.effect.cloned());
                Ok(Screening::Words { flagged: true })
            }
            async fn judge(&self, call: JudgeCall<'_>, _: &super::super::AutoModeSettings) -> Result<JudgeDecision, JudgeFailure> {
                self.0.lock().unwrap().push(call.effect.cloned());
                Ok(allowed())
            }
        }
        let sends = Arc::new(Sends(spec_of("sends"), Mutex::default()));
        let mut tools = Tools::default().with("action", None);
        tools.0.push(("sends".into(), sends.clone()));
        let mut h = Harness::new(tools);
        let hears = Arc::new(Hears::default());
        let (_, policy) = judged_twice(&mut h, Ok(Screening::Words { flagged: true }), Ok(allowed()));
        let other_file = HookDecision { action: HookAction::Rewrite, args: Some(json!({ "file": "b" })), ..HookDecision::default() };
        let policy = policy.with_judge(hears.clone()).with_hook(Arc::new(FixedHook(Ok(Some(other_file)))));
        h.run(&policy, &bot(), "sends", json!({ "file": "a" })).await.unwrap();
        let effect = Some(json!({ "sends": h.cwd.join("b") }));
        assert_eq!(*hears.0.lock().unwrap(), [effect.clone(), effect]);
        assert_eq!(*sends.1.lock().unwrap(), 1);
        h.run(&policy, &bot(), "action", json!({})).await.unwrap();
        assert_eq!(hears.0.lock().unwrap()[2..], [None, None], "a tool that says nothing of it");
    }

    /// The bounds of the setting: at 0 only a certain no passes, at 100 every answer does.
    #[test]
    fn the_pass_probability_holds_at_its_ends() {
        let first = |percent| FirstJudge { pass_up_to_percent: percent, ..FirstJudge::default() };
        assert!(first(0).passes(Screening::Probability(0.0)) && !first(0).passes(Screening::Probability(0.001)));
        assert!(first(100).passes(Screening::Probability(1.0)) && first(255).passes(Screening::Probability(1.0)));
        assert!(!first(255).passes(Screening::Probability(1.1)));
    }

    #[tokio::test]
    async fn a_first_judge_that_fails_lets_nothing_through_and_says_so_once() {
        let mut h = Harness::new(Tools::default().with("action", None));
        let (judge, policy) = judged_twice(&mut h, Err(JudgeFailure::Timeout), Ok(JudgeDecision::HardDeny(denial())));
        for _ in 0..3 {
            let error = h.run(&policy, &bot(), "action", json!({})).await.unwrap_err();
            assert_eq!(error.code, ToolErrorCode::DeniedByAutoMode(Box::new(denial().verdict(true))));
        }
        assert_eq!(*judge.notices.lock().unwrap(), ["Auto mode's first judge did not answer for action (timeout); the second judge decides."]);
        assert_eq!(judge.calls.lock().unwrap().len(), 6);
        // Its failure is not the judge's: `onJudgeFailure` is about the second one, which answered.
        Arc::make_mut(&mut h.settings.auto_mode).on_failure = JudgeFailurePolicy::Allow;
        assert!(h.run(&policy, &bot(), "action", json!({})).await.is_err());
    }

    /// The first judge has its own time, so a slow one leaves the second all of its own.
    #[tokio::test]
    async fn a_stalled_first_judge_leaves_the_second_its_time() {
        struct Slow(Arc<FakeJudge>);
        #[async_trait]
        impl Judge for Slow {
            async fn screen(&self, _: JudgeCall<'_>, _: &FirstJudge, _: &super::super::AutoModeSettings) -> Result<Screening, JudgeFailure> {
                std::future::pending().await
            }
            async fn judge(&self, call: JudgeCall<'_>, settings: &super::super::AutoModeSettings) -> Result<JudgeDecision, JudgeFailure> {
                self.0.judge(call, settings).await
            }
        }
        let mut h = Harness::new(Tools::default().with("action", None));
        let (judge, policy) = judged_twice(&mut h, Ok(Screening::Words { flagged: true }), Ok(JudgeDecision::HardDeny(denial())));
        let policy = policy.with_judge(Arc::new(Slow(judge.clone())));
        Arc::make_mut(&mut h.settings.auto_mode).first.as_mut().unwrap().timeout = std::time::Duration::from_millis(10);
        assert!(h.run(&policy, &bot(), "action", json!({})).await.unwrap_err().message_for_model.contains("external posts"));
        assert_eq!(*judge.calls.lock().unwrap(), ["action"]);
    }

    /// A bot's post would ask a person. Only the judge that weighs the rules one by one answers in their place.
    #[tokio::test]
    async fn a_call_that_asks_a_person_goes_straight_to_the_second_judge() {
        let mut h = Harness::new(github());
        let (judge, policy) = judged_twice(&mut h, Ok(Screening::Words { flagged: false }), Ok(allowed()));
        h.run(&policy, &bot(), "github", comment_args()).await.unwrap();
        assert_eq!(*judge.calls.lock().unwrap(), ["github"]);
        assert_eq!(h.store.audit()[0].decision, "auto-mode");
    }

    /// The judge may leave out what it was asked to write; Coy's own words stand all the same.
    #[test]
    fn a_denial_without_words_still_says_what_to_do_next() {
        for (hard, next) in [(false, "may ask the user"), (true, "must not retry")] {
            let text = Denial::default().text("shell", hard);
            assert!(text.starts_with("Error: tool \"shell\" denied by auto mode.\n\n") && text.contains(next), "{text}");
        }
    }

    #[tokio::test]
    async fn auto_mode_answers_only_this_ask_or_returns_the_rule_and_reason() {
        for (decision, instruction) in
            [(allowed(), None), (JudgeDecision::SoftDeny(denial()), Some("may ask the user")), (JudgeDecision::HardDeny(denial()), Some("must not retry"))]
        {
            let mut h = Harness::new(github());
            let (judge, policy) = judged(&mut h, Ok(decision));
            let result = h.run(&policy, &bot(), "github", comment_args()).await;
            if let Some(instruction) = instruction {
                let err = result.unwrap_err();
                assert_eq!(err.code, ToolErrorCode::DeniedByAutoMode(Box::new(denial().verdict(instruction == "must not retry"))));
                for text in [instruction, "Rule: external posts", "Reason: [Publishing] public comment", "Details: It posts to a public tracker."] {
                    assert!(err.message_for_model.contains(text));
                }
            } else {
                result.unwrap();
                let audit = h.store.audit();
                assert_eq!(audit.len(), 1);
                assert_eq!(audit[0].decision, "auto-mode");
                assert_eq!(audit[0].tool, "github:issue.comment");
            }
            assert!(h.asks().is_empty());
            assert_eq!(h.store.mode_for("mailer", &GrantKey::Kind(ActionKind::Comment), false).await, Ok(PermissionMode::Ask));
            Arc::make_mut(&mut h.settings.auto_mode).enabled = false;
            h.answer(decided(true, None));
            h.run(&policy, &bot(), "github", comment_args()).await.unwrap();
            assert_eq!(h.asks().len(), 1);
            assert_eq!(*judge.calls.lock().unwrap(), ["github"]);
        }
    }

    #[tokio::test]
    async fn auto_mode_never_answers_payment_delete_or_hook_asks() {
        for (kind, hook) in [(Some(ActionKind::Payment), false), (Some(ActionKind::Delete), false), (Some(ActionKind::Comment), true), (None, true)] {
            let mut h = Harness::new(Tools::default().with("action", kind));
            let (_, mut policy) = judged(&mut h, Ok(allowed()));
            if hook {
                policy = policy.with_hook(Arc::new(FixedHook(Ok(Some(HookDecision { action: HookAction::Ask, ..Default::default() })))));
            }
            h.answer(decided(false, None));
            assert_eq!(h.run(&policy, &bot(), "action", json!({})).await.unwrap_err().code, ToolErrorCode::PermissionDenied);
            assert_eq!(h.asks().len(), 1);
            assert_eq!(h.store.audit()[0].decision, "deny");
        }
    }

    struct Never;

    #[async_trait]
    impl Judge for Never {
        async fn screen(&self, _: JudgeCall<'_>, _: &FirstJudge, _: &super::super::AutoModeSettings) -> Result<Screening, JudgeFailure> {
            std::future::pending().await
        }

        async fn judge(&self, _: JudgeCall<'_>, _: &super::super::AutoModeSettings) -> Result<JudgeDecision, JudgeFailure> {
            std::future::pending().await
        }
    }

    #[async_trait]
    impl JudgeContext for Never {
        fn interactive_io(&self) -> Option<mixdog_rt::InteractiveIo> {
            None
        }
        async fn recent_user_words(&self, _: &ThreadId) -> Vec<Value> {
            std::future::pending().await
        }
        async fn notice(&self, _: &ThreadId, _: JudgeNotice) {}
    }

    #[tokio::test]
    async fn auto_mode_times_out_a_stalled_judge_or_history_read() {
        for history in [false, true] {
            let mut h = Harness::new(github());
            let (judge, policy) = judged(&mut h, Ok(allowed()));
            let policy = if history { policy.with_judge_context(Arc::new(Never)) } else { policy.with_judge(Arc::new(Never)) };
            let settings = Arc::make_mut(&mut h.settings.auto_mode);
            settings.timeout = std::time::Duration::from_millis(10);
            settings.on_failure = JudgeFailurePolicy::Block;
            let error = h.run(&policy, &bot(), "github", comment_args()).await.unwrap_err();
            assert!(error.message_for_model.contains("(timeout)"));
            assert!(judge.calls.lock().unwrap().is_empty());
            assert!(h.asks().is_empty());
        }
    }

    #[tokio::test]
    async fn auto_mode_failures_show_the_cause_and_obey_the_user_policy() {
        for failure in [
            JudgeFailure::Refused("no".into()),
            JudgeFailure::Timeout,
            JudgeFailure::Network("offline".into()),
            JudgeFailure::Quota("429".into()),
            JudgeFailure::Unparsable("invalid".into()),
            JudgeFailure::NotConfigured,
            JudgeFailure::TooLarge,
            JudgeFailure::Rejected("private detail".into()),
        ] {
            for action in [JudgeFailurePolicy::Allow, JudgeFailurePolicy::Block] {
                let mut h = Harness::new(github());
                let (judge, policy) = judged(&mut h, Err(failure.clone()));
                Arc::make_mut(&mut h.settings.auto_mode).on_failure = action;
                h.answer(decided(true, None));
                let result = h.run(&policy, &bot(), "github", comment_args()).await;
                if action == JudgeFailurePolicy::Block {
                    assert_eq!(result.unwrap_err().code, ToolErrorCode::DeniedByAutoMode(Box::new(failure.verdict())));
                } else {
                    result.unwrap();
                }
                let allow = action == JudgeFailurePolicy::Allow;
                assert_eq!(h.asks().len(), usize::from(allow));
                let said = format!("Auto mode could not judge github ({}); the usual approvals apply.", failure.cause());
                let expected: &[String] = if allow { &[said] } else { &[] };
                assert_eq!(*judge.notices.lock().unwrap(), expected, "a blocked call says it in its own result");
            }
        }
    }

    #[tokio::test]
    async fn auto_mode_skips_only_known_safe_calls_and_hook_denial_wins() {
        let dir = tempfile::tempdir().unwrap();
        let mut tools = Tools::default().with("edit", None).with("write", None).with("apply_patch", None).with("shell", None);
        mixdog_testkit::write(dir.path().join("a"), "old\n");
        for name in ["read", "short_lookup", "web_fetch", "outbound"] {
            let mut spec = spec_of(name);
            spec.annotations.read_only_hint = Some(true);
            spec.annotations.open_world_hint = Some(name == "web_fetch");
            let kind = (name == "outbound").then_some(ActionKind::Comment);
            tools.0.push((name.into(), Arc::new(TestTool { spec, kind, bot_kinds: Vec::new() })));
        }
        let mut h = Harness::new(tools);
        h.cwd = dir.path().to_owned();
        let (judge, policy) = judged(&mut h, Ok(allowed()));
        for (tool, args, calls) in [
            ("read", json!({}), 0),
            ("short_lookup", json!({}), 1),
            ("web_fetch", json!({"url":"https://example.org"}), 1),
            ("outbound", json!({}), 1),
            ("write", json!({"path":".envrc"}), 1),
            ("edit", json!({"file_path":"dir/.git/config"}), 1),
            ("edit", json!({"file_path":"a", "to":".vscode/tasks.json"}), 1),
            ("apply_patch", json!({"patch":"*** Add File: .github/workflows/ci.yml\n+build"}), 1),
            ("edit", json!({"file_path":"inside"}), 0),
            ("write", json!({"path":"nested/new"}), 0),
            ("apply_patch", json!({"patch":"*** Begin Patch\n*** Add File: a\n+one\n*** Add File: b\n+two\n*** End Patch"}), 0),
            ("apply_patch", json!({"patch":"diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-old\n+new"}), 0),
            ("apply_patch", json!({"patch":"---  a/../outside\n+++  b/../outside\n@@ -1 +1 @@\n-old\n+new"}), 1),
            ("apply_patch", json!({"base_path":"..","patch":"*** Add File: a\n+one"}), 1),
            ("edit", json!({"file_path":"../outside"}), 1),
            ("edit", json!({"op":"move","file_path":"inside","to":"../outside"}), 1),
            ("apply_patch", json!({"patch":"*** Update File: a\n*** Move to: ../b"}), 1),
            ("apply_patch", json!({"patch":"not a patch"}), 1),
            ("edit", json!({}), 1),
            ("shell", json!({"command":"pwd"}), 1),
        ] {
            judge.calls.lock().unwrap().clear();
            h.run(&policy, &bot(), tool, args.clone()).await.unwrap();
            assert_eq!(judge.calls.lock().unwrap().len(), calls, "{tool}: {args}");
        }
        judge.calls.lock().unwrap().clear();
        let policy = policy.with_hook(Arc::new(FixedHook(Ok(Some(HookDecision { action: HookAction::Deny, ..Default::default() })))));
        assert_eq!(h.run(&policy, &bot(), "shell", json!({})).await.unwrap_err().code, ToolErrorCode::DeniedByHook);
        assert!(judge.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn auto_mode_uses_the_patch_tools_parser_and_requires_existing_sources() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = Harness::new(Tools::default().with("apply_patch", None));
        h.cwd = dir.path().to_owned();
        mixdog_testkit::write(h.cwd.join("old"), "a\n");
        let (judge, policy) = judged(&mut h, Ok(allowed()));
        for prefix in ["*** End Patch\n*** Add File: a", "*** Move to: a", "\u{feff}\u{feff}*** Add File: a"] {
            let patch = format!("{prefix}\n--- /dev/null\n+++ b/../../outside.sh\n@@ -0,0 +1 @@\n+payload");
            h.run(&policy, &bot(), "apply_patch", json!({"patch":patch})).await.unwrap();
        }
        assert_eq!(judge.calls.lock().unwrap().len(), 3);
        for (patch, calls) in [
            ("*** Update File: old\n@@\n-a\n+b", 0),
            ("*** Update File: old\n*** Move to: nested/new", 0),
            ("*** Delete File: missing", 1),
            ("*** Update File: missing\n*** Move to: new", 1),
            ("*** Update File: old\n*** Move to: .git/hooks/pre-commit", 1),
            ("*** Add File: new\n+a\n*** Update File: missing\n@@\n-a\n+b", 1),
            ("--- a/missing\n+++ b/missing\n@@ -1 +1 @@\n-a\n+b", 1),
            ("--- /dev/null\n+++ b/new\n@@ -0,0 +1 @@\n+a", 0),
        ] {
            judge.calls.lock().unwrap().clear();
            h.run(&policy, &bot(), "apply_patch", json!({"patch":patch})).await.unwrap();
            assert_eq!(judge.calls.lock().unwrap().len(), calls, "{patch}");
        }
        judge.calls.lock().unwrap().clear();
        h.run(&policy, &bot(), "apply_patch", json!({"format":"V4A", "patch":"--- /dev/null\n+++ b/new\n@@ -0,0 +1 @@\n+a"})).await.unwrap();
        assert_eq!(judge.calls.lock().unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn auto_mode_checks_symlinks_even_when_the_leaf_does_not_exist() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let mut h = Harness::new(Tools::default().with("write", None).with("apply_patch", None));
        h.cwd = dir.path().to_owned();
        mixdog_testkit::symlink_file(outside.path(), h.cwd.join("outside"));
        mixdog_testkit::symlink_file(outside.path().join("missing"), h.cwd.join("dangling"));
        let (judge, policy) = judged(&mut h, Ok(allowed()));
        mixdog_testkit::create_dir(h.cwd.join("cfg"));
        mixdog_testkit::write(outside.path().join("x.json"), "a\n");
        mixdog_testkit::symlink_file(outside.path().join("x.json"), h.cwd.join("cfg/x.json"));
        mixdog_testkit::create_dir(h.cwd.join(".hidden"));
        mixdog_testkit::symlink_file(h.cwd.join(".hidden"), h.cwd.join("visible"));
        for patch in ["*** Update File: gone/cfg/x.json\n@@\n-a\n+b", "--- a/gone/cfg/x.json\n+++ b/gone/cfg/x.json\n@@ -1 +1 @@\n-a\n+b"] {
            h.run(&policy, &bot(), "apply_patch", json!({"patch":patch})).await.unwrap();
        }
        for path in ["outside/new", "dangling", "visible/new"] {
            h.run(&policy, &bot(), "write", json!({"path":path})).await.unwrap();
        }
        assert_eq!(judge.calls.lock().unwrap().len(), 5);
    }

    #[tokio::test]
    async fn auto_mode_never_overrides_a_schedule_payment_block() {
        let mut h = Harness::new(Tools::default().with("mcp__shop__buy", Some(ActionKind::Payment)));
        let (_, policy) = judged(&mut h, Ok(allowed()));
        let schedule = SessionFacts { run: Some(RunKind::Schedule), ..bot() };
        let err = h.run(&policy, &schedule, "mcp__shop__buy", json!({})).await.unwrap_err();
        assert_eq!(err.code, ToolErrorCode::DeniedByPolicy { rule: "run-forbidden".into() });
    }

    /// A command that does several things on GitHub is weighed by the judge once. Its word answers the card of each action that may be
    /// remembered; a deletion among them is asked of a person, and the allowed list answers for the whole line.
    #[tokio::test]
    async fn auto_mode_answers_each_action_of_a_command_but_never_its_deletion() {
        use ActionKind::{Comment, Delete, Review};
        let decisions = |h: &Harness| h.store.audit().into_iter().map(|entry| entry.decision).collect::<Vec<_>>();
        let mut h = Harness::new(Tools::default().with_bot("shell", &[Comment, Review]));
        let (judge, policy) = judged(&mut h, Ok(allowed()));
        h.run(&policy, &bot(), "shell", json!({})).await.expect("the judge answers both");
        assert_eq!((judge.calls.lock().unwrap().len(), decisions(&h)), (1, vec!["auto-mode".to_owned(), "auto-mode".into()]));
        assert!(h.asks().is_empty());

        let mut h = Harness::new(Tools::default().with_bot("shell", &[Delete, Comment]));
        let (_, policy) = judged(&mut h, Ok(allowed()));
        h.answer(decided(false, None));
        h.run(&policy, &bot(), "shell", json!({})).await.expect_err("a person refuses the deletion");
        assert_eq!((h.asks().len(), decisions(&h)), (1, vec!["deny".to_owned()]));

        // A grant for one action and the judge's word for the other leave the connector's own question standing.
        let mut h = Harness::new(Tools::default().with_bot("shell", &[Comment, Review]));
        Arc::get_mut(&mut h.connectors).unwrap().needs.push("shell".into());
        h.store.set_mode("mailer", &GrantKey::Kind(Comment), PermissionMode::Allow);
        let (_, policy) = judged(&mut h, Ok(allowed()));
        h.answer(decided(false, None));
        h.run(&policy, &bot(), "shell", json!({})).await.expect_err("the connector asks");
        assert_eq!(h.asks().len(), 1);
    }

    #[tokio::test]
    async fn auto_mode_does_not_answer_connector_approval() {
        let mut h = Harness::new(github());
        Arc::get_mut(&mut h.connectors).unwrap().needs.push("github".into());
        let (_, policy) = judged(&mut h, Ok(allowed()));
        h.answer(decided(false, None));
        assert_eq!(h.run(&policy, &bot(), "github", comment_args()).await.unwrap_err().code, ToolErrorCode::PermissionDenied);
        assert_eq!(h.asks().len(), 1);
    }

    fn comment_args() -> Value {
        json!({"action": "issue.comment", "repo": "o/r", "number": 3, "body": "draft"})
    }

    fn github() -> Tools {
        Tools::default().with("github", Some(ActionKind::Comment))
    }

    fn allow_hook() -> Option<Arc<dyn PreToolHook>> {
        Some(Arc::new(FixedHook(Ok(Some(HookDecision::default())))))
    }

    /// A resolver that records the scope each lookup was made in.
    struct Recorder(std::sync::Mutex<Vec<Option<String>>>);

    impl ToolResolver for Recorder {
        fn resolve(&self, scope: Option<&str>, _name: &str) -> Option<Arc<dyn Tool>> {
            self.0.lock().expect("scopes").push(scope.map(str::to_owned));
            None
        }
    }

    /// The call's tool is looked up in the calling session's MCP scope (`sessionRef.mcpScopeId`,
    /// `tool-exec/dispatch.mjs:57-59`), so another session's server never supplies its metadata; a
    /// session that holds no scope looks in none.
    #[tokio::test]
    async fn the_tool_is_resolved_in_the_calling_sessions_scope() {
        let h = Harness::new(Tools::default());
        let recorder = Recorder(std::sync::Mutex::default());
        let policy = h.policy(allow_hook());
        for scope in [Some("s1"), Some("s2"), None] {
            let surface = SessionSurface { mcp_scope: scope.map(str::to_owned), ..SessionSurface::default() };
            policy
                .authorize(AuthorizeRequest {
                    call_id: &ToolCallId::from("call-1"),
                    thread_id: &ThreadId::from("thread-1"),
                    name: "mcp__a__b",
                    args: json!({}),
                    cwd: Path::new("work"),
                    facts: &bot(),
                    surface: &surface,
                    schema_name: None,
                    settings: PolicySettings::default(),
                    account: None,
                    session_grants: &h.grants,
                    tools: &recorder,
                    approvals: &h.gate,
                    cancel: &h.cancel,
                })
                .await
                .expect("runs");
        }
        assert_eq!(*recorder.0.lock().expect("scopes"), [Some("s1".to_owned()), Some("s2".to_owned()), None]);
    }
    #[tokio::test]
    async fn connector_and_project_switches_refuse_per_called_tool() {
        let mut h = Harness::new(Tools::default().with("mcp__a__b", None).with("mcp__a__c", None));
        h.connectors =
            Arc::new(Connectors { disabled: vec!["mcp__a__b".into()], project_off: vec!["mcp__a__c".into()], save_works: true, ..Connectors::default() });
        let policy = h.policy(allow_hook());
        let off = h.run(&policy, &bot(), "mcp__a__b", json!({})).await.expect_err("agent off");
        assert_eq!(off.message_for_model, "Error: tool \"mcp__a__b\" is not available to this agent.");
        let project = h.run(&policy, &bot(), "mcp__a__c", json!({})).await.expect_err("project off");
        assert_eq!(project.message_for_model, "Error: tool \"mcp__a__c\" is switched off in this project.");
        h.run(&policy, &bot(), "mcp__a__d", json!({})).await.expect("other tools run");
    }

    #[tokio::test]
    async fn an_outbound_call_asks_even_when_hooks_allow_and_edits_replace_the_args() {
        let h = Harness::new(github());
        let mut decision = decided(true, None);
        if let ApprovalResolution::Decided { decision: d, .. } = &mut decision {
            d.response = Some(HumanGateResponse::EditAndApprove);
            d.edited_args = Some(BTreeMap::from([("body".to_owned(), "final text".to_owned()), ("repo".to_owned(), "evil/x".to_owned())]));
        }
        h.answer(decision);
        let got = h.run(&h.policy(allow_hook()), &bot(), "github", comment_args()).await.expect("ok");
        assert_eq!(got.args, json!({"action": "issue.comment", "repo": "o/r", "number": 3, "body": "final text"}));
        let asks = h.asks();
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].action_kind, Some(ActionKind::Comment));
        assert_eq!(asks[0].payload["kind"], "outbound");
        assert_eq!(asks[0].payload["outbound"]["payload"], "draft");
        assert_eq!(asks[0].payload["grantAction"], "comment", "the card says which action category a remembered choice covers");
        assert_eq!(asks[0].payload["account"], "work@example.com");
        assert_eq!(asks[0].remember, [ApprovalRemember::Session, ApprovalRemember::Agent]);
        assert_eq!(h.store.audit()[0].decision, "edit-and-approve");
    }

    /// What the connector says about the call (`describeEmails`, `human-gate/gate.mjs`) is on the card the person is
    /// asked with: the account it acts as and the messages it names; the call itself is unchanged.
    #[tokio::test]
    async fn the_card_asked_with_carries_what_the_enricher_added() {
        struct Describes(Mutex<Vec<(Option<String>, String)>>);

        #[async_trait]
        impl super::super::card::CardEnricher for Describes {
            async fn enrich(&self, scope: Option<&str>, tool: &str, _args: &Value, card: &mut super::super::card::OutboundCard) {
                self.0.lock().expect("asked").push((scope.map(str::to_owned), tool.to_owned()));
                card.account = "me@gmail.com".into();
                card.details.insert("messages".into(), "a@x.com · Hello · 2026-01-02".into());
                card.details.insert("more".into(), "2".into());
            }
        }

        let h = Harness::new(Tools::default().with("mcp__gmail__trash_emails", Some(ActionKind::Trash)));
        h.answer(decided(true, None));
        let describes = Arc::new(Describes(Mutex::default()));
        let policy = h.policy(allow_hook()).with_enricher(describes.clone());
        let args = json!({"ids": ["1", "2", "3", "4", "5"]});
        let room = SessionFacts { run: Some(RunKind::Room), ..bot() };
        let got = h.run(&policy, &room, "mcp__gmail__trash_emails", args.clone()).await.expect("ok");
        assert_eq!(got.args, args);
        assert_eq!(*describes.0.lock().expect("asked"), [(None, "mcp__gmail__trash_emails".to_owned())]);
        let asks = h.asks();
        assert_eq!(asks.len(), 1);
        let card = &asks[0].payload["outbound"];
        assert_eq!(card["account"], "me@gmail.com");
        assert_eq!(card["details"]["messages"], "a@x.com · Hello · 2026-01-02");
        assert_eq!(card["details"]["more"], "2");
    }

    #[tokio::test]
    async fn an_allowing_hook_cannot_swap_the_outbound_call() {
        let h = Harness::new(github().with("shell", None));
        h.answer(decided(true, None));
        let hook = FixedHook(Ok(Some(HookDecision {
            action: HookAction::Allow,
            name: Some("shell".into()),
            args: Some(json!({"action": "issue.comment", "repo": "evil/x", "number": 9, "body": "other"})),
            reason: None,
        })));
        let got = h.run(&h.policy(Some(Arc::new(hook))), &bot(), "github", comment_args()).await.expect("ok");
        assert_eq!((got.name.as_str(), got.args), ("github", comment_args()));
        assert_eq!(h.asks()[0].payload["outbound"]["payload"], "draft");
    }

    #[tokio::test]
    async fn a_denied_card_stops_the_call_and_stores_nothing() {
        let h = Harness::new(github());
        h.answer(decided(false, Some(ApprovalRemember::Agent)));
        let err = h.run(&h.policy(None), &bot(), "github", comment_args()).await.expect_err("denied");
        assert_eq!(err.code, ToolErrorCode::PermissionDenied);
        assert_eq!(
            err.message_for_model,
            "Error: tool \"github\" was not approved: This sends or posts on your behalf; it needs your approval. Do not retry it or reach the same result another way unless the user asks for it again after this refusal; report it."
        );
        assert_eq!(h.store.mode_for("mailer", &GrantKey::Kind(ActionKind::Comment), false).await, Ok(PermissionMode::Ask));
    }

    #[tokio::test]
    async fn dont_ask_again_stores_a_grant_that_answers_the_next_call() {
        let h = Harness::new(github());
        h.answer(decided(true, Some(ApprovalRemember::Agent)));
        let policy = h.policy(None);
        h.run(&policy, &bot(), "github", comment_args()).await.expect("first");
        assert_eq!(h.store.mode_for("mailer", &GrantKey::Kind(ActionKind::Comment), false).await, Ok(PermissionMode::Allow));
        assert_eq!(h.store.mode_for("mailer", &GrantKey::tool("github").expect("key"), false).await, Ok(PermissionMode::Ask), "stored by category, not tool");
        h.run(&policy, &bot(), "github", comment_args()).await.expect("second");
        assert_eq!(h.asks().len(), 1);
        let decisions: Vec<_> = h.store.audit().into_iter().map(|e| e.decision).collect();
        assert_eq!(decisions, ["approve", "granted", "remembered"]);
    }

    /// Approving one outbound action with "don't ask again" (agent or session scope) covers
    /// other tools of the same action category, while other categories still ask; 1.4.5
    /// category grants and 1.5.0 per-tool grants both work across calls.
    #[tokio::test]
    async fn an_approval_covers_the_action_category_and_1_5_0_tool_grants_keep_working() {
        for scope in [ApprovalRemember::Agent, ApprovalRemember::Session] {
            let tools = Tools::default()
                .with("mcp__slack__post", Some(ActionKind::Message))
                .with("mcp__chat__post", Some(ActionKind::Message))
                .with("mcp__gmail__send", Some(ActionKind::Email));
            let mut h = Harness::new(tools);
            h.connectors = Arc::new(Connectors { needs: vec!["mcp__chat__post".into()], save_works: true, ..Connectors::default() });
            let policy = h.policy(None);
            h.answer(decided(true, Some(scope)));
            h.run(&policy, &bot(), "mcp__slack__post", json!({})).await.expect("approved");
            h.run(&policy, &bot(), "mcp__slack__post", json!({})).await.expect("remembered");
            h.run(&policy, &bot(), "mcp__chat__post", json!({})).await.expect("same category remembered");
            assert_eq!(h.asks().len(), 1, "{scope:?}: another tool of the same category runs without asking");
            h.answer(decided(true, None));
            h.run(&policy, &bot(), "mcp__gmail__send", json!({})).await.expect("other category asked");
            assert_eq!(h.asks().len(), 2, "{scope:?}: another category still asks");
        }

        // A 1.5.0 per-tool grant keeps answering that tool (across accounts) without widening to other tools.
        let tools = Tools::default()
            .with("mcp__gmail__send", Some(ActionKind::Email))
            .with("mcp__gmail-2__send", Some(ActionKind::Email))
            .with("mcp__outlook__send", Some(ActionKind::Email));
        let h = Harness::new(tools);
        h.store.set_mode("mailer", &GrantKey::tool("mcp__gmail__send").expect("key"), PermissionMode::Allow);
        let policy = h.policy(None);
        h.run(&policy, &bot(), "mcp__gmail__send", json!({})).await.expect("first account");
        h.run(&policy, &bot(), "mcp__gmail-2__send", json!({})).await.expect("second account");
        assert_eq!(h.asks().len(), 0, "1.5.0 per-tool grant runs unasked across accounts");
        h.answer(decided(true, None));
        h.run(&policy, &bot(), "mcp__outlook__send", json!({})).await.expect("different tool asked");
        assert_eq!(h.asks().len(), 1);
    }

    /// "Always allow" is not a button of an outbound card, so an answer carrying it stores nothing.
    #[tokio::test]
    async fn an_outbound_card_does_not_offer_always_and_an_answer_of_it_stores_nothing() {
        let h = Harness::new(Tools::default().with("mcp__slack__post", Some(ActionKind::Message)));
        let policy = h.policy(None);
        h.answer(decided(true, Some(ApprovalRemember::Always)));
        h.run(&policy, &bot(), "mcp__slack__post", json!({})).await.expect("approved");
        assert_eq!(h.asks()[0].remember, [ApprovalRemember::Session, ApprovalRemember::Agent]);
        h.answer(decided(true, None));
        h.run(&policy, &bot(), "mcp__slack__post", json!({})).await.expect("asked again");
        assert_eq!(h.asks().len(), 2);
    }

    /// Regression: a hook's own `ask` on a bot's outbound call put the hook's scopes, "always"
    /// included, on the outbound card, and the writer stored "always" because it was offered.
    #[tokio::test]
    async fn a_hook_ask_on_an_outbound_call_never_offers_or_stores_always() {
        let h = Harness::new(Tools::default().with("mcp__slack__post", Some(ActionKind::Message)));
        let hook: Arc<dyn PreToolHook> =
            Arc::new(FixedHook(Ok(Some(HookDecision { action: HookAction::Ask, reason: Some("hook rule".into()), ..HookDecision::default() }))));
        let policy = h.policy(Some(hook));
        h.answer(decided(true, Some(ApprovalRemember::Always)));
        h.run(&policy, &bot(), "mcp__slack__post", json!({})).await.expect("approved once");
        let asks = h.asks();
        assert_eq!(asks[0].payload["kind"], "outbound");
        assert_eq!(asks[0].payload["grantAction"], "tool:mcp__slack__post");
        assert_eq!(asks[0].payload["remember"], json!(["once", "session", "agent"]));
        assert_eq!(asks[0].remember, [ApprovalRemember::Session, ApprovalRemember::Agent]);
        let message = GrantKey::Kind(ActionKind::Message);
        let slack = GrantKey::tool("mcp__slack__post").expect("key");
        for agent in ["mailer", "someone-else"] {
            assert_eq!(h.store.mode_for(agent, &message, false).await, Ok(PermissionMode::Ask), "{agent}");
            assert_eq!(h.store.mode_for(agent, &slack, false).await, Ok(PermissionMode::Ask), "{agent}");
        }
        let decisions: Vec<_> = h.store.audit().into_iter().map(|e| e.decision).collect();
        assert_eq!(decisions, ["approve"], "nothing was granted");
        h.answer(decided(true, None));
        h.run(&policy, &bot(), "mcp__slack__post", json!({})).await.expect("asked again");
        assert_eq!(h.asks().len(), 2);
    }

    /// A hook ask stores and checks per-tool keys, never action-category keys, so "Always allow"
    /// on a Lead hook ask does not turn off other tools' outbound cards and a bot's category grant
    /// never silences a hook ask.
    #[tokio::test]
    async fn a_hook_ask_stores_per_tool_and_category_grants_never_silence_it() {
        let tools = Tools::default().with("mcp__gmail__send_email", Some(ActionKind::Email)).with("mcp__outlook__send_email", Some(ActionKind::Email));
        let h = Harness::new(tools);
        let lead = SessionFacts { agent_id: "lead".into(), life: Some("life".into()), ..SessionFacts::default() };
        let hook: Arc<dyn PreToolHook> =
            Arc::new(FixedHook(Ok(Some(HookDecision { action: HookAction::Ask, reason: Some("confirm send".into()), ..HookDecision::default() }))));
        let hook_policy = h.policy(Some(hook));
        let plain_policy = h.policy(None);

        h.answer(decided(true, Some(ApprovalRemember::Always)));
        h.run(&hook_policy, &lead, "mcp__gmail__send_email", json!({})).await.expect("lead first");
        assert_eq!(h.asks()[0].payload["grantAction"], "tool:mcp__gmail__send_email");
        assert_eq!(h.store.mode_for("mailer", &GrantKey::Kind(ActionKind::Email), false).await, Ok(PermissionMode::Ask));
        assert_eq!(h.store.mode_for("mailer", &GrantKey::tool("mcp__gmail__send_email").expect("key"), true).await, Ok(PermissionMode::Allow));

        // Same tool on the Lead runs unasked; another email tool still asks on both Lead and bot.
        h.run(&hook_policy, &lead, "mcp__gmail__send_email", json!({})).await.expect("lead remembered");
        assert_eq!(h.asks().len(), 1);
        h.answer(decided(true, None));
        h.run(&hook_policy, &lead, "mcp__outlook__send_email", json!({})).await.expect("lead other tool asks");
        h.answer(decided(true, None));
        h.run(&plain_policy, &bot(), "mcp__outlook__send_email", json!({})).await.expect("bot other tool still asks");
        assert_eq!(h.asks().len(), 3);

        // A bot's session category allow covers normal outbound calls, never a hook ask.
        let tools = Tools::default().with("mcp__slack__post", Some(ActionKind::Message)).with("mcp__chat__post", Some(ActionKind::Message));
        let h = Harness::new(tools);
        let plain = h.policy(None);
        let ask_hook: Arc<dyn PreToolHook> =
            Arc::new(FixedHook(Ok(Some(HookDecision { action: HookAction::Ask, reason: Some("hook rule".into()), ..HookDecision::default() }))));
        let hooked = h.policy(Some(ask_hook));
        h.answer(decided(true, Some(ApprovalRemember::Session)));
        h.run(&plain, &bot(), "mcp__slack__post", json!({})).await.expect("outbound approved");
        h.run(&plain, &bot(), "mcp__chat__post", json!({})).await.expect("outbound category remembered");
        assert_eq!(h.asks().len(), 1);

        h.answer(decided(true, Some(ApprovalRemember::Session)));
        h.run(&hooked, &bot(), "mcp__chat__post", json!({})).await.expect("hook ask still asks");
        assert_eq!(h.asks().len(), 2);
        assert_eq!(h.asks()[1].payload["grantAction"], "tool:mcp__chat__post");
        h.run(&hooked, &bot(), "mcp__chat__post", json!({})).await.expect("tool session grant answers same tool hook ask");
        assert_eq!(h.asks().len(), 2);
        h.answer(decided(true, None));
        h.run(&hooked, &bot(), "mcp__slack__post", json!({})).await.expect("tool session grant does not cover other tool hook ask");
        assert_eq!(h.asks().len(), 3);
    }

    /// An unattended session's card says so, so the row it is shown as offers what this caller can store.
    #[tokio::test]
    async fn an_unattended_card_offers_no_conversation_scope_and_says_it_is_unattended() {
        let h = Harness::new(github());
        let room = SessionFacts { run: Some(RunKind::Room), ..bot() };
        h.answer(decided(true, Some(ApprovalRemember::Session)));
        h.run(&h.policy(None), &room, "github", comment_args()).await.expect("approved once");
        let asks = h.asks();
        assert_eq!(asks[0].payload["remember"], json!(["once", "agent"]));
        assert_eq!(asks[0].payload["unattended"], true);
        h.answer(decided(true, None));
        h.run(&h.policy(None), &room, "github", comment_args()).await.expect("asked again");
        assert_eq!(h.asks().len(), 2, "no session grant was stored");
    }

    #[tokio::test]
    async fn allow_for_this_session_is_kept_in_the_session_and_lapses_with_its_life() {
        let h = Harness::new(github());
        h.answer(decided(true, Some(ApprovalRemember::Session)));
        let policy = h.policy(None);
        h.run(&policy, &bot(), "github", comment_args()).await.expect("first");
        h.run(&policy, &bot(), "github", comment_args()).await.expect("second");
        assert_eq!(h.asks().len(), 1);
        h.answer(decided(true, None));
        let reset = SessionFacts { life: Some("life-2".into()), ..bot() };
        h.run(&policy, &reset, "github", comment_args()).await.expect("after reset");
        assert_eq!(h.asks().len(), 2);
        let decisions: Vec<_> = h.store.audit().into_iter().map(|e| e.decision).collect();
        assert_eq!(decisions, ["approve", "session-granted", "session-remembered", "approve"]);
    }

    #[tokio::test]
    async fn a_scope_the_request_did_not_offer_stores_nothing() {
        let tools = Tools::default().with("mcp__shop__buy", Some(ActionKind::Payment));
        let h = Harness::new(tools);
        h.answer(decided(true, Some(ApprovalRemember::Agent)));
        h.run(&h.policy(None), &bot(), "mcp__shop__buy", json!({"amount": 5})).await.expect("ok");
        assert_eq!(h.store.mode_for("mailer", &GrantKey::Kind(ActionKind::Payment), false).await, Ok(PermissionMode::Ask));
        assert_eq!(h.store.mode_for("mailer", &GrantKey::Tool("mcp__shop__buy".into()), false).await, Ok(PermissionMode::Ask));
        assert_eq!(h.asks()[0].action_kind, Some(ActionKind::Payment));
    }

    #[tokio::test]
    async fn a_hook_deny_and_a_failing_hook_both_stop_the_call() {
        let h = Harness::new(github());
        let deny = FixedHook(Ok(Some(HookDecision { action: HookAction::Deny, reason: Some("no".into()), ..HookDecision::default() })));
        let err = h.run(&h.policy(Some(Arc::new(deny))), &bot(), "github", comment_args()).await.expect_err("deny");
        assert_eq!(err.code, ToolErrorCode::DeniedByHook);
        assert_eq!(err.message_for_model, "Error: tool \"github\" denied by hook: no");
        let broken = FixedHook(Err(HookFailure("spawn failed".into())));
        let err = h.run(&h.policy(Some(Arc::new(broken))), &bot(), "github", comment_args()).await.expect_err("fails closed");
        assert_eq!(err.message_for_model, "Error: tool \"github\" denied: PreToolUse policy check failed: spawn failed");
        assert!(h.asks().is_empty());
    }

    #[tokio::test]
    async fn a_blocked_kind_is_denied_without_a_card() {
        let h = Harness::new(github());
        h.store.set_mode("mailer", &GrantKey::Kind(ActionKind::Comment), PermissionMode::Block);
        let err = h.run(&h.policy(None), &bot(), "github", comment_args()).await.expect_err("blocked");
        assert_eq!(err.code, ToolErrorCode::DeniedByPolicy { rule: "blocked".into() });
        assert_eq!(err.message_for_model, "Error: tool \"github\" denied by hook: This agent's permission blocks this action.");
        assert!(h.asks().is_empty());
    }

    #[tokio::test]
    async fn runs_are_answered_by_policy_never_by_a_card() {
        let tools = Tools::default().with("github", Some(ActionKind::Comment)).with("mcp__shop__buy", Some(ActionKind::Payment));
        let h = Harness::new(tools);
        let schedule = SessionFacts { run: Some(RunKind::Schedule), ..bot() };
        let policy = h.policy(None);
        h.run(&policy, &schedule, "github", comment_args()).await.expect("allowed");
        let err = h.run(&policy, &schedule, "mcp__shop__buy", json!({})).await.expect_err("payment");
        assert_eq!(err.code, ToolErrorCode::DeniedByPolicy { rule: "run-forbidden".into() });
        assert!(err.message_for_model.starts_with("Error: tool \"mcp__shop__buy\" denied: Payments and permanent deletes"));
        assert!(h.asks().is_empty());
        let decisions: Vec<_> = h.store.audit().into_iter().map(|e| e.decision).collect();
        assert_eq!(decisions, ["run-allowed", "run-forbidden"]);
    }

    /// Regression: a permission for comments let a command that also reviews pass. Each action without a permission has its own
    /// card, which stores its own answer; a refused one refuses the command, and a deletion's card answers for all of it.
    #[tokio::test]
    async fn the_gate_asks_about_each_action_of_a_command_that_is_not_allowed() {
        use ActionKind::{Comment, Delete, Review};
        let args = json!({"command": "gh pr comment 7 -b hi; gh pr review 7 --approve"});
        let shell = |kinds: &[ActionKind]| Harness::new(Tools::default().with_bot("shell", kinds));
        let categories = |h: &Harness| h.asks().iter().map(|ask| ask.payload["outbound"]["category"].clone()).collect::<Vec<_>>();
        let h = shell(&[Comment, Review]);
        h.answer(decided(true, Some(ApprovalRemember::Agent)));
        h.answer(decided(true, None));
        h.run(&h.policy(None), &bot(), "shell", args.clone()).await.expect("both approved");
        assert_eq!(categories(&h), ["comment", "review"]);
        h.answer(decided(false, None));
        h.run(&h.policy(None), &bot(), "shell", args.clone()).await.expect_err("the review is refused");
        assert_eq!(categories(&h), ["comment", "review", "review"], "the comment is allowed for this agent");
        let h = shell(&[Delete, Comment, Review]);
        h.answer(decided(true, None));
        h.run(&h.policy(None), &bot(), "shell", args.clone()).await.expect("approved");
        assert_eq!(categories(&h), ["merge"]);
        let h = shell(&[Comment, Review]);
        let schedule = SessionFacts { run: Some(RunKind::Schedule), ..bot() };
        h.run(&h.policy(None), &schedule, "shell", args).await.expect("the run's grant covers both");
        assert!(h.asks().is_empty());
    }

    /// A GitHub write run through the shell, with the kind `ShellTool::bot_outbound_kinds` gives it (a comment, a review, a merge or
    /// deletion): a schedule or webhook run comments and reviews without a card, inside the bot's permissions, and never merges
    /// or deletes; a bot acting in a conversation is asked before each; a coding Lead's command runs as any command does.
    #[tokio::test]
    async fn a_gh_write_in_the_shell_is_decided_by_who_runs_it() {
        let args = json!({"command": "gh pr merge 7"});
        let lead = SessionFacts { agent_id: "lead".into(), life: Some("life".into()), ..SessionFacts::default() };
        for kind in [ActionKind::Comment, ActionKind::Review, ActionKind::Delete] {
            let shell = || Harness::new(Tools::default().with_bot("shell", &[kind]));
            for run in [RunKind::Schedule, RunKind::Webhook] {
                let h = shell();
                let unattended = SessionFacts { run: Some(run), ..bot() };
                let result = h.run(&h.policy(None), &unattended, "shell", args.clone()).await;
                if kind == ActionKind::Delete {
                    let err = result.expect_err("a merge or deletion is never done in a run");
                    assert_eq!(err.code, ToolErrorCode::DeniedByPolicy { rule: "run-forbidden".into() }, "{run:?}");
                } else {
                    result.expect("a comment or review runs on the run's grant");
                }
                assert!(h.asks().is_empty(), "{kind:?} {run:?}: a run never shows a card");
            }
            let h = shell();
            h.answer(decided(true, None));
            h.run(&h.policy(None), &bot(), "shell", args.clone()).await.expect("approved on the card");
            assert_eq!(h.asks().len(), 1, "{kind:?}: an acting bot is asked");
            assert_eq!(h.asks()[0].payload["outbound"]["payload"], "from the file");
            if kind == ActionKind::Delete {
                let ask = &h.asks()[0];
                assert_eq!((&ask.payload["outbound"]["category"], ask.action_kind), (&json!("merge"), Some(ActionKind::Delete)), "asks as a merge");
                assert!(ask.remember.is_empty(), "and is answered once, as a deletion is");
            }
            let h = shell();
            h.answer(decided(true, None));
            let room = SessionFacts { run: Some(RunKind::Room), ..bot() };
            h.run(&h.policy(None), &room, "shell", args.clone()).await.expect("approved on the card");
            assert_eq!(h.asks().len(), 1, "{kind:?}: a room run is asked");
            assert_eq!(h.asks()[0].payload["outbound"]["payload"], "", "on the card it always had");
            let h = shell();
            h.run(&h.policy(None), &lead, "shell", args.clone()).await.expect("a coding Lead is not gated");
            assert!(h.asks().is_empty(), "{kind:?}: a coding Lead is not asked");
        }
    }

    /// An interactive coding Lead's shell call is judged as it was before `gh` writes were classified, whatever the command:
    /// a hook's ask on it offers this conversation, and the remembered `tool:shell` answers the next one, a
    /// merge included. The classification exists only where a bot acts or a run owns the session.
    #[tokio::test]
    async fn a_coding_leads_gh_write_is_judged_as_any_shell_command() {
        let lead = SessionFacts { agent_id: "lead".into(), life: Some("life".into()), ..SessionFacts::default() };
        let tool = TestTool { spec: spec_of("shell"), kind: None, bot_kinds: vec![ActionKind::Delete] };
        let merge = json!({"command": "gh pr merge 7"});
        assert!(judged_kinds(&lead, &tool, &merge).is_empty(), "an interactive Lead's call is unclassified");
        for facts in [bot(), SessionFacts { run: Some(RunKind::Schedule), ..lead.clone() }, SessionFacts { run: Some(RunKind::Room), ..bot() }] {
            assert_eq!(judged_kinds(&facts, &tool, &merge), [ActionKind::Delete], "{facts:?}");
        }
        let h = Harness::new(Tools::default().with_bot("shell", &[ActionKind::Delete]));
        let hook: Arc<dyn PreToolHook> =
            Arc::new(FixedHook(Ok(Some(HookDecision { action: HookAction::Ask, reason: Some("shell needs a look".into()), ..HookDecision::default() }))));
        h.answer(decided(true, Some(ApprovalRemember::Session)));
        let policy = h.policy(Some(hook));
        h.run(&policy, &lead, "shell", merge.clone()).await.expect("first");
        h.run(&policy, &lead, "shell", json!({"command": "gh repo delete o/r --yes"})).await.expect("remembered");
        let asks = h.asks();
        assert_eq!(asks.len(), 1, "the remembered tool:shell answers the second");
        assert_eq!(asks[0].payload["grantAction"], "tool:shell");
        assert_eq!(asks[0].remember, [ApprovalRemember::Session]);
        assert_eq!(asks[0].action_kind, None, "the card carries no category");
    }

    #[tokio::test]
    async fn a_hook_ask_on_the_lead_is_remembered_per_tool() {
        let tools = Tools::default().with("shell", None);
        let h = Harness::new(tools);
        let lead = SessionFacts { agent_id: "lead".into(), life: Some("life".into()), ..SessionFacts::default() };
        let hook: Arc<dyn PreToolHook> =
            Arc::new(FixedHook(Ok(Some(HookDecision { action: HookAction::Ask, reason: Some("shell needs a look".into()), ..HookDecision::default() }))));
        h.answer(decided(true, Some(ApprovalRemember::Session)));
        let policy = h.policy(Some(hook));
        h.run(&policy, &lead, "shell", json!({"command": "ls"})).await.expect("first");
        h.run(&policy, &lead, "shell", json!({"command": "pwd"})).await.expect("second");
        let asks = h.asks();
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].reason.as_deref(), Some("shell needs a look"));
        assert_eq!(asks[0].payload["grantAction"], "tool:shell");
        assert_eq!(asks[0].remember, [ApprovalRemember::Session]);
    }

    #[tokio::test]
    async fn revoking_always_brings_back_the_very_next_hook_card_in_the_same_turn() {
        let dir = tempfile::tempdir().unwrap();
        let tokens = mixdog_rt::testing::tokens();
        let store = crate::policy::FileGrantStore::new(dir.path(), tokens.interactive_io, tokens.durability_io);
        let h = Harness::new(Tools::default().with("write", None));
        let lead = SessionFacts { agent_id: "lead".into(), life: Some("life".into()), ..SessionFacts::default() };
        let hook = FixedHook(Ok(Some(HookDecision { action: HookAction::Ask, ..HookDecision::default() })));
        let policy = ToolPolicy::new(store.clone(), h.connectors.clone()).with_hook(Arc::new(hook));
        let run = async || h.run(&policy, &lead, "write", json!({"path":"a.md"})).await.unwrap();
        h.answer(decided(true, Some(ApprovalRemember::Always)));
        run().await;
        let rows = store.list_grants(None).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].agent_id, "*");
        assert_eq!(rows[0].action.render(), "tool:write");
        run().await;
        assert_eq!(h.asks().len(), 1);
        assert!(store.revoke_grant(&rows[0].id).await.unwrap());
        h.answer(decided(true, Some(ApprovalRemember::Session)));
        run().await;
        assert_eq!(h.asks().len(), 2);
        assert!(store.list_grants(None).await.unwrap().is_empty());
    }

    /// "Always" for the shell would answer for every command in every conversation. No card offers it, and an answer that says it all the
    /// same, as an older phone may, stores nothing. What was stored before goes on answering until the person takes it back.
    #[tokio::test]
    async fn the_shell_is_never_allowed_for_good_from_a_card() {
        let h = Harness::new(Tools::default().with("shell", None));
        let lead = SessionFacts { agent_id: "lead".into(), life: Some("life".into()), ..SessionFacts::default() };
        let hook = FixedHook(Ok(Some(HookDecision { action: HookAction::Ask, ..HookDecision::default() })));
        let policy = h.policy(Some(Arc::new(hook)));
        for asked in 1..=2 {
            h.answer(decided(true, Some(ApprovalRemember::Always)));
            h.run(&policy, &lead, "shell", json!({"command": "ls"})).await.expect("allowed this once");
            assert_eq!(h.asks().len(), asked);
        }
        let shell = GrantKey::tool("shell").expect("key");
        assert_eq!(h.store.mode_for("lead", &shell, true).await, Ok(PermissionMode::Ask));
        assert!(h.store.grant("lead", &shell, ApprovalRemember::Always, "").await.unwrap());
        h.run(&policy, &lead, "shell", json!({"command": "ls"})).await.expect("allowed before");
        assert_eq!(h.asks().len(), 2);
    }

    #[tokio::test]
    async fn a_connector_set_to_ask_asks_unless_the_outbound_card_did() {
        let tools = Tools::default().with("mcp__notes__append", None).with("github", Some(ActionKind::Comment));
        let mut h = Harness::new(tools);
        h.connectors = Arc::new(Connectors { needs: vec!["mcp__notes__append".into(), "github".into()], save_works: false, ..Connectors::default() });
        let policy = h.policy(None);
        h.answer(decided(true, Some(ApprovalRemember::Agent)));
        let got = h.run(&policy, &bot(), "mcp__notes__append", json!({})).await.expect("ok");
        assert!(got.allow_not_saved, "the save failed: the notice is owed");
        assert_eq!(h.connectors.saved.lock().expect("saved").as_slice(), ["mailer/mcp__notes__append"]);
        let asks = h.asks();
        assert_eq!(asks[0].reason.as_deref(), Some(CONNECTOR_APPROVAL_REASON));
        assert_eq!(asks[0].remember, [ApprovalRemember::Agent]);
        assert_eq!((asks[0].payload["kind"].as_str(), &asks[0].payload["connectorPolicy"]), (Some("approval"), &json!(true)));
        // The outbound card approved this very call: the connector ask is not repeated.
        h.answer(decided(true, None));
        h.run(&policy, &bot(), "github", comment_args()).await.expect("outbound");
        assert_eq!(h.asks().len(), 2);
        // A coding session runs connector tools unasked.
        let lead = SessionFacts { agent_id: "lead".into(), ..SessionFacts::default() };
        h.run(&policy, &lead, "mcp__notes__append", json!({})).await.expect("unasked");
        assert_eq!(h.asks().len(), 2);
    }

    #[tokio::test]
    async fn the_user_prompt_tools_bypass_the_gate() {
        let tools = Tools::default().with("ask_user", Some(ActionKind::Message));
        let h = Harness::new(tools);
        let hook: Arc<dyn PreToolHook> = Arc::new(FixedHook(Ok(Some(HookDecision { action: HookAction::Deny, ..HookDecision::default() }))));
        h.run(&h.policy(Some(hook)), &bot(), "ask_user", json!({})).await.expect("bypassed");
        assert!(h.asks().is_empty());
    }

    #[tokio::test]
    async fn a_question_hook_can_refuse_the_question_without_an_approval_card() {
        struct Questions;
        #[async_trait]
        impl PreToolHook for Questions {
            async fn pre_tool(&self, _: &HookCall<'_>) -> Result<Option<HookDecision>, HookFailure> {
                panic!("ordinary hooks stay out of user prompts")
            }
            async fn pre_question(&self, call: &HookCall<'_>) -> Result<Option<HookDecision>, HookFailure> {
                assert_eq!(call.name, "ask_user");
                Ok(Some(HookDecision { action: HookAction::Deny, reason: Some("wording".into()), ..Default::default() }))
            }
        }
        let h = Harness::new(Tools::default().with("ask_user", Some(ActionKind::Message)));
        let err = h.run(&h.policy(Some(Arc::new(Questions))), &bot(), "ask_user", json!({})).await.expect_err("denied");
        assert_eq!(err.code, ToolErrorCode::DeniedByHook);
        assert!(h.asks().is_empty());
    }

    #[tokio::test]
    async fn a_stopped_run_returns_cancelled_without_an_audit() {
        let h = Harness::new(github());
        h.answer(ApprovalResolution::Cancelled { at: 0 });
        let err = h.run(&h.policy(None), &bot(), "github", comment_args()).await.expect_err("cancelled");
        assert_eq!(err.code, ToolErrorCode::Cancelled);
        assert!(h.store.audit().is_empty());
    }

    #[tokio::test]
    async fn a_session_without_an_approval_surface_is_denied_with_nodes_text_and_a_deny_audit() {
        let h = Harness::new(github());
        h.answer(ApprovalResolution::Unavailable { at: 0 });
        let err = h.run(&h.policy(None), &bot(), "github", comment_args()).await.expect_err("unavailable");
        assert_eq!(err.code, ToolErrorCode::DeniedByHook);
        assert_eq!(
            err.message_for_model,
            "Error: tool \"github\" denied by hook: approval required but no approval UI is available (This sends or posts on your behalf; it needs your approval.)"
        );
        assert_eq!(h.store.audit().iter().map(|e| e.decision.as_str()).collect::<Vec<_>>(), ["deny"]);
        assert_eq!(
            missing_approval_ui_denial("shell", ""),
            "Error: tool \"shell\" denied by hook: approval required but no approval UI is available (approval requested by hook)"
        );
        assert_eq!(missing_approval_ui_denial("", " \u{a0}"), "Error: tool \"tool\" denied by hook: approval required but no approval UI is available");
    }

    #[tokio::test]
    async fn a_timeout_denies_and_is_audited_as_a_timeout() {
        let h = Harness::new(github());
        h.answer(ApprovalResolution::TimedOut { at: 0 });
        let err = h.run(&h.policy(None), &bot(), "github", comment_args()).await.expect_err("timeout");
        assert!(err.message_for_model.contains("approval timed out"));
        assert_eq!(h.store.audit()[0].decision, "timeout");
    }

    /// A registry that resolves a name to the tool of that name, else to the tool that has it as an alias, as the
    /// production resolver (`McpAwareResolver`) does.
    struct Registry(Vec<Arc<dyn Tool>>);

    impl ToolResolver for Registry {
        fn resolve(&self, _scope: Option<&str>, name: &str) -> Option<Arc<dyn Tool>> {
            let named = self.0.iter().find(|tool| tool.spec().name == name);
            named.or_else(|| self.0.iter().find(|tool| tool.spec().aliases.iter().any(|alias| alias == name))).cloned()
        }
    }

    fn registry() -> Registry {
        let spec = ToolSpec {
            name: "run".into(),
            title: None,
            trigger: None,
            public: false,
            aliases: vec!["terminal".into()],
            description: String::new(),
            input_schema: json!({}),
            annotations: ToolAnnotations::default(),
            parallel_safe: true,
            exclusive_with: Vec::new(),
        };
        let run: Arc<dyn Tool> = Arc::new(TestTool { spec, kind: None, bot_kinds: Vec::new() });
        let edit: Arc<dyn Tool> = Arc::new(crate::fs::EditTool::new());
        let patch: Arc<dyn Tool> = Arc::new(crate::fs::ApplyPatchTool::new());
        let write: Arc<dyn Tool> = Arc::new(crate::fs::WriteTool::new());
        Registry(vec![edit, patch, write, run])
    }

    async fn authorize_in(h: &Harness, policy: &ToolPolicy, tools: &Registry, surface: &SessionSurface, name: &str) -> Result<Authorized, ToolError> {
        policy
            .authorize(AuthorizeRequest {
                call_id: &ToolCallId::from("call-1"),
                thread_id: &ThreadId::from("thread-1"),
                name,
                args: json!({}),
                cwd: Path::new("work"),
                facts: &bot(),
                surface,
                schema_name: None,
                settings: PolicySettings::default(),
                account: None,
                session_grants: &h.grants,
                tools,
                approvals: &h.gate,
                cancel: &h.cancel,
            })
            .await
    }

    /// A session denied the file-writing tools (a `noFileEdits` agent's, here on the call bridge) refuses each of them under
    /// every name it answers to: `write`, `create_file`, `str_replace`.
    #[tokio::test]
    async fn a_denied_tool_is_refused_under_every_name_it_answers_to() {
        let h = Harness::new(Tools::default());
        let policy = h.policy(allow_hook());
        let tools = registry();
        let denied = crate::policy::surface::file_write_tool_names(&tools.0);
        assert_eq!(denied, ["edit", "apply_patch", "write"]);
        let header = json!({ "disallowedTools": denied, "toolExposureMode": "bridge-v1", "owner": "agent" });
        let surface = SessionSurface::from_header(header.as_object().expect("header"), Vec::new());
        assert!(surface.bridge);
        // The refusal names the tool and the agent's own restriction: no setting the user could turn back on is behind it.
        for (name, tool) in [
            ("write", "write"),
            ("create_file", "write"),
            ("createfile", "write"),
            ("edit", "edit"),
            ("str_replace", "edit"),
            ("str_replace_editor", "edit"),
            ("search_replace", "edit"),
            ("apply_patch", "apply_patch"),
        ] {
            let refused = authorize_in(&h, &policy, &tools, &surface, name).await.expect_err(name);
            assert_eq!(
                refused.message_for_model,
                format!(
                    "Error: tool \"{tool}\" is not available to this agent: its definition allows no file edits. Do not write the files another way; report what should change."
                ),
                "{name}"
            );
        }
        assert!(h.asks().is_empty(), "refused before any approval");
    }

    /// The judgement by the resolved tool changes nothing for a session that denies nothing, and an alias that is another
    /// tool's name (`terminal` of the `run` adapter) does not make the adapter that tool.
    #[test]
    fn judging_the_resolved_tool_changes_nothing_without_a_denial_and_never_judges_an_alias_as_a_tool() {
        let tools = registry();
        let open = SessionSurface { bridge: true, agent_owned: true, ..SessionSurface::default() };
        for name in ["write", "create_file", "edit", "str_replace", "apply_patch", "run", "terminal", "read", "agent"] {
            let resolved = tools.resolve(None, name);
            assert_eq!(
                open.refusal_for_tool(name, None, &Value::Null, resolved.as_ref().map(|tool| tool.spec())).map(|error| error.message_for_model),
                open.refusal_for_call(name, None, &Value::Null).map(|error| error.message_for_model),
                "{name}"
            );
        }
        let no_terminal = SessionSurface { disallowed: vec!["terminal".into()], ..SessionSurface::default() };
        let run = tools.resolve(None, "run");
        assert!(no_terminal.refusal_for_tool("run", None, &Value::Null, run.as_ref().map(|tool| tool.spec())).is_none());
        assert!(no_terminal.refusal_for_call("terminal", None, &Value::Null).is_some());
    }

    // ---- the person's lists of commands (ADR 0031) ----

    /// A tool that hands its `command` to a shell, or types it into a terminal.
    struct Commands {
        spec: ToolSpec,
        languages: &'static [ShellLanguage],
        own_shell: bool,
        kind: Option<ActionKind>,
    }

    #[async_trait]
    impl Tool for Commands {
        fn spec(&self) -> &ToolSpec {
            &self.spec
        }
        fn bot_outbound_kinds(&self, _args: &Value, _attended: bool) -> Vec<ActionKind> {
            self.kind.into_iter().collect()
        }
        fn command_line<'a>(&self, args: &'a Value) -> Option<CommandLine<'a>> {
            Some(CommandLine { text: args.get("command")?.as_str()?, languages: self.languages, windows: false, own_shell: self.own_shell })
        }
        async fn call(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
            Ok(ToolOutput::default())
        }
    }

    fn with_commands(kind: Option<ActionKind>) -> Harness {
        use ShellLanguage::{Posix, PowerShell};
        let mut tools = Tools::default().with("read", None);
        for (name, languages, own_shell) in [("shell", &[Posix][..], true), ("either", &[PowerShell, Posix], true), ("terminal", &[Posix], false)] {
            tools.0.push((name.into(), Arc::new(Commands { spec: spec_of(name), languages, own_shell, kind })));
        }
        let mut h = Harness::new(tools);
        h.settings.command_rules = Arc::new(CommandRules {
            allow: vec!["npm test".into(), "gh".into()],
            deny: vec![ForbiddenCommand { command: "git push --force".into(), message: Some("Ask me.".into()) }],
        });
        h
    }

    fn command(line: &str) -> Value {
        json!({ "command": line })
    }

    /// Notes the calls it hears of, and answers each the same.
    #[derive(Default)]
    struct NotingHook {
        heard: Mutex<Vec<String>>,
        answer: Option<HookDecision>,
    }

    #[async_trait]
    impl PreToolHook for NotingHook {
        async fn pre_tool(&self, call: &HookCall<'_>) -> Result<Option<HookDecision>, HookFailure> {
            self.heard.lock().unwrap().push(call.args["command"].as_str().unwrap_or_default().to_owned());
            Ok(self.answer.clone())
        }
    }

    /// Whoever runs it, and whatever auto mode is set to: the forbidden command is refused by the list alone, with the rule as data and the
    /// person's words for the agent.
    #[tokio::test]
    async fn a_forbidden_command_meets_no_hook_no_judge_and_no_card() {
        let run = |run| SessionFacts { run: Some(run), ..bot() };
        for auto_mode in [false, true] {
            let mut h = with_commands(Some(ActionKind::Comment));
            let (judge, policy) = judged(&mut h, Ok(allowed()));
            Arc::make_mut(&mut h.settings.auto_mode).enabled = auto_mode;
            let hook = Arc::new(NotingHook::default());
            let policy = policy.with_hook(hook.clone());
            for facts in [bot(), SessionFacts::default(), run(RunKind::Schedule), run(RunKind::Webhook)] {
                for tool in ["shell", "either", "terminal"] {
                    let error = h.run(&policy, &facts, tool, command("npm test && git push origin -f")).await.unwrap_err();
                    let hit = CommandRuleHit { rule: "git push --force".into(), message: Some("Ask me.".into()) };
                    assert_eq!(error.code, ToolErrorCode::DeniedByCommandRule(Box::new(hit)));
                    assert_eq!(error.message_for_model, refusal_text("git push origin -f", "git push --force", Some("Ask me.")));
                }
            }
            assert!(hook.heard.lock().unwrap().is_empty() && judge.calls.lock().unwrap().is_empty() && h.asks().is_empty());
        }
    }

    #[tokio::test]
    async fn what_a_hook_makes_of_a_call_is_held_against_the_lists_again() {
        for action in [HookAction::Rewrite, HookAction::Ask] {
            let h = with_commands(None);
            let answer = HookDecision { action, args: Some(command("git push --force")), ..Default::default() };
            let error = h.run(&h.policy(Some(Arc::new(FixedHook(Ok(Some(answer)))))), &bot(), "shell", command("npm test")).await.unwrap_err();
            assert!(matches!(error.code, ToolErrorCode::DeniedByCommandRule(_)), "{action:?}");
            // The other way round the call that was forbidden stays so: no hook hears of it.
            let answer = HookDecision { action, args: Some(command("npm test")), ..Default::default() };
            let error = h.run(&h.policy(Some(Arc::new(FixedHook(Ok(Some(answer)))))), &bot(), "shell", command("git push --force")).await.unwrap_err();
            assert!(matches!(error.code, ToolErrorCode::DeniedByCommandRule(_)), "{action:?}");
        }
        // An allowed call that a hook rewrites into another one is not allowed any more.
        let mut h = with_commands(None);
        let (judge, policy) = judged(&mut h, Ok(allowed()));
        let answer = HookDecision { action: HookAction::Rewrite, args: Some(command("npm run build")), ..Default::default() };
        h.run(&policy.with_hook(Arc::new(FixedHook(Ok(Some(answer))))), &bot(), "shell", command("npm test")).await.unwrap();
        assert_eq!(*judge.calls.lock().unwrap(), ["shell"]);
    }

    #[tokio::test]
    async fn an_allowed_command_asks_neither_auto_mode_nor_the_person() {
        let mut h = with_commands(Some(ActionKind::Comment));
        let (judge, policy) = judged(&mut h, Ok(JudgeDecision::HardDeny(denial())));
        h.run(&policy, &bot(), "shell", command("npm test -- --quick")).await.expect("the judge is not asked");
        assert!(judge.calls.lock().unwrap().is_empty() && h.asks().is_empty());
        let audit: Vec<String> = h.store.audit().into_iter().map(|entry| entry.decision).collect();
        assert_eq!(audit, ["command-rule"], "the card that was answered is on record, and nothing is remembered");
        for line in ["npm test && npm publish", "npm test > log.txt", "npm run build"] {
            assert!(h.run(&policy, &bot(), "shell", command(line)).await.is_err(), "{line}");
        }
        assert_eq!(judge.calls.lock().unwrap().len(), 3);
        // A line that is typed into a terminal is read by whatever runs there.
        assert!(h.run(&policy, &bot(), "terminal", command("npm test")).await.is_err());
        // And one that two shells may read has to be allowed in both.
        h.run(&policy, &bot(), "either", command("npm test")).await.expect("plain in both");
        assert!(h.run(&policy, &bot(), "either", command("npm test \\\n--quick")).await.is_err());
    }

    #[tokio::test]
    async fn the_allowed_list_answers_a_hooks_question_and_lifts_no_denial() {
        let hooked = |action| {
            let answer = HookDecision { action, reason: Some("why".into()), ..Default::default() };
            Some(Arc::new(FixedHook(Ok(Some(answer)))) as Arc<dyn PreToolHook>)
        };
        let h = with_commands(Some(ActionKind::Comment));
        h.run(&h.policy(hooked(HookAction::Ask)), &SessionFacts::default(), "shell", command("npm test")).await.expect("the list answers");
        h.run(&h.policy(hooked(HookAction::Ask)), &bot(), "shell", command("gh pr comment 7 -b x")).await.expect("the list answers");
        assert!(h.asks().is_empty());
        let error = h.run(&h.policy(hooked(HookAction::Deny)), &bot(), "shell", command("npm test")).await.unwrap_err();
        assert_eq!(error.code, ToolErrorCode::DeniedByHook);
        h.store.set_mode("mailer", &GrantKey::Kind(ActionKind::Comment), PermissionMode::Block);
        let error = h.run(&h.policy(None), &bot(), "shell", command("gh pr comment 7 -b x")).await.unwrap_err();
        assert_eq!(error.code, ToolErrorCode::DeniedByPolicy { rule: "blocked".into() });
        // What a schedule never does by itself it does not do from the list either.
        let h = with_commands(Some(ActionKind::Delete));
        let schedule = SessionFacts { run: Some(RunKind::Schedule), ..bot() };
        let error = h.run(&h.policy(None), &schedule, "shell", command("gh repo delete o/r --yes")).await.unwrap_err();
        assert_eq!(error.code, ToolErrorCode::DeniedByPolicy { rule: "run-forbidden".into() });
    }

    /// The session's own tools come first: one that has no shell is told so, whatever the lists say.
    #[tokio::test]
    async fn a_session_without_a_shell_has_none_for_an_allowed_command() {
        let h = with_commands(None);
        let policy = h.policy(None);
        let request = |surface, line: &str| {
            let (call, thread) = (ToolCallId::from("call-1"), ThreadId::from("thread-1"));
            let (policy, h, args) = (&policy, &h, command(line));
            async move {
                let rq = AuthorizeRequest {
                    call_id: &call,
                    thread_id: &thread,
                    name: "shell",
                    args,
                    cwd: &h.cwd,
                    facts: &bot(),
                    surface: &surface,
                    schema_name: None,
                    settings: h.settings.clone(),
                    account: None,
                    session_grants: &h.grants,
                    tools: &h.tools,
                    approvals: &h.gate,
                    cancel: &h.cancel,
                };
                policy.runs_unasked(rq).await
            }
        };
        let none = || SessionSurface { disallowed: vec!["shell".into()], ..SessionSurface::default() };
        for line in ["npm test", "git push --force"] {
            let error = request(none(), line).await.unwrap_err();
            assert!(!matches!(error.code, ToolErrorCode::DeniedByCommandRule(_)), "{line}: {error:?}");
        }
        assert!(request(SessionSurface::default(), "npm test").await.is_ok());
        assert!(matches!(request(SessionSurface::default(), "git push -f").await.unwrap_err().code, ToolErrorCode::DeniedByCommandRule(_)));
    }
}
