// SPDX-License-Identifier: Apache-2.0

//! A take for `voice/transcribeAudio` (ADR 0063). The capture thread owns the device. Nothing on the calling thread waits for a read or
//! for the sound system to close; only [`start`] waits for the first packet, so call it off the window thread.

use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::Duration;

#[cfg(target_os = "linux")]
#[path = "pulse.rs"]
mod device;
#[cfg(windows)]
#[path = "wasapi.rs"]
mod device;

const RATE: u32 = 16_000;
const SAMPLE_NS: u64 = 1_000_000_000 / RATE as u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    NoMicrophone,
    NotAllowed,
    Busy,
    NoSoundSystem,
    Other(String),
}

/// An open microphone. Dropping it ends capture and discards the samples.
pub struct Take {
    shared: Arc<Mutex<State>>,
    limit: usize,
}

#[derive(Default)]
struct State {
    samples: Vec<i16>,
    level: f32,
    failed: Option<Trouble>,
    stopped: bool,
}

/// One packet of mono PCM at a time. An empty packet lets the thread check for a stop between waits for the device.
trait Source {
    fn read(&mut self, packet: &mut Vec<i16>) -> Result<(), Trouble>;
}

/// Opens the system's default microphone and begins to record at once. Waits up to three seconds for the first samples.
pub fn start(limit: Duration) -> Result<Take, Trouble> {
    start_with(limit, Duration::from_secs(3), device::open)
}

fn start_with<S: Source>(limit: Duration, timeout: Duration, open: impl FnOnce() -> Result<S, Trouble> + Send + 'static) -> Result<Take, Trouble> {
    let frames = limit.as_nanos() / u128::from(SAMPLE_NS);
    // A RIFF chunk has a 32-bit size, including 36 bytes besides the samples.
    if !(1..=u128::from((u32::MAX - 36) / 2)).contains(&frames) {
        return Err(Trouble::Other("Invalid recording limit".into()));
    }
    let limit = frames as usize;
    let shared = Arc::new(Mutex::new(State::default()));
    let take = Take { shared: Arc::clone(&shared), limit };
    let (ready, first) = mpsc::channel();
    std::thread::Builder::new()
        .name("microphone".into())
        .spawn(move || {
            let mut ready = Some(ready);
            let result = open().and_then(|mut source| {
                let mut packet = Vec::new();
                while !lock(&shared).stopped {
                    packet.clear();
                    source.read(&mut packet)?;
                    if packet.is_empty() {
                        continue;
                    }
                    let mut state = lock(&shared);
                    if state.stopped {
                        break;
                    }
                    let n = packet.len().min(limit - state.samples.len());
                    state.push(&packet[..n]);
                    if let Some(tx) = ready.take() {
                        let _ = tx.send(Ok(()));
                    }
                    if state.samples.len() == limit {
                        break;
                    }
                }
                Ok(())
            });
            if let Err(error) = result {
                if let Some(tx) = ready {
                    let _ = tx.send(Err(error));
                } else {
                    lock(&shared).failed = Some(error);
                }
            }
        })
        .map_err(|e| Trouble::Other(e.to_string()))?;
    first.recv_timeout(timeout).map_err(|_| Trouble::NoSoundSystem)??;
    Ok(take)
}

fn lock(shared: &Mutex<State>) -> MutexGuard<'_, State> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    fn push(&mut self, packet: &[i16]) {
        self.samples.extend_from_slice(packet);
        // Compress the RMS so that a quiet voice still moves the meter. Attack quickly and fall back over about a syllable, independent of
        // the packet size a device happens to give us.
        let power = packet.iter().map(|&s| (f32::from(s) / 32768.0).powi(2)).sum::<f32>() / packet.len() as f32;
        let target = power.sqrt().sqrt().min(1.0);
        let seconds = if target > self.level { 0.015 } else { 0.15 };
        let weight = 1.0 - (-(packet.len() as f32) / (RATE as f32 * seconds)).exp();
        self.level += (target - self.level) * weight;
    }
}

impl Take {
    /// Recent level in 0..=1, smoothed for a meter.
    pub fn level(&self) -> f32 {
        lock(&self.shared).level
    }

    pub fn length(&self) -> Duration {
        duration(lock(&self.shared).samples.len())
    }

    /// Capture has ended at the limit. The recording is still available through [`Take::finish`].
    pub fn is_full(&self) -> bool {
        lock(&self.shared).samples.len() == self.limit
    }

    /// A device error after the first packet, if any. A partial recording can still be taken.
    pub fn has_failed(&self) -> Option<Trouble> {
        lock(&self.shared).failed.clone()
    }

    pub fn finish(self) -> Recording {
        self.stop()
    }

    fn stop(&self) -> Recording {
        // A read may still be in progress. Give up the buffer now, and let the worker discard that packet and close on its own thread.
        let mut state = lock(&self.shared);
        state.stopped = true;
        Recording(std::mem::take(&mut state.samples))
    }
}

impl Drop for Take {
    fn drop(&mut self) {
        self.stop();
    }
}

fn duration(samples: usize) -> Duration {
    Duration::from_nanos(samples as u64 * SAMPLE_NS)
}

/// Mono signed 16-bit samples at 16 kHz, kept only in memory.
pub struct Recording(Vec<i16>);

impl Recording {
    pub fn length(&self) -> Duration {
        duration(self.0.len())
    }

    /// No 20 ms frame above a very low noise floor (about -60 dBFS). Not a speech detector.
    pub fn is_silent(&self) -> bool {
        self.0.chunks((RATE / 50) as usize).all(|frame| {
            let energy: i64 = frame.iter().map(|&s| i64::from(s).pow(2)).sum();
            energy <= 32 * 32 * frame.len() as i64
        })
    }

    pub fn into_wav(self) -> Vec<u8> {
        let bytes = self.0.len() as u32 * 2;
        let mut wav = Vec::with_capacity(44 + bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&RATE.to_le_bytes());
        wav.extend_from_slice(&(2 * RATE).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes()); // block alignment
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&bytes.to_le_bytes());
        for sample in self.0 {
            wav.extend_from_slice(&sample.to_le_bytes());
        }
        wav
    }
}

#[cfg(test)]
mod tests;
