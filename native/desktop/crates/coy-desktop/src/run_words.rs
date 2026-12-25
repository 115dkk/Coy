//! What the screens say of a run of ultracode, decided without a window: how far it is, how it ended, what its agents do, and its
//! result as code. The run's card, the line over the message field and the message at its end use the same words.

use std::borrow::Cow;

use coy_i18n::{Arg, Strings};
use coy_presentation::{Failure, Progress, Run, RunAgent, RunAgentState, RunFailure, RunPart, RunPhase, RunState, agent_failure, took_ms};
use serde_json::Value;

use crate::limits::grouped;
use crate::notices;
use crate::strings::elapsed;

/// As many characters of a result as the core sends. One of that length may go on.
const RESULT_SENT: usize = 4_000;

fn known(facts: impl IntoIterator<Item = Option<String>>) -> Vec<String> {
    facts.into_iter().flatten().filter(|fact| !fact.is_empty()).collect()
}

pub fn state(strings: &Strings, state: RunState) -> Cow<'static, str> {
    strings.t(match state {
        RunState::Running => "Running",
        RunState::Done => "Done",
        RunState::Failed => "Failed",
        RunState::Stopped => "Stopped",
    })
}

/// `5/12`; empty before the first agent is asked for.
pub fn share(progress: Progress) -> String {
    if progress.all == 0 { String::new() } else { format!("{}/{}", progress.done, progress.all) }
}

/// How many failed, when any did.
pub fn failed(strings: &Strings, progress: Progress) -> Option<String> {
    (progress.failed > 0).then(|| strings.t_with("{{count}} failed", &[("count", Arg::Int(progress.failed.into()))]))
}

/// How a run stands: `Running`, `5/12`, `1m 05s`, and once it has ended what it took, or why it has no result.
pub fn outcome(strings: &Strings, run: &Run, stopping: bool, now_ms: i64) -> Vec<String> {
    let progress = Progress::of_run(run);
    let time = took_ms(Some(run.started_at), run.ended_at, now_ms).map(|ms| elapsed(strings, ms));
    let word = state(strings, run.state).into_owned();
    if run.state == RunState::Running {
        let word = if stopping { strings.t("Stopping…").into_owned() } else { word };
        return known([Some(word), Some(share(progress)), time]);
    }
    if let Some(why) = failure(strings, run) {
        return known([Some(word), Some(why.short)]);
    }
    let agents = (progress.all > 0).then(|| strings.t_with("{{count}} agents", &[("count", Arg::Int(progress.all.into()))]));
    known([Some(word), agents, failed(strings, progress), time, tokens(strings, run)])
}

/// What the run has spent, and how much it was given.
fn tokens(strings: &Strings, run: &Run) -> Option<String> {
    let spent = grouped(run.output_tokens);
    match run.budget {
        Some(budget) => Some(strings.t_with("{{tokens}} of {{budget}} output tokens", &[("tokens", Arg::Str(&spent)), ("budget", Arg::Str(&grouped(budget)))])),
        None => (run.output_tokens > 0).then(|| strings.t_with("{{tokens}} output tokens", &[("tokens", Arg::Str(&spent))])),
    }
}

/// A provider's failure in one sentence.
fn short(strings: &Strings, failure: &Failure) -> String {
    notices::failure(strings, &Failure { recovery: String::new(), ..failure.clone() })
}

/// Why a run has no result.
#[derive(Debug, PartialEq, Eq)]
pub struct Why {
    /// In one line.
    pub short: String,
    /// The same with what the person can do.
    pub whole: String,
    /// The error as the script's engine words it, which is for whoever reads the script.
    pub error: Option<String>,
}

/// `None` for a run that has a result, and for one that was stopped by hand.
pub fn failure(strings: &Strings, run: &Run) -> Option<Why> {
    let again = strings.t("Ask the agent to run it again. The answers that are already there are kept.");
    let (short, whole, error) = match RunFailure::of(run)? {
        RunFailure::Account(why) => {
            let so =
                |reason: &str| strings.t_with("{{reason}} Several agents failed for this in a row, so no more were started.", &[("reason", Arg::Str(reason))]);
            (so(&short(strings, &why)), so(&notices::failure(strings, &why)), None)
        }
        RunFailure::CoreEnded => {
            let words = strings.t("Coy ended while the run was going.").into_owned();
            (words.clone(), words, None)
        }
        RunFailure::Script(error) => {
            let words = strings.t("The script ended with an error.").into_owned();
            (words.clone(), words, Some(error))
        }
    };
    Some(Why { short, whole: format!("{whole} {again}"), error })
}

/// What a card that is not the run's own says before its name.
pub fn part(strings: &Strings, part: RunPart) -> Cow<'static, str> {
    strings.t(match part {
        RunPart::Begun => "Ultracode",
        RunPart::Checked => "Checked on the run",
        RunPart::Stopped => "Stopped the run",
        RunPart::Ended(RunState::Done | RunState::Running) => "The run is done",
        RunPart::Ended(RunState::Failed) => "The run failed",
        RunPart::Ended(RunState::Stopped) => "The run was stopped",
    })
}

/// The agents that belong to no phase stand under a name too.
pub fn phase<'a>(strings: &Strings, phase: &'a RunPhase) -> Cow<'a, str> {
    if phase.title.trim().is_empty() { strings.t("Agents") } else { Cow::Borrowed(&phase.title) }
}

/// What stands beside an agent's name when it is not plain work: why it has no answer, or that its answer is an old one.
pub fn remark(strings: &Strings, agent: &RunAgent) -> Option<String> {
    if agent.state == RunAgentState::Kept {
        return Some(strings.t("From the earlier run").into_owned());
    }
    agent_failure(agent).map(|why| short(strings, &why))
}

/// How long an agent has worked, or that it did not.
pub fn agent_time(strings: &Strings, agent: &RunAgent, now_ms: i64) -> String {
    match agent.state {
        RunAgentState::Queued => strings.t("Pending").into_owned(),
        RunAgentState::Stopped => strings.t("Stopped").into_owned(),
        RunAgentState::Kept => String::new(),
        _ => took_ms(agent.started_at, agent.ended_at, now_ms).map(|ms| elapsed(strings, ms)).unwrap_or_default(),
    }
}

/// A result as it is shown.
#[derive(Debug, PartialEq, Eq)]
pub struct Shown {
    pub text: String,
    pub language: &'static str,
    /// The core sent only its start.
    pub cut: bool,
}

/// The result, which is JSON or the start of it: indented, and a text as itself.
pub fn result(sent: &str) -> Shown {
    match serde_json::from_str(sent) {
        Ok(Value::String(text)) => Shown { text, language: "", cut: false },
        Ok(value) => Shown { text: serde_json::to_string_pretty(&value).unwrap_or_else(|_| sent.to_owned()), language: "json", cut: false },
        Err(_) => {
            let cut = sent.chars().count() >= RESULT_SENT;
            // The end of a text that is cut may lie within one of its escapes, the longest of which are two of six characters.
            let text = |less: usize| serde_json::from_str::<String>(&format!("{}\"", sent.get(..sent.len().checked_sub(less)?)?)).ok();
            match (0..12).find_map(text).filter(|_| sent.starts_with('"')) {
                Some(text) => Shown { text, language: "", cut },
                None => Shown { text: sent.to_owned(), language: "json", cut },
            }
        }
    }
}

/// `text` as a block of code in Markdown, whatever stands in it.
pub fn code_block(text: &str, language: &str) -> String {
    let longest = text.split(|sign| sign != '`').map(str::len).max().unwrap_or_default();
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{language}\n{}\n{fence}", text.trim_end())
}

#[cfg(test)]
mod tests {
    use coy_i18n::Locale;
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    fn run(state: &str, agents: &[(&str, usize)], more: Value) -> Run {
        let agents = agents.iter().flat_map(|(state, count)| vec![json!({ "index": 0, "label": "a", "state": state }); *count]);
        let mut value = json!({
            "id": "r", "name": "review", "description": "", "state": state, "startedAt": 1_000, "outputTokens": 48_210, "log": [],
            "phases": [{ "title": "Read", "agents": agents.collect::<Vec<_>>() }],
            "agents": { "queued": 0, "running": 0, "done": 0, "failed": 0, "kept": 0 },
        });
        value.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        Run::deserialize(value).unwrap()
    }

    #[test]
    fn a_run_says_how_far_it_is_and_what_it_took() {
        let (en, ko) = (Strings::new(Locale::En), Strings::new(Locale::Ko));
        let outcome = |strings: &Strings, run: &Run, stopping, now| outcome(strings, run, stopping, now).join(" | ");
        let going = run("running", &[("queued", 2), ("running", 4), ("done", 4), ("failed", 1), ("kept", 1)], json!({}));
        assert_eq!(outcome(&en, &going, false, 66_000), "Running | 5/12 | 1m 05s");
        assert_eq!(outcome(&en, &going, true, 66_000), "Stopping… | 5/12 | 1m 05s");
        assert_eq!(outcome(&en, &run("running", &[], json!({})), false, 1_200), "Running");
        let ended = run("done", &[("done", 12)], json!({ "endedAt": 201_000 }));
        assert_eq!(outcome(&en, &ended, false, 900_000), "Done | 12 agents | 3m 20s | 48,210 output tokens");
        assert_eq!(outcome(&ko, &ended, false, 900_000), "완료 | 에이전트 12개 | 3분 20초 | 출력 토큰 48,210개");
        // Those that were stopped with the run have not failed.
        let short = run("stopped", &[("done", 3), ("failed", 1), ("stopped", 8)], json!({ "endedAt": 201_000, "budget": 100_000 }));
        assert_eq!(outcome(&en, &short, false, 0), "Stopped | 12 agents | 1 failed | 3m 20s | 48,210 of 100,000 output tokens");
    }

    #[test]
    fn a_run_without_a_result_says_why() {
        let en = Strings::new(Locale::En);
        let why = |state: &str, error: &str| outcome(&en, &run(state, &[], json!({ "endedAt": 9_000, "error": error })), false, 0).join(" | ");
        assert_eq!(why("failed", "line 3: x is not defined"), "Failed | The script ended with an error.");
        let opened = failure(&en, &run("failed", &[], json!({ "error": "line 3: x is not defined" }))).unwrap();
        assert_eq!(opened.whole, "The script ended with an error. Ask the agent to run it again. The answers that are already there are kept.");
        assert_eq!(opened.error.as_deref(), Some("line 3: x is not defined"));
        assert_eq!(why("stopped", "Coy ended while the run was going."), "Stopped | Coy ended while the run was going.");
        let refused = why("failed", "3 agents in a row failed for a reason of the provider's account, so no more were started: 401 invalid api key");
        assert!(refused.starts_with("Failed | Provider authentication failed. Several agents"), "{refused}");
    }

    #[test]
    fn an_agent_says_what_became_of_it() {
        let en = Strings::new(Locale::En);
        let agent = |more: Value| {
            let mut value = json!({ "index": 0, "label": "a.rs", "startedAt": 1_000 });
            value.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            RunAgent::deserialize(value).unwrap()
        };
        let said = |more: Value| (remark(&en, &agent(more.clone())).unwrap_or_default(), agent_time(&en, &agent(more), 13_000));
        assert_eq!(said(json!({ "state": "running" })), (String::new(), "12s".into()));
        assert_eq!(said(json!({ "state": "queued" })), (String::new(), "Pending".into()));
        assert_eq!(said(json!({ "state": "kept" })), ("From the earlier run".into(), String::new()));
        assert_eq!(
            said(json!({ "state": "failed", "endedAt": 3_000, "error": "401 invalid api key" })),
            ("Provider authentication failed.".into(), "2s".into())
        );
    }

    #[test]
    fn a_result_is_code_that_can_be_read() {
        assert_eq!(result("{\"a\":[1]}"), Shown { text: "{\n  \"a\": [\n    1\n  ]\n}".into(), language: "json", cut: false });
        assert_eq!(result("\"one\\ntwo\""), Shown { text: "one\ntwo".into(), language: "", cut: false }, "a text is not shown with its escapes");
        let long = serde_json::to_string(&"줄\n".repeat(3_000)).unwrap();
        for sent in [4_000, 4_001, 4_002] {
            let start: String = long.chars().take(sent).collect();
            let shown = result(&start);
            assert!(shown.cut && shown.text.starts_with("줄\n줄\n") && !shown.text.contains('\\'), "{sent}");
        }
        let list: String = serde_json::to_string(&vec!["x"; 3_000]).unwrap().chars().take(4_000).collect();
        assert_eq!(result(&list), Shown { text: list.clone(), language: "json", cut: true });
    }

    #[test]
    fn a_block_of_code_ends_after_the_code() {
        assert_eq!(code_block("return 1\n", "js"), "```js\nreturn 1\n```");
        assert_eq!(code_block("agent(`a\n```\nb`)", "js"), "````js\nagent(`a\n```\nb`)\n````");
    }

    /// The words that stand in a table here, which the look through the sources for `t("…")` does not see.
    #[test]
    fn the_words_are_in_the_catalogs() {
        let (en, ko) = (Strings::new(Locale::En), Strings::new(Locale::Ko));
        let ends = [RunState::Done, RunState::Failed, RunState::Stopped];
        for of in [RunPart::Begun, RunPart::Checked, RunPart::Stopped].into_iter().chain(ends.map(RunPart::Ended)) {
            assert_ne!(part(&ko, of), part(&en, of));
        }
        for of in ends.into_iter().chain([RunState::Running]) {
            assert_ne!(state(&ko, of), state(&en, of));
        }
    }
}
