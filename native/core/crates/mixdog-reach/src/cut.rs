//! A socket that can be ended at once from outside the tasks that own it.
//!
//! Closing a connection the ordinary way says goodbye first, and a peer that has stopped reading can hold that up. A phone
//! that was removed must not keep its socket for as long as it likes to be silent.

use std::io;
use std::pin::Pin;
use std::task::Context;
use std::task::Poll;

use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::io::ReadBuf;
use tokio_util::sync::CancellationToken;
use tokio_util::sync::WaitForCancellationFutureOwned;

/// `stream` until `cut` fires: from then on reads end and writes fail, and whoever waits for either is woken. The reader and
/// the writer may wait in two tasks, so each has its own wait.
pub(crate) struct Cut<S> {
    stream: S,
    cut: CancellationToken,
    reader: Pin<Box<WaitForCancellationFutureOwned>>,
    writer: Pin<Box<WaitForCancellationFutureOwned>>,
}

impl<S> Cut<S> {
    pub(crate) fn new(stream: S, cut: CancellationToken) -> Self {
        Self { stream, reader: Box::pin(cut.clone().cancelled_owned()), writer: Box::pin(cut.clone().cancelled_owned()), cut }
    }

    pub(crate) fn stream(&self) -> &S {
        &self.stream
    }

    /// `write`, unless the socket is cut now or while it waits.
    fn write<T>(self: Pin<&mut Self>, cx: &mut Context<'_>, write: impl FnOnce(Pin<&mut S>, &mut Context<'_>) -> Poll<io::Result<T>>) -> Poll<io::Result<T>>
    where
        S: Unpin,
    {
        let this = self.get_mut();
        if !this.cut.is_cancelled() {
            let written = write(Pin::new(&mut this.stream), cx);
            if written.is_ready() || this.writer.as_mut().poll(cx).is_pending() {
                return written;
            }
        }
        Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into()))
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Cut<S> {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if !this.cut.is_cancelled() {
            let read = Pin::new(&mut this.stream).poll_read(cx, buf);
            if read.is_ready() || this.reader.as_mut().poll(cx).is_pending() {
                return read;
            }
        }
        Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Cut<S> {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        self.write(cx, |stream, cx| stream.poll_write(cx, buf))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.write(cx, |stream, cx| stream.poll_flush(cx))
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.write(cx, |stream, cx| stream.poll_shutdown(cx))
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncReadExt as _;
    use tokio::io::AsyncWriteExt as _;

    use super::*;

    /// A reader with nothing to read and a writer whose peer does not read, in two tasks: both end when the socket is cut.
    #[tokio::test]
    async fn a_cut_wakes_the_reader_and_the_writer() {
        let (near, mut far) = tokio::io::duplex(8);
        let cut = CancellationToken::new();
        let (mut read, mut write) = tokio::io::split(Cut::new(near, cut.clone()));
        far.write_all(b"ab").await.unwrap();
        let mut heard = [0; 2];
        read.read_exact(&mut heard).await.unwrap();
        let reader = tokio::spawn(async move { read.read_u8().await.map_err(|error| error.kind()) });
        let writer = tokio::spawn(async move { write.write_all(&[7; 64]).await.map_err(|error| error.kind()) });
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        assert!(!reader.is_finished() && !writer.is_finished(), "both wait");
        cut.cancel();
        let (reader, writer) =
            mixdog_rt::time::timeout(std::time::Duration::from_secs(10), async { tokio::join!(reader, writer) }).await.expect("both are woken");
        assert_eq!(reader.unwrap(), Err(io::ErrorKind::ConnectionAborted));
        assert_eq!(writer.unwrap(), Err(io::ErrorKind::ConnectionAborted));
    }

    #[tokio::test]
    async fn after_a_cut_nothing_is_read_that_had_arrived() {
        let (near, mut far) = tokio::io::duplex(8);
        let cut = CancellationToken::new();
        let mut near = Cut::new(near, cut.clone());
        far.write_all(b"ab").await.unwrap();
        cut.cancel();
        assert_eq!(near.read_u8().await.unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
        assert_eq!(near.write_all(b"c").await.unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
    }
}
