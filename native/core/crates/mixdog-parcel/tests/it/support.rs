//! What the tests share: two ends that dial each other over a stream that can be cut, and numbers that repeat with their seed.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::task::Context;
use std::task::Poll;
use std::time::Duration;

use mixdog_parcel::Control;
use mixdog_parcel::Ended;
use mixdog_parcel::Landed;
use mixdog_parcel::Measures;
use mixdog_parcel::Offer;
use mixdog_parcel::OfferId;
use mixdog_parcel::Progress;
use mixdog_parcel::Role;
use mixdog_parcel::Sent;
use mixdog_parcel::already_landed;
use mixdog_parcel::open;
use mixdog_parcel::read_open;
use mixdog_parcel::receive;
use mixdog_parcel::send;
use mixdog_parcel::testing::Disk;
use mixdog_parcel::testing::MemoryFile;
use mixdog_parcel::testing::Threads;
use mixdog_parcel::wire::Frame;
use tokio::io::AsyncRead;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWrite;
use tokio::io::AsyncWriteExt as _;
use tokio::io::DuplexStream;
use tokio::io::ReadBuf;
use tokio::sync::watch;

/// The whole protocol in small steps: a hundred bytes pass every seam a hundred gigabytes do.
pub fn small() -> Measures {
    Measures { block: 16, tail: 24, checkpoint_bytes: 40, checkpoint_after: Duration::from_secs(2), facts_every: 32, room_every: Duration::ZERO }
}

/// A control over [`small`] steps, with three blocks under way.
pub fn small_control() -> Control {
    let control = Control::with_measures(small());
    control.set_window(48);
    control
}

pub fn id(byte: u8) -> OfferId {
    OfferId::from_bytes([byte; 16])
}

pub fn progress() -> (watch::Sender<Progress>, watch::Receiver<Progress>) {
    watch::channel(Progress::default())
}

/// `length` bytes that look random and repeat with the seed (xorshift64*).
pub fn noise(seed: u64, length: usize) -> Vec<u8> {
    let mut noise = Noise::new(seed);
    (0..length).map(|_| noise.next() as u8).collect()
}

pub struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 8
    }

    pub fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }
}

/// The line goes dead once so many bytes have passed one way.
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    /// Away from the side that dialled, or towards it.
    pub away: bool,
    pub after: usize,
}

/// The dialling side's end of a line that can be cut, and that counts what passes.
pub struct Line {
    inner: Option<DuplexStream>,
    cut: Option<Cut>,
    /// The bytes that passed: away from the dialler, and towards it.
    pub passed: Arc<Mutex<(usize, usize)>>,
    on_cut: Option<Box<dyn FnOnce() + Send>>,
}

impl Line {
    pub fn new(inner: DuplexStream, cut: Option<Cut>, on_cut: impl FnOnce() + Send + 'static) -> Self {
        Self { inner: Some(inner), cut, passed: Arc::default(), on_cut: Some(Box::new(on_cut)) }
    }

    /// How many bytes may still pass this way. At none the line is dead, both ways and for both sides.
    fn left(&mut self, away: bool) -> usize {
        let passed = *self.passed.lock().unwrap();
        let passed = if away { passed.0 } else { passed.1 };
        let left = self.cut.filter(|cut| cut.away == away).map_or(usize::MAX, |cut| cut.after - passed);
        if left == 0 {
            self.inner = None;
            if let Some(on_cut) = self.on_cut.take() {
                on_cut();
            }
        }
        left
    }
}

impl AsyncRead for Line {
    fn poll_read(self: Pin<&mut Self>, context: &mut Context<'_>, into: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let left = this.left(false).min(into.remaining());
        let Some(inner) = &mut this.inner else { return Poll::Ready(Ok(())) };
        let mut bytes = vec![0; left];
        let mut part = ReadBuf::new(&mut bytes);
        std::task::ready!(Pin::new(inner).poll_read(context, &mut part))?;
        into.put_slice(part.filled());
        let read = part.filled().len();
        this.passed.lock().unwrap().1 += read;
        this.left(false);
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Line {
    fn poll_write(self: Pin<&mut Self>, context: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let left = this.left(true).min(bytes.len());
        let Some(inner) = &mut this.inner else { return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into())) };
        let written = std::task::ready!(Pin::new(inner).poll_write(context, &bytes[..left]))?;
        this.passed.lock().unwrap().0 += written;
        this.left(true);
        Poll::Ready(Ok(written))
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_mut().inner.as_mut().map_or(Poll::Ready(Err(io::ErrorKind::BrokenPipe.into())), |inner| Pin::new(inner).poll_flush(context))
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_mut().inner.as_mut().map_or(Poll::Ready(Ok(())), |inner| Pin::new(inner).poll_shutdown(context))
    }
}

/// One file, one disk, and the connections between them.
pub struct World {
    pub file: MemoryFile,
    pub offer: Offer,
    pub disk: Disk,
    /// What the side that dials is.
    pub dialler: Role,
}

/// What came of one connection. `None` for a side that did not get as far as the transfer, or that crashed.
#[derive(Debug)]
pub struct Tried {
    pub sent: Option<Result<Sent, Ended>>,
    pub landed: Option<Result<Landed, Ended>>,
    /// The bytes that passed: away from the dialler, and towards it.
    pub passed: (usize, usize),
    /// What a crash cost.
    pub lost: usize,
}

impl World {
    pub fn new(content: &[u8], dialler: Role) -> Self {
        let file = MemoryFile::new(content);
        Self { offer: file.offer(id(1), "a.bin"), file, disk: Disk::new(), dialler }
    }

    /// Whether the receiving side knows that the file is there. A caller that wants no second file after a crash writes it down
    /// where its store finishes, so here the disk itself is what it remembers by.
    pub fn has_landed(&self) -> bool {
        !self.disk.landed().is_empty()
    }

    /// Whether the side that dials has nothing more to dial for.
    pub fn is_done(&self, tried: &Tried) -> bool {
        match self.dialler {
            Role::Sender => matches!(tried.sent, Some(Ok(_))),
            Role::Receiver => self.has_landed(),
        }
    }

    /// Dials once. The line is cut at `cut`, and with `crash` the receiving computer goes down in the same moment.
    pub async fn dial(&self, cut: Option<Cut>, crash: bool) -> Tried {
        let (near, mut far) = tokio::io::duplex(20);
        let (crashed, crash_seen) = watch::channel(false);
        let lost = Arc::new(OnceLock::new());
        let on_cut = {
            let (disk, lost) = (self.disk.clone(), lost.clone());
            move || {
                if crash {
                    lost.set(disk.crash()).expect("one crash");
                    crashed.send_replace(true);
                }
            }
        };
        let mut near = Line::new(near, cut, on_cut);
        let passed = near.passed.clone();
        let (offer, dialler) = (self.offer.clone(), self.dialler);
        let (dialled, heard) = tokio::join!(
            async {
                match open(&mut near, offer.id, dialler).await {
                    Ok(()) => self.take_part(near, dialler, crash_seen.clone()).await,
                    Err(ended) => {
                        assert!(ended.worth_another_try(), "{ended}");
                        (None, None)
                    }
                }
            },
            async {
                match read_open(&mut far).await {
                    Ok(open) => {
                        assert_eq!((open.offer, open.role), (offer.id, dialler));
                        let role = if dialler == Role::Sender { Role::Receiver } else { Role::Sender };
                        self.take_part(far, role, crash_seen.clone()).await
                    }
                    Err(ended) => {
                        assert!(ended.worth_another_try(), "{ended}");
                        (None, None)
                    }
                }
            },
        );
        let (sent, landed) = (dialled.0.or(heard.0), dialled.1.or(heard.1));
        let passed = *passed.lock().unwrap();
        Tried { sent, landed, passed, lost: lost.get().copied().unwrap_or(0) }
    }

    async fn take_part<S: AsyncRead + AsyncWrite + Send>(
        &self,
        stream: S,
        role: Role,
        mut crash: watch::Receiver<bool>,
    ) -> (Option<Result<Sent, Ended>>, Option<Result<Landed, Ended>>) {
        let threads = Threads::default();
        let took_part = match role {
            Role::Sender => (Some(send(stream, self.file.source(), &threads, small_control(), progress().0).await), None),
            Role::Receiver if self.has_landed() => {
                let _ = already_landed(stream).await;
                (None, None)
            }
            Role::Receiver => {
                let store = self.disk.store(&self.offer);
                let receive = receive(stream, store, self.offer.facts(), &threads, small_control(), progress().0);
                let landed = tokio::select! {
                    biased;
                    Ok(_) = crash.wait_for(|crashed| *crashed) => None,
                    landed = receive => Some(landed),
                };
                // The disk went down with the computer, so what this side says after it nobody hears.
                (None, landed.filter(|_| !*crash.borrow()))
            }
        };
        while threads.at_work() > 0 {
            tokio::task::yield_now().await;
        }
        took_part
    }
}

/// An end of a line for a test that plays one side by hand.
pub struct Hand(pub DuplexStream);

impl Hand {
    pub async fn say(&mut self, frame: Frame) {
        self.0.write_all(&frame.to_bytes()).await.expect("the other side reads");
    }

    pub async fn say_bytes(&mut self, bytes: &[u8]) {
        self.0.write_all(bytes).await.expect("the other side reads");
    }

    /// The kind and the payload of the next frame that is not `Alive`; `None` when the other side has closed.
    pub async fn hear(&mut self) -> Option<(u8, Vec<u8>)> {
        loop {
            let mut head = [0; 5];
            self.0.read_exact(&mut head).await.ok()?;
            let [kind, length @ ..] = head;
            let mut payload = vec![0; u32::from_be_bytes(length) as usize];
            self.0.read_exact(&mut payload).await.ok()?;
            if kind != 9 {
                return Some((kind, payload));
            }
        }
    }

    /// The next frame, which has to be of `kind`.
    pub async fn expect(&mut self, kind: u8) -> Vec<u8> {
        let (heard, payload) = self.hear().await.expect("a frame");
        assert_eq!(heard, kind, "{}", String::from_utf8_lossy(&payload));
        payload
    }

    /// The offset of the next frame, which has to be an `Allow`.
    pub async fn allowed(&mut self) -> u64 {
        u64::from_be_bytes(self.expect(5).await.try_into().expect("an offset"))
    }

    /// Hears until the `Stop`, and gives its reason.
    pub async fn stopped(&mut self) -> String {
        loop {
            let (kind, payload) = self.hear().await.expect("a `Stop` before the end");
            if kind == 10 {
                let stop: serde_json::Value = serde_json::from_slice(&payload).expect("JSON");
                return stop["why"].as_str().expect("a reason").to_owned();
            }
        }
    }
}
