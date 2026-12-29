use super::*;
use mixdog_app_protocol::limits::Limits;
use mixdog_app_server_client::{
    Connector, Target,
    discovery::Endpoint,
    ws::{FixedEndpoint, WsConnector},
};
use mixdog_app_server_transport::{
    ConnectionHub, Transport,
    websocket::{BearerAuth, EngineTokens, ListenerOrigin, WebSocketListener},
};

fn configured() -> Registry {
    Registry { browsers: vec![BrowserLinkStatus { browser: Browser::Chrome, on: true, found: true, joined: 0 }], ..Default::default() }
}
fn params() -> BrowserLinkJoinParams {
    BrowserLinkJoinParams { browser: Browser::Chrome, version: "1.0.0".into(), protocol: PROTOCOL }
}
fn offered() -> HostBrowserLinkOfferParams {
    HostBrowserLinkOfferParams { page_id: "a".repeat(32), url: "https://A.test:443/path?private".into(), title: "Page".into() }
}
fn door() -> CoreDoor {
    let hub = ConnectionHub::new(Limits::default()).unwrap();
    let door = CoreDoor::new(Outgoing::new());
    door.open(1234, EngineTokens::new(hub.clone()), hub);
    door
}

#[tokio::test]
async fn token_opens_exactly_one_socket() {
    mixdog_rt::testing::tokens();
    let hub = ConnectionHub::new(Limits::default()).unwrap();
    let tokens = EngineTokens::new(hub.clone());
    let auth = BearerAuth::new("local").with_engines(tokens.clone());
    let mut listener = WebSocketListener::bind("127.0.0.1:0".parse().unwrap(), hub.clone(), auth, ListenerOrigin::Loopback).await.unwrap();
    let port = listener.local_addr().port();
    let door = CoreDoor::new(Outgoing::new());
    door.open(port, tokens, hub);
    let mut registry = configured();
    let ticket = registry.join(&door, params()).unwrap();
    let connector = WsConnector::new(Arc::new(FixedEndpoint(Endpoint { port, token: ticket.token })));
    let target = Target { id: "local".into() };
    let _client = connector.open(&target).await.unwrap();
    let _first = listener.accept().await.unwrap();
    assert!(connector.open(&target).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn eight_tickets_wait_but_claimed_hosts_do_not_expire() {
    let door = door();
    let mut registry = configured();
    let first = registry.join(&door, params()).unwrap();
    assert!(registry.claim(ConnectionId(1), &json!(first.host_id)));
    assert!(!registry.claim(ConnectionId(2), &json!(first.host_id)));
    let mut id = Value::Null;
    for _ in 0..8 {
        id = json!(registry.join(&door, params()).unwrap().host_id);
    }
    assert!(registry.join(&door, params()).is_err());
    tokio::time::advance(LIFETIME).await;
    assert!(!registry.claim(ConnectionId(2), &id));
    assert_eq!(registry.hosts.len(), 1);
    assert_eq!(registry.list()["browsers"][0]["joined"], 1);
    assert!(registry.join(&door, params()).is_ok());
}

#[test]
fn offers_are_scoped_to_the_connection_and_revoked_at_switch_off() {
    let door = door();
    let mut registry = configured();
    let a = ConnectionId(1);
    let b = ConnectionId(2);
    assert!(!registry.offer(a, offered()));
    for from in [a, b] {
        let ticket = registry.join(&door, params()).unwrap();
        assert!(registry.claim(from, &json!(ticket.host_id)));
        assert!(registry.offer(from, offered()));
    }
    let rows = registry.list();
    assert_ne!(rows["offers"][0]["offerId"], rows["offers"][1]["offerId"]);
    assert_eq!(rows["offers"][0]["origin"], "https://a.test");
    assert!(!rows.to_string().contains("private"));
    let pending = registry.offers[1].clone();
    registry.remove(a, Some(&pending.page));
    assert!(!pending.revoked.is_cancelled());
    registry.browsers[0].on = false;
    assert!(!registry.offer(a, offered()));
    assert!(registry.join(&door, params()).is_err());
    registry.remove(b, None);
    assert!(pending.revoked.is_cancelled());
    assert!(registry.offers.is_empty());
}
