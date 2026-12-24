//! Ends that do not keep to the rules, played by hand.

use mixdog_parcel::Ended;
use mixdog_parcel::Facts;
use mixdog_parcel::Landed;
use mixdog_parcel::SIZE_END;
use mixdog_parcel::Sent;
use mixdog_parcel::Side;
use mixdog_parcel::Stamp;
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

use crate::support::Hand;
use crate::support::Noise;
use crate::support::id;
use crate::support::noise;
use crate::support::progress;
use crate::support::small_control;

/// Longer than anything said in these tests, so that a hand never waits for the other side to read.
const PIPE: usize = 1 << 20;

/// A receiver of `size` bytes against `sender`, which hears that it broke the rules.
async fn receiver_against(size: usize, sender: impl AsyncFnOnce(&mut Hand, &MemoryFile)) -> Disk {
    let (file, disk) = (MemoryFile::new(noise(1, size)), Disk::new());
    let offer = file.offer(id(1), "a.bin");
    let (near, far) = tokio::io::duplex(PIPE);
    let threads = Threads::default();
    let mut hand = Hand(far);
    let (landed, ()) = tokio::join!(receive(near, disk.store(&offer), offer.facts(), &threads, small_control(), progress().0), async {
        sender(&mut hand, &file).await;
        assert_eq!(hand.stopped().await, "protocol");
        drop(hand);
    });
    is_a_lie(&landed);
    assert!(disk.landed().is_empty());
    assert!(file.bytes().starts_with(&disk.held(id(1))), "a lie does not get into the file");
    disk
}

/// A sender against `receiver`, which hears that it broke the rules.
async fn sender_against(size: usize, receiver: impl AsyncFnOnce(&mut Hand, &MemoryFile)) {
    let file = MemoryFile::new(noise(1, size));
    let (near, far) = tokio::io::duplex(PIPE);
    let threads = Threads::default();
    let mut hand = Hand(far);
    let (sent, ()) = tokio::join!(send(near, file.source(), &threads, small_control(), progress().0), async {
        hand.expect(2).await;
        receiver(&mut hand, &file).await;
        assert_eq!(hand.stopped().await, "protocol");
        drop(hand);
    });
    is_a_lie(&sent);
}

fn is_a_lie<T: std::fmt::Debug>(ended: &Result<T, Ended>) {
    assert!(matches!(ended, Err(Ended::Stopped { why: Why::Protocol, by: Side::Here, .. })), "{ended:?}");
}

/// The first steps of an honest sender; the receiver has allowed 48 bytes after them.
async fn up_to_the_bytes(hand: &mut Hand, file: &MemoryFile) {
    hand.say(Frame::Source(file.facts())).await;
    hand.expect(3).await;
    hand.say(Frame::Ready).await;
    assert_eq!(hand.allowed().await, 48);
}

fn data(file: &MemoryFile, at: usize, length: usize) -> Frame {
    Frame::Data { at: at as u64, bytes: file.bytes()[at..at + length].to_vec() }
}

#[tokio::test]
async fn a_receiver_takes_only_the_bytes_that_are_due() {
    // More than was allowed, in one piece and in several.
    receiver_against(100, async |hand, file| {
        up_to_the_bytes(hand, file).await;
        hand.say(data(file, 0, 49)).await;
    })
    .await;
    let disk = receiver_against(1000, async |hand, file| {
        up_to_the_bytes(hand, file).await;
        hand.say(data(file, 0, 48)).await;
        hand.say(data(file, 48, 48)).await;
        hand.say(data(file, 96, 48)).await;
        hand.say(data(file, 144, 100)).await;
    })
    .await;
    assert!(disk.held(id(1)).len() >= 48, "what came before the lie is as good as ever");
    // Not where the last ones ended: a gap, and once more.
    for at in [17, 15, 0] {
        receiver_against(100, async |hand, file| {
            up_to_the_bytes(hand, file).await;
            hand.say(data(file, 0, 16)).await;
            hand.say(data(file, at, 16)).await;
        })
        .await;
    }
    // At the end of all numbers.
    receiver_against(100, async |hand, file| {
        up_to_the_bytes(hand, file).await;
        hand.say(Frame::Data { at: u64::MAX, bytes: vec![1; 16] }).await;
    })
    .await;
    // Before anything was allowed.
    receiver_against(100, async |hand, file| {
        hand.say(Frame::Source(file.facts())).await;
        hand.expect(3).await;
        hand.say(data(file, 0, 16)).await;
    })
    .await;
}

#[tokio::test]
async fn a_receiver_does_not_name_a_file_that_is_not_whole() {
    receiver_against(100, async |hand, file| {
        up_to_the_bytes(hand, file).await;
        hand.say(data(file, 0, 48)).await;
        hand.say(Frame::End).await;
    })
    .await;
    receiver_against(100, async |hand, file| {
        hand.say(Frame::Source(file.facts())).await;
        hand.expect(3).await;
        hand.say(Frame::Ready).await;
        hand.say(Frame::End).await;
    })
    .await;
}

#[tokio::test]
async fn a_receiver_keeps_the_order_of_the_steps() {
    let sha = Sha::of(b"");
    for frame in [
        Frame::Ready,
        Frame::End,
        Frame::Done,
        Frame::Allow(1),
        Frame::Resume(Resume { from: 0, tail: Some(Tail { length: 1, sha256: sha }) }),
        Frame::Source(Facts { size: SIZE_END, stamp: Stamp::new("1").unwrap() }),
        Frame::Source(Facts { size: u64::MAX, stamp: Stamp::new("1").unwrap() }),
    ] {
        receiver_against(100, async |hand, _| hand.say(frame).await).await;
    }
    receiver_against(100, async |hand, file| {
        up_to_the_bytes(hand, file).await;
        hand.say(Frame::Source(file.facts())).await;
    })
    .await;
}

/// The length alone ends it: the bytes it announces never come, and nobody waits for them or makes room.
#[tokio::test]
async fn a_frame_of_four_gigabytes_is_no_frame() {
    for kind in [2, 6, 10, 77] {
        receiver_against(100, async |hand, _| hand.say_bytes(&[kind, 0xff, 0xff, 0xff, 0xff]).await).await;
        sender_against(100, async |hand, _| hand.say_bytes(&[kind, 0xff, 0xff, 0xff, 0xff]).await).await;
    }
    let (mut near, far) = tokio::io::duplex(PIPE);
    Hand(far).say_bytes(&[1, 0xff, 0xff, 0xff, 0xff]).await;
    is_a_lie(&read_open(&mut near).await);
}

async fn go_on_from(hand: &mut Hand, from: u64, tail: Option<Tail>) {
    hand.say(Frame::Resume(Resume { from, tail })).await;
}

#[tokio::test]
async fn a_sender_goes_on_only_where_something_can_be_held() {
    let tail = |length| Some(Tail { length, sha256: Sha::of(b"") });
    for (from, tail) in [(101, tail(1)), (u64::MAX, tail(1)), (101, None), (50, None), (50, tail(0)), (50, tail(51)), (0, tail(1)), (0, tail(0))] {
        sender_against(100, async |hand, _| go_on_from(hand, from, tail).await).await;
    }
    // Longer than a last piece may be, although that much could be held.
    let most = 1024 * 1024;
    sender_against(most + 10, async |hand, _| go_on_from(hand, most as u64 + 5, tail(most as u64 + 1)).await).await;
}

#[tokio::test]
async fn a_sender_is_not_told_less_than_before() {
    sender_against(100, async |hand, _| {
        go_on_from(hand, 0, None).await;
        hand.expect(4).await;
        hand.say(Frame::Allow(32)).await;
        hand.say(Frame::Allow(31)).await;
    })
    .await;
    // Below where it goes on counts as less, too.
    sender_against(100, async |hand, file| {
        go_on_from(hand, 50, Some(Tail { length: 50, sha256: Sha::of(&file.bytes()[..50]) })).await;
        hand.expect(4).await;
        hand.say(Frame::Allow(49)).await;
    })
    .await;
}

/// Allowed everything by a receiver that reads nothing, a sender would have the whole file in memory.
#[tokio::test]
async fn a_sender_reads_ahead_no_more_than_a_few_blocks() {
    let (file, threads) = (MemoryFile::new(noise(1, 1_000_000)), Threads::default());
    let (near, far) = tokio::io::duplex(1 << 10);
    let mut hand = Hand(far);
    let (sent, ()) = tokio::join!(send(near, file.source(), &threads, small_control(), progress().0), async {
        hand.expect(2).await;
        go_on_from(&mut hand, 0, None).await;
        hand.expect(4).await;
        hand.say(Frame::Allow(u64::MAX)).await;
        mixdog_rt::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!((500..1024).contains(&file.read_to()), "the line is full, and three blocks wait behind it: {}", file.read_to());
        drop(hand);
    });
    assert!(sent.unwrap_err().worth_another_try());
}

#[tokio::test]
async fn a_sender_keeps_the_order_of_the_steps() {
    for frame in [Frame::Allow(10), Frame::Ready, Frame::End, Frame::Data { at: 0, bytes: vec![1] }] {
        sender_against(100, async |hand, _| hand.say(frame).await).await;
    }
    // `Done` before the last byte is a file nobody has.
    sender_against(100, async |hand, _| {
        go_on_from(hand, 0, None).await;
        hand.expect(4).await;
        hand.say(Frame::Done).await;
    })
    .await;
}

/// An honest sender of a later version may cut its bytes as it likes.
#[tokio::test]
async fn a_file_may_come_byte_by_byte() {
    let (file, disk, threads) = (MemoryFile::new(noise(1, 300)), Disk::new(), Threads::default());
    let offer = file.offer(id(1), "a.bin");
    let (near, far) = tokio::io::duplex(PIPE);
    let mut hand = Hand(far);
    let (landed, ()) = tokio::join!(receive(near, disk.store(&offer), offer.facts(), &threads, small_control(), progress().0), async {
        up_to_the_bytes(&mut hand, &file).await;
        let mut allowed = 48;
        for at in 0..300 {
            while allowed <= at as u64 {
                allowed = hand.allowed().await;
            }
            hand.say(data(&file, at, 1)).await;
        }
        hand.say(Frame::End).await;
        while let Some((kind, _)) = hand.hear().await {
            assert!(kind == 5 || kind == 8);
            if kind == 8 {
                break;
            }
        }
        drop(hand);
    });
    landed.unwrap();
    assert_eq!(disk.landed()[0].1, file.bytes());
}

/// One to three small damages: a bit or a byte that changed, one that is missing, or one too many.
fn damaged(chance: &mut Noise, mut bytes: Vec<u8>) -> Vec<u8> {
    for _ in 0..=chance.below(3) {
        let at = chance.below(bytes.len());
        match chance.below(4) {
            0 => bytes[at] = chance.next() as u8,
            1 => bytes[at] ^= 1 << chance.below(8),
            2 if bytes.len() > 1 => {
                bytes.remove(at);
            }
            _ => bytes.insert(at, chance.next() as u8),
        }
    }
    bytes
}

/// An honest side up to one of its steps. From there on everything it would have said comes at once and damaged, and then nothing.
/// A step is a frame and the kind of the answer to wait for. Says what the other side said last.
async fn honest_up_to(chance: &mut Noise, mut hand: Hand, steps: &[(Frame, Option<u8>)], damage: usize) -> Option<u8> {
    for (frame, answer) in &steps[..damage] {
        hand.say(frame.clone()).await;
        while let Some(answer) = answer
            && hand.hear().await.expect("an honest side gets its answer").0 != *answer
        {}
    }
    let rest: Vec<u8> = steps[damage..].iter().flat_map(|(frame, _)| frame.clone().to_bytes()).collect();
    if !rest.is_empty() {
        hand.say_bytes(&damaged(chance, rest)).await;
    }
    tokio::io::AsyncWriteExt::shutdown(&mut hand.0).await.unwrap();
    let mut last = None;
    while let Some((kind, _)) = hand.hear().await {
        last = Some(kind);
    }
    last
}

/// Whatever comes, each end ends in an error or with the whole file, and none in a panic. A byte of the file that changed on the
/// way is not this crate's to notice: the stream is secured.
#[tokio::test]
async fn garbage_never_panics_and_never_lands_half() {
    let mut chance = Noise::new(7);
    let file = MemoryFile::new(noise(1, 100));
    let mut bytes = vec![(Frame::Source(file.facts()), Some(3)), (Frame::Ready, Some(5))];
    bytes.extend((0..6).map(|at| (data(&file, at * 16, 16), None)));
    bytes.extend([(data(&file, 96, 4), None), (Frame::End, Some(8))]);
    let answers = [(Frame::Resume(Resume { from: 0, tail: None }), Some(4)), (Frame::Allow(48), None), (Frame::Allow(100), Some(7)), (Frame::Done, None)];
    let (mut landed_whole, mut was_sent, mut ended) = (0, 0, 0);
    for _ in 0..400 {
        let (near, far) = tokio::io::duplex(PIPE);
        let (disk, threads, control) = (Disk::new(), Threads::default(), small_control());
        control.set_window(100);
        let offer = file.offer(id(1), "a.bin");
        let damage = chance.below(bytes.len() + 1);
        let receive = receive(near, disk.store(&offer), offer.facts(), &threads, control, progress().0);
        let (landed, last): (Result<Landed, Ended>, _) = tokio::join!(receive, honest_up_to(&mut chance, Hand(far), &bytes, damage));
        match landed {
            Ok(_) => {
                landed_whole += 1;
                assert_eq!(disk.landed()[0].1.len(), 100);
            }
            Err(error) => {
                ended += 1;
                assert!(disk.landed().is_empty() && damage < bytes.len(), "{error}");
                assert!(last == Some(10) || error.why().is_none() || matches!(error, Ended::Stopped { by: Side::There, .. }), "{error}, {last:?}");
            }
        }

        let (near, far) = tokio::io::duplex(PIPE);
        let damage = chance.below(answers.len() + 1);
        let send = send(near, file.source(), &threads, small_control(), progress().0);
        let hand = async {
            let mut hand = Hand(far);
            hand.expect(2).await;
            honest_up_to(&mut chance, hand, &answers, damage).await
        };
        let (sent, _): (Result<Sent, Ended>, _) = tokio::join!(send, hand);
        assert!(sent.is_ok() || damage < answers.len(), "{sent:?}");
        was_sent += usize::from(sent.is_ok());
        ended += usize::from(sent.is_err());
    }
    println!("{landed_whole} landed, {was_sent} were sent, {ended} ended");
    assert!(landed_whole > 30 && was_sent > 30 && ended > 300);
}
