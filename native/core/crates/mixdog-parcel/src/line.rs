//! One connection as frames: what is read, what is written, and the two clocks that tell a quiet line from a dead one.

use std::collections::VecDeque;
use std::io;
use std::time::Duration;

use mixdog_rt::time;
use mixdog_rt::time::Instant;
use tokio::io::AsyncRead;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWrite;
use tokio::io::AsyncWriteExt as _;
use tokio::io::ReadHalf;
use tokio::io::WriteHalf;

use crate::ended::Ended;
use crate::wire::Frame;
use crate::wire::HEADER_BYTES;
use crate::wire::Header;
use crate::wire::OFFSET_BYTES;
use crate::wire::Packed;

/// A side that has sent nothing for so long says `Alive`.
pub const ALIVE_AFTER: Duration = Duration::from_secs(15);

/// A line on which nothing came for so long is broken.
pub const SILENCE: Duration = Duration::from_secs(45);

/// How long the last word may take. After it the connection goes, heard or not.
const PARTING: Duration = Duration::from_secs(5);

/// What happened on a line.
pub(crate) enum Event {
    Heard(Frame),
    /// A frame is out, so there may be room for another.
    Sent,
}

pub(crate) struct Line<S> {
    reader: Reader<ReadHalf<S>>,
    writer: Writer<WriteHalf<S>>,
}

impl<S: AsyncRead + AsyncWrite> Line<S> {
    pub(crate) fn new(stream: S) -> Self {
        let (reader, writer) = tokio::io::split(stream);
        Self { reader: Reader::new(reader), writer: Writer::new(writer) }
    }

    /// Queues a frame; [`next`](Self::next) writes it.
    pub(crate) fn say(&mut self, frame: Frame) {
        self.writer.push(frame);
    }

    /// The bytes of the file that are queued.
    pub(crate) fn unsent(&self) -> usize {
        self.writer.queue.iter().map(Packed::data).sum()
    }

    /// Writes what is queued, says `Alive` when nothing is, and waits for the next event. Dropping the future loses nothing.
    pub(crate) async fn next(&mut self) -> Result<Event, Ended> {
        loop {
            let broken_at = self.reader.heard_at + SILENCE;
            // Nobody reads any more. What the other side said before it left, which may be why, is still to be read.
            let broken_at = self.writer.failed_at.map_or(broken_at, |at| broken_at.min(at + PARTING));
            let alive_at = if self.writer.is_idle() { self.writer.sent_at + ALIVE_AFTER } else { broken_at };
            tokio::select! {
                heard = self.reader.next() => return heard.map(Event::Heard),
                () = self.writer.advance(), if self.writer.has_work() => return Ok(Event::Sent),
                () = time::sleep_until(broken_at.min(alive_at)) => {
                    let now = Instant::now();
                    if now >= broken_at {
                        return Err(Ended::Broken("nothing came any more".to_owned()));
                    }
                    if self.writer.is_idle() && now >= self.writer.sent_at + ALIVE_AFTER {
                        self.say(Frame::Alive);
                    }
                }
            }
        }
    }

    /// Ends the connection, after `last` if there is something left to say.
    ///
    /// What still comes is read away until the other side has closed: closing a socket on unread bytes resets it, and the other
    /// side then loses the last word.
    pub(crate) async fn part(mut self, last: Option<Frame>) {
        let farewell = async {
            match last {
                Some(frame) => {
                    self.writer.drop_unbegun();
                    self.writer.push(frame);
                    tokio::join!(self.writer.close(), self.reader.read_away());
                }
                None => {
                    let _ = self.writer.io.shutdown().await;
                }
            }
        };
        let _ = time::timeout(PARTING, farewell).await;
    }
}

/// Reads one frame after the other. What has been read of a frame stays here, so that a wait for the rest can be given up.
pub(crate) struct Reader<R> {
    io: R,
    /// The header and the offset behind it.
    fixed: [u8; HEADER_BYTES + OFFSET_BYTES],
    fixed_read: usize,
    header: Option<Header>,
    body: Vec<u8>,
    body_read: usize,
    heard_at: Instant,
}

impl<R: AsyncRead + Unpin> Reader<R> {
    pub(crate) fn new(io: R) -> Self {
        let fixed = [0; HEADER_BYTES + OFFSET_BYTES];
        Self { io, fixed, fixed_read: 0, header: None, body: Vec::new(), body_read: 0, heard_at: Instant::now() }
    }

    /// The next frame, and not a byte more. Dropping the future loses nothing.
    pub(crate) async fn next(&mut self) -> Result<Frame, Ended> {
        loop {
            let fixed = match self.header {
                None if self.fixed_read == HEADER_BYTES => {
                    let header = Header::read(*self.fixed.first_chunk().expect("a header"))?;
                    self.header = Some(header);
                    self.body = vec![0; header.body()];
                    continue;
                }
                None => HEADER_BYTES,
                Some(header) => HEADER_BYTES + header.lead(),
            };
            let into = if self.fixed_read < fixed { &mut self.fixed[self.fixed_read..fixed] } else { &mut self.body[self.body_read..] };
            if into.is_empty() {
                return self.take().map_err(Ended::from);
            }
            let read = self.io.read(into).await.map_err(|error| Ended::broken(&error))?;
            if read == 0 {
                return Err(Ended::Broken("the other side closed the connection".to_owned()));
            }
            self.heard_at = Instant::now();
            *(if self.fixed_read < fixed { &mut self.fixed_read } else { &mut self.body_read }) += read;
        }
    }

    /// The frame that was read whole.
    fn take(&mut self) -> Result<Frame, crate::wire::WireError> {
        let header = self.header.take().expect("a frame that was read");
        let mut lead = [0; OFFSET_BYTES];
        lead[..header.lead()].copy_from_slice(&self.fixed[HEADER_BYTES..HEADER_BYTES + header.lead()]);
        (self.fixed_read, self.body_read) = (0, 0);
        Frame::read(header, lead, std::mem::take(&mut self.body))
    }

    /// Until the other side has closed.
    async fn read_away(&mut self) {
        let mut away = vec![0; 16 * 1024];
        while matches!(self.io.read(&mut away).await, Ok(read) if read > 0) {}
    }
}

struct Writer<W> {
    io: W,
    queue: VecDeque<Packed>,
    /// How much of the first frame is out.
    written: usize,
    /// Whether the stream may still hold back what was written: TLS and buffers do.
    unflushed: bool,
    sent_at: Instant,
    /// Since when nothing can be written any more.
    failed_at: Option<Instant>,
}

impl<W: AsyncWrite + Unpin> Writer<W> {
    fn new(io: W) -> Self {
        Self { io, queue: VecDeque::new(), written: 0, unflushed: false, sent_at: Instant::now(), failed_at: None }
    }

    fn push(&mut self, frame: Frame) {
        if self.failed_at.is_none() {
            self.queue.push_back(frame.pack());
        }
    }

    fn has_work(&self) -> bool {
        self.failed_at.is_none() && (!self.queue.is_empty() || self.unflushed)
    }

    fn is_idle(&self) -> bool {
        self.failed_at.is_none() && !self.has_work()
    }

    /// Writes until a frame is out or the last one is flushed. Dropping the future loses nothing.
    async fn advance(&mut self) {
        if self.try_advance().await.is_err() {
            self.failed_at = Some(Instant::now());
            self.queue.clear();
        }
    }

    async fn try_advance(&mut self) -> io::Result<()> {
        while let Some(first) = self.queue.front() {
            let rest = first.rest(self.written);
            if rest.is_empty() {
                self.queue.pop_front();
                self.written = 0;
                return Ok(());
            }
            let written = self.io.write(rest).await?;
            if written == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            self.written += written;
            self.unflushed = true;
            self.sent_at = Instant::now();
        }
        self.io.flush().await?;
        self.unflushed = false;
        Ok(())
    }

    /// Forgets the frames of which no byte is out. A begun one has to be ended, or the next would be read as its rest.
    fn drop_unbegun(&mut self) {
        self.queue.truncate(usize::from(self.written > 0));
    }

    async fn close(&mut self) {
        while self.has_work() {
            self.advance().await;
        }
        let _ = self.io.shutdown().await;
    }
}
