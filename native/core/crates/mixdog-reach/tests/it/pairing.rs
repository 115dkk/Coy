//! Whole pairings: a phone in software, the stand-in for the screen, and a person who presses what the test says.

use std::sync::Arc;
use std::time::Duration;

use futures::SinkExt as _;
use futures::StreamExt as _;
use mixdog_reach::Look;
use mixdog_reach::Options;
use mixdog_reach::ReachError;
use mixdog_reach::Settings;
use mixdog_reach::screen::Digits;
use mixdog_reach::screen::Ended;
use mixdog_reach::screen::FromScreen;
use mixdog_reach::screen::ToScreen;
use mixdog_reach::screen::stand_in::StandInScreen;
use mixdog_reach::state::Listening;
use mixdog_reach::state::PairingEnd;
use mixdog_reach::state::PairingState;
use mixdog_reach_wire::Invitation;
use mixdog_reach_wire::PairingSecret;
use mixdog_reach_wire::Signer as _;
use mixdog_reach_wire::SoftwareKey;
use mixdog_reach_wire::contract;
use mixdog_reach_wire::pairing::Paired;
use mixdog_reach_wire::pairing::PairingError;
use mixdog_reach_wire::pairing::PhoneCompares;
use mixdog_reach_wire::pairing::PhoneDescription;
use mixdog_reach_wire::pairing::PhoneReveals;
use mixdog_reach_wire::pairing::PhoneSide;
use mixdog_reach_wire::pairing::RefusedReason;
use mixdog_reach_wire::tls::Alpn;
use serde_json::json;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

use crate::bench::Bench;
use crate::bench::Given;
use crate::bench::Known;
use crate::bench::quick;
use crate::bench::read;
use crate::bench::until;
use crate::phone::config;
use crate::phone::connect;
use crate::phone::secure;
use crate::phone::soon;
use crate::phone::upgrade;

pub fn look() -> Look {
    Look { theme: "dark".to_owned(), locale: "ko".to_owned(), reduced_motion: false }
}

/// A PC that nobody has paired with: access is off.
async fn fresh(options: Options) -> Bench {
    Bench::new(Given { enabled: false, options, ..Given::default() }).await
}

/// Starts a pairing and paints the screen's first frame.
async fn start(bench: &mut Bench) -> (String, StandInScreen) {
    let id = bench.gateway.start_pairing(look()).await.unwrap();
    let mut screen = bench.screens.recv().await.unwrap();
    assert_eq!(next(&mut screen).await, ToScreen::Look(look()));
    assert_eq!(next(&mut screen).await, ToScreen::Intro);
    assert!(!screen.is_before_the_person(), "there is nothing to see yet");
    screen.press(FromScreen::Ready).await;
    until("the screen's turn", || screen.is_before_the_person()).await;
    (id, screen)
}

async fn next(screen: &mut StandInScreen) -> ToScreen {
    soon("the next thing on the screen", screen.shown()).await.expect("the core holds the screen")
}

/// Asks for a code by `press` and reads it as a camera would.
async fn code(screen: &mut StandInScreen, press: FromScreen) -> Invitation {
    screen.press(press).await;
    match next(screen).await {
        ToScreen::Code { invitation } => Invitation::from_text(invitation.as_str()).unwrap(),
        other => panic!("a code, not {other:?}"),
    }
}

/// The screen asks for the digits, and says of which phone.
async fn asked(screen: &mut StandInScreen) -> PhoneDescription {
    match next(screen).await {
        ToScreen::Digits { phone, again: false } => phone,
        other => panic!("the question for the digits, not {other:?}"),
    }
}

/// What a person types who reads it off the phone.
fn read_off(compares: &PhoneCompares) -> FromScreen {
    FromScreen::Typed(Digits::read(compares.code().as_str()).unwrap())
}

/// Six digits that the phone does not show.
fn others(compares: &PhoneCompares) -> FromScreen {
    let code: u32 = compares.code().as_str().parse().unwrap();
    FromScreen::Typed(Digits::read(&format!("{:06}", (code + 1) % 1_000_000)).unwrap())
}

/// A phone's connection for a pairing.
struct Dialled {
    key: Arc<SoftwareKey>,
    socket: WebSocketStream<TlsStream<TcpStream>>,
}

impl Dialled {
    async fn new(bench: &Bench, invitation: &Invitation) -> Self {
        Self::with(bench, invitation, Arc::new(SoftwareKey::generate().unwrap())).await
    }

    async fn with(bench: &Bench, invitation: &Invitation, key: Arc<SoftwareKey>) -> Self {
        assert!(invitation.endpoints().all(|endpoint| endpoint.port() == bench.port));
        let stream = secure(bench.address(), config(&key, invitation.host(), Alpn::Pairing)).await.unwrap();
        let (socket, answer) = upgrade(stream, contract::UPGRADE_PATH, &[]).await.unwrap();
        assert!(answer.headers().get(contract::CORE_VERSION_HEADER).is_none(), "a stranger is not told the version");
        Self { key, socket }
    }

    async fn say(&mut self, text: String) {
        self.socket.send(Message::text(text)).await.unwrap();
    }

    /// The host's next message; `None` when it has closed.
    async fn hear(&mut self) -> Option<String> {
        loop {
            match soon("the host's next message", self.socket.next()).await {
                Some(Ok(Message::Text(text))) => return Some(text.as_str().to_owned()),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return None,
            }
        }
    }

    /// Up to the reveal, which is made and not sent.
    async fn challenged(&mut self, invitation: &Invitation) -> Result<PhoneReveals, PairingError> {
        let described = PhoneDescription::new("내 휴대폰", "SM-F966N").unwrap();
        let (side, hello) = PhoneSide::begin(invitation, &self.key.public_key(), &described)?;
        self.say(hello).await;
        side.challenge(&self.hear().await.expect("the host answers"))
    }

    /// The phone's part up to its six digits.
    async fn reveal(&mut self, invitation: &Invitation) -> PhoneCompares {
        let reveals = self.challenged(invitation).await.unwrap();
        self.say(reveals.reveal()).await;
        reveals.sent()
    }

    async fn answer(&mut self, compares: PhoneCompares) -> Result<Paired, PairingError> {
        compares.answer(&self.hear().await.expect("the host answers"))
    }
}

/// Nothing came of it: no phone, no access, nothing stored, and the port is closed again.
async fn nothing_changed(bench: &Bench) {
    let state = bench.state(|state| state.listener.state == Listening::Off).await;
    assert!(state.phones.is_empty() && !state.enabled && !bench.gateway.is_pairing());
    assert!(bench.around.stored.lock().unwrap().is_empty() && read(&bench.file()).is_none());
    assert!(bench.told().is_empty() && bench.hub.is_empty(), "a pairing never reaches the core");
    assert!(TcpStream::connect(bench.address()).await.is_err());
}

async fn ended(bench: &mut Bench, id: &str) -> PairingEnd {
    loop {
        let update = soon("the pairing's end", bench.updates.recv()).await.unwrap();
        assert_eq!(update.pairing_id, id);
        match update.state {
            PairingState::Open => {}
            PairingState::Ended => return update.reason.unwrap(),
            PairingState::Paired => panic!("it ended with a phone"),
        }
    }
}

#[tokio::test]
#[allow(clippy::disallowed_methods, reason = "make the list unwritable and then restore it")]
async fn a_failed_removal_takes_precedence_over_a_settings_failure() {
    use mixdog_reach::state::PhonesProblem;

    let mut bench = fresh(quick()).await;
    *bench.around.refuses_settings.lock().unwrap() = Some("disk full".into());
    let (_, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    let mut phone = Dialled::new(&bench, &invitation).await;
    let compares = phone.reveal(&invitation).await;
    asked(&mut screen).await;
    screen.press(read_off(&compares)).await;
    let id = phone.answer(compares).await.unwrap().association_id.to_string();
    assert!(matches!(next(&mut screen).await, ToScreen::Paired { .. }));
    screen.press(FromScreen::Leave).await;
    assert_eq!(next(&mut screen).await, ToScreen::Bye);
    screen.end();
    until("the pairing ends", || !bench.gateway.is_pairing()).await;

    let problem = || bench.gateway.read().problem.unwrap().reason;
    assert_eq!(problem(), PhonesProblem::SettingsUnwritten);
    let folder = bench.file().parent().unwrap().to_owned();
    let aside = folder.with_extension("aside");
    std::fs::rename(&folder, &aside).unwrap();
    std::fs::write(&folder, "").unwrap();
    assert!(matches!(bench.gateway.remove(&id).await, Err(ReachError::Storage(_))));
    assert_eq!(problem(), PhonesProblem::PhonesUnwritten);
    std::fs::remove_file(&folder).unwrap();
    std::fs::rename(&aside, &folder).unwrap();
    bench.gateway.remove(&id).await.unwrap();
    assert_eq!(problem(), PhonesProblem::SettingsUnwritten);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_is_paired_and_connects() {
    let mut bench = fresh(quick()).await;
    let (id, mut screen) = start(&mut bench).await;
    assert!(bench.gateway.is_pairing());
    let invitation = code(&mut screen, FromScreen::Start).await;
    assert_eq!(invitation.host(), bench.host);

    let mut phone = Dialled::new(&bench, &invitation).await;
    let compares = phone.reveal(&invitation).await;
    let described = asked(&mut screen).await;
    assert_eq!((described.name(), described.model()), ("내 휴대폰", "SM-F966N"));
    assert!(bench.gateway.read().phones.is_empty() && !bench.gateway.read().enabled, "nothing before the person has said so");

    screen.press(read_off(&compares)).await;
    let paired = phone.answer(compares).await.unwrap();
    assert_eq!(paired.host_name.as_deref(), Some("서재 PC"));
    assert_eq!(next(&mut screen).await, ToScreen::Paired { phone: described });

    let open = bench.updates.recv().await.unwrap();
    assert_eq!(serde_json::to_value(open).unwrap(), json!({ "pairingId": id, "state": "open" }));
    let update = bench.updates.recv().await.unwrap();
    let named = json!({ "id": paired.association_id, "name": "내 휴대폰", "model": "SM-F966N" });
    assert_eq!(serde_json::to_value(update).unwrap(), json!({ "pairingId": id, "state": "paired", "phone": named }));

    // A pairing turns access on, and the phone gets in with the key it was paired with.
    assert_eq!(*bench.around.stored.lock().unwrap(), [Settings { enabled: true, port: bench.port, outside: None }]);
    let known = Known { id: paired.association_id.to_string(), key: phone.key.clone(), name: "내 휴대폰".to_owned() };
    let mut rpc = connect(&bench, &known).await;
    assert!(rpc.works().await);
    let state = bench.gateway.read();
    assert!(state.enabled && state.phones.len() == 1 && state.phones[0].id == paired.association_id.as_str() && state.phones[0].paired_at > 0);
    assert!(read(&bench.file()).unwrap().contains(&known.id));

    screen.press(FromScreen::Leave).await;
    assert_eq!(next(&mut screen).await, ToScreen::Bye);
    screen.end();
    until("the person's own desktop", || screen.is_gone()).await;
    until("the pairing's end", || !bench.gateway.is_pairing()).await;
    assert!(bench.updates.try_recv().is_err(), "`paired` was the last word");
    assert!(rpc.works().await, "and the port stays open");
}

/// Everything a client on this PC can read while a pairing goes on, against everything only the screen may know.
#[tokio::test(flavor = "multi_thread")]
async fn no_client_hears_the_code_or_the_digits() {
    let mut bench = fresh(quick()).await;
    let states = bench.gateway.watch();
    let (id, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    let mut phone = Dialled::new(&bench, &invitation).await;
    let compares = phone.reveal(&invitation).await;
    asked(&mut screen).await;
    let digits = compares.code().as_str().to_owned();
    screen.press(read_off(&compares)).await;
    phone.answer(compares).await.unwrap();
    next(&mut screen).await;
    let mut told = vec![format!("{:?}", *states.borrow()), serde_json::to_string(&*states.borrow()).unwrap(), id.clone()];
    told.extend(bench.told());
    while let Ok(update) = bench.updates.try_recv() {
        told.push(format!("{update:?} {}", serde_json::to_string(&update).unwrap()));
    }
    let text = invitation.to_text();
    let told = told.join("\n");
    assert!(told.contains("\"paired\""));
    // The tail of the text holds the secret whole, whatever stands before it.
    for hidden in [text.as_str(), &text.as_str()[60..], &format!("\"{digits}\"")] {
        assert!(!told.contains(hidden), "{told}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn digits_that_differ_store_nothing_and_end_it() {
    let mut bench = fresh(quick()).await;
    let (id, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    let mut phone = Dialled::new(&bench, &invitation).await;
    let compares = phone.reveal(&invitation).await;
    asked(&mut screen).await;
    // A slip of the fingers: they may be typed again, twice.
    for _ in 0..2 {
        screen.press(others(&compares)).await;
        assert!(matches!(next(&mut screen).await, ToScreen::Digits { again: true, .. }));
    }
    let (right, wrong) = (read_off(&compares), others(&compares));
    screen.press(wrong).await;
    assert_eq!(phone.answer(compares).await, Err(PairingError::Refused(RefusedReason::Different)));
    assert_eq!(next(&mut screen).await, ToScreen::Ended(Ended::Different));
    // Neither a second thought nor a new code: the pairing is over, and the person can only go.
    screen.press(right).await;
    screen.press(FromScreen::NewCode).await;
    screen.press(FromScreen::Leave).await;
    assert_eq!(next(&mut screen).await, ToScreen::Bye);
    screen.end();
    assert_eq!(ended(&mut bench, &id).await, PairingEnd::Different);
    nothing_changed(&bench).await;
}

/// Digits answer the question for those of one phone. Before it and after the phone has gone they mean nothing, and a new phone needs
/// new ones.
#[tokio::test(flavor = "multi_thread")]
async fn digits_count_only_for_the_phone_that_is_asked_about() {
    let mut bench = fresh(quick()).await;
    let (id, mut screen) = start(&mut bench).await;
    let early = FromScreen::Typed(Digits::read("000000").unwrap());
    screen.press(early).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    screen.press(early).await;
    let mut phone = Dialled::new(&bench, &invitation).await;
    let old = read_off(&phone.reveal(&invitation).await);
    asked(&mut screen).await;
    drop(phone);
    assert_eq!(next(&mut screen).await, ToScreen::Ended(Ended::Left));
    screen.press(old).await;

    let invitation = code(&mut screen, FromScreen::NewCode).await;
    let mut other = Dialled::new(&bench, &invitation).await;
    let compares = other.reveal(&invitation).await;
    asked(&mut screen).await;
    mixdog_rt::time::sleep(Duration::from_millis(200)).await;
    assert!(bench.gateway.read().phones.is_empty(), "no earlier answer was taken for this phone's");
    screen.press(FromScreen::Leave).await;
    assert_eq!(other.answer(compares).await, Err(PairingError::Refused(RefusedReason::Cancelled)));
    assert_eq!(next(&mut screen).await, ToScreen::Bye);
    screen.end();
    assert_eq!(ended(&mut bench, &id).await, PairingEnd::Left);
    nothing_changed(&bench).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_speaks_while_the_person_compares_is_out() {
    let mut bench = fresh(quick()).await;
    let (_, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    let mut phone = Dialled::new(&bench, &invitation).await;
    let reveals = phone.challenged(&invitation).await.unwrap();
    let reveal = reveals.reveal();
    phone.say(reveal.clone()).await;
    asked(&mut screen).await;
    phone.say(reveal).await;
    assert_eq!(next(&mut screen).await, ToScreen::Ended(Ended::Failed));
    screen.press(FromScreen::Typed(Digits::read("000000").unwrap())).await;
    assert_eq!(phone.hear().await, None);
    screen.press(FromScreen::Leave).await;
    assert_eq!(next(&mut screen).await, ToScreen::Bye);
    screen.end();
    nothing_changed(&bench).await;
}

/// A phone that never stops sending, though nothing it sends means anything, does not keep the person from leaving.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_floods_does_not_hold_the_person() {
    let mut bench = fresh(quick()).await;
    let (_, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    let mut phone = Dialled::new(&bench, &invitation).await;
    phone.reveal(&invitation).await;
    asked(&mut screen).await;
    let flood = tokio::spawn(async move {
        let mut sent = 0u32;
        while phone.socket.feed(Message::Ping(Default::default())).await.is_ok() {
            sent += 1;
            if sent.is_multiple_of(4096) && phone.socket.flush().await.is_err() {
                break;
            }
        }
        sent
    });
    assert_eq!(next(&mut screen).await, ToScreen::Ended(Ended::Left), "the phone is let go of");
    let sent = soon("the end of the flood", flood).await.unwrap();
    assert!(sent > 0);
    screen.press(FromScreen::Leave).await;
    assert_eq!(next(&mut screen).await, ToScreen::Bye);
    screen.end();
    nothing_changed(&bench).await;
}

/// The first fragment and every continuation have a mask but no payload. No message ever ends.
#[tokio::test]
async fn empty_fragments_cannot_hold_up_a_press_or_keep_a_pairing_open() {
    for press in [true, false] {
        let mut bench = fresh(quick()).await;
        let (_, mut screen) = start(&mut bench).await;
        let invitation = code(&mut screen, FromScreen::Start).await;
        let mut phone = Dialled::new(&bench, &invitation).await;
        let compares = phone.reveal(&invitation).await;
        asked(&mut screen).await;
        let stream = phone.socket.get_mut();
        stream.write_all(&[1, 128, 0, 0, 0, 0]).await.unwrap();
        let fragments = [0, 128, 0, 0, 0, 0].repeat(12_000);
        stream.write_all(&fragments).await.unwrap();
        if press {
            screen.press(others(&compares)).await;
        }
        let ended = mixdog_rt::time::timeout(Duration::from_millis(500), next(&mut screen)).await.expect("the screen answers at once");
        if press {
            assert!(matches!(ended, ToScreen::Digits { again: true, .. }), "{ended:?}");
        } else {
            assert_eq!(ended, ToScreen::Ended(Ended::Left));
        }
        assert!(bench.gateway.read().phones.is_empty());
    }
}

/// A phone's WebSocket may ask now and then whether the host is there.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_may_ping_while_the_person_compares() {
    let mut bench = fresh(quick()).await;
    let (_, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    let mut phone = Dialled::new(&bench, &invitation).await;
    let compares = phone.reveal(&invitation).await;
    asked(&mut screen).await;
    // As many as in the ten minutes a person may take, one every fifteen seconds. Each is answered.
    for n in 0..40u8 {
        phone.socket.send(Message::Ping(vec![n].into())).await.unwrap();
        let answer = soon("the host's answer to a ping", phone.socket.next()).await.unwrap().unwrap();
        assert_eq!(answer, Message::Pong(vec![n].into()));
    }
    screen.press(read_off(&compares)).await;
    assert!(phone.answer(compares).await.is_ok());
}

/// After its time a code is no code, and the new one has another secret.
#[tokio::test(flavor = "multi_thread")]
async fn a_code_has_an_end_and_a_new_one_a_new_secret() {
    let mut bench = fresh(Options { code_lasts: Duration::from_millis(600), ..quick() }).await;
    let (_, mut screen) = start(&mut bench).await;
    let old = code(&mut screen, FromScreen::Start).await;
    let mut early = Dialled::new(&bench, &old).await;
    assert_eq!(next(&mut screen).await, ToScreen::Ended(Ended::Expired));
    // Connected while the code was good, and too late with the secret.
    assert_eq!(early.challenged(&old).await.err(), Some(PairingError::Refused(RefusedReason::Used)));
    // Between two codes nobody is waited for.
    let stranger = SoftwareKey::generate().unwrap();
    assert!(secure(bench.address(), config(&Arc::new(stranger), bench.host, Alpn::Pairing)).await.is_err());

    let new = code(&mut screen, FromScreen::NewCode).await;
    let mut late = Dialled::new(&bench, &new).await;
    assert_eq!(late.challenged(&old).await.err(), Some(PairingError::Refused(RefusedReason::Expired)));
    let mut phone = Dialled::new(&bench, &new).await;
    phone.reveal(&new).await;
    asked(&mut screen).await;
}

/// "A new code" while the old one is still good takes the old one back.
#[tokio::test(flavor = "multi_thread")]
async fn a_code_that_was_replaced_is_no_code() {
    let mut bench = fresh(quick()).await;
    let (_, mut screen) = start(&mut bench).await;
    let old = code(&mut screen, FromScreen::Start).await;
    let new = code(&mut screen, FromScreen::NewCode).await;
    let mut phone = Dialled::new(&bench, &old).await;
    assert_eq!(phone.challenged(&old).await.err(), Some(PairingError::Refused(RefusedReason::Expired)));
    let mut phone = Dialled::new(&bench, &new).await;
    phone.reveal(&new).await;
    asked(&mut screen).await;
}

/// Somebody who guesses changes nothing. The first phone that knows the secret has the one try, and when it fails, whether by
/// a wrong reveal, a late one or none, the code is gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_code_is_good_for_one_phone_and_one_try() {
    let mut bench = fresh(Options { reveal_within: Duration::from_millis(300), ..quick() }).await;
    let (_, mut screen) = start(&mut bench).await;
    let mut press = FromScreen::Start;
    for fails in ["wrong", "late", "gone"] {
        let invitation = code(&mut screen, press).await;
        press = FromScreen::NewCode;
        let guess = Invitation::new(invitation.host(), PairingSecret::random().unwrap(), 1024, vec!["10.0.0.1".parse().unwrap()]).unwrap();
        let mut stranger = Dialled::new(&bench, &invitation).await;
        assert_eq!(stranger.challenged(&guess).await.err(), Some(PairingError::Refused(RefusedReason::Expired)));
        let mut beside = Dialled::new(&bench, &invitation).await;

        let mut phone = Dialled::new(&bench, &invitation).await;
        let reveals = phone.challenged(&invitation).await.unwrap();
        assert_eq!(beside.challenged(&invitation).await.err(), Some(PairingError::Refused(RefusedReason::Used)), "the second phone with the code");
        match fails {
            "wrong" => {
                let other = json!({ "type": "reveal", "reveal": "A".repeat(43) }).to_string();
                assert_ne!(other, reveals.reveal());
                phone.say(other).await;
            }
            "late" => {
                assert_eq!(phone.hear().await, None);
            }
            _ => drop(phone),
        }
        assert_eq!(next(&mut screen).await, ToScreen::Ended(Ended::Failed), "{fails}");
        let again = SoftwareKey::generate().unwrap();
        assert!(secure(bench.address(), config(&Arc::new(again), bench.host, Alpn::Pairing)).await.is_err(), "{fails}: nobody is waited for");
    }
}

/// While access is off, a pairing opens the port for a pairing and for nothing else.
#[tokio::test(flavor = "multi_thread")]
async fn a_pairing_lets_no_paired_phone_in() {
    let phone = Known::new("a");
    let mut bench = Bench::new(Given { enabled: false, ..Given::knowing(&[&phone]) }).await;
    let (id, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    assert!(secure(bench.address(), config(&phone.key, bench.host, Alpn::Phone)).await.is_err());
    Dialled::with(&bench, &invitation, phone.key.clone()).await;
    assert!(bench.told().is_empty() && bench.hub.is_empty());
    assert_eq!(bench.gateway.write(None, Some(4711)).await, Err(ReachError::PairingUnderWay), "the code names the port");
    bench.gateway.cancel_pairing(&id).unwrap();
}

/// The code names the port that phones can dial: the new one when the person has just changed it, and the same one to the end of
/// the pairing whatever the config file says meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn a_code_names_the_port_that_is_open() {
    let mut bench = Bench::new(Given::default()).await;
    bench.listening().await;
    bench.port = crate::bench::free_port();
    bench.gateway.write(None, Some(bench.port)).await.unwrap();
    let (id, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    drop(Dialled::new(&bench, &invitation).await);

    let later = crate::bench::free_port();
    bench.gateway.apply(Settings { enabled: true, port: later, outside: None });
    let invitation = code(&mut screen, FromScreen::NewCode).await;
    drop(Dialled::new(&bench, &invitation).await);
    bench.gateway.cancel_pairing(&id).unwrap();
    screen.end();
    bench.state(|state| state.listener.addresses == [format!("192.168.0.7:{later}")]).await;
}

/// A new port that turns out to be taken, and a pairing started before anybody knows: it waits for what comes of the new port and
/// does not take the old one's success for it. One thread, so that nothing happens between the two calls.
#[tokio::test]
async fn a_pairing_does_not_start_on_the_last_ports_word() {
    let bench = Bench::new(Given::default()).await;
    bench.listening().await;
    let other = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = other.local_addr().unwrap().port();
    bench.gateway.write(None, Some(port)).await.unwrap();
    assert_eq!(bench.gateway.start_pairing(look()).await, Err(ReachError::Listener(format!("another program has port {port}"))));
}

#[tokio::test(flavor = "multi_thread")]
async fn there_is_one_pairing_at_a_time_and_a_client_can_end_it() {
    let mut bench = fresh(quick()).await;
    let (id, mut screen) = start(&mut bench).await;
    assert_eq!(bench.gateway.start_pairing(look()).await.as_ref(), Ok(&id));
    assert!(bench.screens.try_recv().is_err(), "there is no second screen");
    assert_eq!(bench.gateway.cancel_pairing("another"), Err(ReachError::NoSuchPairing));

    let invitation = code(&mut screen, FromScreen::Start).await;
    let mut phone = Dialled::new(&bench, &invitation).await;
    let compares = phone.reveal(&invitation).await;
    asked(&mut screen).await;
    bench.gateway.cancel_pairing(&id).unwrap();
    assert_eq!(phone.answer(compares).await, Err(PairingError::Refused(RefusedReason::Cancelled)));
    assert_eq!(next(&mut screen).await, ToScreen::Bye);
    assert!(!screen.is_gone(), "it has a moment to go by itself");
    screen.end();
    assert_eq!(ended(&mut bench, &id).await, PairingEnd::Cancelled);
    assert!(screen.is_gone());
    // Whoever hears of the end can start again at once.
    let (other, _screen) = start(&mut bench).await;
    assert_ne!(other, id);
    bench.gateway.cancel_pairing(&other).unwrap();
}

/// However the screen fails the person, they get their desktop back and nothing is stored.
#[tokio::test(flavor = "multi_thread")]
async fn a_screen_that_fails_ends_the_pairing() {
    let options = Options { screen_silence: Duration::from_millis(500), screen_ready: Duration::from_millis(500), ..quick() };
    // Its program ends while the person compares.
    let mut bench = fresh(options.clone()).await;
    let (id, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    let mut phone = Dialled::new(&bench, &invitation).await;
    let compares = phone.reveal(&invitation).await;
    asked(&mut screen).await;
    screen.end();
    assert_eq!(phone.answer(compares).await, Err(PairingError::Refused(RefusedReason::Cancelled)));
    assert_eq!(ended(&mut bench, &id).await, PairingEnd::Screen);
    nothing_changed(&bench).await;

    // It hangs: it says nothing, and does not go when it is told to either.
    let (id, screen) = start(&mut bench).await;
    for _ in 0..8 {
        mixdog_rt::time::sleep(Duration::from_millis(100)).await;
        screen.press(FromScreen::Alive).await;
    }
    assert!(screen.is_before_the_person(), "as long as it says that it is alive, it stays");
    assert_eq!(ended(&mut bench, &id).await, PairingEnd::Screen);
    assert!(screen.is_gone());
    nothing_changed(&bench).await;

    // It never paints its first frame: then the person never sees it.
    let id = bench.gateway.start_pairing(look()).await.unwrap();
    let screen = bench.screens.recv().await.unwrap();
    screen.press(FromScreen::Alive).await;
    assert_eq!(ended(&mut bench, &id).await, PairingEnd::Screen);
    assert!(screen.is_gone() && !screen.is_before_the_person());

    // There is no such program.
    *bench.stand_in.refuses.lock().unwrap() = Some("not found".to_owned());
    assert_eq!(bench.gateway.start_pairing(look()).await, Err(ReachError::Screen("not found".to_owned())));
    nothing_changed(&bench).await;
}

/// Ten minutes without a hand on it end a pairing. A screen that is alive is no hand.
#[tokio::test(flavor = "multi_thread")]
async fn a_pairing_nobody_touches_ends() {
    let mut bench = fresh(Options { idle: Duration::from_millis(600), ..quick() }).await;
    let (id, mut screen) = start(&mut bench).await;
    let began = std::time::Instant::now();
    mixdog_rt::time::sleep(Duration::from_millis(400)).await;
    code(&mut screen, FromScreen::Start).await;
    let alive = async {
        loop {
            screen.press(FromScreen::Alive).await;
            mixdog_rt::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::select! {
        end = ended(&mut bench, &id) => assert_eq!(end, PairingEnd::Idle),
        never = alive => never,
    }
    assert!(began.elapsed() > Duration::from_millis(900), "the press began the time anew");
    assert!(screen.is_gone());
    nothing_changed(&bench).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pairing_needs_a_plain_look() {
    let bench = fresh(quick()).await;
    let strange = Look { theme: "Your PC is locked".to_owned(), ..look() };
    assert_eq!(bench.gateway.start_pairing(strange).await, Err(ReachError::Look));
    nothing_changed(&bench).await;
}

/// A computer in no network says how to connect the phone by cable. The network that this makes brings the code (ADR 0043).
#[tokio::test(flavor = "multi_thread")]
async fn without_a_network_the_code_comes_with_the_cable() {
    let mut bench = fresh(quick()).await;
    let addresses = |bench: &Bench, now: &[&str]| {
        *bench.around.addresses.lock().unwrap() = now.iter().map(|address| address.parse().unwrap()).collect();
        bench.gateway.network_changed();
    };
    addresses(&bench, &["127.0.0.1"]);
    let (_, mut screen) = start(&mut bench).await;
    screen.press(FromScreen::Start).await;
    assert_eq!(next(&mut screen).await, ToScreen::Cable { code: false });
    addresses(&bench, &["127.0.0.1", "192.168.42.37"]);
    let ToScreen::Code { invitation } = next(&mut screen).await else { panic!("expected the code") };
    let invitation = Invitation::from_text(invitation.as_str()).unwrap();
    assert_eq!(invitation.endpoints().map(|at| at.ip().to_string()).collect::<Vec<_>>(), ["192.168.42.37"]);
    // The cable is out again before a phone has come.
    addresses(&bench, &["127.0.0.1"]);
    assert_eq!(next(&mut screen).await, ToScreen::Cable { code: false });
}

/// Over the cable nobody else can come in: the phone is paired without digits.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_at_the_cable_needs_no_digits() {
    let route_io = Some(mixdog_rt::testing::tokens().interactive_io);
    let mut bench = fresh(Options { route_io, ..quick() }).await;
    *bench.around.cable.lock().unwrap() = true;
    let (id, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    let mut phone = Dialled::new(&bench, &invitation).await;
    let compares = phone.reveal(&invitation).await;
    assert!(matches!(next(&mut screen).await, ToScreen::Paired { .. }));
    let paired = phone.answer(compares).await.unwrap();
    assert_eq!(bench.gateway.read().phones[0].id, paired.association_id.as_str());
    screen.press(FromScreen::Leave).await;
    assert_eq!(next(&mut screen).await, ToScreen::Bye);
    screen.end();
    until("the pairing's end", || !bench.gateway.is_pairing()).await;
    let mut updates = std::iter::from_fn(|| bench.updates.try_recv().ok());
    assert!(updates.all(|update| update.pairing_id == id && update.reason.is_none()), "it did not end without a phone");
}

/// With a network the person can ask for the cable. The code shown before is none then, and they can go back to one.
#[tokio::test(flavor = "multi_thread")]
async fn a_person_may_ask_for_the_cable_and_go_back() {
    let mut bench = fresh(quick()).await;
    let (_, mut screen) = start(&mut bench).await;
    let old = code(&mut screen, FromScreen::Start).await;
    screen.press(FromScreen::Cable).await;
    assert_eq!(next(&mut screen).await, ToScreen::Cable { code: true });
    let stranger = SoftwareKey::generate().unwrap();
    assert!(secure(bench.address(), config(&Arc::new(stranger), bench.host, Alpn::Pairing)).await.is_err(), "nobody is waited for");
    let again = code(&mut screen, FromScreen::NewCode).await;
    assert_ne!(again.to_text().as_str(), old.to_text().as_str());
    screen.press(FromScreen::Cable).await;
    assert_eq!(next(&mut screen).await, ToScreen::Cable { code: true });
    bench.around.addresses.lock().unwrap().push("192.168.42.37".parse().unwrap());
    bench.gateway.network_changed();
    let ToScreen::Code { invitation } = next(&mut screen).await else { panic!("expected the code") };
    let invitation = Invitation::from_text(invitation.as_str()).unwrap();
    assert!(invitation.endpoints().any(|at| at.ip().to_string() == "192.168.42.37"));
}

/// The list cannot be written: the phone hears that it is not paired, and it is not known until the next start either.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_cannot_be_stored_is_not_paired() {
    let mut bench = fresh(quick()).await;
    let (_, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    let mut phone = Dialled::new(&bench, &invitation).await;
    let compares = phone.reveal(&invitation).await;
    asked(&mut screen).await;
    // A file where the list's folder has to be.
    crate::bench::write(bench.file().parent().unwrap(), "");
    screen.press(read_off(&compares)).await;
    assert_eq!(phone.answer(compares).await, Err(PairingError::Refused(RefusedReason::Failed)));
    assert_eq!(next(&mut screen).await, ToScreen::Ended(Ended::Failed));
    assert!(bench.gateway.read().phones.is_empty() && !bench.gateway.read().enabled);
}

/// A phone that is paired once more with the key it has takes its own old place, and its old connection ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_is_in_the_list_once() {
    let phone = Known::new("old name");
    let mut bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let mut before = connect(&bench, &phone).await;
    let (_, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    let mut dialled = Dialled::with(&bench, &invitation, phone.key.clone()).await;
    let compares = dialled.reveal(&invitation).await;
    asked(&mut screen).await;
    screen.press(read_off(&compares)).await;
    let paired = dialled.answer(compares).await.unwrap();
    assert_eq!(before.end().await, Some(1008));
    assert_eq!(bench.around.ended.lock().unwrap().as_slice(), std::slice::from_ref(&phone.id));
    let phones = bench.gateway.read().phones;
    assert_eq!(phones.iter().map(|phone| (&phone.id, phone.name.as_str())).collect::<Vec<_>>(), [(&paired.association_id.to_string(), "내 휴대폰")]);
}

/// The first pairing after the list was damaged keeps the damaged one beside the new one.
#[tokio::test(flavor = "multi_thread")]
async fn a_pairing_keeps_a_damaged_list_aside() {
    let mut bench = Bench::new(Given { enabled: false, phones: Some("{\"version\":1,\"pho".to_owned()), ..Given::default() }).await;
    let (_, mut screen) = start(&mut bench).await;
    let invitation = code(&mut screen, FromScreen::Start).await;
    let mut phone = Dialled::new(&bench, &invitation).await;
    let compares = phone.reveal(&invitation).await;
    asked(&mut screen).await;
    screen.press(read_off(&compares)).await;
    phone.answer(compares).await.unwrap();
    let state = bench.gateway.read();
    assert!(state.problem.is_none() && state.phones.len() == 1);
    assert!(read(&bench.file()).unwrap().contains(state.phones[0].id.as_str()));
}

/// The core stops in the middle: the screen goes, and with it the pairing.
#[tokio::test(flavor = "multi_thread")]
async fn a_pairing_ends_with_the_core() {
    let mut bench = fresh(quick()).await;
    let (id, mut screen) = start(&mut bench).await;
    code(&mut screen, FromScreen::Start).await;
    let gateway = bench.gateway.clone();
    let stopping = tokio::spawn(async move { gateway.stop().await });
    assert_eq!(next(&mut screen).await, ToScreen::Bye);
    screen.end();
    stopping.await.unwrap();
    assert!(screen.is_gone());
    assert_eq!(ended(&mut bench, &id).await, PairingEnd::Cancelled);
    nothing_changed(&bench).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drain_ends_pairing_but_leaves_a_phone_connected() {
    let phone = Known::new("a");
    let mut bench = Bench::new(Given::knowing(&[&phone])).await;
    bench.listening().await;
    let mut rpc = connect(&bench, &phone).await;
    let (id, mut screen) = start(&mut bench).await;
    bench.gateway.draining(true);
    assert_eq!(next(&mut screen).await, ToScreen::Bye);
    screen.end();
    assert_eq!(ended(&mut bench, &id).await, PairingEnd::Cancelled);
    assert_eq!(bench.gateway.start_pairing(look()).await, Err(ReachError::Stopping));
    assert!(rpc.works().await);
    bench.gateway.draining(false);
    let (_, _screen) = start(&mut bench).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_change_replaces_only_an_unused_code() {
    let mut bench = fresh(quick()).await;
    let (_, mut screen) = start(&mut bench).await;
    let old = code(&mut screen, FromScreen::Start).await;
    *bench.around.addresses.lock().unwrap() = vec!["10.0.0.5".parse().unwrap()];
    bench.gateway.network_changed();
    let shown = mixdog_rt::time::timeout(Duration::from_secs(1), next(&mut screen)).await.unwrap();
    let ToScreen::Code { invitation } = shown else { panic!("expected new code") };
    let new = Invitation::from_text(invitation.as_str()).unwrap();
    assert_eq!(new.endpoints().next().unwrap().ip().to_string(), "10.0.0.5");
    let mut phone = Dialled::new(&bench, &old).await;
    assert_eq!(phone.challenged(&old).await.err(), Some(PairingError::Refused(RefusedReason::Expired)));
    let mut phone = Dialled::new(&bench, &new).await;
    let compares = phone.reveal(&new).await;
    asked(&mut screen).await;
    *bench.around.addresses.lock().unwrap() = vec!["10.0.0.6".parse().unwrap()];
    bench.gateway.network_changed();
    screen.press(others(&compares)).await;
    assert!(matches!(next(&mut screen).await, ToScreen::Digits { again: true, .. }), "the phone is still there");
}

#[tokio::test]
async fn stop_shortens_a_farewell_that_began_during_the_drain() {
    let mut bench = fresh(quick()).await;
    let (_, mut screen) = start(&mut bench).await;
    bench.gateway.draining(true);
    assert_eq!(next(&mut screen).await, ToScreen::Bye);
    mixdog_rt::time::timeout(Duration::from_secs(1), bench.gateway.stop()).await.unwrap();
    assert!(screen.is_gone());
}

#[tokio::test(flavor = "multi_thread")]
async fn from_outside_only_a_paired_key_gets_through_while_both_switches_are_on() {
    use mixdog_app_protocol::v2::reach::{ReachOutsideSettings, ReachOutsideState};
    let phone = Known::new("Phone");
    let mut given = Given::knowing(&[&phone]);
    given.options.outside_loopback = true;
    let mut bench = Bench::new(given).await;
    bench.listening().await;
    let tls = |alpn| config(&phone.key, bench.host, alpn);
    assert!(secure(bench.address(), tls(Alpn::Phone)).await.is_err());
    let outside = |on| Some(ReachOutsideSettings { on, way: "fixed home.iptime.org:22690".into() });
    bench.gateway.configure(None, None, outside(true)).await.unwrap();
    let open = bench.state(|s| s.outside.state == ReachOutsideState::Open).await;
    assert_eq!(open.outside.address.as_deref(), Some("home.iptime.org:22690"));
    assert_eq!(open.outside.last_came_at, None);
    let (_, mut screen) = start(&mut bench).await;
    let _invitation = code(&mut screen, FromScreen::Start).await;
    assert!(secure(bench.address(), config(&phone.key, bench.host, Alpn::Pairing)).await.is_err());
    let mut rpc = connect(&bench, &phone).await;
    assert!(rpc.works().await);
    let came = bench.gateway.read().outside.last_came_at.unwrap();
    let off = bench.gateway.configure(None, None, outside(false)).await.unwrap();
    assert_eq!(off.outside.state, ReachOutsideState::Off);
    assert!(secure(bench.address(), config(&phone.key, bench.host, Alpn::Phone)).await.is_err());
    assert!(soon("the outside phone is disconnected", rpc.next()).await.is_err());
    screen.press(FromScreen::Leave).await;
    bench.gateway.stop().await;
    assert_eq!(serde_json::from_str::<serde_json::Value>(&read(&bench.file()).unwrap()).unwrap()["phones"][0]["lastCameAt"], came);
}
