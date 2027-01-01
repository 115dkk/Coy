//! An import, as the core tells of it: how far it is, and what came of each conversation. The core says why one did not come with a word of its
//! own, and here are the sentences for these.

use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Running,
    /// It has been told to stop, and is still at the conversation that it was at.
    Stopping,
    Stopped,
    Completed,
    #[default]
    #[serde(other)]
    Failed,
}

/// What came of one conversation.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Outcome {
    pub candidate_id: String,
    pub status: String,
    pub error_code: Option<String>,
    pub session_id: Option<String>,
    pub warnings: Vec<String>,
    pub title: Option<String>,
    /// The name of its file.
    pub source_name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Current {
    pub title: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Job {
    pub job_id: String,
    pub seq: u64,
    pub state: State,
    pub total: u64,
    pub processed: u64,
    pub imported: u64,
    pub skipped_already_imported: u64,
    pub failed: u64,
    pub results: Vec<Outcome>,
    pub current: Option<Current>,
    pub error_code: Option<String>,
}

/// Conversations of which the same is to be said.
#[derive(Debug, PartialEq, Eq)]
pub struct Said {
    pub words: &'static str,
    pub count: usize,
    /// What they are called, of those that did not come. One without a name has none here either.
    pub names: Vec<Option<String>>,
}

/// The core went away in the middle of it.
const INTERRUPTED: &str = "interrupted";

/// The sentence for what the core says of a conversation or of the whole import.
pub fn words(code: &str) -> &'static str {
    match code {
        "unreadable" => "The file could not be read.",
        "malformed" => "The file is damaged.",
        "empty" => "The conversation has no messages.",
        "unsupported" => "The file format is not supported.",
        "tooLarge" => "The conversation is too large to import.",
        "internalRecord" => "This is an internal record (a subagent or review), not a conversation.",
        "unknownCandidate" => "That conversation is no longer in the list.",
        "noModelRoute" => "Connect a model in Settings → Providers first.",
        INTERRUPTED => "Interrupted by app restart",
        "cwdMissing" => "The original project folder no longer exists.",
        "imageOmitted" => "Images were left out.",
        "historyPartial" => "Part of this conversation is stored in another file and was left out.",
        "historySizeLimit" => "Earlier history was left out because it is over the size limit.",
        "historyUnavailable" => "Earlier history was left out because its file is missing or could not be read.",
        _ => "The conversation could not be imported.",
    }
}

impl Job {
    pub fn goes_on(&self) -> bool {
        matches!(self.state, State::Running | State::Stopping)
    }

    /// Whether `told` takes the place of what is held. Of the same import the latest word counts. Another one is only followed from its middle
    /// on, and not before this one has been seen.
    pub fn follows(told: &Job, held: Option<&Job>) -> bool {
        held.map_or(told.goes_on(), |held| held.job_id == told.job_id && told.seq >= held.seq)
    }

    /// The core does not know it any more: it has gone with the core that it ran in.
    pub fn interrupt(&mut self) {
        if self.goes_on() {
            (self.state, self.current, self.error_code) = (State::Failed, None, Some(INTERRUPTED.to_owned()));
        }
    }

    pub fn percent(&self) -> f64 {
        self.processed as f64 / self.total.max(1) as f64 * 100.
    }

    /// Whether it could not begin because no model is connected.
    pub fn lacks_a_model(&self) -> bool {
        self.error_code.as_deref() == Some("noModelRoute")
    }

    /// The session that a conversation is here.
    pub fn session_of(&self, candidate: &str) -> Option<&str> {
        self.results.iter().find(|result| result.candidate_id == candidate)?.session_id.as_deref()
    }

    /// The conversations that are here now, and the session that each is.
    pub fn came(&self) -> impl Iterator<Item = (&str, &str)> {
        self.results.iter().filter_map(|result| Some((result.candidate_id.as_str(), result.session_id.as_deref()?)))
    }

    /// Those that did not come, by the reason, the most frequent first.
    pub fn failures(&self) -> Vec<Said> {
        let failed = self.results.iter().filter(|result| result.status == "failed");
        let said = failed.map(|result| (words(result.error_code.as_deref().unwrap_or_default()), result.title.clone().or_else(|| result.source_name.clone())));
        gathered(said)
    }

    /// What is to be known of some that came.
    pub fn remarks(&self) -> Vec<Said> {
        let came = self.results.iter().filter(|result| result.status == "imported");
        // A bad line among good ones says nothing that a person could do something about.
        let codes = came.flat_map(|result| &result.warnings).filter(|code| *code != "malformed");
        gathered(codes.map(|code| (words(code), None)))
    }
}

fn gathered(said: impl Iterator<Item = (&'static str, Option<String>)>) -> Vec<Said> {
    let mut by_words: BTreeMap<&'static str, Vec<Option<String>>> = BTreeMap::new();
    said.for_each(|(words, name)| by_words.entry(words).or_default().push(name));
    let mut said: Vec<Said> = by_words.into_iter().map(|(words, names)| Said { words, count: names.len(), names }).collect();
    said.sort_by_key(|said| std::cmp::Reverse(said.count));
    said
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Job, State, words};
    use crate::strings::tests::untranslated;

    fn job(state: &str, seq: u64, results: Value) -> Job {
        let results = results.as_array().cloned().unwrap_or_default();
        let count = |status: &str| results.iter().filter(|result| result["status"] == status).count();
        let (imported, skipped, failed) = (count("imported"), count("alreadyImported"), count("failed"));
        let job = json!({ "jobId": "j", "seq": seq, "state": state, "total": 4, "processed": results.len(), "imported": imported,
            "skippedAlreadyImported": skipped, "failed": failed, "byProject": [], "results": results, "current": null });
        serde_json::from_value(job).unwrap()
    }

    #[test]
    fn an_older_word_of_the_same_import_is_not_heard() {
        let (held, ended) = (job("running", 7, json!([])), job("completed", 9, json!([])));
        assert!(Job::follows(&ended, Some(&held)) && !Job::follows(&held, Some(&ended)));
        assert!(Job::follows(&held, None) && !Job::follows(&ended, None), "one that has ended somewhere else is no news");
        let other = Job { job_id: "k".into(), ..held.clone() };
        assert!(!Job::follows(&other, Some(&ended)), "the end of this one is told first");
    }

    #[test]
    fn an_import_ends_with_the_core_that_it_ran_in() {
        let mut gone = job("running", 3, json!([{ "candidateId": "a", "status": "imported", "sessionId": "s" }]));
        gone.interrupt();
        assert_eq!((gone.state, gone.imported, gone.error_code.as_deref().map(words)), (State::Failed, 1, Some("Interrupted by app restart")));
        let mut ended = job("completed", 3, json!([]));
        ended.interrupt();
        assert_eq!(ended.state, State::Completed);
    }

    #[test]
    fn those_that_did_not_come_stand_by_their_reason() {
        let failed = |id: &str, title: Value, code: &str| {
            let file = format!("{id}.jsonl");
            json!({ "candidateId": id, "status": "failed", "errorCode": code, "warnings": ["malformed"], "title": title, "sourceName": file })
        };
        let damaged = [failed("b", json!(null), "malformed"), failed("c", json!("Three"), "malformed")];
        let here = json!({ "candidateId": "d", "status": "alreadyImported", "sessionId": "s", "warnings": ["cwdMissing"] });
        let came = json!({ "candidateId": "e", "status": "imported", "sessionId": "t", "warnings": ["cwdMissing", "malformed"] });
        let job = job("completed", 9, json!([failed("a", json!("One"), "tooLarge"), damaged[0], damaged[1], here, came]));
        let said = |said: Vec<super::Said>| said.into_iter().map(|said| (said.words, said.names)).collect::<Vec<_>>();
        let (damaged, large) = (vec![Some("b.jsonl".to_owned()), Some("Three".to_owned())], vec![Some("One".to_owned())]);
        assert_eq!(said(job.failures()), [("The file is damaged.", damaged), ("The conversation is too large to import.", large)]);
        assert_eq!(said(job.remarks()), [("The original project folder no longer exists.", vec![None])]);
        assert_eq!(job.came().collect::<Vec<_>>(), [("d", "s"), ("e", "t")]);
        assert_eq!((job.session_of("e"), job.session_of("a")), (Some("t"), None));
    }

    #[test]
    fn a_state_that_nobody_knows_has_ended() {
        assert!(!job("paused", 1, json!([])).goes_on() && job("stopping", 1, json!([])).goes_on());
        assert_eq!(job("running", 1, json!([{ "status": "imported" }])).percent(), 25.);
    }

    /// Every word that the importer of the core can say has a sentence.
    #[test]
    fn every_word_of_the_core_has_a_sentence_in_the_catalogs() {
        const OTHER: &str = "The conversation could not be imported.";
        let core = |file: &str| std::fs::read_to_string(format!("{}/../../../core/crates/mixdog-services/src/import/{file}.rs", env!("CARGO_MANIFEST_DIR")));
        let (Ok(turns), Ok(jobs)) = (core("turns"), core("jobs")) else { return };
        let warnings = turns.lines().filter_map(|line| line.strip_prefix("pub const WARNING_")?.split('"').nth(1).map(str::to_owned));
        let mut codes: Vec<String> = warnings.collect();
        assert!(codes.len() >= 6 && jobs.contains("\"unknownCandidate\""), "{codes:?}");
        codes.extend(["unreadable", "empty", "unsupported", "tooLarge", "unknownCandidate", "noModelRoute", super::INTERRUPTED].map(str::to_owned));
        let without: Vec<&String> = codes.iter().filter(|code| words(code) == OTHER).collect();
        assert!(without.is_empty(), "{without:?}");
        assert_eq!(untranslated(codes.iter().map(|code| words(code)).chain([words("internalRecord"), OTHER])), [""; 0]);
    }
}
