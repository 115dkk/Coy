//! The book itself: what was offered and what became of it.
//!
//! One lock holds the rows, and everybody hears of a change under it, so the last word anybody hears is about the last change. The
//! disk is written behind it, each time with the rows as they are then.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::Weak;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::SystemTime;

use async_trait::async_trait;
use mixdog_app_protocol_params::v2::files::FileFailure;
use mixdog_app_protocol_params::v2::files::FileFrom;
use mixdog_app_protocol_params::v2::files::FileState;
use mixdog_app_protocol_params::v2::files::FileWay;
use mixdog_fsio::Unlaned;
use mixdog_fsio::WriteProof;
use mixdog_parcel::Landed;
use mixdog_parcel::OfferId;
use mixdog_parcel::SIZE_END;
use mixdog_parcel::Stamp;
use mixdog_parcel::Volume;
use mixdog_parcel::Worker as _;
use mixdog_parcel::clean_file_name;
use mixdog_parcel::clean_note;
use mixdog_protocol::ThreadId;
use mixdog_rt::DurabilityIo;
use mixdog_rt::Gate;
use mixdog_rt::KeyedGate;
use mixdog_rt::LaneToken as _;
use mixdog_rt::TaskClass;
use mixdog_rt::time;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::document::Document;
use crate::ends;
use crate::ends::on_a_thread;
use crate::serve::Live;
use crate::transfer::Transfer;
use crate::transfer::place_id;

/// The transfers one phone may have that have not ended.
pub const MOST_OPEN: usize = 100;

/// Those that ended stay so long, and no more of one phone's than that.
const ENDED_STAY: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const MOST_ENDED: usize = 200;

/// A partial file nobody knows is thrown away this long after its last change.
const FORGOTTEN_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// The folders the book remembers for the sweep.
const MOST_FOLDERS: usize = 1000;

/// What the book needs of the core around it.
#[async_trait]
pub trait Around: Send + Sync {
    /// The folder a session works in, or `None` for one that has none. An error for a session that a file cannot go to.
    async fn session_folder(&self, session: &ThreadId) -> Result<Option<String>, BookError>;

    /// The person's downloads folder, whether it is there or not.
    fn downloads(&self) -> Option<PathBuf>;

    /// Whether a phone of this id is paired now.
    fn knows_phone(&self, phone: &str) -> bool;

    /// A transfer changed its state, or came further. Called under the book's lock and sometimes on a thread without a runtime: it
    /// only hands the news on, and never calls the book.
    fn changed(&self, transfer: &Transfer);
}

/// What a volume counts as, given what its system says of it.
pub(crate) type Seen = dyn Fn(Volume) -> Volume + Send + Sync;

/// Times that a test shortens, a clock that it sets, and a disk that it fills.
#[derive(Clone)]
pub struct Options {
    /// How long a phone may take to say which file its connection is for.
    pub open_within: Duration,
    /// How long the connection of a transfer that was paused stays. What was under way still arrives, and a pause that is short
    /// costs no new connection. After it the phone's radio may rest.
    pub paused_stays: Duration,
    /// Between two attempts at a book that could not be written.
    pub write_again: Duration,
    pub sweep_every: Duration,
    /// Milliseconds since 1970.
    pub now: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// Every volume passes through it.
    pub volume: Arc<dyn Fn(Volume) -> Volume + Send + Sync>,
}

impl Default for Options {
    fn default() -> Self {
        let now = || SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX));
        Self {
            open_within: Duration::from_secs(10),
            paused_stays: Duration::from_secs(10),
            write_again: Duration::from_secs(30),
            sweep_every: Duration::from_secs(60 * 60),
            now: Arc::new(now),
            volume: Arc::new(|volume| volume),
        }
    }
}

pub struct BookIn {
    /// The core's data folder.
    pub data: PathBuf,
    pub io: DurabilityIo,
    pub around: Arc<dyn Around>,
    pub options: Options,
}

/// Why a call did not do what it asked for. The words are for a person, and name no path: a phone may be the one that hears them.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BookError {
    /// Also for a transfer of another phone's.
    #[error("there is no such transfer")]
    Unknown,
    #[error("there is no such phone")]
    NoSuchPhone,
    #[error("{0} has to be {1}")]
    Invalid(&'static str, &'static str),
    #[error("this id is another file's")]
    IdTaken,
    #[error("{MOST_OPEN} files are on their way between this computer and the phone, which is the most")]
    TooMany,
    #[error("there is no such session")]
    NoSession,
    #[error("the session is archived")]
    SessionArchived,
    #[error("this computer has no folder for downloads")]
    NoDownloads,
    #[error("there is no room for the file")]
    NoSpace,
    #[error("nothing can be written into the folder: {0}")]
    Unwritable(String),
    #[error("there is no such file")]
    NoFile,
    #[error("it is not a file")]
    NotAFile,
    #[error("the file cannot be read: {0}")]
    Unreadable(String),
    #[error("it could not be stored")]
    Storage,
    #[error("the core is stopping")]
    Stopping,
}

/// A file a phone offers, in the phone's words.
#[derive(Clone, Debug)]
pub struct Offered {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub stamp: String,
    pub note: Option<String>,
    pub thread_id: Option<ThreadId>,
}

/// What a person does to a transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// The phone wants the file it was offered.
    Accept,
    Refuse,
    Pause,
    Resume,
    Cancel,
}

/// A transfer goes by its phone as well: an id alone may be another phone's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Key {
    pub(crate) phone: String,
    pub(crate) id: OfferId,
}

pub(crate) struct Row {
    pub(crate) transfer: Transfer,
    /// It is on the disk, and whoever asked for it is about to hear so. Before that nobody was told of it.
    is_entered: bool,
    /// The number of the volume a file for this computer goes to. After a start of the core it is not known at first, and the row counts
    /// for every volume.
    pub(crate) volume: Option<u64>,
    /// The connection the bytes go over now.
    pub(crate) live: Option<Live>,
    /// Counts the connections that came for it. Only the newest may stay: the phone may have lost the others without the core
    /// knowing.
    pub(crate) newest: u64,
    /// Held by the connection at work. The next one waits here until the last has let go of the files.
    pub(crate) turn: Arc<Gate>,
}

impl Row {
    fn new(transfer: Transfer) -> Self {
        Self { transfer, is_entered: false, volume: None, live: None, newest: 0, turn: Arc::default() }
    }

    fn is(&self, key: &Key) -> bool {
        self.transfer.id == key.id && self.transfer.phone == key.phone
    }

    /// The bytes that have passed, as the connection says now.
    fn held(&self) -> u64 {
        let now = self.live.as_ref().map(|live| *live.progress.borrow());
        now.filter(|now| now.state != mixdog_parcel::State::Starting).map_or(self.transfer.held, |now| now.held)
    }

    /// Whether this side has nothing more to do with bytes: they are all here and only the file's name is missing, or they are all on
    /// their way to the phone.
    fn is_finishing(&self) -> bool {
        use mixdog_parcel::State;
        self.live.as_ref().is_some_and(|live| matches!(live.progress.borrow().state, State::Finishing | State::Done))
    }
}

pub(crate) struct Pages {
    /// The oldest first.
    pub(crate) rows: Vec<Row>,
    folders: Vec<String>,
    stopping: bool,
}

impl Pages {
    pub(crate) fn row(&mut self, key: &Key) -> Option<&mut Row> {
        self.rows.iter_mut().find(|row| row.is(key))
    }

    /// What the files that were agreed to still need of a volume, without the one of `but`.
    pub(crate) fn promised(&self, volume: u64, but: &Key) -> u64 {
        let there = |row: &&Row| row.transfer.way == FileWay::ToComputer && row.transfer.waits() && row.volume.is_none_or(|number| number == volume);
        let others = self.rows.iter().filter(there).filter(|row| !row.is(but));
        others.map(|row| row.transfer.size.saturating_sub(row.held())).fold(0, u64::saturating_add)
    }

    /// The files that come from a phone just now.
    pub(crate) fn received_from(&self, phone: &str) -> usize {
        self.rows.iter().filter(|row| row.live.is_some() && row.transfer.way == FileWay::ToComputer && row.transfer.phone == phone).count()
    }

    fn open_of(&self, phone: &str) -> usize {
        self.rows.iter().filter(|row| row.transfer.phone == phone && row.transfer.is_open()).count()
    }
}

pub struct Book {
    pages: Mutex<Pages>,
    document: Document,
    /// Held while the file is written, and taken before the rows are looked at, so that a later write never holds older rows.
    writing: Mutex<()>,
    /// The disk does not have what the rows say.
    unwritten: AtomicBool,
    io: DurabilityIo,
    around: Arc<dyn Around>,
    pub(crate) options: Options,
    /// The offers of one phone are looked at one after the other: the same one twice at a time would try one folder twice.
    offers: KeyedGate,
    /// The connections that are being served.
    pub(crate) serving: watch::Sender<usize>,
    me: Weak<Book>,
}

impl Book {
    /// Reads what the last core left. A book that cannot be read is an empty one, and is written again when it can be.
    pub async fn open(given: BookIn) -> Arc<Self> {
        let BookIn { data, io, around, options } = given;
        let document = Document::of(&data);
        let reads = Document::of(&data);
        let read = async { io.submit_wait(&CancellationToken::new(), move |lane| reads.load(lane)).await.ok()?.await.ok() };
        let content = read.await.unwrap_or_default();
        let pages = Pages {
            rows: content.transfers.into_iter().map(|transfer| Row { is_entered: true, ..Row::new(transfer) }).collect(),
            folders: content.folders,
            stopping: false,
        };
        let book = Arc::new_cyclic(|me: &Weak<Self>| Self {
            pages: Mutex::new(pages),
            document,
            writing: Mutex::new(()),
            unwritten: AtomicBool::new(false),
            io,
            around,
            options,
            offers: KeyedGate::new(),
            serving: watch::Sender::new(0),
            me: me.clone(),
        });
        book.forget_the_oldest(&mut book.pages());
        mixdog_rt::spawn("files.sweep", TaskClass::Work, keep_tidy(Arc::downgrade(&book), book.options.sweep_every));
        book.find_the_volumes();
        book
    }

    /// Asks where the files go that the last core had agreed to. A drive that never answers holds nobody up: each folder has a thread.
    fn find_the_volumes(&self) {
        let pages = self.pages();
        let mut folders: Vec<_> = pages.rows.iter().filter(|row| row.transfer.keeps_a_partial()).map(|row| row.transfer.path.clone()).collect();
        folders.sort_unstable();
        folders.dedup();
        for folder in folders {
            let me = self.me.clone();
            let looks = Box::new(move || {
                let Ok(volume) = mixdog_fsio::volume(&Unlaned, &folder) else { return };
                let Some(book) = me.upgrade() else { return };
                let mut pages = book.pages();
                for row in pages.rows.iter_mut().filter(|row| row.transfer.path == folder && row.volume.is_none()) {
                    row.volume = Some(volume.number);
                }
            });
            // Without a thread it stays unknown.
            let _ = ends::OwnThread.run(looks);
        }
    }

    pub(crate) fn pages(&self) -> MutexGuard<'_, Pages> {
        self.pages.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn now(&self) -> u64 {
        (self.options.now)()
    }

    /// The newest first: all of them, or those of one phone.
    pub fn list(&self, phone: Option<&str>) -> Vec<Transfer> {
        let pages = self.pages();
        let seen = pages.rows.iter().rev().filter(|row| phone.is_none_or(|phone| row.transfer.phone == phone));
        seen.map(|row| Transfer { held: row.held(), ..row.transfer.clone() }).collect()
    }

    /// Changes a row, and tells of it if that made a difference.
    pub(crate) fn change(&self, row: &mut Row, change: impl FnOnce(&mut Transfer)) {
        let before = row.transfer.clone();
        change(&mut row.transfer);
        if row.transfer == before {
            return;
        }
        if row.transfer.state != before.state {
            row.transfer.changed_at = self.now();
        }
        self.around.changed(&row.transfer);
    }

    /// Offers the file at `path` to a phone, which answers when it likes.
    pub async fn send(&self, phone: &str, path: &str, note: Option<String>, from: FileFrom) -> Result<Transfer, BookError> {
        if !Path::new(path).is_absolute() {
            return Err(BookError::Invalid("path", "a whole path"));
        }
        if !self.around.knows_phone(phone) {
            return Err(BookError::NoSuchPhone);
        }
        self.has_place(phone)?;
        let file = PathBuf::from(path);
        let facts = on_a_thread(move || ends::look_at(&file)).await.map_err(|error| BookError::Unreadable(error.to_string()))??;
        let name = Path::new(path).file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
        self.enter(
            Transfer {
                id: OfferId::from_bytes(rand::random()),
                phone: phone.to_owned(),
                way: FileWay::ToPhone,
                name: clean_file_name(&name),
                size: facts.size,
                stamp: facts.stamp,
                from,
                note: note.as_deref().and_then(clean_note),
                thread_id: None,
                state: FileState::Offered,
                why: None,
                held: 0,
                path: path.to_owned(),
                place: None,
                at: 0,
                changed_at: 0,
            },
            None,
        )
        .await
    }

    /// A phone offers a file, and the book agrees at once or says why not: the same person holds both. The same offer again is
    /// answered with what became of it.
    pub async fn offer(&self, phone: &str, offered: Offered) -> Result<Transfer, BookError> {
        let Offered { id, name, size, stamp, note, thread_id } = offered;
        let id: OfferId = id.parse().map_err(|_| BookError::Invalid("id", "32 lower-case hexadecimal digits"))?;
        let stamp = Stamp::new(stamp).ok_or(BookError::Invalid("stamp", "shorter"))?;
        if size >= SIZE_END {
            return Err(BookError::Invalid("size", "the size of a file"));
        }
        let _turn = self.offers.enter(phone, &CancellationToken::new()).await.map_err(|_| BookError::Stopping)?;
        let key = Key { phone: phone.to_owned(), id };
        if let Some(row) = self.pages().row(&key) {
            let known = &row.transfer;
            let same = known.way == FileWay::ToComputer && (known.size, &known.stamp) == (size, &stamp);
            return if same { Ok(known.clone()) } else { Err(BookError::IdTaken) };
        }
        self.has_place(phone)?;
        let folder = match &thread_id {
            Some(session) => self.around.session_folder(session).await?,
            None => None,
        };
        // A session without a folder is no worse than none.
        let (path, thread_id) = match folder {
            Some(folder) => (folder, thread_id),
            None => (self.around.downloads().ok_or(BookError::NoDownloads)?.join("Coy").to_string_lossy().into_owned(), None),
        };
        let transfer = Transfer {
            id,
            phone: phone.to_owned(),
            way: FileWay::ToComputer,
            name: clean_file_name(&name),
            size,
            stamp,
            from: FileFrom::Person,
            note: note.as_deref().and_then(clean_note),
            thread_id,
            state: FileState::Waiting,
            why: None,
            held: 0,
            path,
            place: None,
            at: 0,
            changed_at: 0,
        };
        let (tried, as_seen) = (transfer.clone(), self.options.volume.clone());
        let volume = on_a_thread(move || ends::try_folder(&tried, &*as_seen)).await.map_err(|error| BookError::Unwritable(error.to_string()))??;
        self.enter(transfer, volume).await
    }

    fn has_place(&self, phone: &str) -> Result<(), BookError> {
        let pages = self.pages();
        match () {
            () if pages.stopping => Err(BookError::Stopping),
            () if pages.open_of(phone) >= MOST_OPEN => Err(BookError::TooMany),
            () => Ok(()),
        }
    }

    /// Writes a new transfer into the book, for which `volume` has room apart from what others were promised. It is on the disk when this
    /// returns, or it is not there at all.
    async fn enter(&self, mut transfer: Transfer, volume: Option<Volume>) -> Result<Transfer, BookError> {
        transfer.at = self.now();
        transfer.changed_at = transfer.at;
        let key = Key { phone: transfer.phone.clone(), id: transfer.id };
        // The phone may have been removed, and the core may have begun to stop, while the file was looked at. Asked again below: from
        // the entry on, a removal finds the row.
        if !self.around.knows_phone(&transfer.phone) {
            return Err(BookError::NoSuchPhone);
        }
        {
            let mut pages = self.pages();
            if pages.stopping {
                return Err(BookError::Stopping);
            }
            if pages.open_of(&transfer.phone) >= MOST_OPEN {
                return Err(BookError::TooMany);
            }
            // Asked under the lock, so that two offers of one moment do not both get the same room.
            if volume.is_some_and(|volume| volume.room(pages.promised(volume.number, &key)) < transfer.size) {
                return Err(BookError::NoSpace);
            }
            if transfer.way == FileWay::ToComputer && !pages.folders.contains(&transfer.path) {
                pages.folders.push(transfer.path.clone());
                if pages.folders.len() > MOST_FOLDERS {
                    pages.folders.remove(0);
                }
            }
            pages.rows.push(Row { volume: volume.map(|volume| volume.number), ..Row::new(transfer.clone()) });
        }
        if self.write().await.is_err() {
            self.pages().rows.retain(|row| !row.is(&key));
            return Err(BookError::Storage);
        }
        if !self.around.knows_phone(&key.phone) {
            self.phone_removed(&key.phone).await;
        }
        let mut pages = self.pages();
        // Only a removal takes away what is not entered yet.
        let row = pages.row(&key).ok_or(BookError::NoSuchPhone)?;
        row.is_entered = true;
        // Somebody may have done something to it already.
        self.around.changed(&row.transfer);
        Ok(row.transfer.clone())
    }

    /// What a person does to a transfer: from this computer (`phone` is `None`), or from its phone. Answers the transfer as it
    /// stands then.
    pub async fn act(&self, phone: Option<&str>, id: &str, act: Act) -> Result<Transfer, BookError> {
        let id: OfferId = id.parse().map_err(|_| BookError::Unknown)?;
        let (transfer, throw_away) = {
            let mut pages = self.pages();
            let its = |row: &Row| row.transfer.id == id && phone.is_none_or(|phone| row.transfer.phone == phone);
            let at = pages.rows.iter().position(its).ok_or(BookError::Unknown)?;
            let is_full = pages.open_of(&pages.rows[at].transfer.phone) >= MOST_OPEN;
            let row = &mut pages.rows[at];
            if act == Act::Resume && row.transfer.may_go_on() && is_full {
                return Err(BookError::TooMany);
            }
            let kept = row.transfer.keeps_a_partial() && row.live.is_none();
            self.apply(row, act);
            (row.transfer.clone(), (kept && !row.transfer.keeps_a_partial()).then(|| row.turn.clone()))
        };
        if let Some(turn) = throw_away {
            self.throw_away(&transfer, turn);
        }
        self.note().await;
        Ok(transfer)
    }

    fn apply(&self, row: &mut Row, act: Act) {
        use FileState::*;
        let to = match (act, row.transfer.state) {
            (Act::Accept, Offered) => Waiting,
            (Act::Refuse, Offered) => Refused,
            (Act::Pause, Waiting | Moving) if !row.is_finishing() => Paused,
            (Act::Resume, Paused) if row.live.is_some() => Moving,
            (Act::Resume, Paused) => Waiting,
            (Act::Resume, Failed) if row.transfer.may_go_on() => Waiting,
            // A file that is whole lands. One that is on its way to the phone may still be stopped there.
            (Act::Cancel, Offered | Waiting | Moving | Paused) if !(row.is_finishing() && row.transfer.way == FileWay::ToComputer) => Cancelled,
            (Act::Cancel, Failed) => Cancelled,
            // It came twice, or too late.
            _ => return,
        };
        if let Some(live) = &row.live {
            match to {
                Paused => live.pause(true),
                Moving => live.pause(false),
                Cancelled => live.control.cancel(),
                _ => {}
            }
        }
        self.change(row, |transfer| {
            transfer.state = to;
            transfer.why = None;
        });
    }

    /// Removes the partial file of a transfer that nobody goes on with. Nobody waits for it, and what it leaves the sweep finds.
    pub(crate) fn throw_away(&self, transfer: &Transfer, turn: Arc<Gate>) {
        let transfer = transfer.clone();
        mixdog_rt::spawn("files.discard", TaskClass::Work, async move {
            // A connection that is still on its way to the folder looks at the state again once it has its turn, and leaves.
            let Ok(_turn) = turn.enter(&CancellationToken::new()).await else { return };
            let _ = on_a_thread(move || ends::discard(&transfer)).await;
        });
    }

    /// The gateway let go of a phone for good. Nothing of it goes on, and nobody but this computer hears of it. What it was offering in
    /// this moment was never there.
    pub async fn phone_removed(&self, phone: &str) {
        let gone: Vec<_> = {
            let mut pages = self.pages();
            let rows = pages.rows.iter_mut().filter(|row| row.transfer.phone == phone && (row.transfer.is_open() || row.transfer.may_go_on()));
            let gone: Vec<_> = rows
                .map(|row| {
                    let kept = row.transfer.keeps_a_partial();
                    if let Some(live) = &row.live {
                        live.end.cancel();
                    }
                    if row.is_entered {
                        self.change(row, |transfer| (transfer.state, transfer.why) = (FileState::Failed, Some(FileFailure::PhoneRemoved)));
                    }
                    (row.transfer.clone(), row.turn.clone(), kept)
                })
                .collect();
            pages.rows.retain(|row| row.is_entered || row.transfer.phone != phone);
            gone
        };
        for (transfer, turn, _) in gone.into_iter().filter(|(.., kept)| *kept) {
            self.throw_away(&transfer, turn);
        }
        self.note().await;
    }

    /// The phones that are paired, at the core's start: one may have been removed while its files could not be written off.
    pub async fn only_phones(&self, paired: &[String]) {
        let mut others: Vec<String> = self.pages().rows.iter().map(|row| row.transfer.phone.clone()).filter(|phone| !paired.contains(phone)).collect();
        others.sort_unstable();
        others.dedup();
        for phone in others {
            self.phone_removed(&phone).await;
        }
    }

    /// The core stops. The gateway has cut the connections; what they had is written down before this returns, unless a disk takes
    /// longer than `within`.
    pub async fn stop(&self, within: Duration) {
        {
            let mut pages = self.pages();
            pages.stopping = true;
            for live in pages.rows.iter().filter_map(|row| row.live.as_ref()) {
                live.end.cancel();
            }
        }
        let mut serving = self.serving.subscribe();
        let _ = time::timeout(within, serving.wait_for(|serving| *serving == 0)).await;
        self.note().await;
    }

    /// The file has its name. Called on the transfer's thread before the phone hears of it.
    pub(crate) fn landed(&self, key: &Key, landed: &Landed) {
        {
            let mut pages = self.pages();
            let Some(row) = pages.row(key) else { return };
            self.change(row, |transfer| {
                transfer.state = FileState::Done;
                transfer.why = None;
                transfer.held = transfer.size;
                // What it is called in its folder, which is not always what was offered. A phone hears no path, and could name another
                // file to an agent otherwise.
                transfer.name.clone_from(&landed.name);
                transfer.place = Some(landed.place.clone());
            });
        }
        if let Err(error) = self.write_now(&Unlaned) {
            self.failed_to_write(&error);
        }
    }

    fn write_now<P: WriteProof>(&self, proof: &P) -> std::io::Result<()> {
        let _turn = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let (transfers, folders) = {
            let mut pages = self.pages();
            self.forget_the_oldest(&mut pages);
            (pages.rows.iter().map(|row| row.transfer.clone()).collect::<Vec<_>>(), pages.folders.clone())
        };
        self.document.store(proof, &transfers, &folders)?;
        self.unwritten.store(false, Ordering::Release);
        Ok(())
    }

    async fn write(&self) -> std::io::Result<()> {
        let book = self.me.upgrade().ok_or_else(|| std::io::Error::other("the book is closed"))?;
        // Waits for its turn: a busy lane is no reason to forget something.
        let job = self.io.submit_wait(&CancellationToken::new(), move |lane| book.write_now(lane)).await;
        let job = job.map_err(|_| std::io::Error::other("the core cannot reach its files now"))?;
        job.await.map_err(|_| std::io::Error::other("the core stopped before it reached the file"))?
    }

    /// Writes down what changed. A disk that does not take it now is asked again: until then a restart finds the older rows, and at
    /// worst a file is received twice.
    pub(crate) async fn note(&self) {
        if let Err(error) = self.write().await {
            self.failed_to_write(&error);
        }
    }

    fn failed_to_write(&self, error: &std::io::Error) {
        if self.unwritten.swap(true, Ordering::AcqRel) {
            return;
        }
        tracing::warn!(%error, "the book of files could not be written; it is tried again");
        let (me, again) = (self.me.clone(), self.options.write_again);
        mixdog_rt::spawn("files.write", TaskClass::Work, async move {
            loop {
                time::sleep(again).await;
                let Some(book) = me.upgrade() else { return };
                if !book.unwritten.load(Ordering::Acquire) || book.write().await.is_ok() {
                    return;
                }
            }
        });
    }

    fn forget_the_oldest(&self, pages: &mut Pages) {
        let until = self.now().saturating_sub(u64::try_from(ENDED_STAY.as_millis()).unwrap_or(u64::MAX));
        let mut ended: Vec<(u64, usize)> = Vec::new();
        for (at, row) in pages.rows.iter().enumerate().filter(|(_, row)| !row.transfer.is_open() && row.live.is_none()) {
            ended.push((row.transfer.changed_at, at));
        }
        ended.sort_unstable_by_key(|row| Reverse(*row));
        // Counted for each phone, so that none can make the core forget what another may still go on with.
        let mut newer: HashMap<&str, usize> = HashMap::new();
        let mut goes = vec![false; pages.rows.len()];
        for (changed_at, at) in ended {
            let newer = newer.entry(&pages.rows[at].transfer.phone).or_default();
            goes[at] = changed_at < until || *newer >= MOST_ENDED;
            *newer += 1;
        }
        let mut goes = goes.into_iter();
        pages.rows.retain(|_| goes.next() != Some(true));
    }

    /// Throws away the partial files of offers the book does not know, a day after their last change. Such a one stays when the core
    /// ended at the wrong moment, or when the book was lost.
    pub async fn sweep(&self) {
        let (folders, known) = {
            let pages = self.pages();
            let known: Vec<OfferId> =
                pages.rows.iter().filter(|row| row.transfer.keeps_a_partial()).map(|row| place_id(&row.transfer.phone, row.transfer.id)).collect();
            (pages.folders.clone(), known)
        };
        let now = self.now();
        let swept = on_a_thread(move || folders.into_iter().filter(|folder| !ends::sweep(folder, &known, now, FORGOTTEN_AFTER)).collect::<Vec<_>>());
        let Ok(clean) = swept.await else { return };
        let changed = {
            let mut pages = self.pages();
            let in_use: Vec<String> = pages.rows.iter().filter(|row| row.transfer.keeps_a_partial()).map(|row| row.transfer.path.clone()).collect();
            let before = pages.folders.len();
            pages.folders.retain(|folder| in_use.contains(folder) || !clean.contains(folder));
            pages.folders.len() != before
        };
        if changed {
            self.note().await;
        }
    }
}

async fn keep_tidy(book: Weak<Book>, every: Duration) {
    loop {
        time::sleep_unrefed(every).await;
        let Some(book) = book.upgrade() else { return };
        book.sweep().await;
    }
}
