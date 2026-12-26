//! The model that Coy asks which agents need a plugin (docs/adr/0035): the route of the small background questions, as the
//! titles of sessions take it, and the agents that work can be given to.

use std::sync::Arc;

use async_trait::async_trait;
use mixdog_mcp::allot_service::Allotter;
use mixdog_mcp::allotting::AgentRole;
use mixdog_rt::CancellationToken;

use super::maintenance::MaintenanceCall;
use super::maintenance::configured_routes;
use super::maintenance::routes_even_if_off;
use super::session_plugins::AllottedPlugins;
use super::summary_host::SummaryDeps;

/// Forty plugins with a dozen words each, and room for a reasoning route's thinking.
const MAX_OUTPUT_TOKENS: u32 = 8_192;

pub struct PluginAllotter {
    deps: Arc<SummaryDeps>,
    plugins: Arc<AllottedPlugins>,
}

impl PluginAllotter {
    pub(crate) fn new(deps: Arc<SummaryDeps>, plugins: Arc<AllottedPlugins>) -> Self {
        Self { deps, plugins }
    }
}

#[async_trait]
impl Allotter for PluginAllotter {
    async fn agents(&self) -> Result<Vec<AgentRole>, String> {
        self.plugins.roles().await
    }

    /// By itself Coy asks only while Maintainer is on, as it makes titles. For a person it asks either way.
    async fn ask(&self, system: &str, message: &str, asked_for: bool) -> Result<Option<String>, String> {
        let config = (self.deps.config)();
        let mut routes = configured_routes(&config, true)?;
        if routes.is_empty() && asked_for {
            routes = routes_even_if_off(&config)?;
        }
        if routes.is_empty() {
            return if asked_for { Err("no model is set that could be asked".to_owned()) } else { Ok(None) };
        }
        let answer = MaintenanceCall::Allotment.send(&self.deps, &routes, system, message, MAX_OUTPUT_TOKENS, &CancellationToken::new()).await;
        answer.map(|(text, _)| Some(text)).map_err(|failure| failure.message)
    }

    fn locale(&self) -> String {
        mixdog_js::default_locale_tag()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Maintainer is off in a new installation, and then no title is made. The allotment that a person asks for goes by
    /// Maintainer's route all the same, or by Main's.
    #[test]
    fn a_person_who_asks_is_answered_although_maintainer_is_off() {
        let config = |value: serde_json::Value| value.as_object().cloned().unwrap();
        let main = json!({ "provider": "p", "model": "main" });
        let off = config(json!({ "disabledAgents": ["maintainer"], "default": main }));
        assert!(configured_routes(&off, true).unwrap().is_empty());
        let models =
            |config: &serde_json::Map<String, serde_json::Value>| routes_even_if_off(config).unwrap().into_iter().map(|route| route.model).collect::<Vec<_>>();
        assert_eq!(models(&off), ["main"]);
        let own = config(json!({ "disabledAgents": ["maintainer"], "default": main, "agents": { "maintainer": { "provider": "p", "model": "small" } } }));
        assert_eq!(models(&own), ["small"]);
        assert!(models(&config(json!({}))).is_empty());
    }
}
