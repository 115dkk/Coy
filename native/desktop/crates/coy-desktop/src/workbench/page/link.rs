//! What stands between a page's tab and the engine: whoever has the core give us a page and keep it, and a thread with the page's two channels.
//!
//! **Why a page is kept.** The core counts a page as one of the connection that asked for it, and ends an engine that no connection has a page of.
//! So when the connection was lost and is back, the page is asked for once more by its name ([`Stay`]).
//!
//! **Why a thread.** The frames lie in memory that both programs share (`coy-frame-channel`), and nothing tells that there is a new one, so
//! somebody has to look. The thread looks often while something moves, now and then while the page rests, and not at all while nobody sees
//! it. It copies a frame once, and only when the window has shown the one before.
//!
//! **Everything that goes to the engine goes through it, in one row.** Keys lie in the shared memory and a paste goes over the connection:
//! two ways at once, and the paste would overtake the key before it.
#![allow(clippy::disallowed_methods, reason = "what waits here is a thread of its own")]

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use coy_frame_channel::{Frame, FrameReader, InputEvent};
use coy_page_link::{Incoming, PageClient, SendError, ToEngine};
use gpui_kit::{Hsla, RenderImage, Rgba, SharedString};
use mixdog_app_protocol::v1::{CapabilityState, ENGINE_NOT_INSTALLED, GECKO_NOT_INSTALLED};
pub use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceAttachParams as Wanted;
pub use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceAttachResult as Way;
use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceCloseParams;
pub use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceEngine as Engine;
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ClientEvent, ConnectionStatus, ErrorData, ProtocolClient, ProtocolClientExt};
use serde_json::Value;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;

use super::bars::Shade;
use crate::connection::Core;

const ATTACH: &str = "browser/surface/attach";
const CLOSE: &str = "browser/surface/close";

/// How often the thread looks for a frame while the page moves or was just touched.
const SOON: Duration = Duration::from_millis(4);
/// How often while it rests.
const REST: Duration = Duration::from_millis(33);
/// How long after the last sign of life it still looks often. A caret that blinks is no reason to.
const LIVELY: Duration = Duration::from_millis(120);

/// Why the core gives no page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoPage {
    NotConnected,
    /// This Coy came without an engine.
    NotInstalled,
    /// The Gecko engine is to show it, and is not on this computer.
    WithoutGecko,
    /// The engine runs and said nothing for a while. The core has given it up, and starts another for the next who asks.
    NoAnswer,
    /// In the words of the core or of the engine, which are English and for the log and a tooltip.
    Failed(SharedString),
}

/// Whether the core can give pages. One that knows nothing of them does not say so, and has none.
pub fn is_offered(core: &Core) -> bool {
    core.client.server().capabilities.browser_engine == CapabilityState::Available
}

/// What becomes of a page at the core.
#[derive(Debug)]
pub enum Told {
    /// There is no connection. The page is asked for as soon as there is one.
    Waits,
    /// The core is asked. A page that has a link gets another one, and the engine drops the one before.
    Asks,
    /// The core starts the engine for it if none runs, which can take some seconds.
    Given(Way),
    /// There is no page, and it is not asked for again.
    Refused(NoPage),
}

/// A page that is this desktop's for the core. It is until the receiver that came with it is dropped, and then the core hears that it is gone.
pub struct Stay {
    address: watch::Sender<String>,
}

impl Stay {
    /// Asks for a page, or for the way back to one, and again each time that the connection was lost and is back.
    pub fn begin(core: &Core, wanted: Wanted) -> (Stay, UnboundedReceiver<Told>) {
        let (address, at) = watch::channel(wanted.url.clone());
        let (tell, told) = unbounded_channel();
        drop(core.spawn(keep(core.client.clone(), wanted, at, tell)));
        (Stay { address }, told)
    }

    /// Where the page is by now. An engine that does not know the page any more opens another one there.
    pub fn is_at(&self, address: &str) {
        self.address.send_if_modified(|at| {
            let moved = at != address;
            if moved {
                address.clone_into(at);
            }
            moved
        });
    }
}

async fn keep(client: Arc<Client>, mut wanted: Wanted, address: watch::Receiver<String>, tell: UnboundedSender<Told>) {
    // Whether the core counts the page as one of the connection that there is now.
    let mut held = false;
    // Before the first look at the connection, so that none is missed.
    let mut events = client.events();
    let mut waits = !is_ready(&client);
    loop {
        if waits && (tell.send(Told::Waits).is_err() || !is_back(&client, &mut events, &tell).await) {
            break;
        }
        address.borrow().clone_into(&mut wanted.url);
        if tell.send(Told::Asks).is_err() {
            return;
        }
        match client.call_typed(ATTACH, &wanted, CallOptions::default()).await.map_err(|error| refused(&error)) {
            Ok(way) => {
                let way: Way = way;
                wanted.page_id = Some(way.page_id.clone());
                // Nobody may want it any more. An attach is never taken back, or its answer would leave a page that no one lets go of.
                let _ = tell.send(Told::Given(way));
                (waits, held) = (false, true);
                if !is_back(&client, &mut events, &tell).await {
                    break;
                }
            }
            // It broke while the core was asked.
            Err(NoPage::NotConnected) => (waits, held) = (true, false),
            Err(why) => return drop(tell.send(Told::Refused(why))),
        }
    }
    let _ = tell.send(Told::Refused(NoPage::NotConnected));
    // With a connection go its pages, so only one that stands has to hear of it.
    if let Some(page_id) = wanted.page_id.filter(|_| held && is_ready(&client)) {
        let gone: Result<Value, _> = client.call_typed(CLOSE, &BrowserSurfaceCloseParams { page_id }, CallOptions::default()).await;
        if let Err(error) = gone {
            log::debug!("{CLOSE}: {error}");
        }
    }
}

fn is_ready(client: &Client) -> bool {
    matches!(client.status(), ConnectionStatus::Ready { .. })
}

/// Waits until the connection was made anew. `false` when nobody wants the page any more, and when there will be no connection.
async fn is_back(client: &Client, events: &mut broadcast::Receiver<ClientEvent>, tell: &UnboundedSender<Told>) -> bool {
    loop {
        let event = tokio::select! {
            event = events.recv() => event,
            () = tell.closed() => return false,
        };
        match event {
            Ok(ClientEvent::Status(ConnectionStatus::Ready { .. })) => return true,
            Ok(ClientEvent::Status(ConnectionStatus::Closed { .. })) | Err(RecvError::Closed) => return false,
            // A new connection may be among what was missed. To ask once too often does no harm.
            Err(RecvError::Lagged(_)) if is_ready(client) => return true,
            _ => {}
        }
    }
}

fn refused(error: &ClientError) -> NoPage {
    let words = match (error, error.error_data()) {
        (ClientError::ConnectionLost | ClientError::ClientClosed | ClientError::Connector(_), _) => return NoPage::NotConnected,
        (_, Some(ErrorData::CapabilityUnavailable { detail, .. })) if detail == ENGINE_NOT_INSTALLED => return NoPage::NotInstalled,
        (_, Some(ErrorData::CapabilityUnavailable { detail, .. })) if detail == GECKO_NOT_INSTALLED => return NoPage::WithoutGecko,
        (_, Some(ErrorData::CapabilityUnavailable { detail, .. })) => Some(detail),
        (_, Some(ErrorData::DomainError { code: Some(code), .. })) if code == "timedOut" => return NoPage::NoAnswer,
        // The engine's last words, or else the name of the trouble.
        (_, Some(ErrorData::DomainError { code, message, .. })) => message.filter(|message| !message.trim().is_empty()).or(code),
        _ => None,
    };
    NoPage::Failed(words.map_or_else(|| error.to_string(), |words| words.trim().to_owned()).into())
}

/// A frame of the page, ready to be painted.
pub struct Picture {
    pub image: Arc<RenderImage>,
    /// In pixels of the screen.
    pub width: u32,
    pub height: u32,
    /// The colour of its last corner, for the room beside it until there is a frame of the new size.
    pub edge: Hsla,
    pub shade: Shade,
}

/// What the thread does next.
pub enum Order {
    /// Opens the frames by their name.
    Frames(String),
    Put(InputEvent),
    Say(ToEngine),
    /// Whether anybody sees the page.
    Shown(bool),
}

/// What the thread has to say.
pub enum News {
    /// There is a new picture, for [`Pipe::picture`].
    Picture,
    /// The frames cannot be read, so the page cannot be seen.
    NoFrames(String),
    /// A paste was longer than the engine takes, and did not get there.
    TooLong,
}

type Slot = Arc<Mutex<Option<Picture>>>;

/// The window's end of the thread. The thread ends with it, after it has said what was said last.
pub struct Pipe {
    orders: Sender<Order>,
    slot: Slot,
}

impl Pipe {
    /// Connects to the engine. It comes back at once: what goes wrong ends [`Incoming`]. The engine names the frames of the page, and the folder
    /// that they are in is known here.
    pub fn open(way: &Way, folder: PathBuf) -> std::io::Result<(Pipe, Incoming, UnboundedReceiver<News>)> {
        let (client, incoming) = PageClient::connect(&way.address, &way.token);
        let (orders, taken) = mpsc::channel();
        let (tell, news) = unbounded_channel();
        let slot = Slot::default();
        let thread = Thread { client, folder, frames: None, shown: true, lively: Instant::now(), slot: slot.clone(), tell };
        thread::Builder::new().name("page".into()).spawn(move || thread.run(&taken))?;
        Ok((Pipe { orders, slot }, incoming, news))
    }

    pub fn order(&self, order: Order) {
        // Without the thread there is no page any more, and the end of `Incoming` says so.
        let _ = self.orders.send(order);
    }

    pub fn say(&self, message: ToEngine) {
        self.order(Order::Say(message));
    }

    /// The newest frame that was not taken yet.
    pub fn picture(&self) -> Option<Picture> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

struct Thread {
    client: PageClient,
    /// Of the frames.
    folder: PathBuf,
    frames: Option<FrameReader>,
    shown: bool,
    /// When the page was last touched or last moved.
    lively: Instant,
    slot: Slot,
    tell: UnboundedSender<News>,
}

impl Thread {
    fn run(mut self, orders: &Receiver<Order>) {
        loop {
            let looks = self.shown && self.frames.is_some();
            let first = match looks.then(|| pause(self.lively.elapsed())) {
                Some(pause) => match orders.recv_timeout(pause) {
                    Ok(order) => Some(order),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match orders.recv() {
                    Ok(order) => Some(order),
                    Err(_) => return,
                },
            };
            let mut put = 0;
            for order in first.into_iter().chain(orders.try_iter()) {
                self.lively = Instant::now();
                self.follow(order, &mut put);
            }
            self.ring(&mut put);
            if self.shown {
                self.look();
            }
        }
    }

    fn follow(&mut self, order: Order, put: &mut u32) {
        match order {
            Order::Put(event) => {
                if let Some(frames) = &mut self.frames
                    && frames.send_input(&event).is_ok()
                {
                    *put += 1;
                }
            }
            Order::Say(message) => {
                // The engine takes as many events as it was told of, and then hears this.
                self.ring(put);
                if self.client.send(&message) == Err(SendError::TooLong) {
                    let _ = self.tell.send(News::TooLong);
                }
            }
            Order::Frames(name) => match FrameReader::open(&self.folder, &name) {
                Ok(frames) => self.frames = Some(frames),
                Err(error) => drop(self.tell.send(News::NoFrames(error.to_string()))),
            },
            Order::Shown(shown) => self.shown = shown,
        }
    }

    fn ring(&self, put: &mut u32) {
        if *put > 0 {
            // A link that has ended says so to the window.
            let _ = self.client.input_waits(std::mem::take(put));
        }
    }

    fn look(&mut self) {
        // While the window has not shown the last one, a newer one would be copied for nobody.
        let waits = |slot: &Slot| slot.lock().unwrap_or_else(PoisonError::into_inner).is_some();
        let Some(frames) = self.frames.as_mut().filter(|_| !waits(&self.slot)) else { return };
        if let Some(picture) = frames.latest().and_then(|frame| picture(&frame)) {
            self.lively = Instant::now();
            *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(picture);
            let _ = self.tell.send(News::Picture);
        }
    }
}

/// How long the thread waits before it looks again.
fn pause(rests: Duration) -> Duration {
    if rests < LIVELY { SOON } else { REST }
}

fn picture(frame: &Frame<'_>) -> Option<Picture> {
    let (width, height, stride) = (frame.width, frame.height, frame.stride as usize);
    let row = width as usize * 4;
    let bytes = if stride == row {
        frame.bgra.get(..row * height as usize)?.to_vec()
    } else if stride < row {
        return None;
    } else {
        frame.bgra.chunks(stride).take(height as usize).filter_map(|line| line.get(..row)).flatten().copied().collect()
    };
    let &[.., blue, green, red, _] = bytes.as_slice() else { return None };
    let part = |part: u8| f32::from(part) / 255.;
    let edge = Rgba { r: part(red), g: part(green), b: part(blue), a: 1. }.into();
    // GPUI takes the bytes in the engine's order, blue first, whatever the name of the buffer says.
    let shade = Shade::of(&bytes, width as usize, height as usize);
    let image = RenderImage::new([image::Frame::new(image::RgbaImage::from_raw(width, height, bytes)?)]);
    Some(Picture { image: Arc::new(image), width, height, edge, shade })
}

#[cfg(test)]
mod tests {
    use coy_frame_channel::{Damage, FrameWriter};
    use coy_page_link::{Heard, PageServer};
    use mixdog_app_server_client::mock::MockNetwork;
    use serde_json::json;

    use super::*;
    use crate::connection::tests::{answered, connected, connected_over, greeted, sent};

    const WAIT: Duration = Duration::from_secs(5);

    fn heard(engine: &Receiver<Heard>) -> ToEngine {
        loop {
            match engine.recv_timeout(WAIT) {
                Ok(Heard::Said(message)) => return message,
                Ok(Heard::Attached) => {}
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn what_is_done_reaches_the_engine_in_its_order_and_a_frame_comes_back() {
        let (tell, engine) = mpsc::channel();
        let server = PageServer::start(move |what| drop(tell.send(what))).unwrap();
        let name = format!("coy-desktop-test-{}", std::process::id());
        let mut frames = FrameWriter::create(&std::env::temp_dir(), &name, 64, 64).unwrap();
        let way = Way { page_id: "p".into(), address: server.address().to_string(), token: server.token().into() };
        let (pipe, _incoming, mut news) = Pipe::open(&way, std::env::temp_dir()).unwrap();
        pipe.order(Order::Frames(name));
        let key = |key: &str| InputEvent::KeyDown { key: key.into(), text: Some(key.into()), modifiers: 0 };
        pipe.order(Order::Put(key("a")));
        pipe.order(Order::Put(key("b")));
        pipe.say(ToEngine::Paste { text: "c".into() });
        pipe.order(Order::Put(key("d")));
        // However the thread took them together, both keys were told of before the paste, and the last one after it.
        let mut told = 0;
        let paste = loop {
            match heard(&engine) {
                ToEngine::Input { sent } => told = sent,
                other => break other,
            }
        };
        assert_eq!((told, paste), (2, ToEngine::Paste { text: "c".into() }));
        assert_eq!(heard(&engine), ToEngine::Input { sent: 3 });
        assert_eq!(frames.drain_input(), [key("a"), key("b"), key("d")]);

        let mut paint = |blue: u8| {
            frames.frame_buffer(2, 2).unwrap().copy_from_slice(&[blue, 0, 0, 255].repeat(4));
            frames.publish(Damage::default()).unwrap();
        };
        paint(255);
        assert!(matches!(news.blocking_recv(), Some(News::Picture)));
        // The window has not taken it yet, so the next one waits, and the one after that takes its place.
        paint(10);
        paint(0);
        thread::sleep(REST * 3);
        assert!(news.try_recv().is_err());
        let picture = pipe.picture().unwrap();
        assert_eq!((picture.width, picture.height, picture.edge), (2, 2, Rgba { r: 0., g: 0., b: 1., a: 1. }.into()));
        assert_eq!(picture.image.as_bytes(0), Some([255, 0, 0, 255].repeat(4).as_slice()));
        assert!(matches!(news.blocking_recv(), Some(News::Picture)));
        assert_eq!(pipe.picture().unwrap().image.as_bytes(0), Some([0, 0, 0, 255].repeat(4).as_slice()));

        pipe.say(ToEngine::Close);
        drop(pipe);
        assert_eq!(heard(&engine), ToEngine::Close);
    }

    #[test]
    fn a_page_that_rests_is_looked_at_now_and_then() {
        assert_eq!((pause(Duration::ZERO), pause(Duration::from_millis(100))), (SOON, SOON));
        // A caret that blinks every half second.
        assert_eq!(pause(Duration::from_millis(200)), REST);
    }

    async fn told(news: &mut UnboundedReceiver<Told>) -> Told {
        tokio::time::timeout(WAIT, news.recv()).await.expect("news of the page").unwrap()
    }

    /// Without this the engine ends twenty seconds after the connection was lost, and the tab says that the page has crashed.
    #[tokio::test]
    async fn a_page_is_asked_for_again_on_each_new_connection() {
        for (engine, name) in [(Engine::Web, "web"), (Engine::Gecko, "gecko")] {
            is_asked_for_again(engine, name).await;
        }
    }

    async fn is_asked_for_again(engine: Engine, name: &str) {
        let net = Arc::new(MockNetwork::default());
        let (client, conn, _) = connected_over(net.clone()).await;
        let (address, at) = watch::channel("http://localhost:3000/".to_owned());
        let (tell, mut news) = unbounded_channel();
        let wanted = Wanted { url: address.borrow().clone(), engine, page_id: None };
        tokio::spawn(keep(client, wanted, at, tell));
        let way = |page: &str| json!({ "pageId": page, "address": "127.0.0.1:4000", "token": "t" });
        let asked = |page: Option<&str>, url: &str| {
            let mut params = json!({ "url": url, "engine": name });
            if let Some(page) = page {
                params["pageId"] = json!(page);
            }
            (ATTACH.to_owned(), params)
        };
        assert_eq!(answered(&conn, way("p1")).await, asked(None, "http://localhost:3000/"));
        assert!(matches!(told(&mut news).await, Told::Asks));
        assert!(matches!(told(&mut news).await, Told::Given(way) if way.page_id == "p1"));

        address.send_replace("http://localhost:3000/cart".into());
        conn.server_close(1006, "gone");
        let conn = net.accept().await;
        greeted(&conn).await;
        assert_eq!(answered(&conn, way("p1")).await, asked(Some("p1"), "http://localhost:3000/cart"), "the same page of the same engine");
        assert!(matches!(told(&mut news).await, Told::Asks), "the window knows of it before the engine drops the old link");
        assert!(matches!(told(&mut news).await, Told::Given(_)));

        // Lost once more, and then also while the core is asked. What the engine gives the next time is another page.
        conn.server_close(1006, "gone");
        let conn = net.accept().await;
        greeted(&conn).await;
        assert_eq!(sent(&conn).await["params"]["pageId"], "p1");
        conn.server_close(1006, "gone");
        let conn = net.accept().await;
        greeted(&conn).await;
        assert_eq!(answered(&conn, way("p2")).await, asked(Some("p1"), "http://localhost:3000/cart"));
        assert!(matches!([told(&mut news).await, told(&mut news).await, told(&mut news).await], [Told::Asks, Told::Waits, Told::Asks]));
        assert!(matches!(told(&mut news).await, Told::Given(way) if way.page_id == "p2"));
    }

    /// Asks for a page over `client` as a tab does, until the receiver goes.
    fn a_tab(client: Arc<Client>) -> UnboundedReceiver<Told> {
        let (tell, news) = unbounded_channel();
        let wanted = Wanted { url: "http://localhost/".into(), engine: Engine::Here, page_id: None };
        let (_, at) = watch::channel(wanted.url.clone());
        tokio::spawn(keep(client, wanted, at, tell));
        news
    }

    #[tokio::test]
    async fn the_core_hears_that_a_page_is_gone_and_never_before_it_has_given_it() {
        let (client, conn, _) = connected().await;
        let way = json!({ "pageId": "p1", "address": "127.0.0.1:4000", "token": "t" });
        let closed = (CLOSE.to_owned(), json!({ "pageId": "p1" }));
        let mut news = a_tab(client.clone());
        answered(&conn, way.clone()).await;
        while !matches!(told(&mut news).await, Told::Given(_)) {}
        drop(news);
        assert_eq!(answered(&conn, json!({})).await, closed);

        // The tab goes while the engine starts. The core is not told to forget the call, for the page may be there already.
        let news = a_tab(client.clone());
        let asked = sent(&conn).await;
        drop(news);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(conn.queued(), 0);
        conn.server_send(&json!({ "id": asked["id"], "result": way }));
        assert_eq!(answered(&conn, json!({})).await, closed);

        // Nothing was given, so there is nothing to let go of.
        let mut news = a_tab(client);
        let asked = sent(&conn).await;
        let data = json!({ "reason": "domainError", "domain": "browserEngine", "code": "timedOut" });
        conn.server_send(&json!({ "id": asked["id"], "error": { "code": -32600, "message": "refused", "data": data } }));
        while !matches!(told(&mut news).await, Told::Refused(NoPage::NoAnswer)) {}
        drop(news);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(conn.queued(), 0);
    }

    #[test]
    fn why_there_is_no_page_is_told_apart() {
        let rpc = |data: Value| refused(&ClientError::Rpc(serde_json::from_value(json!({ "code": -32600, "message": "refused", "data": data })).unwrap()));
        let failed = |words: &'static str| NoPage::Failed(words.into());
        assert_eq!(refused(&ClientError::ConnectionLost), NoPage::NotConnected);
        let unavailable = |detail: &str| json!({ "reason": "capabilityUnavailable", "capability": "browserEngine", "detail": detail });
        assert_eq!((rpc(unavailable("notInstalled")), rpc(unavailable("notServing"))), (NoPage::NotInstalled, failed("notServing")));
        assert_eq!(rpc(unavailable("geckoNotInstalled")), NoPage::WithoutGecko);
        let trouble = |code: &str, message: &str| json!({ "reason": "domainError", "domain": "browserEngine", "code": code, "message": message });
        assert_eq!((rpc(trouble("failedToStart", "no display")), rpc(trouble("ended", " "))), (failed("no display"), failed("ended")));
        assert_eq!(rpc(trouble("timedOut", "The browser engine did not answer in time.")), NoPage::NoAnswer);
    }
}
