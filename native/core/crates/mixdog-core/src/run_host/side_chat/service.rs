//! These are domain calls, not calls on a thread handle. Even a cold conversation stays cold.

use std::sync::Arc;

use async_trait::async_trait;
use mixdog_app_protocol::v2::side_chat::{SideChatClearParams, SideChatReadParams, SideChatSendParams, SideChatSendResponse, SideChatStopParams};
use mixdog_core_api::ids::{ConnectionId, Method};
use mixdog_core_api::service::Admit;
use mixdog_core_api::{CoreError, CoreRequest, DomainService, Reply};
use mixdog_core_base::support::{decode, failed, wrong_method};
use mixdog_core_config::workflow::WorkflowConfig;
use serde_json::{Value, json};

use super::Chats;

const READ: &str = "sideChat/read";
const SEND: &str = "sideChat/send";
const STOP: &str = "sideChat/stop";
const CLEAR: &str = "sideChat/clear";
const MODEL: &str = "sideChat/setModel";

pub struct SideChatService(pub Chats, pub Arc<WorkflowConfig>);

fn refused(message: String) -> CoreError {
    failed("sideChat", message)
}

#[async_trait]
impl DomainService for SideChatService {
    fn methods(&self) -> &'static [&'static str] {
        &[READ, SEND, STOP, CLEAR, MODEL]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        let value = match req.method.as_str() {
            READ => {
                let SideChatReadParams { thread_id } = decode(&req)?;
                json!(self.0.read(&thread_id).await.map_err(refused)?)
            }
            SEND => {
                let SideChatSendParams { thread_id, text, .. } = decode(&req)?;
                let exchange_id = self.0.send(thread_id, text).await.map_err(refused)?;
                json!(SideChatSendResponse { exchange_id })
            }
            STOP => {
                let SideChatStopParams { thread_id, .. } = decode(&req)?;
                self.0.stop(&thread_id, false).await.map_err(refused)?;
                json!({})
            }
            CLEAR => {
                let SideChatClearParams { thread_id, .. } = decode(&req)?;
                self.0.stop(&thread_id, true).await.map_err(refused)?;
                json!({})
            }
            MODEL => return self.1.set_side_chat_model(&req).await,
            other => return Err(wrong_method("sideChat", other)),
        };
        Ok(Reply::Value(value))
    }

    fn notify(&self, _: Method, _: Value, _: ConnectionId) -> Admit {
        Admit::Accepted
    }
}
