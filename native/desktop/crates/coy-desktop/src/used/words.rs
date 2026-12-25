//! What the page says of the use of a period: counts, money, and times.

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use coy_i18n::{Arg, Strings};
use coy_presentation::limits::grouped;
use coy_presentation::reading::short_tokens;

use super::figures::{Grain, Line, Paid, Span, Use};
use crate::automations::when::short_day;

/// Where a number is not known.
pub const UNKNOWN: &str = "–";

/// 842, 12.3k, 1.2M, 6.8B.
pub fn tokens(count: u64) -> String {
    match count {
        0..999_950_000 => short_tokens(count as i64),
        _ => format!("{:.1}", count as f64 / 1e9).trim_end_matches(".0").to_owned() + "B",
    }
}

/// An amount in dollars. One that is not nothing does not read as nothing.
pub fn dollars(usd: f64) -> String {
    let cents = (usd.max(0.0) * 100.0).round() as u64;
    if cents == 0 && usd > 0.0 {
        return "<$0.01".to_owned();
    }
    format!("${}.{:02}", grouped(cents / 100), cents % 100)
}

pub fn percent(share: Option<f64>) -> String {
    share.map_or_else(|| UNKNOWN.to_owned(), |share| format!("{}%", share.round()))
}

/// The input of requests of which some may not have told it.
pub fn input(used: &Use) -> String {
    if used.input() == 0 && used.unmeasured > 0 { UNKNOWN.to_owned() } else { tokens(used.input()) }
}

/// What a model's requests have cost.
pub fn cost(line: &Line, strings: &Strings) -> String {
    match line.paid {
        Paid::Plan => strings.t("Subscription").into_owned(),
        Paid::Nothing => strings.t("Local").into_owned(),
        Paid::Each if line.used.priced == 0 => UNKNOWN.to_owned(),
        Paid::Each => dollars(line.used.usd),
    }
}

/// The money of a period. What a plan covers was not paid for, so its worth stands below, in words that say what it is.
#[derive(Debug, PartialEq, Eq)]
pub struct Bill {
    pub name: String,
    pub amount: String,
    /// Each is a line of facts.
    pub notes: Vec<Vec<String>>,
}

impl Bill {
    pub fn of(lines: &[Line], strings: &Strings) -> Bill {
        let sum = |paid: Paid| Use::sum(lines.iter().filter(|line| line.paid == paid));
        let (each, plan) = (sum(Paid::Each), sum(Paid::Plan));
        let t = |key: &str| strings.t(key).into_owned();
        let with_plan = || t("Used with a subscription");
        let amount = match (each.requests, each.priced) {
            (0, _) if plan.requests > 0 => with_plan(),
            (0, _) => dollars(0.0),
            (_, 0) => t("Price unavailable"),
            _ => dollars(each.usd),
        };
        let mut notes = Vec::new();
        if (1..each.requests).contains(&each.priced) {
            notes.push(vec![t("Requests without a known price are not counted")]);
        }
        let beside = (each.requests > 0 && plan.requests > 0).then(with_plan);
        let worth = (plan.usd > 0.0).then(|| strings.t_with("Estimated at API prices: {{amount}}", &[("amount", Arg::Str(&dollars(plan.usd)))]));
        if beside.is_some() || worth.is_some() {
            notes.push(beside.into_iter().chain(worth).collect());
        }
        Bill { name: t(if each.requests > 0 { "API cost" } else { "Cost" }), amount, notes }
    }
}

/// A day of the year, as the language writes it.
pub fn date(day: NaiveDate, strings: &Strings) -> String {
    let (month, day) = (day.month().to_string(), day.day().to_string());
    strings.t_with("{{month}}/{{day}}", &[("month", Arg::Str(&month)), ("day", Arg::Str(&day))])
}

/// The day of a moment, on this computer's clock.
pub fn day_of(at_ms: i64, strings: &Strings) -> String {
    Local.timestamp_millis_opt(at_ms).single().map(|at| date(at.date_naive(), strings)).unwrap_or_default()
}

/// Below the scale: where a bar begins.
pub fn begins(span: &Span, grain: Grain, strings: &Strings) -> String {
    match (grain, span.hour) {
        (_, Some(hour)) => strings.time_of_day(hour, 0),
        (Grain::Month, _) => span.from.format("%Y-%m").to_string(),
        (Grain::Year, _) => span.from.year().to_string(),
        _ => date(span.from, strings),
    }
}

/// The whole time that a bar stands for.
pub fn whole(span: &Span, grain: Grain, strings: &Strings) -> String {
    let from_to = |from: &str, to: &str| strings.t_with("{{from}} to {{to}}", &[("from", Arg::Str(from)), ("to", Arg::Str(to))]);
    match (grain, span.hour) {
        (_, Some(hour)) => from_to(&strings.time_of_day(hour, 0), &strings.time_of_day((hour + 1) % 24, 0)),
        (Grain::Week, _) if span.from != span.to => from_to(&date(span.from, strings), &date(span.to, strings)),
        (Grain::Day | Grain::Week, _) => format!("{} ({})", date(span.from, strings), short_day(strings, span.from.weekday().num_days_from_monday() as usize)),
        _ => begins(span, grain, strings),
    }
}

/// What the bars show.
pub fn heading(grain: Grain) -> &'static str {
    match grain {
        Grain::Hour => "Tokens by hour",
        Grain::Day => "Tokens by day",
        Grain::Week => "Tokens by week",
        Grain::Month => "Tokens by month",
        Grain::Year => "Tokens by year",
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::{Value, json};

    use super::super::figures::tests::{answer, mixed, row};
    use super::super::figures::{Column, Grain, Line, Period, Span};
    use super::{Bill, begins, cost, dollars, heading, input, percent, tokens, whole};
    use crate::strings::tests::untranslated;

    fn bill(answer: &Value, locale: Locale) -> (String, String, Vec<String>) {
        let Bill { name, amount, notes } = Bill::of(&Line::list(answer), &Strings::new(locale));
        (name, amount, notes.iter().map(|facts| facts.join(" | ")).collect())
    }

    #[test]
    fn only_what_was_paid_with_a_key_is_an_amount() {
        let en = ("API cost".to_owned(), "$2.25".to_owned());
        let (name, amount, notes) = bill(&mixed(), Locale::En);
        assert_eq!((name, amount), en);
        assert_eq!(notes, ["Requests without a known price are not counted", "Used with a subscription | Estimated at API prices: $13.50"]);
        let (name, amount, notes) = bill(&mixed(), Locale::Ko);
        assert_eq!((name.as_str(), amount.as_str()), ("API 비용", "$2.25"));
        assert_eq!(notes, ["가격을 모르는 요청은 제외됨", "구독으로 사용 | API 요금으로 추정하면 $13.50"]);
    }

    #[test]
    fn a_plan_alone_is_no_money_at_all() {
        let plan = answer(&[("anthropic-oauth", "oauth", vec![row("opus", 20, [100, 9_000, 400, 500], Some(12.5))])]);
        assert_eq!(bill(&plan, Locale::Ko), ("비용".into(), "구독으로 사용".into(), vec!["API 요금으로 추정하면 $12.50".into()]));
        assert_eq!(bill(&plan, Locale::En), ("Cost".into(), "Used with a subscription".into(), vec!["Estimated at API prices: $12.50".into()]));
        // The core may not know what the plan's model would cost.
        let unknown = answer(&[("anthropic-oauth", "oauth", vec![row("next", 20, [100, 0, 0, 5], None)])]);
        assert_eq!(bill(&unknown, Locale::Ko), ("비용".into(), "구독으로 사용".into(), vec![]));
    }

    #[test]
    fn a_price_that_nobody_knows_is_no_nothing() {
        let own = answer(&[("custom-1", "api", vec![row("own", 3, [700, 0, 0, 80], None)])]);
        assert_eq!(bill(&own, Locale::Ko), ("API 비용".into(), "가격 미확인".into(), vec![]));
        let here = answer(&[("mixdog-local", "local", vec![row("small", 3, [700, 0, 0, 80], Some(0.0))])]);
        assert_eq!(bill(&here, Locale::Ko), ("비용".into(), "$0.00".into(), vec![]));
        let ko = Strings::new(Locale::Ko);
        let costs = |answer: &Value| Line::list(answer).iter().map(|line| cost(line, &ko)).collect::<Vec<_>>();
        assert_eq!(costs(&mixed()), ["구독", "구독", "$2.25", "<$0.01", "–"]);
        assert_eq!(costs(&here), ["로컬"]);
    }

    #[test]
    fn numbers_are_as_short_as_they_can_be_read() {
        assert_eq!([842, 12_340, 59_524_012, 6_823_673_684, 2_000_000_000].map(tokens), ["842", "12.3k", "59.5M", "6.8B", "2B"]);
        assert_eq!([0.0, 0.004, 0.02344, 12.345, 1_234.5].map(dollars), ["$0.00", "<$0.01", "$0.02", "$12.35", "$1,234.50"]);
        assert_eq!([percent(Some(92.06)), percent(None)], ["92%", "–"]);
        let mut row = row("composer", 4, [0, 0, 0, 900], Some(0.0));
        row["unmeasuredTurns"] = json!(4);
        assert_eq!(input(&Line::list(&answer(&[("cursor-oauth", "oauth", vec![row])]))[0].used), "–");
    }

    #[test]
    fn a_bar_says_its_time_as_the_language_does() {
        let (en, ko, de) = (Strings::new(Locale::En), Strings::new(Locale::Ko), Strings::new(Locale::De));
        let span = |from: &str, to: &str, hour| Span { from: from.parse().unwrap(), to: to.parse().unwrap(), hour };
        let day = span("2026-12-03", "2026-12-03", None);
        assert_eq!([&en, &ko, &de].map(|strings| begins(&day, Grain::Day, strings)), ["12/3", "12월 3일", "3.12."]);
        assert_eq!([&en, &ko].map(|strings| whole(&day, Grain::Day, strings)), ["12/3 (Thu)", "12월 3일 (목)"]);
        let week = span("2026-11-30", "2026-12-06", None);
        assert_eq!([&en, &ko].map(|strings| whole(&week, Grain::Week, strings)), ["11/30 to 12/6", "11월 30일~12월 6일"]);
        let hour = span("2026-12-03", "2026-12-03", Some(23));
        assert_eq!([begins(&hour, Grain::Hour, &ko), whole(&hour, Grain::Hour, &ko)], ["오후 11:00", "오후 11:00~오전 12:00"]);
        let month = span("2026-12-01", "2026-12-26", None);
        assert_eq!([whole(&month, Grain::Month, &ko), whole(&month, Grain::Year, &ko)], ["2026-12", "2026"]);
    }

    #[test]
    fn the_words_that_are_chosen_are_in_the_catalogs() {
        let headings = [Grain::Hour, Grain::Day, Grain::Week, Grain::Month, Grain::Year].map(heading);
        let columns = [Column::Model, Column::Provider, Column::Requests, Column::Input, Column::Output, Column::Cache, Column::Cost];
        let columns = columns.map(super::super::table::heading);
        let own = ["Requests without a known price are not counted", "Used with a subscription", "Estimated at API prices: {{amount}}"];
        // Some languages have the same word for these as English.
        let same = ["Input", "Output", "Cache", "Model", "Provider", "Local"];
        let texts = Period::EACH.map(Period::label).into_iter().chain(headings).chain(columns).chain(own).filter(|text| !same.contains(text));
        assert_eq!(untranslated(texts), [] as [String; 0]);
    }
}
