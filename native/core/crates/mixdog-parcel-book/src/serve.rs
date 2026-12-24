//! A connection for a file, from its first message to its end.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use mixdog_app_protocol_params::v2::files::FileFailure;
use mixdog_app_protocol_params::v2::files::FileState;
use mixdog_app_protocol_params::v2::files::FileWay;
use mixdog_parcel::Control;
use mixdog_parcel::Ended;
use mixdog_parcel::Progress;
use mixdog_parcel::Role;
use mixdog_parcel::Source;
use mixdog_parcel::State;
use mixdog_parcel::Store as _;
use mixdog_parcel::Volume;
use mixdog_parcel::Why;
use mixdog_parcel::already_landed;
use mixdog_parcel::give_way;
use mixdog_parcel::read_open;
use mixdog_parcel::receive;
use mixdog_parcel::refuse;
use mixdog_parcel::send;
use mixdog_parcel_folder::FileSource;
use mixdog_parcel_folder::FolderStore;
use mixdog_rt::Gate;
use mixdog_rt::GateGuard;
use mixdog_rt::TaskClass;
use mixdog_rt::time;
use mixdog_rt::time::Instant;
use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::book::Book;
use crate::book::Key;
use crate::ends;
use crate::ends::Landing;
use crate::ends::OwnThread;
use crate::ends::on_a_thread;
use crate::transfer::Transfer;

/// How often others hear how far a transfer is, apart from a change of its state.
const NEWS_EVERY: Duration = Duration::from_millis(500);

/// How long a connection waits for the one before it to let go of the files. The phone does not wait much longer for its answer.
const TURN_WITHIN: Duration = Duration::from_secs(12);

/// What a connection has beside its bytes.
pub struct Line {
    /// Ends the connection at once.
    pub end: CancellationToken,
    /// When the phone's conversation last carried something: a file gives way to it.
    pub talked: watch::Receiver<Option<Instant>>,
}

/// The connection a transfer has now, as the book holds it.
pub(crate) struct Live {
    nth: u64,
    pub(crate) control: Control,
    pub(crate) progress: watch::Receiver<Progress>,
    paused: watch::Sender<bool>,
    pub(crate) end: CancellationToken,
}

impl Live {
    pub(crate) fn pause(&self, on: bool) {
        if on {
            self.control.pause()
        } else {
            self.control.go_on()
        }
        self.paused.send_replace(on);
    }
}

/// This computer's end.
enum End {
    Folder(FolderStore),
    File(FileSource),
}

/// This computer's end, looked at.
struct Opened {
    end: End,
    /// The volume a file goes to, if it says anything, and the bytes that are still to come there.
    needs: Option<(Volume, u64)>,
}

/// What becomes of a connection once it has said which file it is for.
enum Seat {
    Taken(Box<Seated>),
    /// The file landed on an earlier one, which broke before the phone heard of it.
    Landed,
    Refused(Why),
    /// It ended, or a newer one took its place.
    Gone,
}

struct Seated {
    key: Key,
    nth: u64,
    end: End,
    facts: mixdog_parcel::Facts,
    control: Control,
    progress: (watch::Sender<Progress>, watch::Receiver<Progress>),
    paused: watch::Receiver<bool>,
    turn: GateGuard,
}

/// Counts a connection for as long as it is served.
struct Serving(Arc<Book>);

impl Serving {
    fn new(book: &Arc<Book>) -> Self {
        book.serving.send_modify(|serving| *serving += 1);
        Self(Arc::clone(book))
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        self.0.serving.send_modify(|serving| *serving -= 1);
    }
}

impl Book {
    /// Takes a connection that `phone` made for a file, whose key its handshake has proved. Returns at once.
    pub fn serve<S>(self: &Arc<Self>, phone: &str, stream: S, line: Line)
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (serving, phone) = (Serving::new(self), phone.to_owned());
        mixdog_rt::spawn("files.serve", TaskClass::Work, async move {
            serving.0.attend(phone, stream, line).await;
            drop(serving);
        });
    }

    async fn attend<S>(self: &Arc<Self>, phone: String, mut stream: S, line: Line)
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let open = match time::timeout(self.options.open_within, read_open(&mut stream)).await {
            Ok(Ok(open)) => open,
            Ok(Err(ended)) if ended.why().is_some() => return refuse(stream, Why::Protocol, None).await,
            Ok(Err(_)) | Err(_) => return,
        };
        let key = Key { phone, id: open.offer };
        match self.seat(key, open.role, &line.end).await {
            Seat::Taken(seated) => self.carry(*seated, stream, line).await,
            Seat::Landed => drop(already_landed(stream).await),
            Seat::Refused(why) => refuse(stream, why, None).await,
            Seat::Gone => {}
        }
    }

    /// Whether a connection may have the transfer, and this computer's end of it if so. A phone that asks for what is not its own, or
    /// for nothing there is, hears the same.
    async fn seat(self: &Arc<Self>, key: Key, role: Role, end: &CancellationToken) -> Seat {
        let (turn, nth, transfer) = {
            let mut pages = self.pages();
            let Some(row) = pages.row(&key) else { return Seat::Refused(Why::UnknownOffer) };
            if (row.transfer.way == FileWay::ToComputer) != (role == Role::Sender) {
                return Seat::Refused(Why::UnknownOffer);
            }
            if row.transfer.way == FileWay::ToComputer && row.transfer.state == FileState::Done {
                return Seat::Landed;
            }
            if !row.transfer.waits() {
                return Seat::Refused(Why::UnknownOffer);
            }
            row.newest += 1;
            if let Some(live) = &row.live {
                live.end.cancel();
            }
            (row.turn.clone(), row.newest, row.transfer.clone())
        };
        let turn = match time::timeout(TURN_WITHIN, turn.enter(end)).await {
            Ok(Ok(turn)) => turn,
            Ok(Err(_)) => return Seat::Gone,
            Err(_) => return Seat::Refused(Why::Later),
        };
        let (facts, as_seen) = (transfer.facts(), self.options.volume.clone());
        let opened = on_a_thread(move || match transfer.way {
            FileWay::ToComputer => {
                let mut store = ends::open_folder(&transfer)?;
                let missing = transfer.size.saturating_sub(store.held()?.bytes);
                let needs = store.volume()?.map(|volume| (as_seen(volume), missing));
                Ok(Some(Opened { end: End::Folder(store), needs }))
            }
            FileWay::ToPhone => Ok(ends::open_source(&transfer)?.map(|source| Opened { end: End::File(source), needs: None })),
        })
        .await
        .and_then(|opened| opened);

        let seat = {
            let mut pages = self.pages();
            let needs = opened.as_ref().ok().and_then(Option::as_ref).and_then(|opened| opened.needs);
            let is_short = needs.is_some_and(|(volume, missing)| volume.room(pages.promised(volume.number, &key)) < missing);
            let Some(row) = pages.row(&key) else { return Seat::Refused(Why::UnknownOffer) };
            if let Some((volume, _)) = needs {
                row.volume = Some(volume.number);
            }
            // Anything may have happened while this one waited.
            match (opened, row.transfer.state) {
                _ if row.newest != nth => Seat::Gone,
                (_, FileState::Done) if row.transfer.way == FileWay::ToComputer => Seat::Landed,
                _ if !row.transfer.waits() => Seat::Refused(Why::UnknownOffer),
                (Err(error), _) if error.kind() == io::ErrorKind::ResourceBusy => Seat::Refused(Why::Later),
                (Err(error), _) => {
                    tracing::info!(%error, "a file that was agreed cannot be opened");
                    let to_computer = row.transfer.way == FileWay::ToComputer;
                    let (failure, why) = if to_computer { (FileFailure::Unwritable, Why::Unwritable) } else { (FileFailure::Unreadable, Why::Unreadable) };
                    self.change(row, |transfer| (transfer.state, transfer.why) = (FileState::Failed, Some(failure)));
                    Seat::Refused(why)
                }
                (Ok(None), _) => {
                    self.change(row, |transfer| (transfer.state, transfer.why) = (FileState::Failed, Some(FileFailure::Changed)));
                    Seat::Refused(Why::Changed)
                }
                // The others were promised the room, or somebody has taken it since the offer.
                (Ok(Some(_)), _) if is_short => {
                    self.change(row, |transfer| (transfer.state, transfer.why) = (FileState::Failed, Some(FileFailure::NoSpace)));
                    Seat::Refused(Why::NoSpace)
                }
                (Ok(Some(Opened { end: opened, .. })), state) => {
                    let (control, progress) = (Control::new(), watch::channel(Progress::default()));
                    let paused = watch::Sender::new(false);
                    let seen = paused.subscribe();
                    let live = Live { nth, control: control.clone(), progress: progress.1.clone(), paused, end: end.clone() };
                    if state == FileState::Paused {
                        live.pause(true);
                    } else {
                        self.change(row, |transfer| transfer.state = FileState::Moving);
                    }
                    row.live = Some(live);
                    Seat::Taken(Box::new(Seated { key: key.clone(), nth, end: opened, facts, control, progress, paused: seen, turn }))
                }
            }
        };
        if let Seat::Refused(Why::Unwritable | Why::Unreadable | Why::Changed | Why::NoSpace) = seat {
            self.note().await;
        }
        seat
    }

    /// The transfer over this connection, to its end or the connection's.
    async fn carry<S>(self: &Arc<Self>, seated: Seated, stream: S, line: Line)
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let Seated { key, nth, end, facts, control, progress: (out, mut progress), paused, turn } = seated;
        let sharing = || self.pages().received_from(&key.phone);
        let gives_way = matches!(end, End::Folder(_)).then(|| give_way(control.clone(), progress.clone(), line.talked, sharing));
        let mut work: Pin<Box<dyn Future<Output = Result<(), Ended>> + Send>> = match end {
            End::Folder(store) => {
                let landing = Box::new(Landing { store, book: Arc::clone(self), key: key.clone() });
                Box::pin(async move { receive(stream, landing, facts, &OwnThread, control, out).await.map(drop) })
            }
            End::File(source) => {
                let source: Box<dyn Source> = Box::new(source);
                Box::pin(async move { send(stream, source, &OwnThread, control, out).await.map(drop) })
            }
        };
        let mut beside = std::pin::pin!(async {
            tokio::join!(
                async {
                    if let Some(gives_way) = gives_way {
                        gives_way.await
                    }
                },
                async {
                    paused_for(paused, self.options.paused_stays).await;
                    line.end.cancel();
                }
            );
        });
        let mut beside_is_over = false;
        let mut say_at: Option<Instant> = None;
        let mut said_at: Option<Instant> = None;
        let ended = loop {
            tokio::select! {
                ended = &mut work => break ended,
                () = &mut beside, if !beside_is_over => beside_is_over = true,
                Ok(()) = progress.changed() => {
                    // At the start nobody has looked at what is held, and 0 would be wrong.
                    if progress.borrow_and_update().state != State::Starting {
                        say_at.get_or_insert_with(|| said_at.map_or_else(Instant::now, |at| at + NEWS_EVERY));
                    }
                }
                () = time::sleep_until(say_at.unwrap_or_else(Instant::now)), if say_at.is_some() => {
                    (say_at, said_at) = (None, Some(Instant::now()));
                    self.moved(&key, nth, progress.borrow().held);
                }
            }
        };
        let last = *progress.borrow();
        let left = self.settle(&key, nth, &ended, last);
        // The next connection for the same file may have the folder now.
        drop(turn);
        if let Some((transfer, turn)) = left {
            self.throw_away(&transfer, turn);
        }
        self.note().await;
    }

    fn moved(&self, key: &Key, nth: u64, held: u64) {
        let mut pages = self.pages();
        if let Some(row) = pages.row(key).filter(|row| row.live.as_ref().is_some_and(|live| live.nth == nth) && row.transfer.waits()) {
            self.change(row, |transfer| transfer.held = held);
        }
    }

    /// What the end of a connection means for the transfer. Answers it when a partial file may be left that nobody goes on with: a
    /// cancel that comes just behind a break finds the connection putting away what it has.
    fn settle(&self, key: &Key, nth: u64, ended: &Result<(), Ended>, last: Progress) -> Option<(Transfer, Arc<Gate>)> {
        let mut pages = self.pages();
        let row = pages.row(key)?;
        if row.live.as_ref().is_some_and(|live| live.nth == nth) {
            row.live = None;
        }
        // Another one is at the door already: the transfer goes on.
        let goes_on = row.newest != nth;
        let to = match (ended, row.transfer.state) {
            // Also when it was cancelled a moment too late.
            (Ok(()), _) => Some((FileState::Done, None)),
            (Err(ended), FileState::Moving | FileState::Paused) => match ended.why() {
                None | Some(Why::Later) if goes_on || row.transfer.state == FileState::Paused => None,
                None | Some(Why::Later) => Some((FileState::Waiting, None)),
                Some(Why::Cancelled) => Some((FileState::Cancelled, None)),
                Some(why) => Some((FileState::Failed, Some(failure_of(why)))),
            },
            // It was ended here, and the connection only followed.
            (Err(_), _) => None,
        };
        if let Err(ended) = ended {
            tracing::debug!(%ended, "a connection for a file ended");
        }
        self.change(row, |transfer| {
            if let Some((state, why)) = to {
                (transfer.state, transfer.why) = (state, why);
            }
            if ended.is_ok() {
                transfer.held = transfer.size;
            } else if last.state != State::Starting && transfer.waits() {
                transfer.held = last.held;
            }
        });
        let is_left = ended.is_err() && row.transfer.way == FileWay::ToComputer && !row.transfer.keeps_a_partial();
        is_left.then(|| (row.transfer.clone(), row.turn.clone()))
    }
}

fn failure_of(why: Why) -> FileFailure {
    match why {
        Why::Changed => FileFailure::Changed,
        Why::NoSpace => FileFailure::NoSpace,
        Why::Unreadable => FileFailure::Unreadable,
        Why::Unwritable => FileFailure::Unwritable,
        Why::UnknownOffer => FileFailure::UnknownOffer,
        Why::Protocol | Why::Cancelled | Why::Later => FileFailure::Protocol,
    }
}

/// Until `paused` has been true for `stays` without a break. Never, once nobody can pause it any more.
async fn paused_for(mut paused: watch::Receiver<bool>, stays: Duration) {
    loop {
        if paused.wait_for(|paused| *paused).await.is_err() {
            return std::future::pending().await;
        }
        if time::timeout(stays, paused.wait_for(|paused| !*paused)).await.is_err() {
            return;
        }
    }
}
