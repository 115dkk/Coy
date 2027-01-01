// SPDX-License-Identifier: Apache-2.0

use super::*;
use std::sync::mpsc::{Receiver, Sender};

const WAIT: Duration = Duration::from_secs(2);

struct Fake {
    next: Receiver<Vec<i16>>,
    reading: Sender<()>,
}

impl Source for Fake {
    fn read(&mut self, packet: &mut Vec<i16>) -> Result<(), Trouble> {
        self.reading.send(()).unwrap();
        *packet = self.next.recv().map_err(|_| Trouble::NoMicrophone)?;
        Ok(())
    }
}

fn begin(first: Vec<i16>, limit: Duration) -> (Take, Sender<Vec<i16>>, Receiver<()>) {
    let (send, next) = mpsc::channel();
    let (reading, reads) = mpsc::channel();
    send.send(first).unwrap();
    let take = start_with(limit, WAIT, || Ok(Fake { next, reading })).unwrap();
    reads.recv_timeout(WAIT).unwrap();
    (take, send, reads)
}

#[test]
fn clips_at_exact_limit_and_releases_the_source_without_finish() {
    let (take, send, reads) = begin(vec![0; 320], Duration::from_millis(21));
    assert!(!take.is_full());
    assert_eq!(take.length(), Duration::from_millis(20));
    send.send(vec![100; 320]).unwrap();
    reads.recv_timeout(WAIT).unwrap();
    assert_eq!(reads.recv_timeout(WAIT), Err(mpsc::RecvTimeoutError::Disconnected));
    assert!(take.is_full());
    assert_eq!(take.has_failed(), None);
    let recording = take.finish();
    assert_eq!(recording.length(), Duration::from_millis(21));
    assert_eq!(&recording.0[320..], &[100; 16]);
}

#[test]
fn meter_attacks_faster_than_it_falls_and_keeps_speech_before_silence() {
    let (take, send, reads) = begin(vec![0; 320], WAIT);
    reads.recv_timeout(WAIT).unwrap();
    assert_eq!(take.level(), 0.0);
    send.send(vec![i16::MIN; 320]).unwrap();
    reads.recv_timeout(WAIT).unwrap();
    let high = take.level();
    assert!((0.5..=1.0).contains(&high));
    send.send(vec![0; 320]).unwrap();
    reads.recv_timeout(WAIT).unwrap();
    assert!((high * 0.8..high).contains(&take.level()));
    assert!(!take.finish().is_silent());
}

#[test]
fn silence_includes_a_little_noise() {
    let (take, _send, _reads) = begin(vec![12; 320], Duration::from_millis(20));
    assert!(take.finish().is_silent());
}

#[test]
fn wav_describes_its_samples_and_preserves_their_sign_and_order() {
    let (take, _send, _reads) = begin(vec![i16::MIN, 0x1234, -1], duration(3));
    let wav = take.finish().into_wav();
    assert_eq!(wav, b"RIFF\x2a\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\x06\0\0\0\0\x80\x34\x12\xff\xff");
}

#[test]
fn device_loss_after_the_first_packet_keeps_the_partial_take() {
    let (take, send, reads) = begin(vec![123; 320], WAIT);
    drop(send);
    reads.recv_timeout(WAIT).unwrap();
    let deadline = std::time::Instant::now() + WAIT;
    while take.has_failed().is_none() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(take.has_failed(), Some(Trouble::NoMicrophone));
    assert!(!take.is_full());
    assert_eq!(take.finish().0, vec![123; 320]);
}

#[test]
fn drop_does_not_wait_for_the_read_or_start_another() {
    let (take, send, reads) = begin(vec![123; 320], WAIT);
    reads.recv_timeout(WAIT).unwrap();
    drop(take);
    send.send(vec![456; 320]).unwrap();
    assert_eq!(reads.recv_timeout(WAIT), Err(mpsc::RecvTimeoutError::Disconnected));
}

#[test]
fn failures_before_the_first_packet_are_returned_by_start() {
    assert!(matches!(start_with::<Fake>(WAIT, WAIT, || Err(Trouble::NotAllowed)), Err(Trouble::NotAllowed)));
    let (send, next) = mpsc::channel();
    drop(send);
    let (reading, _reads) = mpsc::channel();
    assert!(matches!(start_with(WAIT, WAIT, || Ok(Fake { next, reading })), Err(Trouble::NoMicrophone)));
}

#[test]
fn a_server_that_opens_late_never_gets_a_read() {
    let (send, next) = mpsc::channel();
    let (reading, reads) = mpsc::channel();
    let result = start_with(WAIT, Duration::from_millis(10), move || {
        next.recv().unwrap();
        Ok(Fake { next, reading })
    });
    assert!(matches!(result, Err(Trouble::NoSoundSystem)));
    send.send(vec![]).unwrap();
    assert_eq!(reads.recv_timeout(WAIT), Err(mpsc::RecvTimeoutError::Disconnected));
}

/// The one test that asks the real system: a computer with a microphone records, and one without says why in a name we know.
#[cfg(windows)]
#[test]
fn windows_records_or_says_why_it_cannot() {
    match start(Duration::from_millis(200)) {
        Ok(take) => {
            let until = std::time::Instant::now() + WAIT;
            while !take.is_full() && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(take.is_full(), "200 ms were recorded: {:?}", take.has_failed());
            assert_eq!(take.finish().into_wav().len(), 44 + 2 * 3200);
        }
        Err(Trouble::Other(why)) => panic!("a refusal that has no name: {why}"),
        Err(why) => println!("no microphone here: {why:?}"),
    }
}
