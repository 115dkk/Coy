//! A core of folders in a temporary place, and phones that hold their files in memory.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use async_trait::async_trait;
use mixdog_app_protocol_params::v2::files::FileFailure;
use mixdog_app_protocol_params::v2::files::FileFrom;
use mixdog_app_protocol_params::v2::files::FileState;
use mixdog_fsio::Unlaned;
use mixdog_parcel::Control;
use mixdog_parcel::Ended;
use mixdog_parcel::Facts;
use mixdog_parcel::From;
use mixdog_parcel::Held;
use mixdog_parcel::Landed;
use mixdog_parcel::Offer;
use mixdog_parcel::OfferId;
use mixdog_parcel::Progress;
use mixdog_parcel::Role;
use mixdog_parcel::Sent;
use mixdog_parcel::Source;
use mixdog_parcel::Store;
use mixdog_parcel::Volume;
use mixdog_parcel::open;
use mixdog_parcel::receive;
use mixdog_parcel::send;
use mixdog_parcel::testing::Disk;
use mixdog_parcel::testing::MemoryFile;
use mixdog_parcel::testing::Threads;
use mixdog_parcel_book::Around;
use mixdog_parcel_book::Book;
use mixdog_parcel_book::BookError;
use mixdog_parcel_book::BookIn;
use mixdog_parcel_book::Line;
use mixdog_parcel_book::Offered;
use mixdog_parcel_book::Options;
use mixdog_parcel_book::Transfer;
use mixdog_protocol::ThreadId;
use mixdog_rt::time;
use tokio::io::DuplexStream;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub const PHONE: &str = "00000000000000000000000000000001";
pub const OTHER: &str = "00000000000000000000000000000002";

type Happens = Box<dyn FnOnce() + Send>;

/// The core as the book sees it.
#[derive(Default)]
pub struct Told {
    pub sessions: Mutex<HashMap<String, Result<Option<String>, BookError>>>,
    pub downloads: Mutex<Option<PathBuf>>,
    pub phones: Mutex<Vec<String>>,
    /// Done just before the nth question from now on whether a phone is known, 1 for the next.
    pub at_question: Mutex<Option<(u32, Happens)>>,
    pub news: Mutex<Vec<Transfer>>,
    /// The bytes that are free on every volume, of so many. `None` is the real disk.
    pub disk: Mutex<Option<(u64, u64)>>,
}

#[async_trait]
impl Around for Told {
    async fn session_folder(&self, session: &ThreadId) -> Result<Option<String>, BookError> {
        self.sessions.lock().unwrap().get(session.as_str()).cloned().unwrap_or(Err(BookError::NoSession))
    }

    fn downloads(&self) -> Option<PathBuf> {
        self.downloads.lock().unwrap().clone()
    }

    fn knows_phone(&self, phone: &str) -> bool {
        let due = {
            let mut waits = self.at_question.lock().unwrap();
            waits.take_if(|(left, _)| {
                *left -= 1;
                *left == 0
            })
        };
        if let Some((_, happens)) = due {
            happens();
        }
        self.phones.lock().unwrap().iter().any(|known| known == phone)
    }

    fn changed(&self, transfer: &Transfer) {
        self.news.lock().unwrap().push(transfer.clone());
    }
}

pub struct Core {
    pub book: Arc<Book>,
    pub told: Arc<Told>,
    pub clock: Arc<AtomicU64>,
    pub folder: tempfile::TempDir,
}

pub const DAY: u64 = 24 * 60 * 60 * 1000;

pub fn quick() -> Options {
    Options { open_within: Duration::from_millis(300), paused_stays: Duration::from_millis(300), write_again: Duration::from_millis(50), ..Options::default() }
}

impl Core {
    pub async fn new() -> Self {
        mixdog_fsio::elide::elide_syncs();
        let folder = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        *told.phones.lock().unwrap() = vec![PHONE.to_owned(), OTHER.to_owned()];
        *told.downloads.lock().unwrap() = Some(folder.path().join("Downloads"));
        let now = Options::default().now;
        let clock = Arc::new(AtomicU64::new(now()));
        let book = Self::book(folder.path(), &told, &clock).await;
        let core = Self { book, told, clock, folder };
        core.session("s1", Ok(Some(core.make_folder("project"))));
        core
    }

    async fn book(folder: &Path, told: &Arc<Told>, clock: &Arc<AtomicU64>) -> Arc<Book> {
        let ticks = clock.clone();
        let on_disk = told.clone();
        let volume = move |volume: Volume| match *on_disk.disk.lock().unwrap() {
            Some((free, size)) => Volume { free, size, ..volume },
            None => volume,
        };
        let options = Options { now: Arc::new(move || ticks.load(Ordering::SeqCst)), volume: Arc::new(volume), ..quick() };
        Book::open(BookIn { data: folder.join("data"), io: mixdog_rt::testing::tokens().durability_io, around: told.clone(), options }).await
    }

    /// The core ends, in order or not, and another one begins.
    pub async fn restart(&mut self, in_order: bool) {
        if in_order {
            self.book.stop(Duration::from_secs(10)).await;
        }
        self.told.news.lock().unwrap().clear();
        self.book = Self::book(self.folder.path(), &self.told, &self.clock).await;
    }

    pub fn session(&self, id: &str, folder: Result<Option<String>, BookError>) {
        self.told.sessions.lock().unwrap().insert(id.to_owned(), folder);
    }

    pub fn path(&self, name: &str) -> PathBuf {
        // With the separators of this system: a place is compared as the text that a person sees.
        self.folder.path().join(name).components().collect()
    }

    pub fn make_folder(&self, name: &str) -> String {
        mixdog_fsio::create_dir_all(&Unlaned, self.path(name)).unwrap();
        self.path(name).to_str().unwrap().to_owned()
    }

    pub fn write(&self, name: &str, bytes: &[u8]) -> String {
        mixdog_fsio::write(&Unlaned, self.path(name), bytes).unwrap();
        self.path(name).to_str().unwrap().to_owned()
    }

    pub fn read(&self, name: &str) -> Vec<u8> {
        mixdog_fsio::read(&Unlaned, self.path(name)).unwrap()
    }

    /// What stands in a folder, in order. Nothing when there is none.
    pub fn names(&self, folder: &str) -> Vec<String> {
        let entries = mixdog_fsio::read_dir(&Unlaned, self.path(folder)).into_iter().flatten().flatten();
        let mut names: Vec<_> = entries.map(|entry| entry.file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    pub fn states(&self) -> Vec<FileState> {
        let mut states: Vec<_> = self.told.news.lock().unwrap().iter().map(|transfer| transfer.state).collect();
        states.dedup();
        states
    }

    pub fn now(&self, id: OfferId) -> (FileState, Option<FileFailure>) {
        let row = self.book.list(None).into_iter().find(|transfer| transfer.id == id).expect("the transfer");
        (row.state, row.why)
    }

    pub fn state(&self, id: OfferId) -> FileState {
        self.now(id).0
    }

    pub async fn comes_to(&self, id: OfferId, state: FileState) {
        until(&format!("{state:?}"), || self.state(id) == state).await;
    }

    pub async fn offer(&self, phone: &Phone, name: &str, session: Option<&str>) -> Result<Transfer, BookError> {
        self.book.offer(&phone.id, phone.offered(name, session)).await
    }

    pub async fn send(&self, phone: &str, path: &str) -> Result<Transfer, BookError> {
        self.book.send(phone, path, None, FileFrom::Person).await
    }
}

/// Waits for what another task does, and gives up after a while.
pub async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..4_000 {
        if done() {
            return;
        }
        time::sleep(Duration::from_millis(5)).await;
    }
    panic!("{what} never came");
}

/// Bytes that do not repeat, so that a piece in the wrong place shows.
pub fn noise(seed: u64, length: usize) -> Vec<u8> {
    let mut state = seed << 32 | 0x9E37_79B9;
    let mut bytes = Vec::with_capacity(length + 8);
    while bytes.len() < length {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes.truncate(length);
    bytes
}

/// A file or a disk that takes ten milliseconds for each block, so that a test meets a transfer on its way.
struct Slow<T>(T);

fn takes_a_while() {
    mixdog_fsio::sleep(&Unlaned, Duration::from_millis(10));
}

impl Source for Slow<Box<dyn Source>> {
    fn facts(&mut self) -> io::Result<Facts> {
        self.0.facts()
    }
    fn read_at(&mut self, at: u64, into: &mut [u8]) -> io::Result<usize> {
        takes_a_while();
        self.0.read_at(at, into)
    }
}

impl Store for Slow<Box<dyn Store>> {
    fn held(&mut self) -> io::Result<Held> {
        self.0.held()
    }
    fn tail(&mut self, held: u64, length: usize) -> io::Result<Vec<u8>> {
        self.0.tail(held, length)
    }
    fn volume(&mut self) -> io::Result<Option<Volume>> {
        self.0.volume()
    }
    fn begin(&mut self, facts: &Facts, from: u64) -> io::Result<()> {
        self.0.begin(facts, from)
    }
    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        takes_a_while();
        self.0.write(at, bytes)
    }
    fn checkpoint(&mut self, held: u64) -> io::Result<()> {
        self.0.checkpoint(held)
    }
    fn finish(&mut self) -> io::Result<Landed> {
        self.0.finish()
    }
    fn discard(&mut self) -> io::Result<()> {
        self.0.discard()
    }
}

/// A phone with one file, and a disk for what it receives.
#[derive(Clone)]
pub struct Phone {
    pub id: String,
    pub file: MemoryFile,
    pub offer: OfferId,
    pub disk: Disk,
}

/// A connection for a file as the phone has it.
pub struct Dialled {
    pub near: DuplexStream,
    /// What the gateway cuts it with.
    pub cut: CancellationToken,
    pub talk: watch::Sender<Option<time::Instant>>,
}

/// The core's side of a connection, which the gateway can cut.
pub struct Cuttable(DuplexStream, std::pin::Pin<Box<tokio_util::sync::WaitForCancellationFutureOwned>>);

mod cuttable {
    use std::io;
    use std::pin::Pin;
    use std::task::Context;
    use std::task::Poll;

    use tokio::io::AsyncRead;
    use tokio::io::AsyncWrite;
    use tokio::io::ReadBuf;

    use super::Cuttable;

    impl Cuttable {
        fn is_cut(&mut self, cx: &mut Context<'_>) -> bool {
            self.1.as_mut().poll(cx).is_ready()
        }
    }

    impl AsyncRead for Cuttable {
        fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
            if self.is_cut(cx) { Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into())) } else { Pin::new(&mut self.0).poll_read(cx, buf) }
        }
    }

    impl AsyncWrite for Cuttable {
        fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
            if self.is_cut(cx) { Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into())) } else { Pin::new(&mut self.0).poll_write(cx, buf) }
        }

        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            if self.is_cut(cx) { Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into())) } else { Pin::new(&mut self.0).poll_flush(cx) }
        }

        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_shutdown(cx)
        }
    }
}

impl Phone {
    pub fn new(id: &str, content: Vec<u8>) -> Self {
        let bytes = noise(content.len() as u64 + 77, 16);
        Self { id: id.to_owned(), file: MemoryFile::new(content), offer: OfferId::from_bytes(*bytes.first_chunk().unwrap()), disk: Disk::new() }
    }

    pub fn offered(&self, name: &str, session: Option<&str>) -> Offered {
        let facts = self.file.facts();
        Offered {
            id: self.offer.to_string(),
            name: name.to_owned(),
            size: facts.size,
            stamp: facts.stamp.as_str().to_owned(),
            note: None,
            thread_id: session.map(ThreadId::from),
        }
    }

    /// A connection to the core, with room for `pipe` bytes on the way.
    pub fn dial(&self, core: &Core, pipe: usize) -> Dialled {
        let (near, far) = tokio::io::duplex(pipe);
        let (cut, talk) = (CancellationToken::new(), watch::Sender::new(None));
        let far = Cuttable(far, Box::pin(cut.clone().cancelled_owned()));
        core.book.serve(&self.id, far, Line { end: cut.clone(), talked: talk.subscribe() });
        Dialled { near, cut, talk }
    }

    /// Sends the file over a new connection, to its end.
    pub async fn sends(&self, core: &Core) -> Result<Sent, Ended> {
        let line = self.dial(core, 64 * 1024);
        self.sends_over(line.near, self.file.source(), Control::new()).await
    }

    async fn sends_over(&self, mut near: DuplexStream, source: Box<dyn Source>, control: Control) -> Result<Sent, Ended> {
        open(&mut near, self.offer, Role::Sender).await?;
        send(near, source, &Threads::default(), control, watch::channel(Progress::default()).0).await
    }

    /// Sends the file over `line` beside the test, a few megabytes a second.
    pub fn sending(&self, line: Dialled, control: Control) -> JoinHandle<Result<Sent, Ended>> {
        let phone = self.clone();
        tokio::spawn(async move {
            let _talk = line.talk;
            phone.sends_over(line.near, Box::new(Slow(phone.file.source())), control).await
        })
    }

    /// Receives what it was offered over a new connection, to its end.
    pub async fn receives(&self, core: &Core, offered: &Transfer) -> Result<Landed, Ended> {
        let line = self.dial(core, 64 * 1024);
        self.receives_over(line.near, offered, false, Control::new()).await
    }

    async fn receives_over(&self, mut near: DuplexStream, offered: &Transfer, slow: bool, control: Control) -> Result<Landed, Ended> {
        open(&mut near, offered.id, Role::Receiver).await?;
        let offer = Offer { id: offered.id, name: offered.name.clone(), size: offered.size, stamp: offered.stamp.clone(), from: From::Person, note: None };
        let store = self.disk.store(&offer);
        let store = if slow { Box::new(Slow(store)) } else { store };
        receive(near, store, offer.facts(), &Threads::default(), control, watch::channel(Progress::default()).0).await
    }

    /// Receives over `line` beside the test, a few megabytes a second.
    pub fn receiving(&self, line: Dialled, offered: &Transfer, control: Control) -> JoinHandle<Result<Landed, Ended>> {
        let (phone, offered) = (self.clone(), offered.clone());
        tokio::spawn(async move {
            let _talk = line.talk;
            phone.receives_over(line.near, &offered, true, control).await
        })
    }
}
