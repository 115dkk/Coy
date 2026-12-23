//! The runs of ultracode (ADR 0022): a script that the head wrote goes on in the background with agents of its own. The core tells
//! of a run in three places: the call that starts it, how it stands now (`ultracode/run/updated`, `ultracode/list`), and a message
//! to the head at its end. Here they are joined by the run's id, and what a card says of a run is decided without a screen.

use std::sync::Arc;

use indexmap::IndexMap;
pub use mixdog_app_protocol::v2::ultracode::{
    UltracodeAgent as RunAgent, UltracodeAgentState as RunAgentState, UltracodePhase as RunPhase, UltracodeReadResponse as RunFiles, UltracodeRun as Run,
    UltracodeRunState as RunState,
};
use mixdog_app_server_client::Json;
use mixdog_protocol::MaybeBlob;
use mixdog_protocol::item::ToolRun;
use mixdog_view_model::tool_primitives::normalize_tool_name;

use crate::jobs::failure;
use crate::rows::Failure;

/// The tool's name, the code of its results, and the surface of the message at a run's end.
const ULTRACODE: &str = "ultracode";
/// What the core begins the reason with when it gave a run up because its account was refused.
const REFUSED: &str = "agents in a row failed for a reason of the provider's account, so no more were started: ";
/// The core's own words for a run that was going when it ended.
const LEFT: &str = "Coy ended while the run was going.";

/// What a card has to do with its run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunPart {
    /// The call that started it. Its card is the run's.
    Begun,
    /// The head asked how it stands.
    Checked,
    /// The head stopped it.
    Stopped,
    /// The message that tells the head of its end.
    Ended(RunState),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunCard {
    pub id: String,
    pub part: RunPart,
    /// As the call or the script has it, for as long as the run itself is not known.
    name: String,
    /// The run's folder, as the call that started it was told.
    pub folder: Option<String>,
    /// How it stands, once the core has said so. The card that started it has the newest; the others only follow its state.
    pub run: Option<Arc<Run>>,
}

impl RunCard {
    /// The run that a card is about; `None` for a card of other work, and for a call that has started none.
    pub(crate) fn read(tool: &str, input: &Json, run: &ToolRun) -> Option<Self> {
        let text = |key: &str| input[key].as_str().unwrap_or_default();
        if text("surface") == ULTRACODE && text("type") == "result" {
            let state = match text("status") {
                "completed" => RunState::Done,
                "cancelled" | "canceled" => RunState::Stopped,
                _ => RunState::Failed,
            };
            let id = Some(text("task_id")).filter(|id| !id.is_empty())?.to_owned();
            return Some(Self { id, part: RunPart::Ended(state), name: String::new(), folder: None, run: None });
        }
        if normalize_tool_name(tool) != ULTRACODE || run.is_error == Some(true) {
            return None;
        }
        let part = match text("action") {
            "status" => RunPart::Checked,
            "stop" => RunPart::Stopped,
            _ => RunPart::Begun,
        };
        let answer = match &run.result {
            Some(MaybeBlob::Inline(answer)) => answer.as_str(),
            _ => "",
        };
        // `Started run ultra_1 ("review-files"). Its result …`
        let begun = answer.lines().next().and_then(|line| line.strip_prefix("Started run ")?.split_once(' ')).filter(|_| part == RunPart::Begun);
        // The core leaves the id out of the item's `toolMeta`, where it is meant to be. The answer names the run as well, and a call
        // about one that goes on names it itself.
        let told = run.tool_meta.as_ref().filter(|meta| meta.code == ULTRACODE)?.run_id.clone();
        let named = || if part == RunPart::Begun { Some(begun?.0.to_owned()) } else { Some(text("run_id").trim().to_owned()) };
        let id = told.or_else(named)?;
        let name = begun.and_then(|(_, rest)| Some(rest.strip_prefix("(\"")?.rsplit_once("\")")?.0.to_owned())).unwrap_or_default();
        let folder = answer.lines().find_map(|line| line.strip_prefix("Folder: ")).filter(|_| begun.is_some()).map(str::to_owned);
        Some(Self { id, part, name, folder, run: None })
    }

    /// Empty when nobody has said it.
    pub fn name(&self) -> &str {
        self.run.as_ref().map_or(&self.name, |run| &run.name)
    }

    /// Takes over how the run stands, and answers whether the card shows something new by that.
    pub(crate) fn follow(&mut self, run: &Arc<Run>) -> bool {
        let same = self.run.as_ref().is_some_and(|held| Arc::ptr_eq(held, run) || (self.part != RunPart::Begun && held.state == run.state));
        if !same {
            self.run = Some(run.clone());
        }
        !same
    }
}

/// For a call that has started no run, because it is on its way or was refused: the name in the script's `meta`.
pub(crate) fn name_in_call(tool: &str, input: &Json) -> Option<String> {
    if normalize_tool_name(tool) != ULTRACODE {
        return None;
    }
    let quoted = ['\'', '"', '`'];
    let name = || {
        let meta = input["script"].as_str()?.split_once("meta")?.1;
        let value = meta.split_once("name")?.1.trim_start_matches(quoted).trim_start().strip_prefix(':')?.trim_start();
        let quote = value.chars().next().filter(|sign| quoted.contains(sign))?;
        value[1..].split_once(quote).map(|(name, _)| name.to_owned())
    };
    Some(name().unwrap_or_default())
}

/// How far a run, or a phase of one, is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    /// Those with an answer, one from an earlier run included.
    pub done: u32,
    pub failed: u32,
    /// Those that were stopped before they had an answer: by themselves, or with the run. The core counts them as failed.
    pub stopped: u32,
    /// Those that work now.
    pub working: u32,
    /// Those that the script has asked for so far.
    pub all: u32,
}

impl Progress {
    pub fn of_run(run: &Run) -> Self {
        Self::of(run.phases.iter().flat_map(|phase| &phase.agents))
    }

    pub fn of_phase(phase: &RunPhase) -> Self {
        Self::of(&phase.agents)
    }

    fn of<'a>(agents: impl IntoIterator<Item = &'a RunAgent>) -> Self {
        let mut sum = Self::default();
        for agent in agents {
            sum.all += 1;
            match agent.state {
                RunAgentState::Done | RunAgentState::Kept => sum.done += 1,
                RunAgentState::Failed => sum.failed += 1,
                RunAgentState::Stopped => sum.stopped += 1,
                RunAgentState::Running => sum.working += 1,
                RunAgentState::Queued => {}
            }
        }
        sum
    }

    /// The shares of the work that is done, that failed and that was stopped.
    pub fn shares(self) -> [f32; 3] {
        [self.done, self.failed, self.stopped].map(|count| if self.all == 0 { 0. } else { count as f32 / self.all as f32 })
    }
}

/// The places of the `most` things that say the most, in their own order: `rank` gives each its weight, the smallest first.
pub fn foremost(count: usize, most: usize, rank: impl Fn(usize) -> u8) -> Vec<usize> {
    let mut places: Vec<usize> = (0..count).collect();
    if count > most {
        places.sort_by_key(|&at| rank(at));
        places.truncate(most);
        places.sort_unstable();
    }
    places
}

/// What a list of agents that is cut short shows first: what failed, then what works.
pub fn agent_rank(agent: &RunAgent) -> u8 {
    match agent.state {
        RunAgentState::Failed => 0,
        RunAgentState::Running => 1,
        _ => 2,
    }
}

/// The same for phases: one that works, then one with failures, then one that has begun.
pub fn phase_rank(phase: &RunPhase) -> u8 {
    match Progress::of_phase(phase) {
        progress if progress.working > 0 => 0,
        progress if progress.failed > 0 => 1,
        progress if progress.all > 0 => 2,
        _ => 3,
    }
}

/// Why a run has no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunFailure {
    /// The provider refused one agent after the other.
    Account(Box<Failure>),
    /// The core it went on in ended.
    CoreEnded,
    /// The script stopped with this error.
    Script(String),
}

impl RunFailure {
    pub fn of(run: &Run) -> Option<Self> {
        let error = run.error.as_deref().map(str::trim).filter(|error| !error.is_empty())?;
        if error == LEFT {
            return Some(Self::CoreEnded);
        }
        let refused = error.split_once(REFUSED).and_then(|(_, why)| failure(why, run.ended_at));
        Some(refused.map_or_else(|| Self::Script(error.to_owned()), Self::Account))
    }
}

/// Why an agent has no answer.
pub fn agent_failure(agent: &RunAgent) -> Option<Box<Failure>> {
    failure(agent.error.as_deref()?, agent.ended_at)
}

/// How long it took, or has taken at `now_ms`.
pub fn took_ms(started: Option<i64>, ended: Option<i64>, now_ms: i64) -> Option<u64> {
    u64::try_from(ended.unwrap_or(now_ms) - started?).ok()
}

struct Held {
    run: Arc<Run>,
    /// The last question that had been asked when this was said.
    known: u64,
}

/// The runs of one session, by their ids.
#[derive(Default)]
pub(crate) struct Runs {
    held: IndexMap<String, Held>,
    questions: u64,
}

impl Runs {
    pub fn get(&self, id: &str) -> Option<&Arc<Run>> {
        self.held.get(id).map(|held| &held.run)
    }

    /// Oldest first.
    pub fn list(&self) -> Vec<Arc<Run>> {
        let mut runs: Vec<_> = self.held.values().map(|held| held.run.clone()).collect();
        runs.sort_by_key(|run| run.started_at);
        runs
    }

    pub fn go_on(&self) -> bool {
        self.held.values().any(|held| held.run.state == RunState::Running)
    }

    /// The feed says how a run stands now. Answers whether that is news.
    pub fn tell(&mut self, run: Run) -> bool {
        self.take(run, self.questions)
    }

    /// Numbers a question for all the runs.
    pub fn ask(&mut self) -> u64 {
        self.questions += 1;
        self.questions
    }

    /// What was answered to the question `asked`. It is older than what the feed has said since, and than the answer to a later one.
    pub fn answer(&mut self, asked: u64, runs: Vec<Run>) -> bool {
        let mut news = false;
        for run in runs {
            if self.held.get(&run.id).is_none_or(|held| held.known < asked) {
                news |= self.take(run, asked);
            }
        }
        news
    }

    fn take(&mut self, run: Run, known: u64) -> bool {
        match self.held.get_mut(&run.id) {
            // A run that has ended does not go on.
            Some(held) if held.run.state != RunState::Running && run.state == RunState::Running => false,
            Some(held) => {
                held.known = known;
                let news = *held.run != run;
                if news {
                    held.run = Arc::new(run);
                }
                news
            }
            None => {
                self.held.insert(run.id.clone(), Held { run: Arc::new(run), known });
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    fn agent(index: u32, state: &str) -> Json {
        json!({ "index": index, "label": format!("a{index}"), "state": state })
    }

    fn run(id: &str, state: &str, agents: &[Json]) -> Run {
        let count = |states: &[&str]| agents.iter().filter(|agent| states.contains(&agent["state"].as_str().unwrap())).count();
        let counts = json!({
            "queued": count(&["queued"]), "running": count(&["running"]), "done": count(&["done"]), "failed": count(&["failed", "stopped"]),
            "kept": count(&["kept"]),
        });
        Run::deserialize(json!({
            "id": id, "name": "review", "description": "", "state": state, "startedAt": 1_000, "phases": [{ "title": "Read", "agents": agents }],
            "agents": counts, "outputTokens": 0, "log": [],
        }))
        .unwrap()
    }

    #[test]
    fn an_answer_that_comes_late_undoes_nothing() {
        let agents = |state: &str| [agent(0, state)];
        // Asked A, asked B, answered A, answered B; and the other way round.
        for a_first in [true, false] {
            let mut runs = Runs::default();
            let (a, b) = (runs.ask(), runs.ask());
            let (older, newer) = (run("r", "running", &agents("queued")), run("r", "running", &agents("running")));
            if a_first {
                assert!(runs.answer(a, vec![older]) && runs.answer(b, vec![newer]));
            } else {
                assert!(runs.answer(b, vec![newer]) && !runs.answer(a, vec![older]));
            }
            assert_eq!(runs.get("r").unwrap().agents.running, 1);
        }

        let mut runs = Runs::default();
        assert!(runs.tell(run("r", "running", &agents("queued"))) && !runs.tell(run("r", "running", &agents("queued"))));
        let asked = runs.ask();
        assert!(runs.tell(run("r", "running", &agents("running"))) && runs.go_on());
        assert!(!runs.answer(asked, vec![run("r", "running", &agents("queued"))]), "the feed has said more since");
        let asked = runs.ask();
        assert!(runs.answer(asked, vec![run("r", "done", &agents("done"))]) && !runs.go_on(), "its end was not heard while the link was down");
        assert!(!runs.tell(run("r", "running", &agents("running"))), "it does not begin anew");
    }

    #[test]
    fn a_card_knows_its_part_in_the_run() {
        let read = |input: Json, tool_run: Json| RunCard::read("ultracode", &input, &ToolRun::deserialize(tool_run).unwrap());
        let meta = json!({ "code": "ultracode", "missing": [], "runId": "ultra_1" });
        let text = "Started run ultra_1 (\"review (\"all\")\"). Its result reaches you as a message when the run ends.\nFolder: /d/ultra_1";
        let begun = read(json!({ "action": "run", "script": "x" }), json!({ "toolMeta": meta, "result": text })).unwrap();
        assert_eq!((begun.id.as_str(), begun.part, begun.name(), begun.folder.as_deref()), ("ultra_1", RunPart::Begun, "review (\"all\")", Some("/d/ultra_1")));
        let part = |action: &str| read(json!({ "action": action, "run_id": "ultra_1" }), json!({ "toolMeta": meta })).unwrap().part;
        assert_eq!([part("status"), part("stop")], [RunPart::Checked, RunPart::Stopped]);
        // As the core sends it today.
        let without = json!({ "code": "ultracode", "missing": [] });
        assert_eq!(read(json!({ "action": "run", "script": "x" }), json!({ "toolMeta": without, "result": text })), Some(begun));
        let checked =
            read(json!({ "action": "status", "run_id": "ultra_1" }), json!({ "toolMeta": without, "result": "Run ultra_1 \"x\": running." })).unwrap();
        assert_eq!((checked.id.as_str(), checked.part, checked.folder), ("ultra_1", RunPart::Checked, None));
        let ended = |status: &str| {
            let input = json!({ "type": "result", "status": status, "task_id": "ultra_1", "surface": "ultracode" });
            RunCard::read("task", &input, &ToolRun::default()).unwrap().part
        };
        assert_eq!(ended("completed"), RunPart::Ended(RunState::Done));
        assert_eq!([ended("cancelled"), ended("failed")], [RunPart::Ended(RunState::Stopped), RunPart::Ended(RunState::Failed)]);
        assert_eq!(read(json!({ "action": "run" }), json!({ "result": "Error: ultracode: line 3" })), None, "it was refused");
        assert_eq!(read(json!({ "type": "result", "task_id": "t", "surface": "agent" }), json!({})), None);
    }

    #[test]
    fn only_the_runs_own_card_follows_every_step() {
        let (first, next) = (Arc::new(run("r", "running", &[agent(0, "queued")])), Arc::new(run("r", "running", &[agent(0, "running")])));
        let over = Arc::new(run("r", "done", &[agent(0, "done")]));
        let news = |part| {
            let mut card = RunCard { id: "r".into(), part, name: String::new(), folder: None, run: None };
            [&first, &first, &next, &over].map(|run| card.follow(run))
        };
        assert_eq!(news(RunPart::Begun), [true, false, true, true]);
        assert_eq!(news(RunPart::Checked), [true, false, false, true]);
    }

    #[test]
    fn a_call_without_a_run_is_named_by_its_script() {
        let name = |script: &str| name_in_call("ultracode", &json!({ "action": "run", "script": script }));
        assert_eq!(name("export const meta = {\n  name: 'review-files',\n}").as_deref(), Some("review-files"));
        assert_eq!(name("export const meta = { \"name\": \"검토\" }").as_deref(), Some("검토"));
        assert_eq!([name("return 1"), name("const meta = { name: x }"), name("meta name:")], [Some(String::new()), Some(String::new()), Some(String::new())]);
        assert_eq!(name_in_call("shell", &json!({ "script": "meta = { name: 'x' }" })), None);
    }

    #[test]
    fn progress_counts_what_failed_apart() {
        let agents = ["done", "kept", "failed", "stopped", "running", "queued"].iter().enumerate().map(|(at, state)| agent(at as u32, state));
        let run = run("r", "running", &agents.collect::<Vec<_>>());
        let expected = Progress { done: 2, failed: 1, stopped: 1, working: 1, all: 6 };
        assert_eq!((Progress::of_run(&run), Progress::of_phase(&run.phases[0])), (expected, expected));
        assert_eq!(Progress::default().shares(), [0.; 3], "a phase that has not begun");
    }

    #[test]
    fn a_list_that_is_cut_short_shows_what_failed_and_what_works() {
        let states = ["done", "done", "failed", "done", "running", "queued", "running"];
        let agents: Vec<RunAgent> = states.iter().enumerate().map(|(at, state)| RunAgent::deserialize(agent(at as u32, state)).unwrap()).collect();
        let shown = |most| foremost(agents.len(), most, |at| agent_rank(&agents[at]));
        assert_eq!([shown(1), shown(3), shown(4)], [vec![2], vec![2, 4, 6], vec![0, 2, 4, 6]]);
        assert_eq!(shown(7), [0, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn a_failure_says_whose_it_was() {
        let why = |error: &str| RunFailure::of(&Run { error: Some(error.into()), ..run("r", "failed", &[]) }).unwrap();
        let account = why("3 agents in a row failed for a reason of the provider's account, so no more were started: 401 invalid api key");
        assert!(matches!(&account, RunFailure::Account(failure) if failure.summary == "Provider authentication failed."), "{account:?}");
        assert_eq!(why("Coy ended while the run was going."), RunFailure::CoreEnded);
        assert_eq!(why("line 3: x is not defined"), RunFailure::Script("line 3: x is not defined".into()));
        assert_eq!(RunFailure::of(&run("r", "stopped", &[])), None);
    }
}
