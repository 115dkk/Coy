//! What a transfer holds in memory, counted at the allocator: nothing that anybody forgot to count is missing.

use std::alloc::GlobalAlloc;
use std::alloc::Layout;
use std::alloc::System;
use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;

use mixdog_parcel::Control;
use mixdog_parcel::DEFAULT_WINDOW;
use mixdog_parcel::Facts;
use mixdog_parcel::Held;
use mixdog_parcel::Landed;
use mixdog_parcel::Progress;
use mixdog_parcel::Source;
use mixdog_parcel::Stamp;
use mixdog_parcel::Store;
use mixdog_parcel::receive;
use mixdog_parcel::send;
use mixdog_parcel::testing::Threads;
use mixdog_parcel::wire::Frame;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::sync::watch;

/// The bytes that are allocated, and the most there ever were.
struct Counting;

static ALIVE: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

fn grew(bytes: usize) {
    let alive = ALIVE.fetch_add(bytes, Ordering::Relaxed) + bytes;
    MOST.fetch_max(alive, Ordering::Relaxed);
}

// SAFETY: every call goes to the system's allocator as it came; the counting around it touches no memory of the caller's.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grew(layout.size());
        // SAFETY: the caller keeps to the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        grew(layout.size());
        // SAFETY: the caller keeps to the contract of `alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        ALIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: the caller keeps to the contract of `dealloc`.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// What passed the source and the store. Every byte between the two is alive somewhere: in a block, in a queue, or on the line.
#[derive(Clone, Default)]
struct Passed(Arc<Between>);

#[derive(Default)]
struct Between {
    read: AtomicU64,
    written: AtomicU64,
    most: AtomicU64,
}

impl Passed {
    fn read(&self, end: u64) {
        self.0.read.store(end, Ordering::SeqCst);
        self.0.most.fetch_max(end - self.0.written.load(Ordering::SeqCst), Ordering::SeqCst);
    }
}

/// `size` zeros that cost no disk.
struct Zeros {
    size: u64,
    passed: Passed,
}

fn facts(size: u64) -> Facts {
    Facts { size, stamp: Stamp::new("zeros").unwrap() }
}

impl Source for Zeros {
    fn facts(&mut self) -> io::Result<Facts> {
        Ok(facts(self.size))
    }

    fn read_at(&mut self, at: u64, into: &mut [u8]) -> io::Result<usize> {
        let read = into.len().min(usize::try_from(self.size - at).unwrap_or(usize::MAX));
        into[..read].fill(0);
        self.passed.read(at + read as u64);
        Ok(read)
    }
}

/// A store that looks at the bytes and forgets them. With a gate it takes a block each time the test lets it.
struct Looks {
    passed: Passed,
    gate: Option<mpsc::Receiver<()>>,
}

impl Store for Looks {
    fn held(&mut self) -> io::Result<Held> {
        Ok(Held::default())
    }

    fn tail(&mut self, _held: u64, _length: usize) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn volume(&mut self) -> io::Result<Option<mixdog_parcel::Volume>> {
        Ok(None)
    }

    fn begin(&mut self, _facts: &Facts, from: u64) -> io::Result<()> {
        assert_eq!(from, 0);
        Ok(())
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        if let Some(gate) = &self.gate {
            // A gate that is gone is open.
            let _ = gate.recv();
        }
        assert_eq!(at, self.passed.0.written.load(Ordering::SeqCst));
        assert!(bytes.iter().fold(0, |all, byte| all | byte) == 0, "a byte near {at} is not the source's");
        self.passed.0.written.store(at + bytes.len() as u64, Ordering::SeqCst);
        Ok(())
    }

    fn checkpoint(&mut self, _held: u64) -> io::Result<()> {
        Ok(())
    }

    fn finish(&mut self) -> io::Result<Landed> {
        Ok(Landed { name: "zeros".into(), place: String::new() })
    }

    fn discard(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Sends `size` zeros, with `meanwhile` at the side.
async fn send_zeros(size: u64, passed: &Passed, gate: Option<mpsc::Receiver<()>>, meanwhile: impl Future<Output = ()>) {
    let (near, far) = tokio::io::duplex(PIPE);
    let threads = Threads::default();
    let source = Box::new(Zeros { size, passed: passed.clone() });
    let store = Box::new(Looks { passed: passed.clone(), gate });
    let progress = || watch::Sender::new(Progress::default());
    let (sent, landed, ()) = tokio::join!(
        send(near, source, &threads, Control::new(), progress()),
        receive(far, store, facts(size), &threads, Control::new(), progress()),
        meanwhile,
    );
    assert_eq!(sent.unwrap().size, size);
    landed.unwrap();
    assert_eq!(passed.0.written.load(Ordering::SeqCst), size);
}

/// The pipe that stands for the line. Its buffer doubles as it grows, and for a moment the old and the new one are both there.
const PIPE: usize = 64 * 1024;

/// What may be alive in all: the window, one block more (while a block is on the line, it is there twice: where it is written from
/// and where it is read to), the pipe, and small things.
const MAY_BE_ALIVE: usize = DEFAULT_WINDOW as usize + 64 * 1024 + 2 * PIPE + 64 * 1024;

#[tokio::test]
async fn a_slow_store_and_a_fast_sender_hold_no_more_than_the_window() {
    let passed = Passed::default();
    let (let_one_through, gate) = mpsc::channel();
    let before = ALIVE.load(Ordering::SeqCst);
    MOST.store(before, Ordering::SeqCst);
    let watched = passed.clone();
    send_zeros(5 * DEFAULT_WINDOW, &passed, Some(gate), async move {
        let read = || watched.0.read.load(Ordering::SeqCst);
        // Nothing is written yet, so the sender reads the first window and then waits.
        while read() < DEFAULT_WINDOW {
            tokio::task::yield_now().await;
        }
        mixdog_rt::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(read(), DEFAULT_WINDOW);
        // Each block that is written lets one more in.
        for block in 1..=8 {
            let_one_through.send(()).unwrap();
            while read() < DEFAULT_WINDOW + block * 64 * 1024 {
                tokio::task::yield_now().await;
            }
            mixdog_rt::time::sleep(Duration::from_millis(5)).await;
            assert_eq!(read(), DEFAULT_WINDOW + block * 64 * 1024);
        }
        drop(let_one_through);
    })
    .await;
    let most = MOST.load(Ordering::SeqCst) - before;
    println!("at most {} bytes between source and store, {most} allocated", passed.0.most.load(Ordering::SeqCst));
    assert_eq!(passed.0.most.load(Ordering::SeqCst), DEFAULT_WINDOW);
    assert!(most <= MAY_BE_ALIVE, "{most}");
}

/// A frame of one byte costs dozens. A sender may cut its bytes like that, and the window has to bound the memory all the same.
#[tokio::test]
async fn bytes_that_come_one_by_one_take_no_more_room_than_blocks() {
    const WINDOW: u64 = 512 * 1024;
    let (near, mut far) = tokio::io::duplex(PIPE);
    let (threads, control, passed) = (Threads::default(), Control::new(), Passed::default());
    control.set_window(WINDOW);
    let (let_through, gate) = mpsc::channel();
    let store = Box::new(Looks { passed: passed.clone(), gate: Some(gate) });
    let progress = watch::Sender::new(Progress::default());
    let before = ALIVE.load(Ordering::SeqCst);
    MOST.store(before, Ordering::SeqCst);
    let (landed, ()) = tokio::join!(receive(near, store, facts(WINDOW), &threads, control, progress), async {
        far.write_all(&Frame::Source(facts(WINDOW)).to_bytes()).await.unwrap();
        // `Resume` without a tail.
        far.read_exact(&mut [0; 5 + r#"{"from":0}"#.len()]).await.unwrap();
        far.write_all(&Frame::Ready.to_bytes()).await.unwrap();
        let mut allow = [0; 13];
        far.read_exact(&mut allow).await.unwrap();
        assert!(allow.ends_with(&WINDOW.to_be_bytes()));
        for at in 0..WINDOW {
            far.write_all(&Frame::Data { at, bytes: vec![0] }.to_bytes()).await.unwrap();
        }
        far.write_all(&Frame::End.to_bytes()).await.unwrap();
        // Long enough for all of it to be read: nothing goes to the store before.
        mixdog_rt::time::sleep(Duration::from_millis(200)).await;
        drop(let_through);
        let mut done = Vec::new();
        far.read_to_end(&mut done).await.unwrap();
        assert!(done.ends_with(&Frame::Done.to_bytes()));
        drop(far);
    });
    landed.unwrap();
    let most = MOST.load(Ordering::SeqCst) - before;
    println!("{most} bytes allocated for {WINDOW}");
    // A block's room is made at once for the bytes to come. Frame by frame it would be many megabytes.
    assert!(most < WINDOW as usize + 2 * 64 * 1024 + 2 * PIPE, "{most}");
}

/// Run it by hand, optimised: `CARGO_PROFILE_DEV_OPT_LEVEL=3 cargo nextest run -p mixdog-parcel --run-ignored only --no-capture`.
/// `--release` refuses the features of the tests (`build-support/dev_only.rs`).
#[tokio::test]
#[ignore = "measurement: moves 20 GiB through memory, for a quiet machine and an optimised build"]
async fn twenty_gigabytes_pass_in_constant_memory() {
    const SIZE: u64 = 20 << 30;
    let passed = Passed::default();
    let before = ALIVE.load(Ordering::SeqCst);
    MOST.store(before, Ordering::SeqCst);
    let start = Instant::now();
    send_zeros(SIZE, &passed, None, async {}).await;
    let (time, most, between) = (start.elapsed(), MOST.load(Ordering::SeqCst) - before, passed.0.most.load(Ordering::SeqCst));
    println!("20 GiB in {time:.1?}, at most {most} bytes allocated and {between} between source and store");
    assert!(between <= DEFAULT_WINDOW && most <= MAY_BE_ALIVE, "{most}, {between}");
}
