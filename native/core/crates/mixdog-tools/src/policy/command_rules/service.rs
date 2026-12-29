//! `commandRules/check`: what the Settings page shows of a command before the person saves the lists.

use async_trait::async_trait;
use mixdog_app_protocol::v2::params::CommandRulesCheckParams;
use mixdog_core_api::CoreError;
use mixdog_core_api::CoreRequest;
use mixdog_core_api::DomainService;
use mixdog_core_api::Reply;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::Method;
use mixdog_core_api::service::Admit;
use serde_json::Value;

use super::Reading;
use super::check;

pub const COMMAND_RULES_CHECK: &str = "commandRules/check";

/// Reads a line as this computer's shell would, and neither runs anything nor touches a file.
pub struct CommandRulesService(pub std::sync::Arc<dyn Fn() -> Reading + Send + Sync>);

fn invalid(path: &str, expected: &str) -> CoreError {
    CoreError::InvalidParams { path: path.into(), expected: expected.into() }
}

#[async_trait]
impl DomainService for CommandRulesService {
    fn methods(&self) -> &'static [&'static str] {
        &[COMMAND_RULES_CHECK]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        if req.method.as_str() != COMMAND_RULES_CHECK {
            return Err(invalid("method", COMMAND_RULES_CHECK));
        }
        let params: CommandRulesCheckParams = serde_json::from_value(req.params).map_err(|_| invalid("params", "a command and the rules"))?;
        let answer = check(&params.command, &params.rules, (self.0)());
        Ok(Reply::Value(serde_json::to_value(answer).expect("an answer of plain texts serializes")))
    }

    fn notify(&self, _method: Method, _params: Value, _from: ConnectionId) -> Admit {
        Admit::Accepted
    }
}

#[cfg(test)]
mod tests {
    use mixdog_core_api::call::CallContext;
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn the_page_is_answered_for_the_section_it_sends() {
        let service = CommandRulesService(std::sync::Arc::new(|| Reading::POSIX));
        let call = |method, params| service.call(CoreRequest { method: Method(method), params, op: None, ctx: CallContext::internal("test") });
        let rules = json!({ "allow": ["npm test"], "deny": [{ "command": "dd" }] });
        let Ok(Reply::Value(answer)) = call(COMMAND_RULES_CHECK, json!({ "command": "npm test; dd", "rules": rules })).await else { panic!("a value") };
        assert_eq!(answer["verdict"], "forbidden");
        assert_eq!(
            answer["parts"],
            json!([{ "text": "npm test", "state": "allowed", "rule": "npm test" }, { "text": "dd", "state": "forbidden", "rule": "dd" }])
        );
        assert!(answer["text"].as_str().unwrap().contains("\nForbidden: dd (rule: dd)\n"));
        assert!(call(COMMAND_RULES_CHECK, json!({ "rules": {} })).await.is_err());
        assert!(call("commandRules/other", json!({ "command": "ls", "rules": {} })).await.is_err());
    }
}
