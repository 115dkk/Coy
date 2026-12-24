//! The core's side of the engine's connection: the server's connection table, and where it listens.

use std::sync::Arc;
use std::sync::OnceLock;

use async_trait::async_trait;
use mixdog_app_server::Outgoing;
use mixdog_app_server_transport::ConnectionHub;
use mixdog_core_api::HostError;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::HostId;
use serde_json::Value;

use super::Door;
use crate::late_lifecycle::LateLifecycle;

/// Built with the core. Where it listens is known once it serves ([`Self::open`]); a core that never does (`coyd exec`) has no way
/// in, and so no engine.
pub struct CoreDoor {
    outgoing: Arc<Outgoing>,
    lifecycle: Arc<LateLifecycle>,
    open: OnceLock<Open>,
}

struct Open {
    port: u16,
    token: String,
    hub: ConnectionHub,
}

impl CoreDoor {
    pub fn new(outgoing: Arc<Outgoing>, lifecycle: Arc<LateLifecycle>) -> Self {
        Self { outgoing, lifecycle, open: OnceLock::new() }
    }

    /// The core listens on `port` of the loopback, to who has `token`. The first call counts.
    pub fn open(&self, port: u16, token: &str, hub: ConnectionHub) {
        let _ = self.open.set(Open { port, token: token.to_owned(), hub });
    }
}

#[async_trait]
impl Door for CoreDoor {
    fn way_in(&self) -> Option<(String, String)> {
        self.open.get().map(|open| (format!("ws://127.0.0.1:{}/rpc", open.port), open.token.clone()))
    }

    async fn claimed(&self, host: &HostId) -> ConnectionId {
        self.outgoing.engine_claimed(host).await
    }

    fn own(&self, connection: ConnectionId) {
        // From here on the core stops with its last client, as if this connection were not there.
        self.lifecycle.client_closed(connection);
    }

    async fn attach(&self, host: &HostId, params: Value) -> Result<Value, HostError> {
        self.outgoing.attach_to_engine(host, params).await
    }

    fn close(&self, connection: ConnectionId) {
        if let Some(open) = self.open.get() {
            open.hub.close(connection);
        }
    }
}
