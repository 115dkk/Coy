//! The one implementation of [`Decisions`]: one POST per question to the provider named, over the daemon's routed clients, with
//! the registry's key store and one usage row per answer.
//!
//! No retry, no other key and no fallback: a question the first judge cannot answer goes to the second one, which is faster and
//! safer than asking again. Dropping the future of [`Decisions::ask`] drops the request with it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use futures::future::join_all;
use mixdog_ai::providers::compat::CompatProfile;
use mixdog_ai::providers::custom::config::normalize;
use mixdog_ai::providers::google::codec::GEMINI_ORIGIN;
use mixdog_ai::registry::accounting::{Facts, RecordArgs, UsagePricing, UsageSink, make_usage_record};
use mixdog_ai::registry::keys::{ApiKeyStore, KeyConfig};
use mixdog_ai::registry::providers::CUSTOM_KEY_IDS;
use mixdog_ai::service::admin_route::provider_switched_off;
use mixdog_ai::service::error_text::provider_display_name;
use mixdog_core_api::domain::provider::{DeliveryState, ErrorKind, ProviderError};
use mixdog_rt::TaskClass;
use mixdog_rt::time::Instant;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use super::catalog::{self, Kept, Rule};
use super::wire::{Form, Party, Spent};
use super::{DecisionModel, DecisionModels, Decisions, FailedListing, Question};
use crate::media::adapter_http::JsonPost;

/// The usage rows' source, the one the judge's chat requests have.
const SOURCE_TYPE: &str = "auto-mode-judge";
/// The code of the errors that say a provider is not set up here: switched off, unknown, or without a key.
pub const NOT_CONFIGURED: &str = "decision_provider_not_configured";

const OPENAI_BASE: &str = "https://api.openai.com/v1";
/// The port wants a limit. A question has none of its own: who asked it stops waiting long before this and drops it.
const NO_LIMIT: Duration = Duration::from_secs(24 * 60 * 60);
const LIST_LIMIT: Duration = Duration::from_secs(15);

/// The agent section of the configuration, read at each call.
pub type AgentConfig = Arc<dyn Fn() -> Map<String, Value> + Send + Sync>;

/// What the client works with.
pub struct DecisionParts {
    pub http: Arc<dyn JsonPost>,
    /// The registry's own key store.
    pub keys: ApiKeyStore,
    pub config: AgentConfig,
    pub sink: Arc<dyn UsageSink>,
    pub pricing: Arc<dyn UsagePricing>,
    pub now_ms: Arc<dyn Fn() -> i64 + Send + Sync>,
    pub new_id: Arc<dyn Fn() -> String + Send + Sync>,
}

/// Where a question goes under the provider's base URL, and as what.
type Route = (&'static str, Form);

/// What a custom endpoint may speak, the most common first.
const GUESSES: [Route; 3] = [("decisions", Form::InputList), ("decisions", Form::StateMap), ("systemone", Form::StateMap)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Vendor {
    OpenRouter,
    TypeSafe,
    OpenAi,
    Gemini,
    /// A custom endpoint of no known host.
    Unknown,
}

impl Vendor {
    /// The vendor whose own API a custom endpoint names.
    fn of_host(base: &str) -> Self {
        match reqwest::Url::parse(base).ok().as_ref().and_then(|url| url.host_str()) {
            Some("api.typesafe.ai") => Self::TypeSafe,
            Some("openrouter.ai") => Self::OpenRouter,
            _ => Self::Unknown,
        }
    }

    /// `None`: it has to be found out.
    fn route(self) -> Option<Route> {
        match self {
            Self::OpenRouter => Some(("decisions", Form::StateMap)),
            Self::TypeSafe => Some(("systemone", Form::StateMap)),
            Self::OpenAi => Some(("decisions", Form::InputList)),
            Self::Gemini => Some(("decisions", Form::InputMap)),
            Self::Unknown => None,
        }
    }

    fn listing(self) -> (&'static str, Rule) {
        match self {
            // The plain list leaves the decision models out.
            Self::OpenRouter => ("models?output_modalities=decisions", Rule::OpenRouter),
            Self::TypeSafe => ("models", Rule::Every),
            Self::OpenAi => ("models", Rule::OpenAi),
            Self::Gemini => ("models?pageSize=1000", Rule::Gemini),
            Self::Unknown => ("models", Rule::Custom),
        }
    }
}

/// A provider that can be asked now.
struct Connection {
    vendor: Vendor,
    /// Without a slash at its end.
    base: String,
    headers: Vec<(String, String)>,
    party: Party,
}

fn set(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    headers.retain(|(held, _)| !held.eq_ignore_ascii_case(name));
    headers.push((name.to_owned(), value.to_owned()));
}

/// The string members of the object at `key`.
fn pairs<'a>(entry: &'a Value, key: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    entry.get(key).and_then(Value::as_object).into_iter().flatten().filter_map(|(name, value)| Some((name.as_str(), value.as_str()?)))
}

/// An error about the setup. The status makes the judge read it as a request that was turned down, with these words.
fn not_configured(status: u16, message: String) -> ProviderError {
    let mut error = ProviderError::new(if status == 401 { ErrorKind::Auth } else { ErrorKind::InvalidRequest }, DeliveryState::NotSent);
    error.status = Some(status);
    error.code = Some(NOT_CONFIGURED.to_owned());
    error.message = message;
    error
}

impl Connection {
    fn new(vendor: Vendor, base: &str, name: String) -> Self {
        Self { vendor, base: base.trim_end_matches('/').to_owned(), headers: Vec::new(), party: Party { name, secrets: Vec::new() } }
    }

    /// A header the person configured. Its value may be a credential, so no error repeats it; a short one is none, and would
    /// only take words out of a message.
    fn configured(&mut self, name: &str, value: &str) {
        if value.len() >= 8 {
            self.party.secrets.push(value.to_owned());
        }
        set(&mut self.headers, name, value);
    }

    fn key(&mut self, name: &str, prefix: &str, key: String) {
        set(&mut self.headers, name, &format!("{prefix}{key}"));
        self.party.secrets.push(key);
    }

    /// What tells one key and address of a provider from another, without holding the key.
    fn digest(&self) -> String {
        let mut digest = Sha256::new();
        for part in std::iter::once(self.base.as_str()).chain(self.headers.iter().flat_map(|(name, value)| [name.as_str(), value.as_str()])) {
            digest.update((part.len() as u64).to_be_bytes());
            digest.update(part.as_bytes());
        }
        digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// The decision models of the connected providers, asked over HTTP.
pub struct DecisionClient {
    parts: DecisionParts,
    /// The form a custom endpoint answered to, by its base URL.
    found: Mutex<HashMap<String, Route>>,
    kept: Kept,
}

impl DecisionClient {
    /// Contacts nobody: the first request is the first question, or the Settings page's list.
    pub fn new(parts: DecisionParts) -> Self {
        Self { parts, found: Mutex::default(), kept: Kept::default() }
    }

    /// The provider with its address and credentials, as its chat adapter would send with them (`registry/builder.rs`): OpenRouter
    /// and the custom endpoints follow their configured base URL, OpenAI and Google have one address.
    async fn connect(&self, config: &Map<String, Value>, provider: &str, model: Option<&str>) -> Result<Connection, ProviderError> {
        let entry = config.get("providers").and_then(|providers| providers.get(provider)).unwrap_or(&Value::Null);
        let custom = entry["type"] == "custom";
        let name = if custom { entry["name"].as_str().unwrap_or(provider).to_owned() } else { provider_display_name(provider) };
        if provider_switched_off(config, provider) {
            return Err(not_configured(403, format!("{name} is switched off in the settings.")));
        }
        if custom {
            return self.connect_custom(provider, entry, model, name).await;
        }
        let mut connection = match provider {
            "openrouter" => {
                let profile = CompatProfile::openrouter();
                let base = entry["baseURL"].as_str().map(str::trim).filter(|base| !base.is_empty()).unwrap_or(profile.base_url);
                let mut connection = Connection::new(Vendor::OpenRouter, base, name);
                profile.headers.iter().for_each(|(name, value)| set(&mut connection.headers, name, value));
                pairs(entry, "extraHeaders").for_each(|(name, value)| connection.configured(name, value));
                connection
            }
            "openai" => Connection::new(Vendor::OpenAi, OPENAI_BASE, name),
            "gemini" => Connection::new(Vendor::Gemini, &format!("{GEMINI_ORIGIN}/v1beta"), name),
            _ => return Err(not_configured(404, format!("{name} has no decision models Coy can ask."))),
        };
        let key = self.read_key(provider, entry, &connection.party.name).await?;
        if key.is_empty() {
            return Err(not_configured(401, format!("No API key is configured for {}.", connection.party.name)));
        }
        match connection.vendor {
            Vendor::Gemini => connection.key("x-goog-api-key", "", key),
            _ => connection.key("Authorization", "Bearer ", key),
        }
        Ok(connection)
    }

    /// A custom endpoint, by the reader its chat adapter is built from.
    async fn connect_custom(&self, provider: &str, entry: &Value, model: Option<&str>, name: String) -> Result<Connection, ProviderError> {
        let mut entry = entry.clone();
        if let Some(object) = entry.as_object_mut() {
            object.shift_remove(CUSTOM_KEY_IDS);
        }
        let normalized = normalize(&entry).map_err(|why| not_configured(400, format!("{name}: {}", why.strip_prefix("[custom-provider] ").unwrap_or(&why))))?;
        if normalized["protocol"] == "anthropic" {
            return Err(not_configured(404, format!("{name} speaks the Anthropic protocol, which has no decision models.")));
        }
        let base = normalized["baseURL"].as_str().unwrap_or_default();
        let mut connection = Connection::new(Vendor::of_host(base), base, name);
        if normalized["auth"] != "none" {
            let key = self.read_key(provider, &entry, &connection.party.name).await?;
            // An endpoint without a key is asked without one, as its chat requests are; a variable that is named has to be set.
            if !key.is_empty() {
                connection.key("Authorization", "Bearer ", key);
            } else if let Some(variable) = normalized["apiKeyEnv"].as_str() {
                return Err(not_configured(401, format!("The environment variable {variable} with the API key of {} is not set.", connection.party.name)));
            }
        }
        pairs(&normalized, "headers").for_each(|(name, value)| connection.configured(name, value));
        if let Some(own) = model.and_then(|model| normalized["modelOverrides"].get(model)) {
            pairs(own, "requestHeaders").for_each(|(name, value)| connection.configured(name, value));
        }
        Ok(connection)
    }

    /// The provider's key as its chat adapter resolves it, or an empty one. A read that never ran says nothing about the key.
    async fn read_key(&self, provider: &str, entry: &Value, name: &str) -> Result<String, ProviderError> {
        let named = |key: &str| entry[key].as_str().map(str::to_owned);
        self.parts.keys.resolve(provider, &KeyConfig { api_key: named("apiKey"), api_key_env: named("apiKeyEnv") }).await.map_err(|error| {
            let mut unread = ProviderError::new(ErrorKind::Transient, DeliveryState::NotSent);
            unread.message = format!("The API key for {name} could not be read: {error}.");
            unread
        })
    }

    fn found(&self, base: &str) -> Option<Route> {
        self.found.lock().unwrap_or_else(PoisonError::into_inner).get(base).copied()
    }

    /// Queues the row of an answer. Neither a slow ledger nor one that fails holds the answer up, and a caller that is gone does
    /// not lose the row of what was billed.
    fn record(&self, question: &Question<'_>, answered: bool, spent: Option<Spent>, elapsed: Duration) {
        let facts = spent.map_or(Facts::UNMEASURED, |spent| Facts {
            input_tokens: spent.input,
            // A cost without a count is still what was billed.
            input_tokens_known: (spent.input.is_none() && spent.cost_usd.is_none()).then_some(false),
            output_tokens_known: spent.output.is_some(),
            output_tokens: spent.output.unwrap_or_default(),
            cached_tokens: spent.cached.unwrap_or_default(),
            cache_write_tokens: spent.cache_written.unwrap_or_default(),
            cache_write_1h_tokens: 0.0,
            cost_usd: spent.cost_usd,
            raw_service_tier: None,
            reported: mixdog_ai::catalog::Reported::NONE,
        });
        let args = RecordArgs {
            ts: (self.parts.now_ms)(),
            provider: question.provider.to_owned(),
            model: question.model.to_owned(),
            requested_model: question.model.to_owned(),
            requested_provider: String::new(),
            status: if answered { "completed" } else { "failed" }.to_owned(),
            attempts: 1.0,
            ttft_ms: None,
            elapsed_ms: elapsed.as_secs_f64() * 1000.0,
            pricing_model: None,
            session_id: Some(question.thread.to_owned()),
            owner_session_id: None,
            source_type: SOURCE_TYPE.to_owned(),
            facts,
            input_tokens_inclusive: true,
            media: None,
            service_tier: None,
            request_service_tier: None,
            response_id: String::new(),
            account: String::new(),
            duration_ms: 0.0,
            origin: None,
            id: None,
        };
        let row = make_usage_record(&args, self.parts.pricing.as_ref(), self.parts.new_id.as_ref());
        let sink = Arc::clone(&self.parts.sink);
        drop(mixdog_rt::spawn("services.decisions.usage", TaskClass::Work, async move {
            let saved = match row {
                Ok(row) => sink.record_queued(row).await,
                Err(error) => Err(error),
            };
            if let Err(error) = saved {
                mixdog_rt::node_stderr!("[usage-ledger] RECORD NOT SAVED: {error}");
            }
        }));
    }

    /// The decision models of one provider; `None` when it is not connected.
    async fn list(&self, config: &Map<String, Value>, provider: &str) -> Option<Result<Vec<DecisionModel>, String>> {
        let custom = config.get("providers").is_some_and(|providers| providers[provider]["type"] == "custom");
        let connection = match self.connect(config, provider, None).await {
            Ok(connection) => connection,
            // A custom endpoint that is on but cannot be asked is a setup the person wants to hear about.
            Err(error) if error.code.as_deref() == Some(NOT_CONFIGURED) && !(custom && matches!(error.status, Some(400 | 401))) => return None,
            Err(error) => return Some(Err(error.into_message())),
        };
        let asked_with = connection.digest();
        if let Some(models) = self.kept.get(provider, &asked_with) {
            return Some(Ok(models));
        }
        let models = self.fetch(&connection, provider).await;
        if let Ok(models) = &models {
            self.kept.put(provider, asked_with, models);
        }
        Some(models)
    }

    async fn fetch(&self, connection: &Connection, provider: &str) -> Result<Vec<DecisionModel>, String> {
        let (path, rule) = connection.vendor.listing();
        let party = &connection.party;
        let url = format!("{}/{path}", connection.base);
        let reply = self.parts.http.get(&url, &connection.headers, LIST_LIMIT, &CancellationToken::new()).await.map_err(|failure| {
            if failure.timed_out {
                format!("{} did not answer within {} seconds.", party.name, LIST_LIMIT.as_secs())
            } else {
                format!("{} could not be reached: {}", party.name, party.clean(&failure.message))
            }
        })?;
        match reply.status {
            200..=299 => rule.models(provider, &reply.body).ok_or_else(|| format!("The answer of {} is not a list of models.", party.name)),
            // A restricted key may ask the models without being allowed to list them.
            403 if rule == Rule::OpenAi => Ok(catalog::openai_documented(provider)),
            status => Err(party.failure(status, &reply.body).into_message()),
        }
    }
}

/// Whether the endpoint may take the question in another form: it does not know the address, or not the body.
fn may_speak_another(status: u16) -> bool {
    matches!(status, 400 | 404 | 405 | 415 | 422)
}

#[async_trait]
impl Decisions for DecisionClient {
    async fn ask(&self, question: Question<'_>) -> Result<f64, ProviderError> {
        let connection = self.connect(&(self.parts.config)(), question.provider, Some(question.model)).await?;
        let Connection { vendor, base, headers, party } = &connection;
        let mut headers = headers.clone();
        set(&mut headers, "Content-Type", "application/json");
        let known = vendor.route().or_else(|| self.found(base));
        let routes = known.as_ref().map_or(&GUESSES[..], std::slice::from_ref);
        // What a guess was turned down with, unless that only says there is nothing at the address.
        let mut turned_down = None;
        for (path, form) in routes {
            let started = Instant::now();
            let body = form.body(question.model, question.instructions, question.state);
            let reply = self.parts.http.post(&format!("{base}/{path}"), &headers, &body, NO_LIMIT, &CancellationToken::new()).await;
            let reply = reply.map_err(|failure| party.unanswered(failure))?;
            if (200..300).contains(&reply.status) {
                let answer = party.answer(&reply.body);
                let answered = answer.probability.is_ok();
                if answered || answer.spent.is_some() {
                    self.record(&question, answered, answer.spent, started.elapsed());
                }
                if known.is_none() && answered {
                    self.found.lock().unwrap_or_else(PoisonError::into_inner).insert(base.clone(), (*path, *form));
                }
                return answer.probability;
            }
            let error = party.failure(reply.status, &reply.body);
            // A refusal and a spent quota came from an endpoint that read the question.
            let another = may_speak_another(reply.status) && error.status.is_some();
            if known.is_some() || !another {
                if another {
                    // The endpoint changed, or it takes this model in another form: the next question finds out again.
                    self.found.lock().unwrap_or_else(PoisonError::into_inner).remove(base);
                }
                return Err(error);
            }
            if !matches!(reply.status, 404 | 405) {
                turned_down = Some(error);
            }
        }
        Err(turned_down.unwrap_or_else(|| {
            let mut error = ProviderError::new(ErrorKind::InvalidRequest, DeliveryState::Accepted);
            error.status = Some(404);
            error.message = format!("{} has no decisions endpoint.", party.name);
            error
        }))
    }

    async fn models(&self) -> DecisionModels {
        let config = (self.parts.config)();
        let custom = config.get("providers").and_then(Value::as_object).into_iter().flatten().filter(|(_, entry)| entry["type"] == "custom");
        let providers: Vec<&str> = ["gemini", "openai", "openrouter"].into_iter().chain(custom.map(|(id, _)| id.as_str())).collect();
        let answers = join_all(providers.iter().map(|provider| self.list(&config, provider))).await;
        let mut found = DecisionModels::default();
        for (provider, answer) in providers.into_iter().zip(answers) {
            match answer {
                Some(Ok(models)) => found.models.extend(models),
                Some(Err(message)) => found.failed.push(FailedListing { provider: provider.to_owned(), message }),
                None => {}
            }
        }
        catalog::sort(&mut found.models);
        found.failed.sort_by(|a, b| a.provider.cmp(&b.provider));
        found
    }
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
