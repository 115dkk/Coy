//! Provider and model facts used by route hops.

use mixdog_ai::catalog::CatalogService;
use mixdog_ai::providers::custom::Protocol;
use mixdog_core_config::config::Config;
use serde_json::{Map, Value};

/// `config.providers[provider]`.
pub(super) fn provider_entry(config: &Config, provider: &str) -> Option<Value> {
    config.agent().get("providers").and_then(|p| p.get(provider)).filter(|v| v.is_object()).cloned()
}

/// The row a provider's `getCachedModelInfo(model)` answers (`providerImpl.getCachedModelInfo`): the provider's own
/// stored row, asked of the registered provider; none for a provider whose class has no such function. A custom
/// provider's holds the rows its config states from the moment it is built.
pub(super) fn cached_row(catalog: &CatalogService, provider: &str, model: &str) -> Option<Map<String, Value>> {
    catalog.cached_row(provider, model)?.as_object().cloned()
}

/// The protocol and base URL of a custom provider's config entry.
pub(super) fn custom_config(config: &Config, provider: &str) -> Option<(Protocol, String)> {
    let entry = provider_entry(config, provider)?;
    let protocol = serde_json::from_value(entry.get("protocol")?.clone()).ok()?;
    let base_url = entry.get("baseURL").and_then(Value::as_str).unwrap_or_default().to_owned();
    Some((protocol, base_url))
}
