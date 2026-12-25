//! What the clocks do. Time stands still here except where a test moves it, so that an hour passes in a moment and no slow machine
//! makes a deadline of its own.

use std::io;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;

use mixdog_parcel::Control;
use mixdog_parcel::Ended;
use mixdog_parcel::Facts;
use mixdog_parcel::Landed;
use mixdog_parcel::Progress;
use mixdog_parcel::Sent;
use mixdog_parcel::Side;
use mixdog_parcel::Source;
use mixdog_parcel::State;
use mixdog_parcel::Why;
use mixdog_parcel::read_open;
use mixdog_parcel::receive;
use mixdog_parcel::send;
use mixdog_parcel::testing::Disk;
use mixdog_parcel::testing::MemoryFile;
use mixdog_parcel::testing::Threads;
use mixdog_parcel::wire::Frame;
use mixdog_parcel::wire::Resume;
use mixdog_parcel::wire::Sha;
use mixdog_parcel::wire::Tail;
use mixdog_rt::time::Instant;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::support::Hand;
use crate::support::id;
use crate::support::noise;
use crate::support::progress;
use crate::support::small_control;

/// A paused clock of tokio's jumps to the next timer as soon as its runtime has nothing to do, and it does not see that a job's
/// thread is at work. A task that is always ready keeps it from that.
struct Clock(JoinHandle<()>);

impl Clock {
    fn stopped() -> Self {
        Self(tokio::spawn(async {
            loop {
                tokio::task::yield_now().await;
            }
        }))
    }

    /// Lets `time` pass in steps of a second, with room for both sides to answer each other in between. The jobs' threads do not
    /// live by this clock: a test waits [`until`] they are done before it moves time.
    async fn pass(&self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            tokio::time::advance((end - Instant::now()).min(Duration::from_secs(1))).await;
            for _ in 0..50 {
                tokio::task::yield_now().await;
            }
        }
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Waits for something a job's thread does, while time stands still.
async fn until(what: impl Fn() -> bool) {
    while !what() {
        tokio::task::yield_now().await;
    }
}

/// A transfer whose two ends run as tasks.
struct Pair {
    file: MemoryFile,
    disk: Disk,
    sending: Control,
    receiving: Control,
    sent: JoinHandle<Result<Sent, Ended>>,
    landed: JoinHandle<Result<Landed, Ended>>,
    sender_sees: watch::Receiver<Progress>,
    receiver_sees: watch::Receiver<Progress>,
}

impl Pair {
    /// Two ends of `size` bytes, both paused, so that a test meets them before they move.
    fn paused(size: usize) -> Self {
        let (near, far) = tokio::io::duplex(64);
        let file = MemoryFile::new(noise(9, size));
        let (disk, offer) = (Disk::new(), file.offer(id(1), "a.bin"));
        let (sending, receiving) = (small_control(), small_control());
        sending.pause();
        receiving.pause();
        let ((send_out, sender_sees), (receive_out, receiver_sees)) = (progress(), progress());
        let (source, control) = (file.source(), sending.clone());
        let sent = tokio::spawn(async move { send(near, source, &Threads::default(), control, send_out).await });
        let (store, control) = (disk.store(&offer), receiving.clone());
        let landed = tokio::spawn(async move { receive(far, store, offer.facts(), &Threads::default(), control, receive_out).await });
        Self { file, disk, sending, receiving, sent, landed, sender_sees, receiver_sees }
    }

    /// Lets go of both and pauses `control` again once something has been written.
    async fn stop_half_way(&mut self, control: &Control) {
        for (control, sees) in [(&self.sending, &mut self.sender_sees), (&self.receiving, &mut self.receiver_sees)] {
            sees.wait_for(|progress| progress.state == State::Paused).await.unwrap();
            // One block under way, so that a pause meets the middle.
            control.set_window(16);
            control.go_on();
        }
        until(|| self.file.read_to() >= 200).await;
        control.pause();
        // What was under way when the pause began still arrives.
        for _ in 0..500 {
            tokio::task::yield_now().await;
        }
    }

    async fn lands(self) {
        assert_eq!(self.landed.await.unwrap().unwrap().name, "a.bin");
        assert_eq!(self.sent.await.unwrap().unwrap(), Sent { size: self.file.bytes().len() as u64 });
        assert_eq!(self.disk.landed()[0].1, self.file.bytes());
        for sees in [self.sender_sees, self.receiver_sees] {
            let size = self.file.bytes().len() as u64;
            assert_eq!(*sees.borrow(), Progress { held: size, size, state: State::Done });
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_pause_of_either_side_lasts_as_long_as_it_likes() {
    for receiver_pauses in [true, false] {
        let clock = Clock::stopped();
        let mut pair = Pair::paused(5000);
        let control = if receiver_pauses { pair.receiving.clone() } else { pair.sending.clone() };
        pair.stop_half_way(&control).await;
        // What stands still is soon held, and the caller sees the same number.
        let everywhere = || {
            let (read, held) = (pair.file.read_to(), pair.disk.held(id(1)).len() as u64);
            (read == held && pair.receiver_sees.borrow().held == held).then_some(read)
        };
        while everywhere().is_none() {
            clock.pass(Duration::from_secs(1)).await;
        }
        let read = pair.file.read_to();
        assert!((200..1000).contains(&read), "{read}");
        clock.pass(Duration::from_secs(3600)).await;
        // A thread that was slow may have brought the one block that was under way, and that is all.
        assert!(everywhere().is_some_and(|now| now <= read + 16), "nothing moves in a pause");
        assert!(!pair.sent.is_finished() && !pair.landed.is_finished());
        let sees = if receiver_pauses { &pair.receiver_sees } else { &pair.sender_sees };
        assert_eq!(sees.borrow().state, State::Paused);
        control.go_on();
        pair.lands().await;
    }
}

#[tokio::test(start_paused = true)]
async fn either_side_cancels_both_also_in_a_pause() {
    for receiver_cancels in [true, false] {
        for in_a_pause in [true, false] {
            let clock = Clock::stopped();
            let mut pair = Pair::paused(100_000);
            let control = if receiver_cancels { pair.receiving.clone() } else { pair.sending.clone() };
            pair.stop_half_way(&control).await;
            while pair.disk.held(id(1)).is_empty() {
                clock.pass(Duration::from_secs(1)).await;
            }
            if !in_a_pause {
                control.go_on();
            }
            control.cancel();
            let (sent, landed) = (pair.sent.await.unwrap().unwrap_err(), pair.landed.await.unwrap().unwrap_err());
            let (sender, receiver) = if receiver_cancels { (Side::There, Side::Here) } else { (Side::Here, Side::There) };
            assert_eq!(sent, Ended::Stopped { why: Why::Cancelled, by: sender, detail: None });
            assert_eq!(landed, Ended::Stopped { why: Why::Cancelled, by: receiver, detail: None });
            assert!(!sent.worth_another_try());
            assert!(pair.disk.held(id(1)).is_empty() && pair.disk.landed().is_empty(), "what was cancelled leaves nothing");
        }
    }
}

/// How long it takes until the side at the other end of `hand` gives up and closes, without a word.
async fn closes_after(clock: &Clock, hand: &mut Hand) -> Duration {
    let start = Instant::now();
    tokio::select! {
        heard = hand.hear() => assert_eq!(heard, None),
        () = clock.pass(Duration::from_secs(100)) => panic!("nobody waits for ever"),
    }
    start.elapsed()
}

async fn is_broken<T: std::fmt::Debug>(ended: JoinHandle<Result<T, Ended>>) {
    let ended = ended.await.unwrap().unwrap_err();
    assert!(matches!(ended, Ended::Broken(_)), "{ended}");
}

fn sends(file: &MemoryFile, stream: tokio::io::DuplexStream) -> JoinHandle<Result<Sent, Ended>> {
    let source = file.source();
    tokio::spawn(async move { send(stream, source, &Threads::default(), small_control(), progress().0).await })
}

fn receives(disk: &Disk, file: &MemoryFile, stream: tokio::io::DuplexStream) -> JoinHandle<Result<Landed, Ended>> {
    let offer = file.offer(id(1), "a.bin");
    let store = disk.store(&offer);
    tokio::spawn(async move { receive(stream, store, offer.facts(), &Threads::default(), small_control(), progress().0).await })
}

const SILENCE: std::ops::RangeInclusive<Duration> = Duration::from_secs(44)..=Duration::from_secs(46);
const ONE_STEP: std::ops::RangeInclusive<Duration> = Duration::from_secs(14)..=Duration::from_secs(16);

/// A receiver that has given up closes when its job has put away what it holds, for which it waits fifteen seconds more at most. The
/// job's thread does not live by this clock, so a slow machine may let any part of them pass.
fn with_the_job(ends: &std::ops::RangeInclusive<Duration>) -> std::ops::RangeInclusive<Duration> {
    *ends.start()..=*ends.end() + Duration::from_secs(15)
}

#[tokio::test(start_paused = true)]
async fn a_sender_does_not_wait_for_a_peer_that_says_nothing() {
    let (clock, file) = (Clock::stopped(), MemoryFile::new(noise(1, 1000)));

    // It connects and that is all.
    let (near, far) = tokio::io::duplex(1 << 16);
    let (sent, mut far) = (sends(&file, near), Hand(far));
    far.expect(2).await;
    assert!(ONE_STEP.contains(&closes_after(&clock, &mut far).await));
    is_broken(sent).await;

    // `Alive` is no answer to `Source`.
    let (near, far) = tokio::io::duplex(1 << 16);
    let (sent, mut far) = (sends(&file, near), Hand(far));
    far.expect(2).await;
    clock.pass(Duration::from_secs(10)).await;
    far.say(Frame::Alive).await;
    assert!(closes_after(&clock, &mut far).await <= Duration::from_secs(6));
    is_broken(sent).await;

    // It falls silent among the bytes.
    let (near, far) = tokio::io::duplex(1 << 16);
    let (sent, mut far) = (sends(&file, near), Hand(far));
    far.expect(2).await;
    far.say(Frame::Resume(Resume { from: 0, tail: None })).await;
    far.expect(4).await;
    far.say(Frame::Allow(16)).await;
    far.expect(6).await;
    assert!(SILENCE.contains(&closes_after(&clock, &mut far).await));
    is_broken(sent).await;
}

#[tokio::test(start_paused = true)]
async fn a_receiver_does_not_wait_for_a_peer_that_says_nothing_and_keeps_what_it_got() {
    let (clock, file, disk) = (Clock::stopped(), MemoryFile::new(noise(1, 1000)), Disk::new());

    let (mut near, far) = tokio::io::duplex(1 << 16);
    let opened = tokio::spawn(async move { read_open(&mut near).await });
    assert!(ONE_STEP.contains(&closes_after(&clock, &mut Hand(far)).await));
    is_broken(opened).await;

    let (near, far) = tokio::io::duplex(1 << 16);
    let landed = receives(&disk, &file, near);
    let took = closes_after(&clock, &mut Hand(far)).await;
    assert!(with_the_job(&ONE_STEP).contains(&took), "{took:?}");
    is_broken(landed).await;

    let (near, far) = tokio::io::duplex(1 << 16);
    let (landed, mut far) = (receives(&disk, &file, near), Hand(far));
    far.say(Frame::Source(file.facts())).await;
    far.expect(3).await;
    far.say(Frame::Ready).await;
    assert_eq!(far.allowed().await, 48);
    far.say(Frame::Data { at: 0, bytes: file.bytes()[..48].to_vec() }).await;
    assert_eq!(far.allowed().await, 96);
    let took = closes_after(&clock, &mut far).await;
    assert!(with_the_job(&SILENCE).contains(&took), "{took:?}");
    is_broken(landed).await;
    assert_eq!(disk.held(id(1)), file.bytes()[..48]);
}

/// A side that has nothing to say says so, and hears the same, for as long as both like.
#[tokio::test(start_paused = true)]
async fn alive_goes_out_after_fifteen_seconds_of_saying_nothing() {
    let (clock, file, disk) = (Clock::stopped(), MemoryFile::new(noise(1, 1000)), Disk::new());
    let (near, far) = tokio::io::duplex(1 << 16);
    let (landed, mut far) = (receives(&disk, &file, near), Hand(far));
    far.say(Frame::Source(file.facts())).await;
    far.expect(3).await;
    far.say(Frame::Ready).await;
    assert_eq!(far.allowed().await, 48);
    for _ in 0..20 {
        use tokio::io::AsyncReadExt as _;
        let mut frame = [0; 5];
        let start = Instant::now();
        tokio::select! {
            read = far.0.read_exact(&mut frame) => { read.unwrap(); }
            () = clock.pass(Duration::from_secs(20)) => panic!("not a word"),
        }
        assert_eq!(frame, [9, 0, 0, 0, 0]);
        assert!((14..=16).contains(&start.elapsed().as_secs()), "{:?}", start.elapsed());
        far.say(Frame::Alive).await;
    }
    drop(far);
    assert!(landed.await.unwrap().unwrap_err().worth_another_try());
}

/// A source on a disk that has to wake up first: every read waits for the test.
struct Slow {
    file: Box<dyn Source>,
    is_asked: Arc<AtomicBool>,
    gate: Mutex<mpsc::Receiver<()>>,
}

impl Source for Slow {
    fn facts(&mut self) -> io::Result<Facts> {
        self.file.facts()
    }

    fn read_at(&mut self, at: u64, into: &mut [u8]) -> io::Result<usize> {
        self.is_asked.store(true, Ordering::SeqCst);
        // A gate that is gone is open.
        let _ = self.gate.lock().unwrap().recv();
        self.file.read_at(at, into)
    }
}

#[tokio::test(start_paused = true)]
async fn a_sender_may_take_long_to_read_the_last_piece() {
    let (clock, file, disk) = (Clock::stopped(), MemoryFile::new(noise(1, 1000)), Disk::new());
    let (near, far) = tokio::io::duplex(1 << 16);
    let (landed, mut far) = (receives(&disk, &file, near), Hand(far));
    far.say(Frame::Source(file.facts())).await;
    far.expect(3).await;
    far.say(Frame::Ready).await;
    assert_eq!(far.allowed().await, 48);
    far.say(Frame::Data { at: 0, bytes: file.bytes()[..48].to_vec() }).await;
    far.allowed().await;
    drop(far);
    landed.await.unwrap().unwrap_err();

    let (near, far) = tokio::io::duplex(1 << 16);
    let (open_gate, gate) = mpsc::channel();
    let is_asked = Arc::new(AtomicBool::new(false));
    let source = Box::new(Slow { file: file.source(), is_asked: is_asked.clone(), gate: Mutex::new(gate) });
    let sent = tokio::spawn(async move { send(near, source, &Threads::default(), small_control(), progress().0).await });
    let landed = receives(&disk, &file, far);
    until(|| is_asked.load(Ordering::SeqCst)).await;
    clock.pass(Duration::from_secs(300)).await;
    assert!(!sent.is_finished() && !landed.is_finished(), "both sides said that they were there");
    drop(open_gate);
    assert_eq!(landed.await.unwrap().unwrap().name, "a.bin");
    sent.await.unwrap().unwrap();
    assert_eq!(disk.begun(), [0, 48]);
}

#[tokio::test(start_paused = true)]
async fn progress_changes_with_the_state_and_else_four_times_a_second() {
    let (clock, file, disk) = (Clock::stopped(), MemoryFile::new(noise(1, 1000)), Disk::new());
    let offer = file.offer(id(1), "a.bin");
    let (near, far) = tokio::io::duplex(1 << 16);
    let (out, mut sees) = progress();
    let store = disk.store(&offer);
    let landed = tokio::spawn(async move { receive(near, store, offer.facts(), &Threads::default(), small_control(), out).await });
    let mut far = Hand(far);
    far.say(Frame::Source(file.facts())).await;
    far.expect(3).await;
    far.say(Frame::Ready).await;
    let mut allowed = far.allowed().await;
    assert_eq!(*sees.borrow_and_update(), Progress { held: 0, size: 1000, state: State::Moving });
    // Thirty blocks in no time at all.
    for at in (0..480).step_by(16) {
        while allowed < at as u64 + 16 {
            allowed = far.allowed().await;
        }
        far.say(Frame::Data { at: at as u64, bytes: file.bytes()[at..at + 16].to_vec() }).await;
    }
    while allowed < 480 + 48 {
        allowed = far.allowed().await;
    }
    assert!(!sees.has_changed().unwrap(), "nobody sees more than four pictures a second");
    clock.pass(Duration::from_millis(250)).await;
    assert!(sees.has_changed().unwrap());
    assert_eq!(*sees.borrow_and_update(), Progress { held: 480, size: 1000, state: State::Moving });
    clock.pass(Duration::from_secs(2)).await;
    assert!(!sees.has_changed().unwrap(), "what stands still is no news");
    drop(far);
    landed.await.unwrap().unwrap_err();
    assert_eq!(disk.held(id(1)), file.bytes()[..480]);
}

/// The last piece both sides compare is the end of what is held, as long as the measure says.
#[tokio::test(start_paused = true)]
async fn a_receiver_that_goes_on_shows_its_last_piece() {
    let (_clock, file, disk) = (Clock::stopped(), MemoryFile::new(noise(1, 1000)), Disk::new());
    let mut store = disk.store(&file.offer(id(1), "a.bin"));
    store.begin(&file.facts(), 0).unwrap();
    store.write(0, &file.bytes()[..100]).unwrap();
    store.checkpoint(100).unwrap();
    let (near, far) = tokio::io::duplex(1 << 16);
    let (landed, mut far) = (receives(&disk, &file, near), Hand(far));
    far.say(Frame::Source(file.facts())).await;
    let resume: Resume = serde_json::from_slice(&far.expect(3).await).unwrap();
    assert_eq!(resume, Resume { from: 100, tail: Some(Tail { length: 24, sha256: Sha::of(&file.bytes()[76..100]) }) });
    drop(far);
    landed.await.unwrap().unwrap_err();
    assert_eq!(disk.held(id(1)).len(), 100, "a try that does not get as far as the bytes costs none");
}
