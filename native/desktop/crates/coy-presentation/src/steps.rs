//! What an agent did between two things that somebody said is a stretch of work: its calls, with the thoughts between them. A stretch of some
//! length is told in one line, which this makes as data: what was done, how often, what failed and how long it took. A window has the words.
//!
//! It is found from the rows alone, so that a session that is opened again reads as it did while it worked.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use mixdog_app_server_client::Json;
use mixdog_protocol::ToolAggregate;
use mixdog_view_model::tool_primitives::{normalize_tool_name, tool_call_display_identity};
use mixdog_view_model::tool_surface::aggregate_tool_category_entries;

use crate::mirror::RowOp;
use crate::reading::{ToolState, goal_ended, tool_state};
use crate::{Row, ToolCard};

/// A stretch is one line from so many calls on, on at least two cards: one card is one line already.
const CALLS: usize = 3;
const CARDS: usize = 2;

/// One kind of work that a call did, in the words that the model of the cards has for it: `Read`, 2, `file`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Deed {
    /// The tool, for work that the model has no words for but that a tool was called.
    pub tool: String,
    /// What the work belongs to: `Read`, `Search`, `Patch`, `Shell`.
    pub category: String,
    pub done: String,
    pub noun: String,
    pub nouns: String,
    pub count: usize,
    /// The files that it names, when these are all that it was done to.
    files: Vec<String>,
}

/// The files that a call names, however it does so.
fn files(input: &Json) -> Vec<String> {
    let named = ["file_path", "path", "file", "paths", "files"].iter().map(|key| &input[*key]).find(|value| !value.is_null());
    let one = |value: &Json| value.as_str().map(str::trim).filter(|path| !path.is_empty()).map(|path| path.trim_start_matches("./").to_owned());
    match named {
        Some(Json::Array(paths)) => paths.iter().filter_map(one).collect(),
        Some(path) => one(path).into_iter().collect(),
        None => Vec::new(),
    }
}

impl Deed {
    /// What a call does, with the tool that `call_tool` calls in its place.
    pub(crate) fn of_call(tool: &str, input: &Json) -> Vec<Deed> {
        let shown = tool_call_display_identity(tool, input);
        let deed = |entry: mixdog_view_model::tool_surface::AggregateEntry| {
            let count = (entry.count as usize).max(1);
            let files = Some(files(&shown.args)).filter(|files| entry.noun == "file" && files.len() == count).unwrap_or_default();
            Deed { tool: shown.name.clone(), category: entry.category, done: entry.done, noun: entry.noun, nouns: entry.plural_noun, count, files }
        };
        aggregate_tool_category_entries(&shown.name, &shown.args, "").into_iter().map(deed).collect()
    }

    /// What the calls did that the core has put on one card.
    pub(crate) fn of_group(group: &ToolAggregate) -> Vec<Deed> {
        let known = group.category_order.iter().filter_map(|key| group.categories.get(key));
        let others = group.categories.iter().filter(|(key, _)| !group.category_order.contains(key)).map(|(_, entry)| entry);
        let deed = |entry: &mixdog_protocol::AggregateCategory| Deed {
            tool: String::new(),
            category: entry.category.clone(),
            done: entry.done.clone(),
            noun: entry.noun.clone(),
            nouns: entry.plural_noun.clone(),
            count: (entry.count as usize).max(1),
            files: Vec::new(),
        };
        known.chain(others).map(deed).collect()
    }

    /// Whether both are told as one: every way to search is a search, and work without words of its own goes by its tool.
    fn is_like(&self, other: &Deed) -> bool {
        match (self.category.as_str(), other.category.as_str()) {
            ("Search", "Search") => true,
            ("Other", "Other") => self.tool == other.tool,
            _ => (&self.category, &self.done, &self.noun) == (&other.category, &other.done, &other.noun),
        }
    }
}

/// All the work of one kind in a stretch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kind {
    /// The work, with the files or whatever else it was done to counted once each.
    pub deed: Deed,
    /// How many calls did it.
    pub calls: usize,
}

/// A stretch of work that is told in one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stretch {
    pub rows: Range<usize>,
    /// What was done, in the order in which each kind came first. Attempts that failed count, as they do on a card.
    pub kinds: Vec<Kind>,
    pub calls: usize,
    /// How many calls did not do their work.
    pub failed: usize,
    /// How many commands ran and ended with an error code.
    pub warned: usize,
    /// From the beginning of the first call to the end of the last. `None` while it goes on, or when nobody knows.
    pub took_ms: Option<u64>,
    /// Nobody has said anything after it.
    pub goes_on: bool,
    /// The rows of what the agent does now, or did last while it goes on: the calls that ran at once, or a thought. They stay until the next
    /// ones begin, for between two calls nothing runs, and a line that comes and goes would move all others.
    pub now: Range<usize>,
}

/// What a row is to the work around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Somebody says something, or the row is another end of a stretch.
    Says,
    Thinks,
    /// A message without words. The provider opened one, and there is nothing to read.
    Nothing,
    Works,
    /// A card that is never folded away.
    Stands,
}

impl Role {
    fn folds(self) -> bool {
        matches!(self, Role::Thinks | Role::Nothing | Role::Works)
    }

    fn of(row: &Row) -> Role {
        match row {
            Row::ToolCall { name, card, verdict, .. } if verdict.is_some() || stands(name, card) => Role::Stands,
            Row::ToolCall { .. } => Role::Works,
            Row::Reasoning { .. } => Role::Thinks,
            Row::AgentMessage { text, .. } if text.trim().is_empty() => Role::Nothing,
            _ => Role::Says,
        }
    }
}

/// Whether a card is for the person, not only about the work: a question and what they answered, an agent, work beside the turn, a run of
/// ultracode, files that were sent, a command that their list forbids, and the end of a goal. Work beside the turn may end while the answer is
/// read: if its card went into a stretch then, everything below it would move.
fn stands(tool: &str, card: &ToolCard) -> bool {
    let is_job = card.job.as_ref().is_some_and(|job| job.agent.is_some() || !job.report);
    // They get their card a moment after the call.
    let will_be = matches!(normalize_tool_name(tool).as_str(), "ultracode" | "send_to_phone");
    let asks = card.deeds.iter().any(|deed| deed.category == "Agent" || deed.noun == "user");
    is_job || will_be || asks || card.run.is_some() || card.sent.is_some() || card.forbidden.is_some() || goal_ended(card).is_some()
}

fn card(row: &Row) -> Option<&ToolCard> {
    match row {
        Row::ToolCall { card, .. } => Some(card),
        _ => None,
    }
}

fn runs(row: &Row) -> bool {
    card(row).is_some_and(|card| tool_state(card) == ToolState::Running)
}

/// The rows of the last thing that the agent does in `run`: calls that ran at once stand there together.
fn now(rows: &[Arc<Row>], roles: &[Role], run: &Range<usize>) -> Range<usize> {
    let Some(last) = run.clone().rfind(|at| roles[*at] != Role::Nothing) else { return run.end..run.end };
    let mut first = last;
    if let Some(mut began) = card(&rows[last]).and_then(|card| card.began) {
        for at in (run.start..last).rev() {
            match card(&rows[at]).filter(|_| roles[at] == Role::Works) {
                Some(card) if card.ended.is_some_and(|ended| ended > began) => {
                    first = at;
                    began = card.began.map_or(began, |other| other.min(began));
                }
                _ => break,
            }
        }
    }
    let running = run.clone().find(|at| roles[*at] == Role::Works && runs(&rows[*at]));
    running.map_or(first, |at| at.min(first))..last + 1
}

/// The stretch that the rows of `run` make, if they are enough for one. No row of them says anything.
fn stretch(rows: &[Arc<Row>], roles: &[Role], run: Range<usize>) -> Option<Stretch> {
    let works = || run.clone().filter(|at| roles[*at] == Role::Works).filter_map(|at| card(&rows[at]));
    let calls = works().map(|card| card.calls).sum::<usize>();
    if calls < CALLS || works().take(CARDS).count() < CARDS {
        return None;
    }
    let mut kinds: Vec<Kind> = Vec::new();
    let mut known: Vec<HashSet<&str>> = Vec::new();
    let (mut failed, mut warned) = (0, 0);
    let (mut began, mut ended) = (None::<i64>, None::<i64>);
    for card in works() {
        for deed in &card.deeds {
            let at = kinds.iter().position(|kind| kind.deed.is_like(deed)).unwrap_or_else(|| {
                kinds.push(Kind { deed: Deed { count: 0, files: Vec::new(), ..deed.clone() }, calls: 0 });
                known.push(HashSet::new());
                kinds.len() - 1
            });
            let new = if deed.files.is_empty() { deed.count } else { deed.files.iter().filter(|file| known[at].insert(file)).count() };
            kinds[at].deed.count += new;
            // A group says how much was done of each kind, not by how many calls.
            kinds[at].calls += if card.aggregate { deed.count } else { 1 };
        }
        match tool_state(card) {
            ToolState::Failed => failed += 1,
            ToolState::Warned => warned += 1,
            _ => {}
        }
        began = began.into_iter().chain(card.began).min();
        ended = ended.max(card.ended);
    }
    let goes_on = run.end == rows.len() || run.clone().any(|at| roles[at] == Role::Works && runs(&rows[at]));
    let took_ms = began.zip(ended).filter(|_| !goes_on).and_then(|(began, ended)| u64::try_from(ended - began).ok());
    let now = if goes_on { now(rows, roles, &run) } else { run.end..run.end };
    Some(Stretch { rows: run, kinds, calls, failed, warned, took_ms, goes_on, now })
}

/// The stretches of a conversation, kept up to date with its rows.
#[derive(Debug, Default)]
pub struct Steps {
    roles: Vec<Role>,
    stretches: Vec<Stretch>,
}

impl Steps {
    pub fn new(rows: &[Arc<Row>]) -> Steps {
        let mut steps = Steps::default();
        steps.apply(rows, &[RowOp::Splice { at: 0, remove: 0, insert: rows.len() }]);
        steps
    }

    pub fn stretches(&self) -> &[Stretch] {
        &self.stretches
    }

    /// The stretch that a row is in.
    pub fn at(&self, row: usize) -> Option<&Stretch> {
        let at = self.stretches.partition_point(|stretch| stretch.rows.end <= row);
        self.stretches.get(at).filter(|stretch| stretch.rows.contains(&row))
    }

    /// Follows the changes that have made `rows` of the ones before, and answers in which rows a stretch may have come, gone or changed.
    /// Only the work around a changed row is looked at anew. Words that are added to a reply or a thought change none.
    pub fn apply(&mut self, rows: &[Arc<Row>], ops: &[RowOp]) -> Vec<Range<usize>> {
        let mut changed = Vec::new();
        for op in ops {
            match *op {
                RowOp::Splice { at, remove, insert } => {
                    self.roles.splice(at..at + remove, rows[at..at + insert].iter().map(|row| Role::of(row)));
                    self.stretches.retain(|stretch| stretch.rows.end <= at || stretch.rows.start >= at + remove);
                    let moved = |place: usize| place - remove + insert;
                    for stretch in self.stretches.iter_mut().filter(|stretch| stretch.rows.start >= at + remove && stretch.rows.end > at) {
                        stretch.rows = moved(stretch.rows.start)..moved(stretch.rows.end);
                        stretch.now = moved(stretch.now.start)..moved(stretch.now.end);
                    }
                    changed.push(self.renew(rows, at..at + insert).0);
                }
                RowOp::Update(at) => {
                    let role = Role::of(&rows[at]);
                    let before = std::mem::replace(&mut self.roles[at], role);
                    if (before != role || role == Role::Works)
                        && let (around, true) = self.renew(rows, at..at + 1)
                    {
                        changed.push(around);
                    }
                }
            }
        }
        changed
    }

    /// Finds the stretches anew that reach into these rows. Answers with the rows up to the next that end one, and whether any is another now.
    fn renew(&mut self, rows: &[Arc<Row>], range: Range<usize>) -> (Range<usize>, bool) {
        let start = self.roles[..range.start].iter().rposition(|role| !role.folds()).map_or(0, |at| at + 1);
        let end = self.roles[range.end..].iter().position(|role| !role.folds()).map_or(self.roles.len(), |at| range.end + at);
        let mut found = Vec::new();
        let mut at = start;
        while at < end {
            let run = at..self.roles[at..end].iter().position(|role| !role.folds()).map_or(end, |ends| at + ends);
            at = run.end + 1;
            found.extend(stretch(rows, &self.roles, run));
        }
        let first = self.stretches.partition_point(|stretch| stretch.rows.end <= start);
        let last = self.stretches.partition_point(|stretch| stretch.rows.start < end);
        let old = first..last.max(first);
        let is_new = self.stretches[old.clone()] != found[..];
        if is_new {
            self.stretches.splice(old, found);
        }
        (start..end, is_new)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(item: Json) -> Arc<Row> {
        Arc::new(Row::read(&item).unwrap_or_else(|| panic!("no row: {item}")))
    }

    /// A call from `began` to `ended`; 0 for one that still runs.
    fn call(id: &str, tool: &str, input: Json, began: i64, ended: i64) -> Arc<Row> {
        done(id, tool, input, began, ended, "ok", false)
    }

    fn done(id: &str, tool: &str, input: Json, began: i64, ended: i64, result: &str, failed: bool) -> Arc<Row> {
        let mut run = json!({ "callId": id, "startedAt": began, "count": 1, "completedCount": 0, "live": true });
        let mut meta = json!({});
        if ended > 0 {
            run["completedCount"] = json!(1);
            (run["completedAt"], run["result"], run["isError"]) = (json!(ended), json!(result), json!(failed));
            meta["status"] = json!(if failed { "failed" } else { "completed" });
        }
        read(json!({ "type": "toolCall", "id": id, "name": tool, "input": input, "run": run, "meta": meta }))
    }

    fn reads(id: &str, path: &str, began: i64) -> Arc<Row> {
        call(id, "read", json!({ "path": path }), began, began + 10)
    }

    fn thought(id: &str) -> Arc<Row> {
        read(json!({ "type": "reasoning", "id": id, "summary": [], "content": ["Hm."] }))
    }

    fn says(id: &str, text: &str) -> Arc<Row> {
        read(json!({ "type": "agentMessage", "id": id, "text": text }))
    }

    fn asks(id: &str) -> Arc<Row> {
        read(json!({ "type": "userMessage", "id": id, "displayText": "go", "content": [], "countsForPromptHistory": true }))
    }

    /// What a line would tell: each kind with its count, then what failed.
    fn told(stretch: &Stretch) -> Vec<String> {
        let kinds = stretch.kinds.iter().map(|Kind { deed, calls }| format!("{} {} {} by {calls}", deed.done, deed.count, deed.noun));
        kinds.chain((stretch.failed > 0).then(|| format!("{} failed", stretch.failed))).collect()
    }

    fn ten() -> Vec<Arc<Row>> {
        vec![
            asks("u"),
            thought("t1"),
            reads("a", "a.rs", 1_000),
            reads("b", "b.rs", 2_000),
            thought("t2"),
            call("c", "grep", json!({ "pattern": "fn" }), 3_000, 3_010),
            call("d", "glob", json!({ "pattern": "*.rs" }), 4_000, 4_010),
            reads("e", "./a.rs", 5_000),
            done("f", "edit", json!({ "file_path": "b.rs", "old_string": "x", "new_string": "y" }), 6_000, 6_010, "Error: old_string not found", true),
            call("g", "edit", json!({ "file_path": "b.rs", "old_string": "z", "new_string": "y" }), 7_000, 7_010),
            call("h", "shell", json!({ "command": "cargo test" }), 8_000, 48_000),
            call("i", "shell", json!({ "command": "cargo fmt" }), 48_500, 49_000),
            thought("t3"),
            says("z", "Done."),
        ]
    }

    #[test]
    fn a_stretch_tells_what_was_done_by_kind() {
        let steps = Steps::new(&ten());
        let [stretch] = steps.stretches() else { panic!("{:?}", steps.stretches()) };
        assert_eq!((stretch.rows.clone(), stretch.calls, stretch.goes_on), (1..13, 9, false), "the thoughts at its ends belong to it");
        // A file that was read twice is one file, and a failed attempt at an edit is told of beside the edits.
        assert_eq!(told(stretch), ["Read 2 file by 3", "Searched 2 pattern by 2", "Edited 1 file by 2", "Ran 2 command by 2", "1 failed"]);
        assert_eq!((stretch.took_ms, stretch.now.is_empty()), (Some(48_000), true));
        assert_eq!((steps.at(0), steps.at(13)), (None, None));
        assert!(steps.at(1).is_some() && steps.at(12).is_some());
    }

    #[test]
    fn fewer_than_three_calls_and_one_card_stay_as_they_are() {
        let two = [asks("u"), reads("a", "a", 1), thought("t"), reads("b", "b", 20), says("z", "Done.")];
        assert_eq!(Steps::new(&two).stretches(), []);
        let category = |count| json!({ "key": "Shell", "category": "Shell", "active": "Running", "done": "Ran", "noun": "command", "pluralNoun": "commands", "effect": false, "count": count });
        let group = |id: &str, count: usize| {
            let aggregate = json!({ "callIds": [], "categoryOrder": ["Shell"], "categories": { "Shell": category(count) }, "completedCount": count });
            let run = json!({ "count": count, "completedCount": count, "aggregate": aggregate, "result": "3 Ok", "startedAt": 5, "completedAt": 9 });
            read(json!({ "type": "toolCall", "id": id, "name": "__aggregate__", "input": {}, "run": run, "meta": { "status": "completed" } }))
        };
        assert_eq!(Steps::new(&[group("g", 3), says("z", "Done.")]).stretches(), [], "one card is one line already");
        let steps = Steps::new(&[group("g", 3), reads("a", "a", 20), says("z", "Done.")]);
        assert_eq!(told(&steps.stretches()[0]), ["Ran 3 command by 3", "Read 1 file by 1"], "a card of several calls counts them");
        assert_eq!(steps.stretches()[0].calls, 4);
    }

    #[test]
    fn a_card_for_the_person_stands_between_two_stretches() {
        let around = |card: Arc<Row>| {
            let first = [reads("a", "a", 1), reads("b", "b", 20), reads("c", "c", 40)];
            let then = [reads("d", "d", 100), thought("t"), reads("e", "e", 120), reads("f", "f", 140), says("z", "Done.")];
            let rows: Vec<_> = first.into_iter().chain([card]).chain(then).collect();
            Steps::new(&rows).stretches().iter().map(|stretch| (stretch.rows.start, stretch.rows.end)).collect::<Vec<_>>()
        };
        let meta = |code: &str, more: Json| {
            let mut meta = json!({ "code": code, "missing": [] });
            more.as_object().unwrap().iter().for_each(|(key, value)| meta[key] = value.clone());
            let run = json!({ "toolMeta": meta, "result": "x", "completedAt": 60 });
            read(json!({ "type": "toolCall", "id": "m", "name": "shell", "input": { "command": "x" }, "run": run, "meta": { "status": "failed" } }))
        };
        let apart = [(0, 3), (4, 8)];
        let question = json!({ "questions": [{ "question": "Which?", "header": "Pick", "options": [] }] });
        assert_eq!(around(call("q", "ask_user", question.clone(), 60, 0)), apart);
        assert_eq!(around(call("q", "ask_user", question, 60, 70)), apart, "and what was answered stays to be seen");
        assert_eq!(around(call("q", "agent", json!({ "agent": "worker", "prompt": "do it" }), 60, 70)), apart);
        assert_eq!(around(call("q", "goal", json!({ "action": "complete" }), 60, 70)), apart);
        assert_eq!(around(call("q", "ultracode", json!({ "action": "run" }), 60, 0)), apart, "its card comes a moment later");
        assert_eq!(around(meta("command-rule", json!({ "rule": "rm -rf" }))), apart);
        assert_eq!(around(says("m", "One moment.")), apart);
        let begun = "background task\ntask_id: task-2\nlabel: cargo build\nstatus: running\nstarted: 2026-12-22T22:49:01.533Z\nstarted in the background.";
        let mut beside = done("m", "shell", json!({ "command": "cargo build" }), 60, 70, begun, false);
        assert_eq!(around(beside.clone()), apart);
        let Some(Row::ToolCall { card, .. }) = Arc::get_mut(&mut beside) else { panic!("{beside:?}") };
        card.job.as_mut().expect("a job").state = Some(crate::JobState::Done);
        assert_eq!(around(beside), apart, "nothing moves when it ends");
        assert_eq!(around(call("q", "goal", json!({ "action": "status" }), 60, 70)), [(0, 8)], "a look at the goal is work");
        assert_eq!(around(says("m", " \n")), [(0, 8)], "a message without words is none");
    }

    /// The first and the last of the rows that a change reaches, for each place where it does.
    fn reached(steps: &mut Steps, rows: &[Arc<Row>], op: RowOp) -> Vec<(usize, usize)> {
        steps.apply(rows, &[op]).into_iter().map(|rows| (rows.start, rows.end - 1)).collect()
    }

    /// Feeds the rows one after the other, as a turn brings them, and answers the stretches after each.
    fn grow(rows: &[Arc<Row>]) -> Steps {
        let mut steps = Steps::default();
        for at in 0..rows.len() {
            steps.apply(&rows[..=at], &[RowOp::Splice { at, remove: 0, insert: 1 }]);
        }
        steps
    }

    #[test]
    fn while_it_goes_on_the_last_calls_are_seen() {
        let mut rows = vec![asks("u"), reads("a", "a", 100), reads("b", "b", 200)];
        assert_eq!(grow(&rows).stretches(), []);
        rows.push(call("c", "shell", json!({ "command": "x" }), 300, 0));
        let mut steps = grow(&rows);
        let shown = |steps: &Steps| (steps.stretches()[0].goes_on, steps.stretches()[0].now.clone(), steps.stretches()[0].took_ms);
        assert_eq!(shown(&steps), (true, 3..4, None));
        // It ends, and stays to be seen until the next begins.
        rows[3] = call("c", "shell", json!({ "command": "x" }), 300, 390);
        assert_eq!(reached(&mut steps, &rows, RowOp::Update(3)), [], "the line says the same");
        assert_eq!(shown(&steps), (true, 3..4, None));
        // Two at once, of which the first is done before the other.
        rows.extend([call("d", "read", json!({ "path": "d" }), 400, 0), call("e", "read", json!({ "path": "e" }), 401, 0)]);
        assert_eq!(reached(&mut steps, &rows, RowOp::Splice { at: 4, remove: 0, insert: 2 }), [(1, 5)]);
        assert_eq!(shown(&steps).1, 4..6);
        rows[4] = call("d", "read", json!({ "path": "d" }), 400, 410);
        steps.apply(&rows, &[RowOp::Update(4)]);
        assert_eq!(shown(&steps).1, 4..6, "nothing moves when one of them ends");
        rows[5] = call("e", "read", json!({ "path": "e" }), 401, 450);
        steps.apply(&rows, &[RowOp::Update(5)]);
        rows.push(thought("t"));
        steps.apply(&rows, &[RowOp::Splice { at: 6, remove: 0, insert: 1 }]);
        assert_eq!(shown(&steps), (true, 6..7, None), "it thinks now");
        // The provider opens a message. It is none before it has words, and with the first of them the stretch closes.
        rows.push(says("z", ""));
        steps.apply(&rows, &[RowOp::Splice { at: 7, remove: 0, insert: 1 }]);
        assert_eq!(shown(&steps), (true, 6..7, None));
        rows[7] = says("z", "Do");
        assert_eq!(reached(&mut steps, &rows, RowOp::Update(7)), [(1, 7)]);
        assert_eq!(shown(&steps), (false, 7..7, Some(350)));
        rows[7] = says("z", "Done.");
        assert_eq!(reached(&mut steps, &rows, RowOp::Update(7)), [], "words change no stretch");
    }

    /// However the rows came, what is told is the same as when the session is opened with all of them.
    #[test]
    fn a_session_that_is_opened_again_tells_the_same() {
        let all = [ten(), ten().split_off(1), vec![asks("v"), reads("x", "x", 1)], ten()].concat();
        let opened = Steps::new(&all);
        assert_eq!(opened.stretches().len(), 3);
        assert_eq!(grow(&all).stretches(), opened.stretches());
        // From its end, from its middle, and with rows that go again.
        let mut steps = Steps::new(&all[20..]);
        steps.apply(&all, &[RowOp::Splice { at: 0, remove: 0, insert: 20 }]);
        assert_eq!(steps.stretches(), opened.stretches());
        for cut in [1, 5, 13, 14, 20, 30] {
            let less = [&all[..cut], &all[cut + 4..]].concat();
            let mut steps = Steps::new(&all);
            steps.apply(&less, &[RowOp::Splice { at: cut, remove: 4, insert: 0 }]);
            assert_eq!(steps.stretches(), Steps::new(&less).stretches(), "without 4 rows from {cut} on");
            steps.apply(&all, &[RowOp::Splice { at: cut, remove: 0, insert: 4 }]);
            assert_eq!(steps.stretches(), opened.stretches(), "with them again");
        }
    }

    /// `cargo test --release -p coy-presentation speed -- --ignored --nocapture`
    #[test]
    #[ignore = "it measures, and says nothing about right or wrong"]
    fn speed() {
        let call = |at: usize| reads(&format!("c{at}"), &format!("src/{at}.rs"), at as i64 * 100);
        for (what, every) in [("in one stretch", 2_001), ("in stretches of 20", 20)] {
            let mut rows: Vec<_> =
                (0..2_000).flat_map(|at| (at % every == 0).then(|| says(&format!("s{at}"), "And now")).into_iter().chain([call(at)])).collect();
            let time = |name: &str, act: &mut dyn FnMut()| {
                let begun = std::time::Instant::now();
                (0..100).for_each(|_| act());
                println!("{what}: {name} {:?}", begun.elapsed() / 100);
            };
            time("from nothing", &mut || drop(Steps::new(&rows)));
            let mut steps = Steps::new(&rows);
            let last = rows.len() - 1;
            time("a card changes", &mut || drop(steps.apply(&rows, &[RowOp::Update(last)])));
            let mut at = rows.len();
            time("a card comes", &mut || {
                rows.push(call(at));
                steps.apply(&rows, &[RowOp::Splice { at, remove: 0, insert: 1 }]);
                at += 1;
            });
            rows.push(says("z", "Do"));
            steps.apply(&rows, &[RowOp::Splice { at, remove: 0, insert: 1 }]);
            time("words are added to a reply", &mut || drop(steps.apply(&rows, &[RowOp::Update(at)])));
        }
    }
}
