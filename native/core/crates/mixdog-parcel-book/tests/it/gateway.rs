//! The book behind the real gateway: sockets on loopback, TLS with the keys of a pairing, and files of a real size.

use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use mixdog_app_protocol::limits::Limits;
use mixdog_app_protocol_params::v2::files::FileFailure;
use mixdog_app_protocol_params::v2::files::FileState::*;
use mixdog_app_server_transport::AcceptedConnection;
use mixdog_app_server_transport::ConnectionHub;
use mixdog_core_api::ids::ConnectionId;
use mixdog_parcel::Control;
use mixdog_parcel::Ended;
use mixdog_parcel::From;
use mixdog_parcel::Offer;
use mixdog_parcel::Progress;
use mixdog_parcel::Role;
use mixdog_parcel::Why;
use mixdog_parcel::already_landed;
use mixdog_parcel::open;
use mixdog_parcel::receive;
use mixdog_parcel::send;
use mixdog_parcel::testing::Threads;
use mixdog_parcel_book::Act;
use mixdog_parcel_book::Book;
use mixdog_parcel_book::Line;
use mixdog_parcel_book::Transfer;
use mixdog_reach::FilesStream;
use mixdog_reach::Gateway;
use mixdog_reach::GatewayIn;
use mixdog_reach::PairingUpdate;
use mixdog_reach::Settings;
use mixdog_reach::screen::stand_in::StandIn;
use mixdog_reach::state::Listening;
use mixdog_reach_wire::Signer as _;
use mixdog_reach_wire::SoftwareKey;
use mixdog_reach_wire::tls;
use mixdog_reach_wire::tls::Alpn;
use mixdog_secrets::MemoryStore;
use mixdog_secrets::SecretStore as _;
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::bench::Core;
use crate::bench::PHONE;
use crate::bench::Phone;
use crate::bench::noise;
use crate::bench::until;

/// The core around the gateway, as far as files go.
struct Files(Arc<Book>);

#[async_trait]
impl mixdog_reach::Core for Files {
    fn attach_peer(&self, _: u64, _: &str, _: &str, _: &str) {}
    fn connect_peer(&self, _: ConnectionId, _: &str, _: u64) {}
    fn detach_peer(&self, _: u64, _: &str) {}
    fn association_ended(&self, id: &str, _: Vec<ConnectionId>) {
        let (book, id) = (self.0.clone(), id.to_owned());
        tokio::spawn(async move { book.phone_removed(&id).await });
    }
    fn serve(&self, _: AcceptedConnection) {}
    fn serve_files(&self, association: &str, stream: FilesStream) {
        let line = Line { end: stream.end(), talked: stream.talked() };
        self.0.serve(association, stream, line);
    }
    fn interfaces(&self) -> Vec<(IpAddr, u8)> {
        Vec::new()
    }
    fn host_name(&self) -> String {
        "PC".to_owned()
    }
    async fn store_settings(&self, _: Settings) -> Result<(), String> {
        Ok(())
    }
    fn pairing_updated(&self, _: PairingUpdate) {}
}

struct Host {
    core: Core,
    gateway: Gateway,
    port: u16,
    pc: SoftwareKey,
    secrets: Arc<MemoryStore>,
    key: Arc<SoftwareKey>,
}

async fn gateway(core: &Core, port: u16, secrets: Arc<MemoryStore>) -> Gateway {
    let gateway = Gateway::open(GatewayIn {
        data: core.path("data"),
        settings: Ok(Settings { enabled: true, port, outside: None }),
        core_version: "1".to_owned(),
        core: Arc::new(Files(core.book.clone())),
        hub: ConnectionHub::new(Limits::default()).unwrap(),
        secrets,
        io: mixdog_rt::testing::tokens().durability_io,
        screen: StandIn::new().0,
        options: mixdog_reach::Options { bind: vec![Ipv4Addr::LOCALHOST.into()], retry: Duration::from_millis(50), ..Default::default() },
    })
    .await;
    gateway.watch().wait_for(|state| state.listener.state == Listening::Listening).await.unwrap();
    gateway
}

impl Host {
    async fn new() -> Self {
        let core = Core::new().await;
        let (pc, key) = (SoftwareKey::generate().unwrap(), Arc::new(SoftwareKey::generate().unwrap()));
        let secrets = Arc::new(MemoryStore::default());
        secrets.set(mixdog_reach::ACCOUNT, &base64::engine::general_purpose::STANDARD.encode(pc.to_pkcs8())).await.unwrap();
        core.make_folder("data/reach");
        let phone = serde_json::json!({ "id": PHONE, "key": key.public_key().to_string(), "name": "phone", "model": "", "pairedAt": 5 });
        core.write("data/reach/phones.json", serde_json::json!({ "version": 1, "phones": [phone] }).to_string().as_bytes());
        let port = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
        let gateway = gateway(&core, port, secrets.clone()).await;
        Self { core, gateway, port, pc, secrets, key }
    }

    /// The core stops as the daemon stops it, and another one starts on the same folder.
    async fn restart(&mut self) {
        self.gateway.stop().await;
        self.core.restart(true).await;
        self.gateway = gateway(&self.core, self.port, self.secrets.clone()).await;
    }

    async fn dial(&self) -> std::io::Result<TlsStream<TcpStream>> {
        let config = tls::client_config(self.key.clone(), self.pc.public_key().digest(), Alpn::Files).unwrap();
        let stream = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, self.port))).await?;
        let stream = TlsConnector::from(Arc::new(config)).connect(tls::server_name(), stream).await?;
        assert!(tls::peer(stream.get_ref().1, Alpn::Files).is_ok());
        Ok(stream)
    }

    /// One connection for the phone's own file, and one for a file that it was offered, each on a task. `cut` drops the phone's
    /// sockets, as a network that goes.
    async fn both(&self, phone: &Phone, sent: &Transfer, control: &Control, cut: watch::Receiver<bool>) -> [tokio::task::JoinHandle<Result<(), Ended>>; 2] {
        let (mut up, mut down) = (self.dial().await.unwrap(), self.dial().await.unwrap());
        let gone = |mut cut: watch::Receiver<bool>| async move {
            if cut.wait_for(|cut| *cut).await.is_err() {
                std::future::pending::<()>().await;
            }
            Err(Ended::Broken("the network went".into()))
        };
        let (sends, receives, ends) = (phone.clone(), phone.clone(), [gone(cut.clone()), gone(cut)]);
        let offer = Offer { id: sent.id, name: sent.name.clone(), size: sent.size, stamp: sent.stamp.clone(), from: From::Person, note: None };
        let progress = || watch::channel(Progress::default()).0;
        let [first, second] = ends;
        let (one, other) = (control.clone(), control.clone());
        [
            tokio::spawn(async move {
                let work = async {
                    open(&mut up, sends.offer, Role::Sender).await?;
                    send(up, sends.file.source(), &Threads::default(), one, progress()).await.map(drop)
                };
                tokio::select! { ended = work => ended, gone = first => gone }
            }),
            tokio::spawn(async move {
                let work = async {
                    open(&mut down, offer.id, Role::Receiver).await?;
                    // The app notes that a file has landed before anybody hears of it. When the line goes in between, it only says so the
                    // next time.
                    if !receives.disk.landed().is_empty() {
                        return already_landed(down).await;
                    }
                    receive(down, receives.disk.store(&offer), offer.facts(), &Threads::default(), other, progress()).await.map(drop)
                };
                tokio::select! { ended = work => ended, gone = second => gone }
            }),
        ]
    }

    fn held(&self, phone: &Phone, sent: &Transfer) -> (u64, u64) {
        let up = self.core.book.list(None).into_iter().find(|transfer| transfer.id == phone.offer).unwrap().held;
        let landed: usize = phone.disk.landed().iter().map(|(_, bytes)| bytes.len()).sum();
        (up, (landed + phone.disk.held(sent.id).len() + phone.disk.unsaved(sent.id)) as u64)
    }
}

const SIZE: usize = 200_000_000;

#[tokio::test(flavor = "multi_thread")]
async fn two_hundred_megabytes_pass_in_both_ways_over_breaks_a_pause_and_a_restart() {
    let mut host = Host::new().await;
    let (up, down) = (noise(51, SIZE), noise(52, SIZE));
    let phone = Phone::new(PHONE, up.clone());
    host.core.offer(&phone, "up.bin", Some("s1")).await.unwrap();
    let path = host.core.write("down.bin", &down);
    let sent = host.core.send(PHONE, &path).await.unwrap();
    host.core.book.act(Some(PHONE), &sent.id.to_string(), Act::Accept).await.unwrap();

    let mut held = (0, 0);
    for round in 0..6 {
        let (cut, cuts) = watch::channel(false);
        let running = host.both(&phone, &sent, &Control::new(), cuts).await;
        if round == 5 {
            let [up, down] = running;
            up.await.unwrap().unwrap();
            // The computer's file may have been whole before this round. Then the core has nothing to send, and a phone hears that it is done
            // from the core's news.
            if let Err(ended) = down.await.unwrap() {
                assert_eq!((ended.why(), host.core.state(sent.id)), (Some(Why::UnknownOffer), Done), "{ended}");
            }
            break;
        }
        // A little further than the last time, or at the end.
        let further = |now: u64, last: u64| now >= (last + SIZE as u64 / 50).min(SIZE as u64);
        until("the bytes of a round", || {
            let now = host.held(&phone, &sent);
            further(now.0, held.0) && further(now.1, held.1)
        })
        .await;
        match round {
            // The phone's network goes, and the core may not have noticed when the phone is back.
            0 | 3 => drop(cut.send(true)),
            1 => host.restart().await,
            2 => {
                for id in [phone.offer, sent.id] {
                    host.core.book.act(Some(PHONE), &id.to_string(), Act::Pause).await.unwrap();
                }
            }
            _ => drop(host.gateway.write(Some(false), None).await.unwrap()),
        }
        for running in running {
            let _ = running.await.unwrap();
        }
        match round {
            2 => {
                for id in [phone.offer, sent.id] {
                    host.core.book.act(None, &id.to_string(), Act::Resume).await.unwrap();
                }
            }
            4 => {
                host.gateway.write(Some(true), None).await.unwrap();
                host.gateway.watch().wait_for(|state| state.listener.state == Listening::Listening).await.unwrap();
            }
            _ => {}
        }
        let now = host.held(&phone, &sent);
        assert!(now.0 >= held.0 && now.1 >= held.1, "{now:?} after {held:?}");
        held = now;
    }
    host.core.comes_to(sent.id, Done).await;
    assert_eq!(host.core.state(phone.offer), Done);
    assert!(host.core.read("project/up.bin") == up, "the computer has the phone's file");
    let landed = phone.disk.landed();
    assert_eq!(landed.iter().map(|(name, bytes)| (name.as_str(), bytes.len())).collect::<Vec<_>>(), [("down.bin", SIZE)]);
    assert!(landed[0].1 == down, "the phone has the computer's file");
    assert_eq!(host.core.names("project"), ["up.bin"]);
}

/// Taken out by the person at the computer: what runs ends at once, and neither the key nor the id is good for anything any more.
#[tokio::test(flavor = "multi_thread")]
async fn a_removed_phones_running_files_end_at_once() {
    let host = Host::new().await;
    let phone = Phone::new(PHONE, noise(53, 60_000_000));
    host.core.offer(&phone, "up.bin", Some("s1")).await.unwrap();
    let sent = host.core.send(PHONE, &host.core.write("down.bin", &noise(54, 60_000_000))).await.unwrap();
    host.core.book.act(Some(PHONE), &sent.id.to_string(), Act::Accept).await.unwrap();
    let running = host.both(&phone, &sent, &Control::new(), watch::channel(false).1.clone()).await;
    until("both on their way", || host.core.state(phone.offer) == Moving && host.core.state(sent.id) == Moving).await;
    let removed = std::time::Instant::now();
    host.gateway.remove(PHONE).await.unwrap();
    for running in running {
        assert_eq!(running.await.unwrap().unwrap_err().why(), None, "the line is gone, without a word");
    }
    assert!(removed.elapsed() < Duration::from_secs(5), "{:?}", removed.elapsed());
    let gone = (Failed, Some(FileFailure::PhoneRemoved));
    until("the word of it", || host.core.now(phone.offer) == gone && host.core.now(sent.id) == gone).await;
    until("an empty folder", || host.core.names("project").is_empty()).await;
    let mut late = host.dial().await.unwrap();
    let _ = open(&mut late, phone.offer, Role::Sender).await;
    let ended = send(late, phone.file.source(), &Threads::default(), Control::new(), watch::channel(Progress::default()).0).await.unwrap_err();
    assert!(ended.why().is_none(), "{ended}");
}

/// A cancel at the computer reaches the phone over the line of the bytes, before any news does.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_reaches_the_other_end_over_tls() {
    let host = Host::new().await;
    let phone = Phone::new(PHONE, noise(55, SIZE));
    host.core.offer(&phone, "up.bin", None).await.unwrap();
    let sent = host.core.send(PHONE, &host.core.write("down.bin", &noise(56, SIZE))).await.unwrap();
    host.core.book.act(Some(PHONE), &sent.id.to_string(), Act::Accept).await.unwrap();
    let running = host.both(&phone, &sent, &Control::new(), watch::channel(false).1.clone()).await;
    until("both on their way", || host.core.state(phone.offer) == Moving && host.core.state(sent.id) == Moving).await;
    for id in [phone.offer, sent.id] {
        host.core.book.act(None, &id.to_string(), Act::Cancel).await.unwrap();
    }
    for running in running {
        assert_eq!(running.await.unwrap().unwrap_err().why(), Some(Why::Cancelled));
    }
    assert!(phone.disk.landed().is_empty() && phone.disk.held(sent.id).is_empty());
    until("an empty folder", || host.core.names("Downloads/Coy").is_empty()).await;
}
