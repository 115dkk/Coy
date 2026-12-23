//! What a phone that came through the gateway sent before it was shut out: nothing of it starts afterwards. Other clients keep Node's
//! rule (`dispatch.rs`), where a queued call starts although its client has left.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use mixdog_core_api::Reply;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_api::mock::MockConnection;
use mixdog_core_api::mock::MockLimits;
use mixdog_protocol::Origin;
use mixdog_rt::CancellationToken;
use serde_json::json;

use super::Client;
use super::Rig;
use super::VERSION;
use super::settle;

#[tokio::test(start_paused = true)]
async fn a_phones_waiting_call_does_not_start_once_its_connection_is_closing() {
    let rig = Rig::gated(&["project"]);
    let reads = Arc::new(AtomicUsize::new(0));
    rig.core.mock.directory().insert(ThreadId::from("t1")).set_handler({
        let reads = Arc::clone(&reads);
        Arc::new(move |_| {
            reads.fetch_add(1, Ordering::SeqCst);
            Ok(Reply::Value(json!({ "via": "thread" })))
        })
    });
    // Once the phone has not answered the close yet, and once its connection is gone.
    for (id, gone) in [(1, false), (2, true)] {
        let closed = CancellationToken::new();
        let wire = Arc::new(MockConnection::new(ConnectionId(id), MockLimits::default()));
        rig.origins.lock().unwrap().insert(ConnectionId(id), Origin::Relay);
        let phone = Client { handle: rig.server.open_gateway(ConnectionId(id), wire.clone(), None, closed.clone()), wire };
        phone.initialize(VERSION, json!({}));
        phone.request(1, "thread/read", json!({ "threadId": "t1" }));
        closed.cancel();
        let kept = (!gone).then_some(phone);
        settle().await;
        assert_eq!(reads.load(Ordering::SeqCst), 0, "gone: {gone}");
        drop(kept);
    }
    let other = rig.ready(3, json!({}));
    other.request(1, "thread/read", json!({ "threadId": "t1" }));
    assert_eq!(other.response(1).await["result"], json!({ "via": "thread" }), "the lane serves the next client");
}
