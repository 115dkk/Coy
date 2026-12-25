//! Coy: `config/getWhenStopped` and `config/setWhenStopped` (ADR 0037): who goes on when a safeguard has stopped an answer. A model that nobody
//! could reach would show its absence only when a turn has stopped, so it is asked about when it is picked.

use mixdog_ai::catalog::is_known_provider;
use mixdog_ai::effort::EffortResolveInput;
use mixdog_ai::effort::resolve_route_effort;
use mixdog_ai::service::admin_route::ensure_provider_enabled;
use mixdog_ai::service::when_stopped::By;
use mixdog_ai::service::when_stopped::WhenStopped;
use serde_json::Value;

use super::WorkflowHost;
use super::ids::Doc;
use super::ids::clean;

/// The choice to store: `input` over what `agent` states. A picked model is one that the core can ask in the middle of a turn, with an effort
/// that it takes. Without a new model and without the choice of it, nothing is asked of any provider.
pub(crate) async fn plan(agent: &Doc, input: &Value, host: &dyn WorkflowHost) -> Result<Value, String> {
    let mut next = WhenStopped::section(agent, input)?;
    let picked_anew = input.get("route").is_some_and(|route| !route.is_null()) || next.by == By::Model;
    if let Some(route) = next.route.take_if(|_| picked_anew) {
        next.route = Some(reachable(agent, route, host).await?);
    }
    Ok(next.stored())
}

async fn reachable(agent: &Doc, mut route: Value, host: &dyn WorkflowHost) -> Result<Value, String> {
    let (provider, model) = (clean(route.get("provider")), clean(route.get("model")));
    if provider.starts_with("acp-") || host.agent_provider(&provider) {
        return Err(format!("{provider} runs its models in a program of its own, which cannot take over in the middle of a turn: pick another model"));
    }
    let full = Value::Object(agent.clone());
    if !host.proxy_provider_registered(&provider) && !is_known_provider(&provider, &full, &|id| host.provider_available(id)) {
        return Err(format!("unknown provider \"{provider}\""));
    }
    host.ensure_providers_ready(ensure_provider_enabled(agent, &provider)).await?;
    let meta = host.lookup_model_meta(&provider, &model).await;
    // A model that nobody lists comes back with its name alone.
    let listed = meta.as_ref().is_none_or(|meta| meta.as_object().is_none_or(|row| row.keys().any(|key| !matches!(key.as_str(), "id" | "provider"))));
    if !listed {
        return Err(format!("provider \"{provider}\" has no model \"{model}\", or needs a sign-in first"));
    }
    if let Some(asked) = route.get("effort").map(|effort| clean(Some(effort))) {
        let input =
            EffortResolveInput { provider: &provider, model: &model, route_effort: Some(&asked), model_meta: meta.as_ref(), ..EffortResolveInput::default() };
        let fields = route.as_object_mut().expect("a route is an object");
        match resolve_route_effort(&input) {
            Some(effort) => drop(fields.insert("effort".into(), Value::String(effort))),
            None => drop(fields.shift_remove("effort")),
        }
    }
    Ok(route)
}
