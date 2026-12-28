#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use coy_frame_channel::{ChannelError, Damage, FrameReader, FrameWriter, InputEvent::*};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use std::{env, fs, process, thread};

fn token() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!("S2_{}-{}", process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

fn pair() -> (FrameWriter, FrameReader) {
    let name = token();
    let writer = FrameWriter::create(&env::temp_dir(), &name, 67, 33).unwrap();
    (writer, FrameReader::open(&env::temp_dir(), &name).unwrap())
}

#[test]
fn round_trip_and_only_new_frames() {
    let (mut writer, mut reader) = pair();
    assert!(reader.latest().is_none());
    assert!(writer.publish(Damage::default()).is_err());
    let damage = Damage { x: 1, y: 2, width: 3, height: 4 };
    for seq in 1..=4 {
        let pixels = writer.frame_buffer(9, 7).unwrap();
        assert_eq!(pixels.len(), 9 * 7 * 4);
        pixels.fill(seq as u8);
        assert_eq!(writer.publish(damage).unwrap(), seq);
        let frame = reader.latest().unwrap();
        assert_eq!((frame.width, frame.height, frame.stride), (9, 7, 36));
        assert_eq!((frame.seq, frame.damage), (seq, damage));
        assert_eq!(frame.bgra, &[seq as u8; 9 * 7 * 4]);
        assert_eq!(frame.bgra.as_ptr() as usize % 64, 0);
        let produced = frame.produced_at_micros;
        assert!(produced <= reader.now_micros());
        assert!(reader.latest().is_none());
    }
    thread::sleep(Duration::from_millis(5));
    let silence = reader.writer_silence_micros();
    assert!(silence >= 4000);
    let before = writer.now_micros();
    writer.heartbeat();
    assert!(reader.writer_silence_micros() <= reader.now_micros().saturating_sub(before));
}

#[test]
fn held_frame_survives_reuse_of_other_slots() {
    let (mut writer, mut reader) = pair();
    writer.frame_buffer(67, 33).unwrap().fill(0x42);
    writer.publish(Damage::default()).unwrap();
    let held = reader.latest().unwrap().bgra;
    for _ in 0..1000 {
        writer.frame_buffer(67, 33).unwrap().fill(0xcc);
        writer.publish(Damage::default()).unwrap();
    }
    assert!(held.iter().all(|&b| b == 0x42));
    assert_eq!(reader.latest().unwrap().seq, 1001);
}

#[test]
fn concurrent_publication_never_tears() {
    const LAST: u64 = 12_000;
    let (mut writer, mut reader) = pair();
    let worker = thread::spawn(move || {
        for seq in 1..=LAST {
            let bytes = writer.frame_buffer(67, 33).unwrap();
            let (first, second) = bytes.split_at_mut(4100);
            first.fill(seq as u8);
            thread::yield_now();
            second.fill(!(seq as u8));
            writer.publish(Damage::default()).unwrap();
            if seq == 1 {
                let deadline = Instant::now() + Duration::from_secs(10);
                while writer.drain_input().is_empty() {
                    assert!(Instant::now() < deadline);
                    thread::yield_now();
                }
            }
        }
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut last = 0;
    while last < LAST {
        assert!(Instant::now() < deadline);
        if let Some(frame) = reader.latest() {
            assert!(frame.seq > last);
            last = frame.seq;
            assert!(frame.bgra[..4100].iter().all(|&b| b == last as u8));
            assert!(frame.bgra[4100..].iter().all(|&b| b == !(last as u8)));
            if last == 1 {
                reader.send_input(&ImeDismissed).unwrap();
            }
        } else {
            thread::yield_now();
        }
    }
    worker.join().unwrap();
}

#[test]
fn input_variants_and_utf8_boundaries() {
    let (mut writer, mut reader) = pair();
    let events = vec![
        PointerMove { x: -3.5, y: 8.25 },
        PointerDown { x: 1., y: 2., button: 2, clicks: 3 },
        PointerUp { x: 4., y: 9., button: 1 },
        Scroll { x: 3., y: 5., dx: -4.5, dy: 3.75 },
        KeyDown { key: "한".into(), text: Some("é🦀".into()), modifiers: 4 },
        KeyDown { key: "Enter".into(), text: None, modifiers: 2 },
        KeyDown { key: "".into(), text: Some(String::new()), modifiers: 0 },
        KeyUp { key: "Space".into(), modifiers: 1 },
        ImeUpdate { text: "안녕".into(), selection: Some((3, 6)) },
        ImeUpdate { text: String::new(), selection: None },
        ImeCommit { text: "こんにちは".into() },
        ImeDismissed,
        Resize { width: 2560, height: 1800, scale_milli: 2000 },
        Ping { sent_at_micros: u64::MAX - 4 },
        DialogEdit { id: u64::MAX - 1 },
    ];
    for event in &events {
        reader.send_input(event).unwrap();
    }
    assert_eq!(writer.drain_input(), events);
    assert!(writer.drain_input().is_empty());
    reader.send_input(&KeyDown { key: "字".repeat(67), text: Some("🦀".repeat(51)), modifiers: 7 }).unwrap();
    assert_eq!(writer.drain_input(), [KeyDown { key: "字".repeat(66), text: Some("🦀".repeat(50)), modifiers: 7 }]);
    reader.send_input(&ImeUpdate { text: "한".repeat(67), selection: Some((195, 201)) }).unwrap();
    assert_eq!(writer.drain_input(), [ImeUpdate { text: "한".repeat(66), selection: Some((195, 198)) }]);
}

#[test]
fn ring_full_drops_newest_and_wraps() {
    let (mut writer, mut reader) = pair();
    let long = KeyDown { key: "a".repeat(200), text: Some("b".repeat(200)), modifiers: 0 };
    let ping = |sent_at_micros| Ping { sent_at_micros };
    for n in 0..1023 {
        reader.send_input(&ping(n)).unwrap();
    }
    reader.send_input(&long).unwrap(); // only one record free
    assert_eq!(writer.dropped_input(), 1);
    assert_eq!(writer.drain_input(), (0..1023).map(ping).collect::<Vec<_>>());
    reader.send_input(&long).unwrap(); // spans physical end of ring
    assert_eq!(writer.drain_input(), [long]);
    for n in 0..1030 {
        reader.send_input(&ping(n)).unwrap();
    }
    assert_eq!(writer.dropped_input(), 7);
    assert_eq!(writer.drain_input(), (0..1024).map(ping).collect::<Vec<_>>());
}

#[test]
fn rejects_bad_names_and_dimensions() {
    let long = "a".repeat(65);
    for name in ["", "..", "../test", "a\\b", "a.b", "a b", "한", "a\0b", &long] {
        assert!(matches!(FrameWriter::create(&env::temp_dir(), name, 1, 1), Err(ChannelError::BadName(_))));
        assert!(matches!(FrameReader::open(&env::temp_dir(), name), Err(ChannelError::BadName(_))));
    }
    assert!(FrameWriter::create(&env::temp_dir(), &token(), u32::MAX, u32::MAX).is_err());
    let (mut writer, _) = pair();
    for (w, h) in [(68, 1), (1, 34), (u32::MAX, u32::MAX)] {
        assert!(matches!(writer.frame_buffer(w,h), Err(ChannelError::TooLarge { width, height }) if (width,height)==(w,h)));
    }
}

#[test]
fn unique_endpoints_permissions_and_cleanup() {
    let name = token();
    let path = env::temp_dir().join(format!("coy-frames-{name}"));
    let writer = FrameWriter::create(&env::temp_dir(), &name, 3, 1).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().len(), 4096 + 3 * 64 + 1024 * 256);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert!(FrameWriter::create(&env::temp_dir(), &name, 1, 1).is_err());
    let reader = FrameReader::open(&env::temp_dir(), &name).unwrap();
    assert!(FrameReader::open(&env::temp_dir(), &name).is_err());
    drop(reader);
    drop(FrameReader::open(&env::temp_dir(), &name).unwrap());
    drop(writer);
    assert!(!path.exists());
}

#[test]
fn malformed_file_is_rejected() {
    let name = token();
    let path = env::temp_dir().join(format!("coy-frames-{name}"));
    let file = fs::File::create_new(&path).unwrap();
    for len in [32, 4096] {
        file.set_len(len).unwrap();
        assert!(matches!(FrameReader::open(&env::temp_dir(), &name), Err(ChannelError::BadLayout(_))));
    }
    drop(file);
    fs::remove_file(path).unwrap();
}

/// An engine that a page has taken over may put anything into its folder.
#[cfg(unix)]
#[test]
fn the_reader_opens_a_file_and_no_link_or_pipe() {
    let folder = env::temp_dir();
    let (theirs, link, pipe) = (token(), token(), token());
    let _theirs = FrameWriter::create(&folder, &theirs, 3, 1).unwrap();
    let path = |name: &str| folder.join(format!("coy-frames-{name}"));
    std::os::unix::fs::symlink(path(&theirs), path(&link)).unwrap();
    assert!(process::Command::new("mkfifo").arg(path(&pipe)).status().unwrap().success());
    for name in [&link, &pipe] {
        assert!(matches!(FrameReader::open(&folder, name), Err(ChannelError::Io(_))));
        fs::remove_file(path(name)).unwrap();
    }
    assert!(FrameReader::open(&folder, &theirs).is_ok());
}

#[test]
fn cross_process() {
    const ENV: &str = "COY_S2_TEST_CHILD_NAME";
    let ping = Ping { sent_at_micros: 12345 };
    if let Ok(name) = env::var(ENV) {
        let mut writer = FrameWriter::create(&env::temp_dir(), &name, 11, 17).unwrap();
        writer.frame_buffer(11, 17).unwrap().fill(77);
        writer.publish(Damage::default()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let events = writer.drain_input();
            if !events.is_empty() {
                assert_eq!(events, [ping]);
                return;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
    }
    let name = token();
    let mut child = process::Command::new(env::current_exe().unwrap()).args(["--exact", "cross_process"]).env(ENV, &name).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut reader = loop {
        if let Ok(reader) = FrameReader::open(&env::temp_dir(), &name) {
            break reader;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(1));
    };
    loop {
        if let Some(frame) = reader.latest() {
            assert_eq!(frame.bgra, &[77; 11 * 17 * 4]);
            break;
        }
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    reader.send_input(&ping).unwrap();
    drop(reader);
    assert!(child.wait().unwrap().success());
}

/// On a full disk a write to a part of the file that has no room yet ends the program that writes. That must not be the desktop.
#[cfg(unix)]
#[test]
fn what_the_reader_writes_to_has_its_room_from_the_start() {
    use std::os::unix::fs::MetadataExt;
    let name = token();
    let _writer = FrameWriter::create(&env::temp_dir(), &name, 3840, 2400).unwrap();
    let room = fs::metadata(env::temp_dir().join(format!("coy-frames-{name}"))).unwrap().blocks() * 512;
    // The header and the ring, and nothing yet of the hundred megabytes for frames.
    assert!((4096 + 1024 * 256..1_000_000).contains(&room), "{room}");
}
