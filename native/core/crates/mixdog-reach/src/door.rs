//! One socket on its way in: TLS, the choice between a paired phone, a file, a page and a pairing, and for a conversation or pairing the
//! WebSocket upgrade. What comes out has proved a key and has asked in the right words; until then nothing of it reaches the rest of
//! the core.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use mixdog_app_protocol::limits::Limits;
use mixdog_app_server_transport::websocket::WsRead;
use mixdog_app_server_transport::websocket::WsWrite;
use mixdog_app_server_transport::websocket::accept_stream;
use mixdog_reach_wire::PublicKey;
use mixdog_reach_wire::contract;
use mixdog_reach_wire::contract::Served;
use mixdog_reach_wire::contract::UpgradeRequired;
use mixdog_reach_wire::pairing::MAX_MESSAGE_BYTES;
use mixdog_reach_wire::rustls::ServerConfig;
use mixdog_reach_wire::rustls::server::Acceptor;
use mixdog_reach_wire::rustls::server::ClientHello;
use mixdog_reach_wire::tls;
use mixdog_reach_wire::tls::Alpn;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpStream;
use tokio_rustls::LazyConfigAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Error as WsError;
use tokio_tungstenite::tungstenite::handshake::server::Callback;
use tokio_tungstenite::tungstenite::handshake::server::ErrorResponse;
use tokio_tungstenite::tungstenite::handshake::server::Request;
use tokio_tungstenite::tungstenite::handshake::server::Response;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::http::header;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::cut::Cut;
use crate::strangers::Progress;
use crate::strangers::Stranger;

pub(crate) type PhoneStream = TlsStream<Cut<TcpStream>>;
type PairingStream = tokio::io::Join<tokio::io::Take<tokio::io::ReadHalf<PhoneStream>>, tokio::io::WriteHalf<PhoneStream>>;
pub(crate) type PairingSocket = Box<WebSocketStream<PairingStream>>;

// Empty fragments cost no payload and never complete a message. Count the upgrade and every frame header too.
const PAIRING_BYTES: u64 = 64 * 1024;

/// The configurations of this PC's key, one for each kind of connection. None takes what another is for.
pub(crate) struct Tls {
    pub(crate) phones: Arc<ServerConfig>,
    pub(crate) page: Arc<ServerConfig>,
    pub(crate) files: Arc<ServerConfig>,
    pub(crate) pairing: Arc<ServerConfig>,
}

/// A connection that got through.
pub(crate) enum Entered {
    /// A phone whose key was known when the handshake asked.
    Phone {
        key: PublicKey,
        read: WsRead<PhoneStream>,
        write: WsWrite<PhoneStream>,
    },
    /// The same for one file. What is on the stream is `mixdog-parcel`'s, and nothing of it was read.
    Files {
        key: PublicKey,
        stream: Box<PhoneStream>,
    },
    Page {
        key: PublicKey,
        stream: Box<PhoneStream>,
    },
    /// Anybody who dialled for a pairing.
    Pairing {
        key: PublicKey,
        socket: PairingSocket,
    },
}

/// Why a socket did not get in, for the log.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Refused {
    #[error("it asked for nothing that is open now")]
    Closed,
    #[error("TLS: {0}")]
    Tls(#[from] io::Error),
    #[error("TLS: {0}")]
    Peer(#[from] tls::TlsError),
    #[error("WebSocket: {0}")]
    Upgrade(#[from] Box<WsError>),
}

/// What a client dials for: the one protocol it names. A client that names none or several does not know what it wants, and
/// this gateway does not choose for it.
fn wanted(hello: &ClientHello<'_>) -> Option<Alpn> {
    let mut named = hello.alpn()?;
    let only = named.next().filter(|_| named.next().is_none())?;
    [Alpn::Phone, Alpn::Files, Alpn::Page, Alpn::Pairing].into_iter().find(|alpn| alpn.as_bytes() == only)
}

/// Takes `stream` through TLS and the upgrade. `open` gives the configuration for what a client dials for, or nothing while that
/// is closed; then the socket is closed without an answer.
pub(crate) async fn enter(
    stream: Cut<TcpStream>,
    stranger: &Stranger,
    hello_by: mixdog_rt::time::Instant,
    open: impl FnOnce(Alpn) -> Option<Arc<ServerConfig>>,
    proved: impl FnOnce(&PublicKey),
    limits: &Limits,
    core_version: &str,
) -> Result<Entered, Refused> {
    let hello = LazyConfigAcceptor::new(Acceptor::default(), stream);
    let start = mixdog_rt::time::timeout_at(hello_by, hello).await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
    stranger.reached(Progress::Hello);
    let alpn = wanted(&start.client_hello()).ok_or(Refused::Closed)?;
    let config = open(alpn).ok_or(Refused::Closed)?;
    let stream = match start.into_stream(config).into_fallible().await {
        Ok(stream) => stream,
        Err((error, stream)) => {
            part(stream).await;
            return Err(error.into());
        }
    };
    stranger.reached(Progress::Handshake);
    let key = tls::peer(stream.get_ref().1, alpn)?.into_key();
    if alpn != Alpn::Pairing {
        stranger.proved();
        proved(&key);
    }
    match alpn {
        Alpn::Phone => {
            let screen = Screen { core_version: Some(core_version) };
            let (read, write) = accept_stream(stream, screen, bounded(limits.max_inbound_frame_bytes as usize)).await.map_err(Box::new)?;
            Ok(Entered::Phone { key, read, write })
        }
        Alpn::Page => Ok(Entered::Page { key, stream: Box::new(stream) }),
        Alpn::Files => Ok(Entered::Files { key, stream: Box::new(stream) }),
        Alpn::Pairing => {
            let screen = Screen { core_version: None };
            let config = Some(bounded(MAX_MESSAGE_BYTES));
            let (read, write) = tokio::io::split(stream);
            let stream = tokio::io::join(read.take(PAIRING_BYTES), write);
            let socket = tokio_tungstenite::accept_hdr_async_with_config(stream, screen, config).await.map_err(Box::new)?;
            Ok(Entered::Pairing { key, socket: Box::new(socket) })
        }
    }
}

/// Lets go of a client that TLS has just told why it is refused, as a phone that was removed. It has not waited for the verdict and may
/// have sent its request already. A socket that is closed with something unread is reset, and on Windows a reset takes back what the
/// client has not read yet, which is that reason. So the rest is read first, for a moment.
async fn part(mut stream: Cut<TcpStream>) {
    const PATIENCE: Duration = Duration::from_secs(1);
    const MOST: usize = 64 * 1024;
    let parting = async {
        let _ = stream.shutdown().await;
        let (mut heard, mut dropped) = (0, [0_u8; 4096]);
        while heard < MOST {
            match stream.read(&mut dropped).await {
                Ok(0) | Err(_) => break,
                Ok(more) => heard += more,
            }
        }
    };
    let _ = mixdog_rt::time::timeout(PATIENCE, parting).await;
}

fn bounded(longest: usize) -> WebSocketConfig {
    WebSocketConfig::default().max_message_size(Some(longest)).max_frame_size(Some(longest))
}

/// The rules of the upgrade (`mixdog_reach_wire::contract`).
struct Screen<'a> {
    /// The version a paired phone is told, and with it that the phone has to name its contract. A pairing has neither.
    core_version: Option<&'a str>,
}

impl Callback for Screen<'_> {
    fn on_request(self, request: &Request, mut response: Response) -> Result<Response, ErrorResponse> {
        if request.uri().path() != contract::UPGRADE_PATH {
            return Err(refusal(StatusCode::NOT_FOUND, String::new()));
        }
        // Only a browser sends it, for a page that no phone of ours has.
        if request.headers().contains_key(header::ORIGIN) {
            return Err(refusal(StatusCode::FORBIDDEN, String::new()));
        }
        let Some(core_version) = self.core_version else { return Ok(response) };
        let version = HeaderValue::from_str(core_version).unwrap_or_else(|_| HeaderValue::from_static(""));
        if named_contract(request).map(contract::served) != Some(Served::Yes) {
            let body = serde_json::to_string(&UpgradeRequired::new(core_version)).unwrap_or_default();
            let mut refused = refusal(StatusCode::UPGRADE_REQUIRED, body);
            refused.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
            refused.headers_mut().insert(contract::CORE_VERSION_HEADER, version);
            return Err(refused);
        }
        response.headers_mut().insert(contract::CORE_VERSION_HEADER, version);
        Ok(response)
    }
}

/// The contract the request names, once and as a number.
fn named_contract(request: &Request) -> Option<u32> {
    let mut named = request.headers().get_all(contract::CONTRACT_HEADER).iter();
    let only = named.next().filter(|_| named.next().is_none())?;
    contract::read_contract(only.to_str().ok()?)
}

fn refusal(status: StatusCode, body: String) -> ErrorResponse {
    let length = HeaderValue::from(body.len());
    let mut response = ErrorResponse::new(Some(body));
    *response.status_mut() = status;
    response.headers_mut().insert(header::CONTENT_LENGTH, length);
    response.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("close"));
    response
}
