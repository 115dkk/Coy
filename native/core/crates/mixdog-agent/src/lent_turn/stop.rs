//! Which stops go to the picked model. The safeguards about a topic err on the side of stopping, and stop work that is meant well with the
//! rest. A stop about the request itself (harm, the model's own thinking, a text that is published) would be the same request for somebody
//! else, and stays.

use mixdog_core_api::domain::provider::ErrorKind;
use mixdog_core_api::domain::provider::ProviderError;
use mixdog_core_api::domain::provider::StopReason;

use crate::response::ModelResponse;

/// What a safeguard stopped, where another model may go on with it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Stop {
    /// What it took the request for (`cyber`), as the provider names it. `None`: it named nothing.
    pub topic: Option<String>,
}

/// Anthropic's categories about what the message asks for.
const ABOUT_THE_REQUEST: [&str; 2] = ["general_harms", "reasoning_extraction"];

/// The policies of OpenAI that name a topic, by the code of the error. Google names none: its reasons are about harm, a published text or the
/// language.
const TOPICS: [(&str, &str); 4] = [("cyber_policy", "cyber"), ("cyber_policy_violation", "cyber"), ("bio_policy", "bio"), ("bio_policy_violation", "bio")];

/// The word of a notice for a topic, which the clients have in their languages: `safeguard_cyber`.
pub fn reason(topic: &str) -> String {
    format!("safeguard_{topic}")
}

impl Stop {
    /// The stop of an answer that ended with a refusal. Without a category only a refusal of Claude's safeguards counts: a refusal of another
    /// provider's model is its own answer.
    pub fn of_answer(provider: &str, model: &str, response: &ModelResponse) -> Option<Self> {
        if response.stop != Some(StopReason::Refusal) {
            return None;
        }
        let topic = response.refusal_category();
        let goes_on = match &topic {
            Some(topic) => !ABOUT_THE_REQUEST.contains(&topic.as_str()),
            None => provider.starts_with("anthropic") || model.to_ascii_lowercase().contains("claude"),
        };
        goes_on.then_some(Self { topic })
    }

    /// The stop that came as an error.
    pub fn of_error(error: &ProviderError) -> Option<Self> {
        let code = error.code.as_deref()?.trim().to_ascii_lowercase();
        let (_, topic) = TOPICS.iter().find(|(own, _)| *own == code)?;
        Some(Self { topic: Some((*topic).to_owned()) })
    }

    /// Whether an error of the picked model is a stop as well. Services that speak OpenAI's chat protocol end the answer with a word for it, and
    /// the answer then fails as an incomplete one.
    pub fn is_one(error: &ProviderError) -> bool {
        error.kind == ErrorKind::Policy || error.code.as_deref() == Some("PROVIDER_INCOMPLETE") && error.message.ends_with("finish_reason=content_filter")
    }

    /// [`reason`] of the topic, where there is one.
    pub fn reason(&self) -> Option<String> {
        self.topic.as_deref().map(reason)
    }
}

#[cfg(test)]
mod tests {
    use mixdog_core_api::domain::provider::DeliveryState;
    use serde_json::json;

    use super::*;

    fn refused(category: Option<&str>) -> ModelResponse {
        let kept = category.map(|category| json!({ "refusalCategory": category }));
        ModelResponse { stop: Some(StopReason::Refusal), provider_metadata: kept, ..ModelResponse::default() }
    }

    #[test]
    fn a_stop_about_a_topic_goes_on_and_one_about_the_request_stays() {
        let goes = |provider: &str, model: &str, category| Stop::of_answer(provider, model, &refused(category)).map(|stop| stop.reason());
        for topic in ["cyber", "bio", "cryptanalysis", "frontier_llm", "one_that_came_later"] {
            assert_eq!(goes("anthropic", "claude-opus-5-1", Some(topic)), Some(Some(format!("safeguard_{topic}"))));
        }
        for request in ["general_harms", "reasoning_extraction"] {
            assert_eq!(goes("anthropic-oauth", "claude-opus-5-1", Some(request)), None, "{request}");
        }
        // Without a category: Claude's safeguard, by whatever provider, and not the refusal that another model wrote itself.
        assert_eq!(goes("anthropic-oauth", "claude-opus-5-1", None), Some(None));
        assert_eq!(goes("vertex-ai", "claude-opus-5@20260801", None), Some(None));
        assert_eq!(goes("openai", "gpt-5.5", None), None);
        let ended = ModelResponse { stop: Some(StopReason::EndTurn), ..refused(Some("cyber")) };
        assert_eq!(Stop::of_answer("anthropic", "claude-opus-5-1", &ended), None, "an answer that ended is no stop");
    }

    #[test]
    fn of_the_errors_only_a_policy_that_names_a_topic_goes_on() {
        let of = |code: Option<&str>| {
            let mut error = ProviderError::new(ErrorKind::Policy, DeliveryState::Accepted);
            error.code = code.map(Into::into);
            Stop::of_error(&error).and_then(|stop| stop.topic)
        };
        assert_eq!(of(Some("cyber_policy")).as_deref(), Some("cyber"));
        assert_eq!(of(Some(" Cyber_Policy_Violation ")).as_deref(), Some("cyber"));
        assert_eq!(of(Some("bio_policy")).as_deref(), Some("bio"));
        for other in [Some("content_filter"), Some("safety"), Some("recitation"), Some("invalid_prompt"), Some("misalignment_policy_violation"), None] {
            assert_eq!(of(other), None, "{other:?}");
        }
    }

    #[test]
    fn a_filter_that_cuts_the_picked_models_answer_is_a_stop_too() {
        let ended = |reason: &str| {
            let mut error = ProviderError::new(ErrorKind::Unknown, DeliveryState::Accepted);
            error.code = Some("PROVIDER_INCOMPLETE".into());
            error.message = format!("Local response incomplete: finish_reason={reason}");
            Stop::is_one(&error)
        };
        assert!(ended("content_filter") && !ended("length"));
        assert!(Stop::is_one(&ProviderError::new(ErrorKind::Policy, DeliveryState::Accepted)));
    }
}
