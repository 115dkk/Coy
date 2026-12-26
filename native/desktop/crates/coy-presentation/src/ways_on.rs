//! How a turn goes on that a used-up limit or a passing error has stopped. Here is read what stopped it, and decided which ways on are offered at
//! the end of a conversation; a screen has the words for them, and the core does each of them itself.
//!
//! Where a limit says when it starts anew, the core plans by itself to go on then (`quotaAutoResume`, on unless the person has switched it off). It
//! tells of the plan in the thread's `quotaResume` alone, and drops it when the person sends something else.

use std::sync::Arc;

use mixdog_app_server_client::Json;
use mixdog_protocol::{ItemMeta, ThreadSummary};

use crate::limits::{is_named, moment};
use crate::rows::{Failure, Remedy, Row};

/// The models of the provider that a limit is for, as the core tells it with the stop.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Reach {
    /// All that the account has, which is also what holds where nothing is said.
    Account,
    /// Those whose ids have one of these names in them, without the ones that have one of the others. No names at all stand for every model.
    Models {
        named: Vec<String>,
        but: Vec<String>,
    },
    /// A model has to be meant by each of them, or by one.
    Each(Vec<Reach>),
    One(Vec<Reach>),
}

impl Reach {
    fn read(scope: &Json) -> Option<Reach> {
        let names = |key: &str| scope[key].as_array().into_iter().flatten().filter_map(Json::as_str).filter(|name| !name.is_empty()).map(str::to_owned);
        let parts = || scope["scopes"].as_array()?.iter().map(Reach::read).collect::<Option<Vec<_>>>().filter(|parts| !parts.is_empty());
        match scope["kind"].as_str()? {
            "account" => Some(Reach::Account),
            "model" => Some(Reach::Models { named: names("models").collect(), but: names("except").collect() }),
            "all" => parts().map(Reach::Each),
            "any" => parts().map(Reach::One),
            _ => None,
        }
    }

    fn covers(&self, model: &str) -> bool {
        let has = |names: &[String]| names.iter().any(|name| is_named(model, name));
        match self {
            Reach::Account => true,
            Reach::Models { named, but } => (named.is_empty() || has(named)) && !has(but),
            Reach::Each(parts) => parts.iter().all(|part| part.covers(model)),
            Reach::One(parts) => parts.iter().any(|part| part.covers(model)),
        }
    }
}

/// A limit that is used up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spent {
    pub provider: String,
    /// When it starts anew (epoch ms), where the provider has said it.
    pub until: Option<i64>,
    /// The core has the stop on record as one of a limit. Without that it lets another model go on only as after any other error.
    pub on_record: bool,
    reach: Reach,
}

impl Spent {
    /// Whether a request to `model` at `provider` would run into it as well.
    pub fn stops(&self, provider: &str, model: &str) -> bool {
        self.provider == provider && self.reach.covers(model)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoppedBy {
    Limit(Spent),
    /// The provider was busy or out of reach. The same request may go through a moment later.
    PassingError,
}

/// A failed turn that can go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    /// The core's name for the turn (`turnKey`).
    pub turn: String,
    pub by: StoppedBy,
}

impl Stop {
    /// `kind` and `quota` are those of the turn's end; `passes`: the error is one that may pass. `None` for an end that nothing helps but another
    /// message, and for one that the core has no name for: ends that were stored long ago have none, or are out of the model's context.
    pub(crate) fn read(meta: &ItemMeta, checkpoint: Option<&str>, kind: &Json, quota: Option<&Json>, passes: bool) -> Option<Stop> {
        if meta.ext.get("archived").and_then(Json::as_bool) == Some(true) {
            return None;
        }
        let named = |kind: &str, id: Option<&str>| id.filter(|id| !id.is_empty()).map(|id| format!("{kind}:{id}"));
        let turn = named("attempt", meta.ext.get("attemptId").and_then(Json::as_str)).or_else(|| named("checkpoint", checkpoint))?;
        // A plan that does not have the model, or an account without credits, starts anew at no time.
        let is_limit = kind["kind"] == "quota_exhausted";
        let until = |at: &Json| moment(at).filter(|_| is_limit);
        let by = match quota.and_then(|quota| Some((quota, quota["provider"].as_str()?))) {
            Some((quota, provider)) => StoppedBy::Limit(Spent {
                provider: provider.to_owned(),
                until: until(&quota["resetAt"]).or_else(|| until(&kind["resetAt"])),
                on_record: true,
                reach: Reach::read(&quota["scope"]).unwrap_or(Reach::Account),
            }),
            None if is_limit => {
                StoppedBy::Limit(Spent { provider: meta.provider.clone()?, until: until(&kind["resetAt"]), on_record: false, reach: Reach::Account })
            }
            None if passes => StoppedBy::PassingError,
            None => return None,
        };
        Some(Stop { turn, by })
    }
}

/// The core's plan to go on by itself with a turn that a limit has stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// When it will look whether the limit has started anew (epoch ms). It moves on where that is not so yet.
    pub at: i64,
}

impl Plan {
    /// `None` where there is none.
    pub(crate) fn read(resume: &Json) -> Option<Plan> {
        Some(Plan { at: moment(&resume["resetAt"]).filter(|_| resume["state"] == "waiting")? })
    }

    /// As the row of a session in the list says it (`quotaResumeAt`). An older core tells it of open threads alone.
    pub fn of(summary: &ThreadSummary) -> Option<Plan> {
        // By its name on the wire, so that this reads a summary with and without it.
        Self::in_row(&serde_json::to_value(summary).ok()?)
    }

    fn in_row(row: &Json) -> Option<Plan> {
        moment(&row["quotaResumeAt"]).map(|at| Plan { at })
    }
}

/// One way on, as a button has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WayOn {
    /// In a model that the person picks.
    OtherModel,
    /// By itself, once the limit starts anew at this time.
    WhenReset(i64),
    /// Now, in the model that the session has: the limit is over, or is not this model's.
    Now,
    /// The same once more, after an error that may have passed.
    Again,
}

/// What decides beside the stop which ways there are.
#[derive(Debug, Clone, Copy, Default)]
pub struct Around<'a> {
    /// The provider and the model that the session goes on with.
    pub route: Option<(&'a str, &'a str)>,
    pub plan: Option<Plan>,
    /// There is a model to pick that is not used up.
    pub has_other: bool,
    /// Epoch ms.
    pub now: i64,
}

impl Stop {
    pub fn ways(&self, around: Around<'_>) -> Vec<WayOn> {
        let StoppedBy::Limit(spent) = &self.by else { return vec![WayOn::Again] };
        // The person has chosen another one already.
        if around.route.is_some_and(|(provider, model)| !spent.stops(provider, model)) {
            return vec![WayOn::Now];
        }
        let then = match spent.until {
            _ if around.plan.is_some() => None,
            Some(at) if at > around.now => Some(WayOn::WhenReset(at)),
            Some(_) => Some(WayOn::Now),
            None => None,
        };
        around.has_other.then_some(WayOn::OtherModel).into_iter().chain(then).collect()
    }
}

/// Why the core did not go on with a turn that the person wanted to go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Nothing goes on for it: the turn is not the last one any more, or something else is on its way.
    NothingWent,
    /// The turn has nothing that could be sent again by itself.
    CannotBePlanned,
    /// The conversation cannot go on in the model that was picked.
    Model,
}

impl Refused {
    /// From what the core `said` to the call for `way`. It has no code for any of these.
    pub fn read(way: WayOn, said: &str) -> Refused {
        match way {
            _ if said.starts_with("This turn cannot be resumed automatically") => Refused::CannotBePlanned,
            _ if said.starts_with("latest turn did not fail") => Refused::NothingWent,
            WayOn::OtherModel => Refused::Model,
            WayOn::WhenReset(_) | WayOn::Now | WayOn::Again => Refused::NothingWent,
        }
    }
}

/// What the core says of an error that may pass, without the code that it may have behind it. (The phone takes these sentences for its strings:
/// `scripts/phone/strings.mjs`.)
pub const PASSING: [&str; 6] = [
    "Provider is temporarily unavailable",
    "The provider is temporarily limiting requests",
    "Connection to the provider was lost",
    "Could not reach the provider",
    "The provider did not respond in time",
    "The provider is busy right now",
];

/// Said for any other, as a bare 500.
const UNAVAILABLE: &str = PASSING[0];
const LIMITING: &str = PASSING[1];

/// What a button for the same offers.
const ADVICE: [&str; 4] = [
    "Try again in a moment.",
    "Try again in a moment, or switch to another model.",
    "Check the connection, then try again.",
    "Review the details, then try again.",
];

impl Failure {
    /// As it is said where the ways on stand below it: without what they offer already, and without the codes that say nothing to a person.
    /// One that cannot go on is said as it is.
    pub fn over_ways(&self) -> Failure {
        match self.stop.as_deref().map(|stop| &stop.by) {
            Some(StoppedBy::Limit(_)) if self.remedy == Some(Remedy::Usage) => Failure { recovery: String::new(), ..self.clone() },
            Some(StoppedBy::PassingError) => self.over_another_try(),
            Some(StoppedBy::Limit(_)) | None => self.clone(),
        }
    }

    fn over_another_try(&self) -> Failure {
        // `(UND_ERR_SOCKET)`, which says nothing to a person.
        let bare = self.summary.trim_end_matches('.');
        // Of the refusals only one for too many requests passes.
        let bare = if bare == "The provider rejected this request" { LIMITING } else { bare };
        let known = [bare, bare.split_once(" (").map_or(bare, |(sentence, _)| sentence)].into_iter().find(|sentence| PASSING.contains(sentence));
        // How long the provider wants one to wait is the one that says more than the button.
        let recovery = if ADVICE.contains(&self.recovery.as_str()) { String::new() } else { self.recovery.clone() };
        match known {
            Some(sentence) => Failure { summary: format!("{sentence}."), recovery, ..self.clone() },
            None if self.recovery.is_empty() => {
                let details = Some(self.details.clone()).filter(|details| !details.is_empty()).unwrap_or_else(|| self.summary.clone());
                Failure { summary: format!("{UNAVAILABLE}."), details, ..self.clone() }
            }
            None => self.clone(),
        }
    }
}

/// The limits that turns of a conversation have run into and that have not started anew since.
pub fn still_spent(rows: &[Arc<Row>], now: i64) -> impl Iterator<Item = &Spent> {
    let stops = rows.iter().filter_map(|row| if let Row::TurnEnd { failure, .. } = row.as_ref() { failure.as_ref()?.stop.as_ref() } else { None });
    let limits = stops.filter_map(|stop| if let StoppedBy::Limit(spent) = &stop.by { Some(spent) } else { None });
    limits.filter(move |spent| spent.until.is_some_and(|until| until > now))
}

/// The stop that the conversation ends with, and the row that says it. As the core sees it, what the person sent since has begun another turn; a
/// notice or a change of the session has not.
pub fn last_stop(rows: &[Arc<Row>]) -> Option<(usize, &Stop)> {
    let (at, last) = rows.iter().enumerate().rev().find(|(_, row)| matches!(row.as_ref(), Row::TurnEnd { .. } | Row::UserMessage { .. }))?;
    match last.as_ref() {
        Row::TurnEnd { failure, .. } => Some((at, failure.as_ref()?.stop.as_deref()?)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const NOW: i64 = 1_798_239_816_861;
    const HOUR: i64 = 3_600_000;

    /// The end of a failed turn as the core stores it, with what is `more` to it.
    fn end(id: &str, more: Json) -> Arc<Row> {
        let mut item = json!({
            "type": "turnEnd", "id": id, "status": "failed", "elapsedMs": 145, "detail": "x",
            "meta": { "at": NOW, "provider": "anthropic-oauth", "modelId": "claude-opus-5-6", "ext": { "attemptId": format!("of-{id}") } },
        });
        for (key, value) in more.as_object().unwrap() {
            item[key] = value.clone();
        }
        Arc::new(Row::read(&item).unwrap())
    }

    fn row(item: Json) -> Arc<Row> {
        Arc::new(Row::read(&item).unwrap())
    }

    fn message() -> Arc<Row> {
        row(json!({ "type": "userMessage", "id": "m", "content": [], "displayText": "go on", "countsForPromptHistory": true }))
    }

    /// Anthropic's `anthropic-ratelimit-unified-*` and ChatGPT's `usage_limit_reached`, as the core keeps both.
    fn limit(reset_at: Json, scope: Json) -> Json {
        json!({
            "detail": "Provider usage limit reached.",
            "errorDetails": "Anthropic OAuth API 429 quota/rate limit retryAfter=14399s",
            "errorKind": { "kind": "quota_exhausted", "code": "rate_limit_error", "status": 429, "resetAt": reset_at, "providerName": "Anthropic OAuth" },
            "quota": { "provider": "anthropic-oauth", "model": "claude-opus-5-6", "resetAt": reset_at, "scope": scope },
        })
    }

    fn error(kind: &str, code: &str, status: u16, detail: &str) -> Json {
        json!({ "detail": detail, "errorDetails": detail, "errorKind": { "kind": kind, "code": code, "status": status, "retryAfterMs": null, "resetAt": null } })
    }

    fn at(route: (&'static str, &'static str), plan: Option<i64>) -> Around<'static> {
        Around { route: Some(route), plan: plan.map(|at| Plan { at }), has_other: true, now: NOW }
    }

    const OPUS: (&str, &str) = ("anthropic-oauth", "claude-opus-5-6");

    fn ways(rows: &[Arc<Row>], around: Around<'_>) -> Vec<WayOn> {
        last_stop(rows).map(|(_, stop)| stop.ways(around)).unwrap_or_default()
    }

    #[test]
    fn a_used_up_limit_offers_another_model_and_to_wait_for_it() {
        let reset = NOW + 4 * HOUR;
        let stopped = [message(), end("e", limit(json!(reset), json!({ "kind": "account" })))];
        assert_eq!(last_stop(&stopped).map(|(at, stop)| (at, stop.turn.as_str())), Some((1, "attempt:of-e")));
        assert_eq!(ways(&stopped, at(OPUS, None)), [WayOn::OtherModel, WayOn::WhenReset(reset)]);
        assert_eq!(ways(&stopped, at(OPUS, Some(reset))), [WayOn::OtherModel], "it waits already");
        assert_eq!(ways(&stopped, Around { has_other: false, ..at(OPUS, None) }), [WayOn::WhenReset(reset)]);
        assert_eq!(ways(&stopped, Around { now: reset, ..at(OPUS, None) }), [WayOn::OtherModel, WayOn::Now], "the limit is over");
        assert_eq!(ways(&stopped, at(("openai-oauth", "gpt-6.3-astra"), Some(reset))), [WayOn::Now], "the person has chosen another model by hand");
        let unknown = [end("e", limit(Json::Null, json!({ "kind": "account" })))];
        assert_eq!(ways(&unknown, at(OPUS, None)), [WayOn::OtherModel], "nobody knows when");
        assert_eq!(ways(&unknown, Around { has_other: false, ..at(OPUS, None) }), []);
    }

    #[test]
    fn a_limit_for_some_models_leaves_the_others_of_the_provider() {
        let stops = |scope: Json, model: &str| {
            let rows = [end("e", limit(json!(NOW + HOUR), scope))];
            let Some((_, Stop { by: StoppedBy::Limit(spent), .. })) = last_stop(&rows) else { panic!("a limit") };
            assert!(!spent.stops("anthropic", model), "a key has limits of its own");
            spent.stops("anthropic-oauth", model)
        };
        let opus = json!({ "kind": "model", "models": ["opus"] });
        assert_eq!([stops(opus.clone(), "claude-opus-5-6"), stops(opus.clone(), "claude-haiku-5-5")], [true, false]);
        let but = json!({ "kind": "model", "models": [], "except": ["haiku"] });
        assert_eq!([stops(but.clone(), "claude-opus-5-6"), stops(but.clone(), "claude-haiku-5-5")], [true, false]);
        let both = |kind: &str| json!({ "kind": kind, "scopes": [opus, but] });
        assert_eq!([stops(both("all"), "claude-fable-5-2"), stops(both("any"), "claude-fable-5-2")], [false, true]);
        for unsaid in [Json::Null, json!({ "kind": "account" }), json!({ "kind": "of a later core" }), json!({ "kind": "any", "scopes": [] })] {
            assert!(stops(unsaid, "claude-haiku-5-5"));
        }
        let switched = [end("e", limit(json!(NOW + HOUR), opus.clone()))];
        assert_eq!(ways(&switched, at(("anthropic-oauth", "claude-haiku-5-5"), None)), [WayOn::Now]);
    }

    /// ChatGPT may refuse without a time. Then the core knows the kind of the stop and nothing else of it.
    #[test]
    fn a_limit_that_the_core_has_no_record_of_is_one_all_the_same() {
        let mut bare = limit(Json::Null, Json::Null);
        bare["quota"] = Json::Null;
        let rows = [end("e", bare)];
        let Some((_, Stop { by: StoppedBy::Limit(spent), .. })) = last_stop(&rows) else { panic!("a limit") };
        assert_eq!((spent.provider.as_str(), spent.on_record, spent.until), ("anthropic-oauth", false, None));
        let known = [end("e", limit(json!(NOW + HOUR), Json::Null))];
        assert!(matches!(last_stop(&known), Some((_, Stop { by: StoppedBy::Limit(spent), .. })) if spent.on_record));
        // Neither ends by itself at the time that came with it.
        for kind in ["billing", "entitlement"] {
            let mut other = limit(json!(NOW + HOUR), Json::Null);
            other["errorKind"]["kind"] = json!(kind);
            assert_eq!(ways(&[end("e", other)], at(OPUS, None)), [WayOn::OtherModel], "{kind}");
        }
    }

    #[test]
    fn an_error_that_may_pass_is_tried_again_and_no_other() {
        let of = |more: Json| ways(&[message(), end("e", more)], at(OPUS, None));
        let passing = [
            error("transient", "api_error", 500, "Anthropic OAuth API 500"),
            error("transient", "und_err_socket", 0, "Connection to the provider was lost (UND_ERR_SOCKET)."),
            error("overloaded", "overloaded_error", 529, "Provider is busy at capacity."),
            error("rate_limited", "rate_limit_error", 429, "Anthropic OAuth API 429 request rejected retryAfter=37s"),
        ];
        assert_eq!(passing.map(of), [const { [WayOn::Again] }; 4]);
        let lasting = [
            error("auth", "authentication_error", 401, "Provider authentication failed."),
            error("policy", "cyber_policy", 400, "refused"),
            error("context_overflow", "", 400, "too long"),
            error("unknown", "", 0, "agent context overflow (anthropic/claude-opus-5-6, stage=send): latest turn cannot fit target context budget=500000"),
            error("billing", "insufficient_quota", 429, "You exceeded your current quota"),
            error("invalid_request", "model_not_found", 404, "The model does not exist"),
            json!({ "detail": "A hook stopped the turn." }),
            json!({ "status": "cancelled" }),
            json!({ "status": "done" }),
        ];
        for more in lasting {
            assert_eq!(of(more.clone()), [], "{more}");
        }
    }

    #[test]
    fn nothing_is_offered_on_a_turn_that_another_one_has_followed() {
        let limit = || end("old", limit(json!(NOW + HOUR), Json::Null));
        let done = row(json!({ "type": "turnEnd", "id": "new", "status": "done", "elapsedMs": 1, "meta": {} }));
        assert_eq!(ways(&[limit(), message()], at(OPUS, None)), [], "the next one has begun");
        assert_eq!(ways(&[limit(), done], at(OPUS, None)), [], "it went on, which shows no message of its own");
        let again = end("new", error("overloaded", "", 529, "busy"));
        assert_eq!(last_stop(&[limit(), again]).map(|(at, stop)| (at, stop.turn.clone())), Some((1, "attempt:of-new".into())));
        let switched = row(
            json!({ "type": "statusRow", "id": "s", "kind": "statusdone", "label": "x", "meta": { "modelId": "m", "ext": { "status": "model-switched" } } }),
        );
        assert_eq!(last_stop(&[limit(), switched]).map(|(at, _)| at), Some(0), "a change of the model is no turn");
        assert_eq!(ways(&[], at(OPUS, None)), []);
    }

    #[test]
    fn a_turn_without_a_name_or_out_of_the_context_cannot_go_on() {
        let with = |ext: Json, checkpoint: Json| {
            let mut more = limit(json!(NOW + HOUR), Json::Null);
            more["checkpointId"] = checkpoint;
            more["meta"] = json!({ "at": NOW, "provider": "p", "ext": ext });
            last_stop(&[end("e", more)]).map(|(_, stop)| stop.turn.clone())
        };
        assert_eq!(with(json!({}), json!("c1")).as_deref(), Some("checkpoint:c1"));
        assert_eq!(with(json!({ "attemptId": "a1" }), json!("c1")).as_deref(), Some("attempt:a1"));
        assert_eq!(with(json!({}), Json::Null), None);
        assert_eq!(with(json!({ "attemptId": "a1", "archived": true }), Json::Null), None);
    }

    #[test]
    fn a_plan_is_read_from_the_threads_state() {
        let plan = json!({ "state": "waiting", "turnKey": "attempt:a", "provider": "p", "model": "m", "resetAt": 1_798_254_215_000.5, "attempts": 0 });
        assert_eq!(Plan::read(&plan), Some(Plan { at: 1_798_254_215_000 }));
        assert_eq!(Plan::read(&Json::Null), None);
        let row = json!({ "id": "a", "quotaResumeAt": 1_798_254_215_000_i64 });
        assert_eq!([Plan::in_row(&row), Plan::in_row(&json!({ "id": "a" }))], [Some(Plan { at: 1_798_254_215_000 }), None], "in the list");
    }

    #[test]
    fn what_the_core_refuses_is_known_by_what_it_says_and_what_was_asked() {
        // As `thread_route_service.rs` and `route_service.rs` say it.
        let no_limit = "latest turn did not fail on exhausted provider quota";
        assert_eq!(Refused::read(WayOn::OtherModel, no_limit), Refused::NothingWent);
        assert_eq!(Refused::read(WayOn::WhenReset(1), &format!("{no_limit} with a known reset time")), Refused::NothingWent);
        let unsendable = "This turn cannot be resumed automatically. Send a new message to continue.";
        assert_eq!(Refused::read(WayOn::WhenReset(1), unsendable), Refused::CannotBePlanned);
        assert_eq!(Refused::read(WayOn::OtherModel, "fast mode is not available for p/m"), Refused::Model);
        assert_eq!([Refused::read(WayOn::Again, ""), Refused::read(WayOn::OtherModel, "")], [Refused::NothingWent, Refused::Model], "it says nothing");
    }

    #[test]
    fn what_a_button_offers_is_not_told_to_do_beside_it() {
        let over = |more: Json| {
            let end = end("e", more);
            let Row::TurnEnd { failure: Some(failure), .. } = end.as_ref() else { panic!("{end:?}") };
            let said = failure.over_ways();
            (said.summary, said.recovery, said.details)
        };
        let said = |summary: &str, recovery: &str, details: &str| (summary.to_owned(), recovery.to_owned(), details.to_owned());
        assert_eq!(over(limit(json!(NOW + HOUR), Json::Null)), said("You reached the provider usage limit.", "", ""));
        let lost = "Connection to the provider was lost (UND_ERR_SOCKET).";
        let (summary, recovery, _) = over(error("transient", "und_err_socket", 0, lost));
        assert_eq!((summary.as_str(), recovery.as_str()), ("Connection to the provider was lost.", ""));
        let broken = over(error("transient", "api_error", 500, "Anthropic OAuth API 500"));
        assert_eq!(broken, said("Provider is temporarily unavailable.", "", "Anthropic OAuth API 500"));
        assert_eq!(over(error("overloaded", "", 529, "Provider is busy at capacity.")).0, "The provider is busy right now.");
        let many = over(error("rate_limited", "rate_limit_error", 429, "Anthropic OAuth API 429 request rejected retryAfter=37s"));
        assert_eq!(many.0, "The provider is temporarily limiting requests.");
        // Nothing stands below this one, so what to do is said.
        assert_ne!(over(error("auth", "authentication_error", 401, "Provider authentication failed.")).1, "");
    }

    #[test]
    fn a_limit_of_an_earlier_turn_holds_until_it_starts_anew() {
        let limits = [
            end("a", limit(json!(NOW + HOUR), Json::Null)),
            message(),
            end("b", limit(json!(NOW - HOUR), Json::Null)),
            end("c", limit(Json::Null, Json::Null)),
        ];
        assert_eq!(still_spent(&limits, NOW).map(|spent| spent.until).collect::<Vec<_>>(), [Some(NOW + HOUR)]);
    }
}
