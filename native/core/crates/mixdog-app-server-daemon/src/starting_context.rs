//! A draft read. Resolve only from settings and the local catalog: no route adoption, provider
//! readiness, creation of a task workspace, or thread registration.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use mixdog_ai::service::admin_route::resolve_route;
use mixdog_app_protocol::v2::params::ThreadStartingContextParams;
use mixdog_core::run_host::agent_world::{RouteFactsWindows, context_selection};
use mixdog_core::run_host::route_change::RouteFacts;
use mixdog_core::run_host::surface_host::LeadSurfaceHost;
use mixdog_core_agents::agents::AgentDefinitions;
use mixdog_core_api::ids::{ConnectionId, Method};
use mixdog_core_api::service::Admit;
use mixdog_core_api::{CoreError, CoreRequest, DomainService, Reply};
use mixdog_core_base::support::{decode, failed, invalid, on_lane_wait, wrong_method};
use mixdog_core_config::config::{Config, ultracode::Ultracode};
use serde_json::{Value, json};

const METHOD: &str = "thread/startingContext";

pub(crate) struct StartingContextService {
    pub host: Arc<LeadSurfaceHost>,
    pub agents: Arc<AgentDefinitions>,
    pub config: Config,
    pub workspace: PathBuf,
    pub windows: RouteFactsWindows,
    pub facts: Arc<dyn RouteFacts>,
    pub io: mixdog_rt::InteractiveIo,
    pub cpu: mixdog_rt::CpuBulk,
}

fn selection(params: &ThreadStartingContextParams) -> Result<Option<Value>, CoreError> {
    match (params.provider.as_deref().map(str::trim), params.model.as_deref().map(str::trim)) {
        (None, None) => Ok(None),
        (Some(provider), Some(model)) if !provider.is_empty() && !model.is_empty() => Ok(Some(json!({"provider":provider, "model":model}))),
        _ => Err(invalid("/provider", "a provider and model together, or neither")),
    }
}

#[allow(clippy::disallowed_methods, reason = "runs on the interactive I/O lane")]
fn folder(path: Option<String>, workspace: PathBuf) -> Result<PathBuf, CoreError> {
    match path.map(PathBuf::from) {
        Some(cwd) if cwd.is_absolute() && cwd.is_dir() => Ok(cwd),
        Some(_) => Err(invalid("/cwd", "an absolute path to an existing folder")),
        None => Ok(std::fs::canonicalize(&workspace).unwrap_or(workspace)),
    }
}

impl StartingContextService {
    fn window(&self, provider: &str, model: &str, route: &Value) -> Option<u64> {
        // A model whose window nobody states has the one that a conversation on it goes by, too.
        let mut seed = route.clone();
        let fields = context_selection(route, &self.windows);
        seed.as_object_mut()?.extend(fields);
        let meta = self.facts.context_meta(provider, model, &seed)?;
        // emptyContextStatus displays the compaction boundary, not the raw provider capacity.
        [meta.compact_boundary_tokens, meta.context_window].iter().filter_map(Value::as_u64).find(|n| *n > 0)
    }
}

#[async_trait]
impl DomainService for StartingContextService {
    fn methods(&self) -> &'static [&'static str] {
        &[METHOD]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        if req.method.as_str() != METHOD {
            return Err(wrong_method(METHOD, req.method.as_str()));
        }
        let params: ThreadStartingContextParams = decode(&req)?;
        let picked = selection(&params)?;
        let workspace = self.workspace.clone();
        let cwd = on_lane_wait(self.io, &req.ctx.cancel, move |_| folder(params.cwd, workspace)).await??;
        let mut route = match picked {
            Some(route) => route,
            None => self.agents.mixy_home_route().await.map_err(|_| failed(METHOD, "could not read the home route"))?,
        };
        if route.is_null() {
            let (provider, model) = self.host.default_preview_route();
            route = json!({"provider":provider,"model":model});
        }
        let provider = route["provider"].as_str().unwrap_or_default();
        let model = route["model"].as_str().unwrap_or_default();
        let selected = resolve_route(&self.config.agent(), route.as_object().ok_or_else(|| invalid("/model", "a model route"))?, &|p, cfg| {
            self.windows.0.is_known(p, cfg)
        })
        .map_err(|_| invalid("/model", "a model route"))?;
        let window = self.window(provider, model, &Value::Object(selected));
        let ultracode = params.ultracode.unwrap_or_else(|| Ultracode::now(&self.config).new_tasks);
        let preview =
            self.host.starting_context(&cwd, provider, model, ultracode).await.map_err(|_| failed(METHOD, "could not compose the starting context"))?;
        Ok(Reply::Value(on_lane_wait(self.cpu, &req.ctx.cancel, move |_| preview.measure(window)).await?))
    }

    fn notify(&self, _: Method, _: Value, _: ConnectionId) -> Admit {
        Admit::Accepted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_context_refuses_incomplete_routes_and_missing_or_relative_folders() {
        for args in [json!({"provider":"p"}), json!({"model":"m"}), json!({"provider":" ", "model":"m"})] {
            assert!(matches!(selection(&serde_json::from_value(args).unwrap()), Err(CoreError::InvalidParams { .. })));
        }
        let dir = tempfile::tempdir().unwrap();
        for cwd in [".".to_owned(), dir.path().join("missing").to_string_lossy().into_owned()] {
            assert!(matches!(folder(Some(cwd), dir.path().to_owned()), Err(CoreError::InvalidParams { .. })));
        }
    }
}
