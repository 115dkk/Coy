//! The claim of the engine host (`coy-engine`, ADR 0009): a program the core started itself, and knows by the token it gave it with the
//! `hostId`. No other connection makes such a claim (`server/engine.rs`).
//!
//! It stands beside a desktop's claim and shows pages: it lists `host/browser/surface/attach` alone. It drives no page for an
//! agent and holds none of a desktop's things, so to every question about the browser or the desktop it is as if it were not there.
//! A page is asked of the claim with the engine's `hostId` and of no other, since the answer opens the page to whoever has it.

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

/// The one request an engine host serves.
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

    fn engine(&self, host: &HostId) -> Option<Arc<Connection>> {
        let hosts = lock(&self.hosts);
        let claim = hosts.iter().find(|claim| claim.conn.engine.as_ref().is_some_and(|engine| &engine.host == host))?;
        Some(Arc::clone(&claim.conn))
    }
}
