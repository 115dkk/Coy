//! Files over real sockets and TLS, with a core that is played: it keeps a list, answers `files/` calls and takes the connections. The
//! real book is `mixdog-parcel-book`; the real core meets the software phone in scripts/phone/lab.mjs.

#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::collections::BTreeMap;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use coy_phone_core::files::{FileFailure, FileState, FileTransfer, FileWay, Files, FilesOptions, Folder, NewFile, Shelf, new_file_id};
use coy_phone_core::reach::{Address, Association, AssociationId, Hosts};
use coy_phone_core::{Connection, LinkState, Updates};
use futures::{SinkExt, StreamExt};
use mixdog_parcel::testing::{Disk, MemoryFile, Threads};
use mixdog_parcel::{
    Control, Facts, Held, Landed, Offer, OfferId, Progress, Role, Source, Stamp, State, Store, Volume, Why, already_landed, read_open, receive, refuse, send,
};
use mixdog_reach_wire::tls::{self, Alpn, ClientKeys};
use mixdog_reach_wire::{KeyDigest, Signer, SoftwareKey, contract, rustls};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout};
use tokio_rustls::{LazyConfigAcceptor, server::TlsStream};
use tokio_tungstenite::accept_hdr_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_util::sync::CancellationToken;

struct Known(KeyDigest);
impl ClientKeys for Known {
    fn allowed(&self, key: &KeyDigest) -> bool {
        self.0 == *key
    }
}

/// The core's disk takes five milliseconds for each block, so that a test meets a transfer on its way.
struct Slow<T>(T);
const TAKES: Duration = Duration::from_millis(5);

impl Source for Slow<Box<dyn Source>> {
    fn facts(&mut self) -> io::Result<Facts> {
        self.0.facts()
    }
    fn read_at(&mut self, at: u64, into: &mut [u8]) -> io::Result<usize> {
        std::thread::sleep(TAKES);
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
        std::thread::sleep(TAKES);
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

/// One file as the played core has it.
struct Row {
    transfer: Value,
    file: MemoryFile,
    /// Held by the line at work, until its thread has let go of the disk.
    turn: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Default)]
struct Book {
    rows: BTreeMap<OfferId, Row>,
    clock: u64,
    /// Where the news go, while a phone is connected.
    phone: Option<mpsc::UnboundedSender<Value>>,
    /// Ends the conversation, and each line.
    lines: Vec<CancellationToken>,
    calls: Vec<(String, Value)>,
}

struct Core {
    address: SocketAddr,
    book: Mutex<Book>,
    disk: Disk,
    key: Arc<SoftwareKey>,
    phone: Arc<SoftwareKey>,
    /// It is from before there were files.
    is_old: AtomicBool,
    /// Nobody gets in: the computer is asleep.
    is_away: AtomicBool,
    /// It takes no offer now, as a core that is stopping.
    is_stopping: AtomicBool,
    /// Its answer to `files/answer` comes once the file has passed: a slow disk writes the book meanwhile. One to an offer comes later than
    /// it is in the book.
    is_late: AtomicBool,
    /// The open files it takes.
    limit: AtomicUsize,
    /// The next lines that end before anybody has read what came over them.
    deaf: AtomicUsize,
    /// Lines that end once so many bytes have passed, the next one first.
    breaks: Mutex<Vec<u64>>,
    dialled: AtomicUsize,
    folder: tempfile::TempDir,
}

const FILES: [&str; 5] = ["files/list", "files/answer", "files/pause", "files/resume", "files/cancel"];

impl Core {
    async fn new() -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let key = || Arc::new(SoftwareKey::generate().unwrap());
        let core = Arc::new(Self {
            address: listener.local_addr().unwrap(),
            book: Mutex::default(),
            disk: Disk::new(),
            key: key(),
            phone: key(),
            is_old: AtomicBool::new(false),
            is_away: AtomicBool::new(false),
            is_stopping: AtomicBool::new(false),
            is_late: AtomicBool::new(false),
            limit: AtomicUsize::new(100),
            deaf: AtomicUsize::new(0),
            breaks: Mutex::default(),
            dialled: AtomicUsize::new(0),
            folder: tempfile::tempdir().unwrap(),
        });
        let served = core.clone();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                tokio::spawn(served.clone().enter(tcp));
            }
        });
        core
    }

    async fn enter(self: Arc<Self>, tcp: TcpStream) {
        if self.is_away.load(Ordering::SeqCst) {
            return;
        }
        tcp.set_nodelay(true).unwrap();
        let Ok(start) = LazyConfigAcceptor::new(rustls::server::Acceptor::default(), tcp).await else { return };
        let known = Arc::new(Known(self.phone.public_key().digest()));
        let is_file = start.client_hello().alpn().unwrap().any(|name| name == Alpn::Files.as_bytes());
        let config = if is_file { tls::files_server_config(self.key.clone(), known) } else { tls::server_config(self.key.clone(), known) };
        let Ok(stream) = start.into_stream(Arc::new(config.unwrap())).await else { return };
        let end = CancellationToken::new();
        self.book.lock().unwrap().lines.push(end.clone());
        if is_file {
            assert!(tls::peer(stream.get_ref().1, Alpn::Files).is_ok());
            self.dialled.fetch_add(1, Ordering::SeqCst);
            tokio::select! { () = self.serve(stream) => {}, () = end.cancelled() => {} }
        } else {
            tokio::select! { () = self.talk(stream) => {}, () = end.cancelled() => {} }
        }
    }

    #[allow(clippy::result_large_err, reason = "the callback's type is tungstenite's")]
    async fn talk(&self, stream: TlsStream<TcpStream>) {
        let greet = |_: &Request, mut response: Response| {
            response.headers_mut().insert(contract::CORE_VERSION_HEADER, "1".parse().unwrap());
            Ok(response)
        };
        let mut socket = accept_hdr_async(stream, greet).await.unwrap();
        let (tell, mut news) = mpsc::unbounded_channel();
        self.book.lock().unwrap().phone = Some(tell);
        loop {
            let said = tokio::select! {
                Some(news) = news.recv() => news,
                asked = socket.next() => {
                    let Some(Ok(asked)) = asked else { return };
                    let Message::Text(asked) = asked else { continue };
                    let asked: Value = serde_json::from_str(&asked).unwrap();
                    if asked["id"].is_null() { continue }
                    let answer = self.answer(asked["method"].as_str().unwrap(), &asked["params"]);
                    if asked["method"] == "files/answer" && self.is_late.load(Ordering::SeqCst) {
                        while let Some(told) = news.recv().await {
                            socket.send(Message::text(told.to_string())).await.unwrap();
                            if told["params"]["transfer"]["state"] == "done" { break }
                        }
                        sleep(Duration::from_millis(100)).await;
                    }
                    if asked["method"] == "files/offer" && self.is_late.load(Ordering::SeqCst) {
                        sleep(Duration::from_millis(200)).await;
                    }
                    // What it told of comes before the answer, as the core has it.
                    while let Ok(news) = news.try_recv() {
                        socket.send(Message::text(news.to_string())).await.unwrap();
                    }
                    match answer {
                        Ok(result) => json!({ "id": asked["id"], "result": result }),
                        Err(error) => json!({ "id": asked["id"], "error": error }),
                    }
                }
            };
            if socket.send(Message::text(said.to_string())).await.is_err() {
                return;
            }
        }
    }

    fn answer(&self, method: &str, params: &Value) -> Result<Value, Value> {
        let unknown = json!({ "code": -32601, "message": "unknown method" });
        match method {
            "initialize" => {
                let known: Value = serde_json::from_str(include_str!("../../../../../packages/protocol-client/conformance/options.json")).unwrap();
                let mut welcome = known["initializeResult"].clone();
                welcome["serverInstanceId"] = json!("host");
                return Ok(welcome);
            }
            "thread/list" => return Ok(json!({ "data": [] })),
            _ if !method.starts_with("files/") || self.is_old.load(Ordering::SeqCst) => return Err(unknown),
            _ => {}
        }
        self.book.lock().unwrap().calls.push((method.to_owned(), params.clone()));
        if method == "files/list" {
            let book = self.book.lock().unwrap();
            return Ok(json!({ "transfers": book.rows.values().rev().map(|row| row.transfer.clone()).collect::<Vec<_>>() }));
        }
        let id: OfferId = params["id"].as_str().unwrap().parse().unwrap();
        if method == "files/offer" {
            if self.is_stopping.load(Ordering::SeqCst) {
                let data = json!({ "reason": "domainError", "domain": "files", "code": "stopping", "message": "the core is stopping" });
                return Err(json!({ "code": -32000, "message": "the core is stopping", "data": data }));
            }
            if params["size"].as_u64().unwrap() > 1 << 40 || params["name"] == "too-big.bin" {
                let data = json!({ "reason": "domainError", "domain": "files", "code": "noSpace", "message": "there is no room for the file" });
                return Err(json!({ "code": -32000, "message": "there is no room for the file", "data": data }));
            }
            let is_new = !self.book.lock().unwrap().rows.contains_key(&id);
            let is_open = |row: &&Row| matches!(row.transfer["state"].as_str().unwrap(), "offered" | "waiting" | "moving" | "paused");
            if is_new && self.book.lock().unwrap().rows.values().filter(is_open).count() >= self.limit.load(Ordering::SeqCst) {
                let data = json!({ "reason": "domainError", "domain": "files", "code": "tooMany", "message": "that is the most" });
                return Err(json!({ "code": -32000, "message": "that is the most", "data": data }));
            }
            if is_new {
                let transfer = json!({
                    "id": id, "phone": "p", "way": "toComputer", "name": params["name"], "size": params["size"], "stamp": params["stamp"],
                    "from": { "kind": "person" }, "state": "waiting", "held": 0, "at": 1, "changedAt": 1, "threadId": params["threadId"],
                });
                self.book.lock().unwrap().rows.insert(id, Row { transfer, file: MemoryFile::new([]), turn: Arc::default() });
            }
        } else {
            assert!(FILES.contains(&method), "{method}");
            if !self.book.lock().unwrap().rows.contains_key(&id) {
                let data = json!({ "reason": "domainError", "domain": "files", "code": "noSuchTransfer", "message": "there is no such transfer" });
                return Err(json!({ "code": -32000, "message": "there is no such transfer", "data": data }));
            }
            let state = self.state(id);
            let to = match (method, state.as_str()) {
                ("files/answer", "offered") => {
                    if params["accept"] == true {
                        "waiting"
                    } else {
                        "refused"
                    }
                }
                ("files/pause", "waiting" | "moving") => "paused",
                ("files/resume", "paused" | "failed") => "waiting",
                ("files/cancel", "offered" | "waiting" | "moving" | "paused") => "cancelled",
                (_, now) => now,
            };
            self.turn(id, to, None);
        }
        Ok(json!({ "transfer": self.book.lock().unwrap().rows[&id].transfer }))
    }

    fn state(&self, id: OfferId) -> String {
        self.book.lock().unwrap().rows[&id].transfer["state"].as_str().unwrap().to_owned()
    }

    fn tell(&self, id: OfferId, held: u64) {
        let mut book = self.book.lock().unwrap();
        let Some(row) = book.rows.get_mut(&id) else { return };
        row.transfer["held"] = json!(held);
        let news = json!({ "method": "files/changed", "params": { "transfer": row.transfer }, "emittedAtMs": 1 });
        if let Some(phone) = &book.phone {
            let _ = phone.send(news);
        }
    }

    /// Changes a state and tells of it.
    fn turn(&self, id: OfferId, state: &str, why: Option<Why>) {
        let mut book = self.book.lock().unwrap();
        book.clock += 1;
        let clock = book.clock;
        let Some(row) = book.rows.get_mut(&id) else { return };
        if row.transfer["state"] == state {
            return;
        }
        row.transfer["state"] = json!(state);
        row.transfer["changedAt"] = json!(clock);
        if let Some(why) = why {
            row.transfer["why"] = json!(why);
        }
        let news = json!({ "method": "files/changed", "params": { "transfer": row.transfer }, "emittedAtMs": 1 });
        if let Some(phone) = &book.phone {
            let _ = phone.send(news);
        }
    }

    /// Offers a file to the phone.
    fn offer(&self, name: &str, content: Vec<u8>) -> OfferId {
        let id: OfferId = AssociationId::random().unwrap().as_str().parse().unwrap();
        let file = MemoryFile::new(content);
        let facts = file.facts();
        let transfer = json!({
            "id": id, "phone": "p", "way": "toPhone", "name": name, "size": facts.size, "stamp": facts.stamp, "note": "for you",
            "from": { "kind": "agent", "session": "s1" }, "state": "new", "held": 0, "at": 2, "changedAt": 1,
        });
        self.book.lock().unwrap().rows.insert(id, Row { transfer, file, turn: Arc::default() });
        self.turn(id, "offered", None);
        id
    }

    async fn serve(&self, mut stream: TlsStream<TcpStream>) {
        let Ok(open) = read_open(&mut stream).await else { return };
        if self.deaf.try_update(Ordering::SeqCst, Ordering::SeqCst, |left| left.checked_sub(1)).is_ok() {
            // The phone has said what it had to say by then.
            return sleep(Duration::from_millis(300)).await;
        }
        let id = open.offer;
        let turn = self.book.lock().unwrap().rows.get(&id).map(|row| row.turn.clone());
        let Some(turn) = turn else { return refuse(stream, Why::UnknownOffer, None).await };
        let _turn = turn.lock().await;
        let (way, state, file, facts) = {
            let book = self.book.lock().unwrap();
            let Some(row) = book.rows.get(&id) else { return };
            let stamp = Stamp::new(row.transfer["stamp"].as_str().unwrap()).unwrap();
            let facts = Facts { size: row.transfer["size"].as_u64().unwrap(), stamp };
            (row.transfer["way"].clone(), row.transfer["state"].clone(), row.file.clone(), facts)
        };
        assert_eq!(way == "toComputer", open.role == Role::Sender);
        if state == "done" && way == "toComputer" {
            return drop(already_landed(stream).await);
        }
        if state != "waiting" && state != "moving" {
            return refuse(stream, Why::UnknownOffer, None).await;
        }
        self.turn(id, "moving", None);
        let (out, mut seen) = watch::channel(Progress::default());
        let watched = seen.clone();
        let break_at = { self.breaks.lock().unwrap().pop() };
        let breaks = async {
            match break_at {
                // Behind the last byte and before the last word.
                Some(u64::MAX) => drop(seen.wait_for(|seen| seen.state == State::Finishing).await),
                Some(at) => drop(seen.wait_for(|seen| seen.held >= at && seen.state != State::Starting).await),
                None => std::future::pending().await,
            }
        };
        let offer = Offer { id, name: "up.bin".into(), size: facts.size, stamp: facts.stamp.clone(), from: mixdog_parcel::From::Person, note: None };
        let threads = Threads::default();
        let work = async {
            if way == "toComputer" {
                receive(stream, Box::new(Slow(self.disk.store(&offer))), facts, &threads, Control::new(), out).await.map(drop)
            } else {
                send(stream, Box::new(Slow(file.source())), &threads, Control::new(), out).await.map(drop)
            }
        };
        let ended = tokio::select! {
            ended = work => Some(ended),
            // The phone has heard how far it is, as the core says twice a second.
            () = async {
                breaks.await;
                if break_at != Some(u64::MAX) {
                    self.tell(id, watched.borrow().held);
                    sleep(Duration::from_millis(50)).await;
                }
            } => None,
        };
        while threads.at_work() > 0 {
            sleep(Duration::from_millis(1)).await;
        }
        let state = {
            let mut book = self.book.lock().unwrap();
            // A test may have taken the row away meanwhile, as a core forgets a transfer. Then there is nothing to note.
            let Some(row) = book.rows.get_mut(&id) else { return };
            row.transfer["held"] = json!(watched.borrow().held);
            row.transfer["state"].clone()
        };
        match ended {
            Some(Ok(())) => self.turn(id, "done", None),
            Some(Err(ended)) if !ended.worth_another_try() => {
                let cancelled = ended.why() == Some(Why::Cancelled);
                self.turn(id, if cancelled { "cancelled" } else { "failed" }, ended.why().filter(|_| !cancelled));
            }
            _ if state == "moving" => self.turn(id, "waiting", None),
            _ => {}
        }
    }

    /// The network goes: the conversation and every line.
    fn cut_all(&self) {
        let mut book = self.book.lock().unwrap();
        book.phone = None;
        book.lines.drain(..).for_each(|line| line.cancel());
    }

    fn dialled(&self) -> usize {
        self.dialled.load(Ordering::SeqCst)
    }

    fn calls(&self, method: &str) -> usize {
        self.book.lock().unwrap().calls.iter().filter(|(called, _)| called == method).count()
    }
}

/// A shelf on a card that is not in the phone.
struct Away;

impl Shelf for Away {
    fn store(&self, _: &Offer) -> io::Result<Box<dyn Store>> {
        Err(io::ErrorKind::NotFound.into())
    }

    fn source(&self, _: &str) -> io::Result<Box<dyn Source>> {
        Err(io::ErrorKind::NotFound.into())
    }
}

/// The app, as long as it is not ended.
struct App {
    phone: Connection,
    updates: Updates,
    files: Files,
}

impl App {
    async fn open(core: &Core) -> Self {
        Self::carrying(core, Box::new(|_| true)).await
    }

    async fn carrying(core: &Core, carries: Box<dyn Fn(&FileTransfer) -> bool + Send + Sync>) -> Self {
        Self::with(core, Arc::new(Folder::new(landed(core))), carries).await
    }

    async fn with(core: &Core, shelf: Arc<dyn Shelf>, carries: Box<dyn Fn(&FileTransfer) -> bool + Send + Sync>) -> Self {
        let folder = core.folder.path();
        let hosts = Hosts::open(folder.join("hosts")).unwrap().0;
        if hosts.list().unwrap().is_empty() {
            let addresses = vec![Address { endpoint: core.address, last_worked: None }];
            let id = AssociationId::random().unwrap();
            let host = core.key.public_key().digest();
            hosts.add(Association { id, host, host_name: None, name: None, addresses, ways: Vec::new(), paired_at: 0, last_online: None }).unwrap();
        }
        let id = hosts.list().unwrap()[0].id.clone();
        let (phone, updates) = Connection::to_host(id.as_str(), hosts, core.phone.clone(), "Phone".into(), "app".into()).unwrap();
        let options = FilesOptions { shelf, notes: folder.join("notes"), carries };
        let files = phone.files(options).unwrap();
        Self { phone, updates, files }
    }

    /// The transfer once it is as `wanted`.
    async fn until(&self, id: OfferId, what: &str, wanted: impl Fn(&FileTransfer) -> bool) -> FileTransfer {
        let (mut list, id) = (self.files.watch(), id.to_string());
        let found = list.wait_for(|list| list.items.iter().any(|transfer| transfer.id == id && wanted(transfer)));
        match timeout(Duration::from_secs(20), found).await {
            Ok(list) => list.unwrap().items.iter().find(|transfer| transfer.id == id).unwrap().clone(),
            Err(_) => panic!("{what} never came: {:?}", self.files.list()),
        }
    }

    async fn is_online(&mut self) {
        let online = async {
            while !matches!(self.phone.link(), LinkState::Online(_)) {
                self.updates.next().await;
            }
        };
        timeout(Duration::from_secs(20), online).await.expect("the conversation");
    }

    fn send(&self, file: NewFile) -> OfferId {
        let id = file.id.parse().unwrap();
        self.files.send(file).unwrap();
        id
    }

    fn now(&self, id: OfferId) -> FileTransfer {
        self.files.list().items.into_iter().find(|transfer| transfer.id == id.to_string()).unwrap()
    }

    /// Android ends it.
    async fn end(self) {
        self.files.close().await;
        self.phone.close().await;
    }

    async fn is(&self, id: OfferId, state: FileState) -> FileTransfer {
        self.until(id, &format!("{state:?}"), |transfer| transfer.state == state).await
    }
}

fn landed(core: &Core) -> PathBuf {
    core.folder.path().join("Coy")
}

/// What stands in the phone's folder.
fn names(core: &Core) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(landed(core)).into_iter().flatten().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

async fn leaves_nothing(core: &Core) {
    leaves_only(core, |_| false).await;
}

async fn leaves_only(core: &Core, may_stay: impl Fn(&str) -> bool) {
    for _ in 0..500 {
        if names(core).iter().all(|name| may_stay(name)) {
            return;
        }
        sleep(Duration::from_millis(20)).await;
    }
    panic!("{:?}", names(core));
}

fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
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

fn write(core: &Core, name: &str, content: &[u8]) -> NewFile {
    let path = core.folder.path().join(name);
    std::fs::write(&path, content).unwrap();
    NewFile { id: new_file_id().unwrap(), source: path.to_str().unwrap().into(), name: name.into(), note: None, session: Some("s1".into()) }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_received_once_the_person_wants_it() {
    let core = Core::new().await;
    let app = App::open(&core).await;
    let content = noise(3_000_000);
    let id = core.offer("../홍보 영상.mp4", content.clone());
    let offered = app.is(id, FileState::Offered).await;
    assert_eq!((offered.way, offered.size, offered.note.as_deref()), (FileWay::ToPhone, 3_000_000, Some("for you")));
    sleep(Duration::from_millis(300)).await;
    assert!(core.dialled() == 0 && names(&core).is_empty(), "nothing comes before that");
    app.files.accept(&offered.id);
    let done = app.until(id, "its place", |transfer| transfer.state == FileState::Done && transfer.place.is_some()).await;
    assert_eq!(done.held, 3_000_000);
    assert_eq!(done.place.as_deref(), landed(&core).join("홍보 영상.mp4").to_str());
    assert!(std::fs::read(done.place.unwrap()).unwrap() == content);
    assert_eq!((names(&core), core.dialled()), (vec!["홍보 영상.mp4".into()], 1));

    let unwanted = core.offer("b", vec![1]);
    app.is(unwanted, FileState::Offered).await;
    app.files.refuse(&unwanted.to_string());
    app.until(unwanted, "the core's word", |transfer| transfer.state == FileState::Refused && transfer.is_told).await;
    assert_eq!(core.state(unwanted), "refused");
    assert_eq!(core.dialled(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_sent_and_a_refusal_is_the_computers_own() {
    let core = Core::new().await;
    let app = App::open(&core).await;
    let content = noise(2_000_000);
    let file = write(&core, "녹음.m4a", &content);
    let id = app.send(file.clone());
    app.send(file.clone());
    let sent = app.is(id, FileState::Done).await;
    assert_eq!((sent.way, sent.session.as_deref(), sent.name.as_str(), sent.size), (FileWay::ToComputer, Some("s1"), "녹음.m4a", 2_000_000));
    app.send(file);
    assert_eq!((core.disk.landed().len(), core.calls("files/offer")), (1, 1), "a second tap is no second file");
    assert!(core.disk.landed()[0].1 == content);

    // Refused for good, or not there at all: that is said, and nothing is tried again, not after a new start of the app either.
    let refused = write(&core, "too-big.bin", b"x");
    let missing = NewFile { id: new_file_id().unwrap(), source: "/nowhere".into(), ..refused.clone() };
    let (refused, missing) = (app.send(refused), app.send(missing));
    assert_eq!(app.is(refused, FileState::Failed).await.why, Some(FileFailure::NoSpace));
    assert_eq!(app.is(missing, FileState::Failed).await.why, Some(FileFailure::Unreadable));
    sleep(Duration::from_millis(1500)).await;
    app.end().await;
    let app = App::open(&core).await;
    app.is(id, FileState::Done).await;
    assert_eq!(app.is(refused, FileState::Failed).await.why, Some(FileFailure::NoSpace));
    sleep(Duration::from_millis(1500)).await;
    assert_eq!(core.calls("files/offer"), 2);
    // The person has made room, and says so.
    app.files.resume(&refused.to_string());
    while core.calls("files/offer") < 3 {
        sleep(Duration::from_millis(20)).await;
    }
    app.is(refused, FileState::Failed).await;
    app.files.cancel(&refused.to_string());
    app.is(refused, FileState::Cancelled).await;
    app.end().await;
    let app = App::open(&core).await;
    app.is(missing, FileState::Failed).await;
    assert!(app.files.list().items.iter().all(|transfer| transfer.id != refused.to_string()));
}

/// Each line breaks somewhere else, once behind the last byte. The conversation stays, so the phone waits a moment each time.
#[tokio::test(flavor = "multi_thread")]
async fn a_broken_line_is_made_again_and_goes_on() {
    let core = Core::new().await;
    let app = App::open(&core).await;
    let content = noise(20_000_000);
    *core.breaks.lock().unwrap() = vec![u64::MAX, 12_000_000, 5_000_000];
    let down = core.offer("down.bin", content.clone());
    app.is(down, FileState::Offered).await;
    app.files.accept(&down.to_string());
    app.until(down, "the core's word", |transfer| transfer.state == FileState::Done && core.state(down) == "done").await;
    assert_eq!((names(&core), core.dialled()), (vec!["down.bin".into()], 4), "the last line brings only the word");
    assert!(std::fs::read(landed(&core).join("down.bin")).unwrap() == content);

    *core.breaks.lock().unwrap() = vec![12_000_000, 5_000_000];
    let up = app.send(write(&core, "up.bin", &content));
    app.is(up, FileState::Done).await;
    assert_eq!(core.disk.landed().len(), 1);
    assert!(core.disk.landed()[0].1 == content && core.disk.begun().is_sorted());
}

/// The network goes with everything on it. The files do not wait for their own clock once the conversation is back.
#[tokio::test(flavor = "multi_thread")]
async fn the_conversation_brings_the_files_back_with_it() {
    let core = Core::new().await;
    let app = App::open(&core).await;
    let content = noise(20_000_000);
    let down = core.offer("down.bin", content.clone());
    app.is(down, FileState::Offered).await;
    app.files.accept(&down.to_string());
    app.until(down, "some of it", |transfer| transfer.held > 1_000_000).await;
    core.cut_all();
    app.is(down, FileState::Done).await;
    assert!(core.dialled() >= 2 && std::fs::read(landed(&core).join("down.bin")).unwrap() == content);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_start_of_the_app_goes_on_with_both_ways() {
    let core = Core::new().await;
    let app = App::open(&core).await;
    let content = noise(20_000_000);
    let down = core.offer("down.bin", content.clone());
    app.is(down, FileState::Offered).await;
    app.files.accept(&down.to_string());
    let up = app.send(write(&core, "up.bin", &content));
    for id in [down, up] {
        app.until(id, "some of it", |transfer| transfer.held > 1_000_000).await;
    }
    let App { phone, files, .. } = app;
    files.close().await;
    phone.close().await;
    let kept = names(&core);
    assert_eq!(kept.len(), 2, "a partial file and its record: {kept:?}");
    let part = landed(&core).join(kept.iter().find(|name| name.ends_with(".part")).unwrap());
    assert!(std::fs::metadata(part).unwrap().len() > 1_000_000);

    let app = App::open(&core).await;
    for id in [down, up] {
        app.is(id, FileState::Done).await;
    }
    assert!(std::fs::read(landed(&core).join("down.bin")).unwrap() == content && core.disk.landed()[0].1 == content);
    assert!(core.disk.begun()[1] > 1_000_000, "{:?}", core.disk.begun());
    assert_eq!(names(&core), ["down.bin"]);
}

/// The computer's side cancelled it while the app was not there to hear of it.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_cancelled_meanwhile_is_thrown_away() {
    let core = Core::new().await;
    let app = App::open(&core).await;
    let ids = [core.offer("a.bin", noise(20_000_000)), core.offer("b.bin", noise(20_000_000))];
    for id in ids {
        app.is(id, FileState::Offered).await;
        app.files.accept(&id.to_string());
        app.until(id, "some of it", |transfer| transfer.held > 1_000_000).await;
    }
    app.files.close().await;
    app.phone.close().await;
    core.cut_all();
    assert_eq!(names(&core).len(), 4);
    core.turn(ids[0], "cancelled", None);
    // And this one the core does not even know any more.
    core.book.lock().unwrap().rows.remove(&ids[1]);
    // A shelf that cannot get at its places now loses none of them.
    let away = App::with(&core, Arc::new(Away), Box::new(|_| false)).await;
    away.is(ids[0], FileState::Cancelled).await;
    away.files.close().await;
    away.phone.close().await;
    assert_eq!(names(&core).len(), 4);
    let app = App::open(&core).await;
    app.is(ids[0], FileState::Cancelled).await;
    leaves_nothing(&core).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_and_a_cancel_reach_a_running_transfer() {
    let core = Core::new().await;
    let app = App::open(&core).await;
    let id = core.offer("a.bin", noise(30_000_000));
    app.is(id, FileState::Offered).await;
    app.files.accept(&id.to_string());
    app.until(id, "some of it", |transfer| transfer.held > 1_000_000).await;
    app.files.pause(&id.to_string());
    assert_eq!(app.now(id).state, FileState::Paused, "at once");
    // What was allowed before still arrives.
    sleep(Duration::from_millis(1500)).await;
    let held = app.is(id, FileState::Paused).await.held;
    sleep(Duration::from_millis(600)).await;
    assert_eq!(app.is(id, FileState::Paused).await.held, held, "nothing moves");
    // The line goes, and nobody makes another one for a transfer that is paused.
    let before = core.dialled();
    core.cut_all();
    sleep(Duration::from_millis(1500)).await;
    assert_eq!(core.dialled(), before);
    app.files.resume(&id.to_string());
    app.until(id, "more of it", |transfer| transfer.held > held).await;
    app.files.cancel(&id.to_string());
    app.is(id, FileState::Cancelled).await;
    leaves_nothing(&core).await;
}

/// The file that was to be sent is gone: the computer hears why, and the person can bring it back and go on.
#[tokio::test(flavor = "multi_thread")]
async fn a_source_that_is_gone_is_told() {
    let core = Core::new().await;
    let app = App::open(&core).await;
    *core.breaks.lock().unwrap() = vec![1_000_000];
    let file = write(&core, "up.bin", &noise(20_000_000));
    let id = app.send(file.clone());
    app.until(id, "a break", |transfer| transfer.state == FileState::Waiting && transfer.held > 0).await;
    std::fs::rename(&file.source, core.folder.path().join("away")).unwrap();
    let failed = app.is(id, FileState::Failed).await;
    assert_eq!(failed.why, Some(FileFailure::Unreadable));
    std::fs::rename(core.folder.path().join("away"), &file.source).unwrap();
    app.files.resume(&id.to_string());
    app.is(id, FileState::Done).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_core_without_files_has_none_and_is_no_worse_for_it() {
    let core = Core::new().await;
    core.is_old.store(true, Ordering::SeqCst);
    let mut app = App::open(&core).await;
    app.is_online().await;
    let id = app.send(write(&core, "a", b"a"));
    assert_eq!(app.is(id, FileState::Failed).await.why, Some(FileFailure::TooOld));
    assert!(app.files.list().known && matches!(app.phone.link(), LinkState::Online(_)));
    // The computer has got a newer Coy, which is all that there was to see to.
    core.is_old.store(false, Ordering::SeqCst);
    core.cut_all();
    app.is(id, FileState::Done).await;
    app.phone.refresh_sessions().await.unwrap();
}

/// A state of a later core. The others are shown, and nothing breaks.
#[tokio::test(flavor = "multi_thread")]
async fn a_transfer_that_does_not_read_hides_no_other() {
    let core = Core::new().await;
    let mut app = App::open(&core).await;
    let (odd, plain) = (core.offer("odd", vec![1]), core.offer("plain", vec![2]));
    app.is(odd, FileState::Offered).await;
    core.turn(odd, "teleported", None);
    core.cut_all();
    app.files.accept(&plain.to_string());
    app.is(plain, FileState::Done).await;
    app.is_online().await;
}

/// A program that was called for one file leaves the others alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_moves_only_what_it_carries() {
    let core = Core::new().await;
    let app = App::carrying(&core, Box::new(|transfer| transfer.name == "mine")).await;
    let (mine, theirs) = (core.offer("mine", vec![1]), core.offer("theirs", vec![2]));
    for id in [theirs, mine] {
        app.is(id, FileState::Offered).await;
        app.files.accept(&id.to_string());
    }
    app.is(mine, FileState::Done).await;
    sleep(Duration::from_millis(300)).await;
    assert_eq!((core.state(theirs).as_str(), core.dialled()), ("waiting", 1));
}

/// The core tells of a change before it answers, and a small file is there by then.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_comes_late_sets_nothing_back() {
    let core = Core::new().await;
    core.is_late.store(true, Ordering::SeqCst);
    let app = App::open(&core).await;
    let id = core.offer("a.txt", vec![1]);
    app.is(id, FileState::Offered).await;
    app.files.accept(&id.to_string());
    app.is(id, FileState::Done).await;
    sleep(Duration::from_millis(1500)).await;
    assert_eq!(core.dialled(), 1, "nobody asks again for a file that is here");
}

/// Each line moves something, so none is waited for longer than the one before.
#[tokio::test(flavor = "multi_thread")]
async fn a_line_that_moved_something_makes_the_next_wait_no_longer() {
    let core = Core::new().await;
    let app = App::open(&core).await;
    *core.breaks.lock().unwrap() = vec![40_000_000, 31_000_000, 22_000_000, 13_000_000];
    let down = core.offer("down.bin", noise(45_000_000));
    app.is(down, FileState::Offered).await;
    let begun = std::time::Instant::now();
    app.files.accept(&down.to_string());
    app.is(down, FileState::Done).await;
    assert_eq!(core.dialled(), 5);
    assert!(begun.elapsed() < Duration::from_secs(12), "{:?}", begun.elapsed());
}

/// The core remembers only so many files. One that arrived is not sent again because the core has forgotten it.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_arrived_is_not_offered_again() {
    let core = Core::new().await;
    let mut app = App::open(&core).await;
    let id = app.send(write(&core, "photo.jpg", &noise(10_000)));
    app.is(id, FileState::Done).await;
    sleep(Duration::from_millis(300)).await;
    core.book.lock().unwrap().rows.remove(&id);
    core.cut_all();
    app.is_online().await;
    sleep(Duration::from_millis(1500)).await;
    assert_eq!((core.calls("files/offer"), core.disk.landed().len()), (1, 1));
}

/// No line stands that could carry the word to the store, and the conversation goes on as it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_while_nothing_moves_leaves_nothing_on_the_phone() {
    let core = Core::new().await;
    let mut app = App::open(&core).await;
    let id = core.offer("a.bin", noise(30_000_000));
    app.is(id, FileState::Offered).await;
    app.files.accept(&id.to_string());
    app.until(id, "some of it", |transfer| transfer.held > 1_000_000).await;
    app.files.pause(&id.to_string());
    core.cut_all();
    sleep(Duration::from_millis(300)).await;
    app.is_online().await;
    sleep(Duration::from_millis(500)).await;
    assert_eq!(names(&core).len(), 2);
    app.files.cancel(&id.to_string());
    leaves_nothing(&core).await;
}

/// A file was given to the app while the computer slept, and the app was ended.
async fn sent_to_a_sleeping_computer(core: &Core) -> NewFile {
    core.is_away.store(true, Ordering::SeqCst);
    let app = App::open(core).await;
    let file = write(core, "a.bin", &noise(10_000));
    app.send(file.clone());
    app.end().await;
    file
}

#[tokio::test(flavor = "multi_thread")]
async fn a_core_that_takes_no_offer_now_is_asked_another_time() {
    let core = Core::new().await;
    let file = sent_to_a_sleeping_computer(&core).await;
    core.is_stopping.store(true, Ordering::SeqCst);
    core.is_away.store(false, Ordering::SeqCst);
    let app = App::open(&core).await;
    while core.calls("files/offer") == 0 {
        sleep(Duration::from_millis(20)).await;
    }
    sleep(Duration::from_millis(300)).await;
    assert_eq!(app.now(file.id.parse().unwrap()).state, FileState::Unheard);
    core.is_stopping.store(false, Ordering::SeqCst);
    core.cut_all();
    app.is(file.id.parse().unwrap(), FileState::Done).await;
    assert_eq!(core.disk.landed().len(), 1);
}

/// The person thinks better of a file before the computer has heard of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_was_cancelled_before_the_core_heard_of_it_is_not_sent() {
    let core = Core::new().await;
    let file = sent_to_a_sleeping_computer(&core).await;
    let app = App::open(&core).await;
    let id = file.id.parse().unwrap();
    assert_eq!(app.now(id).state, FileState::Unheard);
    app.files.cancel(&file.id);
    assert_eq!((app.now(id).state, app.now(id).is_told), (FileState::Cancelled, true));
    app.end().await;
    core.is_away.store(false, Ordering::SeqCst);
    let mut app = App::open(&core).await;
    app.is_online().await;
    sleep(Duration::from_millis(500)).await;
    assert_eq!((core.calls("files/offer"), core.disk.landed().len(), app.files.list().items.len()), (0, 0, 0));
}

/// The core has it in its book already, and the phone does not know.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_is_cancelled_while_it_is_offered_is_not_sent() {
    for wait in [0, 50, 200, 350] {
        let core = Core::new().await;
        core.is_late.store(true, Ordering::SeqCst);
        let mut app = App::open(&core).await;
        app.is_online().await;
        let id = app.send(write(&core, "a.bin", &noise(20_000_000)));
        sleep(Duration::from_millis(wait)).await;
        app.files.cancel(&id.to_string());
        assert_eq!(app.now(id).state, FileState::Cancelled);
        app.until(id, "the core's word", |transfer| transfer.state == FileState::Cancelled && transfer.is_told).await;
        sleep(Duration::from_millis(500)).await;
        assert!(core.disk.landed().is_empty());
        assert!(!core.book.lock().unwrap().rows.values().any(|row| row.transfer["state"] != "cancelled"));
    }
}

/// All that a person does is seen at once, and the core hears of it when it can, also from an app that was ended meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_done_while_the_computer_is_away_is_seen_at_once_and_told_later() {
    let core = Core::new().await;
    let mut app = App::open(&core).await;
    app.is_online().await;
    let ids = ["wanted", "unwanted", "held"].map(|name| core.offer(name, vec![1; 1000]));
    for id in ids {
        app.is(id, FileState::Offered).await;
    }
    core.is_away.store(true, Ordering::SeqCst);
    core.cut_all();
    let begun = std::time::Instant::now();
    let [wanted, unwanted, held] = ids;
    app.files.accept(&wanted.to_string());
    app.files.refuse(&unwanted.to_string());
    app.files.accept(&held.to_string());
    app.files.pause(&held.to_string());
    let file = write(&core, "sent", &[2; 3000]);
    let sent = app.send(file);
    let first = app.files.list().items[0].clone();
    assert!(begun.elapsed() < Duration::from_millis(100), "{:?}", begun.elapsed());
    assert_eq!((first.id, first.state, first.is_told), (sent.to_string(), FileState::Unheard, false));
    let stands = |app: &App| ids.map(|id| (app.now(id).state, app.now(id).is_told));
    assert_eq!(stands(&app), [(FileState::Waiting, false), (FileState::Refused, false), (FileState::Paused, false)]);
    app.until(sent, "its size", |transfer| transfer.size == 3000).await;
    app.end().await;

    core.is_away.store(false, Ordering::SeqCst);
    let app = App::open(&core).await;
    app.is(wanted, FileState::Done).await;
    app.is(sent, FileState::Done).await;
    app.until(held, "the core's word", |transfer| transfer.is_told).await;
    app.until(unwanted, "the core's word", |transfer| transfer.is_told).await;
    assert_eq!([unwanted, held].map(|id| core.state(id)), ["refused", "paused"]);
    assert_eq!((names(&core), core.disk.landed()[0].0.as_str()), (vec!["wanted".into()], "up.bin"));
}

/// Wi-Fi, mobile data, and Wi-Fi again. The app calls the method that it calls for the conversation, and nothing else.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_the_network_stops_what_is_not_allowed_and_brings_it_back() {
    let core = Core::new().await;
    let is_metered = Arc::new(AtomicBool::new(false));
    let asked = is_metered.clone();
    let app = App::carrying(&core, Box::new(move |transfer| transfer.size < 1_000_000 || !asked.load(Ordering::SeqCst))).await;
    let content = noise(30_000_000);
    let large = core.offer("large.bin", content.clone());
    app.is(large, FileState::Offered).await;
    app.files.accept(&large.to_string());
    app.until(large, "some of it", |transfer| transfer.held > 1_000_000).await;
    is_metered.store(true, Ordering::SeqCst);
    app.phone.network_changed();
    app.until(large, "a stop", |transfer| transfer.state == FileState::Waiting).await;
    let (held, dialled) = (app.now(large).held, core.dialled());
    // A second one that has never moved, and a small one that may.
    let (second, small) = (core.offer("second.bin", noise(2_000_000)), core.offer("small", vec![1]));
    for id in [second, small] {
        app.is(id, FileState::Offered).await;
        app.files.accept(&id.to_string());
    }
    app.is(small, FileState::Done).await;
    sleep(Duration::from_millis(1500)).await;
    assert_eq!((core.dialled(), core.state(large).as_str(), core.state(second).as_str()), (dialled + 1, "waiting", "waiting"));
    assert!(held > 1_000_000 && app.now(large).held == held);
    is_metered.store(false, Ordering::SeqCst);
    app.phone.network_changed();
    app.is(large, FileState::Done).await;
    app.is(second, FileState::Done).await;
    assert!(std::fs::read(landed(&core).join("large.bin")).unwrap() == content);
}

/// Somebody shares a hundred photos. The core takes three at a time.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_meets_the_limit_of_the_core() {
    let core = Core::new().await;
    core.limit.store(3, Ordering::SeqCst);
    let app = App::open(&core).await;
    let ids: Vec<_> = (0..40).map(|nth| app.send(write(&core, &format!("{nth}.jpg"), &noise(1000 + nth)))).collect();
    assert_eq!(
        app.files.list().items.iter().rev().map(|transfer| transfer.id.clone()).collect::<Vec<_>>(),
        ids.iter().map(ToString::to_string).collect::<Vec<_>>()
    );
    for id in ids {
        app.until(id, "its end", |transfer| {
            assert_ne!(transfer.state, FileState::Failed);
            transfer.state == FileState::Done
        })
        .await;
    }
    assert_eq!(core.disk.landed().len(), 40);
}

/// Four films were accepted before a photo.
#[tokio::test(flavor = "multi_thread")]
async fn a_small_file_does_not_wait_for_large_ones() {
    let core = Core::new().await;
    let app = App::open(&core).await;
    let (film, photo) = (noise(60_000_000), noise(8 * 1024 * 1024));
    let large: Vec<_> = (0..4).map(|nth| core.offer(&format!("{nth}.mp4"), film.clone())).collect();
    // One by one: the core may hear two answers of one moment in either order.
    for id in &large[..3] {
        app.is(*id, FileState::Offered).await;
        app.files.accept(&id.to_string());
        app.is(*id, FileState::Moving).await;
    }
    app.files.accept(&large[3].to_string());
    app.is(large[3], FileState::Waiting).await;
    let small = core.offer("photo.jpg", photo);
    app.is(small, FileState::Offered).await;
    app.files.accept(&small.to_string());
    app.is(small, FileState::Moving).await;
    let stands: Vec<_> = large.iter().map(|id| app.now(*id).state).collect();
    assert_eq!(stands, [FileState::Moving, FileState::Moving, FileState::Moving, FileState::Waiting]);
    app.is(small, FileState::Done).await;
}

/// The phone has no place for it, and the line breaks before the core has heard so.
#[tokio::test(flavor = "multi_thread")]
async fn what_this_phone_cannot_do_is_said_and_not_tried_again() {
    let core = Core::new().await;
    core.deaf.store(1, Ordering::SeqCst);
    let app = App::with(&core, Arc::new(Away), Box::new(|_| true)).await;
    let id = core.offer("a.bin", vec![1]);
    app.is(id, FileState::Offered).await;
    app.files.accept(&id.to_string());
    assert_eq!(app.is(id, FileState::Failed).await.why, Some(FileFailure::Unwritable));
    while core.state(id) != "failed" {
        sleep(Duration::from_millis(20)).await;
    }
    sleep(Duration::from_millis(2500)).await;
    assert_eq!((app.now(id).why, core.dialled()), (Some(FileFailure::Unwritable), 2));

    app.end().await;

    // A file of which this phone has no note any more: the core would wait for it for ever.
    let app = App::open(&core).await;
    let lost = write(&core, "lost.bin", &noise(20_000_000));
    *core.breaks.lock().unwrap() = vec![1_000_000];
    let lost = app.send(lost);
    app.until(lost, "a break", |transfer| transfer.held > 0).await;
    app.end().await;
    core.cut_all();
    std::fs::remove_dir_all(core.folder.path().join("notes")).unwrap();
    let app = App::open(&core).await;
    assert_eq!(app.is(lost, FileState::Failed).await.why, Some(FileFailure::UnknownOffer));
    app.until(lost, "the core's word", |_| core.state(lost) == "failed").await;
}

/// A card that has died takes every call and answers none.
#[tokio::test(flavor = "multi_thread")]
async fn a_shelf_that_never_answers_holds_nobody_up() {
    struct Dead;
    fn never<T>() -> T {
        loop {
            std::thread::park();
        }
    }
    impl Shelf for Dead {
        fn store(&self, _: &Offer) -> io::Result<Box<dyn Store>> {
            never()
        }
        fn source(&self, _: &str) -> io::Result<Box<dyn Source>> {
            never()
        }
    }
    let core = Core::new().await;
    let app = App::with(&core, Arc::new(Dead), Box::new(|_| true)).await;
    let id = core.offer("a.bin", vec![1]);
    app.is(id, FileState::Offered).await;
    let sent = app.send(write(&core, "b.bin", b"b"));
    app.files.accept(&id.to_string());
    app.is(id, FileState::Moving).await;
    // The others are heard and answered all the same.
    let other = core.offer("c.bin", vec![1]);
    app.is(other, FileState::Offered).await;
    app.files.refuse(&other.to_string());
    app.until(other, "the core's word", |transfer| transfer.is_told).await;
    assert_eq!(app.now(sent).state, FileState::Unheard);
    let begun = std::time::Instant::now();
    app.files.close().await;
    assert!(begun.elapsed() < Duration::from_secs(5), "{:?}", begun.elapsed());
}

/// Files of a drive that needs a network it does not have, and a card that has died. What lies elsewhere passes them.
#[tokio::test(flavor = "multi_thread")]
async fn what_hangs_on_a_dead_shelf_lets_the_others_pass() {
    struct Partly(Folder);
    fn hang_if(is_dead: bool) {
        if is_dead {
            loop {
                std::thread::park();
            }
        }
    }
    impl Shelf for Partly {
        fn store(&self, offer: &Offer) -> io::Result<Box<dyn Store>> {
            hang_if(offer.name.starts_with("dead"));
            self.0.store(offer)
        }
        fn source(&self, reference: &str) -> io::Result<Box<dyn Source>> {
            hang_if(reference.contains("dead"));
            self.0.source(reference)
        }
    }
    let core = Core::new().await;
    let mut app = App::with(&core, Arc::new(Partly(Folder::new(landed(&core)))), Box::new(|_| true)).await;
    app.is_online().await;
    for nth in 0..4 {
        app.send(write(&core, &format!("dead{nth}"), b"x"));
    }
    let sent = app.send(write(&core, "photo.jpg", b"x"));
    app.is(sent, FileState::Done).await;

    for nth in 0..5 {
        let id = core.offer(if nth < 4 { "dead" } else { "alive" }, vec![1]);
        app.is(id, FileState::Offered).await;
        app.files.accept(&id.to_string());
        if nth < 4 {
            app.is(id, FileState::Moving).await;
        } else {
            // It has no line until the others let go of theirs: when the network changes, or after a while.
            app.phone.network_changed();
            app.is(id, FileState::Done).await;
        }
    }
}

/// The phone's memory is full when the person sends the file that was to make room.
#[tokio::test(flavor = "multi_thread")]
async fn a_note_that_could_not_be_written_is_written_later() {
    let core = Core::new().await;
    core.is_away.store(true, Ordering::SeqCst);
    let app = App::open(&core).await;
    let (notes, aside) = (core.folder.path().join("notes"), core.folder.path().join("aside"));
    std::fs::rename(&notes, &aside).unwrap();
    let id = app.send(write(&core, "film.mp4", &noise(1000)));
    app.until(id, "its size", |transfer| transfer.size == 1000).await;
    sleep(Duration::from_millis(200)).await;
    std::fs::rename(&aside, &notes).unwrap();
    app.end().await;
    let app = App::open(&core).await;
    assert_eq!(app.files.list().items.len(), 1);
    core.is_away.store(false, Ordering::SeqCst);
    app.is(id, FileState::Done).await;
}

/// An app that writes into Android's shared folder has only the name to go by.
#[tokio::test(flavor = "multi_thread")]
async fn a_shelf_is_given_a_name_that_leads_nowhere() {
    struct Hears(Folder, Mutex<Vec<String>>);
    impl Shelf for Hears {
        fn store(&self, offer: &Offer) -> io::Result<Box<dyn Store>> {
            self.1.lock().unwrap().push(offer.name.clone());
            self.0.store(offer)
        }
        fn source(&self, reference: &str) -> io::Result<Box<dyn Source>> {
            self.0.source(reference)
        }
    }
    let core = Core::new().await;
    let shelf = Arc::new(Hears(Folder::new(landed(&core)), Mutex::default()));
    let app = App::with(&core, shelf.clone(), Box::new(|_| true)).await;
    let id = core.offer("../../a\u{202e}gpj.exe", vec![1]);
    assert_eq!(app.is(id, FileState::Offered).await.name, "agpj.exe");
    app.files.accept(&id.to_string());
    app.is(id, FileState::Done).await;
    assert_eq!(*shelf.1.lock().unwrap(), ["agpj.exe"]);
}

/// What a life of the app does in [`an_app_that_is_killed_at_any_moment_loses_nothing_and_sends_nothing_twice`]: it wants every file, sends
/// those of the plan, holds some for a while, and thinks better of others. It marks what it has done once that is on the disk.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "the program that the test below kills"]
async fn a_life_of_the_app() {
    let Some(folder) = std::env::var_os("COY_LIFE").map(PathBuf::from) else { return };
    let hosts = Hosts::open(folder.join("hosts")).unwrap().0;
    let id = hosts.list().unwrap()[0].id.clone();
    let key = Arc::new(SoftwareKey::from_pkcs8(&std::fs::read(folder.join("phone.key")).unwrap()).unwrap());
    let (phone, _updates) = Connection::to_host(id.as_str(), hosts, key, "Phone".into(), "app".into()).unwrap();
    let options = FilesOptions { shelf: Arc::new(Folder::new(folder.join("Coy"))), notes: folder.join("notes"), carries: Box::new(|_| true) };
    let files = phone.files(options).unwrap();
    let mark = |id: &str, what: &str| folder.join(format!("{id}.{what}"));
    let plan: Vec<(String, String, bool)> = serde_json::from_slice(&std::fs::read(folder.join("plan.json")).unwrap()).unwrap();
    let mut left = plan.into_iter().filter(|(id, ..)| !mark(id, "sent").exists()).collect::<Vec<_>>().into_iter();
    let mut turn = 0_u64;
    loop {
        turn += 1;
        for transfer in files.list().items {
            match transfer.state {
                FileState::Offered => files.accept(&transfer.id),
                FileState::Moving | FileState::Waiting if turn % 9 == 4 => files.pause(&transfer.id),
                FileState::Paused if turn.is_multiple_of(3) => files.resume(&transfer.id),
                _ => {}
            }
        }
        if let Some((id, source, is_unwanted)) = left.next() {
            files.send(NewFile { id: id.clone(), source, name: "a".into(), note: None, session: None }).unwrap();
            if is_unwanted {
                sleep(Duration::from_millis(turn * 40)).await;
                files.cancel(&id);
            }
            files.is_written().await;
            std::fs::write(mark(&id, "sent"), "").unwrap();
        }
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_that_is_killed_at_any_moment_loses_nothing_and_sends_nothing_twice() {
    let core = Core::new().await;
    core.limit.store(5, Ordering::SeqCst);
    App::open(&core).await.end().await;
    let folder = core.folder.path().to_owned();
    std::fs::write(folder.join("phone.key"), core.phone.to_pkcs8()).unwrap();
    let content = |nth: usize, size: usize| [&nth.to_be_bytes()[..], &noise(size)].concat();
    // Of what is unwanted none could pass before the person says so.
    let sent: Vec<_> = (0..12).map(|nth| (new_file_id().unwrap(), content(nth, if nth % 4 == 3 { 40_000_000 } else { 500_000 }), nth % 4 == 3)).collect();
    let plan: Vec<_> = sent.iter().map(|(id, content, is_unwanted)| (id, write(&core, id, content).source, is_unwanted)).collect();
    std::fs::write(folder.join("plan.json"), serde_json::to_vec(&plan).unwrap()).unwrap();
    let mut offered = Vec::new();
    for life in 0..20_usize {
        if life % 2 == 0 {
            let content = content(life, 400_000);
            offered.push((core.offer(&format!("{life}.bin"), content.clone()), content));
        }
        core.is_away.store(life % 6 == 5, Ordering::SeqCst);
        let mut app = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "a_life_of_the_app", "--ignored"])
            .env("COY_LIFE", &folder)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        // Times that share no measure with anything the app does.
        sleep(Duration::from_millis(80 + (life as u64 * 137) % 510)).await;
        assert!(app.try_wait().unwrap().is_none(), "it ended by itself");
        app.kill().unwrap();
        app.wait().unwrap();
    }
    core.is_away.store(false, Ordering::SeqCst);
    let app = App::open(&core).await;
    let begun = std::time::Instant::now();
    loop {
        let list = app.files.list();
        list.items.iter().filter(|transfer| transfer.state == FileState::Offered).for_each(|transfer| app.files.accept(&transfer.id));
        list.items.iter().filter(|transfer| transfer.state == FileState::Paused).for_each(|transfer| app.files.resume(&transfer.id));
        let is_settled = |transfer: &FileTransfer| matches!(transfer.state, FileState::Done | FileState::Cancelled) && transfer.is_told;
        if list.known && list.items.len() >= offered.len() && list.items.iter().all(is_settled) {
            break;
        }
        assert!(
            begun.elapsed() < Duration::from_secs(60),
            "{:?}, {:?}",
            app.phone.link(),
            list.items.iter().filter(|transfer| !is_settled(transfer)).collect::<Vec<_>>()
        );
        sleep(Duration::from_millis(50)).await;
    }
    let there = core.disk.landed();
    for (id, content, is_unwanted) in &sent {
        if folder.join(format!("{id}.sent")).exists() {
            let copies = there.iter().filter(|(_, bytes)| bytes == content).count();
            assert_eq!(copies, usize::from(!is_unwanted), "{id}, unwanted: {is_unwanted}");
        }
    }
    let here: Vec<_> = names(&core).iter().map(|name| std::fs::read(landed(&core).join(name)).unwrap()).collect();
    for (id, content) in &offered {
        // Killed between the name of a file and the note of it, the app receives it once more.
        assert!(here.contains(content), "{id}");
    }
    leaves_only(&core, |name| !name.starts_with('.')).await;
}
