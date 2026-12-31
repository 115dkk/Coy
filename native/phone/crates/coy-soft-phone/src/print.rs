//! The rows of a conversation, the sessions and the requests as lines.

use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;

use coy_phone_core::{Request, RequestKind, Row, Session};
use mixdog_protocol::{ContextEditState, TurnEndStatus};

pub fn session(session: &Session) -> String {
    let mark = match session {
        Session { needs_approval: true, .. } => "needs approval",
        Session { has_question: true, .. } => "has a question",
        Session { working: true, .. } => "working",
        _ => "-",
    };
    let title = if session.title.is_empty() { &session.preview } else { &session.title };
    format!("{}\t{mark}\t{}\t{title}", session.id, session.folder.as_deref().unwrap_or("-"))
}

pub fn request(request: &Request) -> String {
    let mut lines = Vec::new();
    match &request.kind {
        RequestKind::Tool { tool, target, lasting, change, .. } => {
            lines.push(format!("? {tool}: {}", target.as_deref().unwrap_or("")));
            lines.extend(request.folder.as_ref().map(|folder| format!("  in {folder}")));
            lines.extend(request.reason.as_ref().map(|reason| format!("  {reason}")));
            if let Some(change) = change {
                for hunk in &change.hunks {
                    lines.push(format!("  {}{}", hunk.path, if hunk.relative { " (excerpt)" } else { "" }));
                    for line in &hunk.lines {
                        let mark = match line.kind {
                            coy_phone_core::LineKind::Context => ' ',
                            coy_phone_core::LineKind::Added => '+',
                            coy_phone_core::LineKind::Removed => '-',
                        };
                        let number = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
                        lines.push(format!("  {:>4} {:>4} {mark}{}", number(line.old), number(line.new), line.text));
                    }
                }
                if change.cut {
                    lines.push("  ...".into());
                }
            }
            lines.push(if lasting.is_some() { "  allow, always or deny?".into() } else { "  allow or deny?".into() });
        }
        RequestKind::Command(asked) => {
            lines.push(format!("? {}{}", asked.command, if asked.sure { "" } else { " (may be asking)" }));
            lines.extend(asked.said.iter().map(|said| format!("  {said}")));
            lines.extend(request.folder.as_ref().map(|folder| format!("  in {folder}")));
            lines.extend(asked.before.iter().map(|line| format!("  {line}")));
            lines.push(format!("  {}", asked.question));
            let mut actions = Vec::new();
            if asked.takes_answer {
                if !coy_phone_core::presentation::asking::is_secret(asked.kind) {
                    actions.push("type <text>");
                }
                actions.push("secret <text>");
            }
            if asked.can_run_again {
                actions.push("again");
            }
            actions.extend(["stop", "close"]);
            lines.push(format!("  answer {} {}", request.id, actions.join(" | ")));
        }
        RequestKind::AtTheCore { what } => lines.push(format!("? {what:?}: this is allowed at the core alone; deny?")),
        RequestKind::Questions(questions) => {
            for question in questions {
                lines.push(format!("? {}", question.question));
                lines.extend(question.options.iter().enumerate().map(|(at, option)| format!("  {}. {}", at + 1, option.label)));
            }
            lines.push("  a number for each, or words of your own?".into());
        }
    }
    lines.join("\n")
}

/// A row as text, and whether it is all there: what a row that goes on says so far stays the beginning of what it says at last, or it
/// is not printed before its end. `None` for a row that shows nothing.
fn text(row: &Row) -> Option<(String, bool)> {
    let whole = |text: String| Some((text, true));
    match row {
        Row::UserMessage { text, details, .. } => {
            let mut line = format!("> {}", text.trim_end().replace('\n', "\n> "));
            for file in &details.attachments {
                line.push_str(&format!("\n> {} ({}) {}", file.name, file.mime_type, file.attachment_ref));
            }
            whole(line)
        }
        Row::AgentMessage { text, .. } => Some((text.clone(), false)),
        Row::Reasoning { summary, content, .. } => {
            let thought = if summary.is_empty() { content } else { summary };
            let first = thought.iter().flat_map(|part| part.lines()).find(|line| !line.trim().is_empty())?;
            whole(format!("~ {first}"))
        }
        Row::ToolCall { card, .. } if card.pending => None,
        Row::ToolCall { card, verdict, .. } => {
            let parts = [&card.label_text, &card.summary_text, &card.header_failure_text];
            let parts: Vec<&str> = parts.into_iter().map(|part| part.trim()).filter(|part| !part.is_empty()).collect();
            whole(format!("* {}{}", parts.join(" "), if verdict.is_some() { " (blocked)" } else { "" }))
        }
        Row::TurnEnd { status, failure, .. } => whole(match (status, failure) {
            (_, Some(failure)) => format!("- failed: {}", failure.summary),
            (TurnEndStatus::Failed, None) => "- failed".into(),
            (TurnEndStatus::Cancelled, _) => "- stopped".into(),
            _ => "- done".into(),
        }),
        Row::Notice { notice, .. } => whole(format!("! {}", notice.text)),
        Row::ContextCompaction { tokens_before: Some(before), tokens_after: Some(after), .. } => {
            whole(format!("= Conversation compacted ({before} -> {after} tokens)"))
        }
        Row::ContextCompaction { .. } => whole("= what was said before is summed up from here on".into()),
        Row::ContextCleared { tokens_before, .. } => whole(format!("= Context cleared ({tokens_before} tokens)")),
        // What is printed cannot be taken back: neither that it goes on nor that it was undone is.
        Row::ContextEdit { edit, .. } if matches!(edit.state, ContextEditState::Running | ContextEditState::Undone) => None,
        Row::ContextEdit { edit, .. } => whole(format!("= {}", edit.line())),
        Row::RoomRow { text, .. } => whole(format!("# {text}")),
        Row::StatusRow { .. } => None,
    }
}

/// Prints each row once, in order, and a reply as it grows.
#[derive(Default)]
pub struct Printer {
    /// How much of each row is printed, in bytes.
    printed: HashMap<String, usize>,
    /// The row that the last line belongs to, when that line has not ended.
    growing: Option<String>,
}

impl Printer {
    /// These were there before.
    pub fn skip(&mut self, rows: &[Arc<Row>]) {
        self.printed.extend(rows.iter().map(|row| (row.id().to_owned(), usize::MAX)));
    }

    /// What is new. The last row may still grow, and a tool that runs holds up what comes after it.
    pub fn more(&mut self, rows: &[Arc<Row>]) {
        for (at, row) in rows.iter().enumerate() {
            if matches!(row.as_ref(), Row::ToolCall { card, .. } if card.pending) {
                return;
            }
            self.row(row, at + 1 == rows.len());
        }
    }

    /// All of it, and nothing of it goes on.
    pub fn all(&mut self, rows: &[Arc<Row>]) {
        rows.iter().for_each(|row| self.row(row, false));
    }

    fn row(&mut self, row: &Row, last: bool) {
        let Some((text, whole)) = text(row) else { return };
        // What the model thinks is printed once it has come to an end, for its first line may not be all there.
        if last && matches!(row, Row::Reasoning { .. }) {
            return;
        }
        let from = self.printed.get(row.id()).copied().unwrap_or(0);
        let mut out = std::io::stdout().lock();
        if from < text.len() {
            if self.growing.as_deref().is_some_and(|growing| growing != row.id()) {
                let _ = writeln!(out);
                self.growing = None;
            }
            let _ = write!(out, "{}", &text[from..]);
            self.printed.insert(row.id().to_owned(), text.len());
            self.growing = Some(row.id().to_owned());
        }
        if (whole || !last) && self.growing.as_deref() == Some(row.id()) {
            let _ = writeln!(out);
            self.growing = None;
        }
        let _ = out.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compaction_with_sizes_prints_both() {
        let row = Row::read(&serde_json::json!({"type":"contextCompaction","id":"c","tokensBefore":38_413,"tokensAfter":246})).unwrap();
        assert_eq!(text(&row), Some(("= Conversation compacted (38413 -> 246 tokens)".into(), true)));
    }
}
