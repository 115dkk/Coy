//! Sockets that say nothing, over a real loopback listener: they keep no client out.

use crate::common;

use std::time::Duration;

use common::install_rt;
use common::small_limits;
use mixdog_app_protocol::limits::Limits;
use mixdog_app_server_transport::ConnectionHub;
use mixdog_app_server_transport::Transport;
use mixdog_app_server_transport::websocket::BearerAuth;
use mixdog_app_server_transport::websocket::ListenerOrigin;
use mixdog_app_server_transport::websocket::WebSocketListener;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// More than the hub lets wait, and more than all connections it may have.
const CROWD: usize = 200;

#[tokio::test]
async fn sockets_that_say_nothing_keep_no_client_out() {
    install_rt();
    let hub = ConnectionHub::new(Limits { max_connections: 2, ..small_limits() }).unwrap();
    let auth = BearerAuth::new("token");
    let mut listener = WebSocketListener::bind("127.0.0.1:0".parse().unwrap(), hub.clone(), auth, ListenerOrigin::Loopback).await.unwrap();
    let address = listener.local_addr();
    let mut silent = Vec::new();
    for _ in 0..CROWD {
        silent.push(TcpStream::connect(address).await.unwrap());
    }
    let mut request = format!("ws://{address}/rpc").into_client_request().unwrap();
    request.headers_mut().insert("authorization", "Bearer token".parse().unwrap());
    let client = tokio_tungstenite::client_async(request, TcpStream::connect(address).await.unwrap());
    let _client = timeout(Duration::from_secs(10), client).await.expect("an answer").expect("let in");
    let _served = listener.accept().await.expect("listener open");

    // The one that has waited longest has gone, the last one still waits, and no more are kept than the hub lets wait.
    let ended = timeout(Duration::from_secs(10), silent[0].read(&mut [0; 1])).await.expect("its end");
    assert!(ended.map_or(true, |bytes| bytes == 0));
    assert!(timeout(Duration::from_millis(50), silent[CROWD - 1].read(&mut [0; 1])).await.is_err());
    for _ in 0..1000 {
        if hub.len() <= 65 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(hub.len() <= 65, "{} sockets", hub.len());
}
