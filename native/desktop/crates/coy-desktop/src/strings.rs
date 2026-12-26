//! The interface language (ADR 0015, decision 8): Mixdog's catalogs keyed by its English text, the language negotiated
//! from the system's preferences, and GPUI Kit's own strings set to the same language where the Kit has it.

use std::borrow::Cow;
use std::cell::Cell;

use coy_i18n::{Arg, Locale, Strings};
use gpui_kit::{App, Global, SharedString};

/// The languages GPUI Kit's `locales/ui.yml` carries. It has no Korean, German, Italian or Vietnamese yet.
const KIT_LOCALES: [&str; 12] = ["en", "ar", "da", "es", "fr", "ja", "pt-BR", "ru", "uk", "zh-CN", "zh-HK", "zh-TW"];

/// The app's language: a GPUI global so every view reads the same snapshot.
pub struct I18n(pub Strings);

impl Global for I18n {}

/// The interface language from the system's preferred languages (`COY_DESKTOP_LOCALE`, one tag, overrides them).
pub fn system_locale() -> Locale {
    if let Some(tag) = std::env::var("COY_DESKTOP_LOCALE").ok().filter(|tag| !tag.is_empty()) {
        return Locale::negotiate([tag.as_str()]);
    }
    let preferred: Vec<String> = sys_locale::get_locales().collect();
    Locale::negotiate(preferred.iter().map(String::as_str))
}

/// The Kit's language for `locale`: the same tag when the Kit has it, else English.
pub fn kit_locale(locale: Locale) -> &'static str {
    KIT_LOCALES.iter().copied().find(|tag| *tag == locale.tag()).unwrap_or("en")
}

thread_local! {
    /// The same as [`I18n`], for [`here`].
    static HERE: Cell<Option<Strings>> = const { Cell::new(None) };
}

/// Installs `locale` for the app and the Kit.
pub fn install(locale: Locale, cx: &mut App) {
    gpui_kit::component::set_locale(kit_locale(locale));
    HERE.set(Some(Strings::new(locale)));
    cx.set_global(I18n(Strings::new(locale)));
}

/// A catalog string by its English key.
pub fn t(cx: &App, key: &str) -> SharedString {
    match cx.global::<I18n>().0.t(key) {
        Cow::Borrowed(text) => SharedString::new(text),
        Cow::Owned(text) => SharedString::from(text),
    }
}

/// A catalog string for a text that is made without the app at hand, such as that of an error. The windows' thread knows the language, any other
/// one says it in English.
pub fn here(key: &'static str) -> Cow<'static, str> {
    HERE.get().map_or(Cow::Borrowed(key), |strings| Cow::Owned(strings.t(key).into_owned()))
}

/// A catalog string with its `{{placeholders}}` filled.
pub fn t_with(cx: &App, key: &str, args: &[(&str, Arg<'_>)]) -> SharedString {
    SharedString::from(cx.global::<I18n>().0.t_with(key, args))
}

/// Mixdog's compact elapsed time (`1m 05s`), from the catalogs' unit strings; empty under a second.
pub fn elapsed(strings: &Strings, ms: u64) -> String {
    let total = ms / 1_000;
    if total == 0 {
        return String::new();
    }
    let parts = [
        (total / 86_400, "{{days}}d", "days"),
        (total / 3_600 % 24, "{{hours}}h", "hours"),
        (total / 60 % 60, "{{minutes}}m", "minutes"),
        (total % 60, "{{seconds}}s", "seconds"),
    ];
    let first = parts.iter().position(|(count, ..)| *count > 0).unwrap_or(parts.len() - 1);
    let last = parts.iter().rposition(|(count, ..)| *count > 0).unwrap_or(first).max(first);
    parts[first..=last]
        .iter()
        .enumerate()
        .map(|(index, (count, key, name))| {
            // Minutes and seconds keep two digits, as on a clock; the hours after a number of days do not.
            let value = if index > 0 && *name != "hours" { format!("{count:02}") } else { count.to_string() };
            strings.t_with(key, &[(name, Arg::Str(&value))])
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// When something happened, on this computer's clock.
#[derive(Debug, PartialEq, Eq)]
pub struct LocalTime {
    /// The time of day as the language writes it.
    pub time: String,
    /// The date with it, for a tooltip.
    pub full: String,
}

/// `at_ms` (Unix time) in `zone`; `None` for a time that does not exist.
fn time_in<Zone: chrono::TimeZone>(strings: &Strings, at_ms: i64, zone: &Zone) -> Option<LocalTime> {
    use chrono::{Datelike, Timelike};
    let at = zone.timestamp_millis_opt(at_ms).single()?;
    let time = strings.time_of_day(at.hour(), at.minute());
    Some(LocalTime { full: format!("{:04}-{:02}-{:02} {time}", at.year(), at.month(), at.day()), time })
}

pub fn local_time(strings: &Strings, at_ms: i64) -> Option<LocalTime> {
    time_in(strings, at_ms, &chrono::Local)
}

/// When something was or will be, in a sentence: the time of day, with the date where that is not the date of `now_ms`.
pub fn moment(strings: &Strings, at_ms: i64, now_ms: i64) -> Option<String> {
    moment_in(strings, at_ms, now_ms, &chrono::Local)
}

fn moment_in<Zone: chrono::TimeZone>(strings: &Strings, at_ms: i64, now_ms: i64, zone: &Zone) -> Option<String> {
    let day = |ms| Some(zone.timestamp_millis_opt(ms).single()?.date_naive());
    let LocalTime { time, full } = time_in(strings, at_ms, zone)?;
    Some(if day(at_ms) == day(now_ms) { time } else { full })
}

/// Between two facts in a line that the core has written. It is there to be read: what a person sees is not joined with it.
pub const WIRE: &str = " \u{b7} ";

/// The facts of a line that the core has written. What stands in quotes, as the pattern of a search does, is one of them.
pub fn facts_of(line: &str) -> Vec<&str> {
    let (mut facts, mut from) = (Vec::new(), 0);
    for (at, _) in line.match_indices(WIRE) {
        // A quote that never ends keeps the rest together as it was written.
        if line[from..at].matches('"').count().is_multiple_of(2) {
            facts.push(&line[from..at]);
            from = at + WIRE.len();
        }
    }
    facts.push(&line[from..]);
    facts
}

/// Facts or names where there is one string for them and nothing else: a tooltip, a sentence, the name of a file.
pub fn listed<T: AsRef<str>>(strings: &Strings, facts: impl IntoIterator<Item = T>) -> String {
    let between = if matches!(strings.locale(), Locale::Ja | Locale::ZhCn | Locale::ZhTw) { "、" } else { ", " };
    let mut line = String::new();
    for fact in facts {
        if !line.is_empty() {
            line.push_str(between);
        }
        line.push_str(fact.as_ref());
    }
    line
}

/// A size as the systems write it, by thousands: `34 KB`, `5.2 MB`, `340 MB`.
pub fn size(bytes: u64) -> String {
    let (mut amount, mut unit) = (bytes as f64, 0);
    // What would be written as 1000 is one of the next unit.
    while amount >= 999.5 && unit < 4 {
        amount /= 1e3;
        unit += 1;
    }
    let digits = usize::from(unit > 1 && amount < 9.95);
    format!("{amount:.digits$} {}", ["B", "KB", "MB", "GB", "TB"][unit])
}

/// Now, in milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    i64::try_from(now.as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Which of these texts a catalog does not have, for a test of texts that are chosen by what they stand for.
    pub(crate) fn untranslated<'a>(keys: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        let all = Locale::ALL.into_iter().filter(|locale| *locale != Locale::En).map(Strings::new).collect::<Vec<_>>();
        let missing = |key: &'a str| all.iter().filter(move |strings| strings.t(key) == key).map(move |strings| format!("{}: {key}", strings.locale().tag()));
        keys.into_iter().flat_map(missing).collect()
    }

    #[test]
    fn a_size_has_as_many_digits_as_say_something() {
        let sizes = [0, 999, 1_000, 33_600, 999_499, 999_500, 5_250_000, 9_960_000, 340_200_000, 1_240_000_000, 5_000_000_000_000_000];
        assert_eq!(sizes.map(size), ["0 B", "999 B", "1 KB", "34 KB", "999 KB", "1.0 MB", "5.2 MB", "10 MB", "340 MB", "1.2 GB", "5000 TB"]);
    }

    #[test]
    fn a_line_of_the_core_is_taken_apart_between_its_facts() {
        assert_eq!(facts_of("a.rs \u{b7} lines 10-29 \u{b7} x"), ["a.rs", "lines 10-29", "x"]);
        assert_eq!(facts_of("pattern: \"a \u{b7} b\" \u{b7} path: src"), ["pattern: \"a \u{b7} b\"", "path: src"], "what is looked for may have the dot");
        assert_eq!(facts_of("a \"b \u{b7} c"), ["a \"b \u{b7} c"], "nobody knows where the quote ends");
        assert_eq!(facts_of(""), [""]);
        assert_eq!([Locale::Ko, Locale::Ja].map(|locale| listed(&Strings::new(locale), ["a", "b"])), ["a, b", "a、b"]);
    }

    #[test]
    fn a_time_is_read_on_the_zones_clock() {
        let at = |locale, zone: i32| time_in(&Strings::new(locale), 1_798_000_320_000, &chrono::FixedOffset::east_opt(zone * 3_600).unwrap()).unwrap();
        assert_eq!(at(Locale::En, 0), LocalTime { time: "4:32 AM".into(), full: "2026-12-23 4:32 AM".into() });
        assert_eq!(at(Locale::Ko, 9).full, "2026-12-23 오후 1:32");
        assert_eq!(at(Locale::De, -8).full, "2026-12-22 20:32");
        assert_eq!(time_in(&Strings::new(Locale::En), i64::MAX, &chrono::Utc), None);
    }

    #[test]
    fn a_moment_of_another_day_says_which() {
        let (at, zone) = (1_798_000_320_000, chrono::FixedOffset::east_opt(9 * 3_600).unwrap());
        let said = |now| moment_in(&Strings::new(Locale::En), at, now, &zone).unwrap();
        assert_eq!(said(at + 3_600_000), "1:32 PM");
        assert_eq!(said(at + 11 * 3_600_000), "2026-12-23 1:32 PM", "after midnight");
    }

    /// The strings that stand in a table, which `coy-i18n` does not see when it looks through the sources for calls of `t`.
    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        use crate::{account, import_gate, import_view, onboarding};
        let refusals = import_gate::REFUSAL_CODES.iter().map(|code| import_gate::refusal_copy(code)).flat_map(|copy| [copy.title, copy.advice]);
        let memory = ["compatible: PostgreSQL 16", "omitted: none"].map(|line| import_view::memory_line(line).0);
        let steps = onboarding::STEPS.iter().flat_map(|step| [step.label(), step.title(), step.subtitle()]);
        let texts: Vec<&str> = refusals.chain(import_view::COMES_OVER).chain(memory).chain(steps).chain([account::NOT_STARTED]).collect();
        let strings = Strings::new(Locale::Ko);
        let english: Vec<_> = texts.into_iter().filter(|text| strings.t(text) == *text).collect();
        assert!(english.is_empty(), "{english:#?}");
    }

    #[test]
    fn the_kit_follows_the_app_language_where_it_has_it() {
        assert_eq!(kit_locale(Locale::Ja), "ja");
        assert_eq!(kit_locale(Locale::ZhTw), "zh-TW");
        assert_eq!(kit_locale(Locale::PtBr), "pt-BR");
        for missing in [Locale::Ko, Locale::De, Locale::It, Locale::Vi] {
            assert_eq!(kit_locale(missing), "en", "{missing:?}");
        }
    }

    #[test]
    fn elapsed_time_is_compact_and_translated() {
        let en = Strings::new(Locale::En);
        assert_eq!(elapsed(&en, 400), "");
        assert_eq!(elapsed(&en, 6_700), "6s");
        assert_eq!(elapsed(&en, 65_000), "1m 05s");
        assert_eq!(elapsed(&en, 120_000), "2m");
        assert_eq!(elapsed(&en, 3_600_000 + 3_000), "1h 00m 03s");
        assert_eq!(elapsed(&en, 76 * 3_600_000), "3d 4h");
        let ko = Strings::new(Locale::Ko);
        assert_eq!((elapsed(&ko, 65_000), elapsed(&ko, 76 * 3_600_000)), ("1분 05초".into(), "3일 4시간".into()));
    }
}
