//! The claim of the engine host (`coy-engine`, ADR 0009): a program the core started itself, and knows by the token it gave it with the
//! `hostId`. No other connection makes such a claim (`server/engine.rs`).
//!
//! The general host router never selects an engine. Only the connection chosen for a page may receive its commands.

use std::collections::HashSet;
use std::sync::Arc;

use mixdog_core_api::HostCapability;
use mixdog_core_api::HostError;
use mixdog_core_api::host::NO_CLAIMANT;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::HostId;
use mixdog_core_api::ids::Method;
use serde_json::Value;

use super::Outgoing;
use super::desktop_host_unavailable;
use crate::connection::Connection;
use crate::sharded::lock;

/// The one request every engine host serves.
pub(crate) const ENGINE_ATTACH: Method = Method("host/browser/surface/attach");

/// Whether a claim that listed `methods` (`serves` of `host/claim`) is an engine host's.
pub(crate) fn only_shows_pages(methods: Option<&HashSet<String>>) -> bool {
    methods.is_some_and(|listed| listed.len() == 1 && listed.contains(ENGINE_ATTACH.as_str()))
}

impl Outgoing {
    /// The connection of the engine host `host`, once it has claimed. Never ends when it does not claim.
    pub async fn engine_claimed(&self, host: &HostId) -> ConnectionId {
        let mut claims = self.engine_claims.subscribe();
        loop {
            claims.borrow_and_update();
            if let Some(conn) = self.engine(host) {
                return conn.id;
            }
            // The sender is this router's own.
            let _ = claims.changed().await;
        }
    }

    /// Asks the engine host `host` for a page; `noClaimant` when it is not connected, and then nothing was sent.
    pub async fn attach_to_engine(&self, host: &HostId, params: Value) -> Result<Value, HostError> {
        let conn = self.engine(host).ok_or_else(|| desktop_host_unavailable(NO_CLAIMANT))?;
        self.ask(conn, HostCapability::BrowserEngine, ENGINE_ATTACH, params, None).await
    }

    pub fn local_desktop_seen(&self) -> bool {
        self.local_desktop_seen.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn local_desktop(&self, id: ConnectionId) -> bool {
        self.connection(id).is_some_and(|conn| {
            conn.session().is_some_and(|session| {
                session.origin == mixdog_protocol::Origin::Local && !session.view && session.client.kind == mixdog_protocol::ConnectionKind::Desktop
            })
        })
    }

    pub fn notify_desktops(&self, method: Method, params: &Value) {
        for conn in self.all_connections() {
            if self.local_desktop(conn.id) {
                let _ = mixdog_core_api::host::ConnectionNotifier::notify(self, conn.id, method, params.clone());
            }
        }
    }

    pub async fn ask_engine(&self, id: ConnectionId, method: Method, params: Value) -> Result<Value, HostError> {
        let conn = {
            let hosts = lock(&self.hosts);
            let claim = hosts.iter().find(|claim| claim.conn.id == id && claim.conn.engine.is_some()).ok_or_else(|| desktop_host_unavailable(NO_CLAIMANT))?;
            if method == ENGINE_ATTACH || !claim.methods.as_ref().is_some_and(|listed| listed.contains(method.as_str())) {
                return Err(desktop_host_unavailable(super::UNSUPPORTED_METHOD).into());
            }
            claim.conn.clone()
        };
        self.ask(conn, HostCapability::BrowserEngine, method, params, None).await
    }

    fn engine(&self, host: &HostId) -> Option<Arc<Connection>> {
        let hosts = lock(&self.hosts);
        let claim = hosts.iter().find(|claim| claim.conn.engine.as_ref().is_some_and(|engine| &engine.host == host))?;
        Some(Arc::clone(&claim.conn))
    }
}
