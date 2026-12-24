//! One connection for one file, from the dial to its end.

use std::future::Future;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use mixdog_parcel::{
    Control, Ended, Facts, Held, Landed, OfferId, Progress, Role, Side, Store, Volume, Why, Worker, already_landed, give_way, open, receive, refuse, send,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::cut::Cut;
use super::notes::{Notes, Receiving};
use super::table::Work;
use super::{FileFailure, FileWay, OwnThread, Shared, on_a_thread};

/// Notes that a file landed before anybody hears of it.
struct Landing {
    store: Box<dyn Store>,
    id: OfferId,
    notes: Notes,
}

impl Store for Landing {
    fn held(&mut self) -> io::Result<Held> {
        self.store.held()
    }

    fn tail(&mut self, held: u64, length: usize) -> io::Result<Vec<u8>> {
        self.store.tail(held, length)
    }

    fn volume(&mut self) -> io::Result<Option<Volume>> {
        self.store.volume()
    }

    fn begin(&mut self, facts: &Facts, from: u64) -> io::Result<()> {
        self.store.begin(facts, from)
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.store.write(at, bytes)
    }

    fn checkpoint(&mut self, held: u64) -> io::Result<()> {
        self.store.checkpoint(held)
    }

    fn finish(&mut self) -> io::Result<Landed> {
        let landed = self.store.finish()?;
        // The file is there, whether or not that can be written down.
        let _ = self.notes.change(|content| {
            if let Some(receiving) = content.receives.get_mut(&self.id) {
                receiving.landed = Some(landed.clone());
            }
        });
        Ok(landed)
    }

    fn discard(&mut self) -> io::Result<()> {
        self.store.discard()?;
        self.notes.change(|content| drop(content.receives.remove(&self.id))).map(drop)
    }
}

/// What the keeper gives a connection.
pub(super) struct Seat {
    pub id: OfferId,
    pub way: FileWay,
    pub work: Work,
    pub control: Control,
    pub progress: watch::Sender<Progress>,
    pub cut: CancellationToken,
}

/// How long a shelf may take to open a file. The core waits no longer for the first word.
const OPEN_WITHIN: Duration = Duration::from_secs(20);

/// What `work` gives, unless the line is let go before or the shelf takes too long. One that never answers keeps a thread, but not a line
/// that others wait for.
async fn opened<T: Send + 'static>(cut: &CancellationToken, work: impl FnOnce() -> io::Result<T> + Send + 'static) -> Result<io::Result<T>, Ended> {
    tokio::select! {
        opened = on_a_thread(work) => Ok(opened),
        () = cut.cancelled() => Err(Ended::Broken("it was let go".to_owned())),
        () = tokio::time::sleep(OPEN_WITHIN) => Err(Ended::Broken("the shelf does not answer".to_owned())),
    }
}

pub(super) async fn carry(shared: &Arc<Shared>, seat: Seat) -> Result<Option<Landed>, Ended> {
    let Seat { id, way, work, control, progress, cut } = seat;
    let broken = |error: &dyn std::fmt::Display| Ended::Broken(error.to_string());
    let dialling = shared.pinned.open_for_file();
    let stream = tokio::select! {
        stream = dialling => stream.map_err(|error| broken(&error))?,
        () = cut.cancelled() => return Err(broken(&"it was let go")),
    };
    let mut stream = Cut::new(stream, &cut);
    open(&mut stream, id, if way == FileWay::ToPhone { Role::Receiver } else { Role::Sender }).await?;
    match work {
        Work::TellOfLanding => already_landed(stream).await.map(|()| None),
        Work::GiveUp(why) => Err(turned_down(stream, why.why(), "this phone cannot go on with it").await),
        Work::Receive(offer) => {
            let opening = {
                let (shelf, notes, offer) = (shared.shelf.clone(), shared.notes.clone(), offer.clone());
                opened(&cut, move || {
                    // Before the first byte, so that what a transfer leaves is found again.
                    notes.change(|content| {
                        content.receives.entry(offer.id).or_insert_with(|| Receiving { offer: offer.clone(), landed: None });
                    })?;
                    let mut store = shelf.store(&offer)?;
                    let missing = offer.size.saturating_sub(store.held()?.bytes);
                    let volume = store.volume()?;
                    Ok((store, volume, missing))
                })
            };
            let (store, volume, missing) = match opening.await? {
                Ok(opened) => opened,
                Err(error) => return Err(turned_down(stream, why_of(&error, Why::Unwritable), &error.to_string()).await),
            };
            let has_room = shared.with(|table| {
                table.receives(&offer);
                volume.is_none_or(|volume| table.has_room(&id, volume, missing))
            });
            if !has_room {
                return Err(turned_down(stream, Why::NoSpace, "there is no room beside the other files").await);
            }
            let landing = Box::new(Landing { store, id, notes: shared.notes.clone() });
            let sharing = || shared.with(|table| table.received_now());
            let gives_way = give_way(control.clone(), progress.subscribe(), shared.pinned.talked(), sharing);
            beside(receive(stream, landing, offer.facts(), &OwnThread, control, progress), gives_way).await.map(Some)
        }
        Work::Send(sending) => {
            let shelf = shared.shelf.clone();
            match opened(&cut, move || shelf.source(&sending.source)).await? {
                Ok(source) => send(stream, source, &OwnThread, control, progress).await.map(|_| None),
                Err(error) => Err(turned_down(stream, why_of(&error, Why::Unreadable), &error.to_string()).await),
            }
        }
    }
}

impl FileFailure {
    /// The same in the words that go over the line.
    fn why(self) -> Why {
        match self {
            Self::Changed => Why::Changed,
            Self::NoSpace => Why::NoSpace,
            Self::Unreadable => Why::Unreadable,
            Self::Unwritable => Why::Unwritable,
            Self::UnknownOffer | Self::PhoneRemoved => Why::UnknownOffer,
            Self::Protocol | Self::NoSession | Self::NoDownloads | Self::TooOld | Self::Refused => Why::Protocol,
        }
    }

    /// Why this phone ended a transfer for good; `None` when it may try again, or when the core did it and says so itself.
    pub(super) fn of(ended: &Ended) -> Option<Self> {
        let Ended::Stopped { why, by: Side::Here, .. } = ended else { return None };
        match why {
            Why::Later | Why::Cancelled => None,
            Why::Changed => Some(Self::Changed),
            Why::NoSpace => Some(Self::NoSpace),
            Why::Unreadable => Some(Self::Unreadable),
            Why::Unwritable => Some(Self::Unwritable),
            Why::UnknownOffer => Some(Self::UnknownOffer),
            Why::Protocol => Some(Self::Protocol),
        }
    }
}

fn why_of(error: &io::Error, why: Why) -> Why {
    match error.kind() {
        io::ErrorKind::ResourceBusy => Why::Later,
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Why::NoSpace,
        _ => why,
    }
}

/// Tells the core that this phone does not go on.
async fn turned_down<S: AsyncRead + AsyncWrite>(stream: S, why: Why, detail: &str) -> Ended {
    refuse(stream, why, Some(detail)).await;
    Ended::Stopped { why, by: Side::Here, detail: Some(detail.to_owned()) }
}

/// `work` to its end, and `other` for as long as that takes.
async fn beside<T>(work: impl Future<Output = T>, other: impl Future<Output = ()>) -> T {
    let (mut work, mut other) = (std::pin::pin!(work), std::pin::pin!(other));
    tokio::select! {
        done = &mut work => done,
        () = &mut other => work.await,
    }
}

/// A thread for each transfer: a disk of a phone can take its time.
impl Worker for OwnThread {
    fn run(&self, job: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        std::thread::Builder::new().name("parcel".to_owned()).spawn(job).map(drop)
    }
}
