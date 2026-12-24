//! The first message, and the short answers to it. A listener has to know the offer before it can give a source or a store.

use std::time::Duration;

use mixdog_rt::time;
use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::io::AsyncWriteExt as _;

use crate::ended::Ended;
use crate::line::Event;
use crate::line::Line;
use crate::line::Reader;
use crate::offer::OfferId;
use crate::wire::Frame;
use crate::wire::Open;
use crate::wire::Role;
use crate::wire::Stop;
use crate::wire::Why;

/// How long each step before the bytes may take.
pub const STEP: Duration = Duration::from_secs(15);

/// Whatever `step` gives, or a broken connection once its time is over.
async fn in_time<T>(step: impl Future<Output = Result<T, Ended>>) -> Result<T, Ended> {
    time::timeout(STEP, step).await.unwrap_or_else(|_| Err(too_slow()))
}

pub(crate) fn too_slow() -> Ended {
    Ended::Broken("the other side did not answer in time".to_owned())
}

/// Says which offer this connection is for, and what this side, which dialled, is in it. Then [`send`](crate::send()) or
/// [`receive`](crate::receive()) takes the stream.
pub async fn open<S: AsyncWrite + Unpin>(stream: &mut S, offer: OfferId, role: Role) -> Result<(), Ended> {
    let bytes = Frame::Open(Open::new(offer, role)).to_bytes();
    let write = async {
        stream.write_all(&bytes).await?;
        stream.flush().await
    };
    in_time(async { write.await.map_err(|error| Ended::broken(&error)) }).await
}

/// What the side that dialled wants, and not a byte more: the stream goes on to [`send`](crate::send()),
/// [`receive`](crate::receive()), [`already_landed`] or [`refuse`].
pub async fn read_open<S: AsyncRead + Unpin>(stream: &mut S) -> Result<Open, Ended> {
    in_time(async {
        match Reader::new(stream).next().await? {
            Frame::Open(open) => Ok(open),
            frame => Err(Ended::out_of_turn(&frame)),
        }
    })
    .await
}

/// Ends a connection that no source and no store was found for.
pub async fn refuse<S: AsyncRead + AsyncWrite>(stream: S, why: Why, detail: Option<&str>) {
    Line::new(stream).part(Some(Frame::Stop(Stop::new(why, detail)))).await;
}

/// In place of [`receive`](crate::receive()) for an offer whose file landed on an earlier connection, when the sender dials
/// again because that one broke before it heard `Done`. Without it the file would come a second time.
pub async fn already_landed<S: AsyncRead + AsyncWrite>(stream: S) -> Result<(), Ended> {
    let mut line = Line::new(stream);
    let heard = in_time(async {
        loop {
            match line.next().await? {
                Event::Sent | Event::Heard(Frame::Alive) => {}
                Event::Heard(Frame::Source(_)) => return Ok(()),
                Event::Heard(Frame::Stop(stop)) => return Err(Ended::there(&stop)),
                Event::Heard(frame) => return Err(Ended::out_of_turn(&frame)),
            }
        }
    })
    .await;
    line.part(heard.as_ref().map_or_else(Ended::last_word, |()| Some(Frame::Done))).await;
    heard
}
