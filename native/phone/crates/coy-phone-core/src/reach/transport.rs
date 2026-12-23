//! The reader owns the clock. The client drops its `recv` future whenever it has a command to send, so the deadlines
//! live in the reader, not in that future. A writer stalled on the old network never holds the reader up.

use std::time::Duration;

use async_trait::async_trait;
use futures::{SinkExt, StreamExt, stream::SplitStream};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::{Message, protocol::CloseFrame};

use super::dial::Socket;
use crate::{TransportClosed, TransportEvent, TransportHalves, TransportReader, TransportWriter};

const QUIET: Duration = Duration::from_secs(20);
const PATIENCE: Duration = Duration::from_secs(10);
const PROBE: Duration = Duration::from_secs(3);

pub(super) fn halves(socket: Socket, network: watch::Receiver<()>, online: impl FnOnce() + Send + 'static) -> TransportHalves {
    let (mut sink, stream) = socket.split();
    let (queue, mut writes) = mpsc::channel::<Message>(256);
    let (end, ended) = watch::channel(None);
    let (ready, greeted) = oneshot::channel();
    let now = Instant::now();
    let writer = Writer { queue: queue.clone(), end: end.clone(), ready: Some((ready, Box::new(online))) };
    let reader = Reader { stream, queue, network, ended, greeted, greeting: Some(now + QUIET), next: now + QUIET, probing: false, done: None };
    tokio::spawn(async move {
        while let Some(message) = writes.recv().await {
            let close = message.is_close();
            if !matches!(timeout(PATIENCE, sink.send(message)).await, Ok(Ok(()))) {
                end.send_replace(Some(closed("write failed")));
                break;
            }
            if close {
                break;
            }
        }
    });
    TransportHalves { writer: Box::new(writer), reader: Box::new(reader) }
}

fn closed(reason: &str) -> TransportEvent {
    TransportEvent::Closed { code: 1006, reason: reason.to_owned() }
}

type Ready = (oneshot::Sender<()>, Box<dyn FnOnce() + Send>);

struct Writer {
    queue: mpsc::Sender<Message>,
    end: watch::Sender<Option<TransportEvent>>,
    ready: Option<Ready>,
}

#[async_trait]
impl TransportWriter for Writer {
    async fn send(&mut self, text: String) -> Result<(), TransportClosed> {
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

struct Reader {
    stream: SplitStream<Socket>,
    queue: mpsc::Sender<Message>,
    network: watch::Receiver<()>,
    ended: watch::Receiver<Option<TransportEvent>>,
    greeted: oneshot::Receiver<()>,
    greeting: Option<Instant>,
    next: Instant,
    probing: bool,
    done: Option<TransportEvent>,
}

impl Reader {
    fn ping(&mut self, patience: Duration) -> bool {
        let until = Instant::now() + patience;
        self.next = if self.probing { self.next.min(until) } else { until };
        self.probing = true;
        self.queue.try_send(Message::Ping(Default::default())).is_ok()
    }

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
                    if self.probing || !self.ping(PATIENCE) { return closed("no reply"); }
                }
                Ok(()) = self.network.changed() => {
                    if !self.ping(PROBE) { return closed("cannot probe"); }
                }
                message = self.stream.next() => {
                    self.probing = false;
                    self.next = Instant::now() + QUIET;
                    match message {
                        Some(Ok(Message::Text(text))) => return TransportEvent::Frame(text.to_string()),
                        Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                        Some(Ok(Message::Close(Some(frame)))) => return TransportEvent::Closed { code: frame.code.into(), reason: frame.reason.to_string() },
                        _ => return closed("connection ended"),
                    }
                }
            }
        }
    }
}

#[async_trait]
impl TransportReader for Reader {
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
