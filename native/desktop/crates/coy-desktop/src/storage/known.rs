//! What the page knows of Coy's data: the sizes, and the deletion that runs or ran last. The core holds both and tells every window and every
//! phone the same, so an answer can come after news that is later than it.

use mixdog_app_protocol::v2::storage::{StorageCleanRun, StorageCleanState, StorageCleanUpdatedParams, StorageSummary, StorageSummaryUpdatedParams};
use serde_json::Value;

/// How often the core has told of each by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct News {
    summaries: usize,
    runs: usize,
}

#[derive(Default)]
pub struct Known {
    pub summary: Option<StorageSummary>,
    /// The deletion that runs, or the last one.
    run: Option<StorageCleanRun>,
    /// Of a choice larger than one run takes: the run, and how many more could go where it was started.
    left: Option<(String, u32)>,
    news: News,
    /// The run whose end was on the screen before this visit.
    seen: Option<String>,
}

pub fn is_at_work(run: &StorageCleanRun) -> bool {
    matches!(run.state, StorageCleanState::Running | StorageCleanState::Stopping)
}

/// How many items of a run that has ended are gone, and how many had no turn.
pub fn outcome(run: &StorageCleanRun) -> (u32, u32) {
    (run.done.saturating_sub(run.failed), run.total.saturating_sub(run.done))
}

/// Whether `told` is later than `held`: by the count of a run's own changes, else by when it began.
fn is_later(told: &StorageCleanRun, held: &StorageCleanRun) -> bool {
    if told.run_id == held.run_id { told.seq > held.seq } else { told.started_at >= held.started_at }
}

impl Known {
    /// Someone comes to the page, on which the end of the run `seen` was shown before.
    pub fn visit(&mut self, seen: Option<String>) {
        self.seen = seen;
    }

    /// The connection is another one: nothing that is known holds for it.
    pub fn relink(&mut self) {
        *self = Known { seen: self.seen.take(), ..Known::default() };
    }

    pub fn news(&self) -> News {
        self.news
    }

    /// The answer to a question that was asked when the core had told `before`.
    pub fn answered(&mut self, summary: StorageSummary, before: News) {
        if self.news.runs == before.runs {
            self.run = summary.clean.clone();
        }
        if self.news.summaries == before.summaries {
            self.summary = Some(summary);
        }
    }

    /// What the core tells without being asked.
    pub fn told(&mut self, method: &str, params: Value) -> Result<(), serde_json::Error> {
        match method {
            "storage/summary/updated" => {
                let StorageSummaryUpdatedParams { summary } = serde_json::from_value(params)?;
                self.news.summaries += 1;
                if let Some(run) = summary.clean.clone() {
                    self.hears(run);
                }
                self.summary = Some(summary);
            }
            "storage/clean/updated" => {
                let StorageCleanUpdatedParams { run } = serde_json::from_value(params)?;
                self.hears(run);
            }
            _ => {}
        }
        Ok(())
    }

    /// A run as the core has it now, unless a later state of it is known.
    pub fn hears(&mut self, run: StorageCleanRun) {
        if self.run.as_ref().is_none_or(|held| is_later(&run, held)) {
            self.news.runs += 1;
            self.run = Some(run);
        }
    }

    /// The run `id` was started with fewer items than were chosen: `more` could go after it.
    pub fn leaves(&mut self, id: String, more: u32) {
        self.left = (more > 0).then_some((id, more));
    }

    /// How many more could go after `run`.
    pub fn left_by(&self, run: &StorageCleanRun) -> Option<u32> {
        self.left.as_ref().filter(|(id, _)| *id == run.run_id).map(|(_, more)| *more)
    }

    /// The run at work.
    pub fn at_work(&self) -> Option<&StorageCleanRun> {
        self.run.as_ref().filter(|run| is_at_work(run))
    }

    /// The run that the page shows: the one at work, or the last one until the visit in which its end was on the screen is over.
    pub fn shown(&self) -> Option<&StorageCleanRun> {
        self.run.as_ref().filter(|run| is_at_work(run) || self.seen.as_ref() != Some(&run.run_id))
    }

    /// The shown run, by its id, if it has ended.
    pub fn end_shown(&self) -> Option<&str> {
        self.shown().filter(|run| !is_at_work(run)).map(|run| run.run_id.as_str())
    }

    /// By this one sees that a list read before is an old one: things were measured since, or deleted.
    pub fn stand(&self) -> (Option<i64>, Option<String>) {
        let ended = self.run.as_ref().filter(|run| !is_at_work(run)).map(|run| run.run_id.clone());
        (self.summary.as_ref().and_then(|summary| summary.measured_at), ended)
    }
}

#[cfg(test)]
pub mod tests {
    use mixdog_app_protocol::v2::storage::{StorageCleanRun, StorageCleanState, StorageSummary};
    use serde_json::json;

    use super::{Known, outcome};

    pub fn run(id: &str, seq: u64, state: StorageCleanState) -> StorageCleanRun {
        StorageCleanRun {
            run_id: id.into(),
            kind: None,
            seq,
            state,
            total: 10,
            done: 0,
            freed_bytes: 0,
            current: None,
            failed: 0,
            failures: Vec::new(),
            started_at: i64::from(id.as_bytes()[0]),
            finished_at: None,
        }
    }

    fn summary(total_bytes: u64, clean: Option<StorageCleanRun>) -> StorageSummary {
        StorageSummary { total_bytes, kinds: Vec::new(), safe_bytes: 0, safe_count: 0, measuring: false, measured_at: Some(1), clean }
    }

    use StorageCleanState::{Cancelled, Completed, Running, Stopping};

    #[test]
    fn news_is_later_than_the_answer_to_a_question_from_before_it() {
        let mut known = Known::default();
        let before = known.news();
        known.told("storage/summary/updated", json!({ "summary": summary(7, Some(run("a", 3, Running))) })).unwrap();
        known.answered(summary(5, Some(run("a", 1, Running))), before);
        assert_eq!((known.summary.as_ref().unwrap().total_bytes, known.at_work().unwrap().seq), (7, 3));
        known.answered(summary(5, None), known.news());
        assert_eq!((known.summary.as_ref().unwrap().total_bytes, known.at_work()), (5, None), "nothing came between");
        // Only a run was told of: the sizes of the answer count.
        let before = known.news();
        known.told("storage/clean/updated", json!({ "run": run("b", 1, Running) })).unwrap();
        known.answered(summary(9, None), before);
        assert_eq!((known.summary.as_ref().unwrap().total_bytes, known.at_work().is_some()), (9, true));
        assert!(known.told("storage/clean/updated", json!({})).is_err());
        known.told("storage/something/else", json!({})).unwrap();
    }

    #[test]
    fn an_older_state_of_a_run_changes_nothing() {
        let mut known = Known::default();
        known.hears(run("b", 5, Running));
        known.hears(run("b", 4, Stopping));
        known.hears(run("a", 9, Running));
        assert_eq!(known.at_work().map(|run| (run.run_id.as_str(), run.seq)), Some(("b", 5)));
        known.hears(run("c", 1, Running));
        assert_eq!(known.at_work().unwrap().run_id, "c", "one that began later");
    }

    #[test]
    fn the_end_of_a_run_is_shown_until_its_visit_is_over() {
        let mut known = Known::default();
        known.hears(run("a", 1, Running));
        assert_eq!((known.shown().is_some(), known.end_shown()), (true, None));
        known.hears(run("a", 2, Completed));
        assert_eq!(known.end_shown(), Some("a"));
        // It is noted as seen at once, and stays for as long as the person is there.
        assert!(known.shown().is_some());
        known.visit(Some("a".into()));
        assert_eq!((known.shown(), known.end_shown(), known.at_work()), (None, None, None));
        // One that ended while nobody looked.
        known.hears(run("b", 2, Cancelled));
        known.visit(Some("a".into()));
        assert_eq!(known.end_shown(), Some("b"));
        known.relink();
        known.hears(run("a", 2, Completed));
        assert_eq!(known.shown(), None, "also after the connection was lost");
    }

    #[test]
    fn what_had_no_turn_is_neither_gone_nor_refused() {
        let of = |done: u32, failed: u32| outcome(&StorageCleanRun { done, failed, ..run("a", 1, Cancelled) });
        assert_eq!([of(10, 0), of(10, 3), of(4, 1), of(0, 0)], [(10, 0), (7, 0), (3, 6), (0, 10)]);
    }

    #[test]
    fn more_can_go_only_after_the_run_that_left_it() {
        let mut known = Known::default();
        known.leaves("a".into(), 40);
        assert_eq!((known.left_by(&run("a", 1, Completed)), known.left_by(&run("b", 1, Completed))), (Some(40), None));
        known.leaves("b".into(), 0);
        assert_eq!(known.left_by(&run("b", 1, Completed)), None);
    }

    #[test]
    fn a_list_is_an_old_one_once_something_was_measured_or_deleted() {
        let mut known = Known::default();
        known.answered(summary(1, None), known.news());
        let before = known.stand();
        known.hears(run("a", 1, Running));
        assert_eq!(known.stand(), before, "while it runs the list stays as it is");
        known.hears(run("a", 2, Completed));
        let after = known.stand();
        assert_ne!(after, before);
        known.told("storage/summary/updated", json!({ "summary": StorageSummary { measured_at: Some(2), ..summary(1, None) } })).unwrap();
        assert_ne!(known.stand(), after);
    }
}
