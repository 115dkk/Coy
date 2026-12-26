//! When an automation runs: the ways that the form offers, the cron line that the core keeps, the words for both, and the next times. The
//! core reads a line by rules of its own (`mixdog-services`, `scheduler/cron.rs`), and the times here are found by the same source.

use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Timelike, Utc};
use coy_i18n::{Arg, Locale, Strings};
use serde_json::Value;

use super::cron::CronExpr;
use super::zone;
pub use super::zone::ScheduleZone;

/// The days of a week that are meant, Monday first.
pub type Week = [bool; 7];

pub const ALL_DAYS: Week = [true; 7];
pub const WEEKDAYS: Week = [true, true, true, true, true, false, false];
const WEEKEND: Week = [false, false, false, false, false, true, true];

const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const SHORT_DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// Every so many hours: those that a day is a multiple of, so that the distance is the same over midnight.
pub const EVERY: [u32; 7] = [1, 2, 3, 4, 6, 8, 12];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum When {
    Once(DateTime<Utc>),
    Days {
        days: Week,
        hour: u32,
        minute: u32,
    },
    Hours {
        every: u32,
        minute: u32,
    },
    /// A cron line that the form has no other way for, as it was written.
    Line(String),
}

impl When {
    /// From a schedule as the core lists it.
    pub fn read(row: &Value) -> Option<When> {
        match (row["whenCron"].as_str(), row["whenAt"].as_str()) {
            (Some(line), _) => Some(When::of_line(line)),
            (None, Some(at)) => Some(When::Once(at.parse().ok()?)),
            (None, None) => None,
        }
    }

    /// The way of the form that a cron line stands for, or the line itself.
    pub fn of_line(line: &str) -> When {
        let line = line.trim();
        let fields: Vec<&str> = line.split_whitespace().collect();
        let number = |text: &str, most: u32| text.parse().ok().filter(|n| *n <= most && text.bytes().all(|b| b.is_ascii_digit()));
        let read = || {
            let [minute, hour, "*", "*", day] = fields[..] else { return None };
            let minute = number(minute, 59)?;
            if let Some(hour) = number(hour, 23) {
                return Some(When::Days { days: week_of(day).filter(|days| line_days(days) == day)?, hour, minute });
            }
            let every = if hour == "*" { 1 } else { number(hour.strip_prefix("*/")?, 23).filter(|every| *every > 1)? };
            (day == "*" && EVERY.contains(&every)).then_some(When::Hours { every, minute })
        };
        read().unwrap_or_else(|| When::Line(line.to_owned()))
    }

    /// The cron line; `None` for a single time.
    pub fn line(&self) -> Option<String> {
        match self {
            When::Once(_) => None,
            When::Days { days, hour, minute } => Some(format!("{minute} {hour} * * {}", line_days(days))),
            When::Hours { every: 1, minute } => Some(format!("{minute} * * * *")),
            When::Hours { every, minute } => Some(format!("{minute} */{every} * * *")),
            When::Line(line) => Some(line.clone()),
        }
    }

    /// The next times after `after`, at most `count` of them. There are none when the core would not take the line.
    pub fn next(&self, count: usize, after: DateTime<Utc>, zone: ScheduleZone) -> Vec<DateTime<Utc>> {
        if let When::Once(at) = self {
            return Some(*at).filter(|at| *at > after && count > 0).into_iter().collect();
        }
        let Some(rule) = self.line().and_then(|line| CronExpr::parse(&line).ok()) else { return Vec::new() };
        std::iter::successors(rule.next_after(after, zone), |last| rule.next_after(*last, zone)).take(count).collect()
    }

    /// Whether it says a time that the core can keep to.
    pub fn is_valid(&self) -> bool {
        self.line().is_none_or(|line| CronExpr::parse(&line).is_ok())
    }

    /// In words, as a list has it: most often one phrase. Those of a line that says several things stand beside each other. `None` for a line that
    /// is too much of its own for a few words.
    pub fn words(&self, strings: &Strings, now: DateTime<Utc>, zone: ScheduleZone) -> Option<Vec<String>> {
        Some(vec![match self {
            When::Once(at) => day_and_time(strings, *at, now, zone),
            When::Days { days, hour, minute } => on_days(strings, days, &strings.time_of_day(*hour, *minute)),
            When::Hours { every, minute } => every_hours(strings, *every, *minute),
            When::Line(line) => return described(strings, line),
        }])
    }
}

/// The zone that a schedule names, or this computer's.
pub fn zone_of(name: Option<&str>) -> ScheduleZone {
    name.and_then(|name| zone::resolve(name.trim())).unwrap_or(ScheduleZone::Named(mixdog_js::time::local_zone()))
}

/// The field of a cron line for the days of the week.
fn line_days(days: &Week) -> String {
    match *days {
        ALL_DAYS => "*".into(),
        WEEKDAYS => "1-5".into(),
        _ => {
            // Sunday is 0 there, and comes first.
            let named = [6, 0, 1, 2, 3, 4, 5].into_iter().enumerate().filter(|(_, day)| days[*day]);
            named.map(|(number, _)| number.to_string()).collect::<Vec<_>>().join(",")
        }
    }
}

/// The days that such a field names, where it lists them by number or by name.
fn week_of(field: &str) -> Option<Week> {
    let number = |text: &str| {
        let named = || SHORT_DAYS.iter().position(|day| text.get(..3).is_some_and(|start| start.eq_ignore_ascii_case(day)));
        // In the line Sunday is 0 or 7, here it is the last.
        match text.parse::<usize>() {
            Ok(number) if number <= 7 && text.len() == 1 => Some((number + 6) % 7),
            Ok(_) => None,
            Err(_) => named().filter(|day| text.len() == 3 || text.eq_ignore_ascii_case(DAYS[*day])),
        }
    };
    let mut days = [false; 7];
    for part in field.split(',') {
        match part.split_once('-') {
            _ if ["*", "?"].contains(&part) => days = ALL_DAYS,
            Some((first, last)) => {
                let (first, last) = (number(first)?, number(last)?);
                (0..=(last + 7 - first) % 7).for_each(|step| days[(first + step) % 7] = true);
            }
            None => days[number(part)?] = true,
        }
    }
    Some(days)
}

/// The numbers of a field that lists them, in ascending order. `None` for one with signs of its own (`L`, `W`, `#`).
fn numbers(field: &str, least: u32, most: u32) -> Option<Vec<u32>> {
    let number = |text: &str| text.parse::<u32>().ok().filter(|n| (least..=most).contains(n));
    let mut all = Vec::new();
    for part in field.split(',') {
        let (range, step) = part.split_once('/').map_or((part, Some(1)), |(range, step)| (range, step.parse().ok()));
        let step = step.filter(|step: &usize| *step > 0)?;
        let (first, last) = match range.split_once('-') {
            _ if range == "*" => (least, most),
            Some((first, last)) => (number(first)?, number(last)?),
            None if part == range => (number(range)?, number(range)?),
            None => return None,
        };
        // The core counts on over midnight here, which a list of times would not show.
        if first > last {
            return None;
        }
        all.extend((first..=last).step_by(step));
    }
    all.sort_unstable();
    all.dedup();
    Some(all)
}

/// So many times of a day are listed. More of them say nothing at a glance.
const TIMES: usize = 4;

/// What a cron line says, where a few words can say it.
fn described(strings: &Strings, line: &str) -> Option<Vec<String>> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let [minute, hour, month_day, "*", week_day] = (if fields.len() == 6 && fields[0] == "0" { &fields[1..] } else { &fields[..] }) else { return None };
    CronExpr::parse(line).ok()?;
    let any = |field: &str| ["*", "?"].contains(&field);
    let week = week_of(week_day)?;
    let of_month = match *month_day {
        _ if any(month_day) => None,
        // Both have to be met there, which is more than a few words say.
        _ if !any(week_day) => return None,
        "L" => Some(strings.t("Last day of the month").into_owned()),
        days => {
            let days = numbers(days, 1, 31)?.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
            Some(strings.t_with("Day {{days}} of the month", &[("days", Arg::Str(&days))]))
        }
    };
    let days = || of_month.clone().or_else(|| (week != ALL_DAYS).then(|| named_days(strings, &week)));
    let (minutes, hours) = (numbers(minute, 0, 59)?, numbers(hour, 0, 23)?);
    if minutes.len() * hours.len() <= TIMES {
        let times = hours.iter().flat_map(|hour| minutes.iter().map(|minute| strings.time_of_day(*hour, *minute)));
        let times = times.collect::<Vec<_>>().join(", ");
        return Some(vec![match of_month {
            Some(days) => strings.t_with("{{day}} at {{time}}", &[("day", Arg::Str(&days)), ("time", Arg::Str(&times))]),
            None => on_days(strings, &week, &times),
        }]);
    }
    let step = |values: &[u32]| values.windows(2).map(|pair| pair[1] - pair[0]).reduce(|one, other| if one == other { one } else { 0 }).unwrap_or(0);
    let without_a_gap = step(&hours) == 1;
    let how_often = match (&minutes[..], step(&minutes)) {
        ([at], _) if without_a_gap => every_hours(strings, 1, *at),
        ([at], _) if hours[0] == 0 && EVERY.contains(&step(&hours)) && hours.len() as u32 == 24 / step(&hours) => every_hours(strings, step(&hours), *at),
        (all, 1) if all.len() == 60 => strings.t("Every minute").into_owned(),
        (all, step) if step > 1 && all[0] == 0 && all.len() as u32 == 60_u32.div_ceil(step) && 60 % step == 0 => {
            strings.t_with("Every {{minutes}} minutes", &[("minutes", Arg::Int(step.into()))])
        }
        _ => return None,
    };
    let within = match (&hours[..], without_a_gap || hours.len() == 1) {
        ([0, .., 23], true) => None,
        ([first, ..], true) if hours.len() < 24 => {
            let (from, to) = (strings.time_of_day(*first, minutes[0]), strings.time_of_day(hours[hours.len() - 1], minutes[minutes.len() - 1]));
            Some(strings.t_with("{{from}} to {{to}}", &[("from", Arg::Str(&from)), ("to", Arg::Str(&to))]))
        }
        _ if minutes.len() == 1 => None,
        _ => return None,
    };
    Some([days(), Some(how_often), within].into_iter().flatten().collect())
}

fn every_hours(strings: &Strings, every: u32, minute: u32) -> String {
    let written = format!("{minute:02}");
    let (hours, past) = (("hours", Arg::Int(every.into())), ("minute", Arg::Str(&written)));
    match (every, minute) {
        (1, 0) => strings.t("Hourly").into_owned(),
        (1, _) => strings.t_with("Hourly at :{{minute}}", &[past]),
        (_, 0) => strings.t_with("Every {{hours}} hours", &[hours]),
        _ => strings.t_with("Every {{hours}} hours at :{{minute}}", &[hours, past]),
    }
}

/// `time` on those days of the week.
fn on_days(strings: &Strings, days: &Week, time: &str) -> String {
    let time = ("time", Arg::Str(time));
    match *days {
        ALL_DAYS => strings.t_with("Daily at {{time}}", &[time]),
        WEEKDAYS => strings.t_with("Weekdays at {{time}}", &[time]),
        _ => {
            let days = named_days(strings, days);
            let one = DAYS.iter().any(|day| strings.t(day) == days.as_str());
            strings.t_with(if one { "Every {{day}} at {{time}}" } else { "{{day}} at {{time}}" }, &[("day", Arg::Str(&days)), time])
        }
    }
}

/// Days of the week by their names: one of them in full, several of them short.
fn named_days(strings: &Strings, days: &Week) -> String {
    let named: Vec<usize> = (0..7).filter(|day| days[*day]).collect();
    match (*days, &named[..]) {
        (WEEKDAYS, _) => strings.t("Weekdays").into_owned(),
        (WEEKEND, _) => strings.t("Weekends").into_owned(),
        (_, [day]) => strings.t(DAYS[*day]).into_owned(),
        _ => {
            let between = match strings.locale() {
                Locale::Ja => "\u{30fb}",
                Locale::ZhCn | Locale::ZhTw => "\u{3001}",
                _ => ", ",
            };
            named.into_iter().map(|day| short_day(strings, day)).collect::<Vec<_>>().join(between)
        }
    }
}

/// The short name of a day of the week, Monday the first.
pub fn short_day(strings: &Strings, day: usize) -> String {
    strings.t(SHORT_DAYS[day]).into_owned()
}

/// When something was or will be, as somebody says it: by the day while that is near, and by the date otherwise.
pub fn day_and_time(strings: &Strings, at: DateTime<Utc>, now: DateTime<Utc>, zone: ScheduleZone) -> String {
    let (at, today) = (at.with_timezone(&zone), now.with_timezone(&zone).date_naive());
    let time = strings.time_of_day(at.hour(), at.minute());
    let by_day = |words: &str| strings.t_with(words, &[("time", Arg::Str(&time))]);
    match (at.date_naive() - today).num_days() {
        0 => by_day("Today {{time}}"),
        1 => by_day("Tomorrow {{time}}"),
        -1 => by_day("Yesterday {{time}}"),
        away => format!("{} {time}", far_day(strings, at.date_naive(), away)),
    }
}

/// A day that is neither today nor next to it, but so many days `away`: by its name while that is near, and by the date otherwise.
pub fn far_day(strings: &Strings, day: NaiveDate, away: i64) -> String {
    match away {
        2..=6 => strings.t(DAYS[day.weekday().num_days_from_monday() as usize]).into_owned(),
        _ => day.format("%Y-%m-%d").to_string(),
    }
}

/// A time of day as somebody types it: `8:30`, `0830`, `8`, with the half of the day before or behind it.
pub fn read_time(text: &str) -> Option<(u32, u32)> {
    let text = text.trim().to_lowercase();
    let halves = [("오전", 0), ("오후", 12), ("上午", 0), ("下午", 12), ("午前", 0), ("午後", 12), ("am", 0), ("pm", 12), ("a.m.", 0), ("p.m.", 12)];
    let found = halves.iter().find_map(|(word, hours)| Some((text.strip_prefix(word).or_else(|| text.strip_suffix(word))?.trim(), *hours)));
    let (clock, half) = found.map_or((text.as_str(), None), |(clock, hours)| (clock, Some(hours)));
    let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse::<u32>().ok()).flatten();
    let (hour, minute) = match clock.split_once([':', '.', '시']) {
        Some((hour, minute)) => {
            let minute = minute.trim().trim_end_matches('분').trim();
            (digits(hour.trim())?, if minute.is_empty() { 0 } else { digits(minute).filter(|_| minute.len() == 2)? })
        }
        None if (3..=4).contains(&clock.len()) => digits(clock).map(|both| (both / 100, both % 100))?,
        None => (digits(clock).filter(|_| (1..=2).contains(&clock.len()))?, 0),
    };
    let hour = match half {
        Some(half) => (1..=12).contains(&hour).then_some(hour % 12 + half)?,
        None => hour,
    };
    (hour < 24 && minute < 60).then_some((hour, minute))
}

/// A date as somebody types it, the year first or left out: then it is the next such day from `today` on.
pub fn read_date(text: &str, today: NaiveDate) -> Option<NaiveDate> {
    let parts: Vec<u32> = text.trim().trim_end_matches('.').split(['-', '.', '/']).map(|part| part.trim().parse().ok()).collect::<Option<_>>()?;
    match parts[..] {
        [year, month, day] => NaiveDate::from_ymd_opt(i32::try_from(year).ok().filter(|year| (2000..3000).contains(year))?, month, day),
        [month, day] => {
            let in_year = |year| NaiveDate::from_ymd_opt(year, month, day);
            in_year(today.year()).filter(|date| *date >= today).or_else(|| in_year(today.year() + 1))
        }
        _ => None,
    }
}

/// The moment that a date and a time of day are in the zone. A time that a change of the clocks leaves out is none.
pub fn moment(date: NaiveDate, (hour, minute): (u32, u32), zone: ScheduleZone) -> Option<DateTime<Utc>> {
    Some(zone.from_local_datetime(&date.and_hms_opt(hour, minute, 0)?).earliest()?.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    fn seoul() -> ScheduleZone {
        zone_of(Some("Asia/Seoul"))
    }

    fn says(locale: Locale, line: &str) -> Option<String> {
        When::of_line(line).words(&Strings::new(locale), at("2026-12-25T03:00:00Z"), seoul()).map(|words| words.join(" | "))
    }

    #[test]
    fn a_line_comes_back_as_the_form_has_it_and_as_it_was() {
        let days = |days, hour, minute| When::Days { days, hour, minute };
        let known = [
            ("0 9 * * *", days(ALL_DAYS, 9, 0)),
            ("30 8 * * 1-5", days(WEEKDAYS, 8, 30)),
            ("0 14 * * 0,1,3", days([true, false, true, false, false, false, true], 14, 0)),
            ("5 7 * * 0,6", days(WEEKEND, 7, 5)),
            ("15 * * * *", When::Hours { every: 1, minute: 15 }),
            ("0 */3 * * *", When::Hours { every: 3, minute: 0 }),
        ];
        for (line, when) in known {
            assert_eq!(When::of_line(line), when, "{line}");
            assert_eq!(when.line().as_deref(), Some(line));
        }
        // What the form cannot give back word for word stays the line that somebody wrote.
        for line in ["*/15 9-18 * * 1-5", "0 9 * * mon-fri", "0 9 1 * *", "0 */5 * * *", "0 9 * * 1#1", "00 9 * * 5,1", "0 0 9 * * *", "nonsense"] {
            assert_eq!(When::of_line(line), When::Line(line.to_owned()));
        }
        assert_eq!(When::of_line(" 0  9 * * * ").line().as_deref(), Some("0 9 * * *"));
    }

    #[test]
    fn a_line_is_said_in_words() {
        let korean = [
            ("0 9 * * *", "매일 오전 9:00"),
            ("30 8 * * 1-5", "평일 오전 8:30"),
            ("0 10 * * 0,6", "주말 오전 10:00"),
            ("0 9 * * 1", "매주 월요일 오전 9:00"),
            ("0 14 * * 1,3,5", "월, 수, 금 오후 2:00"),
            ("15 * * * *", "매시간 15분"),
            ("0 * * * *", "매시간"),
            ("0 */3 * * *", "3시간마다"),
            ("5 */3 * * *", "3시간마다 05분"),
            ("*/15 9-18 * * mon-fri", "평일 | 15분마다 | 오전 9:00~오후 6:45"),
            ("*/10 * * * *", "10분마다"),
            ("* * * * *", "1분마다"),
            ("0 9,13 * * *", "매일 오전 9:00, 오후 1:00"),
            ("0 9 1,15 * *", "매달 1, 15일 오전 9:00"),
            ("0 18 L * *", "매달 마지막 날 오후 6:00"),
            ("0 0 9 * * *", "매일 오전 9:00"),
            ("30 9-17 * * *", "매시간 30분 | 오전 9:30~오후 5:30"),
        ];
        for (line, words) in korean {
            assert_eq!(says(Locale::Ko, line).as_deref(), Some(words), "{line}");
        }
        assert_eq!(says(Locale::En, "0 14 * * 1,3,5").as_deref(), Some("Mon, Wed, Fri at 2:00 PM"));
        // A line that says more than a few words can is not said in part.
        for line in ["0 9 * * 1#1", "0 9 * 1 *", "0 9 15 * 1", "*/7 * * * *", "0 22-2 * * *", "30 0 9 * * *", "61 9 * * *", "0 9 * *"] {
            assert_eq!(says(Locale::Ko, line), None, "{line}");
        }
    }

    #[test]
    fn a_near_day_has_its_name_and_a_far_one_its_date() {
        let ko = Strings::new(Locale::Ko);
        let now = at("2026-12-25T14:50:00Z"); // 23:50 in Seoul, a Friday.
        let said = |time: &str| When::Once(at(time)).words(&ko, now, seoul()).unwrap().concat();
        assert_eq!(said("2026-12-25T14:55:00Z"), "오늘 오후 11:55");
        assert_eq!(said("2026-12-25T15:05:00Z"), "내일 오전 12:05");
        assert_eq!(said("2026-12-24T05:00:00Z"), "어제 오후 2:00");
        assert_eq!(said("2026-12-27T23:30:00Z"), "월요일 오전 8:30");
        assert_eq!(said("2027-01-04T00:00:00Z"), "2027-01-04 오전 9:00");
    }

    fn next(line: &str, zone: &str, after: &str) -> Vec<String> {
        let times = When::of_line(line).next(3, at(after), zone_of(Some(zone)));
        times.iter().map(|time| time.format("%m-%d %H:%M").to_string()).collect()
    }

    #[test]
    fn the_next_times_keep_to_the_clock_over_a_change_to_summer_time() {
        // In New York 2:30 does not exist on 8 March 2026, and that day is left out. The clock's 8:30 is another hour of UTC from then on.
        assert_eq!(next("30 2 * * *", "America/New_York", "2026-03-07T00:00:00Z"), ["03-07 07:30", "03-09 06:30", "03-10 06:30"]);
        assert_eq!(next("30 8 * * *", "America/New_York", "2026-03-07T00:00:00Z"), ["03-07 13:30", "03-08 12:30", "03-09 12:30"]);
        // In Berlin the clocks go back on 25 October 2026: 2:30 comes twice, and it runs once.
        assert_eq!(next("30 2 * * *", "Europe/Berlin", "2026-10-24T12:00:00Z"), ["10-25 01:30", "10-26 01:30", "10-27 01:30"]);
        assert_eq!(moment(NaiveDate::from_ymd_opt(2026, 3, 8).unwrap(), (2, 30), zone_of(Some("America/New_York"))), None);
    }

    #[test]
    fn the_next_times_go_over_the_end_of_a_month() {
        assert_eq!(next("0 9 * * *", "UTC", "2026-02-27T10:00:00Z"), ["02-28 09:00", "03-01 09:00", "03-02 09:00"]);
        assert_eq!(next("30 8 * * 1-5", "Asia/Seoul", "2027-01-29T00:00:00Z"), ["01-31 23:30", "02-01 23:30", "02-02 23:30"]);
        assert_eq!(next("0 9 31 * *", "UTC", "2026-01-31T10:00:00Z"), ["03-31 09:00", "05-31 09:00", "07-31 09:00"]);
        assert_eq!(next("0 9 L * *", "UTC", "2026-01-31T10:00:00Z"), ["02-28 09:00", "03-31 09:00", "04-30 09:00"]);
        assert!(next("0 9 31 2 *", "UTC", "2026-01-31T10:00:00Z").is_empty(), "a day that never comes");
        let once = When::Once(at("2026-12-26T05:00:00Z"));
        assert_eq!(once.next(3, at("2026-12-25T00:00:00Z"), seoul()).len(), 1);
        assert!(once.next(3, at("2026-12-26T05:00:00Z"), seoul()).is_empty());
    }

    #[test]
    fn a_time_is_read_as_people_write_it() {
        let read = ["8:30", "08:30", "0830", "830", "8시 30분", "오전 8:30", "8.30", "8:30 AM"].map(read_time);
        assert_eq!(read, [Some((8, 30)); 8]);
        assert_eq!([read_time("오후 2:05"), read_time("2:05pm"), read_time("14:05")], [Some((14, 5)); 3]);
        assert_eq!([read_time("9"), read_time("9시"), read_time("12 am"), read_time("오후 12:00")], [Some((9, 0)), Some((9, 0)), Some((0, 0)), Some((12, 0))]);
        for wrong in ["", "24:00", "8:60", "8:3", "13 pm", "0 am", "eight", "8:30:15", "12345"] {
            assert_eq!(read_time(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_date_without_a_year_is_the_next_such_day() {
        let day = |year, month, day| NaiveDate::from_ymd_opt(year, month, day).unwrap();
        let read = |text: &str| read_date(text, day(2026, 12, 25));
        assert_eq!([read("2026-12-28"), read("2026. 12. 28."), read("12/28")], [Some(day(2026, 12, 28)); 3]);
        assert_eq!(read("1/3"), Some(day(2027, 1, 3)));
        assert_eq!([read("2026-02-30"), read("12"), read("tomorrow"), read("")], [None; 4]);
    }

    #[test]
    fn the_words_in_tables_are_in_the_catalogs() {
        assert_eq!(crate::strings::tests::untranslated(DAYS.into_iter().chain(["Weekdays", "Weekends", "Daily at {{time}}"])), Vec::<String>::new());
        let ko = Strings::new(Locale::Ko);
        assert_eq!((0..7).map(|day| short_day(&ko, day)).collect::<String>(), "월화수목금토일");
    }
}
