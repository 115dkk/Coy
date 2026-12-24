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

use coy_phone_core::files::{FileFailure, FileList, FileState, FileTransfer, FileWay, Files, FilesOptions, Folder, NewFile, Shelf, new_file_id};
use coy_phone_core::reach::{Address, Association, AssociationId, Hosts};
use coy_phone_core::{Connection, LinkState, PhoneError, Updates};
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
    /// Its answer to `files/answer` comes once the file has passed: a slow disk writes the book meanwhile.
    is_late: AtomicBool,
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
        let row = book.rows.get_mut(&id).unwrap();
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
        self.book.lock().unwrap().rows.get_mut(&id).unwrap().transfer["held"] = json!(watched.borrow().held);
        match ended {
            Some(Ok(())) => self.turn(id, "done", None),
            Some(Err(ended)) if !ended.worth_another_try() => {
                let cancelled = ended.why() == Some(Why::Cancelled);
                self.turn(id, if cancelled { "cancelled" } else { "failed" }, ended.why().filter(|_| !cancelled));
            }
            _ if self.state(id) == "moving" => self.turn(id, "waiting", None),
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
            hosts.add(Association { id, host, host_name: None, name: None, addresses, paired_at: 0, last_online: None }).unwrap();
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
    for _ in 0..500 {
        if names(core).is_empty() {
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
    app.files.accept(&offered.id).await.unwrap();
    let done = app.until(id, "its place", |transfer| transfer.state == FileState::Done && transfer.place.is_some()).await;
    assert_eq!(done.held, 3_000_000);
    assert_eq!(done.place.as_deref(), landed(&core).join("홍보 영상.mp4").to_str());
    assert!(std::fs::read(done.place.unwrap()).unwrap() == content);
    assert_eq!((names(&core), core.dialled()), (vec!["홍보 영상.mp4".into()], 1));

    let unwanted = core.offer("b", vec![1]);
    app.is(unwanted, FileState::Offered).await;
    assert_eq!(app.files.refuse(&unwanted.to_string()).await.unwrap().state, FileState::Refused);
    assert_eq!(core.dialled(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_sent_and_a_refusal_is_the_computers_own() {
    let core = Core::new().await;
    let app = App::open(&core).await;
    let content = noise(2_000_000);
    let file = write(&core, "녹음.m4a", &content);
    let sent = app.files.send(file.clone()).await.unwrap();
    assert_eq!(app.files.send(file).await.unwrap().id, sent.id, "a second tap is no second file");
    assert_eq!((sent.way, sent.session.as_deref(), sent.name.as_str()), (FileWay::ToComputer, Some("s1"), "녹음.m4a"));
    let id = sent.id.parse().unwrap();
    app.is(id, FileState::Done).await;
    assert!(core.disk.landed()[0].1 == content);

    let refused = app.files.send(write(&core, "too-big.bin", b"x")).await.unwrap_err();
    assert_eq!(refused, PhoneError::Refused { code: Some("noSpace".into()), message: "there is no room for the file".into() });
    let missing = NewFile { id: new_file_id().unwrap(), source: "/nowhere".into(), name: "x".into(), note: None, session: None };
    assert!(matches!(app.files.send(missing).await, Err(PhoneError::Refused { code: Some(code), .. }) if code == "file"));
    // Nothing is tried again for them after a new start of the app.
    drop(app);
    let app = App::open(&core).await;
    app.is(id, FileState::Done).await;
    sleep(Duration::from_millis(300)).await;
    assert_eq!(core.calls("files/offer"), 3);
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
    app.files.accept(&down.to_string()).await.unwrap();
    app.until(down, "the core's word", |transfer| transfer.state == FileState::Done && core.state(down) == "done").await;
    assert_eq!((names(&core), core.dialled()), (vec!["down.bin".into()], 4), "the last line brings only the word");
    assert!(std::fs::read(landed(&core).join("down.bin")).unwrap() == content);

    *core.breaks.lock().unwrap() = vec![12_000_000, 5_000_000];
    let up = app.files.send(write(&core, "up.bin", &content)).await.unwrap().id.parse().unwrap();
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
    app.files.accept(&down.to_string()).await.unwrap();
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
    app.files.accept(&down.to_string()).await.unwrap();
    let up = app.files.send(write(&core, "up.bin", &content)).await.unwrap().id.parse().unwrap();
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
        app.files.accept(&id.to_string()).await.unwrap();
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
    app.files.accept(&id.to_string()).await.unwrap();
    app.until(id, "some of it", |transfer| transfer.held > 1_000_000).await;
    assert_eq!(app.files.pause(&id.to_string()).await.unwrap().state, FileState::Paused);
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
    app.files.resume(&id.to_string()).await.unwrap();
    app.until(id, "more of it", |transfer| transfer.held > held).await;
    app.files.cancel(&id.to_string()).await.unwrap();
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
    let id = app.files.send(file.clone()).await.unwrap().id.parse().unwrap();
    app.until(id, "a break", |transfer| transfer.state == FileState::Waiting && transfer.held > 0).await;
    std::fs::rename(&file.source, core.folder.path().join("away")).unwrap();
    let failed = app.is(id, FileState::Failed).await;
    assert_eq!(failed.why, Some(FileFailure::Unreadable));
    std::fs::rename(core.folder.path().join("away"), &file.source).unwrap();
    app.files.resume(&id.to_string()).await.unwrap();
    app.is(id, FileState::Done).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_core_without_files_has_none_and_is_no_worse_for_it() {
    let core = Core::new().await;
    core.is_old.store(true, Ordering::SeqCst);
    let mut app = App::open(&core).await;
    app.is_online().await;
    assert!(matches!(app.files.send(write(&core, "a", b"a")).await, Err(PhoneError::Refused { .. })));
    assert!(app.files.list() == FileList { items: Vec::new(), known: true } && matches!(app.phone.link(), LinkState::Online(_)));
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
    app.files.accept(&plain.to_string()).await.unwrap();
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
        app.files.accept(&id.to_string()).await.unwrap();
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
    app.files.accept(&id.to_string()).await.unwrap();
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
    app.files.accept(&down.to_string()).await.unwrap();
    app.is(down, FileState::Done).await;
    assert_eq!(core.dialled(), 5);
    assert!(begun.elapsed() < Duration::from_secs(12), "{:?}", begun.elapsed());
}

/// The core remembers only so many files. One that arrived is not sent again because the core has forgotten it.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_arrived_is_not_offered_again() {
    let core = Core::new().await;
    let mut app = App::open(&core).await;
    let id = app.files.send(write(&core, "photo.jpg", &noise(10_000))).await.unwrap().id.parse().unwrap();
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
    app.files.accept(&id.to_string()).await.unwrap();
    app.until(id, "some of it", |transfer| transfer.held > 1_000_000).await;
    app.files.pause(&id.to_string()).await.unwrap();
    core.cut_all();
    sleep(Duration::from_millis(300)).await;
    app.is_online().await;
    sleep(Duration::from_millis(500)).await;
    assert_eq!(names(&core).len(), 2);
    app.files.cancel(&id.to_string()).await.unwrap();
    leaves_nothing(&core).await;
}

/// A file was given to the app while the computer slept, and the app was ended.
async fn sent_to_a_sleeping_computer(core: &Core) -> NewFile {
    core.is_away.store(true, Ordering::SeqCst);
    let app = App::open(core).await;
    let file = write(core, "a.bin", &noise(10_000));
    assert!(timeout(Duration::from_millis(500), app.files.send(file.clone())).await.is_err());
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
    let _ = timeout(Duration::from_millis(500), app.files.cancel(&file.id)).await;
    drop(app);
    core.is_away.store(false, Ordering::SeqCst);
    let mut app = App::open(&core).await;
    app.is_online().await;
    sleep(Duration::from_millis(500)).await;
    assert_eq!((core.calls("files/offer"), core.disk.landed().len()), (0, 0));
}

/// Both calls wait for the computer, and nobody knows which one it hears first.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_is_cancelled_while_it_is_offered_is_not_sent() {
    for _ in 0..5 {
        let core = Core::new().await;
        core.is_away.store(true, Ordering::SeqCst);
        let app = App::open(&core).await;
        let file = write(&core, "a.bin", &noise(20_000_000));
        let cancelled = async {
            sleep(Duration::from_millis(100)).await;
            let wakes = async {
                sleep(Duration::from_millis(100)).await;
                core.is_away.store(false, Ordering::SeqCst);
            };
            tokio::join!(app.files.cancel(&file.id), wakes).0
        };
        let _ = tokio::join!(app.files.send(file.clone()), cancelled);
        sleep(Duration::from_millis(800)).await;
        assert!(core.disk.landed().is_empty());
        assert!(!core.book.lock().unwrap().rows.values().any(|row| row.transfer["state"] != "cancelled"));
    }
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
    app.files.accept(&id.to_string()).await.unwrap();
    app.is(id, FileState::Done).await;
    assert_eq!(*shelf.1.lock().unwrap(), ["agpj.exe"]);
}
