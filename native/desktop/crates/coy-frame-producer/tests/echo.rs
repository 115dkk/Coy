use coy_frame_channel::{Damage, FrameReader, InputEvent};
use std::process::{self, Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn ping_echo_names_the_next_publication() {
    let name = format!("S2-echo-{}", process::id());
    let child = Command::new(env!("CARGO_BIN_EXE_coy-frame-producer"))
        .args(["--name", &name, "--frames", "5", "--fps", "5", "--width", "160", "--height", "90", "--scale", "2"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut reader = loop {
        if let Ok(reader) = FrameReader::open(&std::env::temp_dir(), &name) {
            break reader;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    };
    reader.send_input(&InputEvent::Ping { sent_at_micros: 123 }).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let line = stdout.lines().find(|line| line.starts_with("ping ")).unwrap();
    let echoed: u64 = line.strip_prefix("ping 123 echoed in frame ").unwrap().parse().unwrap();
    let frame = reader.latest().unwrap();
    assert!((1..=frame.seq).contains(&echoed));
    assert_eq!((frame.width, frame.height, frame.seq), (320, 180, 5));
    assert_eq!(frame.damage, Damage::default());
    assert!(frame.bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    assert!(stdout.contains(" input=1 dropped_input=0"));
}
