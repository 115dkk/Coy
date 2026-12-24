//! A connection for one file, beside a phone's conversation. It belongs to its phone as the conversation does, but it is none: the
//! registry of devices, the overlap of two connections and "connected" know nothing of it.

use std::io;
use std::pin::Pin;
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

/// The connections for files one phone has at most.
pub(crate) const MOST: usize = 4;

/// The bytes of a connection a paired phone made for a file. Nothing of it has been read. Dropped, it is closed and its place is
/// free.
pub struct FilesStream {
    pub(crate) stream: Box<PhoneStream>,
    pub(crate) end: CancellationToken,
    pub(crate) talked: watch::Receiver<Option<Instant>>,
    /// After the stream, so that the socket is gone when the place is free.
    pub(crate) _place: Place,
}

impl FilesStream {
    /// Ends the connection at once when it fires, whatever it waits for. It fires by itself when the phone is removed, when access
    /// goes off and when the core stops.
    pub fn end(&self) -> CancellationToken {
        self.end.clone()
    }

    /// When the phone's conversation last carried something, for a transfer that gives way to it.
    pub fn talked(&self) -> watch::Receiver<Option<Instant>> {
        self.talked.clone()
    }
}

impl AsyncRead for FilesStream {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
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
