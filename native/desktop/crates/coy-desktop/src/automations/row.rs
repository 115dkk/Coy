//! An automation as the core lists it, how it stands, and what its line says of that. The core notes when a run ended well, failed or was
//! passed over. It notes nothing of a time at which it did not run at all, so the desktop remembers which time was to come ([`Awaited`]).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use coy_i18n::{Arg, Strings};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::when::{When, day_and_time, zone_of};
use super::zone::ScheduleZone;

/// So begin the ids of the agents that Coy makes for its automations, one for each: its thread has the runs of that automation alone.
pub const AGENT: &str = "automation-";

/// The core switches an automation off that failed so often in a row (`PAUSE_AFTER_FAILURES`), and waits a minute after the first failure,
/// two after the second and so on (`BACKOFF_BASE_MS`).
const FAILURES: u32 = 5;
const WAITS: i64 = 60_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub when: When,
    pub zone: ScheduleZone,
    /// As the schedule names it.
    pub zone_name: Option<String>,
    pub folder: Option<String>,
    pub on: bool,
    /// What the agent is told to do.
    pub words: String,
    /// What is attached to that, as the core keeps it.
    pub files: Value,
    /// The agent that runs it.
    pub agent: String,
    /// The core knows of nobody who could run it. So it is with one that was brought over without its bot.
    pub alone: bool,
    /// The next time, and the last ones that a run ended well, failed or was passed over.
    pub next: Option<DateTime<Utc>>,
    pub ended: Option<DateTime<Utc>>,
    pub failed: Option<DateTime<Utc>>,
    pub skipped: Option<DateTime<Utc>>,
    /// Failures in a row.
    pub failures: u32,
}

impl Row {
    pub fn read(row: &Value) -> Option<Row> {
        let text = |key: &str| row[key].as_str().filter(|text| !text.trim().is_empty()).map(str::to_owned);
        let time = |key: &str| row[key].as_str()?.parse().ok();
        Some(Row {
            name: text("name")?,
            when: When::read(row)?,
            zone: zone_of(row["timezone"].as_str()),
            zone_name: text("timezone"),
            folder: text("cwd"),
            on: row["enabled"] != false,
            words: text("instructions").unwrap_or_default(),
            files: row["attachments"].clone(),
            agent: text("owner").unwrap_or_default(),
            alone: row["ownerProblem"].is_string(),
            next: time("nextFireAt"),
            ended: time("lastSuccessAt"),
            failed: time("lastFailedAt"),
            skipped: time("lastSkippedAt"),
            failures: row["consecutiveFailures"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
        })
    }

    /// Those that `channel/getChannelSetup` answered: the next to run first, then those that will not, by their names.
    pub fn list(setup: &Value) -> Vec<Row> {
        let mut rows: Vec<Row> = setup["schedules"].as_array().into_iter().flatten().filter_map(Row::read).collect();
        rows.sort_by(|one, other| {
            let place = |row: &Row| (row.next().is_none(), row.next());
            place(one).cmp(&place(other)).then_with(|| one.name.cmp(&other.name))
        });
        rows
    }

    /// Leaves `rows` in the order in which they are `shown`, with new ones before them: were a line to go elsewhere when its switch is pressed,
    /// the next press would meet another one.
    pub fn keep_order(rows: &mut [Row], shown: &[Row]) {
        rows.sort_by_key(|row| shown.iter().position(|shown| if row.is_own() { shown.agent == row.agent } else { shown.name == row.name }));
    }

    /// Whether Coy made its agent. What was brought over has a bot of the person's, or none.
    pub fn is_own(&self) -> bool {
        self.agent.starts_with(AGENT)
    }

    /// The session with its runs.
    pub fn session(&self) -> String {
        format!("sess_home_{}", self.agent.replace('.', "_"))
    }

    /// Whether it is to run, and the core has not said when. It notes that a moment after it has answered that one is saved or switched on.
    pub fn is_unarmed(&self) -> bool {
        self.on && !self.alone && !self.is_over() && self.next.is_none()
    }

    /// When it runs next, if it does.
    pub fn next(&self) -> Option<DateTime<Utc>> {
        self.next.filter(|_| self.on && !self.alone && !self.is_over())
    }

    /// Whether its single run has been.
    pub fn is_over(&self) -> bool {
        matches!(self.when, When::Once(_)) && self.ended.is_some()
    }

    /// The last thing that the core noted of it.
    fn last(&self) -> Option<DateTime<Utc>> {
        self.ended.max(self.failed).max(self.skipped)
    }
}

/// What the session of an automation does now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Now {
    #[default]
    Rests,
    Runs,
    /// The agent has asked the person something, and the run waits for the answer for as long as that takes.
    Asks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    Runs,
    Asks,
    /// Nobody can run it.
    Alone,
    /// It switched itself off after so many failures.
    GaveUp(u32),
    Off,
    /// It did not run at this time.
    Missed(DateTime<Utc>),
    Failed(DateTime<Utc>),
    /// A run was passed over because the one before it had not ended, or so soon after a failure.
    Skipped {
        at: DateTime<Utc>,
        after_failure: bool,
    },
    /// Its single run has been.
    Over(DateTime<Utc>),
    Ran(DateTime<Utc>),
    New,
}

impl Stands {
    /// `missed`: the last time at which it did not run, as far as the desktop knows.
    pub fn of(row: &Row, now: Now, missed: Option<DateTime<Utc>>) -> Stands {
        match now {
            Now::Runs => return Stands::Runs,
            Now::Asks => return Stands::Asks,
            Now::Rests => {}
        }
        if row.alone {
            return Stands::Alone;
        }
        if !row.on {
            return if row.failures >= FAILURES { Stands::GaveUp(row.failures) } else { Stands::Off };
        }
        if let Some(ended) = row.ended.filter(|_| row.is_over()) {
            return Stands::Over(ended);
        }
        let last = row.last();
        if let Some(missed) = missed.filter(|missed| Some(*missed) > last) {
            return Stands::Missed(missed);
        }
        match last {
            None => Stands::New,
            last if last == row.failed => Stands::Failed(last.unwrap_or_default()),
            last if last == row.ended => Stands::Ran(last.unwrap_or_default()),
            Some(at) => {
                let waits = WAITS << row.failures.saturating_sub(1).min(20);
                let after_failure = row.failures > 0 && row.failed.is_some_and(|failed| (at - failed).num_milliseconds() < waits);
                Stands::Skipped { at, after_failure }
            }
        }
    }

    /// Whether somebody has to look at it.
    pub fn is_trouble(self) -> bool {
        matches!(self, Stands::Asks | Stands::Alone | Stands::GaveUp(_) | Stands::Failed(_) | Stands::Missed(_))
    }

    /// What the line says of it.
    pub fn words(self, strings: &Strings, now: DateTime<Utc>, zone: ScheduleZone) -> String {
        let at = |words: &str, at: DateTime<Utc>| strings.t_with(words, &[("time", Arg::Str(&day_and_time(strings, at, now, zone)))]);
        match self {
            Stands::Runs => strings.t("Running").into_owned(),
            Stands::Asks => strings.t("It has asked you something and waits. Until you answer it does not run again.").into_owned(),
            Stands::Alone => strings.t("No agent runs it yet. Open it and save it, and Coy gives it one.").into_owned(),
            Stands::GaveUp(failures) => strings.t_with("Turned itself off after {{failures}} failures in a row", &[("failures", Arg::Int(failures.into()))]),
            Stands::Off => strings.t("Off").into_owned(),
            Stands::Missed(time) => at("Did not run: {{time}}. Coy was closed then, or the computer was asleep.", time),
            Stands::Failed(time) => at("Failed: {{time}}", time),
            Stands::Skipped { at: time, after_failure: true } => at("Skipped: {{time}}. After a failure it waits a while.", time),
            Stands::Skipped { at: time, .. } => at("Skipped: {{time}}. The run before it had not ended.", time),
            Stands::Over(time) => at("Has run: {{time}}. It does not run again.", time),
            Stands::Ran(time) => at("Last run: {{time}}", time),
            Stands::New => strings.t("Has not run yet").into_owned(),
        }
    }
}

/// The time at which an automation was to run next when the desktop last looked, and the last one that went by without a run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Awaited {
    /// When it runs, as its cron line has it. With another one the times are others.
    line: String,
    next: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missed: Option<DateTime<Utc>>,
}

/// Reads them from the preferences. One that cannot be read is not known, and the other preferences hold.
pub fn awaited_leniently<'de, D: serde::Deserializer<'de>>(from: D) -> Result<BTreeMap<String, Awaited>, D::Error> {
    let held = BTreeMap::<String, Value>::deserialize(from).unwrap_or_default();
    Ok(held.into_iter().filter_map(|(name, value)| Some((name, serde_json::from_value(value).ok()?))).collect())
}

/// A run that has just begun may not be told of yet, so a time counts as gone by only after this many seconds.
const GRACE: i64 = 60;

/// Goes on with what is remembered of the times, by the names of the automations, now that the core lists `rows`. A single run is not missed:
/// the core makes up for it at its next start.
pub fn await_next(held: &BTreeMap<String, Awaited>, rows: &[Row], runs: impl Fn(&Row) -> bool, now: DateTime<Utc>) -> BTreeMap<String, Awaited> {
    let each = rows.iter().filter_map(|row| {
        let (line, next) = (row.when.line()?, row.next()?);
        let new = Awaited { line, next, missed: None };
        let Some(before) = held.get(&row.name).filter(|before| before.line == new.line) else { return Some((row.name.clone(), new)) };
        let noted = |time: DateTime<Utc>| row.last().is_some_and(|last| (last - time).num_seconds() >= -1);
        let missed = before.missed.filter(|missed| !noted(*missed));
        if before.next >= next {
            return Some((row.name.clone(), Awaited { missed, ..new }));
        }
        if runs(row) || (now - before.next).num_seconds() < GRACE {
            return Some((row.name.clone(), Awaited { missed, ..before.clone() }));
        }
        let missed = if noted(before.next) { missed } else { Some(before.next) };
        Some((row.name.clone(), Awaited { missed, ..new }))
    });
    each.collect()
}

#[cfg(test)]
mod tests {
    use coy_i18n::Locale;
    use serde_json::json;

    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        format!("2026-12-{text}:00Z").parse().unwrap()
    }

    /// One that runs at 9:00 of Seoul each day, with what is said of it besides.
    fn row(more: Value) -> Row {
        let mut row = json!({
            "name": "Issues", "whenCron": "0 9 * * *", "timezone": "Asia/Seoul", "cwd": "/w/demo", "enabled": true, "instructions": "Look",
            "owner": "automation-1f", "nextFireAt": "2026-12-26T00:00:00.000Z", "consecutiveFailures": 0,
        });
        more.as_object().unwrap().iter().for_each(|(key, value)| row[key] = value.clone());
        Row::read(&row).unwrap()
    }

    /// What the line says in Korean at noon of 25 December in Seoul.
    fn korean(more: Value, now: Now, missed: Option<DateTime<Utc>>) -> String {
        let row = row(more);
        Stands::of(&row, now, missed).words(&Strings::new(Locale::Ko), at("25T03:00"), row.zone)
    }

    #[test]
    fn a_line_says_in_korean_how_it_stands() {
        let rests = |more: Value| korean(more, Now::Rests, None);
        assert_eq!(rests(json!({})), "아직 실행된 적이 없습니다");
        assert_eq!(korean(json!({}), Now::Runs, None), "실행 중");
        assert_eq!(korean(json!({}), Now::Asks, None), "에이전트가 질문하여 답을 기다리는 중입니다. 답하기 전에는 다시 실행되지 않습니다.");
        assert_eq!(rests(json!({ "lastSuccessAt": "2026-12-25T00:00:40Z" })), "마지막 실행: 오늘 오전 9:00");
        assert_eq!(
            rests(json!({ "lastSuccessAt": "2026-12-24T00:00:40Z", "lastFailedAt": "2026-12-25T00:00:40Z", "consecutiveFailures": 1 })),
            "실패: 오늘 오전 9:00"
        );
        assert_eq!(rests(json!({ "enabled": false })), "꺼짐");
        assert_eq!(rests(json!({ "enabled": false, "consecutiveFailures": 5, "lastFailedAt": "2026-12-25T00:00:40Z" })), "5회 연속 실패해 자동으로 꺼졌습니다");
        assert_eq!(rests(json!({ "lastSkippedAt": "2026-12-25T00:00:00Z" })), "건너뜀: 오늘 오전 9:00. 앞선 실행이 끝나지 않았습니다.");
        let soon = json!({ "lastFailedAt": "2026-12-25T00:00:10Z", "lastSkippedAt": "2026-12-25T00:01:00Z", "consecutiveFailures": 2 });
        assert_eq!(rests(soon), "건너뜀: 오늘 오전 9:01. 실패 직후에는 잠시 실행이 보류됩니다.");
        assert_eq!(
            rests(json!({ "owner": "lead", "ownerProblem": "no-mixy" })),
            "맡은 에이전트가 없어 실행되지 않습니다. 열어서 저장하면 에이전트가 정해집니다."
        );
        let once = json!({ "whenCron": null, "whenAt": "2026-12-24T05:00:00Z", "lastSuccessAt": "2026-12-24T05:01:00Z", "nextFireAt": null });
        assert_eq!(rests(once), "실행함: 어제 오후 2:01. 다시 실행되지 않습니다.");
        let missed = korean(json!({ "lastSuccessAt": "2026-12-24T00:00:40Z" }), Now::Rests, Some(at("25T00:00")));
        assert_eq!(missed, "실행되지 않음: 오늘 오전 9:00. Coy가 닫혀 있었거나 컴퓨터가 절전 상태였습니다.");
    }

    #[test]
    fn a_line_stays_where_it_is_while_it_is_seen() {
        let named = |name: &str, more: Value| {
            let mut row = row(more);
            (row.name, row.agent) = (name.into(), format!("{AGENT}{name}"));
            row
        };
        let shown = [named("b", json!({})), named("a", json!({})), named("c", json!({}))];
        let mut rows = vec![named("a", json!({})), named("c", json!({})), named("new", json!({})), named("b", json!({ "enabled": false }))];
        rows[0].name = "renamed".into();
        Row::keep_order(&mut rows, &shown);
        assert_eq!(rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["new", "b", "renamed", "c"]);
    }

    #[test]
    fn one_that_was_just_saved_waits_for_its_next_time() {
        assert!(row(json!({ "nextFireAt": null })).is_unarmed());
        assert!(!row(json!({ "nextFireAt": null, "enabled": false })).is_unarmed() && !row(json!({})).is_unarmed());
    }

    #[test]
    fn those_that_run_next_come_first() {
        let named = |name: &str, more: Value| {
            let mut row = json!({ "name": name, "whenCron": "0 9 * * *", "enabled": true });
            more.as_object().unwrap().iter().for_each(|(key, value)| row[key] = value.clone());
            row
        };
        let setup = json!({ "schedules": [
            named("off", json!({ "enabled": false, "nextFireAt": "2026-12-25T00:00:00Z" })),
            named("late", json!({ "nextFireAt": "2026-12-27T00:00:00Z" })),
            named("alone", json!({ "ownerProblem": "no-mixy", "nextFireAt": "2026-12-25T00:00:00Z" })),
            named("soon", json!({ "nextFireAt": "2026-12-26T00:00:00Z" })),
            { "name": "of no time" },
        ] });
        assert_eq!(Row::list(&setup).into_iter().map(|row| row.name).collect::<Vec<_>>(), ["soon", "late", "alone", "off"]);
        assert_eq!(row(json!({ "owner": "automation-1.f" })).session(), "sess_home_automation-1_f");
        assert!(row(json!({})).is_own() && !row(json!({ "owner": "lead" })).is_own());
    }

    /// Looks again and again, as the desktop does, each time with the row as the core has it then.
    fn looks(times: &[(&str, Value, bool)]) -> Option<DateTime<Utc>> {
        let seen = times.iter().fold(BTreeMap::new(), |held, (now, more, runs)| await_next(&held, &[row(more.clone())], |_| *runs, at(now)));
        seen["Issues"].missed
    }

    #[test]
    fn a_time_without_a_run_is_told_until_the_next_run() {
        let (first, second) = (json!({ "nextFireAt": "2026-12-25T00:00:00Z" }), json!({ "nextFireAt": "2026-12-26T00:00:00Z" }));
        let slept = [("24T10:00", first.clone(), false), ("25T03:00", second.clone(), false)];
        assert_eq!(looks(&slept), Some(at("25T00:00")));
        assert_eq!(looks(&slept[1..]), None, "nobody has looked before");
        // It is remembered from one look to the next, and gone with the next run.
        let ran = json!({ "nextFireAt": "2026-12-26T00:00:00Z", "lastSuccessAt": "2026-12-25T04:00:00Z" });
        assert_eq!(looks(&[&slept[..], &[("25T03:30", second.clone(), false)]].concat()), Some(at("25T00:00")));
        assert_eq!(looks(&[&slept[..], &[("25T05:00", ran, false)]].concat()), None);
    }

    #[test]
    fn a_run_that_was_or_goes_on_is_none_that_is_missing() {
        let first = ("24T10:00", json!({ "nextFireAt": "2026-12-25T00:00:00Z" }), false);
        let second = json!({ "nextFireAt": "2026-12-26T00:00:00Z" });
        let then = |now, more: Value, runs| looks(&[first.clone(), (now, more, runs)]);
        for noted in ["lastSuccessAt", "lastFailedAt", "lastSkippedAt"] {
            let mut row = second.clone();
            row[noted] = json!("2026-12-25T00:00:30Z");
            assert_eq!(then("25T03:00", row, false), None, "{noted}");
        }
        assert_eq!(then("25T03:00", second.clone(), true), None, "it still runs");
        assert_eq!(then("25T00:00", second.clone(), false), None, "it has only just begun");
        assert_eq!(then("25T03:00", json!({ "whenCron": "0 10 * * *", "nextFireAt": "2026-12-26T01:00:00Z" }), false), None, "it runs at another time now");
        assert!(await_next(&BTreeMap::new(), &[row(json!({ "enabled": false }))], |_| false, at("25T03:00")).is_empty());
    }
}
