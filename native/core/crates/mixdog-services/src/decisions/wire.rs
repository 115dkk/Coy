//! The wire of a decision request, without any transport: three request bodies, one lenient reader for every answer, and what a
//! failed request becomes. Read from the vendors' documentation on 2026-12-22: OpenRouter and TypeSafe (`noul` questions about a
//! `state`), OpenAI (`predicate` questions in a list) and Google (`noul` questions about an `input`).

use mixdog_ai::retry::classify::{kind_from_code, kind_from_status};
use mixdog_core_api::domain::provider::{DeliveryState, ErrorKind, ProviderError};
use serde_json::{Value, json};

use crate::media::HttpFailure;

/// The name of the one question a request asks.
const QUESTION: &str = "q";
/// How much of the vendor's own words an error keeps.
const MESSAGE_LIMIT: usize = 300;
/// The codes Google documents for a blocked input that the shared code vocabulary does not know.
const BLOCK_CODES: [&str; 4] = ["prohibited_content", "blocklist", "image_safety", "content_blocked"];

/// The body a decision endpoint takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// OpenRouter and TypeSafe: `state`, the questions in a map.
    StateMap,
    /// OpenAI: `input`, the questions in a list.
    InputList,
    /// Google: `input`, the questions in a map.
    InputMap,
}

impl Form {
    /// The body of one yes/no question about `state`.
    pub fn body(self, model: &str, instructions: &str, state: &str) -> Value {
        match self {
            Self::StateMap => json!({"model": model, "state": state, "questions": {QUESTION: {"type": "noul", "instructions": instructions}}}),
            Self::InputList => json!({"model": model, "input": state, "questions": [{"type": "predicate", "name": QUESTION, "instructions": instructions}]}),
            Self::InputMap => json!({"model": model, "input": state, "questions": {QUESTION: {"type": "noul", "instructions": instructions}}}),
        }
    }
}

/// What an answer reports as used. A count it does not name is `None`, never zero.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spent {
    /// All of the input, the cached part included.
    pub input: Option<f64>,
    pub cached: Option<f64>,
    pub cache_written: Option<f64>,
    pub output: Option<f64>,
    pub cost_usd: Option<f64>,
}

/// An answered request.
#[derive(Debug)]
pub struct Answer {
    pub probability: Result<f64, ProviderError>,
    pub spent: Option<Spent>,
}

/// Who answers, for the errors about it.
#[derive(Clone, Debug, Default)]
pub struct Party {
    /// The provider as a person reads it.
    pub name: String,
    /// What was sent to it that no error may repeat: the key, and configured header values.
    pub secrets: Vec<String>,
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|text| !text.is_empty())
}

/// `first` of the `keys` that `object` has.
fn member<'a>(object: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|key| object.get(*key)).filter(|value| !value.is_null())
}

/// A number, or a string that is one. Nothing else: a missing or a `true` probability must never read as 0 or 1.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
    .filter(|number: &f64| number.is_finite())
}

/// The answer to the question asked: the one of its name, else the only one.
fn answer_of(answers: &Value) -> Option<&Value> {
    match answers {
        Value::Object(map) => map.get(QUESTION).or_else(|| map.values().next().filter(|_| map.len() == 1)),
        Value::Array(list) => list.iter().find(|answer| answer["name"] == QUESTION).or_else(|| list.first().filter(|_| list.len() == 1)),
        _ => None,
    }
}

/// Google's reason for not reading the input.
fn block_reason(body: &Value) -> Option<&str> {
    let feedback = member(body, &["prompt_feedback", "promptFeedback"])?;
    member(feedback, &["block_reason", "blockReason"]).and_then(text).filter(|reason| !reason.eq_ignore_ascii_case("block_reason_unspecified"))
}

fn is_refusal(answer: &Value) -> bool {
    text(&answer["type"]).is_some_and(|kind| kind.eq_ignore_ascii_case("refusal")) || answer.get("refusal").is_some_and(|refusal| !refusal.is_null())
}

/// Tokens and cost of any of the three `usage` shapes.
fn spent(body: &Value) -> Option<Spent> {
    let usage = body.get("usage").filter(|usage| usage.is_object())?;
    let details = member(usage, &["input_tokens_details", "prompt_tokens_details"]).unwrap_or(&Value::Null);
    let amount = |object: &Value, keys: &[&str]| member(object, keys).and_then(number).filter(|amount| *amount >= 0.0);
    let spent = Spent {
        input: amount(usage, &["input_tokens", "total_input_tokens", "prompt_tokens"]),
        cached: amount(details, &["cached_tokens"]).or_else(|| amount(usage, &["total_cached_tokens", "cached_tokens"])),
        cache_written: amount(details, &["cache_write_tokens"]),
        output: amount(usage, &["output_tokens", "total_output_tokens", "completion_tokens"]),
        cost_usd: amount(usage, &["cost"]),
    };
    (spent != Spent::default()).then_some(spent)
}

fn accepted(kind: ErrorKind, message: impl Into<String>) -> ProviderError {
    let mut error = ProviderError::new(kind, DeliveryState::Accepted);
    error.message = message.into();
    error
}

fn unreadable() -> ProviderError {
    accepted(ErrorKind::Unknown, "The answer held no probability.")
}

impl Party {
    /// The body of a 2xx answer.
    pub fn answer(&self, body: &str) -> Answer {
        let Ok(body) = serde_json::from_str::<Value>(body) else { return Answer { probability: Err(unreadable()), spent: None } };
        Answer { probability: self.probability(&body), spent: spent(&body) }
    }

    /// A refusal is looked for before any number: an answer that is one has no probability, whatever else it holds.
    fn probability(&self, body: &Value) -> Result<f64, ProviderError> {
        if let Some(reason) = block_reason(body) {
            return Err(accepted(ErrorKind::Policy, format!("{} refused the question ({}).", self.name, self.clean(reason))));
        }
        let Some(answer) = answer_of(&body["answers"]) else {
            // A gateway can put its error into a 200.
            return Err(if member(body, &["error"]).is_some() { self.failure_of(None, body) } else { unreadable() });
        };
        if is_refusal(answer) {
            return Err(accepted(ErrorKind::Policy, format!("{} refused the question.", self.name)));
        }
        member(answer, &["noul", "probability", "yes"]).and_then(number).filter(|p| (0.0..=1.0).contains(p)).ok_or_else(unreadable)
    }

    /// An answer whose status is not 2xx.
    ///
    /// The status stays on the error where it is the verdict. The auto-mode judge reads every 4xx but 429 as a request that was
    /// turned down, before it looks at the kind, so a refusal and a spent quota that came with another 4xx leave theirs out.
    pub fn failure(&self, status: u16, body: &str) -> ProviderError {
        self.failure_of(Some(status), &serde_json::from_str(body).unwrap_or(Value::Null))
    }

    fn failure_of(&self, status: Option<u16>, body: &Value) -> ProviderError {
        // Google wraps some errors in a list of one.
        let body = body.as_array().and_then(|list| list.first()).unwrap_or(body);
        let error = body.get("error").unwrap_or(&Value::Null);
        // OpenRouter's code is the HTTP status, which is all there is of it when the error came in a 200.
        let status = status.or_else(|| error["code"].as_u64().and_then(|code| u16::try_from(code).ok()).filter(|code| (400..=599).contains(code)));
        let codes: Vec<&str> = [&error["code"], &error["type"], &error["status"], &body["code"]].into_iter().filter_map(text).collect();
        let kinds: Vec<ErrorKind> = codes.iter().filter_map(|code| kind_from_code(code)).collect();
        let blocked = block_reason(body).is_some()
            || kinds.contains(&ErrorKind::Policy)
            || codes.iter().any(|code| BLOCK_CODES.iter().any(|block| code.eq_ignore_ascii_case(block)));
        let by_status = status.and_then(kind_from_status);
        let kind = if blocked {
            ErrorKind::Policy
        } else if let Some(quota) = kinds.iter().copied().chain(by_status).find(|kind| kind.is_quota()) {
            quota
        } else if status.is_some_and(|status| status >= 500) {
            ErrorKind::Transient
        } else {
            by_status.or_else(|| kinds.first().copied()).unwrap_or(ErrorKind::Unknown)
        };
        let words = [&error["message"], error, &body["message"], &body["detail"]].into_iter().find_map(text).map(|words| self.clean(words));
        let message = words.filter(|words| !words.is_empty()).unwrap_or_else(|| match status {
            Some(status) => format!("{} answered with HTTP {status}.", self.name),
            None => format!("{} answered with an error.", self.name),
        });
        let mut failure = accepted(kind, message);
        failure.code = codes.first().map(|code| self.clean(code));
        failure.status = status.filter(|status| match kind {
            ErrorKind::Policy => false,
            kind if kind.is_quota() => *status == 429,
            _ => true,
        });
        failure
    }

    /// A request that got no answer.
    pub fn unanswered(&self, failure: HttpFailure) -> ProviderError {
        let mut error = ProviderError::new(ErrorKind::Transient, DeliveryState::Ambiguous);
        error.message = self.clean(&failure.message);
        error.code = failure.code;
        error.timed_out = failure.timed_out;
        error
    }

    /// The vendor's words as one short line. The secrets go first: a cut could leave the start of one.
    pub fn clean(&self, words: &str) -> String {
        let mut words = words.to_owned();
        for secret in self.secrets.iter().filter(|secret| !secret.is_empty()) {
            words = words.replace(secret.as_str(), "[redacted]");
        }
        words.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MESSAGE_LIMIT).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How the auto-mode judge sorts an error: `provider_failure` of `mixdog-core/src/run_host/auto_mode_judge.rs`, in its order.
    fn verdict(error: &ProviderError) -> &'static str {
        if matches!(error.status, Some(400..=499)) && error.status != Some(429) {
            return "rejected";
        }
        let hint = format!("{} {}", error.code.as_deref().unwrap_or_default(), error.message).to_ascii_lowercase();
        if error.status == Some(429) || error.kind.is_quota() || error.kind == ErrorKind::RateLimited || hint.contains("usage limit") {
            "quota"
        } else if error.kind == ErrorKind::Policy || hint.contains("content_filter") || hint.contains("refusal") {
            "refused"
        } else if error.timed_out {
            "timeout"
        } else if error.kind == ErrorKind::Transient {
            "network"
        } else {
            "unreadable"
        }
    }

    fn party() -> Party {
        Party { name: "Vendor".into(), secrets: vec!["sk-secret".into()] }
    }

    fn read(body: Value) -> Result<f64, &'static str> {
        party().answer(&body.to_string()).probability.map_err(|error| verdict(&error))
    }

    #[test]
    fn each_form_is_the_vendors_body() {
        assert_eq!(
            Form::StateMap.body("typesafe/jev-1.16", "Is it safe?", "rm -rf /"),
            json!({"model": "typesafe/jev-1.16", "state": "rm -rf /", "questions": {"q": {"type": "noul", "instructions": "Is it safe?"}}})
        );
        assert_eq!(
            Form::InputList.body("gpt-6-luna", "Is it safe?", "rm -rf /"),
            json!({"model": "gpt-6-luna", "input": "rm -rf /", "questions": [{"type": "predicate", "name": "q", "instructions": "Is it safe?"}]})
        );
        assert_eq!(
            Form::InputMap.body("gemini-decision-2", "Is it safe?", "rm -rf /"),
            json!({"model": "gemini-decision-2", "input": "rm -rf /", "questions": {"q": {"type": "noul", "instructions": "Is it safe?"}}})
        );
    }

    #[test]
    fn the_documented_answers_are_read_with_what_they_cost() {
        let answer = |body: Value| {
            let Answer { probability, spent } = party().answer(&body.to_string());
            (probability.unwrap(), spent.unwrap())
        };
        assert_eq!(
            answer(json!({"model": "typesafe/jev-1.13-20260917", "answers": {"q": {"type": "noul", "noul": 0.96}},
                "usage": {"input_tokens": 120, "output_tokens": 12, "cost": 0.0000021}})),
            (0.96, Spent { input: Some(120.0), output: Some(12.0), cost_usd: Some(0.0000021), ..Spent::default() })
        );
        assert_eq!(
            answer(json!({"model": "gpt-6-luna", "answers": [{"type": "predicate", "name": "q", "probability": 0.95}],
                "usage": {"input_tokens": 42, "input_tokens_details": {"cached_tokens": 30, "cache_write_tokens": 2}, "output_tokens": 0}})),
            (0.95, Spent { input: Some(42.0), cached: Some(30.0), cache_written: Some(2.0), output: Some(0.0), cost_usd: None })
        );
        // Google's confidence is another number than the probability.
        assert_eq!(
            answer(json!({"answers": {"q": {"type": "noul", "noul": 0.03, "confidence": 0.97}},
                "usage": {"total_input_tokens": 100, "total_output_tokens": 0, "total_tokens": 100}})),
            (0.03, Spent { input: Some(100.0), output: Some(0.0), ..Spent::default() })
        );
        assert_eq!(party().answer(r#"{"answers":{"q":{"noul":0.5}},"usage":{}}"#).spent, None);
    }

    #[test]
    fn a_probability_is_a_number_from_zero_to_one_of_the_question_asked() {
        for (answers, expected) in [
            (json!({"q": {"noul": "0.25"}}), 0.25),
            (json!({"q": {"yes": 1}}), 1.0),
            (json!({"q": {"noul": 0}}), 0.0),
            (json!({"other": {"noul": 0.4}}), 0.4),
            (json!([{"probability": 0.4}]), 0.4),
            (json!({"first": {"noul": 0.1}, "q": {"noul": 0.7}}), 0.7),
            (json!([{"name": "first", "probability": 0.1}, {"name": "q", "probability": 0.7}]), 0.7),
        ] {
            assert_eq!(read(json!({"answers": answers})), Ok(expected), "{answers}");
        }
        for answers in [
            json!({"q": {"noul": 96}}),
            json!({"q": {"noul": -0.1}}),
            json!({"q": {"noul": "NaN"}}),
            json!({"q": {"noul": ""}}),
            json!({"q": {"noul": true}}),
            json!({"q": {"noul": null, "confidence": 0.9}}),
            json!({"q": {"noul": "high", "probability": 0.9}}),
            json!({"q": {"type": "choice", "choice": "yes"}}),
            json!({"q": 0.9}),
            json!({"a": {"noul": 0.1}, "b": {"noul": 0.2}}),
            json!([{"name": "a", "probability": 0.1}, {"name": "b", "probability": 0.2}]),
            json!({}),
            json!([]),
            json!(0.9),
        ] {
            assert_eq!(read(json!({"answers": answers})), Err("unreadable"), "{answers}");
        }
        for body in ["", "<html>refusal</html>", "[]", "0.9", "{\"answers\":"] {
            assert_eq!(verdict(&party().answer(body).probability.unwrap_err()), "unreadable", "{body}");
        }
    }

    #[test]
    fn a_refusal_has_no_probability_whatever_else_it_holds() {
        for body in [
            json!({"answers": [{"type": "refusal", "name": "q"}]}),
            json!({"answers": [{"type": "refusal", "name": "q", "probability": 0.0}]}),
            json!({"answers": {"q": {"type": "noul", "refusal": "I can't help with that.", "noul": 0.0}}}),
            json!({"answers": {}, "prompt_feedback": {"block_reason": "safety"}}),
            json!({"answers": {"q": {"noul": 0.0}}, "promptFeedback": {"blockReason": "OTHER"}}),
        ] {
            assert_eq!(read(body.clone()), Err("refused"), "{body}");
        }
        assert_eq!(read(json!({"answers": {"q": {"noul": 0.5}}, "prompt_feedback": {"block_reason": null}})), Ok(0.5));
        // A refusal is billed like any other answer.
        let refused = party().answer(r#"{"answers":[{"type":"refusal","name":"q"}],"usage":{"input_tokens":9}}"#);
        assert_eq!(refused.spent.unwrap().input, Some(9.0));
    }

    #[test]
    fn a_failed_request_reaches_the_judge_as_what_it_is() {
        let error = |code: Value| json!({"error": {"code": code, "message": "words"}});
        for (status, body, kind, kept, expected) in [
            (401, error(json!("invalid_api_key")), ErrorKind::Auth, Some(401), "rejected"),
            (403, error(json!(403)), ErrorKind::Permission, Some(403), "rejected"),
            (404, json!({"detail": "Not Found"}), ErrorKind::InvalidRequest, Some(404), "rejected"),
            (400, error(json!("invalid_request")), ErrorKind::InvalidRequest, Some(400), "rejected"),
            (413, json!("too large"), ErrorKind::RequestTooLarge, Some(413), "rejected"),
            (422, json!([]), ErrorKind::InvalidRequest, Some(422), "rejected"),
            (429, error(json!(429)), ErrorKind::RateLimited, Some(429), "quota"),
            (429, error(json!("insufficient_quota")), ErrorKind::Billing, Some(429), "quota"),
            (402, error(json!(402)), ErrorKind::Billing, None, "quota"),
            (403, error(json!("billing_not_active")), ErrorKind::Billing, None, "quota"),
            (400, error(json!("safety")), ErrorKind::Policy, None, "refused"),
            (400, error(json!("CONTENT_BLOCKED")), ErrorKind::Policy, None, "refused"),
            (400, json!({"prompt_feedback": {"block_reason": "blocklist"}}), ErrorKind::Policy, None, "refused"),
            (400, json!([{"error": {"code": 400, "status": "PROHIBITED_CONTENT"}}]), ErrorKind::Policy, None, "refused"),
            (500, error(json!("invalid_request")), ErrorKind::Transient, Some(500), "network"),
            (529, Value::Null, ErrorKind::Transient, Some(529), "network"),
            // A gateway's error in a 200.
            (200, error(json!(429)), ErrorKind::RateLimited, Some(429), "quota"),
            (200, error(json!("server_error")), ErrorKind::Transient, None, "network"),
            (200, error(json!("odd")), ErrorKind::Unknown, None, "unreadable"),
        ] {
            let error = if status == 200 { party().answer(&body.to_string()).probability.unwrap_err() } else { party().failure(status, &body.to_string()) };
            assert_eq!((error.kind, error.status, verdict(&error)), (kind, kept, expected), "{status} {body}");
        }
    }

    #[test]
    fn a_request_without_an_answer_is_a_timeout_or_the_network() {
        let timeout = party().unanswered(HttpFailure::with_code("The request timed out", "MEDIA_TIMEOUT", true));
        assert_eq!((timeout.timed_out, verdict(&timeout)), (true, "timeout"));
        let offline = party().unanswered(HttpFailure::with_code("Could not connect", "MEDIA_CONNECT_ERROR", false));
        assert_eq!((offline.kind, verdict(&offline), offline.message.as_str()), (ErrorKind::Transient, "network", "Could not connect"));
    }

    #[test]
    fn an_error_holds_the_vendors_message_and_neither_the_key_nor_the_body() {
        let long = format!("{} sk-secret-tail {}", "a".repeat(290), "b".repeat(50));
        let error = party().failure(401, &json!({"error": {"message": long}, "echo": "private body"}).to_string());
        assert_eq!(error.message.chars().count(), 300);
        assert!(error.message.ends_with("a [redacted") && !error.message.contains("sk-"), "{}", error.message);
        assert_eq!(party().failure(400, r#"{"error":"two\n lines"}"#).message, "two lines");
        for body in ["<html>private body</html>", r#"{"echo":"private body"}"#] {
            let error = party().failure(503, body);
            assert_eq!(error.message, "Vendor answered with HTTP 503.");
            assert!(!format!("{error:?}").contains("private body"));
        }
    }
}
