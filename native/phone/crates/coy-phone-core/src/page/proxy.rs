//! HTTP ends here. Hyper owns both sides' framing and hands back any bytes read ahead at an upgrade.

use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::sync::Arc;

use http_body_util::{BodyExt, Empty, combinators::UnsyncBoxBody};
use hyper::body::{Body, Bytes, Incoming};
use hyper::client::conn::http1 as client;
use hyper::header::{self, HeaderValue};
use hyper::server::conn::http1 as server;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, Uri, upgrade};
use hyper_util::rt::TokioIo;
use subtle::ConstantTimeEq;
use tokio::io::copy_bidirectional;
use tokio::net::TcpListener;

use super::{PageRefusal, Place, Proxy};

type Reply = Response<UnsyncBoxBody<Bytes, hyper::Error>>;

pub(super) async fn listen(listener: TcpListener, proxy: Arc<Proxy>) {
    while let Ok((socket, _)) = listener.accept().await {
        let _ = socket.set_nodelay(true);
        let peer = proxy.clone();
        proxy.run(async move {
            let service = service_fn(move |request| {
                let peer = peer.clone();
                async move { Ok::<_, Infallible>(peer.answer(request).await) }
            });
            let _ =
                server::Builder::new().preserve_header_case(true).auto_date_header(false).serve_connection(TokioIo::new(socket), service).with_upgrades().await;
        });
    }
}

fn empty(status: StatusCode) -> Reply {
    let mut response = Response::new(Empty::new().map_err(|never| match never {}).boxed_unsync());
    *response.status_mut() = status;
    if !status.is_success() {
        response.headers_mut().insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
    }
    response
}

fn refused(reason: PageRefusal) -> Reply {
    let mut response = empty(if reason == PageRefusal::Own { StatusCode::FORBIDDEN } else { StatusCode::BAD_GATEWAY });
    let why = match reason {
        PageRefusal::Nobody => "nobody",
        PageRefusal::Own => "own",
        PageRefusal::Unreachable => "unreachable",
        PageRefusal::TooOld => "too-old",
        PageRefusal::Failed => "failed",
    };
    response.headers_mut().insert("coy-page", HeaderValue::from_static(why));
    response
}

/// A bare port in code could be any number. A local address with a port names the computer's page.
pub fn in_code(code: &str) -> Option<String> {
    if code.contains(char::is_whitespace) {
        return None;
    }
    let (scheme, rest) = if let Some(rest) = code.strip_prefix("https://") {
        ("https", rest)
    } else if let Some(rest) = code.strip_prefix("http://") {
        ("http", rest)
    } else if ["localhost:", "127.0.0.1:", "[::1]:"].iter().any(|prefix| code.starts_with(prefix)) {
        ("http", code)
    } else {
        return None;
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    let address = format!("http://{host}/").parse().ok()?;
    destination(&address, false)?;
    let slash = if path.starts_with('/') { "" } else { "/" };
    Some(format!("{scheme}://{host}{slash}{path}"))
}

fn destination(uri: &Uri, connect: bool) -> Option<u16> {
    let authority = uri.authority()?;
    if authority.as_str().contains('@') || if connect { uri.scheme().is_some() } else { uri.scheme_str() != Some("http") } {
        return None;
    }
    let host = authority.host().to_ascii_lowercase();
    if !matches!(host.as_str(), "localhost" | "[::1]" | "0.0.0.0")
        && !host.ends_with(".localhost")
        && !host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
    {
        return None;
    }
    let port = match authority.port_u16() {
        Some(port) => port,
        None if !connect && authority.as_str().len() == host.len() => 80,
        None => return None,
    };
    (port != 0).then_some(port)
}

impl Proxy {
    fn authorized(&self, request: &Request<Incoming>) -> bool {
        let mut values = request.headers().get_all(header::PROXY_AUTHORIZATION).iter();
        let Some((scheme, value)) = values.next().and_then(|v| v.to_str().ok()).and_then(|v| v.split_once(' ')) else { return false };
        values.next().is_none() && scheme.eq_ignore_ascii_case("Basic") && bool::from(value.as_bytes().ct_eq(self.basic.as_bytes()))
    }

    async fn answer(self: &Arc<Self>, mut request: Request<Incoming>) -> Reply {
        if !self.authorized(&request) {
            let mut reply = empty(StatusCode::PROXY_AUTHENTICATION_REQUIRED);
            reply.headers_mut().extend(HeaderValue::from_str(&self.asks).ok().map(|asks| (header::PROXY_AUTHENTICATE, asks)));
            if !request.body().is_end_stream() {
                reply.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("close"));
            }
            return reply;
        }
        let connect = request.method() == Method::CONNECT;
        let Some(port) = destination(request.uri(), connect) else { return empty(StatusCode::FORBIDDEN) };
        if connect {
            let Place::Free(place) = self.pinned.pages.take(None).await else { unreachable!() };
            let mut site = match self.open(port).await {
                Ok(site) => site,
                Err(no) => return refused(no),
            };
            let browser = upgrade::on(request);
            self.run(async move {
                let _place = place;
                if let Ok(browser) = browser.await {
                    let _ = copy_bidirectional(&mut TokioIo::new(browser), &mut site).await;
                }
            });
            return empty(StatusCode::OK);
        }
        request.headers_mut().remove(header::PROXY_AUTHORIZATION);
        request.headers_mut().remove("proxy-connection");
        let path = request.uri().path_and_query().map_or("/", |path| path.as_str());
        let Ok(origin) = Uri::builder().path_and_query(path).build() else { return empty(StatusCode::BAD_REQUEST) };
        *request.uri_mut() = origin;
        self.forward(port, request).await.unwrap_or_else(refused)
    }

    async fn forward(self: &Arc<Self>, port: u16, mut request: Request<Incoming>) -> Result<Reply, PageRefusal> {
        use PageRefusal::Failed;
        let browser = upgrade::on(&mut request);
        let upgrading = request.headers().contains_key(header::UPGRADE);
        loop {
            // An upgraded connection takes its place with it until the last byte, not just to the 101.
            let mut tunnel = None;
            let wanted = (!upgrading).then_some((&self.owner, port));
            let mut send = match self.pinned.pages.take(wanted).await {
                Place::Reuse(mut send) => {
                    if send.ready().await.is_err() {
                        continue;
                    }
                    send
                }
                Place::Free(place) => {
                    let site = self.open(port).await?;
                    let (mut send, drive) = client::Builder::new().preserve_header_case(true).handshake(TokioIo::new(site)).await.map_err(|_| Failed)?;
                    let place = Arc::new(place);
                    if upgrading {
                        tunnel = Some(place.clone());
                    }
                    self.run(async move {
                        let _place = place;
                        let _ = drive.with_upgrades().await;
                    });
                    send.ready().await.map_err(|_| Failed)?;
                    send
                }
            };
            let mut response = match send.try_send_request(request).await {
                Ok(response) => response,
                Err(mut error) => {
                    // Only a request that never went out may be tried again.
                    request = error.take_message().ok_or(Failed)?;
                    continue;
                }
            };
            if response.status() == StatusCode::SWITCHING_PROTOCOLS {
                let place = tunnel.ok_or(Failed)?;
                let site = upgrade::on(&mut response);
                self.run(async move {
                    let _place = place;
                    if let Ok((browser, site)) = tokio::try_join!(browser, site) {
                        let _ = copy_bidirectional(&mut TokioIo::new(browser), &mut TokioIo::new(site)).await;
                    }
                });
            } else {
                let proxy = self.clone();
                self.run(async move {
                    if send.ready().await.is_ok() {
                        proxy.pinned.pages.keep(&proxy, port, send);
                    }
                });
            }
            return Ok(response.map(BodyExt::boxed_unsync));
        }
    }
}
