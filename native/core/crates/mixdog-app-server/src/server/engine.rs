//! What the connection of the browser engine may do (ADR 0029). The engine shows pages that nobody vouches for, and one of them may
//! take it over and speak in its place. So its messages do not go the way of the others: each is judged here, and what this list does
//! not name goes no further, a method that the table gets later included.
//!
//! - `initialize`, word for word as `coy-engine` sends it: what a client declares there makes it hear and answer approvals, run the
//!   person's models or send pictures.
//! - `host/claim`, word for word as well: for the `hostId` that its token was made for, and with the one request it serves.
//! - `host/browser/pages`.
//! - The answer to what the core has asked this very connection.
//!
//! It is told as little ([`Told`]): the answers to these, and the question for a page. To the rest of the core it is no client at all:
//! it is not reported as one, so it is in no list, starts no work, and keeps no core running.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use bytes::Bytes;
use mixdog_app_protocol::ErrorData;
use mixdog_app_protocol::JsonRpcMessage;
use mixdog_app_protocol::JsonRpcRequest;
use mixdog_app_protocol::RequestId;
use mixdog_core_api::ConnectionSink;
use mixdog_core_api::CoreError;
use mixdog_core_api::Lane;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::HostId;
use mixdog_core_api::ids::Method;
use mixdog_core_api::ids::SubscriptionId;
use mixdog_core_api::sink::LaneRecovery;
use mixdog_core_api::sink::LaneRelease;
use mixdog_core_api::sink::SinkClosed;
use mixdog_protocol::Origin;
use serde::Deserialize;
use serde_json::Value;
use serde_json::json;

use super::AppServer;
use super::ConnectionHandle;
use super::INITIALIZE;
use super::Inbound;
use super::Shared;
use super::lone_answer;
use super::method_index;
use crate::connection::Connection;
use crate::frame::response_frame;
use crate::outgoing::ENGINE_ATTACH;

const CLAIM: &str = "host/claim";
const PAGES: Method = Method("host/browser/pages");

/// The mark of an engine's connection, from its first message on.
pub(crate) struct Engine {
    /// The name the core gave it, and the only one it claims with.
    pub(crate) host: HostId,
    /// It asked for something else before: the log says so once.
    strayed: AtomicBool,
}

/// `params` of its `initialize`. Its `version` is judged as any client's.
fn greeting(version: &Value) -> Value {
    json!({
        "clientInfo": { "name": "coy-engine", "version": version, "kind": "cli" },
        "capabilities": { "host": { "browserEngine": { "version": 1, "features": [] } } },
    })
}

impl AppServer {
    /// Registers the connection that came in with the token of the engine host `host`.
    pub fn open_engine(&self, id: ConnectionId, sink: Arc<dyn ConnectionSink>, host: HostId) -> ConnectionHandle {
        let mut conn = Connection::new(id, Arc::new(Told(sink)), None);
        conn.engine = Some(Engine { host, strayed: AtomicBool::new(false) });
        self.register(conn)
    }
}

impl Shared {
    /// Every message of an engine's connection comes here, and none goes on to where the others go.
    pub(super) fn on_engine_message(&self, conn: &Arc<Connection>, engine: &Engine, message: JsonRpcMessage) -> Inbound {
        match message {
            JsonRpcMessage::Request(request) => {
                let said = request.params.as_ref().unwrap_or(&Value::Null);
                if request.method == INITIALIZE && *said == greeting(&said["clientInfo"]["version"]) {
                    return self.greet(conn, request);
                }
                if request.method == CLAIM && *said == json!({ "hostId": engine.host, "serves": [ENGINE_ATTACH.as_str()] }) {
                    self.claims(conn, engine, &request.id);
                    return Inbound::Continue;
                }
                self.strays(conn, engine, &request.method);
                match method_index().get(request.method.as_str()) {
                    Some(spec) => self.reject_core(conn, &request.id, &CoreError::PermissionDenied { method: spec.method.into(), origin: Origin::Local }),
                    None => self.reject(conn, &request.id, &ErrorData::MethodNotFound { method: request.method }),
                };
            }
            JsonRpcMessage::Notification(told) => {
                let said = told.params.unwrap_or_default();
                if told.method == PAGES.as_str() && said["count"].is_u64() && said == json!({ "count": said["count"] }) {
                    if let Some(domain) = self.core.domain_for(PAGES.as_str()) {
                        let _ = domain.notify(PAGES, said, conn.id);
                    }
                } else if told.method != "initialized" {
                    self.strays(conn, engine, &told.method);
                }
            }
            // Only what waits on this connection is answered by it. An answer to anything else is nobody's.
            JsonRpcMessage::Response(answer) => {
                let reply = if answer.lone_surrogates.is_empty() { Ok(answer.result) } else { Err(lone_answer()) };
                let _ = conn.complete_host_request(&answer.id, reply);
            }
            JsonRpcMessage::Error(answer) => self.on_error_response(conn, answer),
        }
        Inbound::Continue
    }

    fn greet(&self, conn: &Arc<Connection>, request: JsonRpcRequest) -> Inbound {
        match serde_json::from_value(request.params.unwrap_or_default()) {
            Ok(params) => self.initialize(conn, &request.id, Origin::Local, params),
            Err(_) => {
                self.reject(conn, &request.id, &ErrorData::InvalidParams { path: "clientInfo.version".to_owned(), expected: "a version".to_owned() });
                Inbound::Continue
            }
        }
    }

    /// The end of its handshake, in place of what [`Shared::initialize`] does for a client. The answer tells it nothing, since it reads
    /// nothing there. The handshake is not called finished: a connection where it is not gets no approval and no question.
    pub(super) fn engine_is_in(&self, conn: &Connection, id: &RequestId) -> Inbound {
        let _ = conn.sink.send_control(response_frame(id, &json!({})));
        Inbound::Continue
    }

    fn claims(&self, conn: &Arc<Connection>, engine: &Engine, id: &RequestId) {
        if conn.session().is_none() {
            self.reject(conn, id, &ErrorData::NotInitialized);
        } else if let Err(error) = self.lifecycle_gate(method_index()[CLAIM]) {
            self.reject_core(conn, id, &error);
        } else {
            // The answer goes first: once the claim stands, the engine may be asked for a page.
            let _ = conn.sink.send_control(response_frame(id, &json!({})));
            self.outgoing.claim(engine.host.clone(), conn, Some([ENGINE_ATTACH.as_str().to_owned()].into()), None);
        }
    }

    /// `coy-engine` asks for nothing that is not on the list. So this is another program's doing, or a mistake of ours, and the log has it
    /// once. A name that is not in the table is not repeated: it could be anything, the engine's token among it.
    fn strays(&self, conn: &Connection, engine: &Engine, method: &str) {
        if !engine.strayed.swap(true, Ordering::Relaxed)
            && let Some(log) = self.connection_log.get()
        {
            let method = method_index().get(method).map_or("a method that is not in the table", |spec| spec.method);
            log(&format!("connection id={} kind=engine was refused {method}", conn.id));
        }
    }
}

/// The way to an engine: answers, and the question for a page. Any other frame finds it closed, so that nothing the core tells its
/// clients reaches it, whoever sends it and whenever that was added. No feed opens a lane on it, and pictures are not taken from it.
struct Told(Arc<dyn ConnectionSink>);

/// The one part of a frame that tells an answer from everything else.
#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(borrow, default)]
    method: Option<Cow<'a, str>>,
}

impl ConnectionSink for Told {
    fn id(&self) -> ConnectionId {
        self.0.id()
    }

    fn send_control(&self, frame: Bytes) -> Result<(), SinkClosed> {
        let is_for_it = serde_json::from_slice::<Envelope<'_>>(&frame).is_ok_and(|frame| frame.method.is_none_or(|method| method == ENGINE_ATTACH.as_str()));
        if is_for_it { self.0.send_control(frame) } else { Err(SinkClosed) }
    }

    fn send_control_release(&self, _: Bytes, _: LaneRelease) -> Result<(), SinkClosed> {
        Err(SinkClosed)
    }

    fn open_lane(&self, _: SubscriptionId, _: Arc<dyn LaneRecovery>) -> Result<(Arc<dyn Lane>, LaneRelease), SinkClosed> {
        Err(SinkClosed)
    }
}
