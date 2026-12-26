//! The engine's end of a link.
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use subtle::ConstantTimeEq;

use crate::link::{self, End, Lines, Queue, SendError, lock};
use crate::message::{ToDesktop, ToEngine};

/// How long a connection may take to say the token.
const HELLO: Duration = Duration::from_secs(5);
/// Enough for the hello and nothing else: whoever has not said it yet gets no memory of this program.
const LONGEST_HELLO: usize = 1024;
/// How many connections may owe their hello at a time.
const STRANGERS: usize = 8;

/// What the engine hears of a link. The first is `Attached`, the last `Ended`; neither comes twice.
#[derive(Debug)]
pub enum Heard {
    /// The desktop is there, and [`PageServer::send`] reaches it.
    Attached,
    Said(ToEngine),
    Ended(End),
}

/// Waits on the loopback interface for the one connection that knows the token, then speaks with it. Dropping it closes the connection after
/// what was said last.
pub struct PageServer {
    address: SocketAddr,
    token: String,
    shared: Arc<Shared>,
}

type Hear = Box<dyn FnMut(Heard) + Send>;

struct Shared {
    address: SocketAddr,
    /// Whoever takes it is the one connection.
    hear: Mutex<Option<Hear>>,
    queue: Arc<Queue>,
    done: AtomicBool,
    attached: AtomicBool,
    strangers: AtomicUsize,
}

impl PageServer {
    /// `hear` is called on a thread of the link. While it waits, nothing more is read, and the desktop's own queue fills.
    pub fn start(hear: impl FnMut(Heard) + Send + 'static) -> io::Result<Self> {
        Self::start_within(HELLO, hear)
    }

    fn start_within(hello: Duration, hear: impl FnMut(Heard) + Send + 'static) -> io::Result<Self> {
        let token = token()?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            address,
            hear: Mutex::new(Some(Box::new(hear))),
            queue: Arc::default(),
            done: AtomicBool::new(false),
            attached: AtomicBool::new(false),
            strangers: AtomicUsize::new(0),
        });
        let (of_thread, expected) = (shared.clone(), token.clone());
        thread::Builder::new().name("page-door".into()).spawn(move || of_thread.listen(&listener, &expected, hello))?;
        Ok(Self { address, token, shared })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Good for one connection.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Never waits. Before a desktop is there and after it has gone, there is nobody to say it to.
    pub fn send(&self, message: &ToDesktop) -> Result<(), SendError> {
        if !self.shared.attached.load(Ordering::Acquire) {
            return Err(SendError::Ended);
        }
        self.shared.queue.say(message)
    }
}

impl Drop for PageServer {
    fn drop(&mut self) {
        // Nobody can become the one connection any more.
        lock(&self.shared.hear).take();
        self.shared.queue.close();
        self.shared.stop_listening();
    }
}

impl Shared {
    fn listen(self: &Arc<Self>, listener: &TcpListener, token: &str, hello: Duration) {
        loop {
            let accepted = listener.accept();
            if self.done.load(Ordering::Acquire) {
                return;
            }
            let Ok((stream, _)) = accepted else {
                // Out of handles: they come back, and until then this must not spin.
                thread::sleep(Duration::from_millis(100));
                continue;
            };
            if self.strangers.fetch_add(1, Ordering::AcqRel) >= STRANGERS {
                self.strangers.fetch_sub(1, Ordering::AcqRel);
                continue;
            }
            let (shared, token) = (self.clone(), token.to_owned());
            let spawned = thread::Builder::new().name("page-link-read".into()).spawn(move || shared.greet(stream, &token, Instant::now() + hello));
            if spawned.is_err() {
                self.strangers.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }

    /// Hears a connection out until it has said the token, and then for as long as it stands.
    fn greet(&self, stream: TcpStream, token: &str, deadline: Instant) {
        let mut lines = Lines::new(stream);
        let known = lines
            .next(LONGEST_HELLO, Some(deadline))
            .is_ok_and(|line| matches!(serde_json::from_slice(&line), Ok(ToEngine::Hello { token: said }) if said.as_bytes().ct_eq(token.as_bytes()).into()));
        self.strangers.fetch_sub(1, Ordering::AcqRel);
        if !known {
            return;
        }
        let Some(mut hear) = lock(&self.hear).take() else {
            return;
        };
        self.stop_listening();
        let writing = link::ready(&lines.stream).and_then(|()| link::write_out("page-link-write", lines.stream.try_clone()?, self.queue.clone()));
        if let Err(error) = writing {
            return hear(Heard::Ended(End::Io(error.to_string())));
        }
        link::note(format_args!("{:?} from {:?} is let in", lines.stream.local_addr(), lines.stream.peer_addr()));
        self.attached.store(true, Ordering::Release);
        hear(Heard::Attached);
        let end = link::read_in(&mut lines, &self.queue, |message| {
            link::note(format_args!("reads {message:?}"));
            if !matches!(message, ToEngine::Unknown | ToEngine::Hello { .. }) {
                hear(Heard::Said(message));
            }
            true
        });
        link::note(format_args!("tells that it has ended"));
        hear(Heard::Ended(end));
        link::note(format_args!("has told"));
    }

    /// Gives the port back. Nothing but a connection wakes a thread that waits for one, so this makes it.
    fn stop_listening(&self) {
        if !self.done.swap(true, Ordering::AcqRel) {
            let _ = TcpStream::connect_timeout(&self.address, Duration::from_secs(1));
        }
    }
}

fn token() -> io::Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::mpsc::{self, Receiver};

    const SOON: Duration = Duration::from_secs(5);

    fn server(hello: Duration) -> (PageServer, Receiver<Heard>) {
        let (tell, heard) = mpsc::channel();
        (PageServer::start_within(hello, move |what| drop(tell.send(what))).unwrap(), heard)
    }

    fn say(server: &PageServer, line: &str) -> TcpStream {
        let mut stream = TcpStream::connect(server.address()).unwrap();
        stream.set_read_timeout(Some(SOON)).unwrap();
        stream.write_all(line.as_bytes()).unwrap();
        stream
    }

    fn hello(token: &str) -> String {
        format!("{{\"type\":\"hello\",\"token\":\"{token}\"}}\n")
    }

    /// Whether the other end has closed, be it with a FIN or a reset.
    fn closed(stream: &mut TcpStream) -> bool {
        match stream.read(&mut [0; 64]) {
            Ok(count) => count == 0,
            Err(error) => !matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut),
        }
    }

    #[test]
    fn only_the_one_who_knows_the_token_gets_in_and_only_once() {
        let (server, heard) = server(SOON);
        assert_eq!(server.token().len(), 64);
        assert!(server.address().ip().is_loopback());
        assert_eq!(server.send(&ToDesktop::CaretGone), Err(SendError::Ended));
        let near_miss = format!("{}0", &server.token()[..63]);
        let other = if near_miss == server.token() { format!("{}1", &server.token()[..63]) } else { near_miss };
        for wrong in [hello(&other), hello(""), "{\"type\":\"back\"}\n".into(), "GET / HTTP/1.1\r\n\r\n".into(), format!("{}\n", "x".repeat(2000))] {
            assert!(closed(&mut say(&server, &wrong)), "{wrong}");
        }
        let _in = say(&server, &hello(server.token()));
        assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Attached)));
        server.send(&ToDesktop::CaretGone).unwrap();
        // The port is given back, so a second one does not even get a connection, or loses it at once.
        let again = TcpStream::connect(server.address()).and_then(|mut stream| {
            stream.set_read_timeout(Some(SOON))?;
            stream.write_all(hello(server.token()).as_bytes())?;
            Ok(closed(&mut stream))
        });
        assert!(again.unwrap_or(true));
        assert!(heard.try_recv().is_err());
    }

    #[test]
    fn a_connection_that_keeps_silent_is_closed_and_holds_nobody_up() {
        let (server, heard) = server(Duration::from_millis(300));
        let mut silent = TcpStream::connect(server.address()).unwrap();
        silent.set_read_timeout(Some(SOON)).unwrap();
        let _in = say(&server, &hello(server.token()));
        assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Attached)));
        assert!(closed(&mut silent));
    }

    #[test]
    fn the_desktops_last_word_arrives_though_the_engine_is_still_speaking() {
        for _ in 0..40 {
            let (server, heard) = server(SOON);
            let (desktop, incoming) = crate::PageClient::connect(&server.address().to_string(), server.token());
            assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Attached)));
            let speaking = thread::spawn(move || while server.send(&ToDesktop::CaretGone).is_ok() {});
            thread::sleep(Duration::from_millis(3));
            desktop.send(&ToEngine::Close).unwrap();
            drop((incoming, desktop));
            assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Said(ToEngine::Close))));
            assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Ended(End::Closed))));
            speaking.join().unwrap();
        }
    }

    #[test]
    fn dropping_a_server_ends_its_threads_with_and_without_a_desktop() {
        let (alone, heard) = server(SOON);
        let address = alone.address();
        drop(alone);
        // The threads own what tells: once it is gone, so are they.
        assert!(matches!(heard.recv_timeout(SOON), Err(mpsc::RecvTimeoutError::Disconnected)));
        let deadline = Instant::now() + SOON;
        while TcpStream::connect(address).is_ok() {
            assert!(Instant::now() < deadline, "the port is still open");
            thread::sleep(Duration::from_millis(5));
        }

        let (server, heard) = server(SOON);
        let mut desktop = say(&server, &hello(server.token()));
        assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Attached)));
        server.send(&ToDesktop::CaretGone).unwrap();
        drop(server);
        // The last word still arrives.
        let mut said = String::new();
        desktop.read_to_string(&mut said).unwrap();
        assert_eq!(said, "{\"type\":\"caretGone\"}\n");
        // The link ends when both have closed it: on Windows nothing else wakes the thread that reads.
        drop(desktop);
        assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Ended(End::Closed))));
        assert!(matches!(heard.recv_timeout(SOON), Err(mpsc::RecvTimeoutError::Disconnected)));
    }
}
