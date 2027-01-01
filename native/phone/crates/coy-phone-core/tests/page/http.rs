use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use coy_phone_core::PageWay;
use futures::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

use super::*;

async fn start() -> (Connection, PageWay, TcpListener) {
    let phone = computer(false, false).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let way = phone.open_page(port(&listener)).await.unwrap();
    let (mut probe, _) = listener.accept().await.unwrap();
    assert!(probe.read_u8().await.is_err());
    (phone, way, listener)
}

fn port(listener: &TcpListener) -> u16 {
    listener.local_addr().unwrap().port()
}

async fn browser(way: &PageWay) -> TcpStream {
    TcpStream::connect(("127.0.0.1", way.port())).await.unwrap()
}

fn auth(way: &PageWay) -> String {
    let basic = STANDARD.encode(format!("{}:{}", way.user(), way.password()));
    format!("Proxy-Authorization: Basic {basic}\r\n")
}

async fn through(socket: &mut TcpStream, end: &[u8]) -> String {
    let mut bytes = Vec::new();
    timeout(Duration::from_secs(5), async {
        while !bytes.ends_with(end) {
            bytes.push(socket.read_u8().await.unwrap());
        }
    })
    .await
    .unwrap_or_else(|_| panic!("waiting for {end:?} after {:?}", String::from_utf8_lossy(&bytes)));
    String::from_utf8(bytes).unwrap()
}

async fn headers(socket: &mut TcpStream) -> String {
    through(socket, b"\r\n\r\n").await.to_ascii_lowercase()
}

async fn say(socket: &mut TcpStream, text: &str) {
    socket.write_all(text.as_bytes()).await.unwrap();
}

async fn accepted(site: &TcpListener) -> TcpStream {
    timeout(Duration::from_secs(5), site.accept()).await.unwrap().unwrap().0
}

#[tokio::test]
async fn every_request_needs_the_password_and_no_foreign_host_gets_through() {
    let (phone, way, site) = start().await;
    assert_eq!(way.user(), "coy");
    assert_eq!(way.password().len(), 32);
    assert!(way.password().bytes().all(|b| b.is_ascii_hexdigit()));
    let other = phone.open_page(port(&site)).await.unwrap();
    drop(accepted(&site).await);
    assert_ne!(way.password(), other.password());
    assert_ne!(way.realm(), other.realm(), "nobody can know beforehand under which name a proxy asks");
    let mut client = browser(&way).await;
    for credentials in [String::new(), auth(&other)] {
        say(&mut client, &format!("GET http://localhost:{}/ HTTP/1.1\r\nHost: localhost\r\n{credentials}\r\n", port(&site))).await;
        let reply = headers(&mut client).await;
        let asks = format!("proxy-authenticate: basic realm=\"{}\"", way.realm().to_lowercase());
        assert!(reply.starts_with("http/1.1 407") && reply.contains(&asks) && reply.contains("content-length: 0"));
        assert!(!reply.contains("connection: close"));
    }
    let basic = auth(&way);
    for host in ["localhost.example", "notlocalhost", "192.168.1.1", "[::2]", "foo@localhost"] {
        say(&mut client, &format!("GET http://{host}:{}/ HTTP/1.1\r\nHost: {host}\r\n{basic}\r\n", port(&site))).await;
        assert!(headers(&mut client).await.starts_with("http/1.1 403"));
    }
    assert!(timeout(Duration::from_millis(80), site.accept()).await.is_err());
    for (host, port, status, why) in [("[::1]", 1, 403, "own"), ("127.42.3.4", 2, 502, "failed"), ("0.0.0.0", 3, 502, "nobody")] {
        say(&mut client, &format!("GET http://{host}:{port}/ HTTP/1.1\r\nHost: {host}\r\n{basic}\r\n")).await;
        let reply = headers(&mut client).await;
        assert!(reply.starts_with(&format!("http/1.1 {status}")) && reply.contains(&format!("coy-page: {why}")), "{reply}");
    }
    say(&mut client, "POST http://localhost/ HTTP/1.1\r\nHost: localhost\r\nContent-Length: 3\r\n\r\nabc").await;
    let reply = headers(&mut client).await;
    assert!(reply.contains("407") && reply.contains("connection: close"));
}

#[tokio::test]
async fn one_browser_connection_visits_two_ports_and_knows_when_there_is_no_body() {
    let (_phone, way, first) = start().await;
    let second = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut client = browser(&way).await;
    let basic = auth(&way);
    let get = |method, site: &TcpListener| {
        format!("{method} http://demo.localhost:{}/a?q=2 HTTP/1.1\r\nHost: Demo.Localhost\r\n{basic}Proxy-Connection: keep-alive\r\n\r\n", port(site))
    };
    say(&mut client, &get("HEAD", &first)).await;
    let mut a = accepted(&first).await;
    let request = headers(&mut a).await;
    assert!(request.starts_with("head /a?q=2 http/1.1") && request.contains("host: demo.localhost") && !request.contains("proxy-"), "{request}");
    say(&mut a, "HTTP/1.1 200 OK\r\nContent-Length: 88\r\n\r\n").await;
    assert!(headers(&mut client).await.contains("content-length: 88"));
    say(&mut client, &get("GET", &second)).await;
    let mut b = accepted(&second).await;
    assert!(headers(&mut b).await.starts_with("get /a"));
    say(&mut b, "HTTP/1.1 204 No Content\r\n\r\n").await;
    assert!(headers(&mut client).await.contains("204"));
    say(&mut client, &get("GET", &first)).await;
    assert!(headers(&mut a).await.starts_with("get /a"));
    say(&mut a, "HTTP/1.1 304 Not Modified\r\nContent-Length: 99\r\n\r\n").await;
    assert!(headers(&mut client).await.contains("304"));
    say(&mut client, &get("GET", &second)).await;
    headers(&mut b).await;
    say(&mut b, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nbye").await;
    b.shutdown().await.unwrap();
    let reply = headers(&mut client).await;
    assert!(reply.starts_with("http/1.1 200"));
    let mut body = Vec::new();
    timeout(Duration::from_secs(5), client.read_to_end(&mut body)).await.unwrap().unwrap();
    // Hyper frames the same bytes as chunks for an HTTP/1.1 browser.
    if reply.contains("transfer-encoding: chunked") {
        assert_eq!(body, b"3\r\nbye\r\n0\r\n\r\n");
    } else {
        assert_eq!(body, b"bye");
    }
}

#[tokio::test]
async fn continue_chunked_and_a_first_event_while_the_second_waits() {
    let (_phone, way, site) = start().await;
    let mut client = browser(&way).await;
    let post = format!("POST http://localhost:{}/ HTTP/1.1\r\nHost: localhost\r\n{}", port(&site), auth(&way));
    say(&mut client, &format!("{post}Expect: 100-continue\r\nContent-Length: 4\r\n\r\n")).await;
    let mut server = accepted(&site).await;
    assert!(headers(&mut server).await.contains("content-length: 4"));
    say(&mut server, "HTTP/1.1 100 Continue\r\n\r\n").await;
    assert!(headers(&mut client).await.contains("100 continue"));
    say(&mut client, "body").await;
    assert_eq!(through(&mut server, b"body").await, "body");
    say(&mut server, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await;
    assert!(through(&mut client, b"ok").await.contains("200 OK"));
    say(&mut client, &format!("{post}Transfer-Encoding: chunked\r\n\r\n4\r\nmore\r\n0\r\n\r\n")).await;
    assert!(headers(&mut server).await.contains("chunked"));
    assert!(through(&mut server, b"0\r\n\r\n").await.contains("more"));
    say(&mut server, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n9\r\ndata: a\n\n\r\n").await;
    assert!(headers(&mut client).await.contains("text/event-stream"));
    through(&mut client, b"data: a\n\n").await;
    say(&mut server, "9\r\ndata: b\n\n\r\n0\r\n\r\n").await;
    assert!(through(&mut client, b"0\r\n\r\n").await.contains("data: b"));
}

async fn tunnel(way: &PageWay, site: &TcpListener) -> TcpStream {
    let mut client = browser(way).await;
    say(&mut client, &format!("CONNECT localhost:{} HTTP/1.1\r\nHost: localhost\r\n{}\r\n", port(site), auth(way))).await;
    client
}

#[tokio::test]
async fn a_websocket_over_connect_and_an_absolute_upgrade_both_end_with_the_way() {
    let (_phone, way, site) = start().await;
    let mut client = tunnel(&way, &site).await;
    assert!(headers(&mut client).await.contains("200"));
    let server = accepted(&site).await;
    let (near, far) = tokio::join!(tokio_tungstenite::client_async("ws://localhost/chat", client), tokio_tungstenite::accept_async(server));
    let (mut near, mut far) = (near.unwrap().0, far.unwrap());
    let text = Message::text("hello");
    near.send(text.clone()).await.unwrap();
    let got = far.next().await.unwrap().unwrap();
    far.send(got).await.unwrap();
    assert_eq!(near.next().await.unwrap().unwrap(), text);
    let mut client = browser(&way).await;
    let upgrade = "Connection: Upgrade\r\nUpgrade: echo\r\n\r\n";
    say(&mut client, &format!("GET http://localhost:{}/chat HTTP/1.1\r\nHost: localhost\r\n{}{upgrade}X", port(&site), auth(&way))).await;
    let mut server = accepted(&site).await;
    assert!(headers(&mut server).await.starts_with("get /chat"));
    say(&mut server, &format!("HTTP/1.1 101 Switching Protocols\r\n{upgrade}Y")).await;
    assert!(headers(&mut client).await.contains("101"));
    assert_eq!(client.read_u8().await.unwrap(), b'Y');
    assert_eq!(server.read_u8().await.unwrap(), b'X');
    let port = way.port();
    drop(way);
    timeout(Duration::from_secs(3), async {
        assert!(client.read_u8().await.is_err());
        assert!(server.read_u8().await.is_err());
        assert!(!matches!(near.next().await, Some(Ok(_))));
        assert!(!matches!(far.next().await, Some(Ok(_))));
        assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn an_idle_connection_yields_to_a_waiter_but_a_tunnel_does_not() {
    let (_phone, way, site) = start().await;
    let mut idle = browser(&way).await;
    say(&mut idle, &format!("GET http://localhost:{}/ HTTP/1.1\r\nHost: localhost\r\n{}\r\n", port(&site), auth(&way))).await;
    let mut server = accepted(&site).await;
    headers(&mut server).await;
    say(&mut server, "HTTP/1.1 204 No Content\r\n\r\n").await;
    headers(&mut idle).await;
    let mut live = Vec::new();
    for _ in 0..24 {
        let mut client = tunnel(&way, &site).await;
        assert!(headers(&mut client).await.contains("200"));
        live.push((client, accepted(&site).await));
    }
    assert!(timeout(Duration::from_secs(5), server.read_u8()).await.unwrap().is_err());
    let mut next = tunnel(&way, &site).await;
    assert!(timeout(Duration::from_millis(150), site.accept()).await.is_err());
    drop(live.pop());
    let _site = accepted(&site).await;
    assert!(headers(&mut next).await.contains("200"));
}

#[tokio::test]
async fn chromium_retries_connect_on_the_challenged_socket() {
    let (_phone, way, site) = start().await;
    let mut client = browser(&way).await;
    let connect = format!("CONNECT localhost:{} HTTP/1.1\r\nHost: localhost\r\n", port(&site));
    say(&mut client, &format!("{connect}\r\n")).await;
    let reply = headers(&mut client).await;
    assert!(reply.contains("407") && !reply.contains("connection: close"));
    say(&mut client, &format!("{connect}{}\r\nX", auth(&way))).await;
    assert!(headers(&mut client).await.contains("200"));
    assert_eq!(accepted(&site).await.read_u8().await.unwrap(), b'X');
}

#[tokio::test]
async fn only_the_probe_races_another_address_when_the_computer_is_slow() {
    let alternative = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let phone = paired(false, false, Some(alternative.local_addr().unwrap())).await;
    let site = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (tell, mut calls) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((socket, _)) = alternative.accept().await {
            let Ok(start) = LazyConfigAcceptor::new(rustls::server::Acceptor::default(), socket).await else { continue };
            if start.client_hello().alpn().unwrap().next() == Some(Alpn::Page.as_bytes()) {
                let _ = tell.send(());
            }
        }
    });
    let way = phone.open_page(port(&site)).await.unwrap();
    drop(accepted(&site).await);
    assert_eq!(timeout(Duration::from_secs(2), calls.recv()).await.unwrap(), Some(()));
    for _ in 0..3 {
        let mut client = tunnel(&way, &site).await;
        assert!(headers(&mut client).await.contains("200"));
        drop(accepted(&site).await);
    }
    assert!(calls.try_recv().is_err());
}

#[tokio::test]
async fn what_a_browser_asks_for_at_once_all_arrives_though_the_computer_lets_few_in_at_a_time() {
    // A second address makes the computer slow.
    let nobody = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let phone = paired(false, false, Some(nobody.local_addr().unwrap())).await;
    let site = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let way = phone.open_page(port(&site)).await.unwrap();
    drop(accepted(&site).await);
    let asked = futures::future::join_all((0..12).map(|_| async {
        let mut client = tunnel(&way, &site).await;
        headers(&mut client).await
    }));
    for reply in asked.await {
        assert!(reply.contains("200"), "{reply}");
    }
}
