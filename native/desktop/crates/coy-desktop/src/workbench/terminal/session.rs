//! What goes on between a terminal and the core, away from the window. Three tasks do it for each terminal that is open:
//!
//! - [`follow`] begins the program or finds it, takes what it writes and hands it on at once. It never stops to look at it, because the client
//!   keeps the last 1024 messages for a reader and no more. After a lost connection it goes on where it was.
//! - [`write`] sends what is typed, in its order. A long paste goes in pieces that wait for the program, and Ctrl+C takes the rest of it back.
//! - [`parse`] feeds the grid, in pieces, so that the window gets at it between two of them, and tells the window what happened.
//!
//! What has come and is not in the grid yet is counted ([`Flow`]). When it is too much the core stops reading from the program, so a program
//! that writes without end takes no memory without end, and what a person sees is never far behind what the program has written.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;
use coy_terminal::{Event, Fair, Screen, Size, paste};
use gpui_kit::{App, AppContext, BackgroundExecutor, Task};
use mixdog_app_server_client::{CallOptions, ClientError, ClientEvent, ConnectionStatus, ProtocolClient, engine::Client};
use serde_json::{Value, json};
use tokio::sync::{broadcast::error::RecvError, mpsc, watch};

use super::super::fs::Trouble;
use super::hub::Hub;

/// The core stops reading from the program over this many bytes, and goes on below the second (as Mixdog's window did).
const MUCH: usize = 256 * 1024;
const LITTLE: usize = 32 * 1024;

/// The grid is locked for a piece of this size at a time.
const PIECE: usize = 8 * 1024;

/// The window hears of a grid that goes on changing this often at most.
const OFTEN: Duration = Duration::from_millis(8);

/// The core forgets after half a minute that somebody looks at a terminal, unless it is told again.
const LOOKS: Duration = Duration::from_secs(10);

/// How soon a connection is tried once more, and how long that wait gets.
const AGAIN: Duration = Duration::from_millis(500);
const LONGEST: Duration = Duration::from_secs(5);

/// What is typed goes as one message up to this length. A longer paste is cut into such pieces and each waits until the program has room.
const TYPED: usize = 4 * 1024;
const PASTED: usize = 16 * 1024;

/// Ctrl+C as a program hears it: the byte of old, and as the Kitty protocol writes it.
const INTERRUPTS: [&[u8]; 2] = [b"\x03", b"\x1b[99;5u"];

/// How a terminal is to be had.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Begin {
    /// The program is started in a folder. `profile` is the core's name for a shell, empty for the usual one.
    New { cwd: String, profile: String },
    /// It runs already, or it does not and nothing is started.
    Found,
}

/// A place in what the core tells of a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    epoch: String,
    seq: u64,
}

/// How a program ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct End {
    pub code: Option<i32>,
    /// The name of the signal that ended it.
    pub signal: Option<String>,
}

impl End {
    pub fn is_well(&self) -> bool {
        self.code == Some(0)
    }

    /// Of a program that ended while nobody listened the core tells neither code nor signal, and that is no failure.
    pub fn has_failed(&self) -> bool {
        self.signal.is_some() || self.code.is_some_and(|code| code != 0)
    }

    fn read(params: &Value) -> End {
        End { code: params["code"].as_i64().and_then(|code| i32::try_from(code).ok()), signal: params["signal"].as_str().map(str::to_owned) }
    }
}

/// What the window hears.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// The grid says something else.
    Drawn,
    /// It has begun anew with what the program wrote before, and it has the size that the program has in the core.
    Anew,
    Title(Option<String>),
    Bell,
    /// The program has put this on the clipboard.
    Copy(String),
    Begun,
    Ended(End),
    /// The core knows nothing of it any more.
    Gone,
    Failed(Trouble),
    Connected(bool),
}

/// What the window asks for.
#[derive(Debug)]
pub enum Ask {
    Resize(Size),
    /// The person can see it, or not any more.
    Shown(bool),
    /// The program is started once more in the same terminal.
    New {
        cwd: String,
        profile: String,
        size: Size,
    },
    /// It goes, and what runs in it.
    Close,
}

/// What comes from the core on its way to the grid.
#[derive(Debug, PartialEq)]
pub enum Told {
    /// All that there is so far, for an empty grid, and the sizes that it was written at.
    Anew {
        text: String,
        sizes: Vec<(usize, Size)>,
    },
    Output(Vec<u8>),
    News(News),
}

/// How much is on its way to the grid.
pub struct Flow {
    waiting: AtomicUsize,
    held: watch::Sender<bool>,
}

impl Default for Flow {
    fn default() -> Flow {
        Flow { waiting: AtomicUsize::new(0), held: watch::Sender::new(false) }
    }
}

impl Flow {
    pub fn came(&self, bytes: usize) {
        if self.waiting.fetch_add(bytes, Ordering::Relaxed) + bytes > MUCH {
            self.hold(true);
        }
    }

    fn went(&self, bytes: usize) {
        if self.waiting.fetch_sub(bytes, Ordering::Relaxed) - bytes < LITTLE {
            self.hold(false);
        }
    }

    fn hold(&self, hold: bool) {
        self.held.send_if_modified(|held| std::mem::replace(held, hold) != hold);
    }

    /// Resolves once there is room again.
    pub async fn room(&self) {
        let _ = self.held.subscribe().wait_for(|held| !held).await;
    }
}

/// A terminal that is followed. When it is dropped the program goes on in the core and nobody hears of it here.
pub struct Session {
    asks: mpsc::UnboundedSender<Ask>,
    typed: mpsc::UnboundedSender<Vec<u8>>,
    _parse: Task<()>,
}

impl Session {
    /// Follows the terminal `id` into `screen`.
    pub fn begin(hub: &Hub, id: String, begin: Begin, screen: Arc<Fair<Screen>>, cx: &App) -> (Session, mpsc::UnboundedReceiver<News>) {
        let (asks, asked) = mpsc::unbounded_channel();
        let (typed, to_type) = mpsc::unbounded_channel();
        let (tell, told) = mpsc::unbounded_channel();
        let flow = Arc::new(Flow::default());
        let size = screen.lock().size();
        let (own, mut follower) = (hub.clone(), Follower::new(id, size, tell, flow.clone()));
        hub.spawn(async move {
            let mut asked = asked;
            let mut start = Start { begin, shown: false };
            let mut wait = AGAIN;
            let client = loop {
                let error = match own.client().await {
                    Ok(client) => break client,
                    Err(error) => error,
                };
                // Coy's core is not there yet, or not any more: the window says so and tries it once more, as its own connection does.
                log::debug!("the terminals are not connected: {error}");
                follower.news(News::Connected(false));
                let rest = tokio::time::sleep(wait);
                tokio::pin!(rest);
                loop {
                    tokio::select! {
                        _ = &mut rest => break,
                        ask = asked.recv() => if !start.learn(ask, &mut follower) { return },
                    }
                }
                wait = (wait * 2).min(LONGEST);
            };
            follower.news(News::Connected(true));
            tokio::spawn(write(client.clone(), follower.id.clone(), to_type));
            follow(client, follower, start, asked).await;
        });
        let (_parse, news) = parse_in(screen, told, flow, typed.clone(), cx);
        (Session { asks, typed, _parse }, news)
    }

    pub fn write(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.typed.send(bytes);
        }
    }

    pub fn ask(&self, ask: Ask) {
        let _ = self.asks.send(ask);
    }
}

/// Feeds the grid on a thread of its own.
pub fn parse_in(
    screen: Arc<Fair<Screen>>,
    told: mpsc::UnboundedReceiver<Told>,
    flow: Arc<Flow>,
    answers: mpsc::UnboundedSender<Vec<u8>>,
    cx: &App,
) -> (Task<()>, mpsc::UnboundedReceiver<News>) {
    let (tell, news) = mpsc::unbounded_channel();
    let executor = cx.background_executor().clone();
    (cx.background_spawn(async move { parse(screen, told, flow, answers, tell, executor).await }), news)
}

async fn parse(
    screen: Arc<Fair<Screen>>,
    mut told: mpsc::UnboundedReceiver<Told>,
    flow: Arc<Flow>,
    answers: mpsc::UnboundedSender<Vec<u8>>,
    news: mpsc::UnboundedSender<News>,
    executor: BackgroundExecutor,
) {
    let mut drawn = Instant::now();
    let hear = |events: Vec<Event>| {
        for event in events {
            let _ = match event {
                Event::Answer(answer) => answers.send(answer.into_bytes()).map_err(drop),
                Event::Title(title) => news.send(News::Title(title)).map_err(drop),
                Event::Bell => news.send(News::Bell).map_err(drop),
                Event::Copy(text) => news.send(News::Copy(text)).map_err(drop),
            };
        }
    };
    loop {
        // A program that never ends the frame it draws in one go does not keep it for itself.
        let held = screen.lock().held_until();
        let next = match held {
            None => told.recv().await,
            Some(until) => tokio::select! {
                biased;
                next = told.recv() => next,
                () = executor.timer(until.saturating_duration_since(Instant::now())) => {
                    hear(screen.lock().release());
                    let _ = news.send(News::Drawn);
                    continue;
                }
            },
        };
        match next {
            None => return,
            Some(Told::Anew { text, sizes }) => {
                hear(screen.lock().replay(&text, &sizes));
                flow.went(text.len());
                let _ = news.send(News::Anew);
            }
            Some(Told::Output(bytes)) => {
                for piece in bytes.chunks(PIECE) {
                    hear(screen.lock().feed(piece));
                    flow.went(piece.len());
                    // While more is there already it is drawn now and then, and at its end always.
                    if drawn.elapsed() >= OFTEN {
                        drawn = Instant::now();
                        let _ = news.send(News::Drawn);
                    }
                }
                if told.is_empty() {
                    drawn = Instant::now();
                    let _ = news.send(News::Drawn);
                }
            }
            Some(Told::News(told)) => {
                if news.send(told).is_err() {
                    return;
                }
            }
        }
    }
}

/// What a message of the core is for a reader who has read up to a place.
#[derive(Debug, PartialEq, Eq)]
enum Turn {
    Next,
    /// It was read before, or it is of a program that ran there before this one.
    Old,
    /// Something before it is missing.
    Early,
}

impl Place {
    fn turn(&self, epoch: &str, seq: u64) -> Turn {
        match (self.epoch == epoch, seq.cmp(&(self.seq + 1))) {
            (true, std::cmp::Ordering::Equal) => Turn::Next,
            (true, std::cmp::Ordering::Greater) => Turn::Early,
            _ => Turn::Old,
        }
    }

    fn read(position: &Value, seq: Option<u64>) -> Option<Place> {
        Some(Place { epoch: position["epoch"].as_str()?.to_owned(), seq: seq? })
    }

    fn json(&self) -> Value {
        json!({ "epoch": self.epoch, "seq": self.seq })
    }
}

/// The line that the core writes under what a program wrote, in English, once it has ended. The window says it in the person's language.
fn without_last_line(text: &[u8]) -> (&[u8], &[u8]) {
    let start = b"\r\n[process exited with code ";
    let Some(rest) = text.strip_suffix(b"]\r\n") else { return (text, b"") };
    let digits = rest.iter().rev().take_while(|byte| byte.is_ascii_digit() || **byte == b'-').count();
    match rest[..rest.len() - digits].ends_with(start) && digits > 0 {
        true => text.split_at(rest.len() - digits - start.len()),
        false => (text, b""),
    }
}

/// The sizes at which a text was written, by the bytes of the text. The core counts them in the units of UTF-16.
fn sizes_of(text: &str, grids: &Value, now: Size) -> Vec<(usize, Size)> {
    let mut sizes: Vec<(usize, Size)> = Vec::new();
    let mut place = text.char_indices();
    let (mut units, mut byte) = (0, 0);
    for grid in grids.as_array().into_iter().flatten() {
        let number = |key: &str| grid[key].as_u64().and_then(|number| usize::try_from(number).ok());
        let (Some(at), Some(columns), Some(lines)) = (number("at"), number("cols"), number("rows")) else { continue };
        while units < at {
            let Some((start, c)) = place.next() else { break };
            (units, byte) = (units + c.len_utf16(), start + c.len_utf8());
        }
        sizes.push((byte, Size { columns, lines }));
    }
    if sizes.is_empty() {
        sizes.push((0, now));
    }
    sizes
}

/// Keeps where a terminal has been read to, and hands on what comes.
struct Follower {
    id: String,
    feed: String,
    size: Size,
    tell: mpsc::UnboundedSender<Told>,
    flow: Arc<Flow>,
    place: Option<Place>,
    /// What the terminal had written when it was attached to, and the core's list of the sizes that it was written at. The feed begins with it.
    before: Option<(String, Value)>,
    /// The program was started for this terminal just now. What it has written meanwhile was never read by anybody, so it is not a replay:
    /// a question in it, such as where the cursor is, still waits for its answer.
    fresh: bool,
    /// The core's own last line, until it is known whether it is that.
    last: Vec<u8>,
    ended: bool,
}

/// What follows from a message.
#[derive(Debug, PartialEq, Eq)]
enum Then {
    GoOn,
    /// Something is missing: the core is asked for it.
    Ask,
}

impl Follower {
    fn new(id: String, size: Size, tell: mpsc::UnboundedSender<Told>, flow: Arc<Flow>) -> Follower {
        let feed = format!("process:{id}");
        Follower { id, feed, size, tell, flow, place: None, before: None, fresh: false, last: Vec::new(), ended: false }
    }

    fn news(&self, news: News) {
        let _ = self.tell.send(Told::News(news));
    }

    /// The core sends what the terminal writes from here on, after all that there was when it begins anew (`mode`).
    fn listens(&mut self, answer: &Value) {
        let subscription = &answer["subscription"];
        self.place = Place::read(subscription, subscription["startSeq"].as_u64().map(|seq| seq.saturating_sub(1)));
        // Where the core's text begins within a character of two units, it has the second alone, which the feed writes as an unknown one.
        let cut = if answer["replayLeadUnit"].is_number() { "\u{fffd}" } else { "" };
        let text = answer["replay"].as_str().filter(|_| subscription["mode"] != "replay");
        self.before = text.map(|text| (format!("{cut}{text}"), answer["replayGrids"].clone()));
    }

    fn output(&mut self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            self.flow.came(bytes.len());
            let _ = self.tell.send(Told::Output(bytes));
        }
    }

    fn anew(&mut self, text: &str, grids: &Value) {
        self.last.clear();
        self.flow.came(text.len());
        let _ = self.tell.send(Told::Anew { text: text.to_owned(), sizes: sizes_of(text, grids, self.size) });
    }

    fn end(&mut self, end: End) {
        // It was the core's line, and the window says that itself.
        self.last.clear();
        self.ended = true;
        self.news(News::Ended(end));
    }

    /// Takes a message of this terminal's feed.
    fn take(&mut self, method: &str, epoch: &str, seq: u64, params: &Value) -> Then {
        if method == "feed/snapshot" {
            let state = &params["state"];
            let text = state["text"].as_str().unwrap_or_default();
            let ended = state["exited"] == true;
            let text = if ended { std::str::from_utf8(without_last_line(text.as_bytes()).0).unwrap_or(text) } else { text };
            // The sizes hold for what follows on the same beginning.
            let sizes = self.before.take().filter(|(before, _)| text.starts_with(before.as_str())).map_or(Value::Null, |(_, sizes)| sizes);
            if std::mem::take(&mut self.fresh) && !ended {
                self.anew("", &Value::Null);
                self.output(text.as_bytes().to_vec());
            } else {
                self.anew(text, &sizes);
            }
            self.place = Some(Place { epoch: epoch.to_owned(), seq });
            if ended {
                self.end(End::default());
            }
            return Then::GoOn;
        }
        let Some(place) = &mut self.place else { return Then::GoOn };
        match place.turn(epoch, seq) {
            Turn::Old => return Then::GoOn,
            Turn::Early => return Then::Ask,
            Turn::Next => place.seq = seq,
        }
        match method {
            "process/outputDelta" => {
                let bytes = params["bytesB64"].as_str().and_then(|bytes| base64::engine::general_purpose::STANDARD.decode(bytes).ok()).unwrap_or_default();
                let (bytes, last) = without_last_line(&bytes);
                // More came, so it was the program's own.
                let mut whole = std::mem::replace(&mut self.last, last.to_vec());
                whole.extend_from_slice(bytes);
                self.output(whole);
            }
            "process/exited" => self.end(End::read(params)),
            _ => {}
        }
        Then::GoOn
    }
}

async fn call(client: &Client, method: &str, params: Value) -> Result<Value, ClientError> {
    client.call_raw(method, params, CallOptions::default()).await
}

/// Asks for what the terminal writes: from the last place on, or without one for all that there is now and what follows. `false` when the core
/// does not know it.
///
/// `terminal/attach` alone says at which sizes the text was written that it begins with, so it is asked first, also after a lost connection:
/// what was missed may be more than the core still has piece by piece, and then it is all told anew. Of a program that has ended it knows
/// nothing, but its feed can still be asked for by name, and says how it ended.
///
/// The core does not send again on a connection what it has sent there. So whoever has missed something on it leaves the feed first ([`again`]).
async fn listen(client: &Client, follower: &mut Follower) -> Result<bool, ClientError> {
    let from = |mut params: Value| {
        if let Some(place) = &follower.place {
            params["resumeFrom"] = place.json();
        }
        params
    };
    let (by_id, by_name) = (from(json!({ "tabId": follower.id })), from(json!({ "feedId": follower.feed })));
    let mut answer = call(client, "terminal/attach", by_id).await?;
    if answer.is_null() {
        answer = match call(client, "feed/subscribe", by_name).await {
            // Another core serves now, and the program went with the old one.
            Err(ClientError::Rpc(_)) => return Ok(false),
            answer => answer?,
        };
    }
    follower.listens(&answer);
    Ok(true)
}

/// Starts the program or finds it, and tells how that went. What comes back is still to be done: the connection was lost over it.
async fn begin(client: &Client, follower: &mut Follower, begin: Begin) -> Option<Begin> {
    let error = match run(client, follower, &begin).await {
        Ok(true) => {
            follower.news(News::Begun);
            return None;
        }
        Ok(false) => {
            follower.news(News::Gone);
            return None;
        }
        Err(error) => error,
    };
    let trouble = match Trouble::of(&error) {
        // To begin a second time under the same id is to find what began the first time.
        Trouble::Unreachable | Trouble::Unknown => {
            follower.news(News::Connected(false));
            return Some(begin);
        }
        trouble => trouble,
    };
    log::info!("a terminal did not begin: {error}");
    follower.news(News::Failed(trouble));
    None
}

/// `false` when it is not there.
async fn run(client: &Client, follower: &mut Follower, begin: &Begin) -> Result<bool, ClientError> {
    (follower.place, follower.ended, follower.before, follower.fresh) = (None, false, None, false);
    if let Begin::New { cwd, profile } = begin {
        let Size { columns, lines } = follower.size;
        let options = json!({ "cwd": cwd, "profile": profile, "cols": columns, "rows": lines });
        let answer = call(client, "terminal/ensure", json!({ "tabId": follower.id, "options": options })).await?;
        follower.fresh = answer["spawned"] == true;
    }
    listen(client, follower).await
}

/// Goes on from the last place that was read. `heard`: on a connection that has it already, where something was missed.
async fn again(client: &Client, follower: &mut Follower, heard: bool) {
    if follower.place.is_none() || follower.ended {
        return;
    }
    if heard {
        let _ = call(client, "feed/unsubscribe", json!({ "feedId": follower.feed })).await;
    }
    match listen(client, follower).await {
        Ok(true) => {}
        Ok(false) | Err(ClientError::Rpc(_)) => {
            follower.ended = true;
            follower.news(News::Gone);
        }
        // It is tried once more when the connection is back.
        Err(error) => log::debug!("a terminal is not heard: {error}"),
    }
}

/// What is to be done once there is a connection.
#[derive(Debug, PartialEq)]
struct Start {
    begin: Begin,
    shown: bool,
}

impl Start {
    /// Takes what is asked for before that. `false` when nobody wants it any more.
    fn learn(&mut self, ask: Option<Ask>, follower: &mut Follower) -> bool {
        match ask {
            None | Some(Ask::Close) => return false,
            Some(Ask::Resize(size)) => follower.size = size,
            Some(Ask::Shown(shown)) => self.shown = shown,
            Some(Ask::New { cwd, profile, size }) => (follower.size, self.begin) = (size, Begin::New { cwd, profile }),
        }
        true
    }
}

/// Follows a terminal until nobody asks any more.
async fn follow(client: Arc<Client>, mut follower: Follower, start: Start, mut asked: mpsc::UnboundedReceiver<Ask>) {
    let mut events = client.events();
    let holding = tokio::spawn(hold(client.clone(), follower.id.clone(), follower.flow.held.subscribe()));
    let mut shown = start.shown;
    let mut look = tokio::time::interval(LOOKS);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut waits = begin(&client, &mut follower, start.begin).await;
    look_at(&client, &follower.id, shown);
    loop {
        tokio::select! {
            biased;
            ask = asked.recv() => match ask {
                None => break,
                Some(Ask::Close) => {
                    if let Err(error) = call(&client, "terminal/dispose", json!({ "tabId": follower.id })).await {
                        log::info!("a terminal was not closed: {error}");
                    }
                    break;
                }
                Some(Ask::Resize(size)) => {
                    follower.size = size;
                    let _ = client.notify("terminal/resize", json!({ "tabId": follower.id, "cols": size.columns, "rows": size.lines })).await;
                }
                Some(Ask::Shown(now)) => {
                    shown = now;
                    look_at(&client, &follower.id, shown);
                }
                Some(Ask::New { cwd, profile, size }) => {
                    follower.size = size;
                    waits = begin(&client, &mut follower, Begin::New { cwd, profile }).await;
                    look_at(&client, &follower.id, shown);
                }
            },
            _ = look.tick(), if shown && !follower.ended => look_at(&client, &follower.id, true),
            event = events.recv() => match event {
                Ok(ClientEvent::Notification(notification)) => {
                    let Some(feed) = notification.feed.as_ref().filter(|feed| feed.id.as_str() == follower.feed) else { continue };
                    let params = notification.params.as_ref().unwrap_or(&Value::Null);
                    if follower.take(&notification.method, feed.epoch.as_str(), feed.seq, params) == Then::Ask {
                        again(&client, &mut follower, true).await;
                    }
                }
                Ok(ClientEvent::Status(ConnectionStatus::Ready { .. })) => {
                    match waits.take() {
                        Some(how) => {
                            waits = begin(&client, &mut follower, how).await;
                            if waits.is_some() {
                                continue;
                            }
                        }
                        None => again(&client, &mut follower, false).await,
                    }
                    if !follower.ended {
                        // The core has forgotten both with the connection.
                        look_at(&client, &follower.id, shown);
                        follower.flow.held.send_modify(|_| {});
                    }
                    follower.news(News::Connected(true));
                }
                Ok(ClientEvent::Status(_)) => follower.news(News::Connected(false)),
                // The connection is closed and made anew after this.
                Ok(ClientEvent::ProtocolViolation(what)) => log::warn!("the terminals' connection: {what}"),
                Err(RecvError::Lagged(_)) => again(&client, &mut follower, true).await,
                Err(RecvError::Closed) => return,
                Ok(_) => {}
            },
        }
    }
    holding.abort();
    let _ = call(&client, "feed/unsubscribe", json!({ "feedId": follower.feed })).await;
    if *follower.flow.held.borrow() {
        let _ = call(&client, "terminal/resume", json!({ "tabId": follower.id })).await;
    }
}

/// Says whether the person looks at it: a command that ends meanwhile is no news then. Nobody waits for the answer.
fn look_at(client: &Arc<Client>, id: &str, shown: bool) {
    let (client, params) = (client.clone(), json!({ "tabId": id, "focused": shown }));
    tokio::spawn(async move { call(&client, "terminal/focus", params).await.map(drop) });
}

/// Has the core stop reading from the program and go on, one after the other.
async fn hold(client: Arc<Client>, id: String, mut held: watch::Receiver<bool>) {
    while held.changed().await.is_ok() {
        let method = if *held.borrow_and_update() { "terminal/pause" } else { "terminal/resume" };
        let _ = call(&client, method, json!({ "tabId": id })).await;
    }
}

/// What waits to be sent, in its order.
#[derive(Default)]
struct Outbox {
    pieces: VecDeque<Vec<u8>>,
    /// The program has heard that a paste begins and not yet that it ends.
    pasting: bool,
}

impl Outbox {
    fn next(&mut self) -> Option<Vec<u8>> {
        let piece = self.pieces.pop_front()?;
        self.pasting = (self.pasting || piece.starts_with(paste::BEGINS)) && !piece.ends_with(paste::ENDS);
        Some(piece)
    }

    fn put(&mut self, bytes: Vec<u8>) {
        // Whoever presses Ctrl+C wants an end to what is still being pasted. The program has to hear of that end, or it takes all that is
        // typed from then on for more of the paste.
        if INTERRUPTS.contains(&bytes.as_slice()) {
            self.pieces.clear();
            if std::mem::take(&mut self.pasting) {
                self.pieces.push_back(paste::ENDS.to_vec());
            }
        }
        if bytes.len() <= TYPED {
            return self.pieces.push_back(bytes);
        }
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            let mut end = rest.len().min(PASTED);
            // Not within the mark at its end.
            if (1..paste::ENDS.len()).contains(&(rest.len() - end)) {
                end -= paste::ENDS.len();
            }
            // Not within a character.
            while end < rest.len() && end > 1 && rest[end] & 0xc0 == 0x80 {
                end -= 1;
            }
            let (piece, after) = rest.split_at(end);
            self.pieces.push_back(piece.to_vec());
            rest = after;
        }
    }
}

async fn write(client: Arc<Client>, id: String, mut typed: mpsc::UnboundedReceiver<Vec<u8>>) {
    let mut out = Outbox::default();
    let base64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    loop {
        let Some(bytes) = out.next() else {
            let Some(bytes) = typed.recv().await else { return };
            out.put(bytes);
            continue;
        };
        if bytes.len() <= TYPED {
            // Keys are a message without an answer. Only the old way to tell of the mouse is no text.
            let sent = match std::str::from_utf8(&bytes) {
                Ok(text) => client.notify("terminal/input", json!({ "tabId": id, "data": text })).await,
                Err(_) => client.notify("process/input", json!({ "processHandle": id, "bytesB64": base64(&bytes) })).await,
            };
            if let Err(error) = sent {
                log::debug!("what was typed did not go out: {error}");
            }
            continue;
        }
        let params = json!({ "processHandle": id, "bytesB64": base64(&bytes) });
        let mut writing = std::pin::pin!(call(&client, "process/writeStdin", params));
        loop {
            tokio::select! {
                written = &mut writing => {
                    // A lost connection is waited for. This is a program that has ended, and the next one has heard of no paste.
                    if written.is_err() {
                        out = Outbox::default();
                    }
                    break;
                }
                more = typed.recv() => match more {
                    Some(bytes) => out.put(bytes),
                    None => return,
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use coy_terminal::Mode;

    use super::*;
    use crate::connection::tests::{answered, connected, sent};

    fn follower() -> (Follower, mpsc::UnboundedReceiver<Told>) {
        let (tell, told) = mpsc::unbounded_channel();
        (Follower::new("term_a".into(), Size { columns: 80, lines: 24 }, tell, Arc::new(Flow::default())), told)
    }

    fn all(told: &mut mpsc::UnboundedReceiver<Told>) -> Vec<Told> {
        std::iter::from_fn(|| told.try_recv().ok()).collect()
    }

    fn output(text: &str) -> Value {
        json!({ "processHandle": "term_a", "bytesB64": base64::engine::general_purpose::STANDARD.encode(text) })
    }

    fn wrote(text: &str) -> Told {
        Told::Output(text.as_bytes().to_vec())
    }

    #[test]
    fn what_was_read_is_not_read_again_and_a_gap_is_noticed() {
        let (mut follower, mut told) = follower();
        assert_eq!(follower.take("process/outputDelta", "e", 4, &output("x")), Then::GoOn, "it was not asked for yet");
        assert_eq!(follower.take("feed/snapshot", "e", 4, &json!({ "state": { "text": "$ " } })), Then::GoOn);
        for (seq, text, then) in
            [(5, "a", Then::GoOn), (5, "a", Then::GoOn), (6, "b", Then::GoOn), (8, "d", Then::Ask), (7, "c", Then::GoOn), (8, "d", Then::GoOn)]
        {
            assert_eq!(follower.take("process/outputDelta", "e", seq, &output(text)), then, "{seq}");
        }
        assert_eq!(follower.take("process/outputDelta", "older", 9, &output("z")), Then::GoOn, "of the program before this one");
        let sizes = vec![(0, Size { columns: 80, lines: 24 })];
        assert_eq!(all(&mut told), [Told::Anew { text: "$ ".into(), sizes }, wrote("a"), wrote("b"), wrote("c"), wrote("d")]);
    }

    #[test]
    fn what_is_asked_before_there_is_a_connection_is_kept() {
        let (mut follower, _told) = follower();
        let mut start = Start { begin: Begin::Found, shown: false };
        let size = Size { columns: 100, lines: 40 };
        assert!(start.learn(Some(Ask::Shown(true)), &mut follower));
        assert!(start.learn(Some(Ask::Resize(size)), &mut follower));
        assert_eq!((&start.begin, start.shown, follower.size), (&Begin::Found, true, size));
        assert!(start.learn(Some(Ask::New { cwd: "/w".into(), profile: String::new(), size }), &mut follower));
        assert_eq!(start.begin, Begin::New { cwd: "/w".into(), profile: String::new() });
        assert!(!start.learn(Some(Ask::Close), &mut follower) && !start.learn(None, &mut follower));
    }

    #[test]
    fn the_line_of_the_core_at_the_end_is_not_shown() {
        let (mut follower, mut told) = follower();
        follower.take("feed/snapshot", "e", 0, &json!({ "state": { "text": "" } }));
        all(&mut told);
        let line = "\r\n[process exited with code 3]\r\n";
        follower.take("process/outputDelta", "e", 1, &output(&format!("bye{line}")));
        follower.take("process/exited", "e", 2, &json!({ "code": 3 }));
        assert_eq!(all(&mut told), [wrote("bye"), Told::News(News::Ended(End { code: Some(3), signal: None }))]);
        assert!(follower.ended);

        // A program may write such a line itself.
        let (mut follower, mut told) = self::follower();
        follower.take("feed/snapshot", "e", 0, &json!({ "state": { "text": "" } }));
        all(&mut told);
        follower.take("process/outputDelta", "e", 1, &output(line));
        assert_eq!(all(&mut told), []);
        follower.take("process/outputDelta", "e", 2, &output("$ "));
        assert_eq!(all(&mut told), [wrote(&format!("{line}$ "))]);
    }

    #[test]
    fn a_program_that_ended_meanwhile_is_shown_as_it_was() {
        let (mut follower, mut told) = follower();
        follower.take("feed/snapshot", "e", 9, &json!({ "state": { "text": "done\r\n[process exited with code -1]\r\n", "exited": true } }));
        let sizes = vec![(0, Size { columns: 80, lines: 24 })];
        assert_eq!(all(&mut told), [Told::Anew { text: "done".into(), sizes }, Told::News(News::Ended(End::default()))]);
    }

    #[test]
    fn what_a_new_program_asked_before_it_was_heard_is_answered() {
        let (mut follower, mut told) = follower();
        let sizes = vec![(0, Size { columns: 80, lines: 24 })];
        let snapshot = json!({ "state": { "text": "\u{1b}[6n" } });
        follower.fresh = true;
        follower.take("feed/snapshot", "e", 1, &snapshot);
        assert_eq!(all(&mut told), [Told::Anew { text: String::new(), sizes: sizes.clone() }, wrote("\u{1b}[6n")]);
        // One more is what was read already.
        follower.take("feed/snapshot", "e", 1, &snapshot);
        assert_eq!(all(&mut told), [Told::Anew { text: "\u{1b}[6n".into(), sizes }]);
    }

    #[test]
    fn the_sizes_of_a_replay_are_counted_in_the_units_of_utf_16() {
        let now = Size { columns: 100, lines: 30 };
        let grids = json!([{ "at": 0, "cols": 80, "rows": 24 }, { "at": 3, "cols": 90, "rows": 24 }, { "at": 5, "cols": 100, "rows": 30 }]);
        // The picture takes two units and four bytes, the syllable one and three.
        let sizes = sizes_of("\u{1f600}\u{ac00}ab", &grids, now);
        assert_eq!(sizes, [(0, Size { columns: 80, lines: 24 }), (7, Size { columns: 90, lines: 24 }), (9, now)]);
        assert_eq!(sizes_of("ab", &Value::Null, now), [(0, now)]);
    }

    /// An answer to `terminal/attach` or `feed/subscribe` that goes on after `seq`.
    fn subscribed(mode: &str, seq: u64, more: Value) -> Value {
        let mut answer = json!({ "subscription": { "id": "c1", "mode": mode, "epoch": "e", "startSeq": seq + 1, "liveSeq": seq + 1 } });
        answer.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        answer
    }

    /// Listens as `place` has it, with a core that gives these answers: what it was asked, and whether it knows the terminal.
    async fn heard(place: Option<Place>, answers: Vec<Value>) -> (Vec<(String, Value)>, bool, Follower, mpsc::UnboundedReceiver<Told>) {
        let (client, conn, _) = connected().await;
        let (mut follower, told) = follower();
        follower.place = place;
        let listening = tokio::spawn(async move { (listen(&client, &mut follower).await.unwrap(), follower) });
        let mut asked = Vec::new();
        for answer in answers {
            if answer["code"].is_string() {
                let call = sent(&conn).await;
                conn.server_send(&json!({ "id": call["id"], "error": { "code": -32602, "message": "invalidParams", "data": answer } }));
                asked.push((call["method"].as_str().unwrap().to_owned(), call["params"].clone()));
            } else {
                asked.push(answered(&conn, answer).await);
            }
        }
        let (knows, follower) = listening.await.unwrap();
        (asked, knows, follower, told)
    }

    #[tokio::test]
    async fn what_is_attached_to_is_told_once_with_the_sizes_it_was_written_at() {
        let grids = json!([{ "at": 0, "cols": 80, "rows": 24 }, { "at": 2, "cols": 90, "rows": 24 }]);
        let (asked, knows, mut follower, mut told) = heard(None, vec![subscribed("snapshot", 7, json!({ "replay": "ab", "replayGrids": grids }))]).await;
        assert_eq!((asked, knows), (vec![("terminal/attach".to_owned(), json!({ "tabId": "term_a" }))], true), "and nothing is subscribed to beside it");
        follower.take("feed/snapshot", "e", 7, &json!({ "state": { "text": "ab" } }));
        follower.take("process/outputDelta", "e", 8, &output("c"));
        let sizes = vec![(0, Size { columns: 80, lines: 24 }), (2, Size { columns: 90, lines: 24 })];
        assert_eq!(all(&mut told), [Told::Anew { text: "ab".into(), sizes }, wrote("c")]);
    }

    #[tokio::test]
    async fn a_text_that_begins_within_a_character_keeps_its_sizes() {
        let grids = json!([{ "at": 0, "cols": 80, "rows": 24 }, { "at": 2, "cols": 90, "rows": 24 }]);
        let answer = subscribed("snapshot", 7, json!({ "replay": "ab", "replayLeadUnit": 0xde00, "replayGrids": grids }));
        let (_, _, mut follower, mut told) = heard(None, vec![answer]).await;
        follower.take("feed/snapshot", "e", 7, &json!({ "state": { "text": "\u{fffd}ab" } }));
        // The unknown character is one unit and three bytes, so the second size holds from `b` on.
        let sizes = vec![(0, Size { columns: 80, lines: 24 }), (4, Size { columns: 90, lines: 24 })];
        assert_eq!(all(&mut told), [Told::Anew { text: "\u{fffd}ab".into(), sizes }]);
    }

    #[tokio::test]
    async fn after_a_lost_connection_it_goes_on_where_it_was() {
        let place = || Some(Place { epoch: "e".into(), seq: 7 });
        let from = json!({ "epoch": "e", "seq": 7 });
        let again = ("terminal/attach".to_owned(), json!({ "tabId": "term_a", "resumeFrom": from }));
        let (asked, knows, mut follower, mut told) = heard(place(), vec![subscribed("replay", 7, json!({ "replay": "all of it" }))]).await;
        assert_eq!((asked, knows), (vec![again.clone()], true));
        follower.take("process/outputDelta", "e", 8, &output("c"));
        assert_eq!(all(&mut told), [wrote("c")]);

        // It has ended meanwhile: how, its feed still says.
        let (asked, knows, mut follower, mut told) = heard(place(), vec![Value::Null, subscribed("replay", 7, json!({}))]).await;
        assert_eq!((asked, knows), (vec![again.clone(), ("feed/subscribe".to_owned(), json!({ "feedId": "process:term_a", "resumeFrom": from }))], true));
        follower.take("process/exited", "e", 8, &json!({ "code": 3 }));
        assert_eq!(all(&mut told), [Told::News(News::Ended(End { code: Some(3), signal: None }))]);

        // The core is another one.
        let gone = json!({ "reason": "invalidParams", "code": "x", "expected": "the id of a live scoped feed" });
        assert!(!heard(place(), vec![Value::Null, gone]).await.1);
    }

    #[test]
    fn ctrl_c_takes_the_rest_of_a_paste_back() {
        let mut out = Outbox::default();
        out.put("\u{ac00}".repeat(PASTED).into_bytes());
        assert!(out.pieces.len() > 2 && out.pieces.iter().all(|piece| piece.len() <= PASTED && std::str::from_utf8(piece).is_ok()));
        out.put(b"ls\r".to_vec());
        assert_eq!(out.pieces.back().map(Vec::as_slice), Some(&b"ls\r"[..]));
        out.put(vec![3]);
        assert_eq!(out.pieces, [vec![3]]);
    }

    #[test]
    fn a_program_hears_the_end_of_a_paste_that_was_taken_back() {
        let rest = |out: &mut Outbox| std::iter::from_fn(|| out.next()).collect::<Vec<_>>();
        let paste = |length: usize| paste::bytes(&"x".repeat(length), Mode::BRACKETED_PASTE);
        for interrupt in INTERRUPTS {
            let mut out = Outbox::default();
            out.put(paste(5 * PASTED));
            assert!(out.next().unwrap().starts_with(paste::BEGINS));
            out.put(interrupt.to_vec());
            assert_eq!(rest(&mut out), [paste::ENDS, interrupt]);
            // One that has not begun, or is over, needs no end.
            out.put(paste(5 * PASTED));
            out.put(interrupt.to_vec());
            assert_eq!(rest(&mut out), [interrupt]);
        }
        for length in 2 * PASTED - 14..2 * PASTED + 2 {
            let mut out = Outbox::default();
            out.put(paste(length));
            let pieces = rest(&mut out);
            assert!(pieces.last().unwrap().ends_with(paste::ENDS) && pieces.iter().all(|piece| piece.len() <= PASTED), "{length}");
            assert_eq!(pieces.concat(), paste(length));
            out.put(vec![3]);
            assert_eq!(rest(&mut out), [vec![3]]);
        }
    }

    #[test]
    fn the_core_is_held_back_over_much_and_goes_on_below_little() {
        let flow = Flow::default();
        flow.came(MUCH);
        assert!(!*flow.held.borrow());
        flow.came(1);
        assert!(*flow.held.borrow());
        flow.went(MUCH + 1 - LITTLE);
        assert!(*flow.held.borrow(), "there is still enough to do");
        flow.went(1);
        assert!(!*flow.held.borrow());
    }
}
