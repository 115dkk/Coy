//! Paired phones once they are in: how they are removed, how two connections of one phone go together, and what the core still
//! knows of a phone that was away.

use std::time::Duration;

use mixdog_core_api::ServerRequestSink as _;
use mixdog_core_api::ids::Method;
use mixdog_core_api::ids::ServerRequestId;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_api::server_request::PendingServerRequest;
use mixdog_reach::ReachError;
use mixdog_reach::state::Listening;
use mixdog_reach_wire::contract;
use mixdog_reach_wire::tls;
use mixdog_reach_wire::tls::Alpn;
use serde_json::json;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpStream;

use crate::bench::Bench;
use crate::bench::Given;
use crate::bench::Known;
use crate::bench::quick;
use crate::bench::read;
use crate::bench::until;
use crate::phone::CONTRACT;
use crate::phone::config;
use crate::phone::connect;
use crate::phone::open;
use crate::phone::secure;
use crate::phone::soon;
use crate::phone::upgrade;
use crate::phone::verdict;

/// The close codes a phone sees.
const NORMAL: u16 = 1000;
const GOING_AWAY: u16 = 1001;
const REMOVED: u16 = 1008;

async fn is_refused(bench: &Bench, phone: &Known) -> bool {
    match secure(bench.address(), config(&phone.key, bench.host, Alpn::Phone)).await {
        Ok(mut stream) => {
            let host = tls::peer(stream.get_ref().1, Alpn::Phone).unwrap();
            verdict(&mut stream).await.is_some_and(|error| tls::refused(&host, &error))
        }
        Err(_) => false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_phone_is_out_at_once_and_stays_out() {
    let (removed, kept) = (Known::new("a"), Known::new("b"));
    let bench = Bench::new(Given::knowing(&[&removed, &kept])).await;
    bench.listening().await;
    let mut out = connect(&bench, &removed).await;
    let mut other = connect(&bench, &kept).await;

    let state = bench.gateway.remove(&removed.id).await.unwrap();
    assert_eq!(state.phones.iter().map(|phone| phone.name.as_str()).collect::<Vec<_>>(), ["b"]);
    assert_eq!(out.end().await, Some(REMOVED));
    assert_eq!(bench.around.ended.lock().unwrap().as_slice(), std::slice::from_ref(&removed.id));
    assert!(is_refused(&bench, &removed).await);
    assert!(other.works().await, "the other phone hears nothing of it");
    assert!(!read(&bench.file()).unwrap().contains(&removed.id), "nor does a later start of the core let it in");
    assert_eq!(bench.gateway.remove(&removed.id).await, Err(ReachError::NoSuchPhone));
}

#[tokio::test]
async fn a_failed_removal_can_be_repeated() {
    after_disk_repair(true).await;
}

#[tokio::test]
async fn stopping_retries_a_failed_removal() {
    after_disk_repair(false).await;
}

#[allow(clippy::disallowed_methods, reason = "the test puts the original file back when the disk works again")]
async fn after_disk_repair(repeat: bool) {
    let phone = Known::new("a");
    let given = Given::knowing(&[&phone]);
    let secrets = given.secrets.clone();
    let bench = Bench::new(given).await;
    bench.listening().await;
    let folder = bench.file().parent().unwrap().to_owned();
    let aside = folder.with_extension("aside");
    std::fs::rename(&folder, &aside).unwrap();
    std::fs::write(&folder, "").unwrap();
    assert!(matches!(bench.gateway.remove(&phone.id).await, Err(ReachError::Storage(_))));
    let failed = serde_json::to_value(bench.gateway.read()).unwrap();
    std::fs::remove_file(&folder).unwrap();
    std::fs::rename(&aside, &folder).unwrap();
    if repeat {
        assert!(bench.gateway.remove(&phone.id).await.unwrap().problem.is_none());
        assert!(!read(&bench.file()).unwrap().contains(&phone.id));
    }
    bench.gateway.stop().await;
    let phones = Some(read(&bench.file()).unwrap());
    let mut again = Bench::new(Given { secrets, has_key: false, phones, ..Given::default() }).await;
    again.host = bench.host;
    again.listening().await;
    assert!(again.gateway.read().phones.is_empty());
    assert!(is_refused(&again, &phone).await);
    assert_eq!(failed["problem"]["reason"], "phonesUnwritten");
    assert!(!failed["problem"]["detail"].as_str().unwrap().is_empty());
}

/// A phone that does not listen, and so does not hear that it has to go, keeps neither its socket nor its place in the hub.
/// The phone does not wait for the verdict: its request is on the way when the gateway refuses it. A socket that is closed with that
/// unread is reset, and on Windows the reset takes the reason back.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_phone_hears_why_before_its_socket_ends() {
    let (known, stranger) = (Known::new("a"), Known::new("b"));
    let bench = Bench::new(Given::knowing(&[&known])).await;
    bench.listening().await;
    for _ in 0..5 {
        let mut stream = secure(bench.address(), config(&stranger.key, bench.host, Alpn::Phone)).await.unwrap();
        let host = tls::peer(stream.get_ref().1, Alpn::Phone).unwrap();
        // It may be too late for all of it.
        let _ = stream.write_all(&[b'x'; 16 * 1024]).await;
        let error = verdict(&mut stream).await.expect("a reason");
        assert!(tls::refused(&host, &error), "{error}");
        let (mut socket, _) = stream.into_inner();
        assert_eq!(soon("the end of the socket", socket.read(&mut [0; 1])).await.map_err(|error| error.kind()), Ok(0), "an end, no reset");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_phone_that_does_not_read_is_cut_off() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let rpc = connect(&bench, &phone).await;
    // Far more than the sockets between them hold, so the core's writer waits for the phone.
    let row = "x".repeat(200_000);
    bench.mock.mock_domain().set_handler(std::sync::Arc::new(move |_| Ok(mixdog_core_api::Reply::Value(json!({ "row": row })))));
    let mut rpc = rpc;
    for id in 1..60 {
        rpc.send(id, "project/list", json!({})).await;
    }
    mixdog_rt::time::sleep(Duration::from_millis(200)).await;
    bench.gateway.remove(&phone.id).await.unwrap();
    until("the end of its connection", || bench.hub.is_empty()).await;
    drop(rpc);
}

/// Removed after TLS had taken the key and before the upgrade: the question is asked again where the phone would get in.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_is_removed_while_it_connects_does_not_get_in() {
    let (removed, shut_out) = (Known::new("a"), Known::new("b"));
    let bench = Bench::new(Given::knowing(&[&removed, &shut_out])).await;
    bench.listening().await;
    let half_way = async |phone: &Known| secure(bench.address(), config(&phone.key, bench.host, Alpn::Phone)).await.unwrap();
    let stream = half_way(&removed).await;
    mixdog_rt::time::sleep(Duration::from_millis(200)).await;
    bench.gateway.remove(&removed.id).await.unwrap();
    let mut late = crate::phone::Rpc { socket: upgrade(stream, contract::UPGRADE_PATH, &CONTRACT).await.unwrap().0 };
    assert_eq!(late.end().await, None, "closed without a word of the core's");

    let stream = half_way(&shut_out).await;
    mixdog_rt::time::sleep(Duration::from_millis(200)).await;
    bench.gateway.write(Some(false), None).await.unwrap();
    let mut late = crate::phone::Rpc { socket: upgrade(stream, contract::UPGRADE_PATH, &CONTRACT).await.unwrap().0 };
    assert_eq!(late.end().await, None);
    assert!(bench.told().is_empty() && bench.hub.is_empty(), "{:?}", bench.told());
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_access_off_closes_every_phone_and_the_port() {
    let (one, two) = (Known::new("a"), Known::new("b"));
    let bench = Bench::new(Given::knowing(&[&one, &two])).await;
    bench.listening().await;
    let (mut first, mut second) = (connect(&bench, &one).await, connect(&bench, &two).await);
    let state = bench.gateway.write(Some(false), None).await.unwrap();
    assert!(!state.enabled);
    assert_eq!((first.end().await, second.end().await), (Some(GOING_AWAY), Some(GOING_AWAY)));
    bench.state(|state| state.listener.state == Listening::Off && state.phones.iter().all(|phone| !phone.connected)).await;
    assert!(TcpStream::connect(bench.address()).await.is_err());

    bench.gateway.write(Some(true), None).await.unwrap();
    bench.listening().await;
    assert!(connect(&bench, &one).await.works().await);
}

/// From Wi-Fi to LTE: the new connection is let in beside the old one, which goes when the new one works.
#[tokio::test(flavor = "multi_thread")]
async fn a_phones_new_connection_takes_over_from_its_old_one() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let mut old = connect(&bench, &phone).await;
    let mut new = open(&bench, &phone).await;
    mixdog_rt::time::sleep(Duration::from_millis(200)).await;
    assert!(old.works().await, "the new one has not initialized yet");
    new.initialize(json!({})).await;
    assert_eq!(old.end().await, Some(NORMAL));
    assert!(new.works().await);
    bench.state(|state| state.phones[0].connected).await;

    // One that never initializes and goes again leaves the one that works alone.
    let brief = open(&bench, &phone).await;
    drop(brief);
    until("the brief one's end", || bench.hub.len() == 1).await;
    assert!(new.works().await);
}

/// The old connection does not wait for ever for a new one that says nothing, and there are never three.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_has_two_connections_at_most_and_not_for_long() {
    let phone = Known::new("a");
    let given = Given { options: mixdog_reach::Options { overlap: Duration::from_secs(1), ..quick() }, ..Given::knowing(&[&phone]) };
    let bench = Bench::new(given).await;
    bench.listening().await;
    let mut first = connect(&bench, &phone).await;
    let _second = open(&bench, &phone).await;
    assert!(first.works().await);
    let started = std::time::Instant::now();
    let _third = open(&bench, &phone).await;
    assert_eq!(first.end().await, Some(NORMAL));
    assert!(started.elapsed() < Duration::from_millis(900), "at once, not after the overlap");
    until("the end of the second", || bench.hub.len() == 1).await;
}

/// An app that connects again and again, faster than its last connections are gone, has a few of the core's connections and
/// not all of them: the desktop is not shut out.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_keeps_connecting_leaves_room() {
    let phone = Known::new("a");
    let given = Given { options: mixdog_reach::Options { farewell: Duration::from_secs(2), ..quick() }, ..Given::knowing(&[&phone]) };
    let bench = Bench::new(given).await;
    bench.listening().await;
    let (mut held, mut most) = (Vec::new(), 0);
    for _ in 0..30 {
        held.push(open(&bench, &phone).await);
        tokio::task::yield_now().await;
        most = most.max(bench.hub.len());
    }
    // Four, and for a moment one or two whose sockets have just been cut.
    assert!((2..=6).contains(&most), "{most} connections of one phone at once");
    until("the end of all but the last two", || bench.hub.len() <= 2).await;
    assert!(connect(&bench, &phone).await.works().await, "and it gets in again when they are gone");
}

/// The phone starts a turn, its network goes before the answer comes, and its next connection asks what became of it. Another
/// phone is not told.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_cut_the_phone_finds_its_own_turn_again() {
    let (phone, other) = (Known::new("a"), Known::new("b"));
    let bench = Bench::new(Given::knowing(&[&phone, &other])).await;
    bench.listening().await;
    bench.take_turns_of("t1");
    let mut rpc = connect(&bench, &phone).await;
    rpc.send(1, "turn/start", json!({ "threadId": "t1", "opId": "op-1", "input": { "prompt": "안녕" } })).await;
    until("the turn", || bench.was_given("op-1")).await;
    // The socket goes without a goodbye, as when a phone leaves its Wi-Fi.
    drop(rpc);

    let ask = json!({ "scope": "thread:t1", "opIds": ["op-1"], "fence": true });
    let mut again = connect(&bench, &phone).await;
    let answer = again.call(1, "op/status", ask.clone()).await;
    assert_eq!(answer["result"]["ops"], json!([{ "opId": "op-1", "state": "inProgress" }]), "{answer}");
    let answer = connect(&bench, &other).await.call(1, "op/status", ask).await;
    assert_eq!(answer["error"]["data"]["reason"], "permissionDenied", "{answer}");
}

/// An approval that was asked for while no phone was there comes to the next one, after it has initialized and not before.
#[tokio::test(flavor = "multi_thread")]
async fn an_approval_waits_for_the_phone() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    drop(connect(&bench, &phone).await);
    bench.state(|state| !state.phones[0].connected).await;
    let frame = json!({ "id": "ap1", "method": "item/tool/requestApproval", "params": { "threadId": "t1" } });
    bench.outgoing.publish(PendingServerRequest {
        id: ServerRequestId("ap1".to_owned()),
        method: Method("item/tool/requestApproval"),
        thread: ThreadId::from("t1"),
        surface: ThreadId::from("t1"),
        order: 1,
        frame: frame.to_string().into(),
    });
    let mut rpc = open(&bench, &phone).await;
    let client = json!({ "name": "coy", "version": crate::bench::VERSION, "kind": "phone" });
    rpc.send(0, "initialize", json!({ "clientInfo": client, "capabilities": { "approvalsInbox": true } })).await;
    let first = rpc.next().await.unwrap();
    assert!(first["id"] == 0 && first["result"].is_object(), "{first}");
    assert_eq!(rpc.next().await.unwrap(), frame);
}

/// When a phone was last seen is known at once and written later: a phone that connects does not wait for the disk, and one that
/// comes and goes all day does not wear it.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_connects_writes_nothing() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let before = read(&bench.file()).unwrap();
    for _ in 0..3 {
        drop(connect(&bench, &phone).await);
        bench.state(|state| !state.phones[0].connected).await;
    }
    let seen = bench.gateway.read().phones[0].last_seen_at.unwrap();
    assert_eq!(read(&bench.file()).unwrap(), before);
    bench.gateway.stop().await;
    let after: serde_json::Value = serde_json::from_str(&read(&bench.file()).unwrap()).unwrap();
    assert_eq!(after["phones"][0]["lastSeenAt"], seen, "the core's stop writes it");
}

#[tokio::test(flavor = "multi_thread")]
async fn when_phones_were_seen_is_written_now_and_then() {
    let phone = Known::new("a");
    let given = Given { options: mixdog_reach::Options { seen_every: Duration::from_millis(100), ..quick() }, ..Given::knowing(&[&phone]) };
    let bench = Bench::new(given).await;
    bench.listening().await;
    let _rpc = connect(&bench, &phone).await;
    until("the write", || read(&bench.file()).unwrap().contains("lastSeenAt")).await;
}

/// The core's stop: the phones are told, the port is free, and nobody gets in after it.
#[tokio::test(flavor = "multi_thread")]
async fn the_gateway_ends_with_the_core() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let mut rpc = connect(&bench, &phone).await;
    crate::phone::soon("the gateway's end", bench.gateway.stop()).await;
    assert_eq!(rpc.end().await, Some(GOING_AWAY));
    assert!(TcpStream::connect(bench.address()).await.is_err());
    assert_eq!(bench.gateway.start_pairing(crate::pairing::look()).await, Err(ReachError::Stopping));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gateway_phone_cannot_enroll_a_controller_key() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let mut rpc = connect(&bench, &phone).await;
    let answer = rpc.call(1, "remoteAccess/deliverScreenControllerKey", json!({})).await;
    assert_eq!(answer["error"]["data"]["reason"], "permissionDenied", "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_waited_is_dropped_when_its_phone_is_removed() {
    use mixdog_core_api::Reply;
    use mixdog_reach::Options;
    use std::sync::{Arc, Mutex};
    let phone = Known::new("stolen");
    let bench = Bench::new(Given { options: Options { farewell: Options::default().farewell, ..quick() }, ..Given::knowing(&[&phone]) }).await;
    bench.listening().await;
    let started: Arc<Mutex<Vec<String>>> = Arc::default();
    let (release, gate) = std::sync::mpsc::channel();
    let gate = Mutex::new(gate);
    let seen = started.clone();
    bench.mock.directory().insert(ThreadId::from("t1")).set_handler(Arc::new(move |request| {
        let op = request.params["opId"].as_str().unwrap().to_owned();
        seen.lock().unwrap().push(op.clone());
        if op == "op-1" {
            // The worker's other tasks move to another thread meanwhile. The one that reads the second request can be next in line here.
            #[allow(clippy::disallowed_methods, reason = "this synchronous mock must hold one request while the test runtime queues the next")]
            tokio::task::block_in_place(|| {
                let _ = gate.lock().unwrap().recv_timeout(Duration::from_secs(5));
            });
        }
        Ok(Reply::Value(json!({ "kind": "started", "turnId": op })))
    }));
    let mut rpc = connect(&bench, &phone).await;
    for (id, op) in [(1, "op-1"), (2, "op-2")] {
        rpc.send(id, "turn/start", json!({ "threadId": "t1", "opId": op, "input": { "prompt": "x" } })).await;
    }
    until("the first turn", || started.lock().unwrap().len() == 1).await;
    until("the second turn is queued", || bench.mock.requests_in_flight() == 2).await;
    bench.gateway.remove(&phone.id).await.unwrap();
    release.send(()).unwrap();
    // Leave the close unanswered. The server must not wait for the socket to go away.
    until("the running turn finished", || bench.mock.requests_in_flight() == 0).await;
    assert_eq!(*started.lock().unwrap(), ["op-1"]);
    drop(rpc);
}
