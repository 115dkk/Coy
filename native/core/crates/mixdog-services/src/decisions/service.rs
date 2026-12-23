//! `autoMode/models`: the decision models the Settings page offers as auto mode's first judge.

use std::sync::Arc;

use async_trait::async_trait;
use mixdog_core_api::ids::{ConnectionId, Method};
use mixdog_core_api::service::Admit;
use mixdog_core_api::{CoreError, CoreRequest, DomainService, Reply};
use mixdog_core_base::support::{failed, wrong_method};
use serde_json::Value;

use super::Decisions;

pub const AUTO_MODE_MODELS: &str = "autoMode/models";

pub struct DecisionService(Arc<dyn Decisions>);

impl DecisionService {
    pub fn new(decisions: Arc<dyn Decisions>) -> Self {
        Self(decisions)
    }
}

#[async_trait]
impl DomainService for DecisionService {
    fn methods(&self) -> &'static [&'static str] {
        &[AUTO_MODE_MODELS]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        if req.method.as_str() != AUTO_MODE_MODELS {
            return Err(wrong_method("autoMode", req.method.as_str()));
        }
        let models = serde_json::to_value(self.0.models().await).map_err(|error| failed("autoMode", error.to_string()))?;
        Ok(Reply::Value(models))
    }

    fn notify(&self, _method: Method, _params: Value, _from: ConnectionId) -> Admit {
        Admit::Accepted
    }
}

#[cfg(test)]
mod tests {
    use mixdog_core_api::call::CallContext;
    use mixdog_core_api::domain::provider::ProviderError;
    use serde_json::json;

    use super::super::{DecisionModel, DecisionModels, FailedListing, Question};
    use super::*;

    struct Listed;

    #[async_trait]
    impl Decisions for Listed {
        async fn ask(&self, _: Question<'_>) -> Result<f64, ProviderError> {
            unreachable!("the Settings page asks no question")
        }

        async fn models(&self) -> DecisionModels {
            let model = |id: &str, context_window| DecisionModel { provider: "p".into(), id: id.into(), name: "N".into(), context_window, also_chat: false };
            DecisionModels {
                models: vec![model("a", Some(8192)), model("b", None)],
                failed: vec![FailedListing { provider: "q".into(), message: "q did not answer.".into() }],
            }
        }
    }

    #[tokio::test]
    async fn the_models_and_the_providers_that_did_not_answer_are_the_result() {
        let service = DecisionService::new(Arc::new(Listed));
        let call = |method| service.call(CoreRequest { method: Method(method), params: json!({}), op: None, ctx: CallContext::internal("test") });
        let Ok(Reply::Value(answer)) = call(AUTO_MODE_MODELS).await else { panic!("a value") };
        assert_eq!(
            answer,
            json!({
                "models": [
                    {"provider": "p", "id": "a", "name": "N", "contextWindow": 8192, "alsoChat": false},
                    {"provider": "p", "id": "b", "name": "N", "alsoChat": false},
                ],
                "failed": [{"provider": "q", "message": "q did not answer."}],
            })
        );
        assert!(call("autoMode/other").await.is_err());
    }
}
