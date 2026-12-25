/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Coy: this file is not in the release.

//! `cargo test -p servo-net`, in the folder above `vendor`. One test, because the rule is set once for the whole process.

mod scaffold;

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use crossbeam_channel::unbounded;
use http_body_util::{BodyExt, Empty};
use net::address_rule::{set_address_rule, try_to_connect};
use net::async_runtime::{init_async_runtime, spawn_blocking_task};
use net::connector::{
    CACertificates, CertificateErrorOverrideManager, create_http_client, create_tls_config,
};
use net::embedder::NetToEmbedderMsg;
use net::fetch::methods::WebSocketChannel;
use net_traits::request::{RequestMode, ServiceWorkersMode};
use profile_traits::generic_callback::GenericCallback;
use servo_base::generic_channel::lazy_callback;
use servo_config::prefs::{self, Preferences};
use servo_url::ServoUrl;
use url::Url;

const SOON: Duration = Duration::from_secs(10);

/// A server that says what it was sent, once for each connection.
fn listens(address: &str) -> (u16, Receiver<String>) {
    let listener = TcpListener::bind((address, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tell, heard) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            stream.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
            let mut said = [0; 1024];
            let length = stream.read(&mut said).unwrap_or(0);
            tell.send(String::from_utf8_lossy(&said[..length]).into_owned()).unwrap();
        }
    });
    (port, heard)
}

fn tries(address: &str) -> Result<(), String> {
    try_to_connect(&Url::parse(address).unwrap()).map_err(|error| format!("{error:?}"))
}

/// Loads an address as a page's picture and as its web socket, by all of Servo's own way there. The server speaks neither, so an error is all that
/// ever comes back: whether somebody came only the server knows.
fn loads(host: &str) {
    let (embedder, messages) = unbounded();
    // Nobody answers in place of the server.
    std::thread::spawn(move || messages.iter().for_each(drop::<NetToEmbedderMsg>));
    let mut context = scaffold::context(embedder);
    let url = format!("http://{host}/");
    scaffold::load(scaffold::request(&url).mode(RequestMode::NoCors), &context);
    // The page's end of the socket. It goes only after the load, or that would be over at once.
    let (page, actions) = lazy_callback();
    let events = GenericCallback::new(|_| {}).unwrap();
    let socket = WebSocketChannel::new(events, Some(actions));
    context.websocket_chan = Some(Arc::new(parking_lot::Mutex::new(socket)));
    let mode = RequestMode::WebSocket {
        protocols: Vec::new(),
        original_url: ServoUrl::parse(&format!("ws://{host}/")).unwrap(),
    };
    let request = scaffold::request(&url)
        .mode(mode)
        .service_workers_mode(ServiceWorkersMode::None);
    scaffold::load(request, &context);
    drop(page);
}

/// Loads an address as Servo does, through a proxy that stands on this computer. Nothing that comes of it is a page: the proxy hangs up.
fn loads_through_a_proxy(port: u16, address: &str) -> String {
    prefs::set(Preferences {
        network_http_proxy_uri: format!("http://127.0.0.1:{port}"),
        network_http_no_proxy: String::new(),
        ..Preferences::default()
    });
    let manager = CertificateErrorOverrideManager::new();
    let client = create_http_client(create_tls_config(CACertificates::Default, false, manager));
    let body = Empty::new().map_err(|_| unreachable!()).boxed();
    let request = http::Request::get(address).body(body).unwrap();
    let answer = spawn_blocking_task(async move { client.request(request).await });
    format!("{:?}", answer.unwrap_err())
}

#[test]
fn only_what_the_rule_lets_through_is_connected_to() {
    let (port, heard) = listens("127.0.0.1");
    // Not every system has IPv6.
    let six = TcpListener::bind("[::1]:0").is_ok().then(|| listens("::1"));
    let (allowed, heard_there) = listens("127.0.0.2");
    let mut addresses: Vec<_> = ["127.0.0.1", "localhost", "127.1", "[::ffff:127.0.0.1]"]
        .iter()
        .flat_map(|host| ["http", "ws"].map(|scheme| format!("{scheme}://{host}:{port}/")))
        .collect();
    if let Some((port, _)) = &six {
        addresses.push(format!("http://[::1]:{port}/"));
    }

    // Servo's loader of web sockets looks a written IPv6 address up as a name and finds none, and without IPv6 nothing connects to one.
    let finds_none = |address: &str| address.starts_with("ws://[") || address.contains('[') && six.is_none();
    for address in &addresses {
        assert_eq!(tries(address).is_err(), finds_none(address), "{address} without a rule: {:?}", tries(address));
    }
    while heard.recv_timeout(Duration::from_secs(1)).is_ok() {}
    if let Some((_, heard)) = &six {
        heard.recv_timeout(SOON).unwrap();
    }
    let _runtime = init_async_runtime();
    for host in ["127.0.0.1", "localhost"] {
        loads(&format!("{host}:{port}"));
        let came: Vec<_> = [heard.recv_timeout(SOON).unwrap(), heard.recv_timeout(SOON).unwrap()]
            .map(|said| said.to_lowercase().contains("upgrade: websocket"))
            .to_vec();
        assert_eq!(came, [false, true], "{host}: a load and then a web socket");
    }

    assert!(set_address_rule(|address| address == IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2))));
    assert!(!set_address_rule(|_| true), "a second rule takes the place of the first");
    if let Some((port, _)) = &six {
        addresses.push(format!("ws://[::1]:{port}/"));
    }
    for address in &addresses {
        assert!(tries(address).unwrap_err().contains("Refused"), "{address}: {:?}", tries(address));
    }
    for address in [format!("http://127.0.0.2:{allowed}/"), format!("ws://127.0.0.2:{allowed}/")] {
        assert_eq!(tries(&address), Ok(()), "{address}");
        heard_there.recv_timeout(SOON).unwrap();
    }
    for host in ["127.0.0.1", "localhost"] {
        loads(&format!("{host}:{port}"));
    }
    assert!(heard.recv_timeout(Duration::from_secs(1)).is_err(), "somebody came");
    if let Some((_, heard)) = &six {
        assert!(heard.try_recv().is_err(), "somebody came by IPv6");
    }

    // The proxy is where no page may connect, and is reached. What a page names is judged if it is an address.
    let (proxy, asked) = listens("127.0.0.1");
    for address in [format!("http://127.0.0.1:{port}/"), "http://[::1]/".into(), "http://192.168.0.1/".into()] {
        let error = loads_through_a_proxy(proxy, &address);
        assert!(error.contains("Refused"), "{address}: {error}");
    }
    assert!(asked.recv_timeout(Duration::from_secs(1)).is_err(), "the proxy was asked for an address of the house");
    for address in ["127.0.0.2:80", "localhost:80", "example.com:80"] {
        loads_through_a_proxy(proxy, &format!("http://{address}/"));
        let asked = asked.recv_timeout(SOON).unwrap();
        assert!(asked.starts_with(&format!("CONNECT {address} ")), "{asked}");
    }
}
