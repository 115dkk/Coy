//! Work that goes on beside the turn that started it: a sub-agent's, and a command's in the background. The core sends both as
//! ordinary tool calls, first the one that starts the work and later a card with what came of it, and says how the work stands in
//! two sections of the thread's state (`agents`, `shellJobs`). Here the three are joined by the job's id.

use std::collections::HashMap;

use mixdog_app_server_client::Json;
use mixdog_js::time::date_parse;
use mixdog_protocol::item::ToolRun;
use mixdog_protocol::{ItemMeta, ItemStatus, MaybeBlob};
use mixdog_view_model::card_model::background_task::parse_background_task_result;
use mixdog_view_model::card_model::safe_inline_text;
use mixdog_view_model::tool_primitives::{display_agent_name, normalize_tool_name};

use crate::rows::Failure;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Running,
    Done,
    Cancelled,
    Failed,
}

impl JobState {
    /// By the word the core has for it.
    fn read(word: &str) -> Option<Self> {
        Some(match word.to_ascii_lowercase().as_str() {
            "running" | "pending" | "queued" => Self::Running,
            "completed" | "done" => Self::Done,
            "cancelled" | "canceled" => Self::Cancelled,
            "failed" | "error" | "timeout" | "killed" | "denied" => Self::Failed,
            _ => return None,
        })
    }

    fn is_over(self) -> bool {
        matches!(self, Self::Done | Self::Cancelled | Self::Failed)
    }
}

/// Who a piece of work was given to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Agent {
    /// The agent's name, as shown; empty while only its tag is known.
    pub name: String,
    /// The name that the lead gave this piece of work, if it gave one.
    pub tag: String,
    /// The session the agent works in, once it has one.
    pub session: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Job {
    /// Empty until the call that starts it has its answer.
    pub id: String,
    /// `None` when nobody can say: the core that ran it has ended, or it is a message that its agent has yet to take.
    pub state: Option<JobState>,
    /// It waits for an approval.
    pub waits: bool,
    pub started: Option<i64>,
    pub ended: Option<i64>,
    /// The code a command ended with.
    pub exit: Option<i64>,
    pub failure: Option<Box<Failure>>,
    /// The card says what came of the work; else it is the one that started it.
    pub report: bool,
    /// `None` for a command.
    pub agent: Option<Agent>,
    /// The call asked for a new agent; else it is a message to one.
    pub spawned: bool,
    /// The agent's session is that of its tag's other work, not told for this one.
    pub guessed: bool,
    /// The model that the agent has gone over to, because its own could not serve. The core says it while the work goes on.
    pub fallback: Option<String>,
}

fn text<'a>(value: &'a Json, keys: &[&str]) -> &'a str {
    keys.iter().find_map(|key| value[*key].as_str().map(str::trim).filter(|text| !text.is_empty())).unwrap_or_default()
}

pub(crate) fn failure(error: &str, at: Option<i64>) -> Option<Box<Failure>> {
    Failure::read(Some(error), None, None, at).map(Box::new)
}

/// A text of several lines as one, without the marks that begin a Markdown line, as far as a card can show it.
pub(crate) fn one_line(text: &str) -> String {
    let words = text.lines().map(|line| line.trim().trim_start_matches(['#', '>', '*', '-']).trim()).filter(|line| !line.is_empty());
    words.collect::<Vec<_>>().join(" ").replace("**", "").replace('`', "").chars().take(400).collect()
}

/// What a call's card shows in place of the call's own words: its summary and its body.
pub(crate) struct Shown {
    pub job: Job,
    pub summary: Option<String>,
    pub body: Option<String>,
}

impl Job {
    /// The work that a call has started or reports on; `None` for a call that ended with its answer.
    pub(crate) fn read(tool: &str, input: &Json, run: &ToolRun, meta: &ItemMeta) -> Option<Shown> {
        let result = match &run.result {
            Some(MaybeBlob::Inline(result)) => result.as_str(),
            _ => "",
        };
        let is_agent = matches!(normalize_tool_name(tool).as_str(), "agent" | "bridge");
        let action = text(input, &["action", "type"]);
        if input["type"] == "result" && !text(input, &["task_id"]).is_empty() {
            return Some(Self::report(is_agent, input, result, run));
        }
        if is_agent {
            return matches!(action, "" | "spawn" | "send").then(|| Self::asked(action, input, result, run, meta));
        }
        // A command may print such a text as well, but not as the first thing of its result.
        let answer = Some(result).filter(|result| result.starts_with("background task\n"))?;
        let begun = parse_background_task_result(answer).filter(|begun| JobState::read(&begun.status) == Some(JobState::Running))?;
        let job = Job { id: begun.task_id, state: Some(JobState::Running), started: run.started_at, ..Job::default() };
        // Where its log lies and that a result will follow is for the model; the report shows the output.
        Some(Shown { job, summary: None, body: Some(String::new()) })
    }

    /// What an agent was asked for (`agent task: …`), or told while it works (`agent message queued`).
    fn asked(action: &str, input: &Json, result: &str, run: &ToolRun, meta: &ItemMeta) -> Shown {
        let field = |name: &str| result.lines().find_map(|line| line.strip_prefix(name)).map(str::trim).unwrap_or_default();
        // `target: <tag> <session>`
        let session = field("target:").split_whitespace().last().filter(|id| id.starts_with("sess_"));
        let failed = run.is_error == Some(true) || matches!(meta.status, Some(ItemStatus::Failed | ItemStatus::Declined));
        let state = match meta.status {
            _ if failed => Some(JobState::Failed),
            Some(ItemStatus::Interrupted) => Some(JobState::Cancelled),
            // A message to an agent that is at work is a job only once the agent takes it, and then under an id that is not told here.
            _ => JobState::read(field("status:")).or(result.is_empty().then_some(JobState::Running)),
        };
        let agent = Agent { name: display_agent_name(text(input, &["agent"])), tag: text(input, &["tag"]).to_owned(), session: session.map(str::to_owned) };
        let job = Job {
            id: field("agent task:").to_owned(),
            state,
            started: run.started_at.filter(|at| *at > 0),
            failure: failed.then(|| failure(result.trim_start_matches("Error:"), meta.at)).flatten(),
            agent: Some(agent),
            spawned: action != "send",
            ..Job::default()
        };
        // Why it was refused is longer than the line has room for: the opened card has all of it.
        let body = (!failed).then(String::new);
        Shown { job, summary: Some(one_line(text(input, &["prompt", "message", "file"]))), body }
    }

    /// What came of it, on a card of its own.
    fn report(is_agent: bool, input: &Json, result: &str, run: &ToolRun) -> Shown {
        let state = JobState::read(text(input, &["status"]));
        let error = text(input, &["error"]);
        let agent = is_agent.then(|| {
            // Work without a name of its own is called by what was done with the agent.
            let tag = Some(text(input, &["tag"])).filter(|tag| !matches!(*tag, "spawn" | "send")).unwrap_or_default();
            Agent { name: display_agent_name(text(input, &["agent"])), tag: tag.to_owned(), session: None }
        });
        let job = Job {
            id: text(input, &["task_id"]).to_owned(),
            state,
            ended: run.completed_at.filter(|at| *at > 0),
            exit: result.strip_prefix("exit code: ").and_then(|rest| rest.split([',', '\n']).next()?.trim().parse().ok()),
            failure: failure(error, run.completed_at).filter(|_| state == Some(JobState::Failed)),
            report: true,
            agent,
            ..Job::default()
        };
        // A failure is told in short beside the name: a text that only repeats it is what the opened card has to add.
        let summary = is_agent.then(|| if result == error { String::new() } else { one_line(result) });
        Shown { job, summary, body: None }
    }

    /// Takes over what `other`, the same work told elsewhere, knows of it.
    pub(crate) fn learn(&mut self, other: &Job) {
        if !self.state.is_some_and(JobState::is_over) && other.state.is_some() {
            self.state = other.state;
        }
        self.waits = other.waits && self.state == Some(JobState::Running);
        self.started = self.started.or(other.started);
        self.ended = self.ended.or(other.ended).filter(|_| self.state.is_some_and(JobState::is_over));
        self.exit = self.exit.or(other.exit);
        if other.fallback.is_some() {
            self.fallback.clone_from(&other.fallback);
        }
        if self.failure.is_none() && self.state == Some(JobState::Failed) {
            self.failure.clone_from(&other.failure);
        }
        if let (Some(own), Some(theirs)) = (&mut self.agent, &other.agent) {
            let told = theirs.session.as_ref().filter(|_| !other.guessed);
            if told.is_some() && (own.session.is_none() || self.guessed) {
                (own.session, self.guessed) = (told.cloned(), false);
            }
            own.learn_name(theirs);
        }
    }

    /// The session the core told for this very work.
    pub(crate) fn told_session(&self) -> Option<&String> {
        self.agent.as_ref()?.session.as_ref().filter(|_| !self.guessed)
    }

    /// For work of a core that has ended: it runs no more, and how it ended is not known.
    pub(crate) fn lose(&mut self) {
        if !self.state.is_some_and(JobState::is_over) {
            self.state = None;
        }
    }

    /// How long it took, or has taken at `now_ms`.
    pub fn elapsed_ms(&self, now_ms: i64) -> Option<u64> {
        let end = if self.state.is_some_and(JobState::is_over) { self.ended? } else { now_ms };
        u64::try_from(end - self.started?).ok()
    }
}

impl Agent {
    pub(crate) fn learn_name(&mut self, other: &Agent) {
        if self.name.is_empty() {
            self.name.clone_from(&other.name);
        }
    }
}

/// One agent under a tag. The lead uses a tag again, for the same agent or, once that is closed, for a new one with a session of
/// its own, so what is known by the tag holds from one spawn to the next.
#[derive(Debug, Default)]
struct Life {
    agent: Agent,
    /// It began with a spawn that a card shows; else that lies before the first card.
    begun: bool,
}

/// What the cards know of the agents by their tags, in the order of the conversation.
#[derive(Debug, Default)]
pub(crate) struct Lives {
    by_tag: HashMap<String, Vec<Life>>,
    by_job: HashMap<String, (String, usize)>,
}

impl Lives {
    /// Takes in the next card's work and says which agent of its tag it was for.
    pub fn follow(&mut self, job: &Job, board: &Board) -> Option<(String, usize)> {
        if job.report {
            return self.by_job.get(&job.id).cloned();
        }
        let agent = job.agent.as_ref().filter(|agent| !agent.tag.is_empty())?;
        let lives = self.by_tag.entry(agent.tag.clone()).or_default();
        // A spawn that was refused leaves the tag with the agent that has it.
        if job.spawned && job.state == Some(JobState::Failed) && job.told_session().is_none() {
            return None;
        }
        if job.spawned || lives.is_empty() {
            lives.push(Life { begun: job.spawned, ..Life::default() });
        }
        let at = (agent.tag.clone(), lives.len() - 1);
        let life = lives.last_mut()?;
        for known in [Some(job), board.job(&job.id)].into_iter().flatten() {
            life.learn(known);
        }
        if !job.id.is_empty() {
            self.by_job.insert(job.id.clone(), at.clone());
        }
        Some(at)
    }

    /// Work on the board that no card shows was asked for before the first card.
    pub fn finish(&mut self, board: &Board) {
        let mut unseen: Vec<_> = board.agents.values().filter(|job| !self.by_job.contains_key(&job.id)).collect();
        unseen.sort_by_key(|job| std::cmp::Reverse(job.started));
        for job in unseen {
            let life = job.agent.as_ref().and_then(|agent| self.by_tag.get_mut(&agent.tag)?.first_mut());
            if let Some(life) = life.filter(|life| !life.begun) {
                life.learn(job);
            }
        }
    }

    pub fn agent(&self, (tag, at): &(String, usize)) -> Option<&Agent> {
        self.by_tag.get(tag)?.get(*at).map(|life| &life.agent)
    }
}

impl Life {
    fn learn(&mut self, job: &Job) {
        if let Some(agent) = &job.agent {
            self.agent.learn_name(agent);
        }
        if self.agent.session.is_none() {
            self.agent.session = job.told_session().cloned();
        }
    }
}

/// What the two sections say of the thread's work now, and the command of each job that has one, in one line as on the card that started it.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Board {
    agents: HashMap<String, Job>,
    commands: HashMap<String, (Job, String)>,
}

impl Board {
    /// Whether `value`, the thread's `agents`, says something new that a card shows: the section moves with every step of every agent.
    pub fn read_agents(&mut self, value: &Json) -> bool {
        let time = |job: &Json, key: &str| job[key].as_str().map(date_parse).filter(|at| at.is_finite()).map(|at| at as i64);
        let read = |job: &Json| {
            let state = JobState::read(text(job, &["status"]));
            let agent = Agent {
                name: display_agent_name(text(job, &["agent"])),
                tag: text(job, &["tag"]).to_owned(),
                session: Some(text(job, &["sessionId"]).to_owned()).filter(|id| !id.is_empty()),
            };
            let job = Job {
                id: text(job, &["task_id"]).to_owned(),
                state,
                waits: job["awaitingUser"] == "approval",
                started: time(job, "startedAt"),
                ended: time(job, "finishedAt"),
                failure: failure(text(job, &["error"]), None).filter(|_| state == Some(JobState::Failed)),
                agent: Some(agent),
                fallback: Some(text(&job["fallback"], &["model"]).to_owned()).filter(|model| !model.is_empty()),
                ..Job::default()
            };
            (job.id.clone(), job)
        };
        let agents = value["agentJobs"].as_array().into_iter().flatten().map(read).collect();
        std::mem::replace(&mut self.agents, agents) != self.agents
    }

    /// The same for the thread's `shellJobs`.
    pub fn read_commands(&mut self, value: &Json) -> bool {
        let read = |job: &Json| {
            let job_ = Job {
                id: text(job, &["taskId"]).to_owned(),
                state: Some(JobState::read(text(job, &["status"])).unwrap_or(JobState::Running)),
                started: job["startedAt"].as_i64(),
                ended: job["finishedAt"].as_i64(),
                exit: job["exitCode"].as_i64(),
                ..Job::default()
            };
            (job_.id.clone(), (job_, safe_inline_text(text(job, &["command"]))))
        };
        let list = |key: &str| value[key].as_array().into_iter().flatten();
        let commands = list("jobs").chain(list("finished")).map(read).collect();
        std::mem::replace(&mut self.commands, commands) != self.commands
    }

    pub fn job(&self, id: &str) -> Option<&Job> {
        self.agents.get(id).or_else(|| self.commands.get(id).map(|(job, _)| job))
    }

    pub fn command(&self, id: &str) -> Option<&str> {
        self.commands.get(id).map(|(_, command)| command.as_str()).filter(|command| !command.is_empty())
    }
}
