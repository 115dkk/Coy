//! The connections for files: who gets one, that they end with their phone, and that they are no conversation.

use std::time::Duration;

use mixdog_core_api::host::ConnectionNotifier as _;
use mixdog_core_api::ids::Method;
use mixdog_reach::FilesStream;
use mixdog_reach_wire::tls;
use mixdog_reach_wire::tls::Alpn;
use serde_json::json;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

use crate::bench::Bench;
use crate::bench::Given;
use crate::bench::Known;
use crate::bench::until;
use crate::phone::config;
use crate::phone::connect;
use crate::phone::secure;
use crate::phone::soon;
use crate::phone::verdict;

async fn dial(bench: &Bench, phone: &Known) -> TlsStream<TcpStream> {
    let stream = secure(bench.address(), config(&phone.key, bench.host, Alpn::Files)).await.unwrap();
    assert!(tls::peer(stream.get_ref().1, Alpn::Files).is_ok() && tls::peer(stream.get_ref().1, Alpn::Phone).is_err());
    stream
}

/// Both ends of a connection for a file.
async fn joined(bench: &Bench, phone: &Known) -> (TlsStream<TcpStream>, FilesStream) {
    let near = dial(bench, phone).await;
    until("the connection for a file", || !bench.around.files.lock().unwrap().is_empty()).await;
    let (association, far) = bench.around.files.lock().unwrap().pop().unwrap();
    assert_eq!(association, phone.id);
    (near, far)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_known_phone_gets_a_connection_for_a_file_that_is_no_conversation() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let (mut near, mut far) = joined(&bench, &phone).await;
    // Bytes as they are, in both ways, the first one before the phone has heard anything.
    near.write_all(b"from the phone").await.unwrap();
    let mut heard = [0; 14];
    soon("the phone's bytes", far.read_exact(&mut heard)).await.unwrap();
    far.write_all(b"from the core").await.unwrap();
    far.flush().await.unwrap();
    soon("the core's bytes", near.read_exact(&mut heard[..13])).await.unwrap();
    assert_eq!(&heard[..13], b"from the core");

    let state = bench.gateway.read();
    assert!(!state.phones[0].connected && state.phones[0].last_seen_at.is_none(), "{state:?}");
    assert!(bench.told().is_empty() && bench.hub.is_empty(), "{:?}", bench.told());
    // A conversation comes and goes beside it, and ends none of it.
    drop(connect(&bench, &phone).await);
    bench.state(|state| !state.phones[0].connected && state.phones[0].last_seen_at.is_some()).await;
    near.write_all(b"x").await.unwrap();
    assert_eq!(soon("another byte", far.read_u8()).await.unwrap(), b'x');
}

#[tokio::test(flavor = "multi_thread")]
async fn an_outside_file_proves_a_key_and_is_cut_even_if_saving_the_switch_fails() {
    use mixdog_app_protocol::v2::reach::ReachOutsideSettings;
    let phone = Known::new("phone");
    let mut given = Given::knowing(&[&phone]);
    given.options.outside_loopback = true;
    let bench = Bench::new(given).await;
    bench.listening().await;
    let setting = |on| Some(ReachOutsideSettings { on, way: "fixed home.iptime.org:22690".into() });
    bench.gateway.configure(None, None, setting(true)).await.unwrap();
    let (_near, far) = joined(&bench, &phone).await;
    assert!(bench.gateway.read().outside.last_came_at.is_some());
    *bench.around.refuses_settings.lock().unwrap() = Some("disk full".into());
    assert!(bench.gateway.configure(None, None, setting(false)).await.is_err());
    assert!(far.end().is_cancelled());
    assert!(bench.gateway.read().enabled && !bench.gateway.read().outside.on);
    assert!(secure(bench.address(), config(&phone.key, bench.host, Alpn::Files)).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_and_a_removed_phone_get_none() {
    let (known, stranger) = (Known::new("a"), Known::new("b"));
    let bench = Bench::new(Given::knowing(&[&known])).await;
    bench.listening().await;
    let refused = async |phone: &Known| {
        let mut stream = dial(&bench, phone).await;
        let host = tls::peer(stream.get_ref().1, Alpn::Files).unwrap();
        tls::refused(&host, &verdict(&mut stream).await.expect("a reason"))
    };
    assert!(refused(&stranger).await);
    bench.gateway.remove(&known.id).await.unwrap();
    assert!(refused(&known).await);
    assert!(bench.around.files.lock().unwrap().is_empty());
}

/// Whoever serves it is waiting for a byte that does not come, or for room that does not come: both end now.
#[tokio::test(flavor = "multi_thread")]
async fn a_connection_ends_at_once_with_its_phone_with_access_and_with_the_core() {
    for ending in ["removed", "off", "stopped"] {
        let (phone, other) = (Known::new("a"), Known::new("b"));
        let bench = Bench::new(Given::knowing(&[&phone, &other])).await;
        bench.listening().await;
        let (near, mut waits) = joined(&bench, &phone).await;
        let (unread, mut writes) = joined(&bench, &phone).await;
        let (mut others, mut others_far) = joined(&bench, &other).await;
        let end = waits.end();
        let waiting = tokio::spawn(async move { waits.read_u8().await.unwrap_err() });
        let writing = tokio::spawn(async move {
            loop {
                if let Err(error) = writes.write_all(&[7; 64 * 1024]).await {
                    return error;
                }
            }
        });
        mixdog_rt::time::sleep(Duration::from_millis(100)).await;
        assert!(!waiting.is_finished() && !writing.is_finished() && !end.is_cancelled());
        match ending {
            "removed" => drop(bench.gateway.remove(&phone.id).await.unwrap()),
            "off" => drop(bench.gateway.write(Some(false), None).await.unwrap()),
            _ => bench.gateway.stop().await,
        }
        assert!(end.is_cancelled(), "{ending}: whoever serves it hears of it before the call returns");
        for task in [waiting, writing] {
            assert_eq!(soon("the end", task).await.unwrap().kind(), std::io::ErrorKind::ConnectionAborted, "{ending}");
        }
        others.write_all(b"x").await.unwrap();
        others.flush().await.unwrap();
        assert_eq!(soon("the other phone", others_far.read_u8()).await.is_ok(), ending == "removed");
        drop((near, unread));
    }
}

/// A phone whose network changed makes its connections anew, and the core cannot know yet that the old ones are dead.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_has_four_at_most_and_a_new_one_takes_the_place_of_the_longest_silent() {
    let (phone, other) = (Known::new("a"), Known::new("b"));
    let bench = Bench::new(Given::knowing(&[&phone, &other])).await;
    bench.listening().await;
    let others = joined(&bench, &other).await;
    let mut four = Vec::new();
    for _ in 0..4 {
        four.push(joined(&bench, &phone).await);
    }
    for at in [0, 1, 3] {
        four[at].0.write_all(b"x").await.unwrap();
        four[at].0.flush().await.unwrap();
        assert_eq!(soon("a byte", four[at].1.read_u8()).await.unwrap(), b'x');
    }
    let is_ended = |four: &[(TlsStream<TcpStream>, FilesStream)]| four.iter().map(|(_, far)| far.end().is_cancelled()).collect::<Vec<_>>();
    let mut fifth = joined(&bench, &phone).await;
    assert_eq!(is_ended(&four), [false, false, true, false]);
    fifth.0.write_all(b"y").await.unwrap();
    assert_eq!(soon("a byte", fifth.1.read_u8()).await.unwrap(), b'y');
    // Whoever served the one that ended lets go of it later, and costs nobody a place by that.
    let _sixth = joined(&bench, &phone).await;
    assert_eq!(is_ended(&four), [true, false, true, false]);
    // A place that is left is free.
    drop(four.pop());
    let _seventh = joined(&bench, &phone).await;
    assert_eq!(is_ended(&four), [true, false, true]);
    // Neither the conversation nor another phone is any worse for it.
    assert!(connect(&bench, &phone).await.works().await);
    assert!(!others.1.end().is_cancelled());
}

/// A request, its answer and news of the conversation are talk. The news of a file is none, nor is a connection that only stands.
#[tokio::test(flavor = "multi_thread")]
async fn a_connection_for_a_file_hears_when_the_phone_talks() {
    let (phone, other) = (Known::new("a"), Known::new("b"));
    let bench = Bench::new(Given::knowing(&[&phone, &other])).await;
    bench.listening().await;
    let (_near, far) = joined(&bench, &phone).await;
    let mut talked = far.talked();
    assert_eq!(*talked.borrow_and_update(), None);
    drop(connect(&bench, &other).await);
    assert!(!talked.has_changed().unwrap(), "the talk of another phone");
    let mut rpc = connect(&bench, &phone).await;
    assert!(talked.has_changed().unwrap());
    assert!(rpc.works().await);
    let before = *talked.borrow_and_update();
    assert!(before.is_some());

    let id = *bench.around.connected.lock().unwrap().last().unwrap();
    bench.outgoing.notify(id, Method("files/changed"), json!({ "transfer": { "held": 1 } })).unwrap();
    assert_eq!(rpc.next().await.unwrap()["method"], "files/changed");
    assert_eq!(*talked.borrow_and_update(), before);
    bench.outgoing.notify(id, Method("reach/updated"), json!({})).unwrap();
    assert_eq!(rpc.next().await.unwrap()["method"], "reach/updated");
    assert!(*talked.borrow_and_update() > before);
}
