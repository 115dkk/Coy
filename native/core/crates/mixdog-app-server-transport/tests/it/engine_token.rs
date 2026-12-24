//! The token of a browser engine (ADR 0029) at the listeners, over real loopback sockets: whom it lets in, how often, and until when.

use crate::common;

use std::net::SocketAddr;

use common::install_rt;
use common::small_limits;
use futures::StreamExt;
use futures::future::join_all;
use mixdog_app_protocol::limits::Limits;
use mixdog_app_server_transport::AcceptedConnection;
use mixdog_app_server_transport::ConnectionHub;
use mixdog_app_server_transport::ConnectionOrigin;
use mixdog_app_server_transport::Transport;
use mixdog_app_server_transport::websocket::BearerAuth;
use mixdog_app_server_transport::websocket::EngineTokens;
use mixdog_app_server_transport::websocket::ListenerOrigin;
use mixdog_app_server_transport::websocket::RELAY_PEER_HEADER;
use mixdog_app_server_transport::websocket::WINDOW_HEADER;
use mixdog_app_server_transport::websocket::WINDOW_ROLE_HEADER;
use mixdog_app_server_transport::websocket::WebSocketListener;
use mixdog_protocol::Origin;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Error as WsError;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderName;

const TOKEN: &str = "the-token-of-every-client";
const ENGINE: &str = "the-token-of-one-engine-0";
const UNAUTHORIZED: &str = "401 unauthorized";

type Client = WebSocketStream<TcpStream>;

struct Door {
    hub: ConnectionHub,
    engines: EngineTokens,
    listener: WebSocketListener,
}

impl Door {
    async fn open(origin: ListenerOrigin, limits: Limits) -> Self {
        install_rt();
        let hub = ConnectionHub::new(limits).unwrap();
        let engines = EngineTokens::new(hub.clone());
        let auth = BearerAuth::new(TOKEN).with_engines(engines.clone());
        let listener = WebSocketListener::bind("127.0.0.1:0".parse().unwrap(), hub.clone(), auth, origin).await.unwrap();
        Self { hub, engines, listener }
    }

    async fn loopback() -> Self {
        Self::open(ListenerOrigin::Loopback, small_limits()).await
    }

    async fn shown(&self, token: &str) -> Result<Client, String> {
        shown(self.listener.local_addr(), token, &[]).await
    }

    async fn comes_in(&mut self, token: &str) -> (Client, AcceptedConnection) {
        let client = self.shown(token).await.unwrap();
        (client, self.listener.accept().await.expect("listener open"))
    }
}

/// Connects with `token` and `headers`. A refusal is its status and reason.
async fn shown(address: SocketAddr, token: &str, headers: &[(&str, &str)]) -> Result<Client, String> {
    let mut request = format!("ws://{address}/rpc").into_client_request().unwrap();
    request.headers_mut().insert("authorization", format!("Bearer {token}").parse().unwrap());
    for (name, value) in headers {
        request.headers_mut().append(HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    match tokio_tungstenite::client_async(request, TcpStream::connect(address).await.unwrap()).await {
        Ok((client, _)) => Ok(client),
        Err(WsError::Http(response)) => {
            let body: serde_json::Value = serde_json::from_slice(response.body().as_deref().unwrap_or_default()).unwrap();
            Err(format!("{} {}", response.status().as_u16(), body["reason"].as_str().unwrap()))
        }
        Err(other) => panic!("{other}"),
    }
}

fn engine(host_id: &str) -> ConnectionOrigin {
    ConnectionOrigin::Engine { host_id: host_id.into() }
}

#[tokio::test]
async fn an_engine_is_known_by_its_token_from_the_start() {
    let mut door = Door::loopback().await;
    let _first = door.engines.issue(ENGINE, "engine-1");
    let _second = door.engines.issue("the-token-of-one-engine-1", "engine-2");
    let (_two, second) = door.comes_in("the-token-of-one-engine-1").await;
    let (_one, first) = door.comes_in(ENGINE).await;
    assert_eq!((first.origin.clone(), second.origin), (engine("engine-1"), engine("engine-2")));
    assert_eq!(door.hub.connection_origin(first.id), Some(engine("engine-1")));
    assert_eq!((first.origin.origin(), first.origin.window_id()), (Origin::Local, None));
    // The clients' token names nobody an engine, whatever engines there are.
    let (_client, client) = door.comes_in(TOKEN).await;
    assert_eq!(client.origin, ConnectionOrigin::Loopback);
}

#[tokio::test]
async fn nothing_but_the_whole_token_is_taken() {
    let door = Door::loopback().await;
    let _held = door.engines.issue(ENGINE, "engine-1");
    let differs_early = ENGINE.replacen('t', "T", 1);
    for wrong in
        ["", &ENGINE[1..], &ENGINE[..ENGINE.len() - 1], "the-token-of-one-engine-9", &differs_early, &format!("{ENGINE}0"), &format!("{TOKEN}{ENGINE}")]
    {
        assert_eq!(door.shown(wrong).await.err().as_deref(), Some(UNAUTHORIZED), "{wrong:?}");
    }
    assert!(door.shown(ENGINE).await.is_ok(), "none of these spent it");
}

#[tokio::test]
async fn one_connection_has_the_token_and_no_other_after_it() {
    let mut door = Door::loopback().await;
    let _held = door.engines.issue(ENGINE, "engine-1");
    // All at once: whoever is first is still being let in when the others come.
    let mut came = join_all((0..24).map(|_| door.shown(ENGINE))).await;
    let first = came.iter().position(Result::is_ok).expect("one is let in");
    let client = came.remove(first).unwrap();
    assert!(came.iter().all(|other| other.as_ref().is_err_and(|why| why == UNAUTHORIZED)));
    // The server has not taken it yet, and then it has.
    assert_eq!(door.shown(ENGINE).await.err().as_deref(), Some(UNAUTHORIZED));
    let server = door.listener.accept().await.unwrap();
    assert_eq!(server.origin, engine("engine-1"));
    assert_eq!(door.shown(ENGINE).await.err().as_deref(), Some(UNAUTHORIZED));
    let id = server.id;
    drop((client, server));
    gone(&door.hub, id).await;
    assert_eq!(door.shown(ENGINE).await.err().as_deref(), Some(UNAUTHORIZED));
}

/// A request counts once it is whole. One that was begun earlier and ended later comes second.
#[tokio::test]
async fn half_a_request_holds_no_place() {
    let door = Door::loopback().await;
    let _held = door.engines.issue(ENGINE, "engine-1");
    let mut half = TcpStream::connect(door.listener.local_addr()).await.unwrap();
    half.write_all(format!("GET /rpc HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {ENGINE}\r\n").as_bytes()).await.unwrap();
    let whole = door.shown(ENGINE).await;
    assert!(whole.is_ok());
    half.write_all(b"Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n")
        .await
        .unwrap();
    let mut said = [0; 12];
    half.read_exact(&mut said).await.unwrap();
    assert_eq!(&said, b"HTTP/1.1 401");
}

#[tokio::test]
async fn it_is_forgotten_with_the_engine_and_takes_the_connection_along() {
    let mut door = Door::loopback().await;
    let held = door.engines.issue(ENGINE, "engine-1");
    let other = door.engines.issue("another-token", "engine-2");
    let (mut client, server) = door.comes_in(ENGINE).await;
    let (_other, still_there) = door.comes_in("another-token").await;
    drop(held);
    // Something the engine left behind may hold on to its connection. It ends with the engine all the same.
    let ended = async {
        while let Some(Ok(message)) = client.next().await {
            if matches!(message, Message::Close(_)) {
                return;
            }
        }
    };
    mixdog_rt::time::timeout(std::time::Duration::from_secs(10), ended).await.expect("the connection goes with the token");
    assert_eq!(door.hub.connection_origin(server.id), None);
    assert_eq!(door.hub.connection_origin(still_there.id), Some(engine("engine-2")));
    // One that was never shown goes as well.
    drop(other);
    drop(door.engines.issue("never-shown", "engine-3"));
    for token in [ENGINE, "another-token", "never-shown"] {
        assert_eq!(door.shown(token).await.err().as_deref(), Some(UNAUTHORIZED), "{token}");
    }
    assert!(door.shown(TOKEN).await.is_ok());
}

/// The one for SSH is not given these tokens. It would refuse them if it were.
#[tokio::test]
async fn the_listener_for_ssh_knows_no_engine() {
    let door = Door::open(ListenerOrigin::SshTunnel, small_limits()).await;
    let _held = door.engines.issue(ENGINE, "engine-1");
    assert_eq!(door.shown(ENGINE).await.err().as_deref(), Some(UNAUTHORIZED));
    assert!(door.shown(TOKEN).await.is_ok());
}

#[tokio::test]
async fn an_engine_is_no_window_and_no_phone() {
    let door = Door::loopback().await;
    for headers in [
        &[(WINDOW_HEADER, "w-1")][..],
        &[(WINDOW_HEADER, "not a window")],
        &[(WINDOW_HEADER, "w-1"), (WINDOW_ROLE_HEADER, "main")],
        &[(WINDOW_ROLE_HEADER, "server:c-9")],
        // Beside the clients' token this one means nothing here.
        &[(RELAY_PEER_HEADER, "0a1b2c3d-4e5f")],
    ] {
        let _held = door.engines.issue(ENGINE, "engine-1");
        assert_eq!(shown(door.listener.local_addr(), ENGINE, headers).await.err().as_deref(), Some("400 conflictingNarrowing"), "{headers:?}");
        assert_eq!(door.shown(ENGINE).await.err().as_deref(), Some(UNAUTHORIZED), "it is spent");
    }
    // A page's own request says where it comes from, and is refused before anybody looks at a token.
    let _held = door.engines.issue(ENGINE, "engine-1");
    assert_eq!(shown(door.listener.local_addr(), ENGINE, &[("origin", "http://localhost")]).await.err().as_deref(), Some("403 originRefused"));
    assert!(door.shown(ENGINE).await.is_ok());
}

#[tokio::test]
async fn an_engine_takes_nobodys_place() {
    let mut door = Door::open(ListenerOrigin::Loopback, Limits { max_connections: 2, ..small_limits() }).await;
    let _early = door.engines.issue(ENGINE, "engine-1");
    let _late = door.engines.issue("another-token", "engine-2");
    let _engine = door.comes_in(ENGINE).await;
    let _first = door.comes_in(TOKEN).await;
    let _second = door.comes_in(TOKEN).await;
    assert_eq!(door.shown(TOKEN).await.err().as_deref(), Some("503 connectionLimit"));
    let (_client, engine_too) = door.comes_in("another-token").await;
    assert_eq!(engine_too.origin, engine("engine-2"), "there are as many as the core starts");
}

async fn gone(hub: &ConnectionHub, id: mixdog_core_api::ids::ConnectionId) {
    let left = async {
        while hub.connection_origin(id).is_some() {
            mixdog_rt::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    mixdog_rt::time::timeout(std::time::Duration::from_secs(10), left).await.expect("the connection ends");
}
