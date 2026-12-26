//! What both ends of a link are made of: a queue that a thread writes out, and lines read back.
use std::collections::VecDeque;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The longest line either end takes, without its end.
pub const LONGEST_LINE: usize = 1024 * 1024;

/// What may wait to be written. Past it the other end has stopped reading.
const LONGEST_QUEUE: usize = 8 * LONGEST_LINE;
/// How long the other end may leave a line unread, and how long it may take to close its half after this one.
const WRITE: Duration = Duration::from_secs(10);

/// Why a link ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// The other end closed it, or this one did.
    Closed,
    /// It said something that is no message, or a line over [`LONGEST_LINE`].
    NoMessage,
    /// The address is not of this computer, nobody listens there, or the token was not taken.
    NotLet,
    Io(String),
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("the link was closed"),
            Self::NoMessage => f.write_str("the other end sent something that is no message"),
            Self::NotLet => f.write_str("there is no page to connect to"),
            Self::Io(error) => f.write_str(error),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    /// Over [`LONGEST_LINE`]. Nothing was sent, and the link stands.
    TooLong,
    /// There is no link, or it has ended.
    Ended,
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooLong => "the message is too long",
            Self::Ended => "the link has ended",
        })
    }
}

impl std::error::Error for End {}
impl std::error::Error for SendError {}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Waiting {
    lines: VecDeque<Vec<u8>>,
    bytes: usize,
    /// The last line is a bell.
    bell: bool,
    closed: bool,
    /// Nothing is read any more either.
    over: bool,
}

/// The lines that wait to be written. Whoever puts one in never waits.
#[derive(Default)]
pub(crate) struct Queue {
    waiting: Mutex<Waiting>,
    more: Condvar,
}

impl Queue {
    pub fn say(&self, message: &impl Serialize) -> Result<(), SendError> {
        self.put(message, false)
    }

    /// A message of which the last is enough: one that still waits at the end of the queue is replaced. With another message behind it, it is
    /// not, because the other end goes by their order.
    pub fn ring(&self, message: &impl Serialize) -> Result<(), SendError> {
        self.put(message, true)
    }

    fn put(&self, message: &impl Serialize, bell: bool) -> Result<(), SendError> {
        // The messages have no map with keys that are no text, the one thing JSON cannot say.
        let mut line = serde_json::to_vec(message).map_err(|_| SendError::TooLong)?;
        if line.len() > LONGEST_LINE {
            return Err(SendError::TooLong);
        }
        line.push(b'\n');
        let mut waiting = lock(&self.waiting);
        if bell
            && waiting.bell
            && !waiting.closed
            && let Some(last) = waiting.lines.pop_back()
        {
            waiting.bytes -= last.len();
        }
        if waiting.bytes + line.len() > LONGEST_QUEUE {
            waiting.closed = true;
            waiting.lines.clear();
        }
        if waiting.closed {
            self.more.notify_all();
            return Err(SendError::Ended);
        }
        waiting.bytes += line.len();
        waiting.bell = bell;
        waiting.lines.push_back(line);
        self.more.notify_all();
        Ok(())
    }

    /// Takes no more. What waits is still written.
    pub fn close(&self) {
        lock(&self.waiting).closed = true;
        self.more.notify_all();
    }

    /// Takes no more, and nobody is there for what waits.
    fn abandon(&self) {
        let mut waiting = lock(&self.waiting);
        waiting.closed = true;
        waiting.lines.clear();
        self.more.notify_all();
    }

    /// The reading has ended. Answers whether this end had closed the link before.
    fn finish(&self) -> bool {
        let mut waiting = lock(&self.waiting);
        waiting.lines.clear();
        waiting.over = true;
        self.more.notify_all();
        std::mem::replace(&mut waiting.closed, true)
    }

    /// Waits until the reading has ended, for as long as the other end may take.
    fn finished(&self) {
        let _ = self.more.wait_timeout_while(lock(&self.waiting), WRITE, |waiting| !waiting.over);
    }

    fn next(&self) -> Option<Vec<u8>> {
        let mut waiting = lock(&self.waiting);
        loop {
            if let Some(line) = waiting.lines.pop_front() {
                waiting.bytes -= line.len();
                // Before it is written: what is put into the frame channel from now on rings again.
                waiting.bell &= !waiting.lines.is_empty();
                return Some(line);
            }
            if waiting.closed {
                waiting.bytes = 0;
                return None;
            }
            waiting = self.more.wait(waiting).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// For the hunt alone.
pub fn note(what: std::fmt::Arguments<'_>) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |at| at.as_millis() % 1_000_000);
    eprintln!("{now:>6} {:?} {what}", thread::current().name().unwrap_or("-"));
}

/// Makes the stream one of a link. Every message is short and somebody waits for it, so none is held back to fill a packet.
pub(crate) fn ready(stream: &TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(WRITE))
}

/// Writes the queue out on a thread of its own, which closes this half of the connection when the queue ends.
pub(crate) fn write_out(name: &str, stream: TcpStream, queue: Arc<Queue>) -> io::Result<()> {
    thread::Builder::new().name(name.into()).spawn(move || {
        let mut written = true;
        while written && let Some(line) = queue.next() {
            let wrote = (&stream).write_all(&line);
            if let Err(error) = &wrote {
                note(format_args!("{:?} write failed: {error}", stream.local_addr()));
            }
            written = wrote.is_ok();
        }
        queue.abandon();
        // The other half waits for the other end. Windows cuts a connection that nobody reads when more arrives, and what was written last
        // is lost with it. Nor does closing wake a thread there that reads.
        let half = stream.shutdown(Shutdown::Write);
        note(format_args!("{:?} the writing ends, written {written}, half {half:?}", stream.local_addr()));
        if half.is_err() {
            for wait in [1, 10, 100, 1000] {
                thread::sleep(std::time::Duration::from_millis(wait));
                let (peer, again) = (stream.peer_addr(), stream.shutdown(Shutdown::Write));
                note(format_args!("AGAIN after {wait}: peer {peer:?}, half {again:?}"));
                if again.is_ok() {
                    break;
                }
            }
        }
        if written && half.is_ok() {
            queue.finished();
        }
        let both = stream.shutdown(Shutdown::Both);
        note(format_args!("{:?} closed by the writer {both:?}", stream.local_addr()));
    })?;
    Ok(())
}

/// Reads messages until the link ends, then ends the writing too. Once `hear` has answered false, the link is closed and what still comes is
/// read for nobody.
pub(crate) fn read_in<M: DeserializeOwned>(lines: &mut Lines, queue: &Queue, mut hear: impl FnMut(M) -> bool) -> End {
    let mut heard = true;
    let end = loop {
        let line = match lines.next(LONGEST_LINE, None) {
            Ok(line) => line,
            Err(end) => break end,
        };
        if !heard {
            continue;
        }
        match serde_json::from_slice(&line) {
            Ok(message) => {
                heard = hear(message);
                if !heard {
                    queue.close();
                }
            }
            Err(_) => break End::NoMessage,
        }
    };
    note(format_args!("{:?} the reading ends: {end:?}", lines.stream.local_addr()));
    let closed_here = queue.finish();
    let _ = lines.stream.shutdown(Shutdown::Both);
    // Each system has errors of its own for a connection that this end has closed.
    if closed_here && matches!(end, End::Io(_)) { End::Closed } else { end }
}

/// The lines of a connection.
pub(crate) struct Lines {
    pub stream: TcpStream,
    read: Vec<u8>,
    /// How much of `read` holds no end of a line.
    searched: usize,
}

impl Lines {
    pub fn new(stream: TcpStream) -> Self {
        Self { stream, read: Vec::new(), searched: 0 }
    }

    /// The next line without its end. The deadline is for the whole line: one that comes a letter at a time is late as well.
    pub fn next(&mut self, longest: usize, deadline: Option<Instant>) -> Result<Vec<u8>, End> {
        loop {
            if let Some(at) = self.read[self.searched..].iter().position(|&b| b == b'\n') {
                let rest = self.read.split_off(self.searched + at + 1);
                let mut line = std::mem::replace(&mut self.read, rest);
                self.searched = 0;
                line.pop();
                return if line.len() > longest { Err(End::NoMessage) } else { Ok(line) };
            }
            self.searched = self.read.len();
            if self.searched > longest {
                return Err(End::NoMessage);
            }
            let left = deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            if left == Some(Duration::ZERO) {
                return Err(End::NotLet);
            }
            let mut part = [0; 16 * 1024];
            match self.stream.set_read_timeout(left).and_then(|()| self.stream.read(&mut part)) {
                Ok(0) => return Err(End::Closed),
                Ok(count) => self.read.extend_from_slice(&part[..count]),
                Err(error) if matches!(error.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
                // What a killed program leaves behind on Windows.
                Err(error) if matches!(error.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted) => return Err(End::Closed),
                Err(error) => return Err(End::Io(error.to_string())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener};

    fn pair() -> (TcpStream, Lines) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        (near, Lines::new(listener.accept().unwrap().0))
    }

    #[test]
    fn lines_are_cut_where_they_end_however_they_arrive() {
        let (mut near, mut lines) = pair();
        near.write_all("a\n\n한".as_bytes()).unwrap();
        assert_eq!(lines.next(8, None).unwrap(), b"a");
        assert_eq!(lines.next(8, None).unwrap(), b"");
        let rest = thread::spawn(move || {
            for byte in "글\n12345678\n123456789\n".bytes() {
                near.write_all(&[byte]).unwrap();
            }
        });
        assert_eq!(lines.next(8, None).unwrap(), "한글".as_bytes());
        assert_eq!(lines.next(8, None).unwrap(), b"12345678");
        assert_eq!(lines.next(8, None), Err(End::NoMessage));
        rest.join().unwrap();
    }

    #[test]
    fn a_line_that_never_ends_is_given_up_at_its_longest() {
        let (mut near, mut lines) = pair();
        near.write_all(&[b'x'; 40]).unwrap();
        assert_eq!(lines.next(32, None), Err(End::NoMessage));
    }

    #[test]
    fn a_line_that_drips_is_late_as_a_whole() {
        let (mut near, mut lines) = pair();
        let start = Instant::now();
        let drip = thread::spawn(move || {
            while near.write_all(b"x").is_ok() && start.elapsed() < Duration::from_secs(5) {
                thread::sleep(Duration::from_millis(20));
            }
        });
        assert_eq!(lines.next(10_000, Some(start + Duration::from_millis(200))), Err(End::NotLet));
        assert!(start.elapsed() < Duration::from_secs(4));
        drop(lines);
        drip.join().unwrap();
    }

    #[test]
    fn a_bell_that_waits_is_replaced_and_keeps_its_place() {
        let queue = Queue::default();
        for count in 1..=3 {
            queue.ring(&count).unwrap();
        }
        queue.say(&"word").unwrap();
        // What it rings for came after the word.
        queue.ring(&4).unwrap();
        for expected in ["3\n", "\"word\"\n", "4\n"] {
            assert_eq!(queue.next().unwrap(), expected.as_bytes());
        }
        queue.ring(&5).unwrap();
        queue.close();
        assert_eq!(queue.ring(&6), Err(SendError::Ended));
        assert_eq!(queue.next().unwrap(), b"5\n");
        assert_eq!(queue.next(), None);
    }

    #[test]
    fn a_queue_nobody_empties_ends_instead_of_growing() {
        let queue = Queue::default();
        let long = "x".repeat(LONGEST_LINE - 2);
        assert_eq!(queue.say(&format!("{long}x")), Err(SendError::TooLong));
        for _ in 0..7 {
            queue.say(&long).unwrap();
        }
        assert_eq!(queue.say(&long), Err(SendError::Ended));
        assert_eq!(queue.next(), None);
    }
}
