//! What stands between the core and its phones: the port, this PC's key, the list of phones and the settings. None of them
//! failing ends anything, and none of them failing lets anybody in.

use std::sync::Arc;

use async_trait::async_trait;
use mixdog_reach::ReachError;
use mixdog_reach::Settings;
use mixdog_reach::state::ListenerFailure;
use mixdog_reach::state::Listening;
use mixdog_reach::state::PhonesProblem;
use mixdog_reach_wire::tls;
use mixdog_reach_wire::tls::Alpn;
use mixdog_secrets::MemoryStore;
use mixdog_secrets::SecretError;
use mixdog_secrets::SecretStore;
use serde_json::json;
use tokio::net::TcpStream;

use crate::bench::Bench;
use crate::bench::Given;
use crate::bench::Known;
use crate::bench::free_port;
use crate::bench::list_of;
use crate::bench::read;
use crate::phone::config;
use crate::phone::connect;
use crate::phone::secure;
use crate::phone::verdict;

/// What a client on this PC is told, in full.
#[tokio::test(flavor = "multi_thread")]
async fn the_state_is_what_a_client_reads() {
    let phone = Known::new("내 휴대폰");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    let state = bench.state(|state| state.listener.state == Listening::Listening).await;
    let listed = json!({ "id": phone.id, "name": "내 휴대폰", "model": "SM-F966N", "pairedAt": 5, "connected": false });
    let listener = json!({ "state": "listening", "addresses": [format!("192.168.0.7:{}", bench.port)] });
    let mut expected = json!({ "enabled": true, "port": bench.port, "listener": listener, "phones": [listed] });
    #[cfg(not(windows))]
    assert_eq!(state.listener.firewall, None);
    if let Some(firewall) = state.listener.firewall {
        expected["listener"]["firewall"] = json!(firewall);
    }
    assert_eq!(serde_json::to_value(&state).unwrap(), expected);

    bench.around.addresses.lock().unwrap().push("10.8.0.2".parse().unwrap());
    bench.gateway.network_changed();
    assert_eq!(bench.gateway.read().listener.addresses, [format!("192.168.0.7:{}", bench.port), format!("10.8.0.2:{}", bench.port)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_access_there_is_no_port() {
    let phone = Known::new("a");
    let bench = Bench::new(Given { enabled: false, ..Given::knowing(&[&phone]) }).await;
    mixdog_rt::time::sleep(std::time::Duration::from_millis(200)).await;
    let state = serde_json::to_value(bench.gateway.read()).unwrap();
    assert_eq!((&state["enabled"], &state["listener"]), (&json!(false), &json!({ "state": "off", "addresses": [] })));
    assert!(TcpStream::connect(bench.address()).await.is_err());
}

/// Another program has the port: that is a state, with a reason, and it ends by itself when the port is free.
#[tokio::test(flavor = "multi_thread")]
async fn a_port_that_is_taken_is_tried_again() {
    let phone = Known::new("a");
    let port = free_port();
    let other = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let bench = Bench::at(port, Given::knowing(&[&phone])).await;
    let state = bench.state(|state| state.listener.state == Listening::Failed).await;
    assert_eq!(state.listener.reason, Some(ListenerFailure::PortTaken));
    assert!(state.enabled && state.phones.len() == 1 && state.listener.addresses.is_empty());
    let refused = bench.gateway.start_pairing(crate::pairing::look()).await;
    assert_eq!(refused, Err(ReachError::Listener(format!("another program has port {port}"))));
    assert!(!bench.gateway.is_pairing());
    drop(other);
    bench.listening().await;
    assert!(connect(&bench, &phone).await.works().await);
}

#[tokio::test]
async fn changing_the_port_and_turning_access_off_keep_both_changes() {
    for off_first in [true, false] {
        let bench = Bench::new(Given::default()).await;
        bench.listening().await;
        let port = free_port();
        let off = bench.gateway.write(Some(false), None);
        let change = bench.gateway.write(None, Some(port));
        if off_first {
            tokio::try_join!(biased; off, change).unwrap();
        } else {
            tokio::try_join!(biased; change, off).unwrap();
        }
        let state = bench.gateway.read();
        assert_eq!((state.enabled, state.port), (false, port));
        assert_eq!(bench.around.stored.lock().unwrap().last(), Some(&Settings { enabled: false, port }));
        bench.state(|state| state.listener.state == Listening::Off).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_port_takes_the_place_of_the_old_one() {
    let phone = Known::new("a");
    let mut bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let mut rpc = connect(&bench, &phone).await;
    let (old, port) = (bench.address(), free_port());
    let state = bench.gateway.write(None, Some(port)).await.unwrap();
    assert_eq!((state.enabled, state.port), (true, port));
    assert_eq!(*bench.around.stored.lock().unwrap(), [Settings { enabled: true, port }]);
    bench.state(|state| state.listener.addresses == [format!("192.168.0.7:{port}")]).await;
    assert!(TcpStream::connect(old).await.is_err());
    assert!(rpc.works().await, "a connection does not depend on the port it came through");
    bench.port = port;
    assert!(connect(&bench, &phone).await.works().await);

    for port in [0, 80, 1023] {
        assert_eq!(bench.gateway.write(None, Some(port)).await, Err(ReachError::Port));
    }
}

/// Settings that cannot be written are not in force either: the next start would not have them.
#[tokio::test(flavor = "multi_thread")]
async fn settings_that_cannot_be_stored_change_nothing() {
    let bench = Bench::new(Given::default()).await;
    bench.listening().await;
    *bench.around.refuses_settings.lock().unwrap() = Some("the disk is full".to_owned());
    assert_eq!(bench.gateway.write(Some(false), None).await, Err(ReachError::Storage("the disk is full".to_owned())));
    assert!(bench.gateway.read().enabled);
    assert!(TcpStream::connect(bench.address()).await.is_ok());
}

/// A torn list neither stops the core nor forgets the phones without a word: it says so, lets nobody in, and is kept.
#[tokio::test(flavor = "multi_thread")]
async fn a_torn_list_of_phones_lets_nobody_in_and_says_so() {
    let phone = Known::new("a");
    let whole = list_of(&[&phone]);
    let torn = whole[..whole.len() - 9].to_owned();
    let bench = Bench::new(Given { phones: Some(torn.clone()), ..Given::default() }).await;
    let state = bench.state(|state| state.listener.state == Listening::Listening).await;
    assert_eq!(state.problem.as_ref().map(|problem| problem.reason), Some(PhonesProblem::PhonesDamaged));
    assert!(state.phones.is_empty());
    // The door is closed without a word. "Your key is unknown" would make the phone forget a pairing that may yet be good.
    let error = secure(bench.address(), config(&phone.key, bench.host, Alpn::Phone)).await.unwrap_err();
    assert!(matches!(error.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset), "{error}");
    bench.gateway.stop().await;
    assert_eq!(read(&bench.file()), Some(torn), "nothing was written over it");
}

/// A phone that is still paired hears that its key is unknown in no case but the one where it is: not while access is off, not
/// when that happens in the middle of its handshake, not from a core that stops.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_door_does_not_end_a_pairing() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    // Off between the first message of the handshake and the phone's key: a signer that waits holds the handshake there.
    for close in ["off", "stop"] {
        let (signs, waits) = Waits::new(phone.key.clone());
        let config = tls::client_config(waits, bench.host, Alpn::Phone).unwrap();
        let address = bench.address();
        // On a thread of its own, which the signer may block.
        let (dialled, dialling) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let _ = dialled.send(runtime.block_on(async move {
                let Ok(stream) = secure(address, config).await else { return false };
                let host = tls::peer(stream.get_ref().1, Alpn::Phone).unwrap();
                match crate::phone::upgrade(stream, "/phone", &crate::phone::CONTRACT).await {
                    Ok((socket, _)) => {
                        assert_eq!(crate::phone::Rpc { socket }.end().await, None, "closed without a word");
                        false
                    }
                    Err(tokio_tungstenite::tungstenite::Error::Io(error)) => tls::refused(&host, &error),
                    Err(error) => panic!("{error}"),
                }
            }));
        });
        signs.reached().await;
        match close {
            "off" => drop(bench.gateway.write(Some(false), None).await.unwrap()),
            _ => bench.gateway.stop().await,
        }
        signs.go_on();
        assert!(!dialling.await.unwrap(), "{close}");
        if close == "off" {
            bench.gateway.write(Some(true), None).await.unwrap();
            bench.listening().await;
        }
    }
    assert!(bench.told().is_empty(), "and it was let in in neither case");
}

/// A phone's key that signs when the test lets it.
struct Waits {
    key: Arc<mixdog_reach_wire::SoftwareKey>,
    reached: std::sync::mpsc::SyncSender<()>,
    go_on: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

/// The test's end of [`Waits`].
struct Signs {
    reached: std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    go_on: std::sync::mpsc::SyncSender<()>,
}

impl Waits {
    fn new(key: Arc<mixdog_reach_wire::SoftwareKey>) -> (Signs, Arc<Self>) {
        let ((reached, was_reached), (go_on, may_go_on)) = (std::sync::mpsc::sync_channel(1), std::sync::mpsc::sync_channel(1));
        (Signs { reached: std::sync::Mutex::new(Some(was_reached)), go_on }, Arc::new(Self { key, reached, go_on: std::sync::Mutex::new(may_go_on) }))
    }
}

impl mixdog_reach_wire::Signer for Waits {
    fn public_key(&self) -> mixdog_reach_wire::PublicKey {
        self.key.public_key()
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, mixdog_reach_wire::SignerError> {
        let _ = self.reached.send(());
        let _ = self.go_on.lock().unwrap().recv_timeout(std::time::Duration::from_secs(20));
        self.key.sign(message)
    }
}

impl Signs {
    async fn reached(&self) {
        let reached = self.reached.lock().unwrap().take().unwrap();
        crate::bench::until("the phone's signature", || reached.try_recv().is_ok()).await;
    }

    fn go_on(&self) {
        let _ = self.go_on.send(());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_cores_list_is_left_alone() {
    let newer = json!({ "version": 2, "phones": [] }).to_string();
    let bench = Bench::new(Given { phones: Some(newer.clone()), ..Given::default() }).await;
    let state = bench.state(|state| state.listener.state == Listening::Listening).await;
    assert_eq!(state.problem.map(|problem| problem.reason), Some(PhonesProblem::PhonesUnreadable));
    let refused = bench.gateway.start_pairing(crate::pairing::look()).await;
    assert!(matches!(refused, Err(ReachError::Phones(_))), "{refused:?}");
    assert_eq!(read(&bench.file()), Some(newer));
}

/// A secret store that is locked until the test opens it.
#[derive(Default)]
struct Locked {
    store: MemoryStore,
    open: std::sync::atomic::AtomicBool,
}

impl Locked {
    fn check(&self) -> Result<(), SecretError> {
        if self.open.load(std::sync::atomic::Ordering::SeqCst) { Ok(()) } else { Err(SecretError::new("[keychain] locked")) }
    }
}

#[async_trait]
impl SecretStore for Locked {
    async fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
        self.check()?;
        self.store.get(account).await
    }

    async fn set(&self, account: &str, value: &str) -> Result<(), SecretError> {
        self.check()?;
        self.store.set(account, value).await
    }

    async fn delete(&self, account: &str) -> Result<(), SecretError> {
        self.store.delete(account).await
    }
}

/// Without the store there is no key, and without a key no port; nothing is written beside the store instead.
#[tokio::test(flavor = "multi_thread")]
async fn without_the_secret_store_no_phone_can_connect() {
    let secrets = Arc::new(Locked::default());
    let bench = Bench::new(Given { secrets: secrets.clone(), has_key: false, ..Given::default() }).await;
    let state = bench.state(|state| state.listener.state == Listening::Failed).await;
    assert_eq!(state.listener.reason, Some(ListenerFailure::KeyUnavailable));
    assert_eq!(state.listener.detail.as_deref(), Some("[keychain] locked"));
    assert!(TcpStream::connect(bench.address()).await.is_err());
    assert_eq!(bench.gateway.start_pairing(crate::pairing::look()).await, Err(ReachError::Listener("[keychain] locked".to_owned())));
    assert_eq!(read(&bench.file()), None);
    secrets.open.store(true, std::sync::atomic::Ordering::SeqCst);
    bench.listening().await;
}

/// The key is gone and phones know it. A new one would look to them like somebody else's PC, so none is made before the person
/// has removed them.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_key_is_not_replaced_behind_the_phones_backs() {
    let phone = Known::new("a");
    let bench = Bench::new(Given { has_key: false, ..Given::knowing(&[&phone]) }).await;
    let state = bench.state(|state| state.listener.state == Listening::Failed).await;
    assert_eq!(state.listener.reason, Some(ListenerFailure::KeyLost));
    bench.gateway.remove(&phone.id).await.unwrap();
    bench.listening().await;
}

/// The disk refuses the shorter list: the person is told, since the phone would be back after the next start, and until then the
/// phone is out.
#[tokio::test(flavor = "multi_thread")]
async fn a_removal_that_cannot_be_stored_is_told_and_holds_until_the_next_start() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let mut rpc = connect(&bench, &phone).await;
    let folder = bench.file().parent().unwrap().to_owned();
    crate::bench::replace_with_a_file(&folder);
    assert!(matches!(bench.gateway.remove(&phone.id).await, Err(ReachError::Storage(_))));
    assert_eq!(rpc.end().await, Some(1008));
    assert!(bench.gateway.read().phones.is_empty());
    let mut stream = secure(bench.address(), config(&phone.key, bench.host, Alpn::Phone)).await.unwrap();
    let host = tls::peer(stream.get_ref().1, Alpn::Phone).unwrap();
    assert!(tls::refused(&host, &verdict(&mut stream).await.unwrap()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_goes_by_the_name_the_person_gives_it() {
    let phone = Known::new("a");
    let bench = Bench::new(Given::knowing(&[&phone])).await;
    let state = bench.gateway.rename(&phone.id, "  회사\u{202e} 휴대폰\n").await.unwrap();
    assert_eq!(state.phones[0].name, "회사 휴대폰");
    assert!(read(&bench.file()).unwrap().contains("회사 휴대폰"));
    assert_eq!(bench.gateway.rename(&phone.id, " \u{200b} ").await, Err(ReachError::Name));
    assert_eq!(bench.gateway.rename("0123456789abcdef0123456789abcdef", "b").await, Err(ReachError::NoSuchPhone));
}
