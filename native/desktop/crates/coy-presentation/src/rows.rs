use std::sync::Arc;

use indexmap::IndexMap;
use mixdog_app_server_client::Json;
use mixdog_protocol::{CompactionStatus, ItemMeta, ItemStatus, MaybeBlob, RoomLine, ThreadItem, TurnEndChanges, TurnEndStatus, UserRowDetails};
use mixdog_view_model::card_model::{card_input::CardOptions, derive_tool_card_model};
use mixdog_view_model::tool_primitives::display_tool_path;
use serde::Deserialize;
use serde_json::json;

use crate::ChangeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoVerdict {
    pub rule: String,
    pub decision: String,
    pub reason: String,
    pub judge_failure: Option<String>,
}

/// Display fields shared by ordinary and aggregate cards.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCard {
    pub label_text: String,
    pub summary_text: String,
    pub header_failure_text: String,
    pub detail_line: String,
    pub displayed_result_body_text: String,
    pub terminal_status: String,
    pub pending: bool,
    pub aggregate: bool,
    /// Only a pending card can advance between feed updates.
    #[serde(skip)]
    pub running_since: Option<i64>,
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

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    UserMessage {
        meta: RowMeta,
        text: String,
        details: Box<UserRowDetails>,
    },
    AgentMessage {
        meta: RowMeta,
        text: String,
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
    },
    SubAgentActivity {
        meta: RowMeta,
        agent: String,
        thread_id: Option<String>,
    },
    ToolCall {
        meta: RowMeta,
        name: String,
        card: Box<ToolCard>,
        /// Always `None`: the core does not yet send a structured verdict (ADR 0017, decision 6).
        verdict: Option<AutoVerdict>,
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
    },
    StatusRow {
        meta: RowMeta,
        kind: String,
        change: Option<SessionChange>,
    },
    RoomRow {
        meta: RowMeta,
        room: Box<RoomLine>,
        text: String,
    },
    AgentJob {
        meta: RowMeta,
        tag: Option<String>,
        task_id: Option<String>,
    },
}

fn inline(text: MaybeBlob<String>) -> Option<String> {
    match text {
        MaybeBlob::Inline(text) => Some(text),
        MaybeBlob::Blob(_) => None,
    }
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
            | Self::SubAgentActivity { meta, .. }
            | Self::ToolCall { meta, .. }
            | Self::TurnEnd { meta, .. }
            | Self::StatusRow { meta, .. }
            | Self::RoomRow { meta, .. }
            | Self::AgentJob { meta, .. } => meta,
        }
    }

    pub fn id(&self) -> &str {
        &self.meta().id
    }

    fn decode(value: &Json) -> Option<Self> {
        let item = ThreadItem::deserialize(value).ok()?;
        let id = item.id().to_string();
        let common =
            |meta: ItemMeta| RowMeta { id, turn_id: meta.turn_id.map(|id| id.0), status: meta.status, label: meta.label, detail: meta.detail, at: meta.at };
        Some(match item {
            ThreadItem::UserMessage { meta, display_text, details, .. } => Self::UserMessage { meta: common(meta), text: display_text.into(), details },
            ThreadItem::AgentMessage { meta, text, .. } => Self::AgentMessage { meta: common(meta), text: inline(text).unwrap_or_default() },
            ThreadItem::Reasoning { meta, summary, content, .. } => Self::Reasoning { meta: common(meta), summary, content },
            ThreadItem::ContextCompaction { meta, summary, status, .. } => {
                Self::ContextCompaction { meta: common(meta), summary: summary.and_then(inline), status }
            }
            ThreadItem::SubAgentActivity { meta, agent, thread_id, .. } => {
                Self::SubAgentActivity { meta: common(meta), agent, thread_id: thread_id.map(|id| id.0) }
            }
            ThreadItem::ToolCall { meta, name, input, output, run, .. } => {
                let mut fields = json!(run);
                fields["name"] = json!(name);
                let edited = edited_file(&name, &input);
                fields["args"] = input;
                if run.result.is_none()
                    && let Some(MaybeBlob::Inline(output)) = output
                {
                    fields["result"] = output.into();
                }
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
                if let Some(file) = edited {
                    card.summary_text = file;
                }
                if card.pending {
                    card.running_since = run.started_at.filter(|start| *start > 0);
                } else if card.aggregate {
                    card.detail_line = mixdog_view_model::card_model::prefix_elapsed(&card.detail_line, model["elapsed"].as_str().unwrap_or_default());
                }
                Self::ToolCall { meta: common(meta), name, card, verdict: None }
            }
            ThreadItem::TurnEnd { meta, status, elapsed_ms, checkpoint_id, changes, .. } => {
                let tool_count = meta.ext.get("toolCount").and_then(Json::as_u64);
                Self::TurnEnd { meta: common(meta), status, elapsed_ms, checkpoint_id, changes, tool_count }
            }
            ThreadItem::StatusRow { meta, kind, .. } => {
                let change = SessionChange::read(&meta);
                Self::StatusRow { meta: common(meta), kind, change }
            }
            ThreadItem::RoomRow { meta, room, text, .. } => Self::RoomRow { meta: common(meta), room, text: inline(text).unwrap_or_default() },
            ThreadItem::AgentJob { meta, tag, task_id, .. } => Self::AgentJob { meta: common(meta), tag, task_id },
        })
    }
}

#[derive(Default)]
pub(crate) struct Transcript(pub IndexMap<String, Arc<Row>>);

impl Transcript {
    pub fn snapshot(&mut self, params: &Json, change: &mut ChangeSet) {
        change.reset = true;
        let mut next = IndexMap::new();
        for row in params["items"].as_array().into_iter().flatten().filter_map(Row::decode) {
            next.insert(row.id().to_owned(), Arc::new(row));
        }
        for (id, row) in &mut next {
            match self.0.get(id) {
                None => change.inserted.push(id.clone()),
                Some(old) if old == row => *row = old.clone(),
                Some(_) => change.updated.push(id.clone()),
            }
        }
        change.removed.extend(self.0.keys().filter(|id| !next.contains_key(*id)).cloned());
        self.0 = next;
    }

    pub fn apply(&mut self, method: &str, p: &Json, change: &mut ChangeSet) {
        match method {
            "item/started" | "item/completed" => {
                let Some(row) = Row::decode(&p["item"]) else { return };
                let id = row.id().to_owned();
                if self.0.get(&id).is_some_and(|old| **old == row) {
                    return;
                }
                if self.0.insert(id.clone(), Arc::new(row)).is_some() {
                    change.updated.push(id);
                } else {
                    change.inserted.push(id);
                }
            }
            "thread/historyReset" => {
                let keep = p["fromItemId"].as_str().and_then(|id| self.0.get_index_of(id)).map_or(0, |i| i + 1);
                change.removed.extend(self.0.drain(keep..).map(|(id, _)| id));
            }
            "item/agentMessage/delta" | "item/reasoning/textDelta" | "item/reasoning/summaryTextDelta" => {
                let (Some(id), Some(delta)) = (p["itemId"].as_str(), p["delta"].as_str().filter(|s| !s.is_empty())) else { return };
                let Some(row) = self.0.get_mut(id) else { return };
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
}
