//! A row of a conversation as the app draws it. The words in it are the core's, in English, or the model's and the person's own;
//! what the app words itself comes as an enum or a number.

use coy_phone_core::Row;
use coy_phone_core::presentation::reading;
use coy_phone_core::presentation::{self, Notice, Remedy, SentCard, SessionChange, Standing, StoppedBy, ToolCard};
use mixdog_protocol::{AutoModeDecision, AutoModeVerdict, CompactionStatus, ItemStatus, TurnEndStatus};

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    /// Give this reference to thumbnail for a picture.
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RowItem {
    /// Stays the same for as long as the row is there.
    pub id: String,
    /// Epoch ms.
    pub at: Option<i64>,
    pub content: RowContent,
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum RowContent {
    /// A message of the person, or of who else writes into the session (`from`). `sent_as`: the names its senders gave it, those that
    /// `send` answers among them. `attached`: the files that came with it. `skills`: those that it called.
    Person { text: String, sent_as: Vec<String>, attached: Vec<Attachment>, can_go_back: bool, skills: Vec<String>, from: Option<Sender> },
    /// A part of the reply, as Markdown. It grows while the turn runs. `can_branch`: it is saved, so a new conversation can go on from
    /// it once its turn has ended.
    /// `linked`: what is shown of it once it is finished, with links on the files and pages that it names; null where that is `text`.
    Reply {
        text: String,
        #[uniffi(default = false)]
        can_branch: bool,
        #[uniffi(default = None)]
        linked: Option<String>,
    },
    /// The reply of an automation's run that has nothing to tell.
    NothingNew,
    /// What the model thought: a line of it, and all of it as Markdown.
    Thought { line: Option<String>, text: String, running: bool },
    /// A tool call, or several of one kind as one. `label` and `summary` say what it does (`summary_is_prose`: in words, else a path
    /// or a command), `outcome` what came of it in short, `body` its result.
    Tool {
        name: String,
        label: String,
        summary: String,
        summary_is_prose: bool,
        state: ToolState,
        outcome: Option<String>,
        body: Option<String>,
        /// Since when it runs (epoch ms).
        running_since: Option<i64>,
        /// Auto mode did not let it run.
        verdict: Option<Verdict>,
        /// The work was given to a sub-agent.
        agent: Option<Agent>,
    },
    /// Files that an agent has sent to a phone, or meant to. `here`: to this one, and the list of files says how each stands under its
    /// `transfer`. Of the files of another phone the core tells this one nothing more. `phone`: its name, when it is known.
    Sent { here: bool, phone: Option<String>, files: Vec<SentFile> },
    /// The end of a turn, and how long it worked.
    TurnEnd { ending: Ending, worked_ms: u64, tools: Option<u64>, changes: Option<crate::TurnChanges>, failure: Option<Failure> },
    /// The conversation before this was summed up to make room, from so many tokens to so many ("38.4k").
    Compacted {
        running: bool,
        failed: bool,
        #[uniffi(default = None)]
        before: Option<String>,
        #[uniffi(default = None)]
        after: Option<String>,
    },
    /// The person has emptied the context: the model knows nothing of what is before this.
    Cleared,
    /// The session goes on with another model.
    ModelChanged { model: String },
    /// The session began as a copy of another.
    Forked,
    /// What the core tells the person. `code` and `params` say it for an app that has words of its own for it.
    Notice { tone: NoticeTone, text: String, code: Option<String>, params: std::collections::HashMap<String, String> },
    /// Anything else, as one quiet line of facts.
    Line { facts: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SentFile {
    pub name: String,
    pub size: Option<i64>,
    /// The id of its transfer. None for one that was not sent, for the reason `kept`: the word of the core or of the tool for it.
    pub transfer: Option<String>,
    pub kept: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ToolState {
    Running,
    Done,
    /// The tool did its work, and the command it ran ended with an error code.
    Warned,
    Failed,
    /// Nobody can say: the core that ran it has ended.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Verdict {
    /// It stays blocked whatever the person says; else until the person asks for it.
    pub hard: bool,
    pub rule: Option<String>,
    pub reason: Option<String>,
    /// Why the judge gave no verdict, when it gave none.
    pub failure: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Agent {
    pub name: String,
    /// The name that this piece of work was given, when it was.
    pub tag: Option<String>,
    /// The agent's own session, which can be opened as any other.
    pub session: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Ending {
    Done,
    Stopped,
    Failed,
}

/// Why a turn failed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Failure {
    pub summary: String,
    /// What the person can do, when something is known.
    pub recovery: Option<String>,
    /// What the provider said, when it says more.
    pub details: Option<String>,
    /// A limit is used up, which is said with its provider and its time in place of `summary`.
    #[uniffi(default = None)]
    pub limit: Option<UsedUp>,
}

/// A limit at a provider that has nothing left until it starts anew.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UsedUp {
    /// The provider's name, when it is known.
    pub provider: Option<String>,
    /// When it starts anew (epoch ms), where the provider has said it.
    pub until: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NoticeTone {
    Info,
    Warning,
    Error,
}

/// The name of a provider as the person knows it, by its id.
pub(crate) type Names<'a> = &'a dyn Fn(&str) -> Option<String>;

fn short(tokens: u64) -> String {
    reading::short_tokens(i64::try_from(tokens).unwrap_or(i64::MAX))
}

fn filled(text: &str) -> Option<String> {
    Some(text.trim()).filter(|text| !text.is_empty()).map(str::to_owned)
}

/// Between two facts in a line that the core has written.
const WIRE: &str = " \u{b7} ";

/// The facts of a line that the core has written, by the rule of the desktop's `facts_of`: what stands in quotes is one of them, and a quote that
/// never ends keeps the rest together.
fn facts_of(line: &str) -> Vec<String> {
    let (mut facts, mut from) = (Vec::new(), 0);
    for (at, _) in line.match_indices(WIRE) {
        if line[from..at].matches('"').count().is_multiple_of(2) {
            facts.extend(filled(&line[from..at]));
            from = at + WIRE.len();
        }
    }
    facts.extend(filled(&line[from..]));
    facts
}

impl RowItem {
    /// `phone`: what the core knows this phone by.
    pub(crate) fn of(row: &Row, phone: &str, names: Names<'_>) -> Self {
        let content = row.sent().map_or_else(|| RowContent::of(row, names), |sent| RowContent::sent(sent, phone));
        Self { id: row.id().to_owned(), at: row.meta().at, content }
    }
}

/// Who wrote a message that is not the person's own.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Sender {
    Automation,
    /// An agent of another conversation. `title`: that conversation's, as it was then, where the message tells.
    Session {
        id: String,
        title: Option<String>,
    },
}

impl From<presentation::sender::Sender> for Sender {
    fn from(sender: presentation::sender::Sender) -> Self {
        match sender {
            presentation::sender::Sender::Automation => Self::Automation,
            presentation::sender::Sender::Session { id, title } => Self::Session { id, title },
        }
    }
}

impl RowContent {
    fn of(row: &Row, names: Names<'_>) -> Self {
        let running = row.meta().status == Some(ItemStatus::InProgress);
        match row {
            Row::UserMessage { text, details, sent_as, skills, .. } => Self::Person {
                skills: skills.clone(),
                can_go_back: presentation::rewind::point(row).is_some(),
                text: presentation::sender::words(text, details),
                from: presentation::sender::sender(details).map(Sender::from),
                sent_as: sent_as.clone(),
                attached: details
                    .attachments
                    .iter()
                    .map(|it| Attachment {
                        name: it.name.clone(),
                        mime: it.mime_type.clone(),
                        thumbnail: (it.kind == mixdog_protocol::AttachmentKind::Image).then(|| it.attachment_ref.clone()),
                    })
                    .collect(),
            },
            Row::AgentMessage { text, .. } if presentation::sender::says_nothing(text) => Self::NothingNew,
            Row::AgentMessage { text, position, .. } => {
                Self::Reply { text: text.clone(), linked: crate::files_seen::linked(text, running), can_branch: position.is_some() }
            }
            Row::Reasoning { .. } => Self::Thought { line: reading::reasoning_summary(row), text: reading::reasoning_text(row), running },
            Row::ToolCall { name, card, verdict, .. } => Self::tool(name, card, verdict.as_deref()),
            Row::TurnEnd { status, elapsed_ms, tool_count, checkpoint_id, changes, failure, .. } => Self::TurnEnd {
                ending: match status {
                    TurnEndStatus::Done => Ending::Done,
                    TurnEndStatus::Cancelled => Ending::Stopped,
                    TurnEndStatus::Failed => Ending::Failed,
                },
                worked_ms: *elapsed_ms,
                tools: *tool_count,
                changes: changes.as_ref().map(|files| coy_phone_core::TurnChanges::of(files, checkpoint_id.clone()).into()),
                failure: failure.as_deref().map(|failure| Failure::of(failure, names)),
            },
            Row::ContextCompaction { status, tokens_before, tokens_after, .. } => {
                let sizes = tokens_before.zip(*tokens_after).map(|(before, after)| (short(before), short(after)));
                let (before, after) = sizes.unzip();
                Self::Compacted { running, failed: *status == Some(CompactionStatus::Failed) || row.meta().status == Some(ItemStatus::Failed), before, after }
            }
            Row::ContextCleared { .. } => Self::Cleared,
            Row::ContextEdit { edit, .. } => Self::Line { facts: facts_of(&edit.line()) },
            Row::StatusRow { change: Some(SessionChange::Model(model)), .. } => Self::ModelChanged { model: model.clone() },
            Row::StatusRow { change: Some(SessionChange::Inherited), .. } => Self::Forked,
            Row::Notice { notice, .. } => Self::notice(notice),
            Row::StatusRow { kind, .. } => {
                let facts: Vec<String> = [&row.meta().label, &row.meta().detail].into_iter().flatten().flat_map(|text| facts_of(text)).collect();
                Self::Line { facts: if facts.is_empty() { vec![kind.clone()] } else { facts } }
            }
            // What somebody wrote there is theirs, with every dot in it.
            Row::RoomRow { text, .. } => Self::Line { facts: vec![text.clone()] },
        }
    }

    fn tool(name: &str, card: &ToolCard, verdict: Option<&AutoModeVerdict>) -> Self {
        let agent = card.job.as_ref().and_then(|job| job.agent.as_ref());
        Self::Tool {
            name: name.to_owned(),
            label: card.label_text.clone(),
            // A call that conducts an agent is about that agent.
            summary: Some(&card.summary_text).filter(|text| !text.is_empty()).or(card.agent_tag.as_ref()).cloned().unwrap_or_default(),
            summary_is_prose: card.summary_is_prose,
            state: match reading::tool_state(card) {
                reading::ToolState::Running => ToolState::Running,
                reading::ToolState::Done => ToolState::Done,
                reading::ToolState::Warned => ToolState::Warned,
                reading::ToolState::Failed => ToolState::Failed,
                reading::ToolState::Unknown => ToolState::Unknown,
            },
            outcome: reading::tool_outcome(card).map(str::to_owned),
            body: reading::tool_has_body(card).then(|| card.displayed_result_body_text.clone()),
            running_since: card.running_since,
            verdict: verdict.map(|verdict| Verdict {
                hard: verdict.decision == AutoModeDecision::HardDeny,
                rule: verdict.rule.clone(),
                reason: verdict.reason.clone(),
                failure: verdict.failure.clone(),
            }),
            agent: agent.map(|agent| Agent { name: agent.name.clone(), tag: filled(&agent.tag), session: agent.session.clone() }),
        }
    }

    fn sent(card: &SentCard, phone: &str) -> Self {
        let file = |file: &presentation::SentFile| SentFile {
            name: file.name.clone(),
            size: file.size().and_then(|size| i64::try_from(size).ok()),
            transfer: file.transfer().map(str::to_owned),
            // That it was kept back does not change with the time. The rest is said by the list of files.
            kept: if let Standing::NotSent(why) = card.standing(file, 0) { Some(why.to_owned()) } else { None },
        };
        Self::Sent { here: card.phone == phone, phone: card.name().and_then(filled), files: card.files.iter().map(file).collect() }
    }

    fn notice(notice: &Notice) -> Self {
        let tone = match notice.tone {
            presentation::Tone::Info => NoticeTone::Info,
            presentation::Tone::Warning => NoticeTone::Warning,
            presentation::Tone::Error => NoticeTone::Error,
        };
        let params = notice.params.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
        Self::Notice { tone, text: notice.text.clone(), code: notice.code.clone(), params }
    }
}

impl Failure {
    /// The template for what the person can do is filled in here, in English as the rest.
    fn of(failure: &presentation::Failure, names: Names<'_>) -> Self {
        let said = failure.over_ways();
        let recovery = said.params.iter().fold(said.recovery, |text, (name, value)| text.replace(&format!("{{{{{name}}}}}"), value));
        // The other stops of an account, as one without credits, are no limit that starts anew.
        let limit = match failure.stop.as_deref().map(|stop| &stop.by) {
            Some(StoppedBy::Limit(spent)) if failure.remedy == Some(Remedy::Usage) => Some(UsedUp { provider: names(&spent.provider), until: spent.until }),
            _ => None,
        };
        Self { summary: said.summary, recovery: filled(&recovery), details: filled(&said.details), limit }
    }
}
