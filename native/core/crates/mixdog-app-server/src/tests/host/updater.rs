use std::sync::Arc;

use mixdog_app_protocol::limits::Limits;
use mixdog_app_protocol::v2::host::{PowerEvent, UiOpenBrowser};
use mixdog_app_server_transport::ConnectionHub;
use mixdog_app_server_transport::relay::{RelayEndpoint, RelayOut, open_relay};
use mixdog_core_api::ids::{ConnectionId, Method, ThreadId};
use mixdog_core_api::{HostCapability, HostChannel};
use mixdog_core_base::state::SectionFeedState;
use mixdog_core_domains::domains::host::{BrowserSurfaces, HostService, NotificationClicks, PowerSink, RemoteBridge, RemoteTarget, ScreenEvents};
use mixdog_protocol::SectionName;
use serde_json::{Value, json};

use super::super::{Client, Rig, VERSION, wire};
use super::claimed_serving;

const COMMAND: Method = Method("host/update/command");

struct Quiet;

impl BrowserSurfaces for Quiet {
    fn requested(&self, _: UiOpenBrowser) {}
}
impl NotificationClicks for Quiet {
    fn clicked(&self, _: &ThreadId) {}
}
impl PowerSink for Quiet {
    fn power(&self, _: PowerEvent) {}
}
impl RemoteBridge for Quiet {
    fn set_target(&self, _: Option<RemoteTarget>) {}
}
impl ScreenEvents for Quiet {
    fn displays_changed(&self) {}
    fn indicator_stopped(&self, _: &str) {}
}

fn reports(rig: &Rig) -> (Arc<HostService>, Arc<SectionFeedState>) {
    let app = Arc::new(SectionFeedState::new(rig.core.mock.app().clone()));
    let quiet = Arc::new(Quiet);
    let service = HostService::new(app.clone(), quiet.clone(), quiet.clone(), quiet.clone(), quiet.clone(), quiet, Arc::default());
    let outgoing = rig.outgoing.clone();
    assert!(service.bind_updater(move |id| outgoing.serves_method_of(id, HostCapability::Updater, COMMAND)).is_ok());
    rig.core.serve(service.clone());
    (service, app)
}

fn report(desktop: &Client, state: &Value) {
    desktop.send(json!({ "method": "host/update/report", "params": { "state": state } }));
}

async fn receive(phone: &mut RelayEndpoint) -> Value {
    let Some(RelayOut::Text(bytes)) = mixdog_rt::time::timeout(wire::DEADLINE, phone.recv()).await.expect("relay frame") else {
        panic!("expected a text frame");
    };
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn the_phone_sees_the_current_updater_in_the_snapshot_then_live_until_it_disconnects() {
    let rig = Rig::new();
    let (service, app) = reports(&rig);
    let old = claimed_serving(&rig, 10, "old", json!({ "updater": true }), None).await;
    let offered = json!({ "stand": "offered", "version": "1.4.7" });
    report(&old, &offered);

    let hub = ConnectionHub::new(Limits::default()).unwrap();
    let (mut connection, mut phone) = open_relay(&hub, "phone".into()).unwrap();
    rig.origins.lock().unwrap().insert(connection.id, connection.origin.origin());
    let handle = rig.server.open(connection.id, Arc::new(connection.sink.clone()));
    let info = json!({ "name": "test", "version": VERSION, "kind": "phone" });
    for (id, method, params) in [(0, "initialize", json!({ "clientInfo": info })), (1, "app/subscribe", json!({}))] {
        phone.send_text(json!({ "id": id, "method": method, "params": params }).to_string()).await.unwrap();
        handle.on_message(connection.inbound.recv().await.unwrap());
        assert!(receive(&mut phone).await.get("result").is_some());
    }
    let snapshot = receive(&mut phone).await;
    assert_eq!(snapshot["method"], "app/snapshot");
    assert_eq!(snapshot["params"]["sections"], json!([{ "section": "update", "key": null, "revision": 1, "value": offered }]));

    // The method table and decoder must let a paired phone's stop reach the update domain.
    let stop = mixdog_core_base::support::testing::with_op(json!({ "action": "stop" }), 1);
    phone.send_text(json!({ "id": 3, "method": "update/desktop/command", "params": stop }).to_string()).await.unwrap();
    handle.on_message(connection.inbound.recv().await.unwrap());
    assert_eq!(receive(&mut phone).await["result"], json!({ "method": "update/desktop/command", "params": stop }));

    let new = claimed_serving(&rig, 11, "new", json!({ "updater": true }), Some(&[COMMAND.as_str()])).await;
    let other = claimed_serving(&rig, 12, "other", json!({ "updater": true }), Some(&[])).await;
    report(&other, &offered);
    let out = rig.outgoing.clone();
    let call = tokio::spawn(async move { out.request(HostCapability::Updater, COMMAND, json!({ "action": "install" })).await });
    let request = new.frames(1).await.remove(0).body;
    assert_eq!(request["method"], COMMAND.as_str());
    assert!(old.drain().is_empty() && other.drain().is_empty());
    new.send(json!({ "id": request["id"], "result": { "ok": true } }));
    assert_eq!(call.await.unwrap().unwrap(), json!({ "ok": true }));
    let ready = json!({ "stand": "ready", "version": "1.4.7", "waitsFor": "tasks", "tasks": 2 });
    report(&new, &ready);
    let live = receive(&mut phone).await;
    assert_eq!(live["method"], SectionName::Update.notification_method());
    assert_eq!(live["params"], json!({ "section": "update", "key": null, "revision": 2, "value": ready }));

    // The mock core does not run the daemon's connection owners, so deliver each close after the server unregisters the claim.
    report(&old, &offered);
    drop(old);
    service.connection_closed(ConnectionId(10));
    handle.on_message(serde_json::from_value(json!({ "method": "host/update/report", "params": { "state": offered } })).unwrap());
    assert_eq!(app.current(SectionName::Update, None), Some((2, mixdog_core_base::state::change_of(&ready))));
    drop(new);
    service.connection_closed(ConnectionId(11));
    assert_eq!(app.current(SectionName::Update, None), None);
    let gone = receive(&mut phone).await;
    assert_eq!(gone["method"], SectionName::Update.notification_method());
    assert_eq!(gone["params"], json!({ "section": "update", "key": null, "revision": 3, "removed": true }));

    handle.on_message(serde_json::from_value(json!({ "id": 2, "method": "app/subscribe", "params": {} })).unwrap());
    assert!(receive(&mut phone).await.get("result").is_some());
    assert_eq!(receive(&mut phone).await["params"]["sections"], json!([]));
}
