//! When the core goes on with a turn that a limit has stopped, in words: on the button that has it do so, and in the line over the message field
//! while it waits (`wait_strip.rs`).

use chrono::{DateTime, NaiveDate, Timelike, Utc};
use coy_i18n::{Arg, Strings};

use crate::automations::when::{self, ScheduleZone, day_and_time, far_day, zone_of};

/// How many days after today it is, its day and the time of day.
fn parts(strings: &Strings, at: DateTime<Utc>, now: DateTime<Utc>, zone: ScheduleZone) -> (i64, NaiveDate, String) {
    let (at, today) = (at.with_timezone(&zone), now.with_timezone(&zone).date_naive());
    ((at.date_naive() - today).num_days(), at.date_naive(), strings.time_of_day(at.hour(), at.minute()))
}

fn time_in(strings: &Strings, at: DateTime<Utc>, now: DateTime<Utc>, zone: ScheduleZone) -> String {
    match parts(strings, at, now, zone) {
        (0, _, time) => time,
        _ => day_and_time(strings, at, now, zone),
    }
}

fn sentence_in(strings: &Strings, at: DateTime<Utc>, now: DateTime<Utc>, zone: ScheduleZone) -> String {
    let (away, day, time) = parts(strings, at, now, zone);
    let time = ("time", Arg::Str(&time));
    match away {
        0 => strings.t_with("Continues at {{time}}", &[time]),
        1 => strings.t_with("Continues tomorrow at {{time}}", &[time]),
        _ => strings.t_with("Continues {{day}} at {{time}}", &[("day", Arg::Str(&far_day(strings, day, away))), time]),
    }
}

/// `None` for a time (epoch ms) that does not exist.
fn both(at_ms: i64, now_ms: i64) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    Some((DateTime::from_timestamp_millis(at_ms)?, DateTime::from_timestamp_millis(now_ms)?))
}

/// The time beside other words: with the day, unless that is today.
pub fn time(strings: &Strings, at_ms: i64, now_ms: i64) -> Option<String> {
    both(at_ms, now_ms).map(|(at, now)| time_in(strings, at, now, zone_of(None)))
}

pub fn sentence(strings: &Strings, at_ms: i64, now_ms: i64) -> Option<String> {
    both(at_ms, now_ms).map(|(at, now)| sentence_in(strings, at, now, zone_of(None)))
}

/// In how many milliseconds the day of `now_ms` ends, and the words may be others.
pub fn until_midnight(now_ms: i64) -> Option<u64> {
    let zone = zone_of(None);
    let today = DateTime::from_timestamp_millis(now_ms)?.with_timezone(&zone).date_naive();
    let next = when::moment(today.succ_opt()?, (0, 0), zone)?;
    u64::try_from(next.timestamp_millis() - now_ms).ok()
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use coy_i18n::{Locale, Strings};

    use super::{sentence_in, time_in, zone_of};
    use crate::strings::tests::untranslated;

    fn says(locale: Locale, at: &str) -> (String, String) {
        let moment = |text: &str| text.parse::<DateTime<Utc>>().unwrap();
        // A Friday, half past two in the afternoon in Seoul.
        let (strings, at, now, zone) = (Strings::new(locale), moment(at), moment("2026-12-25T05:30:00Z"), zone_of(Some("Asia/Seoul")));
        (time_in(&strings, at, now, zone), sentence_in(&strings, at, now, zone))
    }

    fn both(time: &str, sentence: &str) -> (String, String) {
        (time.to_owned(), sentence.to_owned())
    }

    #[test]
    fn it_says_when_it_goes_on_and_names_the_day_unless_that_is_today() {
        let ko = |at| says(Locale::Ko, at);
        assert_eq!(ko("2026-12-25T09:40:00Z"), both("오후 6:40", "오후 6:40에 계속 예정"));
        assert_eq!(ko("2026-12-25T17:10:00Z"), both("내일 오전 2:10", "내일 오전 2:10에 계속 예정"));
        assert_eq!(ko("2026-12-27T18:00:00Z"), both("월요일 오전 3:00", "월요일 오전 3:00에 계속 예정"));
        assert_eq!(ko("2027-01-02T18:00:00Z"), both("2027-01-03 오전 3:00", "2027-01-03 오전 3:00에 계속 예정"));
        let en = |at| says(Locale::En, at);
        assert_eq!(en("2026-12-25T09:40:00Z"), both("6:40 PM", "Continues at 6:40 PM"));
        assert_eq!(en("2026-12-25T17:10:00Z"), both("Tomorrow 2:10 AM", "Continues tomorrow at 2:10 AM"));
        assert_eq!(en("2026-12-27T18:00:00Z"), both("Monday 3:00 AM", "Continues Monday at 3:00 AM"));
    }

    #[test]
    fn the_words_are_in_the_catalogs() {
        let keys = ["Continues at {{time}}", "Continues tomorrow at {{time}}", "Continues {{day}} at {{time}}", "Continue when the limit resets"];
        assert_eq!(untranslated(keys), [] as [String; 0]);
    }
}
