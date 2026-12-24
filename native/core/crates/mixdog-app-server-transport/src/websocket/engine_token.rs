//! The way in of a browser engine (ADR 0029): a token of its own for each engine that the core starts, instead of the one that every
//! client of the person's shows. The engine shows pages that nobody vouches for, and one of them may take it over.
//!
//! A token is good for one connection. That connection is the engine's before its first byte is read ([`ConnectionOrigin::Engine`]),
//! and what it may do there is the server's to say. The loopback listener alone is given these tokens ([`super::BearerAuth::with_engines`]).

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::OnceLock;
use std::sync::PoisonError;

use mixdog_core_api::ids::ConnectionId;
use tokio_tungstenite::tungstenite::handshake::server::Request;
use tokio_tungstenite::tungstenite::http::StatusCode;

use super::Context;
use super::RELAY_PEER_HEADER;
use super::Refusal;
use super::WINDOW_HEADER;
use super::WINDOW_ROLE_HEADER;
use super::constant_time_eq;
use super::refusal;
use crate::connection::ConnectionOrigin;
use crate::hub::ConnectionHub;
use crate::hub::Pending;

/// The tokens of the engines that run or are being started.
#[derive(Clone)]
pub struct EngineTokens {
    issued: Arc<Mutex<Vec<Arc<Issued>>>>,
    hub: ConnectionHub,
}

struct Issued {
    token: String,
    host_id: String,
    /// The first who showed it, let in or not. Set under the lock of the list.
    shown_by: OnceLock<ConnectionId>,
}

/// Held for as long as the engine runs. Dropping it forgets the token, and closes the connection that came in with it.
pub struct EngineToken {
    tokens: EngineTokens,
    issued: Arc<Issued>,
}

impl EngineTokens {
    /// `hub` is the one of the listener that is given these tokens.
    pub fn new(hub: ConnectionHub) -> Self {
        Self { issued: Arc::default(), hub }
    }

    /// From now on `token` lets one connection in, as that of the engine host `host_id`.
    pub fn issue(&self, token: &str, host_id: &str) -> EngineToken {
        let issued = Arc::new(Issued { token: token.to_owned(), host_id: host_id.to_owned(), shown_by: OnceLock::new() });
        self.list().push(Arc::clone(&issued));
        EngineToken { tokens: self.clone(), issued }
    }

    fn list(&self) -> MutexGuard<'_, Vec<Arc<Issued>>> {
        self.issued.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whose token `presented` is. It is spent with that: whoever shows it again is nobody. It is compared with every token to its end.
    fn spend(&self, presented: &str, by: ConnectionId) -> Option<String> {
        let list = self.list();
        let mut whose = None;
        for issued in list.iter() {
            if constant_time_eq(presented.as_bytes(), issued.token.as_bytes()) {
                whose = Some(issued);
            }
        }
        let issued = whose?;
        issued.shown_by.set(by).is_ok().then(|| issued.host_id.clone())
    }
}

impl Drop for EngineToken {
    fn drop(&mut self) {
        self.tokens.list().retain(|issued| !Arc::ptr_eq(issued, &self.issued));
        // Nobody can show it any more, so there is no other connection than this one.
        if let Some(connection) = self.issued.shown_by.get() {
            self.tokens.hub.close(*connection);
        }
    }
}

/// Judges a request whose token is not the clients'. An engine's lets it in, alone: a header that names a window, a role or a phone
/// beside it is refused, and the token is spent all the same.
pub(super) fn let_in(context: &Context, pending: &Pending, request: &Request, presented: &str) -> Result<(), Box<Refusal>> {
    let engines = context.auth.engines.as_ref().filter(|_| context.origin == ConnectionOrigin::Loopback);
    let Some(host_id) = engines.and_then(|engines| engines.spend(presented, pending.id())) else {
        return Err(Box::new(refusal(StatusCode::UNAUTHORIZED, "unauthorized")));
    };
    if [WINDOW_HEADER, WINDOW_ROLE_HEADER, RELAY_PEER_HEADER].iter().any(|name| request.headers().contains_key(*name)) {
        return Err(Box::new(refusal(StatusCode::BAD_REQUEST, "conflictingNarrowing")));
    }
    pending.narrow_to_engine(host_id);
    Ok(())
}
