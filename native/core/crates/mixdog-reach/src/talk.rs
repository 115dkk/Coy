//! Notes when a phone's conversation carries something, so that the files of the same phone can give way to it.

use std::collections::HashMap;
use std::sync::Arc;

use bytes::Bytes;
use mixdog_app_protocol::limits::CloseCode;
use mixdog_app_server_transport::Incoming;
use mixdog_app_server_transport::SocketClosed;
use mixdog_app_server_transport::SocketRead;
use mixdog_app_server_transport::SocketWrite;
use mixdog_reach_wire::pairing::AssociationId;
use mixdog_rt::time::Instant;
use tokio::sync::watch;

/// When something was last said, by all of a phone's conversations.
pub(crate) type Talk = Arc<watch::Sender<Option<Instant>>>;

pub(crate) type Talks = HashMap<AssociationId, Talk>;

/// The one of `association`. Those that no connection holds any more go.
pub(crate) fn of(talks: &mut Talks, association: &AssociationId) -> Talk {
    talks.retain(|_, talk| Arc::strong_count(talk) > 1 || talk.receiver_count() > 0);
    talks.entry(association.clone()).or_default().clone()
}

/// How the news of a transfer begins. It comes twice a second while one runs, and nobody waits for it.
const NEWS_OF_FILES: &[u8] = br#"{"method":"files/changed""#;

fn note(talk: &Talk) {
    talk.send_replace(Some(Instant::now()));
}

/// The reading half of a conversation. A ping is no talk.
pub(crate) struct Heard<R>(pub(crate) R, pub(crate) Talk);

impl<R: SocketRead> SocketRead for Heard<R> {
    async fn next(&mut self) -> Option<Incoming> {
        let next = self.0.next().await;
        if matches!(next, Some(Incoming::Text(_) | Incoming::Binary(_))) {
            note(&self.1);
        }
        next
    }
}

/// The writing half.
pub(crate) struct Said<W>(pub(crate) W, pub(crate) Talk);

impl<W: SocketWrite> SocketWrite for Said<W> {
    async fn text(&mut self, frame: Bytes) -> Result<(), SocketClosed> {
        if !frame.starts_with(NEWS_OF_FILES) {
            note(&self.1);
        }
        self.0.text(frame).await
    }

    async fn ping(&mut self) -> Result<(), SocketClosed> {
        self.0.ping().await
    }

    async fn close(&mut self, code: CloseCode) -> Result<(), SocketClosed> {
        self.0.close(code).await
    }
}
