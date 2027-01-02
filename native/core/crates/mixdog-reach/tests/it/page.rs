use mixdog_app_protocol::v2::reach::ReachOutsideSettings;
use mixdog_reach::PageStream;
use mixdog_reach_wire::tls::{self, Alpn};
use tokio::io::AsyncReadExt as _;
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

use crate::bench::{Bench, Given, Known, until};
use crate::phone::{config, secure, soon, verdict};

async fn dial(bench: &Bench, phone: &Known) -> TlsStream<TcpStream> {
    secure(bench.address(), config(&phone.key, bench.host, Alpn::Page)).await.unwrap()
}

async fn joined(bench: &Bench, phone: &Known) -> (TlsStream<TcpStream>, PageStream) {
    let near = dial(bench, phone).await;
    until("a page", || !bench.around.pages.lock().unwrap().is_empty()).await;
    let (association, far) = bench.around.pages.lock().unwrap().pop().unwrap();
    assert_eq!(association, phone.id);
    (near, far)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_belongs_only_to_a_known_phone_and_does_not_make_it_connected() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let mut stranger = dial(&bench, &Known::new("b")).await;
    let host = tls::peer(stranger.get_ref().1, Alpn::Page).unwrap();
    assert!(tls::refused(&host, &verdict(&mut stranger).await.unwrap()));
    let mut held = Vec::new();
    for _ in 0..32 {
        held.push(joined(&bench, &phone).await);
    }
    let mut extra = dial(&bench, &phone).await;
    assert!(soon("the 33rd closes", extra.read_u8()).await.is_err());
    assert!(held.iter().all(|(_, far)| !far.end().is_cancelled()));
    assert!(!bench.gateway.read().phones[0].connected);
    drop(held.pop());
    held.push(joined(&bench, &phone).await);
    bench.gateway.remove(&phone.id).await.unwrap();
    assert!(held.iter().all(|(_, far)| far.end().is_cancelled()));
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_off_access_ends_even_a_silent_page() {
    for outside in [false, true] {
        let phone = Known::new("a");
        let mut given = Given::knowing(&[&phone]);
        given.options.outside_loopback = outside;
        let bench = Bench::new(given).await;
        bench.listening().await;
        let setting = |on| Some(ReachOutsideSettings { on, way: "fixed home.iptime.org:22690".into() });
        if outside {
            bench.gateway.configure(None, None, setting(true)).await.unwrap();
        }
        let (_near, far) = joined(&bench, &phone).await;
        if outside {
            bench.gateway.configure(None, None, setting(false)).await.unwrap();
            assert!(secure(bench.address(), config(&phone.key, bench.host, Alpn::Page)).await.is_err());
        } else {
            bench.gateway.write(Some(false), None).await.unwrap();
        }
        assert!(far.end().is_cancelled());
    }
}
