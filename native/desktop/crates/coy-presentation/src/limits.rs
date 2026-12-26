//! What the providers report of an account's limits, credits and balance (`usage/getUsageDashboard`, and the `usage` section's
//! `dashboard`, which the core sends by itself), which part of it is about the model that a conversation runs on, and when the core is asked.
//! The desktop and the phone's app word it, each in its own catalogs, so what is said of a limit is decided here for both.

use std::time::Duration;

use serde_json::{Value, json};

use crate::models::{is_local, provider_label};

/// With so little left, in percent, a limit is nearly used up.
pub const NEARLY_USED_UP: i64 = 10;

/// For so long an answer is a new one.
pub const RECENT: Duration = Duration::from_secs(120);

/// The part of the section `usage` that the core sends the answer in.
pub const DASHBOARD: &str = "dashboard";

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// A limit of a month past the plan. What an account has in credits says it, and it is none that a request runs into by itself.
const MONTH_PAST_THE_PLAN: &str = "EXTRA";

/// A limit: the share that is used of what may be used until a time.
#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    /// As the provider names it: `5H`, `7D`, `weekly`. A limit for some models may carry them in it: `7D Fable`.
    pub label: String,
    /// The models it is for, as a person reads them; empty for all, or where the label says it.
    pub models: String,
    /// The models that it counts, by names in their ids, where the core tells them. None at all: it stops no request.
    pub counts: Option<Vec<String>>,
    /// Those that it leaves out.
    pub leaves_out: Vec<String>,
    /// Percent. `None`: the provider names the limit and not its use.
    pub used: Option<f64>,
    pub resets_at: Option<i64>,
}

/// What an account may spend past its limits.
#[derive(Clone, Debug, PartialEq)]
pub struct Credits {
    /// What the account holds; `None` when the provider does not say.
    pub left: Option<Holds>,
    /// How much of a month's limit is spent, and the limit. An account that holds nothing can have one, too.
    pub month: Option<(f64, f64)>,
    /// Of the amounts of money; dollars when nobody says otherwise.
    pub currency: Option<String>,
    /// Requests go on with them once a limit is reached.
    pub on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Holds {
    Unlimited,
    /// So many credits.
    Count(u64),
    Money(f64),
}

/// What is left beside the limits, in the order in which it is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Amount {
    /// What somebody has paid in, in dollars.
    Balance(f64),
    /// What a plan still has in dollars.
    Remaining(f64),
    Credits(Holds),
}

/// How long a limit runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span<'a> {
    /// In milliseconds.
    Time(u64),
    /// The provider's own word for it.
    Named(&'a str),
}

/// How the core is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// For what it has.
    Known,
    /// Every provider is asked anew, or this one.
    Anew(Option<String>),
}

impl Ask {
    /// The options of `usage/getUsageDashboard`.
    pub fn options(&self) -> Value {
        match self {
            Ask::Known => json!({ "refresh": false }),
            Ask::Anew(None) => json!({ "refresh": true }),
            Ask::Anew(Some(provider)) => json!({ "refresh": true, "refreshSetup": false, "refreshProviders": [provider] }),
        }
    }
}

/// Whether what was said `at` is a new answer still.
pub fn is_recent(at: i64, now: i64) -> bool {
    now - at < RECENT.as_millis() as i64
}

/// Whether the core is asked for somebody who looks: what it has `told` is old or nothing, and so is the last question.
pub fn is_due(told: Option<i64>, asked: Option<Duration>, now: i64) -> bool {
    told.is_none_or(|at| !is_recent(at, now)) && asked.is_none_or(|ago| ago >= RECENT)
}

/// Whether the person has signed in to the provider with an account that has a plan. Others are paid by use, or run on this computer.
pub fn has_plan(provider: &str) -> bool {
    provider.ends_with("-oauth") || provider.starts_with("acp-")
}

/// Whether there is anything to ask for. An endpoint of the person's own, and what runs on the computer, have no limits.
pub fn may_tell(provider: &str) -> bool {
    !provider.is_empty() && !provider.starts_with("custom-") && !is_local(provider)
}

/// An amount of money, in dollars when nobody says otherwise.
pub fn money(amount: f64, currency: Option<&str>) -> String {
    match currency {
        None | Some("USD") => format!("${amount:.2}"),
        Some(currency) => format!("{amount:.2} {currency}"),
    }
}

/// A count with a comma between the thousands.
pub fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let parts: Vec<&str> = digits.as_bytes().rchunks(3).rev().filter_map(|part| std::str::from_utf8(part).ok()).collect();
    parts.join(",")
}

impl Holds {
    /// It as a person reads it: a whole count, or money. `None` for what has no end.
    pub fn amount(self, currency: Option<&str>) -> Option<String> {
        match self {
            Holds::Unlimited => None,
            Holds::Count(count) => Some(grouped(count)),
            Holds::Money(amount) => Some(money(amount, currency)),
        }
    }
}

/// What one provider reports for the account in use.
#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    pub id: String,
    /// The provider's name.
    pub provider: String,
    pub limits: Vec<Limit>,
    /// What is left to spend, of a provider that is paid by use.
    pub remaining_usd: Option<f64>,
    pub credits: Option<Credits>,
    pub updated_at: Option<i64>,
}

/// What a person who works with one model can still use.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Left<'a> {
    /// Each limit that a request to the model counts for, and what is left of it, in percent as a person reads it.
    pub limits: Vec<(&'a Limit, i64)>,
    pub credits: Option<Holds>,
    pub currency: Option<&'a str>,
    pub balance: Option<f64>,
}

impl Left<'_> {
    pub fn is_empty(&self) -> bool {
        self.limits.is_empty() && self.credits.is_none() && self.balance.is_none()
    }

    /// What there is beside the limits at `provider`. What a plan still has in money is no balance that somebody has paid in.
    pub fn amounts(&self, provider: &str) -> Vec<Amount> {
        let balance = self.balance.map(if has_plan(provider) { Amount::Remaining } else { Amount::Balance });
        balance.into_iter().chain(self.credits.map(Amount::Credits)).collect()
    }

    /// The limits that are nearly used up.
    pub fn nearly_used_up(&self) -> impl Iterator<Item = (&Limit, i64)> {
        self.limits.iter().filter(|(_, left)| *left <= NEARLY_USED_UP).map(|(limit, left)| (*limit, *left))
    }
}

/// Epoch milliseconds: some providers give seconds.
pub fn moment(value: &Value) -> Option<i64> {
    let at = value.as_f64().filter(|at| *at > 0.0)?;
    Some(if at < 1e12 { at * 1000.0 } else { at } as i64)
}

/// Whether the model's id has `name` as a part of its own, as the core reads it (`accounts::policy::names_model`): `claude-fable-5` is a
/// Fable, and `fabled-1` is none.
pub(crate) fn is_named(model: &str, name: &str) -> bool {
    let between = |c: char| matches!(c, '-' | '_' | '/' | '.' | '@');
    let (model, name) = (model.to_lowercase(), name.trim().to_lowercase());
    !name.is_empty()
        && model.match_indices(&name).any(|(at, _)| {
            let (before, after) = (model[..at].chars().next_back(), model[at + name.len()..].chars().next());
            before.is_none_or(between) && after.is_none_or(between)
        })
}

impl Limit {
    fn read(value: &Value) -> Limit {
        let text = |key: &str| value[key].as_str().unwrap_or_default().trim().to_owned();
        let names = |key: &str| Some(value[key].as_array()?.iter().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>());
        Limit {
            label: text("label"),
            models: text("group"),
            counts: names("models"),
            leaves_out: names("except").unwrap_or_default(),
            used: value["usedPct"].as_f64(),
            resets_at: moment(&value["resetAt"]),
        }
    }

    /// How long it runs, in the provider's words, and the models that its label names behind that.
    pub fn parts(&self) -> (&str, &str) {
        self.label.split_once(' ').filter(|(span, _)| span.starts_with(|c: char| c.is_ascii_digit())).unwrap_or((&self.label, ""))
    }

    pub fn span(&self) -> Span<'_> {
        let (span, _) = self.parts();
        let label = span.to_ascii_lowercase();
        let count = |unit: char| label.strip_suffix(unit).and_then(|count| count.parse::<u64>().ok());
        let hours = match label.as_str() {
            "w" | "wk" | "week" | "weekly" => Some(7 * 24),
            _ => count('h').or_else(|| count('d').map(|days| days * 24)),
        };
        hours.map_or(Span::Named(span), |hours| Span::Time(hours * HOUR.unsigned_abs()))
    }

    /// The models it is for, in the provider's words; none for a limit for all of them.
    pub fn named(&self) -> impl Iterator<Item = &str> {
        [self.parts().1, &self.models].into_iter().filter(|part| !part.is_empty())
    }

    /// In how many milliseconds it starts anew: whole minutes, or whole hours from a day on. 0 when that is due.
    pub fn resets_in(&self, now: i64) -> Option<u64> {
        let left = (self.resets_at? - now).max(0);
        let step = if left >= DAY { HOUR } else { MINUTE };
        Some(((left + step - 1) / step * step).unsigned_abs())
    }

    /// Whether it is for some models, of which `model` is one; `None` for a limit for all. The core's names go before the label's, which are
    /// for a person.
    fn is_for(&self, model: &str) -> Option<bool> {
        let named_in = |names: &[String]| names.iter().any(|name| is_named(model, name));
        if self.counts.is_some() || !self.leaves_out.is_empty() {
            return Some(self.counts.as_deref().is_none_or(named_in) && !named_in(&self.leaves_out));
        }
        let (_, named) = self.parts();
        let names = if named.is_empty() { &self.models } else { named };
        (!names.is_empty()).then(|| names.split('/').any(|name| is_named(model, name)))
    }
}

impl Credits {
    /// Credits that are allowed are read even when the provider names none, so that they can be disallowed.
    fn read(row: &Value) -> Option<Credits> {
        let credits = &row["credits"];
        let on = row["useCredits"] == true;
        let left = match credits["balance"].as_f64() {
            _ if credits["unlimited"] == true => Some(Holds::Unlimited),
            Some(left) if credits["unit"] == "usd" => Some(Holds::Money(left)),
            left => left.map(|left| Holds::Count(left.max(0.0).round() as u64)),
        };
        let month = credits["spent"].as_f64().zip(credits["monthlyLimit"].as_f64());
        let currency = credits["currency"].as_str().map(str::to_owned);
        (on || credits.is_object()).then_some(Credits { left, month, currency, on })
    }

    /// What the account holds, where that matters to somebody who works: it holds something, or requests may go on with it.
    fn of_use(&self) -> Option<Holds> {
        self.left.filter(|left| self.on || !matches!(left, Holds::Count(0)) && !matches!(left, Holds::Money(left) if *left <= 0.0))
    }
}

impl Limits {
    /// A provider that the person has signed in to or given a key, when it reports anything.
    pub fn read(row: &Value) -> Option<Limits> {
        if row["authenticated"] != true {
            return None;
        }
        let limits: Vec<Limit> = row["windows"].as_array().into_iter().flatten().map(Limit::read).collect();
        let credits = Credits::read(row);
        // With credits, that is what they come to, and they say it.
        let remaining_usd = row["remainingUsd"].as_f64().filter(|_| credits.is_none());
        let reports = !limits.is_empty() || remaining_usd.is_some() || credits.is_some();
        let id = row["id"].as_str()?.to_owned();
        let provider = provider_label(&id, row);
        reports.then(|| Limits { id, provider, limits, remaining_usd, credits, updated_at: moment(&row["updatedAt"]) })
    }

    /// The providers of a dashboard that report something.
    pub fn list(dashboard: &Value) -> Vec<Limits> {
        dashboard["rows"].as_array().into_iter().flatten().filter_map(Limits::read).collect()
    }

    /// What is known after `dashboard` was told. The core answers a question with the one that it put together last, which may be hours old,
    /// while it goes on sending newer ones by itself. So what was measured after that one was put together stays.
    pub fn settle(known: &[Limits], dashboard: &Value) -> Vec<Limits> {
        let checked_at = moment(&dashboard["checkedAt"]);
        let mut settled = Limits::list(dashboard);
        for (at, newer) in known.iter().enumerate().filter(|(_, limits)| checked_at.is_some() && limits.updated_at > checked_at) {
            match settled.iter_mut().find(|limits| limits.id == newer.id) {
                Some(older) => *older = newer.clone(),
                None => settled.insert(at.min(settled.len()), newer.clone()),
            }
        }
        settled
    }

    /// The limits that a request to `model` counts for. A family's own week at Anthropic counts beside the ones for every model. Elsewhere
    /// a model that is named in limits draws on those alone: the core says of the others that they leave it out, and an older one says it by
    /// the labels only.
    fn binding(&self, model: &str) -> Vec<&Limit> {
        let known = self.limits.iter().filter(|limit| limit.label != MONTH_PAST_THE_PLAN);
        let binding: Vec<&Limit> = known.filter(|limit| limit.is_for(model) != Some(false)).collect();
        let of_its_own = |limit: &Limit| !limit.parts().1.is_empty();
        if self.id.starts_with("anthropic") || !binding.iter().any(|limit| of_its_own(limit)) {
            return binding;
        }
        binding.into_iter().filter(|limit| of_its_own(limit)).collect()
    }

    /// Whether a request to `model` would be refused now: one of its limits is used up and has not started anew, and no credits go on past it.
    pub fn is_spent(&self, model: &str, now: i64) -> bool {
        let pays = |credits: &Credits| {
            credits.on && credits.left.is_none_or(|left| !matches!(left, Holds::Count(0)) && !matches!(left, Holds::Money(left) if left <= 0.0))
        };
        let is_full = |limit: &&Limit| limit.used.is_some_and(|used| used >= 100.0) && limit.resets_at.is_some_and(|at| at > now);
        !self.credits.as_ref().is_some_and(pays) && self.binding(model).iter().any(is_full)
    }

    /// What is left for somebody who works with `model`.
    pub fn left(&self, model: &str) -> Left<'_> {
        let left = |used: f64| 100 - used.clamp(0.0, 100.0).round() as i64;
        Left {
            limits: self.binding(model).into_iter().filter_map(|limit| Some((limit, left(limit.used?)))).collect(),
            credits: self.credits.as_ref().and_then(Credits::of_use),
            currency: self.credits.as_ref().and_then(|credits| credits.currency.as_deref()),
            balance: self.remaining_usd,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::{Amount, Ask, Credits, DAY, Holds, Limit, Limits, MINUTE, RECENT, Span, grouped, has_plan, is_due, is_recent, may_tell, moment};

    fn row(fields: Value) -> Option<Limits> {
        let mut row =
            json!({ "id": "openai-oauth", "label": "OpenAI OAuth", "authenticated": true, "windows": [], "remainingUsd": null, "updatedAt": 1_790_000_000 });
        row.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        Limits::read(&row)
    }

    fn limit(label: &str, models: &str, resets_at: Option<i64>) -> Limit {
        Limit { label: label.into(), models: models.into(), counts: None, leaves_out: Vec::new(), used: None, resets_at }
    }

    #[test]
    fn a_limit_says_how_long_it_runs_and_for_which_models() {
        let hours = |hours: u64| Span::Time(hours * 3_600_000);
        let said = |label: &'static str, models: &'static str| {
            let limit: &'static Limit = Box::leak(Box::new(limit(label, models, None)));
            (limit.span(), limit.named().collect::<Vec<_>>())
        };
        assert_eq!(
            [said("5h", ""), said("weekly", "Opus"), said("7D Fable", "")],
            [(hours(5), vec![]), (hours(168), vec!["Opus"]), (hours(168), vec!["Fable"])]
        );
        assert_eq!([said("7D Claude code", ""), said("24H", "")], [(hours(168), vec!["Claude code"]), (hours(24), vec![])]);
        assert_eq!([said("MONTH", ""), said("GEMINI PRO", "")], [(Span::Named("MONTH"), vec![]), (Span::Named("GEMINI PRO"), vec![])]);
    }

    #[test]
    fn a_limit_starts_anew_in_whole_minutes_and_from_a_day_on_in_whole_hours() {
        let resets = |left: i64| limit("5H", "", Some(1_000 + left)).resets_in(1_000).unwrap() as i64;
        assert_eq!([resets(-1), resets(0), resets(1)], [0, 0, MINUTE], "a begun minute counts");
        assert_eq!([resets(10 * MINUTE - 5_000), resets(134 * MINUTE)], [10 * MINUTE, 134 * MINUTE]);
        assert_eq!([resets(DAY - MINUTE), resets(DAY), resets(DAY + MINUTE)], [DAY - MINUTE, DAY, DAY + 60 * MINUTE]);
        assert_eq!(limit("5H", "", None).resets_in(0), None);
    }

    #[test]
    fn an_amount_is_written_as_the_account_counts_it() {
        assert_eq!([Holds::Count(8_938).amount(None), Holds::Unlimited.amount(None)], [Some("8,938".into()), None]);
        assert_eq!([Holds::Money(12.5).amount(None), Holds::Money(2.5).amount(Some("EUR"))], [Some("$12.50".into()), Some("2.50 EUR".into())]);
        assert_eq!([0, 999, 1_000, 1_234_567].map(grouped), ["0", "999", "1,000", "1,234,567"]);
    }

    #[test]
    fn a_plan_has_something_remaining_and_a_key_a_balance() {
        let both = row(json!({ "remainingUsd": 4.0 })).unwrap();
        assert_eq!(both.left("m").amounts("cursor-oauth"), [Amount::Remaining(4.0)]);
        assert_eq!(both.left("m").amounts("deepseek"), [Amount::Balance(4.0)]);
        let credits = row(json!({ "remainingUsd": 12.5, "credits": { "unit": "usd", "balance": 12.5 } })).unwrap();
        assert_eq!(credits.left("m").amounts("anthropic-oauth"), [Amount::Credits(Holds::Money(12.5))], "said once");
        assert_eq!(["anthropic-oauth", "acp-antigravity", "anthropic", "mixdog-local"].map(has_plan), [true, true, false, false]);
        assert_eq!(["anthropic", "", "custom-scripted", "mixdog-local", "local"].map(may_tell), [true, false, false, false, false]);
    }

    #[test]
    fn whoever_looks_again_and_again_asks_once() {
        let (now, second) = (10 * MINUTE, Duration::from_secs(1));
        assert_eq!([is_recent(0, 119_999), is_recent(0, 120_000)], [true, false]);
        assert!(is_due(None, None, now) && is_due(Some(now - 3 * MINUTE), None, now) && is_due(Some(now - 3 * MINUTE), Some(RECENT), now));
        assert!(!is_due(Some(now - MINUTE), None, now), "the core has told of it by itself");
        assert!(!is_due(None, Some(second), now) && !is_due(Some(0), Some(second), now), "it has nothing newer");
    }

    /// The core looks for the providers again as well when all are asked, and for one it asks that one alone.
    #[test]
    fn a_provider_is_asked_anew_only_when_the_person_wants_it() {
        assert_eq!(Ask::Known.options(), json!({ "refresh": false }));
        assert_eq!(Ask::Anew(None).options(), json!({ "refresh": true }));
        assert_eq!(Ask::Anew(Some("p".into())).options(), json!({ "refresh": true, "refreshSetup": false, "refreshProviders": ["p"] }));
    }

    #[test]
    fn a_provider_that_reports_nothing_is_not_listed() {
        assert_eq!(row(json!({})), None);
        assert_eq!(row(json!({ "authenticated": false, "remainingUsd": 3.0 })), None);
        let paid = row(json!({ "remainingUsd": 3.0 })).unwrap();
        assert_eq!((paid.provider.as_str(), paid.remaining_usd, paid.updated_at), ("OpenAI OAuth", Some(3.0), Some(1_790_000_000_000)));
        assert_eq!(row(json!({ "credits": null, "useCredits": false })), None);
        let allowed = Credits { left: None, month: None, currency: None, on: true };
        assert_eq!(row(json!({ "credits": null, "useCredits": true })).unwrap().credits, Some(allowed.clone()));
        let kept = row(json!({ "credits": { "balance": 1 } })).unwrap();
        assert_eq!(kept.credits, Some(Credits { left: Some(Holds::Count(1)), on: false, ..allowed }), "not unless the person says so");
        let limited =
            row(json!({ "windows": [{ "label": "5h", "usedPct": 41.6, "resetAt": 1_790_000_000_000_i64 }, { "label": "weekly", "group": "Opus" }] })).unwrap();
        assert_eq!((limited.limits[0].used, limited.limits[0].resets_at), (Some(41.6), Some(1_790_000_000_000)));
        assert_eq!((limited.limits[1].used, limited.limits[1].resets_at), (None, None));
        assert_eq!(moment(&json!(0)), None);
    }

    #[test]
    fn what_an_account_holds_is_a_count_or_money_or_unknown() {
        let left = |credits: Value| row(json!({ "credits": credits, "useCredits": true })).unwrap().credits.unwrap().left;
        assert_eq!(left(json!({ "unit": "credits", "balance": 8937.64 })), Some(Holds::Count(8_938)));
        assert_eq!(left(json!({ "unit": "usd", "balance": 12.5, "monthlyLimit": 50 })), Some(Holds::Money(12.5)));
        assert_eq!(left(json!({ "unlimited": true })), Some(Holds::Unlimited));
        assert_eq!(left(json!({ "unit": "credits", "balance": null })), None);
    }

    /// The labels are those that the core gives (`usage_normalize`, `usage_antigravity`, `usage_cursor`).
    #[test]
    fn only_the_limits_that_a_request_counts_for_are_told() {
        let told = |id: &str, limits: &[(&str, &str)], model: &str| -> Vec<String> {
            let windows: Vec<Value> = limits.iter().map(|(label, group)| json!({ "label": label, "group": group, "usedPct": 10 })).collect();
            let limits = row(json!({ "id": id, "windows": windows })).unwrap();
            limits.left(model).limits.iter().map(|(limit, _)| format!("{} {}", limit.label, limit.models).trim().to_owned()).collect()
        };
        let anthropic = [("5H", ""), ("7D", ""), ("7D Opus", ""), ("7D Fable", ""), ("7D Mythos", ""), ("7D Claude code", ""), ("EXTRA", "")];
        assert_eq!(told("anthropic-oauth", &anthropic, "claude-fable-5-2"), ["5H", "7D", "7D Fable"]);
        assert_eq!(told("anthropic-oauth", &anthropic, "claude-mythos-5"), ["5H", "7D", "7D Mythos"]);
        assert_eq!(told("anthropic-oauth", &anthropic, "claude-haiku-5-5"), ["5H", "7D"], "a family without a limit of its own");
        let openai = [("5H", ""), ("7D", ""), ("5H GPT-6-Spark", ""), ("7D GPT-6-Spark", "")];
        assert_eq!(told("openai-oauth", &openai, "gpt-6.3-astra"), ["5H", "7D"]);
        assert_eq!(told("openai-oauth", &openai, "gpt-6-spark"), ["5H GPT-6-Spark", "7D GPT-6-Spark"], "counted apart from the plan's own");
        let antigravity = [("5H", "Gemini"), ("7D", "Gemini"), ("7D Argon", ""), ("5H Claude/GPT", ""), ("7D Claude/GPT", "")];
        assert_eq!(told("antigravity-oauth", &antigravity, "gemini-3.8-flash"), ["5H Gemini", "7D Gemini"]);
        assert_eq!(told("antigravity-oauth", &antigravity, "gemini-argon-1"), ["7D Argon"]);
        assert_eq!(told("antigravity-oauth", &antigravity, "claude-opus-5-5"), ["5H Claude/GPT", "7D Claude/GPT"]);
        assert_eq!(told("cursor-oauth", &[("Basic", ""), ("API", "")], "composer-2"), ["Basic", "API"], "a row does not say which of them");
        assert_eq!(told("grok-oauth", &[("W", "")], "grok-5"), ["W"]);
    }

    /// As `usage_cursor`, `usage_antigravity` and `usage_normalize` name them.
    #[test]
    fn the_models_that_the_core_names_go_before_the_label() {
        let told = |id: &str, windows: Value, model: &str| -> Vec<String> {
            row(json!({ "id": id, "windows": windows })).unwrap().left(model).limits.iter().map(|(limit, _)| limit.label.clone()).collect()
        };
        let pool = ["auto", "default", "composer", "grok"];
        let cursor = json!([{ "label": "Basic", "usedPct": 1, "models": pool }, { "label": "API", "usedPct": 1, "except": pool }]);
        assert_eq!(told("cursor-oauth", cursor.clone(), "composer-2"), ["Basic"]);
        assert_eq!(told("cursor-oauth", cursor, "claude-opus-5-5"), ["API"]);
        let gemini = json!([{ "label": "7D", "group": "Gemini", "usedPct": 1, "models": ["gemini"], "except": ["argon"] },
            { "label": "7D Argon", "usedPct": 1, "models": ["argon"] }]);
        assert_eq!(told("antigravity-oauth", gemini.clone(), "gemini-3.8-flash"), ["7D"]);
        assert_eq!(told("antigravity-oauth", gemini, "gemini-argon-1"), ["7D Argon"]);
        let openai =
            json!([{ "label": "5H", "usedPct": 1, "except": ["gpt-6-spark"] }, { "label": "5H GPT-6-Spark", "usedPct": 1, "models": ["gpt-6-spark"] }]);
        assert_eq!(told("openai-oauth", openai.clone(), "gpt-6-spark"), ["5H GPT-6-Spark"]);
        assert_eq!(told("openai-oauth", openai, "gpt-6.3-astra"), ["5H"]);
        let anthropic = json!([{ "label": "5H", "usedPct": 1 }, { "label": "7D Fable", "usedPct": 1 }, { "label": "7D Design", "usedPct": 1, "models": [] }]);
        assert_eq!(told("anthropic-oauth", anthropic, "claude-fable-5-2"), ["5H", "7D Fable"], "a surface's own week stops no request");
    }

    #[test]
    fn a_family_is_a_part_of_the_name_and_not_of_a_word() {
        let limit = |label: &str| Limit::read(&json!({ "label": label }));
        assert_eq!([limit("7D Fable").is_for("anthropic/claude-fable-5"), limit("7D Fable").is_for("fabled-1")], [Some(true), Some(false)]);
        assert_eq!([limit("7D").is_for("fabled-1"), limit("GEMINI PRO").is_for("fabled-1")], [None, None], "no time stands before it");
    }

    #[test]
    fn what_is_left_is_the_rest_of_what_the_page_calls_used() {
        let windows =
            json!([{ "label": "5H", "usedPct": 38.4 }, { "label": "7D", "usedPct": 89.4 }, { "label": "7D Fable", "usedPct": 140 }, { "label": "M" }]);
        let limits = row(json!({ "id": "anthropic-oauth", "windows": windows })).unwrap();
        let left = limits.left("claude-fable-5");
        assert_eq!(left.limits.iter().map(|(_, left)| *left).collect::<Vec<_>>(), [62, 11, 0], "a limit whose use is not known says nothing");
        assert_eq!(left.nearly_used_up().map(|(limit, left)| (limit.label.as_str(), left)).collect::<Vec<_>>(), [("7D Fable", 0)]);
        assert!(limits.left("claude-opus-5").nearly_used_up().next().is_none(), "another family's limit is not this model's");
    }

    #[test]
    fn a_model_whose_limit_is_used_up_is_spent_until_it_starts_anew() {
        let with = |more: Value| {
            let mut fields = json!({ "id": "anthropic-oauth", "windows": [{ "label": "5H", "usedPct": 40, "resetAt": 2e12 }, { "label": "7D Fable", "usedPct": 100, "resetAt": 2e12 }] });
            fields.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            row(fields).unwrap()
        };
        let (limits, before, after) = (with(json!({})), 1_900_000_000_000, 2_000_000_000_000);
        assert_eq!([limits.is_spent("claude-fable-5-2", before), limits.is_spent("claude-opus-5-6", before)], [true, false]);
        assert!(!limits.is_spent("claude-fable-5-2", after));
        let credits =
            |balance: Value, on: bool| with(json!({ "credits": { "unit": "usd", "balance": balance }, "useCredits": on })).is_spent("claude-fable-5-2", before);
        assert_eq!([credits(json!(3), true), credits(json!(null), true), credits(json!(0), true), credits(json!(3), false)], [false, false, true, true]);
    }

    #[test]
    fn credits_are_told_of_where_there_are_some_or_they_may_be_used() {
        let left = |credits: Value, on: bool| row(json!({ "credits": credits, "useCredits": on })).unwrap().left("m").credits;
        let nothing = json!({ "unit": "usd", "balance": 0, "monthlyLimit": 150, "spent": 0 });
        assert_eq!([left(nothing.clone(), false), left(nothing, true)], [None, Some(Holds::Money(0.0))]);
        assert_eq!(left(json!({ "unit": "credits", "balance": 12 }), false), Some(Holds::Count(12)));
        assert_eq!(left(json!({ "unit": "usd", "balance": null, "monthlyLimit": 150 }), true), None, "nobody says it, and a limit is no balance");
        assert!(row(json!({ "credits": { "unit": "credits", "balance": 0 } })).unwrap().left("m").is_empty());
    }

    #[test]
    fn a_key_has_a_balance_where_its_provider_tells_one() {
        let paid = row(json!({ "id": "deepseek", "remainingUsd": 12.5 })).unwrap();
        assert_eq!((paid.left("deepseek-v4").balance, paid.left("deepseek-v4").limits.len()), (Some(12.5), 0));
        assert_eq!(row(json!({ "id": "openai", "usedUsd": 3.0 })), None, "what was spent is not what is left");
    }

    #[test]
    fn an_answer_that_was_put_together_before_does_not_undo_what_was_told_since() {
        let row = |id: &str, used: i64, at: i64| json!({ "id": id, "authenticated": true, "windows": [{ "label": "5H", "usedPct": used }], "updatedAt": at });
        let dashboard = |at: i64, rows: Value| json!({ "checkedAt": at, "rows": rows });
        let used = |limits: &[Limits]| limits.iter().map(|limits| (limits.id.clone(), limits.limits[0].used.unwrap() as i64)).collect::<Vec<_>>();
        let hour = 3_600_000;
        let now = 1_790_000_000_000;
        let known = Limits::settle(&[], &dashboard(now, json!([row("a", 80, now), row("b", 5, now - 3 * hour)])));
        assert_eq!(used(&known), [("a".into(), 80), ("b".into(), 5)]);
        // It was offline when the core put this one together, and `a` had nothing to say.
        let older = Limits::settle(&known, &dashboard(now - hour, json!([row("b", 6, now - hour)])));
        assert_eq!(used(&older), [("a".into(), 80), ("b".into(), 6)]);
        let newer = Limits::settle(&known, &dashboard(now + hour, json!([row("b", 7, now + hour)])));
        assert_eq!(used(&newer), [("b".into(), 7)], "the person has signed out of `a`");
    }
}
