use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use indexmap::IndexMap;
use mixdog_app_server_client::Json;
use mixdog_protocol::command_rules::CommandRuleHit;
use mixdog_protocol::{
    AutoModeVerdict, COMMAND_RULE_META, CompactionStatus, ItemMeta, ItemStatus, MaybeBlob, RoomLine, ThreadItem, ToolMeta, TurnEndChanges, TurnEndStatus,
    UserRowDetails,
};
use mixdog_view_model::card_model::{card_input::CardOptions, derive_tool_card_model};
use mixdog_view_model::errors::error_presentation::describe_error;
use mixdog_view_model::tool_primitives::{display_agent_name, display_tool_path, normalize_tool_name};
use serde::Deserialize;
use serde_json::json;

use crate::ChangeSet;
use crate::context_edit::ContextEdit;
use crate::jobs::{Agent, Board, Job, JobState, Lives};
use crate::sent_files::{Deliveries, SentCard, names_in_call};
use crate::session_call::SessionCall;
use crate::steps::Deed;
use crate::ultracode::{RunCard, Runs, name_in_call};
use crate::ways_on::Stop;

/// Display fields shared by ordinary and aggregate cards.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCard {
    pub label_text: String,
    pub summary_text: String,
    /// The summary is words for a reader (a question, a search, what a command is for), not a path or a command.
    #[serde(skip)]
    pub summary_is_prose: bool,
    /// What the agent is called that the call starts, stops or asks about.
    pub agent_tag: Option<String>,
    pub header_failure_text: String,
    pub detail_line: String,
    pub displayed_result_body_text: String,
    pub terminal_status: String,
    pub pending: bool,
    pub aggregate: bool,
    /// Only a pending card can advance between feed updates.
    #[serde(skip)]
    pub running_since: Option<i64>,
    /// The work beside the turn that the call has started, or that the card reports on.
    #[serde(skip)]
    pub job: Option<Box<Job>>,
    /// The run of ultracode that the card is about.
    #[serde(skip)]
    pub run: Option<Box<RunCard>>,
    /// The files that the call has sent to a phone.
    #[serde(skip)]
    pub sent: Option<Box<SentCard>>,
    /// The rule of the person's list that forbade the command, so that it did not run (ADR 0031).
    #[serde(skip)]
    pub forbidden: Option<Box<CommandRuleHit>>,
    /// The one file that the call reads or changes.
    #[serde(skip)]
    pub file: Option<ToolFile>,
    /// What the calls of the card did, each kind of it with its count, and how many they are. A card that says what came of work beside the turn
    /// has none: the call that began it is counted.
    #[serde(skip)]
    pub deeds: Vec<Deed>,
    #[serde(skip)]
    pub calls: usize,
    /// When the first of them began and the last one ended, where the core says so.
    #[serde(skip)]
    pub began: Option<i64>,
    #[serde(skip)]
    pub ended: Option<i64>,
}

/// A file as a call names it: absolute, or from the folder on that the session works in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolFile {
    pub path: String,
    /// The first line that was read, counted from 1.
    pub line: Option<usize>,
}

impl ToolFile {
    fn read(tool: &str, input: &Json) -> Option<ToolFile> {
        if !matches!(normalize_tool_name(tool).as_str(), "read" | "edit" | "write" | "view_image" | "office") {
            return None;
        }
        let path = ["file_path", "path", "file"].iter().find_map(|key| input[*key].as_str()).map(str::trim).filter(|path| !path.is_empty())?;
        Some(ToolFile { path: path.to_owned(), line: input["offset"].as_u64().map(|line| line.max(1) as usize) })
    }
}

impl ToolCard {
    pub fn running_elapsed(&self, now_ms: i64) -> Option<String> {
        let ms = now_ms.saturating_sub(self.running_since?);
        (ms >= 1000).then(|| mixdog_view_model::display::time_format::format_elapsed(ms as f64))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowMeta {
    pub id: String,
    pub turn_id: Option<String>,
    pub status: Option<ItemStatus>,
    pub label: Option<String>,
    pub detail: Option<String>,
    pub at: Option<i64>,
}

/// A change of the session itself, marked in the transcript where it came (the core's `statusdone` rows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionChange {
    /// It went on with this model.
    Model(String),
    /// It took over the context of the session it was made from.
    Inherited,
    /// `unavailable`: the workflow it was to go on with is gone, and it stayed with the one it had.
    Workflow {
        from: String,
        to: String,
        unavailable: bool,
    },
    Delegation {
        from: String,
        to: String,
    },
}

impl SessionChange {
    fn read(meta: &ItemMeta) -> Option<Self> {
        let text = |key: &str| meta.ext.get(key).and_then(Json::as_str).unwrap_or_default().to_owned();
        Some(match meta.ext.get("status")?.as_str()? {
            "model-switched" => Self::Model(meta.model_id.clone()?),
            "inherited" => Self::Inherited,
            "workflow-switched" => {
                Self::Workflow { from: text("from"), to: text("to"), unavailable: meta.ext.get("unavailable").and_then(Json::as_bool) == Some(true) }
            }
            "orchestration-mode-switched" => Self::Delegation { from: text("from"), to: text("to") },
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Info,
    Warning,
    Error,
}

/// What the core tells the person in the transcript: a provider's error, a route that was left, a check that failed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notice {
    pub tone: Tone,
    /// It in English, as the terminal shows it.
    pub text: String,
    /// What it is about and the names in it, when a client can word it itself.
    pub code: Option<String>,
    pub params: BTreeMap<String, String>,
}

impl Notice {
    /// From a `notice` row; `None` for one that says nothing.
    fn read(meta: &ItemMeta) -> Option<Self> {
        let text = |key: &str| meta.ext.get(key).and_then(Json::as_str).map(str::trim).filter(|text| !text.is_empty());
        let tone = match text("tone") {
            Some("error") => Tone::Error,
            Some("warn" | "warning") => Tone::Warning,
            _ => Tone::Info,
        };
        let params = meta.ext.get("params").and_then(Json::as_object).into_iter().flatten();
        let params = params.filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned()))).collect();
        Some(Notice { tone, text: text("text")?.to_owned(), code: text("code").map(str::to_owned), params })
    }
}

/// What the app itself has for a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Remedy {
    /// The account's limit is spent: its usage says when it starts anew, and whether credits may go on.
    Usage,
    /// The provider took the request for an attack: an account that has Daybreak may ask with it.
    Daybreak,
}

/// Why a turn failed, in the words of the model that the terminal shows failures by (`describeError`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Failure {
    /// What happened.
    pub summary: String,
    /// What the person can do; empty when nothing is known of it. A template for the values in `params`, when it has any.
    pub recovery: String,
    pub params: BTreeMap<String, String>,
    /// What the provider said, when it says more.
    pub details: String,
    pub remedy: Option<Remedy>,
    /// What stopped a turn that can go on.
    pub stop: Option<Box<Stop>>,
    /// The provider was busy or out of reach, so that the same may go through a moment later.
    pub passes: bool,
}

/// What a provider says of why its policy has refused a request, by its code, where it says more than that. (The phone takes these sentences too:
/// `scripts/phone/strings.mjs`.)
const POLICY_COPY: [(&str, &str); 5] = [
    ("cyber_policy", "The provider took this for cybersecurity work and refused it."),
    ("cyber_policy_violation", "The provider took this for cybersecurity work and refused it."),
    ("bio_policy", "The provider took this for biology work and refused it."),
    ("bio_policy_violation", "The provider took this for biology work and refused it."),
    ("recitation", "The provider stopped the answer because it repeated a published text."),
];

impl Failure {
    /// From the reason, the raw error and the kind that a failed turn's end carries. `at`: when it failed, for a time that is
    /// named only when it was another day.
    pub(crate) fn read(reason: Option<&str>, details: Option<&str>, kind: Option<Json>, at: Option<i64>) -> Option<Self> {
        let filled = |text: Option<&str>| text.map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        let (reason, details) = (filled(reason), filled(details));
        let message = details.clone().or_else(|| reason.clone())?;
        let code = kind.as_ref().and_then(|kind| kind["code"].as_str()).unwrap_or_default().to_owned();
        let cyber = matches!(code.as_str(), "cyber_policy" | "cyber_policy_violation");
        let mut error = json!({ "message": message });
        if let Some(kind) = kind {
            error["errorKind"] = kind;
        }
        let known = describe_error(Some(&error), at.map(|at| at as f64));
        let params = known.params.as_ref().and_then(Json::as_object).into_iter().flatten();
        let params = params.filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned()))).collect();
        // Of a failure that the model does not know, the core's own sentence says more.
        let of_policy = POLICY_COPY.iter().find(|(of, _)| known.kind == "policy" && *of == code).map(|(_, said)| (*said).to_owned());
        let (summary, recovery) = match reason.filter(|_| known.kind == "unknown") {
            Some(reason) => (reason, String::new()),
            None => (of_policy.unwrap_or(known.summary), if known.recovery_template.is_empty() { known.recovery } else { known.recovery_template }),
        };
        let details = details.filter(|details| *details != summary && known.show_details).unwrap_or_default();
        let remedy = match known.kind.as_ref() {
            "quota" => Some(Remedy::Usage),
            _ => cyber.then_some(Remedy::Daybreak),
        };
        // The model calls more than these worth another try: those that the person has something to do about first, and any that it does not know.
        let passes = known.retryable && known.kind != "reauth" && matches!(known.provider_kind, "transient" | "overloaded" | "rate_limited");
        Some(Failure { summary, recovery, params, details, remedy, stop: None, passes })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    UserMessage {
        meta: RowMeta,
        text: String,
        details: Box<UserRowDetails>,
        /// Where it stands in the stored history: what going back to it names. A message that still waits has none.
        position: Option<String>,
        /// The names its sender gave it (`clientSubmissionId`): several for messages that waited and went to the model as one.
        sent_as: Vec<String>,
        /// The skills that it called and the agent was given.
        skills: Vec<String>,
    },
    AgentMessage {
        meta: RowMeta,
        text: String,
        /// The same of a reply: what a new task goes on from. One that is still being written has none.
        position: Option<String>,
    },
    Reasoning {
        meta: RowMeta,
        summary: Vec<String>,
        content: Vec<String>,
    },
    ContextCompaction {
        meta: RowMeta,
        summary: Option<String>,
        status: Option<CompactionStatus>,
        tokens_before: Option<u64>,
        tokens_after: Option<u64>,
    },
    /// The person cleared the context. Earlier messages stay in the transcript.
    ContextCleared {
        meta: RowMeta,
        tokens_before: u64,
    },
    /// The head took out of its own context what it no longer needs, or looked whether it could.
    ContextEdit {
        meta: RowMeta,
        edit: Box<ContextEdit>,
    },
    ToolCall {
        meta: RowMeta,
        name: String,
        card: Box<ToolCard>,
        /// Why auto mode did not let the call run (ADR 0017, decision 6).
        verdict: Option<Box<AutoModeVerdict>>,
    },
    TurnEnd {
        meta: RowMeta,
        status: TurnEndStatus,
        elapsed_ms: u64,
        checkpoint_id: Option<String>,
        changes: Option<TurnEndChanges>,
        /// How many tool cards the turn showed, by the core's own count: it also holds those a history page has not loaded.
        /// `None` when the stored end does not say.
        tool_count: Option<u64>,
        failure: Option<Box<Failure>>,
    },
    StatusRow {
        meta: RowMeta,
        kind: String,
        change: Option<SessionChange>,
    },
    Notice {
        meta: RowMeta,
        notice: Notice,
    },
    RoomRow {
        meta: RowMeta,
        room: Box<RoomLine>,
        text: String,
    },
}

fn inline(text: MaybeBlob<String>) -> Option<String> {
    match text {
        MaybeBlob::Inline(text) => Some(text),
        MaybeBlob::Blob(_) => None,
    }
}

fn position(meta: &ItemMeta) -> Option<String> {
    meta.ext.get("historyPosition").and_then(Json::as_str).map(str::to_owned)
}

/// Whether the model's summary of these arguments is words for a reader.
fn summary_is_prose(tool: &str, input: &Json) -> bool {
    let tool = normalize_tool_name(tool);
    match tool.as_str() {
        "ask_user" | "explore" | "goal" => true,
        "search_query" | "image_query" | "web_search" | "web_search_call" => true,
        "memory" | "remember" | "save_memory" | "update_memory" | "recall_memory" | "recall" | "search_memories" => true,
        // The model shows a command's description in its place when there is one.
        "shell" | "bash" | "bash_session" | "shell_command" => input["description"].as_str().is_some_and(|text| !text.trim().is_empty()),
        _ => false,
    }
}

/// Why the person's list let the call not run.
fn forbidden(meta: &ToolMeta) -> Option<CommandRuleHit> {
    let rule = meta.rule.clone().filter(|_| meta.code == COMMAND_RULE_META)?;
    Some(CommandRuleHit { rule, message: meta.message.clone() })
}

/// The file that an edit names. The model lists the arguments of an edit as they came (`file_path=a.txt`).
fn edited_file(tool: &str, input: &Json) -> Option<String> {
    let path = ["file_path", "path"].iter().find_map(|key| input[*key].as_str()).filter(|path| !path.trim().is_empty())?;
    matches!(tool, "edit" | "write").then(|| display_tool_path(path))
}

impl Row {
    pub fn meta(&self) -> &RowMeta {
        match self {
            Self::UserMessage { meta, .. }
            | Self::AgentMessage { meta, .. }
            | Self::Reasoning { meta, .. }
            | Self::ContextCompaction { meta, .. }
            | Self::ContextCleared { meta, .. }
            | Self::ContextEdit { meta, .. }
            | Self::ToolCall { meta, .. }
            | Self::TurnEnd { meta, .. }
            | Self::StatusRow { meta, .. }
            | Self::Notice { meta, .. }
            | Self::RoomRow { meta, .. } => meta,
        }
    }

    pub fn id(&self) -> &str {
        &self.meta().id
    }

    /// The row of an item, as the item alone has it: how work beside the turn stands, the thread's state says. `None` for one that
    /// has nothing for a person.
    pub fn read(value: &Json) -> Option<Self> {
        let item = ThreadItem::deserialize(value).ok()?;
        let id = item.id().to_string();
        let common =
            |meta: ItemMeta| RowMeta { id, turn_id: meta.turn_id.map(|id| id.0), status: meta.status, label: meta.label, detail: meta.detail, at: meta.at };
        Some(match item {
            ThreadItem::UserMessage { meta, display_text, details, client_submission_id, applied_skills, .. } => {
                let position = position(&meta);
                let mut sent_as = details.submission_ids.clone();
                sent_as.extend(client_submission_id.filter(|name| !name.is_empty() && !details.submission_ids.contains(name)));
                let skills = applied_skills.unwrap_or_default();
                Self::UserMessage { meta: common(meta), text: display_text.into(), details, position, sent_as, skills }
            }
            ThreadItem::AgentMessage { meta, text, .. } => {
                let position = position(&meta);
                Self::AgentMessage { meta: common(meta), text: inline(text).unwrap_or_default(), position }
            }
            ThreadItem::Reasoning { meta, summary, content, .. } => Self::Reasoning { meta: common(meta), summary, content },
            ThreadItem::ContextCompaction { meta, summary, status, tokens_before, tokens_after, .. } => {
                Self::ContextCompaction { meta: common(meta), summary: summary.and_then(inline), status, tokens_before, tokens_after }
            }
            ThreadItem::ContextCleared { meta, tokens_before, .. } => Self::ContextCleared { meta: common(meta), tokens_before },
            ThreadItem::ContextEdit { meta, state, tokens_before, tokens_after, entries, .. } => {
                let edit = ContextEdit::read(state, (tokens_before, tokens_after), entries, meta.detail.as_deref(), meta.at);
                Self::ContextEdit { meta: common(meta), edit: Box::new(edit) }
            }
            ThreadItem::SubAgentActivity { meta, agent, thread_id, .. } => {
                let agent = Agent { name: display_agent_name(&agent), session: thread_id.map(|id| id.0), ..Agent::default() };
                Self::agent_call(common(meta), String::new(), agent)
            }
            ThreadItem::AgentJob { meta, tag, task_id, .. } => {
                let agent = Agent { tag: tag.unwrap_or_default(), ..Agent::default() };
                Self::agent_call(common(meta), task_id.unwrap_or_default(), agent)
            }
            ThreadItem::ToolCall { meta, name, input, output, run, .. } => {
                let mut fields = json!(run);
                fields["name"] = json!(name);
                let edited = edited_file(&name, &input);
                let about_file = ToolFile::read(&name, &input).filter(|_| run.aggregate.is_none());
                let prose = summary_is_prose(&name, &input);
                let about_run = RunCard::read(&name, &input, &run);
                let named = name_in_call(&name, &input).filter(|_| about_run.is_none());
                let shown = Job::read(&name, &input, &run, &meta).filter(|_| about_run.is_none());
                let (sent, sends) = (SentCard::read(&run), names_in_call(&name, &input));
                let (deeds, calls) = match &run.aggregate {
                    _ if shown.as_ref().is_some_and(|shown| shown.job.report) => (Vec::new(), 0),
                    Some(group) => (Deed::of_group(group), run.count.map_or(group.call_ids.len(), |n| n as usize)),
                    None => (Deed::of_call(&name, &input), 1),
                };
                let times = [run.started_at, run.completed_at].map(|time| time.filter(|time| *time > 0));
                fields["args"] = input;
                if run.result.is_none()
                    && let Some(MaybeBlob::Inline(output)) = output
                {
                    fields["result"] = output.into();
                }
                let about_session = SessionCall::read(&name, &fields["args"], fields["result"].as_str().unwrap_or_default());
                let about_session = about_session.filter(|_| run.aggregate.is_none());
                if let Some(group) = &run.aggregate {
                    fields["aggregate"] = json!(true);
                    fields["categories"] = json!(group.categories);
                    fields["doneCategories"] = json!(group.done_categories);
                    fields["completedCount"] = json!(group.completed_count);
                    fields["count"] = json!(run.count.map_or(group.call_ids.len(), |n| n as usize));
                }
                // The shared model substitutes now for a missing end, even on a finished card. Give it
                // only paired times; the view advances pending cards between feed notifications.
                if run.completed_at.is_none_or(|end| end == 0) {
                    fields["startedAt"] = Json::Null;
                }
                if run.aggregate.is_none() && (run.completed_at.is_some() || meta.status.is_some_and(|status| status != ItemStatus::InProgress)) {
                    fields["completedCount"] = json!(run.count.unwrap_or(1));
                }
                let model = derive_tool_card_model(&fields, &CardOptions::default());
                let mut card = Box::new(ToolCard::deserialize(&model).ok()?);
                (card.summary_is_prose, card.file) = (prose, about_file);
                (card.deeds, card.calls, [card.began, card.ended]) = (deeds, calls, times);
                // A beginning without its end says nothing of a card that is done.
                card.began = card.began.filter(|_| card.pending || card.ended.is_some());
                if let Some(file) = edited {
                    card.summary_text = file;
                }
                if card.pending {
                    card.running_since = run.started_at.filter(|start| *start > 0);
                } else if card.aggregate {
                    card.detail_line = mixdog_view_model::card_model::prefix_elapsed(&card.detail_line, model["elapsed"].as_str().unwrap_or_default());
                }
                card.forbidden = run.tool_meta.as_ref().and_then(forbidden).map(Box::new);
                let verdict = run.tool_meta.and_then(|meta| meta.verdict);
                if let Some(shown) = shown {
                    if let Some(summary) = shown.summary {
                        (card.summary_text, card.summary_is_prose) = (summary, true);
                    }
                    if let Some(body) = shown.body {
                        card.displayed_result_body_text = body;
                    }
                    card.job = Some(Box::new(shown.job));
                }
                if let Some(name) = named {
                    (card.summary_text, card.summary_is_prose) = (name, true);
                }
                if let Some(names) = sends {
                    (card.summary_text, card.summary_is_prose) = (names, true);
                }
                if let Some(call) = about_session {
                    if let Some(summary) = call.summary {
                        (card.summary_text, card.summary_is_prose) = (summary, true);
                    }
                    if let Some(said) = call.body {
                        card.displayed_result_body_text = said;
                    }
                    if call.data {
                        card.detail_line.clear();
                    }
                }
                (card.run, card.sent) = (about_run.map(Box::new), sent.map(Box::new));
                Self::ToolCall { meta: common(meta), name, card, verdict }
            }
            ThreadItem::TurnEnd { meta, status, elapsed_ms, checkpoint_id, changes, detail, error_details, error_kind, quota, .. } => {
                let (kind, quota) = (error_kind.map(Json::Object), quota.map(Json::Object));
                let failed = (status == TurnEndStatus::Failed).then(|| Failure::read(detail.as_deref(), error_details.as_deref(), kind.clone(), meta.at));
                let failure = failed.flatten().map(|failure| {
                    let stop = Stop::read(&meta, checkpoint_id.as_deref(), kind.as_ref().unwrap_or(&Json::Null), quota.as_ref(), failure.passes);
                    Box::new(Failure { stop: stop.map(Box::new), ..failure })
                });
                let tool_count = meta.ext.get("toolCount").and_then(Json::as_u64);
                Self::TurnEnd { meta: common(meta), status, elapsed_ms, checkpoint_id, changes, tool_count, failure }
            }
            ThreadItem::StatusRow { meta, kind, .. } => match Notice::read(&meta).filter(|_| kind == "notice") {
                Some(notice) => Self::Notice { meta: common(meta), notice },
                None => {
                    let (change, meta) = (SessionChange::read(&meta), common(meta));
                    // The core keeps notes for itself in such rows too, as the times of a loop (`loopdone`).
                    let words = [&meta.label, &meta.detail].into_iter().flatten().any(|text| !text.trim().is_empty());
                    if change.is_none() && !words {
                        return None;
                    }
                    Self::StatusRow { meta, kind, change }
                }
            },
            ThreadItem::RoomRow { meta, room, text, .. } => Self::RoomRow { meta: common(meta), room, text: inline(text).unwrap_or_default() },
        })
    }

    /// The card of an agent's work that the core tells of as an item of its own, not as the lead's call. None does today; the
    /// protocol has two such items, and the terminal shows them as calls too.
    fn agent_call(meta: RowMeta, id: String, agent: Agent) -> Self {
        let state = match meta.status {
            Some(ItemStatus::Completed) => JobState::Done,
            Some(ItemStatus::Failed | ItemStatus::Declined) => JobState::Failed,
            Some(ItemStatus::Interrupted) => JobState::Cancelled,
            Some(ItemStatus::InProgress) | None => JobState::Running,
        };
        let job = Job { id, state: Some(state), started: meta.at, agent: Some(agent), ..Job::default() };
        let said = [&meta.label, &meta.detail].into_iter().flatten().map(|text| text.trim()).filter(|text| !text.is_empty());
        let summary_text = said.collect::<Vec<_>>().join(" \u{b7} ");
        let card = ToolCard { summary_text, summary_is_prose: true, job: Some(Box::new(job)), ..ToolCard::default() };
        Self::ToolCall { meta, name: "agent".into(), card: Box::new(card), verdict: None }
    }

    /// The run of ultracode that the row is about.
    pub fn run(&self) -> Option<&RunCard> {
        match self {
            Self::ToolCall { card, .. } => card.run.as_deref(),
            _ => None,
        }
    }

    /// The files that the row's call has sent to a phone.
    pub fn sent(&self) -> Option<&SentCard> {
        card_of(self)?.sent.as_deref()
    }

    /// Gives the card of files that were sent what is known of them now, and answers whether it shows something new by that.
    fn follow_deliveries(self: &mut Arc<Self>, deliveries: &Deliveries) -> bool {
        let Some(mut sent) = self.sent().cloned() else { return false };
        let is_news = sent.follow(deliveries);
        if is_news && let Self::ToolCall { card, .. } = Arc::make_mut(self) {
            card.sent = Some(Box::new(sent));
        }
        is_news
    }

    /// The work beside the turn that the row tells of.
    pub fn job(&self) -> Option<&Job> {
        match self {
            Self::ToolCall { card, .. } => card.job.as_deref(),
            _ => None,
        }
    }
}

/// What the core has of a conversation before the first row that is here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Older {
    #[default]
    None,
    More,
    Reading,
    /// They could not be read, and whoever wants them has to ask again.
    Failed,
}

#[derive(Default)]
pub(crate) struct Transcript {
    rows: IndexMap<String, Arc<Row>>,
    /// The items that have no row, and the row that each stands after: the core may name one of them as the last item that stays.
    unseen: HashMap<String, Option<String>>,
    board: Board,
    older: Older,
    /// What the core goes back from for the next rows: the first item that is here, or the place that its last answer named.
    cursor: Option<String>,
    /// Counts the times that the rows began anew. An answer to a question from before them has no place here.
    beginning: u64,
}

impl Transcript {
    pub fn older(&self) -> Older {
        self.older
    }

    /// Whoever asks for the rows before the first one gets what to ask the core for, unless there are none or somebody has asked already.
    pub fn ask_older(&mut self) -> Option<(Option<String>, u64)> {
        matches!(self.older, Older::More | Older::Failed).then(|| {
            self.older = Older::Reading;
            (self.cursor.clone(), self.beginning)
        })
    }

    /// Whether the rows are still those that `beginning` was asked for.
    fn is_asked(&self, beginning: u64) -> bool {
        self.older == Older::Reading && self.beginning == beginning
    }

    pub fn older_failed(&mut self, beginning: u64) -> bool {
        let asked = self.is_asked(beginning);
        if asked {
            self.older = Older::Failed;
        }
        asked
    }

    /// Puts a page of the core's record before the rows that are here.
    pub fn put_before(&mut self, page: &Json, beginning: u64, runs: Option<&Runs>, deliveries: &Deliveries, change: &mut ChangeSet) {
        if !self.is_asked(beginning) {
            return;
        }
        let mut rows = IndexMap::new();
        let mut unseen = HashMap::new();
        for item in page["data"].as_array().into_iter().flatten() {
            let id = item["id"].as_str().unwrap_or_default();
            // A page that was asked for without a place ends with what is here.
            if self.rows.contains_key(id) || self.unseen.contains_key(id) {
                break;
            }
            match Row::read(item) {
                Some(row) => drop(rows.insert(row.id().to_owned(), Arc::new(row))),
                None => drop(unseen.insert(id.to_owned(), rows.last().map(|(id, _)| id.clone()))),
            }
        }
        if let Some((last, _)) = rows.last() {
            self.unseen.values_mut().filter(|after| after.is_none()).for_each(|after| *after = Some(last.clone()));
        }
        self.unseen.extend(unseen);
        self.cursor = page["nextCursor"].as_str().map(str::to_owned);
        self.older = if self.cursor.is_some() && page["hasOlder"] == true { Older::More } else { Older::None };
        change.reset = true;
        change.inserted.extend(rows.keys().cloned());
        let stored = rows.len();
        rows.extend(std::mem::take(&mut self.rows));
        self.rows = rows;
        change.updated.extend(self.settle_jobs(stored));
        change.updated.extend(self.follow_runs(runs));
        change.updated.extend(self.follow_deliveries(deliveries));
    }

    pub fn rows(&self) -> &IndexMap<String, Arc<Row>> {
        &self.rows
    }

    pub fn into_rows(self) -> IndexMap<String, Arc<Row>> {
        self.rows
    }

    pub fn snapshot(&mut self, params: &Json, runs: Option<&Runs>, deliveries: &Deliveries, change: &mut ChangeSet) {
        change.reset = true;
        let mut old = std::mem::take(&mut self.rows);
        let first = params["items"].get(0).and_then(|item| item["id"].as_str());
        let goes_on = params["hasOlder"] == true;
        // Where the core sends the end of the conversation alone, what was read of the part before it stays, if the two still meet.
        let meets = first.filter(|_| goes_on).and_then(|id| old.get_index_of(id).or_else(|| Some(old.get_index_of(self.unseen.get(id)?.as_ref()?)? + 1)));
        if let Some(at) = meets.filter(|at| *at > 0) {
            self.rows = old.drain(..at).collect();
            self.unseen.retain(|_, after| after.as_ref().is_none_or(|id| self.rows.contains_key(id)));
            if self.older == Older::Failed {
                self.older = Older::More;
            }
        } else {
            self.unseen.clear();
            self.beginning += 1;
            self.cursor = first.map(str::to_owned);
            self.older = if first.is_some() && goes_on { Older::More } else { Older::None };
        }
        let before = self.rows.len();
        for item in params["items"].as_array().into_iter().flatten() {
            match Row::read(item) {
                Some(row) => drop(self.rows.insert(row.id().to_owned(), Arc::new(row))),
                None => self.pass_over(item),
            }
        }
        self.board.read_agents(&params["state"]["agents"]);
        self.board.read_commands(&params["state"]["shellJobs"]);
        let mut told = self.settle_jobs(self.rows.len());
        told.extend(self.follow_runs(runs));
        told.extend(self.follow_deliveries(deliveries));
        change.updated.extend(told.into_iter().filter(|id| self.rows.get_index_of(id).is_some_and(|at| at < before)));
        for (id, row) in self.rows.iter_mut().skip(before) {
            match old.get(id) {
                None => change.inserted.push(id.clone()),
                Some(old) if old == row => *row = old.clone(),
                Some(_) => change.updated.push(id.clone()),
            }
        }
        change.removed.extend(old.keys().filter(|id| !self.rows.contains_key(*id)).cloned());
    }

    pub fn apply(&mut self, method: &str, p: &Json, runs: Option<&Runs>, deliveries: &Deliveries, change: &mut ChangeSet) {
        match method {
            "item/started" | "item/completed" => {
                let Some(row) = Row::read(&p["item"]) else { return self.pass_over(&p["item"]) };
                let (id, has_job) = (row.id().to_owned(), row.job().is_some());
                let mut row = Arc::new(row);
                row.follow_deliveries(deliveries);
                let old = self.rows.insert(id.clone(), row);
                let told = if has_job { self.settle_jobs(0) } else { self.follow_runs(runs) };
                match old {
                    None => change.inserted.push(id.clone()),
                    Some(old) if old == self.rows[&id] => {
                        self.rows.insert(id.clone(), old);
                    }
                    Some(_) => change.updated.push(id.clone()),
                }
                change.updated.extend(told.into_iter().filter(|other| *other != id));
            }
            "thread/agents/updated" => {
                if self.board.read_agents(&p["value"]) {
                    change.updated.extend(self.settle_jobs(0));
                }
            }
            "thread/shellJobs/updated" => {
                if self.board.read_commands(&p["value"]) {
                    change.updated.extend(self.settle_jobs(0));
                }
            }
            "thread/historyReset" => {
                let place = |id: &str| self.rows.get_index_of(id).or_else(|| self.rows.get_index_of(self.unseen.get(id)?.as_ref()?));
                let keep = p["fromItemId"].as_str().and_then(place).map_or(0, |i| i + 1);
                change.removed.extend(self.rows.drain(keep..).map(|(id, _)| id));
            }
            "item/agentMessage/delta" | "item/reasoning/textDelta" | "item/reasoning/summaryTextDelta" => {
                let (Some(id), Some(delta)) = (p["itemId"].as_str(), p["delta"].as_str().filter(|s| !s.is_empty())) else { return };
                let Some(row) = self.rows.get_mut(id) else { return };
                match (method, Arc::make_mut(row)) {
                    ("item/agentMessage/delta", Row::AgentMessage { text, .. }) => text.push_str(delta),
                    ("item/reasoning/textDelta", Row::Reasoning { content: parts, .. })
                    | ("item/reasoning/summaryTextDelta", Row::Reasoning { summary: parts, .. }) => {
                        let index = p["index"].as_u64().map_or_else(|| parts.len().saturating_sub(1), |i| i as usize);
                        if index == parts.len() {
                            parts.push(String::new());
                        }
                        let Some(part) = parts.get_mut(index) else { return };
                        part.push_str(delta);
                    }
                    _ => return,
                }
                change.updated.push(id.into());
            }
            _ => {}
        }
    }

    /// Notes where an item stands that has no row.
    fn pass_over(&mut self, item: &Json) {
        let Some(id) = item["id"].as_str().filter(|id| !self.rows.contains_key(*id)) else { return };
        let after = self.rows.last().map(|(id, _)| id.clone());
        self.unseen.entry(id.to_owned()).or_insert(after);
    }

    /// Gives every card about a run how that stands, and names the rows it changed.
    pub fn follow_runs(&mut self, runs: Option<&Runs>) -> Vec<String> {
        let Some(runs) = runs else { return Vec::new() };
        let mut changed = Vec::new();
        for (id, row) in &mut self.rows {
            let Some(held) = card_of(row).and_then(|card| card.run.as_deref()) else { continue };
            let Some(run) = runs.get(&held.id) else { continue };
            let mut next = held.clone();
            if next.follow(run)
                && let Row::ToolCall { card, .. } = Arc::make_mut(row)
            {
                card.run = Some(Box::new(next));
                changed.push(id.clone());
            }
        }
        changed
    }

    /// Gives every card of files that were sent what is known of them now, and names the rows it changed.
    pub fn follow_deliveries(&mut self, deliveries: &Deliveries) -> Vec<String> {
        self.rows.iter_mut().filter_map(|(id, row)| row.follow_deliveries(deliveries).then(|| id.clone())).collect()
    }

    /// Gives every card of work beside the turn what the others and the thread's state know of it, and names the rows it changed.
    /// `stored`: how many of the first rows are as the core stored them. What the state does not list of those ended with an earlier core.
    fn settle_jobs(&mut self, stored: usize) -> Vec<String> {
        let (mut begun, mut reported) = (HashMap::new(), HashMap::new());
        let (mut lives, mut places) = (Lives::default(), HashMap::new());
        for (id, card) in self.rows.iter().filter_map(|(id, row)| Some((id, card_of(row)?))) {
            let Some(job) = &card.job else { continue };
            if let Some(place) = lives.follow(job, &self.board) {
                places.insert(id.clone(), place);
            }
            if !job.id.is_empty() {
                if job.report { &mut reported } else { &mut begun }.insert(job.id.clone(), (Job::clone(job), card.summary_text.clone()));
            }
        }
        lives.finish(&self.board);
        let mut changed = Vec::new();
        for (at, (id, row)) in self.rows.iter_mut().enumerate() {
            let Some(card) = card_of(row).filter(|card| card.job.is_some()) else { continue };
            let mut card = card.clone();
            let Some(job) = &mut card.job else { continue };
            let (start, end, now) = (begun.get(&job.id), reported.get(&job.id), self.board.job(&job.id));
            for known in [start.map(|it| &it.0), end.map(|it| &it.0), now].into_iter().flatten() {
                job.learn(known);
            }
            // A report comes a little after the end that it tells of.
            job.ended = now.and_then(|now| now.ended).or(job.ended);
            // A call without an answer has no id yet, and is on its way.
            if at < stored && now.is_none() && !job.id.is_empty() {
                job.lose();
            }
            if let Some(agent) = &mut job.agent {
                if job.report
                    && let Some((Job { agent: Some(asked), .. }, _)) = start
                {
                    // The core names work that the lead gave no name.
                    agent.tag.clone_from(&asked.tag);
                }
                let same = places.get(id).and_then(|place| lives.agent(place));
                if let Some(same) = same {
                    agent.learn_name(same);
                }
                if agent.session.is_none() || job.guessed {
                    // Work that is listed without a session has none yet.
                    agent.session = same.filter(|_| now.is_none()).and_then(|same| same.session.clone());
                    job.guessed = agent.session.is_some();
                }
            } else if job.report && card.summary_text.is_empty() {
                let command = self.board.command(&job.id).or(start.map(|it| it.1.as_str()));
                card.summary_text = command.unwrap_or_default().to_owned();
            }
            if Some(&card) != card_of(row)
                && let Row::ToolCall { card: shown, .. } = Arc::make_mut(row)
            {
                **shown = card;
                changed.push(id.clone());
            }
        }
        changed
    }
}

fn card_of(row: &Row) -> Option<&ToolCard> {
    match row {
        Row::ToolCall { card, .. } => Some(card),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_names_the_file_that_it_reads_or_changes() {
        let file = |tool: &str, input: Json| ToolFile::read(tool, &input).map(|file| (file.path, file.line));
        assert_eq!(file("read", json!({ "path": "src/a.rs", "offset": 10, "limit": 20 })), Some(("src/a.rs".into(), Some(10))));
        assert_eq!(file("edit", json!({ "file_path": "/w/설계 문서.md", "old_string": "" })), Some(("/w/설계 문서.md".into(), None)));
        assert_eq!(file("office", json!({ "action": "author", "path": "report.docx", "script": "" })), Some(("report.docx".into(), None)));
        assert_eq!(file("read", json!({ "path": ["a", "b"] })), None, "several");
        assert_eq!(file("grep", json!({ "pattern": "x", "path": "src" })), None, "a folder to look in");
        assert_eq!(file("shell", json!({ "command": "ls" })), None);
    }
}
