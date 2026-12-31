//! What each transcript row shows, decided without a window: its shape, its words and the room above it.

use std::sync::Arc;

use coy_i18n::{Arg, Strings};
use coy_presentation::reading::short_tokens;
pub use coy_presentation::reading::{ToolState, goal_ended, reasoning_summary, reasoning_text, tool_has_body, tool_outcome, tool_state};
use coy_presentation::{ContextEdit, Failure, Job, JobState, Row, SessionChange, TakenOut};
use mixdog_protocol::item::TurnEndChangeState;
use mixdog_protocol::{CompactionStatus, ContextEditKind, ContextEditState, ItemStatus, TurnEndChanges, TurnEndStatus};

use crate::notices;
use crate::strings::{elapsed, facts_of};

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
    /// A context compaction, an edit of the context or a change of the session itself, as a divider.
    Divider,
    /// The end of a turn: its status and how long it ran.
    TurnEnd,
    /// What the core tells the person, in the colour of its weight.
    Notice,
    /// Status and room rows: one quiet line.
    Line,
}

pub fn shape(row: &Row) -> Shape {
    match row {
        Row::UserMessage { .. } => Shape::User,
        Row::AgentMessage { .. } => Shape::Agent,
        Row::Reasoning { .. } => Shape::Reasoning,
        Row::ToolCall { .. } => Shape::Tool,
        Row::ContextCompaction { .. } | Row::ContextCleared { .. } | Row::ContextEdit { .. } | Row::StatusRow { change: Some(_), .. } => Shape::Divider,
        Row::Notice { notice, .. } if notices::is_route_change(notice) => Shape::Divider,
        Row::Notice { .. } => Shape::Notice,
        Row::TurnEnd { .. } => Shape::TurnEnd,
        Row::StatusRow { .. } | Row::RoomRow { .. } => Shape::Line,
    }
}

/// The line under a prompt's bubble that its buttons stand on, with the room above it. The row holds it, seen or not, so that the
/// pointer reaches the buttons and nothing moves when they come.
pub const MESSAGE_FOOT: f32 = 32.0;

/// The room above a row (12-transcript.css): the first row opens under the pane's top inset; a prompt leaves 36px under
/// its bubble; a turn's end leads in 16px and the next turn opens 20px under it; parts of one answer step 8px.
pub fn gap_before(previous: Option<Shape>, this: Shape) -> f32 {
    match (previous, this) {
        (None, _) => 24.0,
        // A jump to the second of two messages needs as much room above it as one to the first of a turn: the foot is not its own.
        (Some(Shape::User), Shape::User) => 20.0,
        // A turn that a safeguard has stopped can end with what the core says about it, and no line of its own.
        (Some(Shape::Notice), Shape::User) => 20.0,
        (Some(Shape::User), _) => 36.0 - MESSAGE_FOOT,
        (Some(Shape::TurnEnd), _) => 20.0,
        (_, Shape::TurnEnd) => 16.0,
        (_, Shape::Divider) | (Some(Shape::Divider), _) => 24.0,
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

/// The rows of the turn that ends at `end`, from its end back to that of the turn before it.
fn turn_rows(rows: &[Arc<Row>], end: usize) -> impl DoubleEndedIterator<Item = &Row> {
    let turn = rows[end].meta().turn_id.as_deref();
    let first = rows[..end].iter().rposition(|row| matches!(row.as_ref(), Row::TurnEnd { .. })).map_or(0, |previous| previous + 1);
    // A core that ended without closing its turn leaves that turn's rows here too: they name it.
    rows[first..end].iter().map(Arc::as_ref).filter(move |row| turn.is_none() || row.meta().turn_id.is_none() || row.meta().turn_id.as_deref() == turn)
}

/// What the line at a turn's end needs of the rows above it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TurnFoot {
    /// The turn used tools or changed files.
    pub worked: bool,
    /// The turn has a reply to copy.
    pub replied: bool,
}

/// The foot of the turn that ends at `end`; `None` for any other row.
pub fn turn_foot(rows: &[Arc<Row>], end: usize) -> Option<TurnFoot> {
    let Row::TurnEnd { tool_count, changes, .. } = rows[end].as_ref() else { return None };
    let used_tools = tool_count.map_or_else(|| turn_rows(rows, end).any(|row| matches!(row, Row::ToolCall { .. })), |count| count > 0);
    let worked = used_tools || changes.as_ref().is_some_and(|changes| !changes.files.is_empty());
    Some(TurnFoot { worked, replied: !turn_reply(rows, end).is_empty() })
}

/// What the turn that ends at `end` replied, as the model wrote it.
pub fn turn_reply(rows: &[Arc<Row>], end: usize) -> String {
    let replies = turn_rows(rows, end).filter_map(|row| match row {
        Row::AgentMessage { text, .. } if !text.trim().is_empty() => Some(text.trim()),
        _ => None,
    });
    replies.collect::<Vec<_>>().join("\n\n")
}

/// A turn end's words: how long it worked, or that it was cancelled or failed. A finished turn that only replied has none.
pub fn turn_end_text(strings: &Strings, status: TurnEndStatus, elapsed_ms: u64, worked: bool) -> Option<String> {
    let time = elapsed(strings, elapsed_ms);
    Some(match status {
        TurnEndStatus::Done if !worked => return None,
        TurnEndStatus::Done if time.is_empty() => strings.t("Complete").into_owned(),
        TurnEndStatus::Done => strings.t_with("Worked for {{elapsed}}", &[("elapsed", Arg::Str(&time))]),
        TurnEndStatus::Cancelled if time.is_empty() => strings.t("Cancelled").into_owned(),
        TurnEndStatus::Cancelled => strings.t_with("Cancelled after {{elapsed}}", &[("elapsed", Arg::Str(&time))]),
        TurnEndStatus::Failed => strings.t("Failed").into_owned(),
    })
}

/// Whether a turn end reads as a stop (cancelled or failed), which Mixdog marks with a cross.
pub fn turn_end_stopped(status: TurnEndStatus) -> bool {
    !matches!(status, TurnEndStatus::Done)
}

/// What a turn changed in files, as the card at its end sums it up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChangeSum {
    pub files: usize,
    pub added: u64,
    pub removed: u64,
    /// How many of the files have been taken back.
    pub undone: usize,
}

impl ChangeSum {
    pub fn of(changes: &TurnEndChanges) -> ChangeSum {
        changes.files.iter().fold(ChangeSum::default(), |sum, file| ChangeSum {
            files: sum.files + 1,
            added: sum.added + file.additions,
            removed: sum.removed + file.deletions,
            undone: sum.undone + usize::from(file.state == Some(TurnEndChangeState::Reverted)),
        })
    }

    /// Whether some of it can be taken back, and whether some can be brought again.
    pub fn offers(self) -> (bool, bool) {
        (self.undone < self.files, self.undone > 0)
    }
}

/// How many files the card names before it is opened.
const FILES_SHOWN: usize = 3;

/// How many of `files` the card names, and how many more it says there are.
pub fn files_shown(files: usize, open: bool) -> (usize, usize) {
    // Naming one more takes no more room than saying that there is one.
    if open || files <= FILES_SHOWN + 1 { (files, 0) } else { (FILES_SHOWN, files - FILES_SHOWN) }
}

/// A file by its own name and the folder it lies in.
pub fn file_and_folder(path: &str) -> (&str, &str) {
    path.rsplit_once(['/', '\\']).map_or((path, ""), |(folder, name)| (name, folder))
}

/// A divider's words: a compaction's own label when the core sends one, else Mixdog's.
pub fn divider_text(strings: &Strings, row: &Row) -> String {
    let (meta, status) = match row {
        Row::ContextCompaction { meta, status, .. } => (meta, status),
        Row::ContextCleared { .. } => return strings.t("Context cleared").into_owned(),
        Row::StatusRow { change: Some(change), .. } => return change_text(strings, change),
        Row::Notice { notice, .. } => return notices::text(strings, notice),
        Row::ContextEdit { edit, .. } => return edit_text(strings, edit),
        _ => return String::new(),
    };
    if let Row::ContextCompaction { status: Some(CompactionStatus::Compacted), tokens_before: Some(before), tokens_after: Some(after), .. } = row {
        let size = |tokens: u64| short_tokens(i64::try_from(tokens).unwrap_or(i64::MAX));
        let (before, after) = (size(*before), size(*after));
        return strings.t_with(COMPACTED, &[("before", Arg::Str(&before)), ("after", Arg::Str(&after))]);
    }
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

const COMPACTED: &str = "Conversation compacted: {{before}} → {{after}} tokens";

/// How the head's edit of its context stands.
fn edit_text(strings: &Strings, edit: &ContextEdit) -> String {
    let sizes = edit.sizes();
    let sizes: Vec<_> = sizes.iter().map(|(name, size)| (*name, Arg::Str(size))).collect();
    // The phones show the words of the model, which have a dot here.
    let words = if edit.state == ContextEditState::Done { "Context tidied: {{before}} → {{after}} tokens" } else { edit.said() };
    strings.t_with(words, &sizes)
}

/// What the provider said to an edit that failed. The turn has gone on without it: there is nothing for the person to do.
pub fn edit_failure(strings: &Strings, edit: &ContextEdit) -> Option<String> {
    Some(notices::failure(strings, &Failure { recovery: String::new(), ..Failure::clone(edit.failure.as_ref()?) }))
}

/// What a part is that the head took out of its context: what it was about, and of what it was.
pub fn taken_out(strings: &Strings, part: &TakenOut) -> (String, Option<String>) {
    let of = |key: &str| strings.t_with(key, &[("tool", Arg::Str(&part.tool))]);
    let kind = match part.kind {
        ContextEditKind::Answer => Some(strings.t("The head's answer").into_owned()),
        _ if part.tool.is_empty() => None,
        ContextEditKind::Result => Some(of("Result of {{tool}}")),
        ContextEditKind::Input => Some(of("Input of {{tool}}")),
    };
    match kind {
        Some(kind) if part.about.is_empty() => (kind, None),
        kind => (part.about.clone(), kind),
    }
}

/// How many parts of an edit are named before the rest is asked for.
const PARTS_SHOWN: usize = 8;

/// How many of `parts` are named.
pub fn parts_shown(parts: usize, all: bool) -> usize {
    if all { parts } else { parts.min(PARTS_SHOWN) }
}

/// What changed about the session (`sessionChangeDivider`).
fn change_text(strings: &Strings, change: &SessionChange) -> String {
    let between = |key: &str, from: &str, to: &str| strings.t_with(key, &[("from", Arg::Str(from)), ("to", Arg::Str(to))]);
    let mode = |mode: &str| match mode {
        "none" => strings.t("Solo").into_owned(),
        "focused" => strings.t("Assisted").into_owned(),
        "balanced" => strings.t("Collaborative").into_owned(),
        "swarm" => strings.t("Swarm").into_owned(),
        other => other.to_owned(),
    };
    match change {
        SessionChange::Model(model) => strings.t_with("Switched to {{model}}", &[("model", Arg::Str(model))]),
        SessionChange::Inherited => strings.t("Session forked").into_owned(),
        SessionChange::Workflow { from, to, unavailable: true } => {
            between("Workflow {{to}} is no longer available; this conversation keeps {{from}}", from, to)
        }
        SessionChange::Workflow { from, to, .. } => between("Switched the workflow {{from}} → {{to}}", from, to),
        SessionChange::Delegation { from, to } => between("Switched the delegation mode {{from}} → {{to}}", &mode(from), &mode(to)),
    }
}

/// The facts of a one-line row: who and what, from the row's own fields.
pub fn line_facts(row: &Row) -> Vec<String> {
    let meta = row.meta();
    let facts: Vec<&str> = match row {
        // What somebody wrote there is theirs.
        Row::RoomRow { text, .. } => text.lines().next().into_iter().collect(),
        _ => [&meta.label, &meta.detail].into_iter().flatten().flat_map(|part| facts_of(part)).collect(),
    };
    facts.into_iter().map(str::trim).filter(|fact| !fact.is_empty()).map(str::to_owned).collect()
}

/// How work beside the turn stands, and how long it took or why it failed.
pub fn job_outcome(strings: &Strings, job: &Job, now_ms: i64) -> Option<Vec<String>> {
    let state = match job.state? {
        JobState::Running if job.waits => strings.t("Waiting for approval"),
        JobState::Running => strings.t(if job.agent.is_some() { "Working" } else { "Running" }),
        JobState::Cancelled => strings.t("Cancelled"),
        JobState::Failed if job.exit.is_none() => strings.t("Failed"),
        // A command ends with its code, whatever the code says.
        JobState::Done | JobState::Failed => match job.exit {
            Some(code) => strings.t_with("Exit {{code}}", &[("code", Arg::Str(&code.to_string()))]).into(),
            None => strings.t("Completed"),
        },
    };
    let why = job.failure.as_deref().map(|failure| job_failure(strings, failure));
    let time = job.elapsed_ms(now_ms).map(|ms| elapsed(strings, ms)).filter(|time| !time.is_empty() && why.is_none());
    Some([Some(state.into_owned()), why, time].into_iter().flatten().collect())
}

/// Why an agent did not do its work. That one is turned off is the core's own sentence, which no catalog has.
fn job_failure(strings: &Strings, failure: &Failure) -> String {
    if failure.summary.starts_with("agent ") && failure.summary.contains("is turned off") {
        return strings.t("This agent is turned off.").into_owned();
    }
    notices::failure(strings, &Failure { recovery: String::new(), ..failure.clone() })
}

#[cfg(test)]
mod tests {
    use coy_i18n::Locale;
    use coy_presentation::{Agent, RowMeta, ToolCard};

    use super::*;

    fn meta(status: Option<ItemStatus>) -> RowMeta {
        RowMeta { id: "r".into(), turn_id: None, status, label: None, detail: None, at: None }
    }

    fn card(status: &str, pending: bool, failure: &str, body: &str) -> ToolCard {
        ToolCard {
            label_text: "Ran 1 command".into(),
            summary_text: "ls".into(),
            summary_is_prose: false,
            header_failure_text: failure.into(),
            detail_line: "Exit 0".into(),
            displayed_result_body_text: body.into(),
            terminal_status: status.into(),
            pending,
            aggregate: false,
            running_since: None,
            job: None,
            file: None,
            run: None,
            ..ToolCard::default()
        }
    }

    #[test]
    fn every_row_kind_has_its_shape() {
        let reasoning = Row::Reasoning { meta: meta(None), summary: vec![], content: vec![] };
        assert_eq!(shape(&reasoning), Shape::Reasoning);
        let turn =
            Row::TurnEnd { meta: meta(None), status: TurnEndStatus::Done, elapsed_ms: 0, checkpoint_id: None, changes: None, tool_count: None, failure: None };
        assert_eq!(shape(&turn), Shape::TurnEnd);
        let status = |change| Row::StatusRow { meta: meta(None), kind: "statusdone".into(), change };
        assert_eq!(shape(&status(None)), Shape::Line);
        assert_eq!(shape(&status(Some(SessionChange::Inherited))), Shape::Divider);
        assert_eq!(shape(&Row::AgentMessage { meta: meta(None), text: "hi".into() }), Shape::Agent);
        assert!(!starts_open(&reasoning));
    }

    #[test]
    fn the_rhythm_between_rows() {
        assert_eq!(gap_before(None, Shape::User), 24.0);
        assert_eq!(gap_before(Some(Shape::User), Shape::Agent) + MESSAGE_FOOT, 36.0);
        assert_eq!(gap_before(Some(Shape::Agent), Shape::Tool), 8.0);
        assert_eq!(gap_before(Some(Shape::Tool), Shape::TurnEnd), 16.0);
        assert_eq!(gap_before(Some(Shape::TurnEnd), Shape::User), 20.0);
        assert_eq!(gap_before(Some(Shape::Notice), Shape::User), 20.0);
        assert_eq!(gap_before(Some(Shape::Agent), Shape::Divider), 24.0);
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
        let text = |strings: &Strings, status, ms, worked| turn_end_text(strings, status, ms, worked).unwrap_or_default();
        assert_eq!(text(&en, TurnEndStatus::Done, 6_700, true), "Worked for 6s");
        assert_eq!(text(&en, TurnEndStatus::Done, 300, true), "Complete");
        assert_eq!(text(&en, TurnEndStatus::Done, 6_700, false), "", "a turn that only replied");
        assert_eq!(text(&en, TurnEndStatus::Cancelled, 65_000, false), "Cancelled after 1m 05s");
        assert_eq!(text(&en, TurnEndStatus::Failed, 9_000, false), "Failed");
        assert!(turn_end_stopped(TurnEndStatus::Failed) && !turn_end_stopped(TurnEndStatus::Done));
        assert_eq!(text(&Strings::new(Locale::Ko), TurnEndStatus::Done, 6_700, true), "6초 동안 작업함");
    }

    /// A turn's own rows: those of another turn between them, whose end never came, are not its.
    #[test]
    fn a_turns_end_knows_its_own_replies_and_whether_it_worked() {
        let of = |turn: &str| RowMeta { turn_id: Some(turn.into()), ..meta(None) };
        let say = |turn: &str, text: &str| Arc::new(Row::AgentMessage { meta: of(turn), text: text.into() });
        let tool =
            |turn: &str| Arc::new(Row::ToolCall { meta: of(turn), name: "shell".into(), card: Box::new(card("completed", false, "", "x")), verdict: None });
        let end = |turn: &str, tool_count| {
            Arc::new(Row::TurnEnd { meta: of(turn), status: TurnEndStatus::Done, elapsed_ms: 1, checkpoint_id: None, changes: None, tool_count, failure: None })
        };
        let rows = [
            say("a", "first"),
            tool("a"),
            end("a", None),
            say("lost", "cut off"),
            tool("lost"),
            say("b", "one\n"),
            say("b", " "),
            say("b", "two"),
            end("b", None),
        ];
        let foot = |rows: &[Arc<Row>], end| turn_foot(rows, end).map(|foot| (foot.worked, foot.replied));
        assert_eq!((turn_reply(&rows, 2), foot(&rows, 2)), ("first".into(), Some((true, true))));
        assert_eq!((turn_reply(&rows, 8), foot(&rows, 8)), ("one\n\ntwo".into(), Some((false, true))));
        assert_eq!(foot(&rows, 0), None, "a reply is no end");
        // The core's count holds the calls of a page that is not loaded, and none when a card came from elsewhere.
        assert_eq!(foot(&[end("a", Some(3))], 0), Some((true, false)));
        assert_eq!(foot(&[tool("a"), end("a", Some(0))], 1), Some((false, false)));
        let mut changed = end("a", Some(0));
        if let Some(Row::TurnEnd { changes, .. }) = Arc::get_mut(&mut changed) {
            let files = serde_json::json!({ "files": [{ "path": "a.rs", "status": "M", "additions": 1, "deletions": 0 }] });
            *changes = Some(serde_json::from_value(files).unwrap());
        }
        assert_eq!(foot(&[changed], 0), Some((true, false)), "changed files are work");
    }

    #[test]
    fn a_change_card_offers_what_can_still_be_done() {
        let sum = |states: &[Option<&str>]| {
            let files = states.iter().map(|state| {
                let mut file = serde_json::json!({ "path": "a.rs", "status": "M", "additions": 2, "deletions": 1 });
                if let Some(state) = state {
                    file["state"] = serde_json::json!(state);
                }
                file
            });
            ChangeSum::of(&serde_json::from_value(serde_json::json!({ "files": files.collect::<Vec<_>>() })).unwrap())
        };
        assert_eq!(sum(&[Some("applied"), None]), ChangeSum { files: 2, added: 4, removed: 2, undone: 0 });
        assert_eq!(sum(&[Some("applied"), None]).offers(), (true, false));
        assert_eq!(sum(&[Some("reverted"), Some("reverted")]).offers(), (false, true));
        assert_eq!(sum(&[Some("reverted"), Some("applied")]).offers(), (true, true), "one was left alone: both ways are open");
        assert_eq!([files_shown(3, false), files_shown(4, false), files_shown(9, false), files_shown(9, true)], [(3, 0), (4, 0), (3, 6), (9, 0)]);
        assert_eq!(
            [file_and_folder("src/app/main.rs"), file_and_folder("a.rs"), file_and_folder("C:\\w\\a.rs")],
            [("main.rs", "src/app"), ("a.rs", ""), ("a.rs", "C:\\w")]
        );
    }

    #[test]
    fn compaction_and_line_rows() {
        let en = Strings::new(Locale::En);
        let done = Row::ContextCompaction {
            meta: meta(Some(ItemStatus::Completed)),
            summary: None,
            status: Some(CompactionStatus::Compacted),
            tokens_before: None,
            tokens_after: None,
        };
        assert_eq!(divider_text(&en, &done), "Conversation compacted");
        // The core sends its label with every compaction.
        let label = Some("Conversation compacted".to_owned());
        let sized = Row::ContextCompaction {
            meta: RowMeta { label, ..meta(None) },
            summary: None,
            status: Some(CompactionStatus::Compacted),
            tokens_before: Some(40_007),
            tokens_after: Some(30_741),
        };
        assert_eq!(divider_text(&en, &sized), "Conversation compacted: 40k → 30.7k tokens");
        assert_eq!(divider_text(&Strings::new(Locale::Ko), &sized), "대화 압축됨: 40k → 30.7k 토큰");
        let running = Row::ContextCompaction { meta: meta(Some(ItemStatus::InProgress)), summary: None, status: None, tokens_before: None, tokens_after: None };
        assert_eq!(divider_text(&en, &running), "Compacting conversation");
        let mut labelled = meta(None);
        labelled.label = Some("Reviewing".into());
        labelled.detail = Some("3 files".into());
        let status = |meta| Row::StatusRow { meta, kind: "statusdone".into(), change: None };
        assert_eq!(line_facts(&status(labelled.clone())), ["Reviewing", "3 files"]);
        labelled.label = None;
        assert_eq!(line_facts(&status(labelled)), ["3 files"], "the core's name for a kind of row is no word for a person");
    }

    #[test]
    fn an_edit_of_the_context_is_one_line_and_its_parts_say_what_they_were() {
        let (en, ko) = (Strings::new(Locale::En), Strings::new(Locale::Ko));
        let row = |state: &str, detail: Option<&str>| {
            let entries = serde_json::json!([
                { "id": "a", "kind": "result", "title": "read \"a.rs\"", "tokens": 9 },
                { "id": "b", "kind": "input", "title": "input of write \"b.rs\"", "tokens": 8 },
                { "id": "c", "kind": "answer", "title": "your answer \"What I did\"", "tokens": 7 },
                { "id": "d", "kind": "result", "title": "shell \"\"", "tokens": 6 },
                { "id": "e", "kind": "result", "title": "something else", "tokens": 5 },
            ]);
            let item = serde_json::json!({ "type": "contextEdit", "id": "e", "tokensBefore": 38_413, "tokensAfter": 246, "state": state, "entries": entries,
                "meta": { "detail": detail } });
            Row::read(&item).unwrap()
        };
        assert_eq!(shape(&row("running", None)), Shape::Divider);
        assert_eq!(divider_text(&en, &row("done", None)), "Context tidied: 38.4k → 246 tokens");
        let failed = row("failed", Some("400 {\"type\":\"error\",\"error\":{\"type\":\"invalid_request_error\",\"message\":\"no\"}}"));
        assert_eq!(divider_text(&en, &failed), "The context could not be tidied: nothing was taken out");
        let Row::ContextEdit { edit, .. } = &failed else { panic!("an edit") };
        assert_eq!(edit_failure(&en, edit).as_deref(), Some("The provider rejected this request."));
        let states = ["running", "kept", "stopped", "limit", "failed", "undone"].map(|state| row(state, None));
        let keys = states.iter().filter_map(|row| if let Row::ContextEdit { edit, .. } = row { Some(edit.said()) } else { None });
        let words = keys.chain(["Context tidied: {{before}} → {{after}} tokens", "The head's answer", "Result of {{tool}}", "Input of {{tool}}"]);
        assert_eq!(crate::strings::tests::untranslated(words), [] as [String; 0]);

        let Row::ContextEdit { edit, .. } = row("done", None) else { panic!("an edit") };
        let parts: Vec<_> = edit.parts.iter().map(|part| taken_out(&ko, part)).collect();
        let named = |about: &str, kind: Option<&str>| (about.to_owned(), kind.map(str::to_owned));
        assert_eq!(
            parts,
            [
                named("a.rs", Some("read 결과")),
                named("b.rs", Some("write 입력")),
                named("What I did", Some("리더의 답변")),
                named("shell 결과", None),
                named("something else", None),
            ]
        );
        assert_eq!([parts_shown(8, false), parts_shown(9, false), parts_shown(9, true)], [8, 8, 9]);
    }

    #[test]
    fn a_change_of_the_session_is_worded_by_the_catalog() {
        let text = |strings: &Strings, change| divider_text(strings, &Row::StatusRow { meta: meta(None), kind: "statusdone".into(), change: Some(change) });
        let (en, ko) = (Strings::new(Locale::En), Strings::new(Locale::Ko));
        assert_eq!(text(&en, SessionChange::Model("glm-5".into())), "Switched to glm-5");
        assert_eq!(text(&ko, SessionChange::Model("glm-5".into())), "glm-5로 전환", "the particle goes with how the number is read");
        assert_eq!(text(&ko, SessionChange::Inherited), "세션 분할");
        let workflow = |unavailable| SessionChange::Workflow { from: "Default".into(), to: "Review".into(), unavailable };
        assert_eq!(text(&en, workflow(false)), "Switched the workflow Default → Review");
        assert_eq!(text(&en, workflow(true)), "Workflow Review is no longer available; this conversation keeps Default");
        let delegation = SessionChange::Delegation { from: "none".into(), to: "swarm".into() };
        assert_eq!(text(&en, delegation), "Switched the delegation mode Solo → Swarm");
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
        let ended = |detail: &str| ToolCard { detail_line: detail.into(), ..card("completed", false, "", "x") };
        assert_eq!(tool_state(&ended("Exit 3 \u{b7} 12 lines")), ToolState::Warned, "the tool worked, the command did not");
        assert_eq!((tool_state(&ended("2 lines")), tool_outcome(&ended("Finished"))), (ToolState::Done, None));
    }

    #[test]
    fn work_beside_the_turn_says_how_it_stands() {
        let (en, ko) = (Strings::new(Locale::En), Strings::new(Locale::Ko));
        let command = |state, exit| Job { state, exit, started: Some(1_000), ended: Some(13_000), ..Job::default() };
        let agent = |state| Job { agent: Some(Agent::default()), ..command(Some(state), None) };
        let shown = |job: &Job| {
            let card = ToolCard { job: Some(Box::new(job.clone())), ..card("running", false, "", "x") };
            (tool_state(&card), job_outcome(&en, job, 6_000).unwrap_or_default().join(" | "))
        };
        let said = |state, words: &str| (state, words.to_owned());
        assert_eq!(shown(&agent(JobState::Running)), said(ToolState::Running, "Working | 5s"));
        assert_eq!(shown(&Job { waits: true, ..agent(JobState::Running) }), said(ToolState::Running, "Waiting for approval | 5s"));
        assert_eq!(shown(&agent(JobState::Done)), said(ToolState::Done, "Completed | 12s"));
        assert_eq!(shown(&agent(JobState::Cancelled)), said(ToolState::Failed, "Cancelled | 12s"));
        assert_eq!(shown(&command(Some(JobState::Running), None)), said(ToolState::Running, "Running | 5s"));
        assert_eq!(shown(&command(Some(JobState::Done), Some(0))), said(ToolState::Done, "Exit 0 | 12s"));
        assert_eq!(
            shown(&command(Some(JobState::Failed), Some(2))),
            said(ToolState::Warned, "Exit 2 | 12s"),
            "the command did not do what it should, the tool did"
        );
        assert_eq!(shown(&command(None, None)), said(ToolState::Unknown, ""));

        let failed = |summary: &str| Job { failure: Some(Box::new(Failure { summary: summary.into(), ..Failure::default() })), ..agent(JobState::Failed) };
        let why = |summary: &str| job_outcome(&ko, &failed(summary), 6_000).unwrap().join(" | ");
        assert_eq!(why("Provider authentication failed."), "실패 | 프로바이더 인증에 실패했습니다.");
        assert_eq!(why("agent spawn: agent \"reviewer\" is turned off"), "실패 | 꺼져 있는 에이전트입니다.");
    }
}
