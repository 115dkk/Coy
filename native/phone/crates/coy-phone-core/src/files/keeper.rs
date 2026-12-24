//! Keeps the transfers going: hears from the core how things stand, makes the connections, and makes them again.

use std::collections::BTreeMap;
use std::future::Future;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use mixdog_app_server_client::{CallOptions, ClientError, ClientEvent, ConnectionStatus, ProtocolClient, ProtocolClientExt, engine::Client};
use mixdog_parcel::{
    Control, Ended, Facts, From, Held, Landed, Offer, OfferId, Progress, Role, Stamp, State, Store, Volume, Why, Worker, already_landed, clean_file_name,
    give_way, open, receive, refuse, send,
};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::cut::Cut;
use super::notes::{Content, Notes, Receiving, Sending};
use super::{FileFailure, FileList, FileState, FileTransfer, FileWay, Seen, Shared, on_a_thread};
use crate::reach::hosts;

/// The files on their way at a time. The core has room for twice as many connections, so those that the phone has lost and the core
/// not yet do not keep new ones out.
const MOST_AT_ONCE: usize = 2;

const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// A line that has not moved for so long after the conversation had to connect again died with the old network.
const STALE_AFTER: Duration = Duration::from_secs(3);

/// How often the list says how far a file is.
const SHOW_EVERY: Duration = Duration::from_millis(250);

/// An offer that the core has never heard of is not made again after a week (seconds).
const OFFER_AGAIN_FOR: u64 = 7 * 24 * 60 * 60;

/// What this phone knows of the files.
pub(super) struct Table {
    rows: Vec<Row>,
    pub(super) sends: BTreeMap<OfferId, Sending>,
    receives: BTreeMap<OfferId, Receiving>,
    /// The core is being asked to take them.
    pub(super) offering: Vec<OfferId>,
    /// Counts what the core said, to tell news from a list that was read before it.
    pub(super) heard: u64,
    is_known: bool,
    /// A transfer ended, and there may be something to throw away or to forget.
    is_untidy: bool,
    is_closing: bool,
}

struct Row {
    id: OfferId,
    /// As the core last said.
    seen: Seen,
    /// When the last news of it came, and when it was last spoken of at all.
    heard: u64,
    spoken_of: u64,
    live: Option<Live>,
    /// What was held when the last connection ended.
    reached: u64,
    /// Not before this, after a connection that ended.
    not_before: Option<Instant>,
    wait: Duration,
}

struct Live {
    control: Control,
    progress: watch::Receiver<Progress>,
    cut: CancellationToken,
    /// When the conversation came back, and what was held then.
    suspect: Option<(Instant, u64)>,
}

pub(super) fn is_ended(seen: &Seen) -> bool {
    matches!(seen.state, FileState::Done | FileState::Cancelled | FileState::Refused)
}

/// What the core says of a transfer that nobody can go on with.
fn is_over(seen: &Seen) -> bool {
    let lost = matches!(seen.why, Some(FileFailure::Changed | FileFailure::UnknownOffer | FileFailure::PhoneRemoved));
    matches!(seen.state, FileState::Refused | FileState::Cancelled) || (seen.state == FileState::Failed && lost)
}

impl Table {
    pub(super) fn new(content: Content) -> Self {
        let Content { sends, receives, .. } = content;
        Self { rows: Vec::new(), sends, receives, offering: Vec::new(), heard: 0, is_known: false, is_untidy: false, is_closing: false }
    }

    /// Takes in what the core says of one transfer now.
    pub(super) fn hear(&mut self, mut seen: Seen) {
        let Ok(id) = seen.id.parse() else { return };
        // Whatever the core says: an app shows it, and a shelf names a file by it.
        seen.name = clean_file_name(&seen.name);
        self.heard += 1;
        let heard = self.heard;
        self.is_untidy |= is_ended(&seen) || is_over(&seen);
        match self.rows.iter_mut().find(|row| row.id == id) {
            Some(row) => {
                if let Some(live) = &row.live {
                    match seen.state {
                        FileState::Paused => live.control.pause(),
                        FileState::Moving => live.control.go_on(),
                        FileState::Cancelled => live.control.cancel(),
                        _ => {}
                    }
                }
                if row.seen.state == FileState::Paused && seen.state != FileState::Paused {
                    // Somebody wants it to go on. The wait was only for a line that broke.
                    row.not_before = None;
                }
                (row.seen, row.heard, row.spoken_of) = (seen, heard, heard);
            }
            None => self.rows.insert(0, Row { id, seen, heard, spoken_of: heard, live: None, reached: 0, not_before: None, wait: FIRST_WAIT }),
        }
    }

    /// Takes in the answer to a call that was made when `since` was the last that was heard. The core tells of a change before it
    /// answers, and an answer that was lost with its connection comes again as it was then: news that came meanwhile are newer, and a
    /// list that comes next is.
    pub(super) fn answered(&mut self, seen: Seen, since: u64) {
        let id = seen.id.clone();
        let heard = self.rows.iter().find(|row| row.seen.id == id).map_or(since, |row| row.heard);
        if heard <= since {
            self.hear(seen);
            self.rows.iter_mut().filter(|row| row.seen.id == id).for_each(|row| row.heard = heard);
        }
    }

    /// Takes in the whole list, which was asked for when `since` was the last that was heard.
    fn hear_all(&mut self, list: Vec<Seen>, since: u64) {
        for seen in list.into_iter().rev() {
            let newer = self.rows.iter().any(|row| row.seen.id == seen.id && row.heard > since);
            if !newer {
                self.hear(seen);
            }
        }
        // What the list does not name the core has forgotten, unless it came after the question.
        self.rows.retain(|row| row.spoken_of > since || row.live.is_some());
        self.rows.sort_by_key(|row| std::cmp::Reverse(row.seen.at));
        self.is_known = true;
    }

    pub(super) fn show(&self, seen: &Seen) -> FileTransfer {
        let row = self.rows.iter().find(|row| row.seen.id == seen.id);
        let progress = row.and_then(|row| row.live.as_ref()).map(|live| *live.progress.borrow());
        let landed = row.and_then(|row| self.receives.get(&row.id)).and_then(|receiving| receiving.landed.as_ref());
        let held = match progress {
            _ if landed.is_some() => seen.size,
            Some(progress) if progress.state != State::Starting => progress.held,
            _ => seen.held,
        };
        FileTransfer {
            id: seen.id.clone(),
            way: seen.way,
            name: seen.name.clone(),
            size: seen.size,
            from: seen.from.clone(),
            note: seen.note.clone(),
            session: seen.thread_id.as_ref().map(ToString::to_string),
            // It is here, whether or not the core has heard of it.
            state: if landed.is_some() { FileState::Done } else { seen.state },
            why: seen.why.filter(|_| landed.is_none()),
            held,
            place: landed.map(|landed| landed.place.clone()),
            at: seen.at,
            changed_at: seen.changed_at,
        }
    }

    /// Whether the core has said something of it.
    pub(super) fn knows(&self, id: &OfferId) -> bool {
        self.rows.iter().any(|row| row.id == *id)
    }

    pub(super) fn control(&self, id: &str, does: impl FnOnce(&Control)) {
        if let Some(live) = self.rows.iter().find(|row| row.seen.id == id).and_then(|row| row.live.as_ref()) {
            does(&live.control);
        }
    }

    pub(super) fn close(&mut self) {
        self.is_closing = true;
        for live in self.rows.iter().filter_map(|row| row.live.as_ref()) {
            live.cut.cancel();
        }
    }

    fn at_work(&self) -> usize {
        self.rows.iter().filter(|row| row.live.is_some()).count()
    }

    /// The conversation stands again, so the network is there. What waited goes on now, and a line that is still from before has to
    /// show that it moves.
    fn is_online(&mut self) {
        for row in &mut self.rows {
            (row.not_before, row.wait) = (None, FIRST_WAIT);
            if let Some(live) = &mut row.live {
                live.suspect = Some((Instant::now(), live.progress.borrow().held));
            }
        }
    }

    fn cut_the_stale(&mut self) {
        for live in self.rows.iter_mut().filter_map(|row| row.live.as_mut()) {
            let Some((since, held)) = live.suspect else { continue };
            let progress = *live.progress.borrow();
            if progress.held != held || progress.state == State::Paused {
                live.suspect = None;
            } else if since.elapsed() >= STALE_AFTER {
                live.cut.cancel();
            }
        }
    }

    /// When to look again although nothing happens.
    fn next_look(&self) -> Option<Instant> {
        let waits = self.rows.iter().filter(|row| row.live.is_none()).filter_map(|row| row.not_before);
        let shows = (self.at_work() > 0).then(|| Instant::now() + SHOW_EVERY);
        waits.chain(shows).min()
    }
}

enum Message {
    /// What the core has, and the last news before it was asked. `None` from a core that knows nothing of files.
    List(Option<Vec<Seen>>, u64),
    /// A connection for a file ended, or was never made.
    Ended(OfferId, Result<Option<Landed>, Ended>),
}

pub(super) async fn keep(shared: Arc<Shared>) {
    let closed = async {
        while !shared.table().is_closing {
            shared.wake.notified().await;
        }
    };
    let client = tokio::select! {
        client = shared.inner.client() => client,
        () = closed => return,
    };
    let Ok(client) = client else { return };
    let mut events = client.events();
    let (tell, mut told) = mpsc::unbounded_channel();
    read_list(&shared, &client, &tell);
    loop {
        let look = shared.table().next_look();
        tokio::select! {
            // What the core said before it answered comes first.
            biased;
            event = events.recv() => match event {
                Ok(ClientEvent::Notification(news)) if news.method == "files/changed" => {
                    #[derive(Deserialize)]
                    struct News {
                        transfer: Seen,
                    }
                    // One that does not read is of a later core's kind, and nothing this phone could do anything about.
                    if let Some(News { transfer }) = news.params.and_then(|params| News::deserialize(params).ok()) {
                        shared.table().hear(transfer);
                    }
                }
                Ok(ClientEvent::Status(ConnectionStatus::Ready { .. })) => {
                    shared.table().is_online();
                    read_list(&shared, &client, &tell);
                }
                Err(RecvError::Lagged(_)) => read_list(&shared, &client, &tell),
                Ok(ClientEvent::Status(ConnectionStatus::Closed { .. })) | Err(RecvError::Closed) => shared.table().close(),
                Ok(_) => {}
            },
            Some(message) = told.recv() => match message {
                Message::List(None, _) => shared.table().is_known = true,
                Message::List(Some(list), since) => {
                    shared.table().hear_all(list, since);
                    tidy(&shared, true).await;
                }
                Message::Ended(id, outcome) => ended(&shared, id, outcome),
            },
            () = shared.wake.notified() => {}
            () = tokio::time::sleep_until(look.unwrap_or_else(Instant::now)), if look.is_some() => {}
        }
        if shared.table().is_closing {
            break;
        }
        if std::mem::take(&mut shared.table().is_untidy) {
            tidy(&shared, false).await;
        }
        shared.table().cut_the_stale();
        begin(&shared, &tell);
        show(&shared);
    }
    // The lines are cut; each transfer writes down what it has.
    shared.table().close();
    while shared.table().at_work() > 0
        && let Some(message) = told.recv().await
    {
        if let Message::Ended(id, outcome) = message {
            ended(&shared, id, outcome);
        }
    }
}

/// Reads the list beside everything else. A core that knows nothing of files says so, and then there are none.
fn read_list(shared: &Shared, client: &Arc<Client>, tell: &mpsc::UnboundedSender<Message>) {
    #[derive(Deserialize)]
    struct Answer {
        // One that does not read is left out, not the others with it.
        transfers: Vec<serde_json::Value>,
    }
    let (client, tell, since) = (client.clone(), tell.clone(), shared.table().heard);
    tokio::spawn(async move {
        let list = match client.call_typed("files/list", &json!({}), CallOptions::default()).await {
            Ok(Answer { transfers }) => Some(transfers.into_iter().filter_map(|transfer| serde_json::from_value(transfer).ok()).collect()),
            Err(ClientError::Rpc(_)) => None,
            // It is asked again when the connection is back.
            Err(_) => return,
        };
        let _ = tell.send(Message::List(list, since));
    });
}

/// Tells the list, if it changed.
fn show(shared: &Shared) {
    let list = {
        let table = shared.table();
        FileList { items: table.rows.iter().map(|row| table.show(&row.seen)).collect(), known: table.is_known }
    };
    shared.list.send_if_modified(|last| {
        let changed = *last != list;
        *last = list;
        changed
    });
}

/// Throws away what nobody goes on with, and forgets where files that arrived came from: the core forgets them too some day, and one it
/// does not know would be sent a second time. After the whole list (`is_whole`) that holds for what the core does not know either, and what
/// it never heard of is offered again.
async fn tidy(shared: &Arc<Shared>, is_whole: bool) {
    let (offers, over, forgotten) = {
        let table = shared.table();
        let row = |id: &OfferId| table.rows.iter().find(|row| row.id == *id);
        let now = hosts::now();
        let is_unheard = |sending: &&Sending| is_whole && row(&sending.offer.id).is_none() && !table.offering.contains(&sending.offer.id);
        let unheard = table.sends.values().filter(is_unheard);
        let (again, late): (Vec<_>, Vec<_>) = unheard.cloned().partition(|sending| now.saturating_sub(sending.at) < OFFER_AGAIN_FOR);
        let mut forgotten: Vec<OfferId> = late.iter().map(|sending| sending.offer.id).collect();
        forgotten.extend(table.sends.keys().filter(|id| row(id).is_some_and(|row| is_ended(&row.seen) || is_over(&row.seen))));
        // A line that still stands throws its own away.
        let is_gone = |id: &OfferId| row(id).map_or(is_whole, |row| row.live.is_none() && is_over(&row.seen));
        let gone = table.receives.iter().filter(|(id, receiving)| receiving.landed.is_none() && is_gone(id));
        let over: Vec<Offer> = gone.map(|(_, receiving)| receiving.offer.clone()).collect();
        // Where a file landed is of interest for as long as the core shows it.
        let is_history = |id: &OfferId, receiving: &Receiving| is_whole && receiving.landed.is_some() && row(id).is_none();
        forgotten.extend(table.receives.iter().filter(|(id, receiving)| is_history(id, receiving)).map(|(id, _)| *id));
        (again, over, forgotten)
    };
    for sending in offers {
        let carried = shared.clone();
        tokio::spawn(async move { drop(carried.offer(sending, false).await) });
    }
    if over.is_empty() && forgotten.is_empty() {
        return;
    }
    let (notes, shelf) = (shared.notes.clone(), shared.shelf.clone());
    let done = on_a_thread(move || {
        let thrown = over.iter().filter(|offer| shelf.store(offer).and_then(|mut store| store.discard()).is_ok()).map(|offer| offer.id);
        let gone: Vec<OfferId> = forgotten.into_iter().chain(thrown).collect();
        notes.change(|content| {
            content.sends.retain(|id, _| !gone.contains(id));
            content.receives.retain(|id, _| !gone.contains(id));
        })?;
        Ok(gone)
    });
    if let Ok(gone) = done.await {
        // These alone: others may have come meanwhile.
        let mut table = shared.table();
        table.sends.retain(|id, _| !gone.contains(id));
        table.receives.retain(|id, _| !gone.contains(id));
    }
}

fn ended(shared: &Arc<Shared>, id: OfferId, outcome: Result<Option<Landed>, Ended>) {
    let mut table = shared.table();
    let table = &mut *table;
    let Some(row) = table.rows.iter_mut().find(|row| row.id == id) else { return };
    // Against what the last line came to. The core counts what is on its way too, and says it all the time.
    let held = row.live.take().map_or(0, |live| live.progress.borrow().held);
    let moved = held > row.reached;
    if held > 0 {
        row.reached = held;
    }
    // While the line stood, nobody else threw its partial file away.
    table.is_untidy |= is_over(&row.seen);
    // The core says what comes next. Until it has, or while it still waits for a connection, the wait keeps this from being a loop.
    row.wait = if moved { FIRST_WAIT } else { (row.wait * 2).min(LONGEST_WAIT) };
    row.not_before = Some(Instant::now() + if moved { FIRST_WAIT } else { row.wait / 2 });
    match outcome {
        Ok(Some(landed)) => {
            if let Some(receiving) = table.receives.get_mut(&id) {
                receiving.landed = Some(landed);
            }
        }
        Ok(None) => {}
        // A cancel says it over the bytes' own line, and there is nothing left here to throw away.
        Err(ended) if ended.why() == Some(Why::Cancelled) => drop(table.receives.remove(&id)),
        Err(_) => {}
    }
}

/// What a connection is made for.
enum Work {
    Receive(Offer),
    /// The file is here, and the core has not heard of it.
    TellOfLanding,
    Send(Sending),
}

/// Makes the connections that are due.
fn begin(shared: &Arc<Shared>, tell: &mpsc::UnboundedSender<Message>) {
    let mut table = shared.table();
    let due: Vec<(OfferId, Work)> = {
        let now = Instant::now();
        let is_due = |row: &&Row| {
            row.live.is_none()
                && matches!(row.seen.state, FileState::Waiting | FileState::Moving)
                && row.not_before.is_none_or(|at| at <= now)
                && (shared.carries)(&table.show(&row.seen))
        };
        let work = |row: &Row| {
            let work = match row.seen.way {
                FileWay::ToComputer => Work::Send(table.sends.get(&row.id)?.clone()),
                FileWay::ToPhone if table.receives.get(&row.id).is_some_and(|receiving| receiving.landed.is_some()) => Work::TellOfLanding,
                FileWay::ToPhone => Work::Receive(Offer {
                    id: row.id,
                    name: row.seen.name.clone(),
                    size: row.seen.size,
                    stamp: Stamp::new(row.seen.stamp.clone()?)?,
                    from: From::Person,
                    note: None,
                }),
            };
            Some((row.id, work))
        };
        // The oldest first: they were asked for first.
        table.rows.iter().rev().filter(is_due).filter_map(work).take(MOST_AT_ONCE.saturating_sub(table.at_work())).collect()
    };
    for (id, work) in due {
        let (control, (out, progress), cut) = (Control::new(), watch::channel(Progress::default()), CancellationToken::new());
        if let Some(row) = table.rows.iter_mut().find(|row| row.id == id) {
            row.live = Some(Live { control: control.clone(), progress, cut: cut.clone(), suspect: None });
        }
        let (shared, tell) = (shared.clone(), tell.clone());
        tokio::spawn(async move {
            let outcome = carry(&shared, id, work, control, out, cut).await;
            let _ = tell.send(Message::Ended(id, outcome));
        });
    }
}

/// A thread for each transfer: a disk of a phone can take its time.
struct OwnThread;

impl Worker for OwnThread {
    fn run(&self, job: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        std::thread::Builder::new().name("parcel".to_owned()).spawn(job).map(drop)
    }
}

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

/// One connection for one file, from the dial to its end.
async fn carry(
    shared: &Arc<Shared>,
    id: OfferId,
    work: Work,
    control: Control,
    progress: watch::Sender<Progress>,
    cut: CancellationToken,
) -> Result<Option<Landed>, Ended> {
    let broken = |error: &dyn std::fmt::Display| Ended::Broken(error.to_string());
    let dialling = shared.pinned.open_for_file();
    let stream = tokio::select! {
        stream = dialling => stream.map_err(|error| broken(&error))?,
        () = cut.cancelled() => return Err(broken(&"it was let go")),
    };
    let mut stream = Cut::new(stream, &cut);
    match work {
        Work::TellOfLanding => {
            open(&mut stream, id, Role::Receiver).await?;
            already_landed(stream).await.map(|()| None)
        }
        Work::Receive(offer) => {
            open(&mut stream, id, Role::Receiver).await?;
            let (shelf, notes, noted) = (shared.shelf.clone(), shared.notes.clone(), offer.clone());
            let opened = on_a_thread(move || {
                // Before the first byte, so that what a transfer leaves is found again.
                notes.change(|content| {
                    content.receives.entry(noted.id).or_insert_with(|| Receiving { offer: noted.clone(), landed: None });
                })?;
                shelf.store(&noted)
            });
            let store = match opened.await {
                Ok(store) => store,
                Err(error) => return Err(turned_down(stream, &error, Why::Unwritable).await),
            };
            shared.table().receives.entry(id).or_insert_with(|| Receiving { offer: offer.clone(), landed: None });
            let landing = Box::new(Landing { store, id, notes: shared.notes.clone() });
            let gives_way = give_way(control.clone(), progress.subscribe(), shared.pinned.talked());
            beside(receive(stream, landing, offer.facts(), &OwnThread, control, progress), gives_way).await.map(Some)
        }
        Work::Send(sending) => {
            open(&mut stream, id, Role::Sender).await?;
            let shelf = shared.shelf.clone();
            match on_a_thread(move || shelf.source(&sending.source)).await {
                Ok(source) => send(stream, source, &OwnThread, control, progress).await.map(|_| None),
                Err(error) => Err(turned_down(stream, &error, Why::Unreadable).await),
            }
        }
    }
}

/// Tells the core that this phone has no place for the file, or does not have it any more.
async fn turned_down<S: tokio::io::AsyncRead + tokio::io::AsyncWrite>(stream: S, error: &io::Error, why: Why) -> Ended {
    let why = match error.kind() {
        io::ErrorKind::ResourceBusy => Why::Later,
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Why::NoSpace,
        _ => why,
    };
    refuse(stream, why, Some(&error.to_string())).await;
    Ended::Stopped { why, by: mixdog_parcel::Side::Here, detail: Some(error.to_string()) }
}

/// `work` to its end, and `other` for as long as that takes.
async fn beside<T>(work: impl Future<Output = T>, other: impl Future<Output = ()>) -> T {
    let (mut work, mut other) = (std::pin::pin!(work), std::pin::pin!(other));
    tokio::select! {
        done = &mut work => done,
        () = &mut other => work.await,
    }
}
