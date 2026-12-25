//! What the requests of a period have used, as the core's ledger counts it (`usage/getUsageStats`): by model, and by day.
//!
//! The core tells the models of a period and the days of a period, but not the models of each day. So it is asked once for the period, and
//! once more for each bar that has anything in it.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::future::Future;

use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate, TimeZone, Timelike};
use serde_json::{Value, json};

/// So many models have a colour of their own. The others are one part.
pub const NAMED: usize = 4;
/// More bars than this are not told apart. A longer time has one for each week, month or year.
const MOST_BARS: usize = 45;
const HOUR: i64 = 3_600_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Period {
    Today,
    Week,
    #[default]
    Month,
    All,
}

impl Period {
    pub const EACH: [Period; 4] = [Period::Today, Period::Week, Period::Month, Period::All];

    pub fn label(self) -> &'static str {
        match self {
            Period::Today => "Today",
            Period::Week => "7 days",
            Period::Month => "30 days",
            Period::All => "All",
        }
    }

    /// How the core is asked for it. It has no word for a day alone, so that is asked for by its date, which is `today` on the core's clock.
    pub fn options(self, today: NaiveDate) -> Value {
        match self {
            Period::Today => Span::day(today).options(),
            Period::Week => json!({ "view": "7d" }),
            // The core calls the views by what one step of them is.
            Period::Month => json!({ "view": "day" }),
            Period::All => json!({ "view": "all" }),
        }
    }
}

/// What requests have used, added up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Use {
    pub requests: u64,
    /// The input that no cache had.
    fresh: u64,
    from_cache: u64,
    to_cache: u64,
    pub output: u64,
    pub usd: f64,
    /// Of so many requests the price is known.
    pub priced: u64,
    /// Of so many the provider has not told the input.
    pub unmeasured: u64,
}

impl Use {
    fn read(row: &Value) -> Use {
        let count = |key: &str| row[key].as_f64().unwrap_or_default().max(0.0) as u64;
        Use {
            requests: count("turns"),
            fresh: count("input"),
            from_cache: count("cacheRead"),
            to_cache: count("cacheWrite"),
            output: count("output"),
            usd: row["costUsd"].as_f64().unwrap_or_default(),
            priced: count("costKnownTurns"),
            unmeasured: count("unmeasuredTurns"),
        }
    }

    fn add(&mut self, other: &Use) {
        self.requests += other.requests;
        self.fresh += other.fresh;
        self.from_cache += other.from_cache;
        self.to_cache += other.to_cache;
        self.output += other.output;
        self.usd += other.usd;
        self.priced += other.priced;
        self.unmeasured += other.unmeasured;
    }

    pub fn sum<'a>(lines: impl IntoIterator<Item = &'a Line>) -> Use {
        lines.into_iter().fold(Use::default(), |mut sum, line| {
            sum.add(&line.used);
            sum
        })
    }

    /// Everything that was sent, also what a cache had: that is what a request is as large as.
    pub fn input(&self) -> u64 {
        self.fresh + self.from_cache + self.to_cache
    }

    pub fn tokens(&self) -> u64 {
        self.input() + self.output
    }

    /// The share of the input that came from the cache, in percent. `None`: no input is known.
    pub fn cached(&self) -> Option<f64> {
        (self.input() > 0).then(|| self.from_cache as f64 * 100.0 / self.input() as f64)
    }
}

/// What requests to a provider cost the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paid {
    /// Each its own price, with an API key.
    Each,
    /// A plan covers them.
    Plan,
    /// They run on this computer.
    Nothing,
}

impl Paid {
    /// `kind`: how the core reached the provider. It is not there for what was used before the core kept it, and then the id says it.
    fn of(provider: &str, kind: &str) -> Paid {
        match kind {
            "local" => Paid::Nothing,
            "oauth" | "quota-api" => Paid::Plan,
            "" if coy_presentation::models::is_local(provider) => Paid::Nothing,
            "" if coy_presentation::limits::has_plan(provider) => Paid::Plan,
            _ => Paid::Each,
        }
    }
}

/// What one model of one provider has used.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub provider: String,
    pub model: String,
    pub paid: Paid,
    pub used: Use,
}

impl Line {
    /// The models of an answer. The core has a row of its own for the requests that were asked to be answered faster; here they are one.
    pub fn list(answer: &Value) -> Vec<Line> {
        let mut lines: Vec<Line> = Vec::new();
        for provider in answer["providers"].as_array().into_iter().flatten() {
            let id = provider["provider"].as_str().unwrap_or_default();
            let paid = Paid::of(id, provider["providerKind"].as_str().unwrap_or_default());
            for row in provider["models"].as_array().into_iter().flatten() {
                let (model, used) = (row["model"].as_str().unwrap_or_default(), Use::read(row));
                match lines.iter_mut().find(|line| line.provider == id && line.model == model) {
                    Some(line) => line.used.add(&used),
                    None => lines.push(Line { provider: id.to_owned(), model: model.to_owned(), paid, used }),
                }
            }
        }
        lines
    }
}

/// The tokens of each model, whoever has provided it, the most first.
fn by_model(lines: &[Line]) -> Vec<(String, u64)> {
    let mut sums: BTreeMap<&str, u64> = BTreeMap::new();
    for line in lines {
        *sums.entry(&line.model).or_default() += line.used.tokens();
    }
    let mut sums: Vec<_> = sums.into_iter().filter(|(_, tokens)| *tokens > 0).map(|(model, tokens)| (model.to_owned(), tokens)).collect();
    sums.sort_by_key(|(_, tokens)| Reverse(*tokens));
    sums
}

/// How long one bar is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grain {
    Hour,
    Day,
    Week,
    Month,
    Year,
}

/// The time that a bar stands for: a day or several, or an hour of a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub hour: Option<u32>,
}

impl Span {
    fn day(day: NaiveDate) -> Span {
        Span { from: day, to: day, hour: None }
    }

    fn options(&self) -> Value {
        let mut options = json!({ "view": "custom", "startDay": self.from.to_string(), "endDay": self.to.to_string() });
        if let Some(hour) = self.hour {
            // The end is the whole minute that it names.
            (options["startTime"], options["endTime"]) = (json!(format!("{hour:02}:00")), json!(format!("{hour:02}:59")));
        }
        options
    }

    /// One for each day from `first` to `last`, or for each week, month or year where that would be too many.
    fn list(first: NaiveDate, last: NaiveDate) -> (Grain, Vec<Span>) {
        for grain in [Grain::Day, Grain::Week, Grain::Month] {
            let spans = Self::each(grain, first, last);
            if spans.len() <= MOST_BARS {
                return (grain, spans);
            }
        }
        (Grain::Year, Self::each(Grain::Year, first, last))
    }

    fn each(grain: Grain, first: NaiveDate, last: NaiveDate) -> Vec<Span> {
        let after = |day: NaiveDate| match grain {
            Grain::Hour | Grain::Day => day.succ_opt(),
            Grain::Week => day.checked_add_days(Days::new(7 - u64::from(day.weekday().num_days_from_monday()))),
            Grain::Month => day.with_day(1)?.checked_add_months(Months::new(1)),
            Grain::Year => NaiveDate::from_ymd_opt(day.year() + 1, 1, 1),
        };
        let begins = std::iter::successors(Some(first), |day| after(*day)).take_while(|day| *day <= last);
        begins.map(|from| Span { from, to: after(from).and_then(|next| next.pred_opt()).unwrap_or(last).min(last), hour: None }).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub span: Span,
    /// The tokens of each model, the most first. Nothing was used where there is none.
    pub models: Vec<(String, u64)>,
}

impl Bar {
    pub fn tokens(&self) -> u64 {
        self.models.iter().map(|(_, tokens)| tokens).sum()
    }

    /// The tokens of each of the `named` models in their order, and of all the others together.
    pub fn parts(&self, named: &[String]) -> (Vec<u64>, u64) {
        let of = |name: &String| self.models.iter().find(|(model, _)| model == name).map_or(0, |(_, tokens)| *tokens);
        let parts: Vec<u64> = named.iter().map(of).collect();
        let rest = self.tokens() - parts.iter().sum::<u64>();
        (parts, rest)
    }
}

/// What was used in a period.
#[derive(Clone, Debug, PartialEq)]
pub struct Used {
    pub period: Period,
    /// The day it is on the core's clock.
    pub today: NaiveDate,
    pub lines: Vec<Line>,
    /// The models that have a colour of their own, the one that used most first.
    pub named: Vec<String>,
    pub grain: Grain,
    pub bars: Vec<Bar>,
    /// Nothing was ever used, not in another period either.
    pub never: bool,
}

impl Used {
    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|line| line.used.requests == 0)
    }

    /// Whether some models have no colour of their own.
    pub fn has_rest(&self) -> bool {
        by_model(&self.lines).len() > self.named.len()
    }

    /// Reads a period. `ask` puts a question to `usage/getUsageStats`.
    pub async fn read<E, A: Future<Output = Result<Value, E>>>(period: Period, ask: impl Fn(Value) -> A) -> Result<Used, E> {
        // What day it is, the core says: a week always ends today.
        let mut answer = ask(if period == Period::Today { Period::Week } else { period }.options(NaiveDate::default())).await?;
        let today = date(&answer["period"]["endDay"]).unwrap_or_else(|| Local::now().date_naive());
        if period == Period::Today {
            answer = ask(period.options(today)).await?;
        }
        let lines = Line::list(&answer);
        let days: BTreeMap<NaiveDate, bool> =
            answer["daily"].as_array().into_iter().flatten().filter_map(|row| Some((date(&row["day"])?, row["turns"].as_f64()? > 0.0))).collect();
        let is_used = |span: &Span| days.range(span.from..=span.to).any(|(_, used)| *used);
        let first = days.keys().next().copied().unwrap_or(today);
        let (grain, spans) = match period {
            Period::Today => (Grain::Hour, (0..24).map(|hour| Span { hour: Some(hour), ..Span::day(today) }).collect()),
            _ => Span::list(first, today),
        };
        // The core takes no question about what is still to come.
        let begun = answer["range"]["fromMs"].as_i64().zip(answer["range"]["toMs"].as_i64()).map_or(0, |(from, to)| begun(from, to, &Local));
        let mut bars = Vec::new();
        for span in spans {
            let asked = is_used(&span) && span.hour.is_none_or(|hour| hour < begun);
            let models = if asked { by_model(&Line::list(&ask(span.options()).await?)) } else { Vec::new() };
            bars.push(Bar { span, models });
        }
        let named = by_model(&lines).into_iter().take(NAMED).map(|(model, _)| model).collect();
        // With nothing in the period, somebody has never used it, or not lately.
        let never = lines.is_empty() && (period == Period::All || Line::list(&ask(Period::All.options(today)).await?).is_empty());
        Ok(Used { period, today, lines, named, grain, bars, never })
    }
}

fn date(value: &Value) -> Option<NaiveDate> {
    value.as_str()?.parse().ok()
}

/// How many hours of a day have begun at `to`, when the day began at `from`. On a day on which the clocks are changed these are not as many as have
/// gone by, so the clock is asked where it is the one by which the day began.
fn begun<Zone: TimeZone>(from: i64, to: i64, zone: &Zone) -> u32 {
    let at = |ms: i64| zone.timestamp_millis_opt(ms).single();
    let is_midnight = |at: &DateTime<Zone>| at.hour() == 0 && at.minute() == 0;
    let gone = u32::try_from((to - from) / HOUR).unwrap_or_default();
    at(from).filter(is_midnight).and_then(|_| at(to)).map_or(gone, |now| now.hour()).min(23) + 1
}

/// A column of the table of models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Model,
    Provider,
    Requests,
    Input,
    Output,
    Cache,
    Cost,
}

/// Which column the table is sorted by, and whether it stands the other way around: names go from A, numbers from the largest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    pub by: Column,
    pub turned: bool,
}

impl Default for Order {
    fn default() -> Self {
        Order { by: Column::Input, turned: false }
    }
}

impl Order {
    /// The heading of a column was pressed.
    pub fn press(self, by: Column) -> Order {
        Order { by, turned: self.by == by && !self.turned }
    }

    /// Puts the lines in this order. `named`: a model and its provider as a person reads them.
    pub fn sort(self, lines: Vec<Line>, named: impl Fn(&Line) -> (String, String)) -> Vec<Line> {
        let number = |line: &Line| match self.by {
            Column::Model | Column::Provider => (0, 0.0),
            Column::Requests => (0, line.used.requests as f64),
            Column::Input => (0, line.used.input() as f64),
            Column::Output => (0, line.used.output as f64),
            Column::Cache => (0, line.used.cached().unwrap_or(-1.0)),
            // What was paid stands together, and apart from what a plan covers.
            Column::Cost => match line.paid {
                Paid::Each if line.used.priced > 0 => (2, line.used.usd),
                Paid::Plan => (1, line.used.usd),
                Paid::Each | Paid::Nothing => (0, 0.0),
            },
        };
        let mut lines: Vec<_> = lines.into_iter().map(|line| (named(&line), line)).collect();
        lines.sort_by(|((model, provider), one), ((other_model, other_provider), other)| {
            let (a, b) = (number(one), number(other));
            let by = match self.by {
                Column::Model => model.to_lowercase().cmp(&other_model.to_lowercase()),
                Column::Provider => provider.to_lowercase().cmp(&other_provider.to_lowercase()),
                _ => b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)),
            };
            let by = if self.turned { by.reverse() } else { by };
            by.then(other.used.tokens().cmp(&one.used.tokens())).then(model.cmp(other_model))
        });
        lines.into_iter().map(|(_, line)| line).collect()
    }
}

/// Which of the colours each model has. One that has a colour keeps it in the next period, for as long as it is among the named ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Colors([Option<String>; NAMED]);

impl Colors {
    pub fn give(&mut self, named: &[String]) {
        self.0.iter_mut().filter(|held| held.as_ref().is_some_and(|model| !named.contains(model))).for_each(|held| *held = None);
        for model in named {
            if self.of(model).is_none()
                && let Some(free) = self.0.iter_mut().find(|held| held.is_none())
            {
                *free = Some(model.clone());
            }
        }
    }

    pub fn of(&self, model: &str) -> Option<usize> {
        self.0.iter().position(|held| held.as_deref() == Some(model))
    }
}

/// The marks of the scale up to `peak`: two to four round numbers, the last of which no bar goes past, and none goes far below.
pub fn marks(peak: u64) -> Vec<u64> {
    let peak = peak.max(2);
    let ten = 10_u64.pow(peak.ilog10().saturating_sub(1));
    // In tenths of `ten`, for one of them is two and a half.
    let steps = [10, 20, 25, 50, 100, 200, 250, 500].into_iter().map(|step| (step * ten).div_ceil(10));
    let fitting = steps.map(|step| (step, peak.div_ceil(step))).filter(|(_, count)| (2..=4).contains(count));
    let (step, count) = fitting.min_by_key(|(step, count)| (step * count, *count)).unwrap_or((peak, 1));
    (1..=count).map(|at| step * at).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::RefCell;

    use chrono::{FixedOffset, NaiveDate};
    use serde_json::{Value, json};

    use super::{Bar, Colors, Column, Grain, Line, Order, Paid, Period, Span, Use, Used, begun, marks};

    /// A model's row of an answer: how many requests, what they sent and got, their price where it is known.
    pub fn row(model: &str, requests: u64, [fresh, read, write, output]: [u64; 4], usd: Option<f64>) -> Value {
        json!({
            "model": model, "speedTier": "standard", "turns": requests, "input": fresh, "cacheRead": read, "cacheWrite": write, "output": output,
            "costUsd": usd.unwrap_or_default(), "costKnownTurns": if usd.is_some() { requests } else { 0 }, "unmeasuredTurns": 0,
        })
    }

    pub fn answer(providers: &[(&str, &str, Vec<Value>)]) -> Value {
        let providers: Vec<Value> = providers.iter().map(|(id, kind, models)| json!({ "provider": id, "providerKind": kind, "models": models })).collect();
        json!({ "providers": providers })
    }

    /// Two providers with a plan and a key, and one that nobody knows the prices of.
    pub fn mixed() -> Value {
        answer(&[
            ("anthropic-oauth", "oauth", vec![row("opus", 20, [100, 9_000, 400, 500], Some(12.5)), row("fable", 5, [0, 500, 0, 100], Some(1.0))]),
            ("openai", "api", vec![row("gpt", 10, [2_000, 1_000, 0, 300], Some(2.25)), row("opus", 1, [50, 0, 0, 50], Some(0.004))]),
            ("custom-1", "api", vec![row("own", 3, [700, 0, 0, 80], None)]),
        ])
    }

    #[test]
    fn requests_are_added_up_by_model_and_by_provider() {
        let lines = Line::list(&mixed());
        let sum = Use::sum(&lines);
        assert_eq!((sum.requests, sum.input(), sum.output, sum.tokens()), (39, 13_750, 1_030, 14_780));
        assert_eq!(sum.cached().map(f64::round), Some(76.0), "10,500 of the 13,750 that were sent");
        assert_eq!(super::by_model(&lines).first(), Some(&("opus".to_owned(), 10_100)), "at both providers");
        assert_eq!(lines.iter().map(|line| line.paid).collect::<Vec<_>>(), [Paid::Plan, Paid::Plan, Paid::Each, Paid::Each, Paid::Each]);
    }

    #[test]
    fn faster_answers_are_the_same_model() {
        let mut fast = row("opus", 2, [10, 0, 0, 5], Some(1.0));
        (fast["speedTier"], fast["fast"]) = (json!("fast"), json!(true));
        let lines = Line::list(&answer(&[("anthropic", "api", vec![row("opus", 3, [100, 0, 0, 50], Some(0.5)), fast])]));
        assert_eq!((lines.len(), lines[0].used.requests, lines[0].used.tokens(), lines[0].used.usd), (1, 5, 165, 1.5));
    }

    #[test]
    fn what_was_not_measured_is_no_zero_share() {
        let mut row = row("composer", 4, [0; 4], Some(0.0));
        (row["input"], row["cacheRead"], row["cacheWrite"], row["output"], row["unmeasuredTurns"]) =
            (Value::Null, Value::Null, Value::Null, json!(900), json!(4));
        let line = &Line::list(&answer(&[("cursor-oauth", "oauth", vec![row])]))[0];
        assert_eq!((line.used.cached(), line.used.tokens(), line.used.unmeasured), (None, 900, 4));
    }

    #[test]
    fn the_way_a_provider_is_paid_comes_from_the_core_before_its_name() {
        let paid = |provider, kind| Paid::of(provider, kind);
        assert_eq!([paid("anthropic-oauth", "oauth"), paid("x-api", "quota-api"), paid("acp-claude", "")], [Paid::Plan; 3]);
        assert_eq!([paid("anthropic", "api"), paid("some-oauth", "api"), paid("custom-1", "")], [Paid::Each; 3]);
        assert_eq!([paid("mixdog-local", "local"), paid("mixdog-local", "")], [Paid::Nothing; 2]);
    }

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    #[test]
    fn the_models_beyond_the_fourth_are_one_part() {
        let models = [("a", 50), ("e", 7), ("f", 3)].map(|(model, tokens)| (model.to_owned(), tokens)).to_vec();
        let bar = Bar { span: Span::day(day("2026-12-03")), models };
        assert_eq!(bar.parts(&["a", "b", "c", "d"].map(str::to_owned)), (vec![50, 0, 0, 0], 10));
        assert_eq!(bar.parts(&[]), (Vec::new(), 60));
    }

    #[test]
    fn a_time_too_long_for_days_has_weeks_and_then_months() {
        let list = |first, last| {
            let (grain, spans) = Span::list(day(first), day(last));
            (grain, spans.len(), spans[0], spans[spans.len() - 1])
        };
        let span = |from, to| Span { from: day(from), to: day(to), hour: None };
        assert_eq!(list("2026-11-27", "2026-12-26"), (Grain::Day, 30, Span::day(day("2026-11-27")), Span::day(day("2026-12-26"))));
        // From a Friday to a Saturday: the first and the last week are parts of one.
        assert_eq!(list("2026-11-06", "2026-12-26"), (Grain::Week, 8, span("2026-11-06", "2026-11-08"), span("2026-12-21", "2026-12-26")));
        assert_eq!(list("2026-01-31", "2026-12-26"), (Grain::Month, 12, span("2026-01-31", "2026-01-31"), span("2026-12-01", "2026-12-26")));
        assert_eq!(list("2020-05-01", "2026-12-26"), (Grain::Year, 7, span("2020-05-01", "2020-12-31"), span("2026-01-01", "2026-12-26")));
    }

    #[test]
    fn the_hours_that_have_begun_are_read_from_the_clock_of_the_day() {
        let zone = FixedOffset::east_opt(9 * 3_600).unwrap();
        let midnight = 1_798_210_800_000;
        let at = |minutes: i64| midnight + minutes * 60_000;
        assert_eq!([begun(midnight, at(0), &zone), begun(midnight, at(7 * 60 + 31), &zone), begun(midnight, at(24 * 60 - 1), &zone)], [1, 8, 24]);
        let elsewhere = FixedOffset::east_opt(3_600).unwrap();
        assert_eq!(begun(midnight, at(7 * 60 + 31), &elsewhere), 8, "a core in another zone: by the hours gone");
    }

    /// Answers as the core does for the days `used`, and keeps the questions.
    async fn read(period: Period, used: &[(&str, Value)], asked: &RefCell<Vec<Value>>) -> Used {
        let ask = |options: Value| {
            asked.borrow_mut().push(options.clone());
            let (from, to) = match options["view"].as_str() {
                Some("custom") => (options["startDay"].as_str().unwrap().to_owned(), options["endDay"].as_str().unwrap().to_owned()),
                Some("7d") => ("2026-12-20".to_owned(), "2026-12-26".to_owned()),
                Some("day") => ("2026-11-27".to_owned(), "2026-12-26".to_owned()),
                _ => (used.first().map_or("2026-12-27", |(day, _)| *day).to_owned(), "2026-12-26".to_owned()),
            };
            let within: Vec<_> = used.iter().filter(|(day, _)| (from.as_str()..=to.as_str()).contains(day)).collect();
            let providers: Vec<Value> = within.iter().flat_map(|(_, answer)| answer["providers"].as_array().unwrap().clone()).collect();
            let daily: Vec<Value> = Span::each(Grain::Day, day(&from), day(&to))
                .iter()
                .map(|span| span.from.to_string())
                .map(|day| json!({ "day": day, "turns": u8::from(within.iter().any(|(used, _)| **used == day)) }))
                .collect();
            let answer = json!({
                "period": { "endDay": to }, "providers": providers, "daily": daily, "range": { "fromMs": 1_798_210_800_000_i64, "toMs": 1_798_221_600_001_i64 },
            });
            async move { Ok::<_, ()>(answer) }
        };
        Used::read(period, ask).await.unwrap()
    }

    #[tokio::test]
    async fn a_day_without_use_has_its_place_and_costs_no_question() {
        let asked = RefCell::default();
        let used = [("2026-12-01", mixed()), ("2026-12-24", mixed())];
        let month = read(Period::Month, &used, &asked).await;
        assert_eq!((month.grain, month.bars.len(), month.never, month.is_empty()), (Grain::Day, 30, false, false));
        let with: Vec<_> = month.bars.iter().filter(|bar| bar.tokens() > 0).map(|bar| bar.span.from.to_string()).collect();
        assert_eq!(with, ["2026-12-01", "2026-12-24"]);
        assert_eq!(month.bars.iter().map(Bar::tokens).sum::<u64>(), Use::sum(&month.lines).tokens());
        assert_eq!(month.named, ["opus", "gpt", "own", "fable"], "the most first");
        assert!(!month.has_rest());
        assert_eq!(asked.borrow().len(), 3, "{asked:?}");
    }

    #[tokio::test]
    async fn today_is_asked_by_the_hour_as_far_as_it_has_gone() {
        let asked = RefCell::default();
        let today = read(Period::Today, &[("2026-12-26", mixed())], &asked).await;
        assert_eq!((today.grain, today.bars.len(), today.today), (Grain::Hour, 24, day("2026-12-26")));
        let asked = asked.into_inner();
        assert_eq!(asked[1], json!({ "view": "custom", "startDay": "2026-12-26", "endDay": "2026-12-26" }));
        assert_eq!(asked[2]["startTime"], "00:00");
        // Three hours have gone in the answer. Where this computer's clock has the same midnight it says so itself.
        assert_eq!((asked.len(), &asked[asked.len() - 1]["endTime"]), (6, &json!("03:59")));
        assert!(today.bars[4..].iter().all(|bar| bar.models.is_empty()));
    }

    #[tokio::test]
    async fn a_period_without_use_is_empty_and_only_who_never_used_anything_is_told_so() {
        let asked = RefCell::default();
        let none = read(Period::All, &[], &asked).await;
        assert!(none.is_empty() && none.never && none.named.is_empty());
        let week = read(Period::Week, &[("2026-12-01", mixed())], &asked).await;
        assert!(week.is_empty() && !week.never, "it was used before");
        assert!(read(Period::Today, &[], &asked).await.never);
        let views: Vec<_> = asked.borrow().iter().map(|options| options["view"].as_str().unwrap().to_owned()).collect();
        assert_eq!(views, ["all", "7d", "all", "7d", "custom", "all"], "nothing is asked for a bar");
    }

    #[test]
    fn a_heading_sorts_by_its_column_and_a_second_press_turns_it() {
        let sorted = |order: Order| {
            let lines = order.sort(Line::list(&mixed()), |line| (line.model.clone(), line.provider.clone()));
            lines.iter().map(|line| format!("{} {}", line.model, line.provider)).collect::<Vec<_>>()
        };
        let by_input = ["opus anthropic-oauth", "gpt openai", "own custom-1", "fable anthropic-oauth", "opus openai"];
        assert_eq!(sorted(Order::default()), by_input);
        let turned = Order::default().press(Column::Input);
        assert_eq!(sorted(turned).first().map(String::as_str), Some("opus openai"));
        assert_eq!(turned.press(Column::Cost), Order { by: Column::Cost, turned: false });
        let by_money = ["gpt openai", "opus openai", "opus anthropic-oauth", "fable anthropic-oauth", "own custom-1"];
        assert_eq!(sorted(Order { by: Column::Cost, turned: false }), by_money, "paid, then what a plan covers, then what nobody knows");
        assert_eq!(sorted(Order { by: Column::Model, turned: false })[..2], ["fable anthropic-oauth", "gpt openai"]);
        assert_eq!(sorted(Order { by: Column::Cache, turned: false })[0], "fable anthropic-oauth");
    }

    #[test]
    fn a_model_keeps_its_colour_while_it_has_one() {
        let named = |models: &[&str]| models.iter().map(|model| (*model).to_owned()).collect::<Vec<_>>();
        let mut colors = Colors::default();
        colors.give(&named(&["a", "b", "c"]));
        assert_eq!(["a", "b", "c", "d"].map(|model| colors.of(model)), [Some(0), Some(1), Some(2), None]);
        colors.give(&named(&["c", "d", "e", "a"]));
        assert_eq!(["a", "b", "c", "d", "e"].map(|model| colors.of(model)), [Some(0), None, Some(2), Some(1), Some(3)]);
    }

    #[test]
    fn the_scale_has_a_few_round_marks_and_ends_near_the_peak() {
        assert_eq!(marks(3_920_000), [2_000_000, 4_000_000]);
        assert_eq!(marks(4_430_000), [2_500_000, 5_000_000]);
        assert_eq!(marks(7_000_000), [2_500_000, 5_000_000, 7_500_000]);
        assert_eq!([marks(100), marks(0)], [[50, 100], [1, 2]]);
        for peak in [2, 3, 7, 17, 101, 999, 1_001, 6_000_001, 58_213_007, 10_000_000_001] {
            let marks = marks(peak);
            let top = marks[marks.len() - 1];
            assert!((2..=4).contains(&marks.len()) && top >= peak && (top <= 5 || top * 2 <= peak * 3), "{peak}: {marks:?}");
        }
    }
}
