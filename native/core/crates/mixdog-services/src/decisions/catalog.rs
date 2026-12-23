//! Which models of a provider's list are decision models: read from what the list says about a row, by the rules of each vendor.
//! Pure but for [`Kept`], which holds a provider's answer for a while.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use mixdog_rt::time::Instant;
use serde_json::Value;

use super::DecisionModel;

/// How long a provider's list is good for.
const KEEP: Duration = Duration::from_secs(10 * 60);

/// The models OpenAI's list does not mark: its documentation names this one as the only model of the Decisions API
/// (<https://developers.openai.com/api/docs/guides/decisions>, read on 2026-12-22). It is a chat model too.
const OPENAI_DOCUMENTED: [(&str, &str); 1] = [("gpt-6-luna", "GPT-6 Luna")];

/// The words of an id that make a custom endpoint's row a decision model when the row says nothing about itself.
const TELLING_WORDS: [&str; 5] = ["jev", "decision", "decisions", "decider", "systemone"];

/// How a provider's list names its decision models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    OpenRouter,
    OpenAi,
    Gemini,
    /// TypeSafe serves nothing but decision models.
    Every,
    /// An endpoint of the person's, whose list may say anything.
    Custom,
}

fn text<'a>(row: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| row.get(*key)?.as_str().map(str::trim).filter(|text| !text.is_empty()))
}

/// The strings of the list at any of `pointers`.
fn strings<'a>(row: &'a Value, pointers: &[&str]) -> Vec<&'a str> {
    pointers.iter().filter_map(|pointer| row.pointer(pointer)?.as_array()).flatten().filter_map(Value::as_str).collect()
}

fn outputs(row: &Value) -> Vec<&str> {
    strings(row, &["/architecture/output_modalities", "/modalities/output"])
}

fn endpoints(row: &Value) -> Vec<&str> {
    strings(row, &["/endpoints", "/supported_endpoints"])
}

fn is_decision(word: &str) -> bool {
    word.eq_ignore_ascii_case("decision") || word.eq_ignore_ascii_case("decisions")
}

/// The row's window; some lists write 0 for an unknown one.
fn window(row: &Value) -> Option<u64> {
    let named = ["context_length", "context_window", "max_model_len", "inputTokenLimit"].iter().find_map(|key| row.get(*key)?.as_u64().filter(|n| *n > 0));
    named.or_else(|| row.pointer("/top_provider/context_length")?.as_u64().filter(|n| *n > 0))
}

/// A documented id, or a dated snapshot of one (`<id>-YYYY-MM-DD`), with its name.
fn openai_name(id: &str) -> Option<String> {
    OPENAI_DOCUMENTED.iter().find_map(|(documented, name)| {
        let rest = id.strip_prefix(documented)?;
        if rest.is_empty() {
            return Some((*name).to_owned());
        }
        let date = rest.strip_prefix('-')?;
        let dated = date.len() == 10 && date.bytes().enumerate().all(|(at, byte)| if matches!(at, 4 | 7) { byte == b'-' } else { byte.is_ascii_digit() });
        dated.then(|| format!("{name} ({date})"))
    })
}

/// What a custom endpoint's row says of itself, else the guess its id allows.
fn custom_row(row: &Value, id: &str) -> bool {
    let (outputs, endpoints) = (outputs(row), endpoints(row));
    // `model` is what the row is in every list, not what the model does.
    let kinds: Vec<&str> = [text(row, &["type"]), text(row, &["mode"])].into_iter().flatten().filter(|kind| !kind.eq_ignore_ascii_case("model")).collect();
    if outputs.iter().chain(&kinds).any(|word| is_decision(word)) || endpoints.iter().any(|path| path.ends_with("decisions") || path.ends_with("systemone")) {
        return true;
    }
    let says_nothing = outputs.is_empty() && endpoints.is_empty() && kinds.is_empty();
    says_nothing && id.split(|c: char| !c.is_alphanumeric()).any(|word| TELLING_WORDS.iter().any(|telling| word.eq_ignore_ascii_case(telling)))
}

/// The row as a decision model, when `rule` says it is one.
fn decision_model(rule: Rule, provider: &str, row: &Value) -> Option<DecisionModel> {
    let id = text(row, &["id", "name"])?;
    // Google's ids are resource names.
    let bare = |name| if rule == Rule::Gemini { str::strip_prefix(name, "models/").unwrap_or(name) } else { name };
    let id = bare(id);
    let mut name = text(row, &["display_name", "displayName", "name"]).map_or(id, bare).to_owned();
    let chats = |path: &&str| ["chat/completions", "/responses", "/messages"].iter().any(|chat| path.ends_with(chat));
    let mut also_chat = outputs(row).contains(&"text") || endpoints(row).iter().any(chats);
    let is_one = match rule {
        // A few models of that output are served at another address only (`cloudflare/clairic` at the extractions).
        Rule::OpenRouter => match endpoints(row).as_slice() {
            [] => outputs(row).contains(&"decisions"),
            endpoints => endpoints.iter().any(|path| path.ends_with("/decisions")),
        },
        Rule::OpenAi => {
            name = openai_name(id)?;
            also_chat = true;
            true
        }
        Rule::Gemini => {
            let methods = strings(row, &["/supportedGenerationMethods"]);
            also_chat = methods.contains(&"generateContent");
            methods.iter().any(|method| method.to_ascii_lowercase().contains("decision")) || (id.contains("-decision-") && !also_chat)
        }
        Rule::Every => true,
        Rule::Custom => custom_row(row, id),
    };
    is_one.then(|| DecisionModel { provider: provider.to_owned(), id: id.to_owned(), name, context_window: window(row), also_chat })
}

impl Rule {
    /// The decision models of a provider's list; `None` when `body` is no list of models.
    pub fn models(self, provider: &str, body: &str) -> Option<Vec<DecisionModel>> {
        let body: Value = serde_json::from_str(body).ok()?;
        let rows = body.as_array().or_else(|| ["data", "models"].iter().find_map(|key| body.get(*key)?.as_array()))?;
        let mut seen = HashSet::new();
        Some(rows.iter().filter_map(|row| decision_model(self, provider, row)).filter(|model| seen.insert(model.id.clone())).collect())
    }
}

/// OpenAI's documented models, for a key that may not read the model list but may still ask them.
pub fn openai_documented(provider: &str) -> Vec<DecisionModel> {
    let model = |(id, name): &(&str, &str)| DecisionModel {
        provider: provider.to_owned(),
        id: (*id).to_owned(),
        name: (*name).to_owned(),
        context_window: None,
        also_chat: true,
    };
    OPENAI_DOCUMENTED.iter().map(model).collect()
}

/// By provider, then by name as a person reads it.
pub fn sort(models: &mut [DecisionModel]) {
    models.sort_by_cached_key(|model| (model.provider.clone(), model.name.to_lowercase(), model.id.clone()));
}

/// A provider's answer.
struct Listed {
    /// A digest of the address and the credentials it was asked with.
    asked_with: String,
    at: Instant,
    models: Vec<DecisionModel>,
}

/// The last answer of each provider, good for [`KEEP`] and only for what it was asked with.
#[derive(Default)]
pub struct Kept(Mutex<HashMap<String, Listed>>);

impl Kept {
    pub fn get(&self, provider: &str, asked_with: &str) -> Option<Vec<DecisionModel>> {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.get(provider).filter(|listed| listed.asked_with == asked_with && listed.at.elapsed() < KEEP).map(|listed| listed.models.clone())
    }

    pub fn put(&self, provider: &str, asked_with: String, models: &[DecisionModel]) {
        let listed = Listed { asked_with, at: Instant::now(), models: models.to_vec() };
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(provider.to_owned(), listed);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn ids(rule: Rule, body: Value) -> Vec<String> {
        rule.models("p", &body.to_string()).unwrap().into_iter().map(|model| model.id).collect()
    }

    /// Rows of `GET /api/v1/models?output_modalities=decisions` of 2026-12-22, shortened.
    #[test]
    fn openrouters_rows_are_marked_by_their_output_or_their_endpoint() {
        let body = json!({"data": [
            {"id": "typesafe/jev-1.16", "name": "TypeSafe: Jev 1.16", "context_length": 262144,
                "architecture": {"modality": "text->decisions", "input_modalities": ["text"], "output_modalities": ["decisions"]},
                "endpoints": ["/api/v1/decisions"]},
            {"id": "~google/gemini-decision-latest", "name": "Google: Gemini Decision Latest", "context_length": 262144,
                "architecture": {"output_modalities": ["decisions"]}, "endpoints": ["/api/v1/decisions"]},
            {"id": "respan/span-01", "name": "Respan: Span-01", "context_length": 0,
                "architecture": {"output_modalities": ["decisions"]}, "endpoints": ["/api/v1/decisions"]},
            {"id": "acme/both", "name": "Acme: Both", "architecture": {"output_modalities": ["text"]},
                "endpoints": ["/api/v1/chat/completions", "/api/v1/decisions"]},
            {"id": "openai/gpt-6-luna", "name": "OpenAI: GPT-6 Luna", "architecture": {"output_modalities": ["text"]},
                "endpoints": ["/api/v1/chat/completions"]},
            {"id": "cloudflare/clairic", "name": "Cloudflare: Clairic", "architecture": {"output_modalities": ["decisions"]},
                "endpoints": ["/api/alpha/extractions"]},
            {"id": "acme/decision-writer", "name": "Acme: Decision Writer", "architecture": {"output_modalities": ["text"]}},
        ]});
        let models = Rule::OpenRouter.models("openrouter", &body.to_string()).unwrap();
        let model = |id: &str, name: &str, context_window, also_chat| DecisionModel {
            provider: "openrouter".into(),
            id: id.into(),
            name: name.into(),
            context_window,
            also_chat,
        };
        assert_eq!(
            models,
            [
                model("typesafe/jev-1.16", "TypeSafe: Jev 1.16", Some(262_144), false),
                model("~google/gemini-decision-latest", "Google: Gemini Decision Latest", Some(262_144), false),
                model("respan/span-01", "Respan: Span-01", None, false),
                model("acme/both", "Acme: Both", None, true),
            ]
        );
    }

    #[test]
    fn openais_documented_model_and_its_dated_snapshots_count() {
        let body = json!({"object": "list", "data": [
            {"id": "gpt-6-luna", "object": "model", "owned_by": "system"},
            {"id": "gpt-6-luna-2026-09-22", "object": "model"},
            {"id": "gpt-6-luna-pro", "object": "model"},
            {"id": "gpt-6-luna-2026-9-22", "object": "model"},
            {"id": "gpt-6-lunar", "object": "model"},
            {"id": "gpt-6", "object": "model"},
            {"id": "ft:gpt-6-luna:acme", "object": "model"},
        ]});
        let models = Rule::OpenAi.models("openai", &body.to_string()).unwrap();
        let named: Vec<(&str, &str)> = models.iter().map(|model| (model.id.as_str(), model.name.as_str())).collect();
        assert_eq!(named, [("gpt-6-luna", "GPT-6 Luna"), ("gpt-6-luna-2026-09-22", "GPT-6 Luna (2026-09-22)")]);
        assert!(models.iter().chain(&openai_documented("openai")).all(|model| model.also_chat));
        assert_eq!(openai_documented("openai")[0], models[0]);
    }

    #[test]
    fn geminis_rows_are_known_by_their_method_or_by_an_id_that_cannot_chat() {
        let body = json!({"models": [
            {"name": "models/gemini-decision-2", "displayName": "Gemini Decision 2", "inputTokenLimit": 262144,
                "supportedGenerationMethods": ["createDecision"]},
            {"name": "models/gemini-decision-1", "displayName": "Gemini Decision 1", "supportedGenerationMethods": []},
            {"name": "models/gemini-4-flash", "displayName": "Gemini 4 Flash", "supportedGenerationMethods": ["generateContent", "decisions"]},
            {"name": "models/gemini-decision-writer", "displayName": "Writer", "supportedGenerationMethods": ["generateContent"]},
            {"name": "models/gemini-4-pro", "displayName": "Gemini 4 Pro", "supportedGenerationMethods": ["generateContent", "countTokens"]},
        ]});
        let models = Rule::Gemini.models("gemini", &body.to_string()).unwrap();
        let read: Vec<_> = models.iter().map(|model| (model.id.as_str(), model.name.as_str(), model.context_window, model.also_chat)).collect();
        assert_eq!(
            read,
            [
                ("gemini-decision-2", "Gemini Decision 2", Some(262_144), false),
                ("gemini-decision-1", "Gemini Decision 1", None, false),
                ("gemini-4-flash", "Gemini 4 Flash", None, true),
            ]
        );
    }

    #[test]
    fn a_custom_row_counts_by_what_it_says_and_by_its_id_only_when_it_says_nothing() {
        for row in [
            json!({"id": "a", "architecture": {"output_modalities": ["decisions"]}}),
            json!({"id": "a", "modalities": {"output": ["decision"]}}),
            json!({"id": "a", "endpoints": ["/v1/decisions"]}),
            json!({"id": "a", "supported_endpoints": ["/typesafe/v1/systemone"]}),
            json!({"id": "a", "type": "decision"}),
            json!({"id": "a", "mode": "Decisions"}),
            json!({"id": "typesafe/jev-1.16", "object": "model"}),
            json!({"id": "JEV", "type": "model"}),
            json!({"id": "nemotron-3.5-decision-8b", "endpoints": []}),
            json!({"id": "guardian_1_decider"}),
        ] {
            assert_eq!(ids(Rule::Custom, json!({"data": [row]})).len(), 1, "{row}");
        }
        for row in [
            json!({"id": "jevons-7b"}),
            json!({"id": "indecision"}),
            json!({"id": "gpt-6-luna"}),
            json!({"id": "jev-writer", "type": "chat"}),
            json!({"id": "jev-writer", "architecture": {"output_modalities": ["text"]}}),
            json!({"id": "decision-writer", "supported_endpoints": ["/v1/chat/completions"]}),
            json!({"id": ""}),
            json!("jev"),
        ] {
            assert_eq!(ids(Rule::Custom, json!({"data": [row]})), [""; 0], "{row}");
        }
        assert_eq!(ids(Rule::Every, json!([{"id": "anything"}, {"id": "anything"}, {"id": "else"}])), ["anything", "else"]);
        for body in ["", "<html>", "{}", r#"{"data":"none"}"#] {
            assert!(Rule::Custom.models("p", body).is_none(), "{body}");
        }
    }

    #[test]
    fn the_list_is_in_the_order_of_provider_and_name() {
        let model = |provider: &str, name: &str| DecisionModel {
            provider: provider.into(),
            id: name.into(),
            name: name.into(),
            context_window: None,
            also_chat: false,
        };
        let mut models = [model("openrouter", "beta"), model("openrouter", "Alpha"), model("gemini", "Zeta")];
        sort(&mut models);
        assert_eq!(models.map(|model| model.name), ["Zeta", "Alpha", "beta"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_list_is_kept_for_ten_minutes_for_the_key_it_was_read_with() {
        let kept = Kept::default();
        let models = openai_documented("openai");
        kept.put("openai", "key one".into(), &models);
        assert_eq!(kept.get("openai", "key one"), Some(models));
        assert_eq!(kept.get("openai", "key two"), None);
        tokio::time::advance(KEEP).await;
        assert_eq!(kept.get("openai", "key one"), None);
    }
}
