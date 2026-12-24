//! What a caller does to a transfer, and what is left when it lets go of one.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::task::Context;
use std::task::Poll;
use std::task::Waker;
use std::time::Duration;

use mixdog_parcel::Control;
use mixdog_parcel::Ended;
use mixdog_parcel::Facts;
use mixdog_parcel::Held;
use mixdog_parcel::Landed;
use mixdog_parcel::Role;
use mixdog_parcel::Sent;
use mixdog_parcel::Side;
use mixdog_parcel::State;
use mixdog_parcel::Store;
use mixdog_parcel::Why;
use mixdog_parcel::Worker;
use mixdog_parcel::open;
use mixdog_parcel::read_open;
use mixdog_parcel::receive;
use mixdog_parcel::refuse;
use mixdog_parcel::send;
use mixdog_parcel::testing::Disk;
use mixdog_parcel::testing::MemoryFile;
use mixdog_parcel::testing::Threads;
use mixdog_parcel::wire::Frame;
use mixdog_parcel::wire::Resume;
use mixdog_parcel::wire::Stop;
use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::io::BufStream;
use tokio::io::DuplexStream;
use tokio::io::ReadBuf;

use crate::support::Hand;
use crate::support::id;
use crate::support::noise;
use crate::support::progress;
use crate::support::small_control;

/// With what everybody gets who asks for nothing: blocks and windows of full size, and a few megabytes.
#[tokio::test]
async fn a_file_of_megabytes_lands_and_both_sides_see_it_move() {
    let content = noise(4, 1 << 16).repeat(400);
    let (file, disk, threads) = (MemoryFile::new(content), Disk::new(), Threads::default());
    let offer = file.offer(id(1), "video.mp4");
    let (near, far) = tokio::io::duplex(1 << 16);
    let ((send_out, mut sender_sees), (receive_out, mut receiver_sees)) = (progress(), progress());
    let states = async {
        let mut states = Vec::new();
        while sender_sees.changed().await.is_ok() {
            let state = sender_sees.borrow_and_update().state;
            if states.last() != Some(&state) {
                states.push(state);
            }
        }
        states
    };
    let (sent, landed, states) = tokio::join!(
        send(near, file.source(), &threads, Control::new(), send_out),
        receive(far, disk.store(&offer), offer.facts(), &threads, Control::new(), receive_out),
        states,
    );
    assert_eq!(sent, Ok(Sent { size: file.bytes().len() as u64 }));
    assert_eq!(landed, Ok(Landed { name: "video.mp4".into(), place: "memory:video.mp4".into() }));
    assert!(disk.landed()[0].1 == file.bytes());
    assert_eq!(states.last(), Some(&State::Done));
    assert!(states.contains(&State::Moving), "{states:?}");
    assert_eq!(receiver_sees.borrow_and_update().held, file.bytes().len() as u64);
}

/// A small window lets a conversation through between two blocks; a wider one speeds the transfer up again.
#[tokio::test]
async fn the_window_changes_while_the_bytes_move() {
    let (file, disk, threads) = (MemoryFile::new(noise(1, 1000)), Disk::new(), Threads::default());
    let offer = file.offer(id(1), "a.bin");
    let (near, far) = tokio::io::duplex(1 << 16);
    let mut hand = Hand(far);
    let control = small_control();
    let (landed, ()) = tokio::join!(receive(near, disk.store(&offer), offer.facts(), &threads, control.clone(), progress().0), async {
        hand.say(Frame::Source(file.facts())).await;
        hand.expect(3).await;
        hand.say(Frame::Ready).await;
        assert_eq!(hand.allowed().await, 48);
        // What was allowed stays allowed: the next word comes when the smaller window has caught up.
        control.set_window(10);
        hand.say(Frame::Data { at: 0, bytes: file.bytes()[..48].to_vec() }).await;
        assert_eq!(hand.allowed().await, 58);
        control.set_window(0);
        hand.say(Frame::Data { at: 48, bytes: file.bytes()[48..58].to_vec() }).await;
        control.set_window(500);
        let allowed = hand.allowed().await;
        assert!(allowed == 548 || allowed == 558, "{allowed}");
        control.cancel();
        assert_eq!(hand.stopped().await, "cancelled");
        drop(hand);
    });
    assert_eq!(landed, Err(Ended::Stopped { why: Why::Cancelled, by: Side::Here, detail: None }));
}

/// A caller that drops a transfer, as at the end of the program, gets the thread back and loses at most what came since the last
/// checkpoint.
#[tokio::test]
async fn a_transfer_that_is_dropped_ends_its_jobs_and_keeps_its_last_checkpoint() {
    let (file, disk, threads) = (MemoryFile::new(noise(1, 1_000_000)), Disk::new(), Threads::default());
    let offer = file.offer(id(1), "a.bin");
    let (near, far) = tokio::io::duplex(1 << 10);
    {
        let send = send(near, file.source(), &threads, small_control(), progress().0);
        let receive = receive(far, disk.store(&offer), offer.facts(), &threads, small_control(), progress().0);
        tokio::select! {
            sent = send => panic!("{sent:?}"),
            landed = receive => panic!("{landed:?}"),
            () = async { while disk.held(offer.id).len() < 1000 { tokio::task::yield_now().await } } => {}
        }
    }
    while threads.at_work() > 0 {
        tokio::task::yield_now().await;
    }
    let held = disk.held(offer.id);
    assert!(held.len() >= 1000 && held.len() < 1_000_000 && file.bytes().starts_with(&held));
}

/// The other side may be gone before this one has written what it was at. Why it went is still on the line.
#[tokio::test]
async fn a_last_word_is_heard_although_nothing_can_be_written_any_more() {
    let (file, threads) = (MemoryFile::new(noise(1, 1000)), Threads::default());
    let (near, far) = tokio::io::duplex(1 << 10);
    let (sent, ()) = tokio::join!(send(near, file.source(), &threads, small_control(), progress().0), async {
        let mut hand = Hand(far);
        hand.expect(2).await;
        hand.say(Frame::Resume(Resume { from: 0, tail: None })).await;
        hand.say(Frame::Allow(1000)).await;
        // Nobody reads, so the line is full by now and the sender waits to write.
        while file.read_to() < 560 {
            tokio::task::yield_now().await;
        }
        hand.say(Frame::Stop(Stop::new(Why::NoSpace, Some("full")))).await;
        drop(hand);
    });
    assert_eq!(sent, Err(Ended::Stopped { why: Why::NoSpace, by: Side::There, detail: Some("full".into()) }));
}

/// One end of a socket: closing it on bytes that nobody has read resets the connection, and the other side then loses what it had
/// not read yet. So do the sockets of a real system.
struct Socket {
    pipe: DuplexStream,
    is_reset: Arc<AtomicBool>,
}

impl Socket {
    fn pair() -> (Self, Self) {
        let (near, far) = tokio::io::duplex(1 << 12);
        let is_reset = Arc::new(AtomicBool::new(false));
        (Self { pipe: near, is_reset: is_reset.clone() }, Self { pipe: far, is_reset })
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let mut byte = [0];
        let mut unread = ReadBuf::new(&mut byte);
        let read = Pin::new(&mut self.pipe).poll_read(&mut Context::from_waker(Waker::noop()), &mut unread);
        if matches!(read, Poll::Ready(Ok(()))) && !unread.filled().is_empty() {
            self.is_reset.store(true, Ordering::SeqCst);
        }
    }
}

impl AsyncRead for Socket {
    fn poll_read(mut self: Pin<&mut Self>, context: &mut Context<'_>, into: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        if self.is_reset.load(Ordering::SeqCst) {
            return Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()));
        }
        Pin::new(&mut self.pipe).poll_read(context, into)
    }
}

impl AsyncWrite for Socket {
    fn poll_write(mut self: Pin<&mut Self>, context: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.pipe).poll_write(context, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.pipe).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.pipe).poll_shutdown(context)
    }
}

/// The receiver's word comes while the line is full of bytes that it will not read any more.
#[tokio::test]
async fn a_last_word_survives_the_bytes_that_were_under_way() {
    for round in 0..20 {
        let (file, disk, threads) = (MemoryFile::new(noise(round, 1_000_000)), Disk::new(), Threads::default());
        let offer = file.offer(id(1), "a.bin");
        let (near, far) = Socket::pair();
        let control = small_control();
        control.set_window(1 << 20);
        let (sent, landed, ()) = tokio::join!(
            send(near, file.source(), &threads, small_control(), progress().0),
            receive(far, disk.store(&offer), offer.facts(), &threads, control.clone(), progress().0),
            async {
                while file.read_to() < 20_000 {
                    tokio::task::yield_now().await;
                }
                control.cancel();
            },
        );
        assert_eq!(sent, Err(Ended::Stopped { why: Why::Cancelled, by: Side::There, detail: None }));
        assert_eq!(landed, Err(Ended::Stopped { why: Why::Cancelled, by: Side::Here, detail: None }));
    }
}

/// TLS and buffers keep what is written to them until somebody says that it is all.
#[tokio::test]
async fn nothing_is_left_behind_in_a_stream_that_waits_to_be_flushed() {
    let (file, disk, threads) = (MemoryFile::new(noise(1, 1000)), Disk::new(), Threads::default());
    let offer = file.offer(id(1), "a.bin");
    let (near, far) = tokio::io::duplex(1 << 12);
    let (mut near, mut far) = (BufStream::new(near), BufStream::new(far));
    let (sent, landed) = tokio::join!(
        async {
            open(&mut near, offer.id, Role::Sender).await.unwrap();
            send(near, file.source(), &threads, small_control(), progress().0).await
        },
        async {
            read_open(&mut far).await.unwrap();
            receive(far, disk.store(&offer), offer.facts(), &threads, small_control(), progress().0).await
        },
    );
    assert_eq!(sent, Ok(Sent { size: 1000 }));
    landed.unwrap();
}

struct NoThreads;

impl Worker for NoThreads {
    fn run(&self, _job: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        Err(io::Error::other("no thread is free"))
    }
}

#[tokio::test]
async fn a_side_without_a_thread_asks_to_try_later() {
    let (file, disk) = (MemoryFile::new(noise(1, 100)), Disk::new());
    let offer = file.offer(id(1), "a.bin");
    let (threads, control) = (Threads::default(), small_control);
    for sender_has_one in [true, false] {
        let (near, far) = tokio::io::duplex(1 << 10);
        let (sending, receiving): (&dyn Worker, &dyn Worker) = if sender_has_one { (&threads, &NoThreads) } else { (&NoThreads, &threads) };
        let (sent, landed) = tokio::join!(
            send(near, file.source(), sending, control(), progress().0),
            receive(far, disk.store(&offer), offer.facts(), receiving, control(), progress().0),
        );
        for ended in [sent.unwrap_err(), landed.unwrap_err()] {
            assert!(ended.why() == Some(Why::Later) && ended.worth_another_try(), "{ended}");
        }
    }
}

#[tokio::test]
async fn a_listener_that_knows_no_such_offer_says_so() {
    for dialler in [Role::Sender, Role::Receiver] {
        let (file, disk, threads) = (MemoryFile::new(noise(1, 100)), Disk::new(), Threads::default());
        let offer = file.offer(id(1), "a.bin");
        let (mut near, mut far) = tokio::io::duplex(1 << 10);
        let (ended, ()) = tokio::join!(
            async {
                open(&mut near, offer.id, dialler).await.unwrap();
                match dialler {
                    Role::Sender => send(near, file.source(), &threads, small_control(), progress().0).await.unwrap_err(),
                    Role::Receiver => receive(near, disk.store(&offer), offer.facts(), &threads, small_control(), progress().0).await.unwrap_err(),
                }
            },
            async {
                assert_eq!(read_open(&mut far).await.unwrap().offer, offer.id);
                refuse(far, Why::UnknownOffer, None).await;
            },
        );
        assert_eq!(ended, Ended::Stopped { why: Why::UnknownOffer, by: Side::There, detail: None });
        assert!(!ended.worth_another_try());
    }
}

/// A store that waits for the test before each write, or before its last step.
struct Slow {
    store: Box<dyn Store>,
    writes: Option<mpsc::Receiver<()>>,
    finishes: Option<mpsc::Receiver<()>>,
}

fn wait_for(gate: &Option<mpsc::Receiver<()>>) {
    if let Some(gate) = gate {
        // A gate that is gone is open.
        let _ = gate.recv();
    }
}

impl Store for Slow {
    fn held(&mut self) -> io::Result<Held> {
        self.store.held()
    }
    fn tail(&mut self, held: u64, length: usize) -> io::Result<Vec<u8>> {
        self.store.tail(held, length)
    }
    fn volume(&mut self) -> io::Result<Option<mixdog_parcel::Volume>> {
        self.store.volume()
    }
    fn begin(&mut self, facts: &Facts, from: u64) -> io::Result<()> {
        self.store.begin(facts, from)
    }
    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        wait_for(&self.writes);
        self.store.write(at, bytes)
    }
    fn checkpoint(&mut self, held: u64) -> io::Result<()> {
        self.store.checkpoint(held)
    }
    fn finish(&mut self) -> io::Result<Landed> {
        wait_for(&self.finishes);
        self.store.finish()
    }
    fn discard(&mut self) -> io::Result<()> {
        self.store.discard()
    }
}

/// Every byte is there and the source stands by them: neither a line that breaks nor a change of mind takes the file away.
#[tokio::test]
async fn a_file_that_is_whole_lands_whatever_comes_after() {
    for line_breaks in [true, false] {
        let (file, disk, threads) = (MemoryFile::new(noise(1, 100)), Disk::new(), Threads::default());
        let offer = file.offer(id(1), "a.bin");
        let (near, far) = tokio::io::duplex(1 << 10);
        let (finish, finishes) = mpsc::channel();
        let store = Box::new(Slow { store: disk.store(&offer), writes: None, finishes: Some(finishes) });
        let (control, (out, mut sees)) = (small_control(), progress());
        let (landed, ()) = tokio::join!(receive(far, store, offer.facts(), &threads, control.clone(), out), async {
            let mut send = Box::pin(send(near, file.source(), &threads, small_control(), progress().0));
            tokio::select! {
                sent = &mut send => panic!("{sent:?}"),
                finishing = sees.wait_for(|progress| progress.state == State::Finishing) => { finishing.unwrap(); }
            }
            if line_breaks {
                drop(send);
                mixdog_rt::time::sleep(Duration::from_millis(20)).await;
                finish.send(()).unwrap();
            } else {
                control.cancel();
                let (sent, ()) = tokio::join!(send, async {
                    mixdog_rt::time::sleep(Duration::from_millis(20)).await;
                    finish.send(()).unwrap();
                });
                assert_eq!(sent, Ok(Sent { size: 100 }), "the sender hears that it landed all the same");
            }
        });
        assert_eq!(landed.unwrap().name, "a.bin");
        assert_eq!(disk.landed()[0].1, file.bytes());
    }
}

/// The disk is slower than the line, so when the line breaks there are bytes here that the store has not seen. They were sent once
/// and need not be sent again.
#[tokio::test]
async fn what_came_before_a_break_is_written_after_it() {
    let (file, disk, threads) = (MemoryFile::new(noise(1, 200)), Disk::new(), Threads::default());
    let offer = file.offer(id(1), "a.bin");
    let (near, far) = tokio::io::duplex(1 << 10);
    let (write, writes) = mpsc::channel();
    let store = Box::new(Slow { store: disk.store(&offer), writes: Some(writes), finishes: None });
    let control = small_control();
    control.set_window(200);
    let (landed, ()) = tokio::join!(receive(near, store, offer.facts(), &threads, control, progress().0), async {
        let mut hand = Hand(far);
        hand.say(Frame::Source(file.facts())).await;
        hand.expect(3).await;
        hand.say(Frame::Ready).await;
        assert_eq!(hand.allowed().await, 200);
        for at in (0..160).step_by(16) {
            hand.say(Frame::Data { at: at as u64, bytes: file.bytes()[at..at + 16].to_vec() }).await;
        }
        drop(hand);
        mixdog_rt::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(disk.unsaved(offer.id), 0, "the store has not seen a byte");
        drop(write);
    });
    assert!(landed.unwrap_err().worth_another_try());
    assert_eq!(disk.held(offer.id), file.bytes()[..160]);
}
