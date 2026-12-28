use mixdog_app_server_client::Json;

/// What a session works towards, turn after turn, until it is reached (its snapshot's `state.goal`, then `thread/goal/updated`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionGoal {
    pub id: String,
    /// What has to be true at the end, as the person wrote it.
    pub words: String,
    pub state: GoalState,
    /// The turns that it has taken.
    pub turns: u32,
    /// How long it may take, when that was limited.
    pub limit_ms: Option<i64>,
    pub used_ms: i64,
    /// Since when the time goes on beyond `used_ms`; `None` while it stands still.
    pub runs_since: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoalState {
    /// The agent works on, or waits for the next message when it ended a turn without doing anything (the core then starts no other).
    Active,
    /// The person has paused it, or stopped a turn of it.
    Paused,
    /// The agent has asked something.
    Asks,
    /// The agent gave it up for now, or a turn failed: why, in its words or the provider's.
    Blocked(String),
    /// The provider's limit is used up.
    OutOfUsage,
    /// The time that it may take is.
    OutOfTime,
    Reached,
}

impl SessionGoal {
    /// `None` for one that is over and put away.
    pub(crate) fn read(goal: &Json) -> Option<Self> {
        let number = |key: &str| goal[key].as_f64().filter(|n| *n > 0.).map(|n| n as i64);
        let text = |key: &str| goal[key].as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        if number("archivedAt").is_some() {
            return None;
        }
        let state = match goal["status"].as_str()? {
            "active" => GoalState::Active,
            "paused" if goal["pauseReason"] == "waiting" => GoalState::Asks,
            "paused" => GoalState::Paused,
            "blocked" => GoalState::Blocked(text("blocker").unwrap_or_default()),
            "usage_limited" => GoalState::OutOfUsage,
            "duration_reached" => GoalState::OutOfTime,
            "complete" => GoalState::Reached,
            _ => return None,
        };
        Some(SessionGoal {
            id: text("id")?,
            words: text("objective")?,
            turns: number("turnCount").and_then(|turns| u32::try_from(turns).ok()).unwrap_or(0),
            limit_ms: number("timeLimitMs"),
            used_ms: number("timeUsedMs").unwrap_or(0),
            runs_since: number("snapshotAt").filter(|_| state == GoalState::Active),
            state,
        })
    }

    /// One that stands still, for a test of what is said of it.
    #[doc(hidden)]
    pub fn for_test(words: &str, state: GoalState, turns: u32, limit_ms: Option<i64>, used_ms: i64) -> Self {
        SessionGoal { id: "goal".into(), words: words.into(), state, turns, limit_ms, used_ms, runs_since: None }
    }

    /// The time that it has taken at `now_ms`.
    pub fn worked_ms(&self, now_ms: i64) -> u64 {
        let worked = self.used_ms + self.runs_since.map_or(0, |since| (now_ms - since).max(0));
        u64::try_from(self.limit_ms.map_or(worked, |limit| worked.min(limit))).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn goal(more: Json) -> Option<SessionGoal> {
        let mut goal = json!({ "id": "g", "objective": "All tests pass", "status": "active", "turnCount": 3, "timeLimitMs": 0, "timeUsedMs": 5_000 });
        more.as_object().unwrap().iter().for_each(|(key, value)| goal[key] = value.clone());
        SessionGoal::read(&goal)
    }

    #[test]
    fn the_time_goes_on_only_while_it_is_worked_on() {
        let active = goal(json!({ "snapshotAt": 100_000, "remainingMs": null })).unwrap();
        assert_eq!((active.turns, active.limit_ms, active.worked_ms(107_000), active.worked_ms(90_000)), (3, None, 12_000, 5_000));
        let paused = goal(json!({ "status": "paused", "snapshotAt": 100_000 })).unwrap();
        assert_eq!((paused.state.clone(), paused.worked_ms(900_000)), (GoalState::Paused, 5_000));
        let limited = goal(json!({ "timeLimitMs": 60_000, "snapshotAt": 100_000 })).unwrap();
        assert_eq!(limited.worked_ms(900_000), 60_000, "not more than it may take");
    }

    #[test]
    fn each_way_to_end_is_told_apart() {
        let state = |more| goal(more).map(|goal| goal.state);
        assert_eq!(state(json!({ "status": "paused", "pauseReason": "waiting" })), Some(GoalState::Asks));
        assert_eq!(state(json!({ "status": "blocked", "blocker": "No key." })), Some(GoalState::Blocked("No key.".into())));
        assert_eq!(state(json!({ "status": "usage_limited" })), Some(GoalState::OutOfUsage));
        assert_eq!(state(json!({ "status": "duration_reached" })), Some(GoalState::OutOfTime));
        assert_eq!(state(json!({ "status": "complete", "completedAt": 5 })), Some(GoalState::Reached));
        for gone in [json!({ "status": "stopped" }), json!({ "status": "complete", "archivedAt": 7 }), json!({ "status": "of a later core" })] {
            assert_eq!(goal(gone), None);
        }
        assert_eq!(SessionGoal::read(&Json::Null), None);
    }
}
