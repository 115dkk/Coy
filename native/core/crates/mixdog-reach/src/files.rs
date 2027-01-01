//! A connection for one file, beside a phone's conversation. It belongs to its phone as the conversation does, but it is none: the
//! registry of devices, the overlap of two connections and "connected" know nothing of it.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::task::Context;
use std::task::Poll;

use mixdog_rt::time::Instant;
use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::io::ReadBuf;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::door::PhoneStream;
use crate::gateway::Place;

/// The connections for files one phone has at most. One more takes the place of the one that has been silent for longest.
pub(crate) const MOST: usize = 4;

/// When something last came over a connection.
#[derive(Clone)]
pub(crate) struct LastHeard(Arc<Mutex<Instant>>);

impl LastHeard {
    pub(crate) fn now() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }

    pub(crate) fn at(&self) -> Instant {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn again(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }
}

/// The bytes of a connection a paired phone made for a file. Nothing of it has been read. Dropped, it is closed and its place is
/// free.
pub struct FilesStream {
    pub(crate) stream: PageStream,
    pub(crate) heard: LastHeard,
    pub(crate) talked: watch::Receiver<Option<Instant>>,
}

/// A connection beside the conversation. A page needs no more than this, even after hours of silence.
pub struct PageStream {
    pub(crate) stream: Box<PhoneStream>,
    pub(crate) end: CancellationToken,
    /// After the stream, so that the socket is gone when the place is free.
    pub(crate) _place: Place,
}

impl PageStream {
    pub fn end(&self) -> CancellationToken {
        self.end.clone()
    }

    pub fn socket(&self) -> &tokio::net::TcpStream {
        self.stream.get_ref().0.stream()
    }
}

impl AsyncRead for PageStream {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl FilesStream {
    /// Ends the connection at once when it fires, whatever it waits for. It fires by itself when the phone is removed, when access
    /// goes off, when the core stops, and when the phone has made a newer one in its place.
    pub fn end(&self) -> CancellationToken {
        self.stream.end()
    }

    /// When the phone's conversation last carried something, for a transfer that gives way to it.
    pub fn talked(&self) -> watch::Receiver<Option<Instant>> {
        self.talked.clone()
    }
}

impl AsyncRead for FilesStream {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let read = Pin::new(&mut self.stream).poll_read(cx, buf);
        if buf.filled().len() > before {
            self.heard.again();
        }
        read
    }
}

impl AsyncWrite for FilesStream {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

impl AsyncWrite for PageStream {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
