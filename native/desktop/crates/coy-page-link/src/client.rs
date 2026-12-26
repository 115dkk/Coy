//! The desktop's end of a link. Nothing here makes its caller wait: the connecting, reading and writing is done by threads, and what the
//! engine says is a stream any executor can poll.
use std::net::{SocketAddr, TcpStream};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll};
use std::thread;
use std::time::Duration;

use futures_channel::mpsc::{Receiver, Sender, channel};
use futures_core::Stream;

use crate::address::is_loopback;
use crate::link::{self, End, Lines, Queue, SendError, lock};
use crate::message::{ToDesktop, ToEngine};

const CONNECT: Duration = Duration::from_secs(5);
/// How many messages may wait for a window that stands still. Past it the engine is made to wait.
const UNREAD: usize = 256;

/// Says things to the engine. Dropping it closes the connection after what was said last.
pub struct PageClient {
    queue: Arc<Queue>,
    /// How many events went into the frame channel.
    sent: Mutex<u64>,
}

/// What the engine says, until the link ends.
pub struct Incoming {
    messages: Receiver<ToDesktop>,
    end: Arc<OnceLock<End>>,
}

impl PageClient {
    /// Connects to the address and says the token, both as the core's answer to `browser/surface/attach` has them. What is said before the
    /// connection stands goes out once it does. A failure ends the stream, and [`Incoming::end`] names it.
    pub fn connect(address: &str, token: &str) -> (Self, Incoming) {
        let queue = Arc::new(Queue::default());
        let (mut tell, messages) = channel(UNREAD);
        let end = Arc::new(OnceLock::new());
        let client = Self { queue: queue.clone(), sent: Mutex::default() };
        let incoming = Incoming { messages, end: end.clone() };
        // An address elsewhere would get the token.
        let address = address.parse::<SocketAddr>().ok().filter(is_loopback);
        // First in the queue, so nothing can be said before it.
        let _ = queue.say(&ToEngine::Hello { token: token.into() });
        let of_thread = (queue.clone(), end.clone());
        let spawned = thread::Builder::new().name("page-link-read".into()).spawn(move || {
            let (queue, end) = of_thread;
            let ended = address.map_or(End::NotLet, |address| talk(address, &queue, &mut tell));
            queue.close();
            // The stream ends when `tell` goes, and by then it can say why.
            let _ = end.set(ended);
        });
        if let Err(error) = spawned {
            let _ = end.set(End::Io(error.to_string()));
            queue.close();
        }
        (client, incoming)
    }

    /// Never waits. An error says that the link has ended or that the message is too long to be one (a paste of over a megabyte).
    pub fn send(&self, message: &ToEngine) -> Result<(), SendError> {
        self.queue.say(message)
    }

    /// Wakes the engine for `more` events that `FrameReader::send_input` has just taken. Call it for each event or once for a few, but before
    /// the next [`PageClient::send`]. It goes out only as often as it is of use.
    pub fn input_waits(&self, more: u32) -> Result<(), SendError> {
        let mut sent = lock(&self.sent);
        *sent += u64::from(more);
        self.queue.ring(&ToEngine::Input { sent: *sent })
    }
}

impl Drop for PageClient {
    fn drop(&mut self) {
        self.queue.close();
    }
}

impl Incoming {
    /// Why the link has ended, once the stream has.
    pub fn end(&self) -> Option<&End> {
        self.end.get()
    }
}

impl Stream for Incoming {
    type Item = ToDesktop;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<ToDesktop>> {
        Pin::new(&mut self.messages).poll_next(cx)
    }
}

fn talk(address: SocketAddr, queue: &Arc<Queue>, tell: &mut Sender<ToDesktop>) -> End {
    let plain = std::env::var_os("COY_HUNT_PLAIN").is_some();
    let Ok(stream) = (if plain { TcpStream::connect(address) } else { TcpStream::connect_timeout(&address, CONNECT) }) else {
        return End::NotLet;
    };
    if let Err(error) = link::ready(&stream).and_then(|()| link::write_out("page-link-write", stream.try_clone()?, queue.clone())) {
        return End::Io(error.to_string());
    }
    let mut let_in = false;
    let end = link::read_in(&mut Lines::new(stream), queue, |message| {
        let_in = true;
        message == ToDesktop::Unknown || pass_on(tell, message)
    });
    // An engine that does not know the token closes without a word.
    if !let_in && end == End::Closed { End::NotLet } else { end }
}

/// Waits while the window does not read. Answers false when nobody will.
fn pass_on(tell: &mut Sender<ToDesktop>, mut message: ToDesktop) -> bool {
    loop {
        match tell.try_send(message) {
            Ok(()) => return true,
            Err(error) if error.is_disconnected() => return false,
            Err(error) => {
                message = error.into_inner();
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}
