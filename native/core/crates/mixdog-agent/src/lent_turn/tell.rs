//! What the person is told of a turn that another model finishes. Each notice has a code and its names for the clients that have words for it,
//! and a whole sentence for those that have none yet.

use mixdog_core_api::domain::provider::{ErrorKind, NoticePayload, ProviderError};

use super::Stop;
use super::stop::reason;

/// The picked model goes on. The same words as for a model that the provider picked.
pub const GOES_ON: &str = "safeguard-fallback";
/// The picked model is not there, or failed on the way: the turn ends.
pub const CANNOT: &str = "safeguard-fallback-unavailable";
/// The picked model was stopped as well: the turn ends.
pub const STOPPED_TOO: &str = "safeguard-fallback-stopped";

/// Whether a notice has said already why the turn ends without an answer.
pub fn says_the_end(code: &str) -> bool {
    matches!(code, CANNOT | STOPPED_TOO)
}

/// A line of the transcript.
#[derive(Clone, PartialEq, Debug)]
pub struct Told {
    pub message: String,
    pub notice: NoticePayload,
}

/// Why the picked model cannot go on: a word for the clients, and what is known beside it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Why {
    pub cause: &'static str,
    pub detail: Option<String>,
}

impl Why {
    pub fn new(cause: &'static str) -> Self {
        Self { cause, detail: None }
    }

    pub fn detail(mut self, detail: impl AsRef<str>) -> Self {
        self.detail = Some(mixdog_js::js_trim(detail.as_ref())).filter(|detail| !detail.is_empty()).map(str::to_owned);
        self
    }

    pub fn of(error: &ProviderError) -> Self {
        let cause = match error.kind {
            ErrorKind::QuotaExhausted => "quota_exhausted",
            ErrorKind::Entitlement => "entitlement",
            ErrorKind::Billing => "billing",
            ErrorKind::RateLimited => "rate_limited",
            ErrorKind::Auth => "auth",
            ErrorKind::Permission => "permission",
            ErrorKind::ContextOverflow | ErrorKind::RequestTooLarge => "context_overflow",
            ErrorKind::InvalidRequest => "invalid_request",
            ErrorKind::Policy => "policy",
            _ => "unavailable",
        };
        Self::new(cause).detail(&error.message)
    }

    fn words(&self) -> &'static str {
        match self.cause {
            "quota_exhausted" => "its usage limit is reached",
            "entitlement" => "it is not included in the plan",
            "billing" => "the account is out of credits",
            "rate_limited" => "it is rate-limited",
            "auth" => "the sign-in failed",
            "auth_required" => "it needs a sign-in",
            "permission" => "access was denied",
            "context_overflow" => "the conversation is too long for it",
            "invalid_request" => "it did not take the request",
            "not_in_a_turn" => "it runs in a program of its own, which cannot take over a turn",
            "policy" => "its provider's policy blocked it",
            _ => "it is not available",
        }
    }
}

/// ` (cyber)`, where the safeguard named a topic.
fn named(topic: Option<&str>) -> String {
    topic.map(|topic| format!(" ({topic})")).unwrap_or_default()
}

fn notice(code: &'static str, from: &str, to: &str, stop: &Stop) -> NoticePayload {
    let notice = NoticePayload::new(code).param("from", from).param("to", to);
    match stop.reason() {
        Some(reason) => notice.param("reason", reason),
        None => notice,
    }
}

pub fn goes_on(from: &str, to: &str, stop: &Stop) -> Told {
    let what = named(stop.topic.as_deref());
    Told { message: format!("{from} was stopped by its safeguards{what}, so {to} answers instead"), notice: notice(GOES_ON, from, to, stop) }
}

pub fn cannot(from: &str, to: &str, stop: &Stop, why: &Why) -> Told {
    let what = named(stop.topic.as_deref());
    let told = notice(CANNOT, from, to, stop).param("cause", why.cause);
    Told {
        message: format!("{from} was stopped by its safeguards{what}, and {to} cannot go on in its place: {}.", why.words()),
        notice: match &why.detail {
            Some(detail) => told.detail(detail.as_str()),
            None => told,
        },
    }
}

/// `second`: what the picked model's safeguard took the request for.
pub fn stopped_too(from: &str, to: &str, stop: &Stop, second: Option<&str>) -> Told {
    let (first, then) = (named(stop.topic.as_deref()), named(second));
    let told = notice(STOPPED_TOO, from, to, stop);
    Told {
        message: format!("{from} was stopped by its safeguards{first}, and {to}, which went on in its place, was stopped as well{then}."),
        notice: match second {
            Some(second) => told.param("cause", reason(second)),
            None => told,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_reasons_are_told_when_nobody_goes_on() {
        let cyber = Stop { topic: Some("cyber".into()) };
        let told = cannot("Opus", "GPT", &cyber, &Why::new("quota_exhausted").detail("  limit until 5pm "));
        assert_eq!(told.message, "Opus was stopped by its safeguards (cyber), and GPT cannot go on in its place: its usage limit is reached.");
        let names = |told: &Told| ["from", "to", "reason", "cause"].map(|name| told.notice.params.get(name).cloned().unwrap_or_default());
        assert_eq!((told.notice.code.as_str(), names(&told)), (CANNOT, ["Opus", "GPT", "safeguard_cyber", "quota_exhausted"].map(str::to_owned)));
        assert_eq!(told.notice.detail.as_deref(), Some("limit until 5pm"));
        let too = stopped_too("Opus", "GPT", &cyber, Some("bio"));
        assert_eq!(too.message, "Opus was stopped by its safeguards (cyber), and GPT, which went on in its place, was stopped as well (bio).");
        assert_eq!(names(&too), ["Opus", "GPT", "safeguard_cyber", "safeguard_bio"].map(str::to_owned));
        let nameless = stopped_too("Opus", "GPT", &Stop { topic: None }, None);
        assert!(!nameless.message.contains('(') && !nameless.notice.params.contains_key("reason") && !nameless.notice.params.contains_key("cause"));
        assert!(says_the_end(&too.notice.code) && says_the_end(&told.notice.code) && !says_the_end(GOES_ON));
    }
}
