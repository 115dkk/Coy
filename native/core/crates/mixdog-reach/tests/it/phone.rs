//! A phone in software: a key, TLS as the phone configures it, a WebSocket, and protocol 2 by hand.

use std::io;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures::SinkExt as _;
use futures::StreamExt as _;
use mixdog_reach_wire::KeyDigest;
use mixdog_reach_wire::SoftwareKey;
use mixdog_reach_wire::contract;
use mixdog_reach_wire::rustls::ClientConfig;
use mixdog_reach_wire::tls;
use mixdog_reach_wire::tls::Alpn;
use serde_json::Value;
use serde_json::json;
use tokio::io::AsyncRead;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWrite;
use tokio::net::TcpSocket;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Error as WsError;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::handshake::client::Response;

use crate::bench::Bench;
use crate::bench::Known;

/// The longest any answer takes.
const PATIENCE: Duration = Duration::from_secs(20);

pub async fn soon<T>(what: &str, answer: impl Future<Output = T>) -> T {
    mixdog_rt::time::timeout(PATIENCE, answer).await.unwrap_or_else(|_| panic!("{what} never came"))
}

/// A connection from the loopback address `from`: a machine of its own to the gateway, which counts by address.
pub async fn dial_from(from: Ipv4Addr, to: SocketAddr) -> io::Result<TcpStream> {
    let socket = TcpSocket::new_v4()?;
    socket.bind((IpAddr::V4(from), 0).into())?;
    socket.connect(to).await
}

pub fn config(key: &Arc<SoftwareKey>, host: KeyDigest, alpn: Alpn) -> ClientConfig {
    tls::client_config(key.clone(), host, alpn).unwrap()
}

/// TLS over a new connection. In TLS 1.3 this succeeds before the host has looked at the phone's key.
pub async fn secure(to: SocketAddr, config: ClientConfig) -> io::Result<TlsStream<TcpStream>> {
    let stream = TcpStream::connect(to).await?;
    soon("the end of the handshake", TlsConnector::from(Arc::new(config)).connect(tls::server_name(), stream)).await
}

/// What the host says to a client that has said nothing after its handshake: the error, or `None` when it just closes.
pub async fn verdict(stream: &mut (impl AsyncRead + Unpin)) -> Option<io::Error> {
    match soon("the host's verdict", stream.read_u8()).await {
        Ok(byte) => panic!("the host says {byte}"),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof && error.get_ref().is_none() => None,
        Err(error) => Some(error),
    }
}

pub async fn upgrade<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    path: &str,
    headers: &[(&'static str, &str)],
) -> Result<(WebSocketStream<S>, Response), WsError> {
    let mut request = format!("wss://coy.invalid{path}").into_client_request()?;
    for (name, value) in headers {
        request.headers_mut().append(*name, value.parse().unwrap());
    }
    soon("the answer to the upgrade", tokio_tungstenite::client_async(request, stream)).await
}

pub const CONTRACT: [(&str, &str); 1] = [(contract::CONTRACT_HEADER, "1")];

/// A phone's WebSocket that has not initialized.
pub async fn open(bench: &Bench, phone: &Known) -> Rpc<TlsStream<TcpStream>> {
    let stream = secure(bench.address(), config(&phone.key, bench.host, Alpn::Phone)).await.unwrap();
    let (socket, answer) = upgrade(stream, contract::UPGRADE_PATH, &CONTRACT).await.unwrap();
    assert_eq!(answer.headers()[contract::CORE_VERSION_HEADER], crate::bench::VERSION);
    Rpc { socket }
}

/// A phone's connection that has initialized.
pub async fn connect(bench: &Bench, phone: &Known) -> Rpc<TlsStream<TcpStream>> {
    let mut rpc = open(bench, phone).await;
    rpc.initialize(json!({})).await;
    rpc
}

pub struct Rpc<S> {
    pub socket: WebSocketStream<S>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Rpc<S> {
    pub async fn send(&mut self, id: i64, method: &str, params: Value) {
        self.socket.send(Message::text(json!({ "id": id, "method": method, "params": params }).to_string())).await.unwrap();
    }

    /// The next message, or how the connection ended: the close code the host gave, `None` without one.
    pub async fn next(&mut self) -> Result<Value, Option<u16>> {
        loop {
            match soon("the core's next message", self.socket.next()).await {
                Some(Ok(Message::Text(text))) => return Ok(serde_json::from_str(&text).unwrap()),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Close(frame))) => return Err(frame.map(|frame| frame.code.into())),
                Some(Ok(other)) => panic!("the core says {other:?}"),
                Some(Err(_)) | None => return Err(None),
            }
        }
    }

    /// The answer to the request `id`; anything else in between is dropped.
    pub async fn answer(&mut self, id: i64) -> Value {
        loop {
            let message = self.next().await.expect("the connection is open");
            if message["id"] == id && message.get("method").is_none() {
                return message;
            }
        }
    }

    pub async fn call(&mut self, id: i64, method: &str, params: Value) -> Value {
        self.send(id, method, params).await;
        self.answer(id).await
    }

    pub async fn initialize(&mut self, capabilities: Value) {
        let client = json!({ "name": "coy", "version": crate::bench::VERSION, "kind": "phone" });
        let answer = self.call(0, "initialize", json!({ "clientInfo": client, "capabilities": capabilities })).await;
        assert!(answer["result"].is_object(), "{answer}");
    }

    /// Whether the core answers a plain question.
    pub async fn works(&mut self) -> bool {
        self.call(900, "project/list", json!({})).await["result"].is_object()
    }

    /// How the connection ends; the messages before that are dropped.
    pub async fn end(&mut self) -> Option<u16> {
        loop {
            if let Err(code) = self.next().await {
                return code;
            }
        }
    }
}
