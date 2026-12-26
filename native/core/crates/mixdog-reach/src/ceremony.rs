//! A pairing from the core's side: the conversation with the pairing screen, and the phone that answers its code.
//!
//! The screen shows an introduction, then a code. The first phone that knows the code's secret takes it: it proves its key and
//! its value, both work out six digits, the phone shows them and the person types them here. Only when they are the same is the phone
//! stored, and only then told. A phone at the other end of a USB cable needs no digits: nobody else can come in that way.
//! A code is good for two minutes and one phone; "a new code" is a new secret. Where there is no address for a code, and when the
//! person asks for it, the screen says how to connect the phone by cable, and the code comes with the address that this brings.

use std::net::IpAddr;
use std::sync::Arc;

use futures::SinkExt as _;
use futures::StreamExt as _;
use mixdog_reach_wire::Invitation;
use mixdog_reach_wire::KeyDigest;
use mixdog_reach_wire::PairingSecret;
use mixdog_reach_wire::PublicKey;
use mixdog_reach_wire::pairing;
use mixdog_reach_wire::pairing::HostChallenges;
use mixdog_reach_wire::pairing::HostCompares;
use mixdog_reach_wire::pairing::HostSide;
use mixdog_reach_wire::pairing::PairingError;
use mixdog_reach_wire::pairing::RefusedReason;
use mixdog_rt::TaskClass;
use mixdog_rt::time::Instant;
use tokio::sync::oneshot;
use tokio::sync::watch;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

use crate::addresses::invitation_addresses;
use crate::door::PairingSocket;
use crate::gateway::Inner;
use crate::screen::Ended;
use crate::screen::FromScreen;
use crate::screen::Look;
use crate::screen::ScreenLink;
use crate::screen::ToScreen;
use crate::state::PairedPhone;
use crate::state::PairingEnd;
use crate::state::PairingState;
use crate::state::PairingUpdate;
use crate::strangers::Stranger;

/// A code that is shown and that no phone has used.
pub(crate) struct Waiting {
    pub(crate) host: HostSide,
    /// A proved phone, or `None` if the network changed before a phone took the code.
    pub(crate) arrived: oneshot::Sender<Option<Arrived>>,
}

/// A phone whose digits the screen can show.
pub(crate) struct Arrived {
    phone: PhoneSocket,
    key: PublicKey,
    compares: HostCompares,
    /// It is the phone that is plugged in.
    cable: bool,
}

/// What a phone's first message came to.
pub(crate) enum Greeting {
    /// The code is this phone's.
    Right(Box<HostChallenges>, oneshot::Sender<Option<Arrived>>),
    Wrong(PairingError),
    NobodyWaits,
}

/// The pings and pongs a phone may send in a whole pairing: one every few seconds for as long as a person may take. A phone that
/// sends them without end would keep the core reading, and the person's own word waiting behind them.
const MOST_PINGS: u32 = 200;

/// How often the digits may be typed. A slip of the fingers is no attack, and nobody who tries numbers gets far with three.
const TRIES: u8 = 3;

/// The phone's end of a pairing: one JSON text a frame.
struct PhoneSocket {
    socket: PairingSocket,
    inner: Arc<Inner>,
    pings_left: u32,
}

impl PhoneSocket {
    /// The phone's next message; `None` when it has gone, or sent something else or too much.
    async fn hear(&mut self) -> Option<String> {
        loop {
            match self.socket.next().await? {
                Ok(Message::Text(text)) => return Some(text.as_str().to_owned()),
                Ok(Message::Ping(_) | Message::Pong(_)) if self.pings_left > 0 => self.pings_left -= 1,
                _ => return None,
            }
        }
    }

    /// Whether the connection took `text` in time.
    async fn say(&mut self, text: String) -> bool {
        let sent = self.socket.send(Message::Text(text.into()));
        matches!(mixdog_rt::time::timeout(self.inner.options.reveal_within, sent).await, Ok(Ok(())))
    }

    /// Says goodbye and waits a moment for the phone's, so that the last message is read before the socket goes.
    async fn part(mut self) {
        let farewell = self.inner.options.farewell;
        let _ = mixdog_rt::time::timeout(farewell, async {
            let _ = WebSocketStream::close(&mut self.socket, None).await;
            while let Some(Ok(_)) = self.socket.next().await {}
        })
        .await;
    }

    async fn refuse(mut self, reason: RefusedReason) {
        if self.say(pairing::refused(reason)).await {
            self.part().await;
        }
    }

    /// [`refuse`](Self::refuse) without anybody waiting for it.
    fn dismiss(self, reason: RefusedReason) {
        mixdog_rt::spawn("reach.dismiss", TaskClass::Work, self.refuse(reason));
    }
}

/// A connection made for a pairing, after its upgrade. Until it has said the secret it is a stranger's like any other.
pub(crate) async fn greet(inner: &Arc<Inner>, socket: PairingSocket, key: PublicKey, deadline: Instant, stranger: Stranger, cable: bool) {
    let mut phone = PhoneSocket { socket, inner: Arc::clone(inner), pings_left: MOST_PINGS };
    let hello = tokio::select! {
        () = inner.stop.cancelled() => return,
        hello = mixdog_rt::time::timeout_at(deadline, phone.hear()) => hello,
    };
    let Ok(Some(hello)) = hello else { return };
    let refused = match inner.hello(&key, &hello) {
        Greeting::Right(challenges, arrived) => {
            drop(stranger);
            // When the phone fails here, the screen hears of it because `arrived` is dropped.
            if let Some(compares) = prove(&mut phone, *challenges).await
                && let Err(Some(late)) = arrived.send(Some(Arrived { phone, key, compares, cable }))
            {
                late.phone.refuse(RefusedReason::Cancelled).await;
            }
            return;
        }
        Greeting::NobodyWaits | Greeting::Wrong(PairingError::Spent) => RefusedReason::Used,
        // A secret that is not the one shown now is an older code's.
        Greeting::Wrong(PairingError::Secret) => RefusedReason::Expired,
        Greeting::Wrong(PairingError::Version) => RefusedReason::Version,
        // Not a phone of ours: it gets no answer.
        Greeting::Wrong(_) => return,
    };
    phone.refuse(refused).await;
}

/// Challenge and reveal: afterwards both ends can work out the digits.
async fn prove(phone: &mut PhoneSocket, challenges: HostChallenges) -> Option<HostCompares> {
    let within = phone.inner.options.reveal_within;
    if !phone.say(challenges.challenge()).await {
        return None;
    }
    let reveal = mixdog_rt::time::timeout(within, phone.hear()).await.ok()??;
    challenges.reveal(&reveal).inspect_err(|error| tracing::warn!(%error, "a phone that knew the code failed the pairing")).ok()
}

/// Where the conversation stands.
enum Step {
    /// The screen says what a pairing is. No code yet.
    Introducing,
    /// A code is shown, good until `until` or for the first phone.
    Showing { arrival: oneshot::Receiver<Option<Arrived>>, until: Instant },
    /// The screen says how to connect the phone by cable, until there is an address that is none of `known`.
    Plugging { interfaces: watch::Receiver<Vec<(IpAddr, u8)>>, known: Vec<IpAddr> },
    /// The phone shows six digits. The only step in which typed ones mean anything. `left`: how often they may still be others.
    Comparing { arrived: Box<Arrived>, left: u8 },
    /// An end is shown. `again`: the person may ask for a new code.
    Over { again: bool },
}

enum Event {
    Cancelled,
    Said(FromScreen),
    /// The screen's program ended or hangs.
    ScreenGone,
    Idle,
    Arrived(Box<Arrived>),
    /// The phone that had taken the code did not finish.
    PhoneFailed,
    NetworkChanged,
    Expired,
    /// The phone went away, or spoke when it had nothing to say, while the person compares.
    PhoneLeft,
}

impl Step {
    /// What the phone's side of the step brings.
    async fn next(&mut self) -> Event {
        match self {
            Self::Introducing | Self::Over { .. } => std::future::pending().await,
            Self::Showing { arrival, until } => tokio::select! {
                biased;
                () = mixdog_rt::time::sleep_until(*until) => Event::Expired,
                arrived = arrival => match arrived {
                    Ok(Some(arrived)) => Event::Arrived(Box::new(arrived)),
                    Ok(None) => Event::NetworkChanged,
                    Err(_) => Event::PhoneFailed,
                },
            },
            Self::Plugging { interfaces, known } => {
                let come = interfaces.wait_for(|now| invitation_addresses(now.iter().map(|&(ip, _)| ip)).iter().any(|address| !known.contains(address)));
                let come = come.await.is_ok();
                if come { Event::NetworkChanged } else { std::future::pending().await }
            }
            Self::Comparing { arrived, .. } => match arrived.phone.hear().await {
                Some(_) => Event::PhoneFailed,
                None => Event::PhoneLeft,
            },
        }
    }
}

pub(crate) struct Ceremony {
    inner: Arc<Inner>,
    id: String,
    /// The digest of this PC's key, for the invitation.
    host: KeyDigest,
    link: ScreenLink,
    cancel: CancellationToken,
    /// The screen no longer takes what it is told.
    deaf: bool,
}

/// How a pairing came out: `Ok` with a phone.
type Outcome = Result<(), PairingEnd>;

impl Ceremony {
    pub(crate) fn new(inner: Arc<Inner>, id: String, host: KeyDigest, link: ScreenLink, cancel: CancellationToken) -> Self {
        Self { inner, id, host, link, cancel, deaf: false }
    }

    /// The screen leaves first. If Windows is locked, a separate thread handles the return. Then say how
    /// it ended, unless a phone was paired, which has been said.
    pub(crate) async fn run(mut self, look: Look) -> Option<PairingUpdate> {
        self.tell(PairingState::Open, None);
        let outcome = self.conduct(look).await;
        self.inner.withdraw_code();
        self.link.stage.leave();
        self.show(ToScreen::Bye);
        // The core's stop does not wait for a screen that hangs as long as a person would.
        let stop = &self.inner.stop;
        let farewell = async {
            stop.cancelled().await;
            mixdog_rt::time::sleep(self.inner.options.farewell).await;
        };
        tokio::select! {
            () = farewell => {},
            () = mixdog_rt::time::sleep(self.inner.options.screen_silence) => {},
            () = async {while self.link.from.recv().await.is_some() {}} => {},
        }
        let end = outcome.err()?;
        Some(PairingUpdate { pairing_id: self.id, state: PairingState::Ended, phone: None, reason: Some(end) })
    }

    fn tell(&self, state: PairingState, phone: Option<PairedPhone>) {
        self.inner.core.pairing_updated(PairingUpdate { pairing_id: self.id.clone(), state, phone, reason: None });
    }

    /// Never waits: a screen that leaves this many lines unread shows none of them either.
    fn show(&mut self, what: ToScreen) {
        self.deaf |= self.link.to.try_send(what).is_err();
    }

    /// The introduction, painted and then brought before the person.
    async fn come_up(&mut self, look: Look) -> Outcome {
        self.show(ToScreen::Look(look));
        self.show(ToScreen::Intro);
        let by = Instant::now() + self.inner.options.screen_ready;
        loop {
            let said = tokio::select! {
                () = self.cancel.cancelled() => return Err(PairingEnd::Cancelled),
                said = mixdog_rt::time::timeout_at(by, self.link.from.recv()) => said,
            };
            match said {
                Ok(Some(FromScreen::Ready)) => break,
                // Nobody has seen it yet, so nobody has pressed anything.
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return Err(PairingEnd::Screen),
            }
        }
        self.link.stage.show().map_err(|error| {
            tracing::error!(%error, "the pairing screen could not be shown");
            PairingEnd::Screen
        })
    }

    async fn conduct(&mut self, look: Look) -> Outcome {
        self.come_up(look).await?;
        let (silence, idle) = (self.inner.options.screen_silence, self.inner.options.idle);
        let (mut heard, mut pressed) = (Instant::now(), Instant::now());
        // What leaving now means. It changes when the person has decided.
        let mut outcome: Outcome = Err(PairingEnd::Left);
        let mut step = Step::Introducing;
        loop {
            let event = tokio::select! {
                biased;
                () = self.cancel.cancelled() => Event::Cancelled,
                () = std::future::ready(()), if self.deaf => Event::ScreenGone,
                said = self.link.from.recv() => said.map_or(Event::ScreenGone, Event::Said),
                () = mixdog_rt::time::sleep_until(heard + silence) => Event::ScreenGone,
                () = mixdog_rt::time::sleep_until(pressed + idle) => Event::Idle,
                // A socket that is always readable must not keep a press or a deadline waiting.
                event = step.next() => event,
            };
            let said = match event {
                Event::Said(said) => {
                    heard = Instant::now();
                    if said.is_input() {
                        pressed = heard;
                    }
                    said
                }
                Event::Arrived(arrived) if arrived.cable => {
                    step = self.pair(*arrived).await.map_or_else(
                        |ended| self.over(ended),
                        |()| {
                            outcome = Ok(());
                            Step::Over { again: false }
                        },
                    );
                    continue;
                }
                Event::Arrived(arrived) => {
                    self.show(ToScreen::Digits { phone: arrived.compares.phone().clone(), again: false });
                    step = Step::Comparing { arrived, left: TRIES };
                    continue;
                }
                Event::NetworkChanged => {
                    step = self.show_code();
                    continue;
                }
                Event::Expired => {
                    self.inner.withdraw_code();
                    step = self.over(Ended::Expired);
                    continue;
                }
                Event::PhoneFailed => {
                    step = self.over(Ended::Failed);
                    continue;
                }
                Event::PhoneLeft => {
                    step = self.over(Ended::Left);
                    continue;
                }
                Event::Cancelled | Event::ScreenGone | Event::Idle => {
                    if let Step::Comparing { arrived, .. } = step {
                        arrived.phone.dismiss(RefusedReason::Cancelled);
                    }
                    let end = match event {
                        Event::Cancelled => PairingEnd::Cancelled,
                        Event::Idle => PairingEnd::Idle,
                        _ => PairingEnd::Screen,
                    };
                    return outcome.map_err(|decided| if decided == PairingEnd::Left { end } else { decided });
                }
            };
            // What was pressed counts only where the screen has a button for it; a press that comes too late means nothing.
            step = match (said, step) {
                (FromScreen::Leave, step) => {
                    if let Step::Comparing { arrived, .. } = step {
                        arrived.phone.dismiss(RefusedReason::Cancelled);
                    }
                    return outcome;
                }
                (FromScreen::Start, Step::Introducing) | (FromScreen::NewCode, Step::Showing { .. } | Step::Plugging { .. } | Step::Over { again: true }) => {
                    self.show_code()
                }
                (FromScreen::Cable, Step::Showing { .. } | Step::Over { again: true }) => self.show_cable(),
                (FromScreen::Typed(digits), Step::Comparing { arrived, left }) => {
                    if digits.are(arrived.compares.code()) {
                        match self.pair(*arrived).await {
                            Ok(()) => {
                                outcome = Ok(());
                                Step::Over { again: false }
                            }
                            Err(ended) => self.over(ended),
                        }
                    } else if left > 1 {
                        self.show(ToScreen::Digits { phone: arrived.compares.phone().clone(), again: true });
                        Step::Comparing { arrived, left: left - 1 }
                    } else {
                        arrived.phone.dismiss(RefusedReason::Different);
                        outcome = Err(PairingEnd::Different);
                        self.over(Ended::Different)
                    }
                }
                (_, step) => step,
            };
        }
    }

    fn over(&mut self, ended: Ended) -> Step {
        self.show(ToScreen::Ended(ended));
        // Numbers that differ are the one end after which nothing goes on: somebody else may have been at the other side.
        Step::Over { again: ended != Ended::Different }
    }

    fn show_cable(&mut self) -> Step {
        self.inner.withdraw_code();
        let interfaces = self.inner.interfaces.subscribe();
        let known = self.inner.invitation_addresses();
        self.show(ToScreen::Cable { code: !known.is_empty() });
        Step::Plugging { interfaces, known }
    }

    /// A new secret, and with it a new code in place of any before.
    fn show_code(&mut self) -> Step {
        if self.inner.invitation_addresses().is_empty() {
            return self.show_cable();
        }
        let (arrived, arrival) = oneshot::channel();
        let invitation = self.inner.offer(|port, addresses| {
            let secret = PairingSecret::random().map_err(|error| error.to_string())?;
            let invitation = Invitation::new(self.host, secret, port, addresses).map_err(|error| error.to_string())?;
            Ok((Waiting { host: HostSide::new(&invitation), arrived }, invitation))
        });
        let invitation = match invitation {
            Ok(invitation) => invitation,
            Err(error) => {
                tracing::warn!(error, "there is no code to show");
                self.inner.withdraw_code();
                return self.over(Ended::Failed);
            }
        };
        self.show(ToScreen::Code { invitation: invitation.to_text() });
        Step::Showing { arrival, until: Instant::now() + self.inner.options.code_lasts }
    }

    /// The phone is the person's. It is stored first and told then: one that was told and not stored would
    /// knock at a door that does not know it.
    async fn pair(&mut self, arrived: Arrived) -> Result<(), Ended> {
        let Arrived { mut phone, key, compares, .. } = arrived;
        let described = compares.phone().clone();
        let id = match self.inner.add(&key, described.name(), described.model()).await {
            Ok(id) => id,
            Err(error) => {
                tracing::error!(%error, "a phone could not be stored");
                phone.dismiss(RefusedReason::Failed);
                return Err(Ended::Failed);
            }
        };
        if !phone.say(compares.paired(&id, &self.inner.core.host_name())).await {
            self.inner.forget(&id).await;
            return Err(Ended::Left);
        }
        mixdog_rt::spawn("reach.part", TaskClass::Work, phone.part());
        self.inner.enable().await;
        self.tell(PairingState::Paired, Some(PairedPhone { id: id.to_string(), name: described.name().to_owned(), model: described.model().to_owned() }));
        self.show(ToScreen::Paired { phone: described });
        Ok(())
    }
}
