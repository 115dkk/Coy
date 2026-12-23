//! The head's calls of the `ultracode` tool, over the [`Runs`].

use std::sync::Arc;

use async_trait::async_trait;
use mixdog_core_api::domain::tool::ToolContext;
use mixdog_tools::orch::ultracode::RunAnswer;
use mixdog_tools::orch::ultracode::RunCall;
use mixdog_tools::orch::ultracode::UltracodePort;

use super::LateRuns;
use super::Runs;
use super::Start;
use super::Started;
use super::record::AgentState;
use super::record::Record;
use super::record::State;

/// Log lines of a status answer.
const LOG_LINES: usize = 10;

/// The port of the tool, which is made before the sessions that the runs need.
pub struct RunPort(pub Arc<LateRuns>);

impl RunPort {
    fn runs(&self) -> Result<&Runs, String> {
        self.0.get().ok_or_else(|| "the core is still starting".to_owned())
    }
}

fn word(state: State) -> &'static str {
    match state {
        State::Running => "running",
        State::Done => "done",
        State::Failed => "failed",
        State::Stopped => "stopped",
    }
}

/// How many of the phase's agents stand where, for the head: `Review: 3 done, 1 running`.
fn phase_line(record: &Record, title: &str) -> Option<String> {
    let states = [
        ("done", AgentState::Done),
        ("kept", AgentState::Kept),
        ("running", AgentState::Running),
        ("queued", AgentState::Queued),
        ("failed", AgentState::Failed),
        ("stopped", AgentState::Stopped),
    ];
    let count = |state: AgentState| record.agents.iter().filter(|agent| agent.phase == title && agent.state == state).count();
    let counts: Vec<String> =
        states.into_iter().map(|(word, state)| (count(state), word)).filter(|(count, _)| *count > 0).map(|(count, word)| format!("{count} {word}")).collect();
    let title = if title.is_empty() { "(no phase)" } else { title };
    (!counts.is_empty()).then(|| format!("- {title}: {}", counts.join(", ")))
}

impl Runs {
    /// How a run that goes on stands, in words; one that ended says what the head was told of it.
    async fn stands(&self, record: &Record) -> String {
        let mut lines = vec![format!("Run {} \"{}\": {}.", record.id, record.name, word(record.state))];
        if let Some(error) = &record.error {
            lines.push(format!("Error: {error}"));
        }
        lines.extend(record.phases.iter().filter_map(|phase| phase_line(record, &phase.title)));
        if !record.log.is_empty() {
            lines.push("The last log lines:".to_owned());
            lines.extend(Record::shown_lines(&record.log[record.log.len().saturating_sub(LOG_LINES)..]).iter().map(|line| format!("  {line}")));
        }
        if record.state == State::Running {
            let budget = record.budget.map(|budget| format!(" of {budget}")).unwrap_or_default();
            lines.push(format!("Output tokens: {}{budget}.", record.output_tokens()));
        } else {
            lines.push(self.report(record, self.whole_result(record).await.as_deref()));
        }
        lines.join("\n")
    }
}

#[async_trait]
impl UltracodePort for RunPort {
    async fn run(&self, ctx: &ToolContext, call: RunCall) -> Result<RunAnswer, String> {
        let runs = self.runs()?;
        let cwd = ctx.cwd.as_path().to_string_lossy().into_owned();
        let script = match &call.script_path {
            Some(path) => Some(runs.0.parts.parts.env.read_text(ctx.thread_id.as_str(), &cwd, path).await?),
            None => call.script,
        };
        let start = Start {
            thread: ctx.thread_id.clone(),
            turn: ctx.turn_id.as_str().to_owned(),
            call: Some(ctx.call_id.as_str().to_owned()),
            parent_task: ctx.options.parent_task_id.clone(),
            cwd,
            script,
            again: call.run_id,
            args: call.args,
            budget: call.budget,
        };
        let Started { id, name, folder, waiting } = runs.start(start).await?;
        let mut text = format!("Started run {id} (\"{name}\"). Its result reaches you as a message when the run ends.\nFolder: {}", folder.display());
        if let Some(waiting) = waiting {
            text.push_str(&format!("\n\nOf the run before: {waiting}"));
        }
        Ok(RunAnswer { text, run_id: id })
    }

    async fn status(&self, ctx: &ToolContext, run_id: &str) -> Result<RunAnswer, String> {
        let runs = self.runs()?;
        let record = runs.read_of(&ctx.thread_id, run_id).await?;
        Ok(RunAnswer { text: runs.stands(&record).await, run_id: record.id })
    }

    async fn stop(&self, ctx: &ToolContext, run_id: &str) -> Result<RunAnswer, String> {
        let runs = self.runs()?;
        let went_on = runs.read_of(&ctx.thread_id, run_id).await?.state == State::Running;
        if went_on {
            // The answer of this call says that it ended, so no message does.
            runs.stop(run_id, false).await;
        }
        let record = runs.read_of(&ctx.thread_id, run_id).await?;
        let before = if went_on { "" } else { "It had ended before this call.\n" };
        Ok(RunAnswer { text: format!("{before}{}", runs.stands(&record).await), run_id: record.id })
    }
}
