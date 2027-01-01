// SPDX-License-Identifier: Apache-2.0

//! Record three seconds to a WAV file for checking the device: `cargo run -p coy-microphone --example record -- take.wav`.
//! Only this example saves audio; the desktop passes the bytes directly to the core.

use std::time::{Duration, Instant};

fn main() -> Result<(), String> {
    let path = std::env::args_os().nth(1).ok_or("Give the path for the WAV file")?;
    let started = Instant::now();
    let take = coy_microphone::start(Duration::from_secs(3)).map_err(|e| format!("{e:?}"))?;
    eprintln!("First packet after {:?}", started.elapsed());
    let mut peak = take.level();
    while !take.is_full() {
        if let Some(error) = take.has_failed() {
            return Err(format!("{error:?}"));
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err("Microphone stopped sending samples".into());
        }
        std::thread::sleep(Duration::from_millis(20));
        peak = peak.max(take.level());
    }
    let recording = take.finish();
    eprintln!("Recorded {:?} in {:?}, peak level {peak:.2}, silent: {}", recording.length(), started.elapsed(), recording.is_silent());
    std::fs::write(path, recording.into_wav()).map_err(|e| e.to_string())
}
