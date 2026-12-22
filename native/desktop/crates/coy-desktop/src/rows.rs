//! What each transcript row shows, decided without a window: its shape, its words and the room above it.

use coy_i18n::{Arg, Strings};
use coy_presentation::{Row, ToolCard};
use mixdog_protocol::{CompactionStatus, ItemStatus, TurnEndStatus};

use crate::strings::elapsed;

/// How a row is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// The prompt, as a bubble at the right of the reading column.
    User,
    /// A reply part, as Markdown.
    Agent,
    /// Reasoning, collapsed to its summary until opened.
    Reasoning,
    /// A tool call, as a card from the presentation model's tool card.
    Tool,
    /// A context compaction, as a divider.
    Compaction,
    /// The end of a turn: its status and how long it ran.
    TurnEnd,
    /// Sub-agent activity, status, room and job rows: one quiet line.
    Line,
}

pub fn shape(row: &Row) -> Shape {
    match row {
        Row::UserMessage { .. } => Shape::User,
        Row::AgentMessage { .. } => Shape::Agent,
        Row::Reasoning { .. } => Shape::Reasoning,
        Row::ToolCall { .. } => Shape::Tool,
        Row::ContextCompaction { .. } => Shape::Compaction,
        Row::TurnEnd { .. } => Shape::TurnEnd,
        Row::SubAgentActivity { .. } | Row::StatusRow { .. } | Row::RoomRow { .. } | Row::AgentJob { .. } => Shape::Line,
    }
}

/// The room above a row (12-transcript.css): the first row opens under the pane's top inset; a prompt leaves 36px under
/// its bubble; a turn's end leads in 16px and the next turn opens 20px under it; parts of one answer step 8px.
pub fn gap_before(previous: Option<Shape>, this: Shape) -> f32 {
    match (previous, this) {
        (None, _) => 24.0,
        (Some(Shape::User), _) => 36.0,
        (Some(Shape::TurnEnd), _) => 20.0,
        (_, Shape::TurnEnd) => 16.0,
        (_, Shape::Compaction) | (Some(Shape::Compaction), _) => 24.0,
        _ => 8.0,
    }
}

/// Reasoning starts collapsed; so does a tool card's result.
pub fn starts_open(_row: &Row) -> bool {
    false
}

/// The reasoning row's title: "Thinking" while it streams, "Thought" once done.
pub fn reasoning_title(strings: &Strings, row: &Row) -> String {
    let streaming = matches!(row.meta().status, Some(ItemStatus::InProgress));
    strings.t(if streaming { "Thinking" } else { "Thought" }).into_owned()
}

/// The line a collapsed reasoning row shows: its latest summary part, else the start of its text, without Markdown
/// emphasis marks.
pub fn reasoning_summary(row: &Row) -> Option<String> {
    let Row::Reasoning { summary, content, .. } = row else { return None };
    let source = summary.iter().rev().find(|part| !part.trim().is_empty()).or_else(|| content.iter().find(|part| !part.trim().is_empty()))?;
    let line = source.lines().map(str::trim).find(|line| !line.is_empty())?;
    let plain: String = line.trim_matches(|c| c == '*' || c == '#' || c == '_').trim().to_owned();
    (!plain.is_empty()).then_some(plain)
}

/// The full reasoning text an opened row shows.
pub fn reasoning_text(row: &Row) -> String {
    let Row::Reasoning { summary, content, .. } = row else { return String::new() };
    let parts: Vec<&str> = if content.iter().any(|part| !part.trim().is_empty()) {
        content.iter().map(String::as_str).collect()
    } else {
        summary.iter().map(String::as_str).collect()
    };
    parts.join("\n\n")
}

/// A turn end's words: how long it worked, or that it was cancelled or failed.
pub fn turn_end_text(strings: &Strings, status: TurnEndStatus, elapsed_ms: u64) -> String {
    let time = elapsed(strings, elapsed_ms);
    match status {
        TurnEndStatus::Done if time.is_empty() => strings.t("Complete").into_owned(),
        TurnEndStatus::Done => strings.t_with("Worked for {{elapsed}}", &[("elapsed", Arg::Str(&time))]),
        TurnEndStatus::Cancelled if time.is_empty() => strings.t("Cancelled").into_owned(),
        TurnEndStatus::Cancelled => strings.t_with("Cancelled after {{elapsed}}", &[("elapsed", Arg::Str(&time))]),
        TurnEndStatus::Failed => strings.t("Failed").into_owned(),
    }
}

/// Whether a turn end reads as a stop (cancelled or failed), which Mixdog marks with a cross.
pub fn turn_end_stopped(status: TurnEndStatus) -> bool {
    !matches!(status, TurnEndStatus::Done)
}

/// A compaction divider's words: the core's own label when it sends one, else Mixdog's.
pub fn compaction_text(strings: &Strings, row: &Row) -> String {
    let Row::ContextCompaction { meta, status, .. } = row else { return String::new() };
    if let Some(label) = meta.label.as_deref().filter(|label| !label.trim().is_empty()) {
        return strings.t(label).into_owned();
    }
    let key = match (status, meta.status) {
        (_, Some(ItemStatus::InProgress)) | (None, None) => "Compacting conversation",
        (Some(CompactionStatus::Failed), _) | (_, Some(ItemStatus::Failed)) => "Failed",
        _ => "Conversation compacted",
    };
    strings.t(key).into_owned()
}

/// A one-line row's text: who and what, from the row's own fields.
pub fn line_text(row: &Row) -> String {
    let meta = row.meta();
    let words = |first: Option<&str>| {
        [first, meta.label.as_deref(), meta.detail.as_deref()]
            .into_iter()
            .flatten()
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    match row {
        Row::SubAgentActivity { agent, .. } => words(Some(agent)),
        Row::StatusRow { kind, .. } => {
            if meta.label.is_some() {
                words(None)
            } else {
                words(Some(kind))
            }
        }
        Row::RoomRow { text, .. } => text.lines().next().unwrap_or_default().to_owned(),
        Row::AgentJob { tag, task_id, .. } => words(tag.as_deref().or(task_id.as_deref())),
        _ => words(None),
    }
}

/// A tool card's state, for its status mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolState {
    Running,
    Done,
    Failed,
}

pub fn tool_state(card: &ToolCard) -> ToolState {
    let status = card.terminal_status.to_ascii_lowercase();
    if card.pending || status == "running" || status == "pending" || status.is_empty() && card.displayed_result_body_text.is_empty() {
        ToolState::Running
    } else if !card.header_failure_text.is_empty() || matches!(status.as_str(), "failed" | "error" | "denied" | "cancelled" | "interrupted" | "outcome-unknown")
    {
        ToolState::Failed
    } else {
        ToolState::Done
    }
}

/// The quiet outcome at the end of a tool card's header: its failure, else its detail line (an exit code, a count).
pub fn tool_outcome(card: &ToolCard) -> Option<&str> {
    [card.header_failure_text.as_str(), card.detail_line.as_str()].into_iter().map(str::trim).find(|text| !text.is_empty())
}

/// Whether a tool card has a result body to open.
pub fn tool_has_body(card: &ToolCard) -> bool {
    !card.displayed_result_body_text.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use coy_i18n::Locale;
    use coy_presentation::RowMeta;

    use super::*;

    fn meta(status: Option<ItemStatus>) -> RowMeta {
        RowMeta { id: "r".into(), turn_id: None, status, label: None, detail: None, at: None }
    }

    fn card(status: &str, pending: bool, failure: &str, body: &str) -> ToolCard {
        ToolCard {
            label_text: "Ran 1 command".into(),
            summary_text: "ls".into(),
            header_failure_text: failure.into(),
            detail_line: "Exit 0".into(),
            displayed_result_body_text: body.into(),
            terminal_status: status.into(),
            pending,
            aggregate: false,
            running_since: None,
        }
    }

    #[test]
    fn every_row_kind_has_its_shape() {
        let reasoning = Row::Reasoning { meta: meta(None), summary: vec![], content: vec![] };
        assert_eq!(shape(&reasoning), Shape::Reasoning);
        let turn = Row::TurnEnd { meta: meta(None), status: TurnEndStatus::Done, elapsed_ms: 0, checkpoint_id: None, changes: None };
        assert_eq!(shape(&turn), Shape::TurnEnd);
        let status = Row::StatusRow { meta: meta(None), kind: "model-switch".into() };
        assert_eq!(shape(&status), Shape::Line);
        let agent = Row::SubAgentActivity { meta: meta(None), agent: "worker".into(), thread_id: None };
        assert_eq!(shape(&agent), Shape::Line);
        assert_eq!(shape(&Row::AgentMessage { meta: meta(None), text: "hi".into() }), Shape::Agent);
        assert!(!starts_open(&reasoning));
    }

    #[test]
    fn the_rhythm_between_rows() {
        assert_eq!(gap_before(None, Shape::User), 24.0);
        assert_eq!(gap_before(Some(Shape::User), Shape::Agent), 36.0);
        assert_eq!(gap_before(Some(Shape::Agent), Shape::Tool), 8.0);
        assert_eq!(gap_before(Some(Shape::Tool), Shape::TurnEnd), 16.0);
        assert_eq!(gap_before(Some(Shape::TurnEnd), Shape::User), 20.0);
        assert_eq!(gap_before(Some(Shape::Agent), Shape::Compaction), 24.0);
    }

    #[test]
    fn reasoning_shows_its_latest_summary_collapsed() {
        let en = Strings::new(Locale::En);
        let streaming = Row::Reasoning { meta: meta(Some(ItemStatus::InProgress)), summary: vec!["**Planning**\nmore".into(), " ".into()], content: vec![] };
        assert_eq!(reasoning_title(&en, &streaming), "Thinking");
        assert_eq!(reasoning_summary(&streaming).as_deref(), Some("Planning"));
        let done = Row::Reasoning { meta: meta(Some(ItemStatus::Completed)), summary: vec![], content: vec!["\nfirst line\nsecond".into()] };
        assert_eq!(reasoning_title(&en, &done), "Thought");
        assert_eq!(reasoning_summary(&done).as_deref(), Some("first line"));
        assert_eq!(reasoning_text(&done), "\nfirst line\nsecond");
        assert_eq!(reasoning_title(&Strings::new(Locale::Ko), &done), "깊이 있게 고민함");
    }

    #[test]
    fn turn_ends_name_their_status_and_time() {
        let en = Strings::new(Locale::En);
        assert_eq!(turn_end_text(&en, TurnEndStatus::Done, 6_700), "Worked for 6s");
        assert_eq!(turn_end_text(&en, TurnEndStatus::Done, 300), "Complete");
        assert_eq!(turn_end_text(&en, TurnEndStatus::Cancelled, 65_000), "Cancelled after 1m 05s");
        assert_eq!(turn_end_text(&en, TurnEndStatus::Failed, 9_000), "Failed");
        assert!(turn_end_stopped(TurnEndStatus::Failed) && !turn_end_stopped(TurnEndStatus::Done));
        assert_eq!(turn_end_text(&Strings::new(Locale::Ko), TurnEndStatus::Done, 6_700), "6초 동안 작업함");
    }

    #[test]
    fn compaction_and_line_rows() {
        let en = Strings::new(Locale::En);
        let done = Row::ContextCompaction { meta: meta(Some(ItemStatus::Completed)), summary: None, status: Some(CompactionStatus::Compacted) };
        assert_eq!(compaction_text(&en, &done), "Conversation compacted");
        let running = Row::ContextCompaction { meta: meta(Some(ItemStatus::InProgress)), summary: None, status: None };
        assert_eq!(compaction_text(&en, &running), "Compacting conversation");
        let mut labelled = meta(None);
        labelled.label = Some("Reviewing".into());
        labelled.detail = Some("3 files".into());
        let agent = Row::SubAgentActivity { meta: labelled, agent: "worker".into(), thread_id: None };
        assert_eq!(line_text(&agent), "worker · Reviewing · 3 files");
        let status = Row::StatusRow { meta: meta(None), kind: "model-switch".into() };
        assert_eq!(line_text(&status), "model-switch");
    }

    #[test]
    fn tool_cards_read_their_state_and_outcome() {
        assert_eq!(tool_state(&card("completed", false, "", "[exit code: 0]")), ToolState::Done);
        assert_eq!(tool_state(&card("", true, "", "")), ToolState::Running);
        assert_eq!(tool_state(&card("failed", false, "", "boom")), ToolState::Failed);
        assert_eq!(tool_state(&card("completed", false, "Exit 2", "x")), ToolState::Failed);
        // The view model's vocabulary (mixdog-view-model `normalize_tool_terminal_status`).
        for status in ["denied", "cancelled", "outcome-unknown"] {
            assert_eq!(tool_state(&card(status, false, "", "x")), ToolState::Failed, "{status}");
        }
        assert_eq!(tool_state(&card("running", false, "", "x")), ToolState::Running);
        assert_eq!(tool_outcome(&card("completed", false, "", "x")), Some("Exit 0"));
        assert_eq!(tool_outcome(&card("failed", false, "Denied", "x")), Some("Denied"));
        assert!(!tool_has_body(&card("completed", false, "", "  ")));
    }
}
