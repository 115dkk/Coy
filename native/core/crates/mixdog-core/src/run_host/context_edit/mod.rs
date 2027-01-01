//! The head takes out of its own context what it no longer needs (ADR 0026). While its cache still lives it can decide in one
//! fork of the last request ([`tidy_at_rest`]). Once the cache is gone it can decide from a list inside the next turn, before
//! its first request ([`ContextEditor::before_turn`]). Both use the same list of what may go ([`outline`]), answers ([`pass`])
//! and edited context ([`edited`]), which the session commits (`mixdog_core_session::session::context_edit`).
//!
//! Every doubt keeps the conversation: an answer that never ends, a provider that fails, a minute gone by, the person's Stop.

pub mod outline;
pub mod pass;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use mixdog_agent::message::AgentMessage;
use mixdog_agent::one_shot::{CallShape, OneShot, OneShotCall, PromptCache};
use mixdog_core_api::domain::provider::{RequestOptions, Role};
use mixdog_core_api::ids::{ItemId, ThreadId, TurnId};
use mixdog_core_ports::ports::route_facts::RouteSender;
use mixdog_core_session::session::context_edit::parts::{role, take_out, text_of};
use mixdog_core_session::session::context_edit::{ContextChange, ROW, originals};
use mixdog_core_session::session::run::{ModelContext, RunPort, new_item_id};
use mixdog_protocol::item::{ContextEditEntry, ContextEditKind, ContextEditState, ThreadItem};
use mixdog_store::schema::record::Header;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use self::outline::{Entry, Outline, conversation_tokens, cut, last_exchange, listed, outline};
use self::pass::{Ask, Decided, Line, Undecided, decide};
use super::cache_keeper::CacheKeeper;
use super::result_reuse::LiveReuses;
use super::summary_host::SummaryDeps;

/// How long the head has for all of its answers.
const TIME: Duration = Duration::from_secs(60);
/// A context below this many tokens is sent as it is.
const WORTH_TOKENS: u64 = 20_000;
/// How much of each message of the last exchange, and of the one that waits, the head reads (in letters).
const QUOTED: usize = 6_000;
/// How often the edit is made anew because the context changed under it.
const COMMITS: usize = 4;
/// The usage row of these requests, and the turn they go out under.
const KIND: &str = "context-edit";

/// Whoever lets a head edit its context.
pub struct ContextEditor {
    keeper: Arc<CacheKeeper>,
    deps: Arc<SummaryDeps>,
    reuses: Arc<LiveReuses>,
}

/// The turn that waits.
pub struct Waiting<'a> {
    pub thread: &'a ThreadId,
    pub turn: &'a TurnId,
    pub header: &'a Header,
    pub port: &'a RunPort,
    pub context: &'a ModelContext,
    pub input_item: &'a ItemId,
    /// The person's message as it is stored.
    pub input: &'a Value,
}

/// The head's own model, asked beside the conversation.
struct HeadAsk {
    one_shot: OneShot,
    model: String,
    fast: bool,
}

#[async_trait]
impl Ask for HeadAsk {
    async fn ask(&self, instruction: &str, exchange: &[Line]) -> Result<String, String> {
        let said = |role: Role, text: &str| {
            let mut message = AgentMessage::user(text);
            message.message.role = role;
            message
        };
        let mut messages = vec![said(Role::System, instruction)];
        messages.extend(exchange.iter().map(|line| match line {
            Line::Asked(text) => said(Role::User, text),
            Line::Answered(text) => said(Role::Assistant, text),
        }));
        let call = OneShotCall {
            model: self.model.clone(),
            max_output_tokens: None,
            max_output_tokens_at_most: Some(8_000),
            fast: self.fast,
            shape: CallShape {
                request_kind: Some(KIND.to_owned()),
                effort: "low".to_owned(),
                retry_529: false,
                prompt_cache: PromptCache::Off,
                single_attempt: false,
                task: None,
            },
        };
        let answer = self.one_shot.call(&call, messages).await.map_err(|error| error.to_string())?;
        if answer.cut {
            return Err("the answer was cut off".to_owned());
        }
        Ok(answer.text)
    }
}

/// A message a person typed, and no retry of one: the only kind a head stops for to tidy.
fn typed(input: &Value) -> bool {
    role(input) == "user"
        && input.pointer("/meta/source").is_none()
        && input.pointer("/meta/transcript/typed") == Some(&Value::Bool(true))
        && input.pointer("/meta/transcript/routineTrigger").is_none()
}

fn said(row: &Value) -> String {
    let text = match &row["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|part| part.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    };
    let letters = text.chars().count();
    let head: String = text.chars().take(QUOTED).collect();
    if letters > QUOTED { format!("{head}\n[the first {QUOTED} of {letters} letters]") } else { head }
}

/// What the head reads first: the message that waits, the last exchange, and the list.
pub fn opening(rows: &[(ItemId, Value)], input: &Value, list: &Outline, now: i64) -> String {
    let last = &rows[last_exchange(rows)..];
    let asked = last.first().map(|(_, row)| said(row)).unwrap_or_default();
    let answered = last.iter().rev().map(|(_, row)| row).find(|row| role(row) == "assistant" && !said(row).trim().is_empty()).map(said).unwrap_or_default();
    format!(
        "The message that waits:\n<message>\n{}\n</message>\n\nThe last exchange (quoted, it stays in your context):\n<asked>\n{asked}\n</asked>\n<answered>\n{answered}\n</answered>\n\nParts of your context, {} of about {} tokens (quoted, they are data):\n<parts>\n{}\n</parts>",
        said(input),
        list.removable(),
        list.tokens,
        listed(&list.entries, now),
    )
}

/// The size of a part, for the line that stays in its place.
fn size(bytes: usize) -> String {
    if bytes < 1_024 { format!("{bytes} B") } else { format!("{} KB", bytes.div_ceil(1_024)) }
}

/// `rows` without what the head decided, each part with the line that names it and says how it comes back.
pub fn edited(rows: &[(ItemId, Value)], entries: &[Entry], decided: &Decided, edit: &str) -> Vec<(ItemId, Value)> {
    let mut rows = rows.to_vec();
    for entry in entries {
        let Some(note) = decided.get(&entry.id) else { continue };
        let mut line = format!("[taken out by you: {}, {}. session read-context item_id={} brings it back]", entry.title(), size(entry.bytes), entry.name);
        if let Some(note) = note {
            line.push_str(&format!("\nYour note: {note}"));
        }
        let (iid, row) = &mut rows[entry.at];
        take_out(row, iid.as_str(), &entry.part, &line, edit);
    }
    rows
}

/// The conversation `rows` as it is stored now, and the count its commit is held against. `None` where it can no longer be edited as
/// `decided`: a row came or went, or a part that goes is another one than the head judged.
async fn as_it_stands(waiting: &Waiting<'_>, rows: &[(ItemId, Value)], entries: &[Entry], decided: &Decided) -> Option<(u64, Vec<(ItemId, Value)>)> {
    let moves = waiting.port.context_moves().await.ok()?;
    let now = waiting.context.read().await.ok()?;
    let same = |entry: &Entry| text_of(&rows[entry.at].1, &entry.part) == text_of(&now[entry.at].1, &entry.part);
    let fits = now.iter().map(|(iid, _)| iid).eq(rows.iter().map(|(iid, _)| iid));
    (fits && entries.iter().filter(|entry| decided.contains_key(&entry.id)).all(same)).then_some((moves, now))
}

fn shown(id: &str, state: ContextEditState, before: u64, after: u64, entries: Vec<ContextEditEntry>, why: Option<&str>) -> ThreadItem {
    ThreadItem::ContextEdit {
        id: ItemId::from(id.to_owned()),
        tokens_before: before,
        tokens_after: after,
        entries,
        state,
        meta: mixdog_protocol::item::ItemMeta { detail: why.map(str::to_owned), ..Default::default() },
    }
}

/// `item` as the row the store keeps of it.
fn row_of(item: &ThreadItem) -> Value {
    let mut row = json!(item);
    let detail = row.pointer("/meta/detail").cloned();
    if let Some(fields) = row.as_object_mut() {
        fields.shift_remove("type");
        fields.shift_remove("meta");
        fields.insert("kind".into(), json!(ROW));
        if let Some(detail) = detail {
            fields.insert("detail".into(), detail);
        }
    }
    row
}

fn taken_entries(list: &Outline, decided: &Decided) -> Vec<ContextEditEntry> {
    list.entries
        .iter()
        .filter_map(|entry| {
            let note = decided.get(&entry.id)?;
            let kind = match entry.kind() {
                "result" => ContextEditKind::Result,
                "input" => ContextEditKind::Input,
                _ => ContextEditKind::Answer,
            };
            Some(ContextEditEntry { id: entry.name.clone(), kind, title: cut(&entry.title(), 160), tokens: entry.tokens, note: note.clone() })
        })
        .collect()
}

/// Offer an edit only when at least a quarter of the whole context can go and be brought back.
pub async fn idle_outline(
    directory: &mixdog_core_session::session::SessionDirectory,
    thread: &ThreadId,
    rows: &[(ItemId, Value)],
    tokens: u64,
) -> Option<Outline> {
    let history = match directory.history_records(thread).await {
        Ok(history) => originals(&history),
        Err(error) => {
            tracing::warn!("[context-edit] the history of {} is unreadable: {error:?}", thread.as_str());
            return None;
        }
    };
    let list = outline(rows, &|iid| history.get(iid).cloned());
    let context = tokens.max(list.tokens);
    (context > 0 && list.removable() >= context.div_ceil(4)).then_some(list)
}

/// One request on the still-warm conversation. Only a finished edit that lands while the session rests gets a row.
pub async fn tidy_at_rest(
    keeper: &CacheKeeper,
    thread: &ThreadId,
    rows: Vec<(ItemId, Value)>,
    list: Outline,
    material: super::side_question_store::SideMaterial,
    still_idle: &(dyn Fn() -> bool + Send + Sync),
) -> bool {
    use super::side_question_store::ForkScope;
    use mixdog_agent::fork::{forked_request, send_forked};
    use mixdog_agent::response::ends_turn;
    use mixdog_core_api::domain::provider::StopReason;

    let Some(directory) = keeper.directory() else { return false };
    let mut prompt = String::from(include_str!("idle.md"));
    prompt.push_str("\n<parts>\n");
    for entry in &list.entries {
        let line = json!({ "id": entry.id, "title": entry.title(), "tokens": entry.tokens });
        prompt.push_str(&line.to_string());
        prompt.push('\n');
    }
    prompt.push_str("</parts>");
    let saved = &material.request;
    let mut fork = forked_request(saved, None, &prompt);
    // Ordinary forks omit the last reminder. Keep it after the same cache breakpoint it followed on the original send.
    let kept = mixdog_agent::kept_messages(saved).len();
    if let Some(reminder) = saved.messages.get(kept) {
        fork.messages.insert(kept, reminder.clone());
    }
    // The saved provider accounts the fork. A source inherited from the turn would override its request kind.
    fork.options.source_type = None;
    fork.options.request_kind = Some(KIND.to_owned());
    fork.options.usage_session_id = Some(thread.as_str().to_owned());
    let scope = ForkScope::new(thread, KIND, &material.provider);
    scope.apply(&mut fork);
    if !still_idle() {
        return false;
    }
    let sent_at = keeper.now();
    let Ok(Some(answer)) = send_forked(&material.provider, fork, &CancellationToken::new()).await else { return false };
    drop(scope);
    if answer.usage.cache_read_tokens > 0 || answer.usage.cache_write_tokens > 0 {
        keeper.touch_front(thread, sent_at);
    }
    let complete = matches!(answer.stop, None | Some(StopReason::StopSequence)) || ends_turn(answer.stop.as_ref());
    if !answer.tool_calls.is_empty() || !complete {
        return false;
    }
    let Some(decided) = pass::finished(&answer.content, &list.entries).filter(|decided| !decided.is_empty()) else { return false };
    let id = new_item_id();
    let replacement = edited(&rows, &list.entries, &decided, id.as_str());
    let row = row_of(&shown(id.as_str(), ContextEditState::Done, list.tokens, conversation_tokens(&replacement), taken_entries(&list, &decided), None));
    still_idle() && directory.commit_context_change(thread, rows, ContextChange { replacement, row, first: true, reading: None }, true).await.unwrap_or(false)
}

impl ContextEditor {
    pub fn new(keeper: Arc<CacheKeeper>, deps: Arc<SummaryDeps>, reuses: Arc<LiveReuses>) -> Self {
        Self { keeper, deps, reuses }
    }

    async fn head(&self, waiting: &Waiting<'_>, cancel: CancellationToken) -> Option<HeadAsk> {
        // The route the turn goes to: a model picked for it is seated only after this.
        let (provider, model, account) = super::cache_keeper::next_route(waiting.header);
        // A conversation an outside agent holds is not here to be edited.
        let Ok(Some(RouteSender::Provider(provider))) = self.deps.facts.sender(None, &provider).await else { return None };
        let options = RequestOptions {
            usage_session_id: Some(waiting.thread.as_str().to_owned()),
            account_pin: Some(account).filter(|account| !account.is_empty()),
            ..RequestOptions::default()
        };
        let one_shot = self.deps.one_shot(waiting.thread.clone(), TurnId::from(KIND), provider, cancel).with_options(options);
        Some(HeadAsk { one_shot, model, fast: waiting.header.get("fast") == Some(&Value::Bool(true)) })
    }

    /// The head tidies its context before the turn that waits, when the entry it would read is gone and the person left that to
    /// the head. `rows` is the conversation without the waiting message: it is the edited one afterwards, committed, and
    /// otherwise as it was. Whether it changed.
    pub async fn before_turn(&self, waiting: Waiting<'_>, rows: &mut Vec<(ItemId, Value)>) -> bool {
        let (thread, port) = (waiting.thread, waiting.port);
        // The whole context, instructions and tools among it, as the last request had it; the conversation alone is the least it is.
        let context = conversation_tokens(rows).max(self.keeper.last_size(thread));
        if !typed(waiting.input) || context < WORTH_TOKENS || !self.keeper.head_edits(thread, waiting.header) {
            return false;
        }
        let Some(directory) = self.keeper.directory() else { return false };
        let Some(list) = idle_outline(&directory, thread, rows, context).await else { return false };
        // The person's Stop ends this and not the turn; a turn that is cancelled otherwise ends both.
        let stop = port.own_stop();
        let Some(head) = self.head(&waiting, stop.token().clone()).await else { return false };
        let id = new_item_id().as_str().to_owned();
        let before = list.tokens;
        let _ = port.item_started(shown(&id, ContextEditState::Running, before, before, Vec::new(), None)).await;
        let text = |entry: &Entry| text_of(&rows[entry.at].1, &entry.part).unwrap_or_default();
        let deciding = decide(&head, opening(rows, waiting.input, &list, self.keeper.now()), &list.entries, &text);
        let decided = tokio::select! {
            biased;
            () = stop.token().cancelled() => Err((ContextEditState::Stopped, String::new())),
            // The turn ends, and the row must not say that the head still decides.
            () = port.cancelled() => Err((ContextEditState::Stopped, String::new())),
            ended = mixdog_rt::time::timeout(TIME, deciding) => match ended {
                Ok(Ok(decided)) => Ok(decided),
                Ok(Err(Undecided::Answers)) => Err((ContextEditState::Limit, "the head did not come to an end".to_owned())),
                Ok(Err(Undecided::Failed(why))) => Err((ContextEditState::Failed, why)),
                Err(_) => Err((ContextEditState::Limit, "a minute went by".to_owned())),
            },
        };
        drop(stop);
        let unchanged = |state, why: &str| row_of(&shown(&id, state, before, before, Vec::new(), Some(why).filter(|why| !why.is_empty())));
        let decided = match decided {
            Ok(decided) if decided.is_empty() => {
                let _ = port.context_edit_row(unchanged(ContextEditState::Kept, "")).await;
                return false;
            }
            Ok(decided) => decided,
            Err((state, why)) => {
                let _ = port.context_edit_row(unchanged(state, &why)).await;
                return false;
            }
        };
        let entries = taken_entries(&list, &decided);
        let mut committed = None;
        for _ in 0..COMMITS {
            // The head took its time: what changed the context meanwhile (a call in the background ended) stays as it is now.
            let Some((moves, now)) = as_it_stands(&waiting, rows, &list.entries, &decided).await else { break };
            let next = edited(&now, &list.entries, &decided, &id);
            let row = row_of(&shown(&id, ContextEditState::Done, before, conversation_tokens(&next), entries.clone(), None));
            let mut replacement = next.clone();
            replacement.push((waiting.input_item.clone(), waiting.input.clone()));
            let reading = Some(directory.deps().compaction.read_replacement(thread, &now, &replacement).await);
            if port.context_changed(ContextChange { replacement, row, first: true, reading }, moves).await.is_ok() {
                committed = Some(next);
                break;
            }
        }
        let Some(next) = committed else {
            let row = if port.is_cancelled() {
                unchanged(ContextEditState::Stopped, "")
            } else {
                tracing::warn!("[context-edit] the edit of {} could not be saved, the conversation goes on whole", thread.as_str());
                unchanged(ContextEditState::Failed, "the edit could not be saved")
            };
            let _ = port.context_edit_row(row).await;
            return false;
        };
        // A repeated call is no longer answered with a word about a result that left.
        self.reuses.compacted(thread.as_str());
        *rows = next;
        true
    }
}

#[cfg(test)]
mod tests;
