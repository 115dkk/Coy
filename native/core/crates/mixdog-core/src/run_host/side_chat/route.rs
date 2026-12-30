//! The side conversation has a provider session, never a turn or an agent session.

use std::sync::Arc;

use mixdog_agent::one_shot::{CallShape, OneShot, OneShotCall, PromptCache};
use mixdog_ai::service::admin_route::{model_meta_looks_resolved, provider_switched_off, resolve_route};
use mixdog_ai::service::routes::lighter_subscription_model;
use mixdog_app_protocol::v2::side_chat::SideModel;
use mixdog_core_api::domain::provider::{ProviderAdapter, RequestOptions};
use mixdog_core_api::ids::{ThreadId, TurnId};
use mixdog_core_ports::ports::route_facts::RouteSender;
use mixdog_protocol::ProviderId;
use mixdog_store::schema::record::Header;
use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;

use super::super::cache_keeper::next_route;
use super::super::summary_host::{SummaryServices, stated_whole_window};

const KIND: &str = "side-chat";

pub(super) struct Route {
    pub model: SideModel,
    pub window: Option<u64>,
    provider: Arc<dyn ProviderAdapter>,
    account: Option<String>,
}

fn lighter(provider: &str, catalog: &[Value]) -> Option<String> {
    lighter_subscription_model(
        match provider {
            "openai" => "openai-oauth",
            "anthropic" => "anthropic-oauth",
            other => other,
        },
        catalog,
    )
}

impl Route {
    pub async fn choose(services: &SummaryServices, thread: &ThreadId, header: &Header, pick: Option<&SideModel>) -> Option<Self> {
        let deps = &services.deps;
        let facts = &deps.facts;
        let config = (deps.config)();
        let (mut provider, mut model, mut account) = next_route(header);
        if provider.is_empty()
            || provider.starts_with("acp-")
            || model.is_empty()
            || matches!(facts.sender(None, &provider).await, Ok(Some(RouteSender::Agent(_))))
        {
            let default = resolve_route(&config, &Map::new(), &|id, doc| facts.is_known(id, doc)).unwrap_or_default();
            (provider, model, account) = next_route(&default);
        }
        let mut candidates = Vec::new();
        if let Some(pick) = pick {
            candidates.push(pick.clone());
        }
        if !provider.is_empty() && !provider.starts_with("acp-") {
            // API-key routes need not have a roster file. Prefer the live listing, then the signed-in roster.
            let mut catalog: Vec<_> = deps
                .catalog
                .catalog()
                .snapshot()
                .models_of(&ProviderId::from(provider.as_str()))
                .iter()
                .filter(|row| !row.hidden)
                .map(|row| serde_json::json!({"id":row.id,"family":row.family}))
                .collect();
            if catalog.is_empty() {
                catalog = deps.catalog.cached_models(&provider);
            }
            if catalog.is_empty() {
                catalog = services.host(thread, header).saved_catalog(&provider).await.unwrap_or_default();
            }
            if let Some(small) = lighter(&provider, &catalog) {
                candidates.push(SideModel { provider: provider.clone(), model: small });
            }
            candidates.push(SideModel { provider: provider.clone(), model });
        }
        candidates.dedup();
        for candidate in candidates {
            let (id, name) = (&candidate.provider, &candidate.model);
            if id.starts_with("acp-") || name.is_empty() || provider_switched_off(&config, id) || facts.ensure_route_ready(&config, id, name).await.is_err() {
                continue;
            }
            let Ok(Some(RouteSender::Provider(adapter))) = facts.sender(None, id).await else { continue };
            let meta = facts.model_meta_fetching(id, name).await;
            if !model_meta_looks_resolved(Some(&meta)) && !facts.catalog_knows(name, id) {
                continue;
            }
            let own = id == &provider;
            let window = stated_whole_window(&deps.catalog, id, name).or_else(|| meta.get("contextWindow").and_then(Value::as_u64)).or_else(|| {
                (own && header.get("model").and_then(Value::as_str) == Some(name.as_str())).then(|| header.get("contextWindow")?.as_u64()).flatten()
            });
            return Some(Self { account: (own && !account.is_empty()).then_some(account), window, model: candidate, provider: adapter });
        }
        None
    }

    pub fn call(self, services: &SummaryServices, thread: &ThreadId, cancel: CancellationToken) -> (OneShot, OneShotCall) {
        let options = RequestOptions {
            session_id: Some(format!("{}:{KIND}", thread.as_str())),
            usage_session_id: Some(thread.as_str().to_owned()),
            account_pin: self.account,
            ..RequestOptions::default()
        };
        let shot = services.deps.one_shot(thread.clone(), TurnId::from(KIND), self.provider, cancel).with_options(options);
        let call = OneShotCall {
            model: self.model.model,
            max_output_tokens: None,
            max_output_tokens_at_most: Some(4_000),
            fast: false,
            shape: CallShape {
                request_kind: Some(KIND.into()),
                effort: "low".into(),
                retry_529: false,
                prompt_cache: PromptCache::Route,
                single_attempt: false,
                task: None,
            },
        };
        (shot, call)
    }
}

#[cfg(test)]
mod tests {
    use super::lighter;
    use serde_json::json;

    #[test]
    fn the_api_key_twins_pick_the_same_light_models() {
        let rows = [
            json!({"id":"gpt-5.2-luna"}),
            json!({"id":"gpt-6.1-luna"}),
            json!({"id":"gpt-7"}),
            json!({"id":"claude-haiku-4-5","family":"haiku"}),
            json!({"id":"claude-haiku-3","family":"haiku"}),
        ];
        for id in ["openai", "openai-oauth"] {
            assert_eq!(lighter(id, &rows).as_deref(), Some("gpt-6.1-luna"));
        }
        for id in ["anthropic", "anthropic-oauth"] {
            assert_eq!(lighter(id, &rows).as_deref(), Some("claude-haiku-4-5"));
        }
        assert_eq!(lighter("unknown", &rows), None);
    }
}
