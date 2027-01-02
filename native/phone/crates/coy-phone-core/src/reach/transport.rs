//! The reader owns the clock. The client drops its `recv` future whenever it has a command to send, so the deadlines
//! live in the reader, not in that future. A writer stalled on the old network never holds the reader up.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use futures::{SinkExt, StreamExt, stream::SplitStream};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::protocol::frame::{
    Frame,
    coding::{Data, OpCode},
};
use tokio_tungstenite::tungstenite::{Bytes, Error, Message, error::CapacityError, protocol::CloseFrame};

use crate::{TransportClosed, TransportEvent, TransportHalves, TransportReader, TransportWriter};

const QUIET: Duration = Duration::from_secs(20);
const PATIENCE: Duration = Duration::from_secs(10);
const PROBE: Duration = Duration::from_secs(3);
const FRAGMENT: usize = 16 * 1024;
const WRITE: Duration = Duration::from_secs(15);

/// When something was last said, to which a file on its way gives way. A ping is no talk.
type Talk = watch::Sender<Option<Instant>>;

/// How the news of a file begins. It comes twice a second while one is on its way, and nobody waits for it.
const NEWS_OF_FILES: &str = r#"{"method":"files/changed""#;

fn note(talk: &Talk) {
    talk.send_replace(Some(Instant::now()));
}

pub(super) fn halves<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    socket: WebSocketStream<S>,
    network: watch::Receiver<()>,
    talk: Talk,
    oversized: Arc<AtomicUsize>,
    online: impl FnOnce() + Send + 'static,
) -> TransportHalves {
    let (mut sink, stream) = socket.split();
    let (queue, mut writes) = mpsc::channel::<Message>(256);
    let (ping, mut pings) = watch::channel(());
    let (end, ended) = watch::channel(None);
    let (ready, greeted) = oneshot::channel();
    let now = Instant::now();
    let (sent, progress) = watch::channel(now);
    let writer = Writer { queue, end: end.clone(), talk: talk.clone(), ready: Some((ready, Box::new(online))) };
    let writing = tokio::spawn(async move {
        loop {
            let message = tokio::select! {
                biased;
                Ok(()) = pings.changed() => Message::Ping(Default::default()),
                message = writes.recv() => match message { Some(message) => message, None => break },
            };
            let close = message.is_close();
            if write(&mut sink, message, &mut pings, &sent).await.is_err() {
                end.send_replace(Some(closed("write failed")));
                break;
            }
            if close {
                break;
            }
        }
    });
    let reader = Reader {
        stream,
        oversized,
        ping,
        network,
        ended,
        greeted,
        greeting: Some(now + QUIET),
        next: now + QUIET,
        probe: Probe::None,
        progress,
        talk,
        writing,
        done: None,
    };
    TransportHalves { writer: Box::new(writer), reader: Box::new(reader) }
}

async fn send(sink: &mut (impl futures::Sink<Message> + Unpin), message: Message, within: Duration) -> Result<(), TransportClosed> {
    // send, not feed: only a flushed fragment buys another interval.
    timeout(within, sink.send(message)).await.map_err(|_| TransportClosed)?.map_err(|_| TransportClosed)
}

async fn write(
    sink: &mut (impl futures::Sink<Message> + Unpin),
    message: Message,
    pings: &mut watch::Receiver<()>,
    sent: &watch::Sender<Instant>,
) -> Result<(), TransportClosed> {
    let Message::Text(text) = message else { return send(sink, message, PATIENCE).await };
    let bytes: &Bytes = text.as_ref();
    let mut start = 0;
    loop {
        let end = text.floor_char_boundary(start + FRAGMENT);
        let opcode = if start == 0 { Data::Text } else { Data::Continue };
        let fragment = Frame::message(bytes.slice(start..end), OpCode::Data(opcode), end == text.len());
        send(sink, Message::Frame(fragment), WRITE).await?;
        sent.send_replace(Instant::now());
        if end == text.len() {
            return Ok(());
        }
        // Only a control frame may cut in. A network change must not wait for the rest of the message.
        if pings.borrow_and_update().has_changed() {
            send(sink, Message::Ping(Default::default()), PATIENCE).await?;
        }
        start = end;
    }
}

fn closed(reason: &str) -> TransportEvent {
    TransportEvent::Closed { code: 1006, reason: reason.to_owned() }
}

type Ready = (oneshot::Sender<()>, Box<dyn FnOnce() + Send>);

struct Writer {
    queue: mpsc::Sender<Message>,
    end: watch::Sender<Option<TransportEvent>>,
    talk: Talk,
    ready: Option<Ready>,
}

#[async_trait]
impl TransportWriter for Writer {
    async fn send(&mut self, text: String) -> Result<(), TransportClosed> {
        note(&self.talk);
        // The client sends this only after it has checked the answer. A ping or even a notification is not an answer.
        let initialized = self.ready.is_some() && serde_json::from_str::<serde_json::Value>(&text).is_ok_and(|v| v["method"] == "initialized");
        if self.queue.try_send(Message::text(text)).is_err() {
            self.end.send_replace(Some(closed("writer unavailable")));
            return Err(TransportClosed);
        }
        if initialized && let Some((signal, online)) = self.ready.take() {
            let _ = signal.send(());
            tokio::task::spawn_blocking(online);
        }
        Ok(())
    }

    async fn close(&mut self, code: u16, reason: String) {
        self.end.send_replace(Some(TransportEvent::Closed { code, reason: reason.clone() }));
        let _ = self.queue.try_send(Message::Close(Some(CloseFrame { code: code.into(), reason: reason.into() })));
    }
}

enum Probe {
    None,
    Idle,
    Network,
}

struct Reader<S> {
    oversized: Arc<AtomicUsize>,
    stream: SplitStream<WebSocketStream<S>>,
    ping: watch::Sender<()>,
    network: watch::Receiver<()>,
    ended: watch::Receiver<Option<TransportEvent>>,
    greeted: oneshot::Receiver<()>,
    greeting: Option<Instant>,
    next: Instant,
    probe: Probe,
    progress: watch::Receiver<Instant>,
    talk: Talk,
    writing: tokio::task::JoinHandle<()>,
    done: Option<TransportEvent>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Reader<S> {
    async fn read(&mut self) -> TransportEvent {
        loop {
            let by = self.greeting.map_or(self.next, |by| by.min(self.next));
            tokio::select! {
                biased;
                _ = self.ended.changed() => return self.ended.borrow().clone().unwrap_or_else(|| closed("writer gone")),
                result = &mut self.greeted, if self.greeting.is_some() => {
                    if result.is_err() { return closed("writer gone"); }
                    self.greeting = None;
                }
                () = sleep_until(by) => {
                    if self.greeting.is_some_and(|by| Instant::now() >= by) { return closed("initialize timed out"); }
                    // Check progress at the deadline rather than waking the reader for every fragment. Only the host
                    // can answer a network probe, even if the kernel still has room in its send buffer.
                    let last = *self.progress.borrow();
                    if !matches!(self.probe, Probe::Network) && last + QUIET > Instant::now() {
                        self.next = last + QUIET;
                        self.probe = Probe::None;
                    } else if matches!(self.probe, Probe::None) && self.ping.send(()).is_ok() {
                        self.next = Instant::now() + PATIENCE;
                        self.probe = Probe::Idle;
                    } else {
                        self.writing.abort();
                        return closed("no reply");
                    }
                }
                Ok(()) = self.network.changed(), if !matches!(self.probe, Probe::Network) => {
                    let until = Instant::now() + PROBE;
                    self.next = if matches!(self.probe, Probe::Idle) { self.next.min(until) } else { until };
                    self.probe = Probe::Network;
                    if self.ping.send(()).is_err() { return closed("cannot probe"); }
                }
                message = self.stream.next() => {
                    // A notification can arrive over the old network while our ping is still stuck behind a fragment.
                    if !matches!(self.probe, Probe::Network) || matches!(message, Some(Ok(Message::Pong(_)))) {
                        self.probe = Probe::None;
                        self.next = Instant::now() + QUIET;
                    }
                    match message {
                        Some(Ok(Message::Text(text))) => {
                            if !text.starts_with(NEWS_OF_FILES) {
                                note(&self.talk);
                            }
                            return TransportEvent::Frame(text.to_string());
                        }
                        Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                        Some(Ok(Message::Close(Some(frame)))) => return TransportEvent::Closed { code: frame.code.into(), reason: frame.reason.to_string() },
                        Some(Err(Error::Capacity(CapacityError::MessageTooLong { .. }))) => {
                            // The client sees a lost connection either way. A page can be asked for again at a smaller width.
                            self.oversized.fetch_add(1, Ordering::Relaxed);
                            return closed("message too long");
                        }
                        _ => return closed("connection ended"),
                    }
                }
            }
        }
    }
}

#[async_trait]
impl<S: AsyncRead + AsyncWrite + Unpin + Send> TransportReader for Reader<S> {
    async fn recv(&mut self) -> TransportEvent {
        if let Some(done) = &self.done {
            return done.clone();
        }
        let event = self.read().await;
        if matches!(event, TransportEvent::Closed { .. }) {
            self.done = Some(event.clone());
        }
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, DuplexStream, duplex};
    use tokio::time::{advance, sleep};
    use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};

    const SECOND: Duration = Duration::from_secs(1);

    async fn connected() -> (watch::Sender<()>, TransportHalves, DuplexStream) {
        let (phone, host) = duplex(1024);
        let (network, changes) = watch::channel(());
        let mut halves = halves(WebSocketStream::from_raw_socket(phone, Role::Client, None).await, changes, watch::Sender::new(None), Arc::default(), || {});
        let mut socket = WebSocketStream::from_raw_socket(host, Role::Server, None).await;
        halves.writer.send(r#"{"method":"initialized"}"#.into()).await.unwrap();
        assert!(matches!(socket.next().await, Some(Ok(Message::Text(_)))));
        (network, halves, socket.into_inner())
    }

    #[tokio::test]
    async fn an_answer_too_large_to_carry_is_known_apart_from_a_lost_network() {
        let (phone, host) = duplex(1024);
        let config = WebSocketConfig::default().max_message_size(Some(8));
        let client = WebSocketStream::from_raw_socket(phone, Role::Client, Some(config)).await;
        let (_network, changes) = watch::channel(());
        let count = Arc::<AtomicUsize>::default();
        let mut halves = halves(client, changes, watch::Sender::new(None), count.clone(), || {});
        let mut socket = WebSocketStream::from_raw_socket(host, Role::Server, None).await;
        socket.send(Message::text("more than eight")).await.unwrap();
        assert!(matches!(halves.reader.recv().await, TransportEvent::Closed { .. }));
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn twelve_kib_per_second_carries_one_whole_message_without_a_ping() {
        let (_network, mut halves, mut host) = connected().await;
        let read = tokio::spawn(async move { halves.reader.recv().await });
        // Start just before the idle ping would be due. A character straddles the first 16 KiB.
        advance(17 * SECOND).await;
        let message = format!("{}ab", "€".repeat(200 * 1024 / 3));
        assert_eq!(message.len(), 200 * 1024);
        halves.writer.send(message.clone()).await.unwrap();
        halves.writer.send("next".into()).await.unwrap();
        let mut received = vec![0; 192 * 1024];
        for chunk in received.chunks_mut(12 * 1024) {
            sleep(SECOND).await;
            host.read_exact(chunk).await.unwrap();
        }
        sleep(Duration::from_millis(667)).await;
        let limits = WebSocketConfig::default().max_frame_size(Some(16 * 1024)).max_message_size(Some(256 * 1024));
        let mut socket = WebSocketStream::from_partially_read(host, received, Role::Server, Some(limits)).await;
        assert!(matches!(socket.next().await, Some(Ok(Message::Text(text))) if text.as_str() == message));
        assert_eq!(socket.next().await.unwrap().unwrap(), Message::text("next"));
        socket.send(Message::text("received")).await.unwrap();
        assert_eq!(read.await.unwrap(), TransportEvent::Frame("received".into()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_network_probe_cuts_in_between_fragments_or_ends_a_stalled_write_in_three_seconds() {
        for stalled in [true, false] {
            let (network, mut halves, mut host) = connected().await;
            let message = "a".repeat(200 * 1024);
            halves.writer.send(message.clone()).await.unwrap();
            let mut first = vec![0; 1024];
            host.read_exact(&mut first).await.unwrap();
            network.send_replace(());
            let before = Instant::now();
            let read = tokio::spawn(async move { halves.reader.recv().await });
            advance(Duration::ZERO).await;
            if stalled {
                assert!(matches!(read.await.unwrap(), TransportEvent::Closed { .. }));
                assert!((3 * SECOND..=3 * SECOND + Duration::from_millis(2)).contains(&before.elapsed()));
            } else {
                let mut socket = WebSocketStream::from_partially_read(host, first, Role::Server, None).await;
                assert!(matches!(socket.next().await, Some(Ok(Message::Ping(_)))));
                assert!(matches!(socket.next().await, Some(Ok(Message::Text(text))) if text.as_str() == message));
                advance(4 * SECOND).await;
                socket.send(Message::text("received")).await.unwrap();
                assert_eq!(read.await.unwrap(), TransportEvent::Frame("received".into()));
            }
        }
    }
}
