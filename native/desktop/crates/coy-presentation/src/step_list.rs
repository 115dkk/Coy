//! The steps that an agent has set itself for the request in hand. It keeps the list so as not to forget, and people see from it how far the work
//! is (ADR 0036). Here is decided which step is in hand, what counts, and whether anybody is at it; a screen only has the words for it.
//!
//! The core tells the list of a session in its snapshot's `state.todo`, then by `thread/todo/updated`, and takes one of which nothing is left away
//! with the next prompt. The agents that work beside the session's own say how far they are in the thread's `agents`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mixdog_app_server_client::Json;
use mixdog_protocol::ThreadSummary;
use mixdog_view_model::tool_primitives::display_agent_name;

/// Between two turns nothing works for a moment, when a prompt waits or a goal goes on. Only after this long is work said to have stopped.
pub const STANDS_STILL: Duration = Duration::from_millis(2500);

/// What the core calls the phase of steps that were given none.
const NO_PHASE: &str = "Tasks";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Open,
    /// The one that is worked on. There is at most one.
    InHand,
    Done,
    /// The agent has given it up. It counts neither as done nor as something that is left.
    Dropped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub words: String,
    /// How many steps before it in the list have the same words. With them it tells a step from every other one, also once the list has changed.
    pub nth: usize,
    /// What the agent has noted of it: what came of it, or why it was dropped.
    pub note: Option<String>,
    pub state: StepState,
}

/// Steps that belong together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepPhase {
    /// `None` for the steps that were given no phase.
    pub name: Option<String>,
    pub steps: Vec<Step>,
}

/// How many steps are done, of those that are not dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepCount {
    pub done: usize,
    pub of: usize,
}

impl StepCount {
    /// From 0 to 1.
    pub fn part(self) -> f32 {
        if self.of == 0 { 0. } else { self.done.min(self.of) as f32 / self.of as f32 }
    }

    pub fn is_all(self) -> bool {
        self.of > 0 && self.done >= self.of
    }
}

/// How far somebody is, in the few words in which the core tells it where the list itself is not: in the summary of a thread, and of an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HowFar {
    pub count: StepCount,
    /// The step in hand, where it is told.
    pub in_hand: Option<String>,
}

impl HowFar {
    /// From `{ completed, total, current? }`; `None` where there is no list. Unlike the total of a session's list, this one is without the dropped
    /// steps.
    pub fn read(todo: &Json) -> Option<Self> {
        let number = |key: &str| todo[key].as_u64().and_then(|count| usize::try_from(count).ok());
        let count = StepCount { done: number("completed")?, of: number("total")? };
        (count.of > 0).then(|| HowFar { count, in_hand: words(&todo["current"]) })
    }

    /// As the row of a session in the list says it.
    pub fn of(summary: &ThreadSummary) -> Option<Self> {
        let todo = summary.todo.as_ref()?;
        let count = StepCount { done: todo.completed as usize, of: todo.total as usize };
        (count.of > 0).then(|| HowFar { count, in_hand: todo.current.clone() })
    }
}

/// The steps of one session, never without any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepList {
    phases: Vec<StepPhase>,
}

/// The words of `value` on one line.
fn words(value: &Json) -> Option<String> {
    value.as_str().map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|text| !text.is_empty())
}

impl StepList {
    /// `None` where there is none.
    pub(crate) fn read(todo: &Json) -> Option<Self> {
        let list = |value: &Json| value.as_array().cloned().unwrap_or_default();
        let mut before: HashMap<String, usize> = HashMap::new();
        let mut step = |step: &Json| {
            let state = match step["status"].as_str() {
                Some("in_progress") => StepState::InHand,
                Some("completed") => StepState::Done,
                Some("abandoned") => StepState::Dropped,
                _ => StepState::Open,
            };
            let content = words(&step["content"])?;
            let same = before.entry(content.clone()).or_default();
            *same += 1;
            Some(Step { nth: *same - 1, words: content, note: words(&step["note"]), state })
        };
        let phase = |phase: &Json| StepPhase {
            name: words(&phase["name"]).filter(|name| name != NO_PHASE),
            steps: list(&phase["tasks"]).iter().filter_map(&mut step).collect(),
        };
        let phases: Vec<_> = list(&todo["phases"]).iter().map(phase).filter(|phase| !phase.steps.is_empty()).collect();
        (!phases.is_empty()).then_some(StepList { phases })
    }

    fn steps(&self) -> impl Iterator<Item = &Step> {
        self.phases.iter().flat_map(|phase| &phase.steps)
    }

    pub fn count(&self) -> StepCount {
        let count = |state: StepState| self.steps().filter(|step| step.state == state).count();
        StepCount { done: count(StepState::Done), of: self.steps().count() - count(StepState::Dropped) }
    }

    /// The step that is worked on, else the one that is next.
    pub fn in_hand(&self) -> Option<&Step> {
        self.steps().find(|step| step.state == StepState::InHand).or_else(|| self.steps().find(|step| step.state == StepState::Open))
    }

    /// Whether the phases are worth a heading: one alone says nothing.
    pub fn has_phases(&self) -> bool {
        self.phases.len() > 1
    }

    /// What is left, the step in hand first and its phase with it. The others keep the order of the list.
    pub fn left(&self) -> Vec<(&StepPhase, Vec<&Step>)> {
        let in_hand = self.in_hand();
        let is_in_hand = |step: &Step| in_hand.is_some_and(|other| std::ptr::eq(step, other));
        let left = self.phases.iter().map(|phase| {
            let mut steps: Vec<_> = phase.steps.iter().filter(|step| matches!(step.state, StepState::Open | StepState::InHand)).collect();
            steps.sort_by_key(|step| !is_in_hand(step));
            (phase, steps)
        });
        let mut left: Vec<_> = left.filter(|(_, steps)| !steps.is_empty()).collect();
        left.sort_by_key(|(_, steps)| !is_in_hand(steps[0]));
        left
    }

    /// The steps that are done, or those that were dropped, in the order of the list.
    pub fn over(&self, state: StepState) -> Vec<&Step> {
        self.steps().filter(|step| step.state == state).collect()
    }
}

/// How far an agent is that works beside the session's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSteps {
    /// The name that it was given for this work, else what it is.
    pub name: String,
    /// `None` when it keeps no list.
    pub count: Option<StepCount>,
    pub in_hand: Option<String>,
    /// It waits for the person.
    pub waits: bool,
}

impl AgentSteps {
    /// The agents that are at work, from the thread's `agents`.
    pub(crate) fn read(agents: &Json) -> Vec<Self> {
        let is_at_work = |status: &str| {
            let status = status.to_ascii_lowercase().replace(['-', ' '], "_");
            matches!(status.as_str(), "running" | "starting" | "connecting" | "requesting" | "streaming" | "tool_running" | "queued" | "pending")
        };
        let read = |worker: &Json| {
            let name = words(&worker["tag"]).or_else(|| words(&worker["agent"]).map(|name| display_agent_name(&name)))?;
            let far = HowFar::read(&worker["todo"]);
            let (count, in_hand) = far.map_or((None, None), |far| (Some(far.count), far.in_hand));
            Some(AgentSteps { name, count, in_hand, waits: !worker["awaitingUser"].is_null() })
        };
        let workers = agents["agentWorkers"].as_array().into_iter().flatten();
        let mut told: Vec<_> = workers.filter(|worker| worker["status"].as_str().is_some_and(is_at_work)).filter_map(read).collect();
        // The core has them in no order that lasts, and a line that is read must not change its place.
        told.sort_by(|a, b| a.name.cmp(&b.name));
        told
    }
}

/// Whether anybody is at the steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    GoesOn,
    /// It goes on once the person has answered something.
    Waits,
    /// Some are left, and nobody is at them.
    Stopped,
    /// None is left.
    Finished,
}

/// When it is to be said that nobody is at the steps any more: [`STANDS_STILL`] after somebody was seen at them, and at once of a list that nobody was
/// at when it was first looked at.
#[derive(Debug, Default)]
pub struct Stillness {
    pace: Option<Pace>,
    from: Option<Instant>,
}

impl Stillness {
    /// `pace`: how the steps stand now, `None` where there are none.
    pub fn follow(&mut self, pace: Option<Pace>, now: Instant) {
        self.from = match (self.pace, pace) {
            // A list that changes does not begin the while anew.
            (Some(Pace::Stopped), Some(Pace::Stopped)) => self.from,
            (None, Some(Pace::Stopped)) => Some(now),
            (Some(_), Some(Pace::Stopped)) => Some(now + STANDS_STILL),
            _ => None,
        };
        self.pace = pace;
    }

    pub fn is_still(&self, now: Instant) -> bool {
        self.from.is_some_and(|from| from <= now)
    }

    /// When [`Self::is_still`] becomes true by the time alone.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        self.from.filter(|from| *from > now)
    }
}

/// How far the work of a session is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Steps {
    pub list: Arc<StepList>,
    /// The agents that work beside the session's own now.
    pub agents: Arc<Vec<AgentSteps>>,
    pub pace: Pace,
}

impl Steps {
    /// `works`: a turn runs, or something that it waits for. `waits`: that needs the person. `None` where there is nothing to say: every step was
    /// dropped.
    pub(crate) fn of(list: &Arc<StepList>, agents: &Arc<Vec<AgentSteps>>, works: bool, waits: bool) -> Option<Self> {
        let count = list.count();
        let pace = match () {
            () if count.of == 0 => return None,
            () if count.is_all() => Pace::Finished,
            () if waits && agents.iter().all(|agent| agent.waits) => Pace::Waits,
            () if works || !agents.is_empty() => Pace::GoesOn,
            () => Pace::Stopped,
        };
        Some(Steps { list: list.clone(), agents: agents.clone(), pace })
    }

    /// The same in few words, as the summary of a thread has it.
    pub fn how_far(&self) -> HowFar {
        HowFar { count: self.list.count(), in_hand: self.list.in_hand().map(|step| step.words.clone()) }
    }

    /// One without phases and agents, for a test of what is said of it.
    #[doc(hidden)]
    pub fn for_test(steps: &[(&str, StepState)], pace: Pace) -> Self {
        let steps = steps.iter().map(|(words, state)| Step { words: (*words).into(), nth: 0, note: None, state: *state }).collect();
        Steps { list: Arc::new(StepList { phases: vec![StepPhase { name: None, steps }] }), agents: Arc::default(), pace }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A list as the core tells it: each step with its status, and a note where there is one.
    fn list(phases: &[(&str, &[(&str, &str)])]) -> StepList {
        let phases = phases.iter().map(|(name, steps)| {
            let steps = steps.iter().map(|(content, status)| json!({ "content": content, "status": status }));
            json!({ "name": name, "tasks": steps.collect::<Vec<_>>() })
        });
        StepList::read(&json!({ "phases": phases.collect::<Vec<_>>() })).unwrap()
    }

    fn left(list: &StepList) -> Vec<(Option<&str>, Vec<&str>)> {
        list.left().into_iter().map(|(phase, steps)| (phase.name.as_deref(), steps.into_iter().map(|step| step.words.as_str()).collect())).collect()
    }

    #[test]
    fn a_dropped_step_counts_neither_as_done_nor_as_left() {
        // As a core said it after a `drop` and a `done`.
        let told = json!({"phases":[
            {"name":"준비","tasks":[{"content":"가","status":"completed","note":"14줄에서 읽습니다."},{"content":"나","status":"abandoned","note":"필요 없음"}]},
            {"name":"구현","tasks":[{"content":"다","status":"in_progress"},{"content":"라","status":"pending"}]}
        ],"completed":1,"abandoned":1,"total":4});
        let list = StepList::read(&told).unwrap();
        assert_eq!(list.count(), StepCount { done: 1, of: 3 });
        assert_eq!(list.in_hand().map(|step| step.words.as_str()), Some("다"));
        assert_eq!(left(&list), [(Some("구현"), vec!["다", "라"])]);
        let noted = |state| list.over(state).into_iter().map(|step| (step.words.as_str(), step.note.as_deref())).collect::<Vec<_>>();
        assert_eq!(noted(StepState::Done), [("가", Some("14줄에서 읽습니다."))]);
        assert_eq!(noted(StepState::Dropped), [("나", Some("필요 없음"))]);
        assert!(list.has_phases());
    }

    #[test]
    fn there_is_no_list_without_a_step() {
        for none in [Json::Null, json!({}), json!({ "phases": [] }), json!({ "phases": [{ "name": "Tasks", "tasks": [{ "content": " " }] }] })] {
            assert_eq!(StepList::read(&none), None);
        }
    }

    #[test]
    fn the_step_in_hand_comes_first_with_its_phase() {
        let plain = list(&[("Tasks", &[("a", "completed"), ("b", "in_progress"), ("c", "pending")])]);
        assert_eq!(left(&plain), [(None, vec!["b", "c"])], "the core's own name for no phase is none");
        assert!(!plain.has_phases());
        let later = list(&[("One", &[("a", "pending"), ("b", "pending")]), ("Two", &[("c", "pending"), ("d", "in_progress"), ("e", "pending")])]);
        assert_eq!(left(&later), [(Some("Two"), vec!["d", "c", "e"]), (Some("One"), vec!["a", "b"])]);
        let next = list(&[("Tasks", &[("a", "completed"), ("b", "pending"), ("c", "pending")])]);
        assert_eq!(next.in_hand().map(|step| step.words.as_str()), Some("b"), "of a list that names none, the next one is");
    }

    #[test]
    fn a_step_is_known_again_by_its_words_and_by_how_many_before_it_have_the_same() {
        let told = list(&[("One", &[("test", "completed"), ("write", "in_progress")]), ("Two", &[("test", "pending"), (" test ", "pending")])]);
        let nth: Vec<_> = told.steps().map(|step| (step.words.as_str(), step.nth)).collect();
        assert_eq!(nth, [("test", 0), ("write", 0), ("test", 1), ("test", 2)]);
    }

    #[test]
    fn how_far_a_session_is_comes_in_few_words_too() {
        let read = |todo: Json| HowFar::read(&todo).map(|far| (far.count.done, far.count.of, far.in_hand));
        assert_eq!(read(json!({ "completed": 3, "total": 8 })), Some((3, 8, None)));
        assert_eq!(read(json!({ "completed": 3, "total": 8, "current": " Write \n tests " })), Some((3, 8, Some("Write tests".into()))));
        for none in [Json::Null, json!({}), json!({ "completed": 0, "total": 0 }), json!({ "completed": "3", "total": 8 }), json!({ "total": 8 })] {
            assert_eq!(read(none), None);
        }
        let row = |todo: Json| {
            let row = json!({
                "id": "s1", "preview": "", "title": "", "updatedAt": 1, "messageCount": 1, "cwd": "/w", "classification": {}, "projectPath": null, "todo": todo
            });
            HowFar::of(&serde_json::from_value(row).unwrap()).map(|far| (far.count.done, far.count.of, far.in_hand))
        };
        assert_eq!(row(json!({ "completed": 3, "total": 8, "current": "Write tests" })), Some((3, 8, Some("Write tests".into()))), "in the list");
        assert_eq!([row(Json::Null), row(json!({ "completed": 0, "total": 0 }))], [None, None]);
        let steps = Steps::for_test(&[("a", StepState::Done), ("b", StepState::Dropped), ("c", StepState::Open)], Pace::GoesOn);
        assert_eq!(steps.how_far(), HowFar { count: StepCount { done: 1, of: 2 }, in_hand: Some("c".into()) });
    }

    #[test]
    fn work_that_was_seen_to_go_on_is_said_to_have_stopped_only_after_a_while() {
        let (start, second) = (Instant::now(), Duration::from_secs(1));
        let mut still = Stillness::default();
        still.follow(Some(Pace::GoesOn), start);
        still.follow(Some(Pace::Stopped), start);
        assert!(!still.is_still(start + second));
        still.follow(Some(Pace::Stopped), start + second);
        assert_eq!(still.due(start + second), Some(start + STANDS_STILL), "a list that changes does not begin the while anew");
        assert!(still.is_still(start + STANDS_STILL) && still.due(start + STANDS_STILL).is_none());
        still.follow(Some(Pace::GoesOn), start + STANDS_STILL);
        assert!(!still.is_still(start + STANDS_STILL * 9));

        let mut opened = Stillness::default();
        opened.follow(Some(Pace::Stopped), start);
        assert!(opened.is_still(start), "it had stopped before anybody looked");
        opened.follow(None, start);
        assert!(!opened.is_still(start) && opened.due(start).is_none());
    }

    #[test]
    fn the_part_that_is_done_is_never_more_than_the_whole() {
        assert_eq!([(0, 5), (3, 4), (4, 4), (5, 4), (0, 0)].map(|(done, of)| StepCount { done, of }.part()), [0., 0.75, 1., 1., 0.]);
        assert_eq!([(3, 4), (4, 4), (0, 0)].map(|(done, of)| StepCount { done, of }.is_all()), [false, true, false]);
    }

    #[test]
    fn only_the_agents_at_work_are_told() {
        // As a core said it, but for what no client reads.
        let agents = json!({ "agentJobs": [{ "tag": "i18n", "status": "running" }], "agentWorkers": [
            { "tag": "i18n", "agent": "worker", "status": "running", "stage": "running", "todo": { "completed": 1, "total": 3, "current": "한국어 쓰기" } },
            { "tag": "tests", "agent": "worker", "status": "running", "awaitingUser": "approval" },
            { "tag": null, "agent": "reviewer", "status": "running", "todo": { "completed": 0, "total": 0 } },
            { "tag": "docs", "agent": "worker", "status": "idle", "todo": { "completed": 2, "total": 2 } },
        ] });
        let agent = |name: &str, count: Option<(usize, usize)>, in_hand: Option<&str>, waits| AgentSteps {
            name: name.into(),
            count: count.map(|(done, of)| StepCount { done, of }),
            in_hand: in_hand.map(str::to_owned),
            waits,
        };
        let told = [agent("Reviewer", None, None, false), agent("i18n", Some((1, 3)), Some("한국어 쓰기"), false), agent("tests", None, None, true)];
        assert_eq!(AgentSteps::read(&agents), told);
        let mut turned = agents.clone();
        turned["agentWorkers"].as_array_mut().unwrap().reverse();
        assert_eq!(AgentSteps::read(&turned), told, "each keeps its place");
        assert_eq!(AgentSteps::read(&Json::Null), []);
    }

    #[test]
    fn work_rests_only_when_nobody_is_at_it() {
        let open = Arc::new(list(&[("Tasks", &[("a", "completed"), ("b", "in_progress")])]));
        let done = Arc::new(list(&[("Tasks", &[("a", "completed"), ("b", "abandoned")])]));
        let dropped = Arc::new(list(&[("Tasks", &[("a", "abandoned")])]));
        let nobody = Arc::new(Vec::new());
        let agent = |waits| Arc::new(vec![AgentSteps { name: "i18n".into(), count: None, in_hand: None, waits }]);
        let pace = |list: &Arc<StepList>, agents: &Arc<Vec<AgentSteps>>, works, waits| Steps::of(list, agents, works, waits).map(|steps| steps.pace);
        assert_eq!(pace(&open, &nobody, true, false), Some(Pace::GoesOn));
        assert_eq!(pace(&open, &nobody, false, false), Some(Pace::Stopped));
        assert_eq!(pace(&open, &agent(false), false, false), Some(Pace::GoesOn), "the turn has ended, and an agent of it goes on");
        assert_eq!(pace(&open, &nobody, true, true), Some(Pace::Waits));
        assert_eq!(pace(&open, &agent(true), true, true), Some(Pace::Waits));
        assert_eq!(pace(&open, &agent(false), true, true), Some(Pace::GoesOn), "one waits, and the other goes on");
        assert_eq!((pace(&done, &nobody, true, false), pace(&done, &nobody, false, false)), (Some(Pace::Finished), Some(Pace::Finished)));
        assert_eq!((pace(&dropped, &nobody, true, false), pace(&dropped, &nobody, false, false)), (None, None));
    }
}
