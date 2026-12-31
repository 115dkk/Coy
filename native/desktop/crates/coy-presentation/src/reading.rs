//! What a row says of itself, before any word of the app: how a call stands and what came of it, what a thought shows, and which rows a
//! turn is made of.

use std::sync::Arc;

use crate::{JobState, Row, ToolCard};

/// The rows of the turn that ends at `end`, from its end back to that of the turn before it.
pub fn turn_rows(rows: &[Arc<Row>], end: usize) -> impl DoubleEndedIterator<Item = &Row> {
    let turn = rows[end].meta().turn_id.as_deref();
    let first = rows[..end].iter().rposition(|row| matches!(row.as_ref(), Row::TurnEnd { .. })).map_or(0, |previous| previous + 1);
    // A core that ended without closing its turn leaves that turn's rows here too: they name it.
    rows[first..end].iter().map(Arc::as_ref).filter(move |row| turn.is_none() || row.meta().turn_id.is_none() || row.meta().turn_id.as_deref() == turn)
}

/// Whether the row is a reply that says something: the core makes the row before it has a word for it.
pub fn replies(row: &Row) -> bool {
    matches!(row, Row::AgentMessage { text, .. } if !text.trim().is_empty())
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

/// 842, 12.3k, 1.2M: one decimal, none where it would be zero.
pub fn short_tokens(tokens: i64) -> String {
    let (value, unit) = match tokens {
        ..1_000 => return tokens.to_string(),
        1_000..999_950 => (tokens as f64 / 1e3, "k"),
        _ => (tokens as f64 / 1e6, "M"),
    };
    format!("{value:.1}").trim_end_matches(".0").to_owned() + unit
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

/// A tool card's state, for its status mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolState {
    Running,
    Done,
    /// The tool did its work, and the command it ran ended with an error code.
    Warned,
    Failed,
    /// Work beside the turn that ended with the core it ran in.
    Unknown,
}

pub fn tool_state(card: &ToolCard) -> ToolState {
    // A call that has started work beside the turn is over at once: the card says how the work stands.
    if let Some(job) = &card.job {
        return match job.state {
            Some(JobState::Running) => ToolState::Running,
            Some(JobState::Done) if job.exit.is_some_and(|code| code != 0) => ToolState::Warned,
            Some(JobState::Done) => ToolState::Done,
            Some(JobState::Cancelled | JobState::Failed) if job.exit.is_some() => ToolState::Warned,
            Some(JobState::Cancelled | JobState::Failed) => ToolState::Failed,
            None => ToolState::Unknown,
        };
    }
    let status = card.terminal_status.to_ascii_lowercase();
    if card.pending || status == "running" || status == "pending" || status.is_empty() && card.displayed_result_body_text.is_empty() {
        ToolState::Running
    } else if !card.header_failure_text.is_empty() || matches!(status.as_str(), "failed" | "error" | "denied" | "cancelled" | "interrupted" | "outcome-unknown")
    {
        ToolState::Failed
    } else if exit_code(card).is_some_and(|code| code != 0) {
        ToolState::Warned
    } else {
        ToolState::Done
    }
}

/// Whether the card says that a goal was reached (`true`) or given up; `None` for any other card, and for a call that the core refused.
pub fn goal_ended(card: &ToolCard) -> Option<bool> {
    let mut words = card.label_text.split(' ');
    let (verb, noun) = (words.next()?, words.next_back()?);
    if noun != "goal" || card.label_text.contains(',') || card.pending || tool_state(card) == ToolState::Failed {
        return None;
    }
    match verb {
        "Completed" => Some(true),
        "Blocked" => Some(false),
        _ => None,
    }
}

/// The code a command ended with, from the card's detail line (`Exit 2`).
fn exit_code(card: &ToolCard) -> Option<i64> {
    card.detail_line.split(" \u{b7} ").find_map(|part| part.trim().strip_prefix("Exit ")?.parse().ok())
}

/// The quiet outcome at the end of a tool card's header: its failure, else its detail line (an exit code, a count). That it
/// has finished, the mark says.
pub fn tool_outcome(card: &ToolCard) -> Option<&str> {
    let texts = [card.header_failure_text.as_str(), card.detail_line.as_str()];
    let said = texts.into_iter().map(str::trim).find(|text| !text.is_empty())?;
    ended_at_its_question(said).or(Some(said)).filter(|text| *text != "Finished")
}

/// A command that was ended over its question says so to the agent alone.
fn ended_at_its_question(failure: &str) -> Option<&'static str> {
    let note = failure.split_once("[shell-run-failed] [input: ").filter(|(before, _)| matches!(before.trim_end(), "" | "Failed \u{b7}" | "Error:"))?.1;
    if note.starts_with("stopped by the user") { Some("Interrupted") } else { note.starts_with("expired").then_some("No answer") }
}

/// Whether a tool card has a result body to open.
pub fn tool_has_body(card: &ToolCard) -> bool {
    !card.displayed_result_body_text.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{goal_ended, short_tokens, tool_outcome};
    use crate::{Row, ToolCard};

    #[test]
    fn tokens_are_short() {
        let short = [(842, "842"), (1_000, "1k"), (12_345, "12.3k"), (999_949, "999.9k"), (999_950, "1M"), (1_250_000, "1.2M")];
        for (tokens, text) in short {
            assert_eq!(short_tokens(tokens), text);
        }
    }

    fn card(name: &str, input: Value, result: &str, failed: bool) -> ToolCard {
        let status = if failed { "failed" } else { "completed" };
        let run = json!({ "result": result, "isError": failed, "startedAt": 1, "completedAt": 2 });
        let item = json!({ "type": "toolCall", "id": "c", "name": name, "input": input, "run": run, "meta": { "status": status } });
        let Some(Row::ToolCall { card, .. }) = Row::read(&item) else { panic!("no card: {item}") };
        *card
    }

    #[test]
    fn a_command_ended_over_its_question_says_how() {
        let ended = |note: &str| {
            let result = format!("Error: [shell-run-failed] [input: {note}]\n\nContinue? [Y/n]");
            tool_outcome(&card("shell", json!({ "command": "ask", "interactive": true }), &result, true)).map(str::to_owned)
        };
        assert_eq!(ended("stopped by the user at its question").as_deref(), Some("Interrupted"));
        assert_eq!(ended("expired: the user did not answer within 15 minutes, so the command was ended").as_deref(), Some("No answer"));
        let printed = card("shell", json!({ "command": "echo" }), "Error: [shell-run-failed] [exit code: 2]\n\n[shell-run-failed] [input: expired", true);
        assert!(tool_outcome(&printed).is_some_and(|text| text.contains("exit code: 2")));
    }

    #[test]
    fn the_agents_last_word_on_a_goal_is_known_however_it_was_called() {
        let done = r#"{"goal":{"id":"g","status":"complete"}}"#;
        assert_eq!(goal_ended(&card("goal", json!({ "action": "complete" }), done, false)), Some(true));
        assert_eq!(
            goal_ended(&card("call_tool", json!({ "name": "goal", "arguments": { "action": "block", "blocker": "No key" } }), done, false)),
            Some(false)
        );
        assert_eq!(goal_ended(&card("goal", json!({ "action": "status" }), done, false)), None);
        assert_eq!(goal_ended(&card("shell", json!({ "command": "echo goal" }), "goal", false)), None);
        assert_eq!(goal_ended(&card("goal", json!({ "action": "complete" }), "The Goal objective changed since this turn began", true)), None);
    }
}
