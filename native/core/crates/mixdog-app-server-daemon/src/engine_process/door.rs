//! The core's side of the engine's connection: the server's connection table, where it listens, and the token of each start.

use std::sync::Arc;
use std::sync::OnceLock;

use async_trait::async_trait;
use mixdog_app_server::Outgoing;
use mixdog_app_server_transport::ConnectionHub;
use mixdog_app_server_transport::websocket::EngineTokens;
use mixdog_core_api::HostError;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::HostId;
use mixdog_core_api::ids::Method;
use serde_json::Value;

use super::Door;
use super::WayIn;
use crate::control::new_token;

/// Built with the core. Where it listens is known once it serves ([`Self::open`]); a core that never does (`coyd exec`) has no way
/// in, and so no engine.
pub struct CoreDoor {
    outgoing: Arc<Outgoing>,
    open: OnceLock<Open>,
}

struct Open {
    port: u16,
    engines: EngineTokens,
    hub: ConnectionHub,
}

impl CoreDoor {
    pub fn new(outgoing: Arc<Outgoing>) -> Self {
        Self { outgoing, open: OnceLock::new() }
    }

    /// The core listens on `port` of the loopback, also to who has one of `engines`. The first call counts.
    pub fn open(&self, port: u16, engines: EngineTokens, hub: ConnectionHub) {
        let _ = self.open.set(Open { port, engines, hub });
    }
}

#[async_trait]
impl Door for CoreDoor {
    fn way_in(&self, host: &HostId) -> Option<WayIn> {
        self.open.get().map(|open| {
            let token = new_token();
            let held = Box::new(open.engines.issue(&token, host.as_str()));
            WayIn { endpoint: format!("ws://127.0.0.1:{}/rpc", open.port), token, held }
        })
    }

    async fn claimed(&self, host: &HostId) -> ConnectionId {
        self.outgoing.engine_claimed(host).await
    }

    async fn attach(&self, host: &HostId, params: Value) -> Result<Value, HostError> {
        self.outgoing.attach_to_engine(host, params).await
    }

    async fn ask(&self, connection: ConnectionId, method: Method, params: Value) -> Result<Value, HostError> {
        self.outgoing.ask_engine(connection, method, params).await
    }

    fn close(&self, connection: ConnectionId) {
        if let Some(open) = self.open.get() {
            open.hub.close(connection);
        }
    }
}
