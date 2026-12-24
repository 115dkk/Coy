//! CPU stand-in for the engine. The CLI controls the physical output size;
//! pointer input is in logical pixels. No GPUI or Servo dependency.

#![allow(clippy::print_stdout, reason = "it tells what it measured on its standard output")]

mod draw;

use coy_frame_channel::{Damage, FrameWriter, InputEvent};
use draw::Scene;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use std::{env, thread};

const USAGE: &str = "coy-frame-producer --name TOKEN [--width 1280] [--height 900] [--scale 1|2] [--fps 60] [--frames N] [--max-width PX] [--max-height PX]";
static STOP: AtomicBool = AtomicBool::new(false);

struct Options {
    name: String,
    width: u32,
    height: u32,
    scale: u32,
    fps: u32,
    frames: Option<u64>,
    max_width: u32,
    max_height: u32,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut name = None;
        let (mut width, mut height, mut scale, mut fps) = (1280, 900, 1, 60);
        let (mut frames, mut max_width, mut max_height) = (None, None, None);
        while let Some(flag) = args.next() {
            let value = args.next().ok_or_else(|| format!("missing value for {flag}"))?;
            let invalid = || format!("invalid value for {flag}: {value}");
            let number = || value.parse::<u32>().map_err(|_| invalid());
            match flag.as_str() {
                "--name" => name = Some(value),
                "--width" => width = number()?,
                "--height" => height = number()?,
                "--scale" => scale = number()?,
                "--fps" => fps = number()?,
                "--frames" => frames = Some(value.parse::<u64>().map_err(|_| invalid())?),
                "--max-width" => max_width = Some(number()?),
                "--max-height" => max_height = Some(number()?),
                _ => return Err(format!("unknown option: {flag}")),
            }
        }
        if !matches!(scale, 1 | 2) || !(1..=1_000_000_000).contains(&fps) || width == 0 || height == 0 {
            return Err("expected positive dimensions, scale 1 or 2 and fps in 1..=1000000000".into());
        }
        let width = width.checked_mul(scale).ok_or("scaled width overflow")?;
        let height = height.checked_mul(scale).ok_or("scaled height overflow")?;
        let max_width = max_width.unwrap_or(width);
        let max_height = max_height.unwrap_or(height);
        if width > max_width || height > max_height {
            return Err("scaled size exceeds maximum dimensions".into());
        }
        Ok(Self { name: name.ok_or("--name is required")?, width, height, scale, fps, frames, max_width, max_height })
    }
}

#[derive(Default)]
struct Stats {
    frames: u64,
    drawing: Duration,
    inputs: u64,
}

impl Stats {
    fn report(&mut self, dropped: u64) {
        let average = self.drawing.as_secs_f64() * 1000.0 / self.frames.max(1) as f64;
        println!("fps={} drawn_ms_avg={average:.3} input={} dropped_input={dropped}", self.frames, self.inputs);
        *self = Self::default();
    }
}

// Compute each deadline from the original clock, not the end of the last
// draw. Rounding up keeps tick N at or after its exact fractional deadline.
fn deadline(tick: u64, fps: u32) -> Duration {
    let fps = u64::from(fps);
    Duration::from_secs(tick / fps) + Duration::from_nanos(((tick % fps) * 1_000_000_000).div_ceil(fps))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Options::parse(env::args().skip(1)).map_err(|err| format!("{err}\n{USAGE}"))?;
    ctrlc::set_handler(|| STOP.store(true, Ordering::Relaxed))?;
    let mut writer = FrameWriter::create(&env::temp_dir(), &args.name, args.max_width, args.max_height)?;
    let path = env::temp_dir().join(format!("coy-frames-{}", args.name));
    let mut scene = Scene::default();
    let mut stats = Stats::default();
    let mut pings = Vec::new();
    let start = Instant::now();
    let mut report_at = Duration::from_secs(1);
    let mut tick = 1;
    let mut seq = 0;
    while args.frames != Some(seq) && !STOP.load(Ordering::Relaxed) {
        let target = deadline(tick, args.fps);
        while let Some(remaining) = target.checked_sub(start.elapsed()) {
            thread::sleep(remaining.min(Duration::from_millis(250)));
            if STOP.load(Ordering::Relaxed) {
                return Ok(());
            }
            if remaining > Duration::from_millis(250) {
                writer.heartbeat();
            }
        }
        if args.frames.is_none() && !path.try_exists()? {
            break;
        }
        for event in writer.drain_input() {
            stats.inputs += 1;
            if let InputEvent::Ping { sent_at_micros } = event {
                pings.push(sent_at_micros);
            } else {
                scene.input(event);
            }
        }
        let drawing = Instant::now();
        let pixels = writer.frame_buffer(args.width, args.height)?;
        scene.draw(pixels, args.width, seq + 1, args.scale);
        stats.drawing += drawing.elapsed();
        seq = writer.publish(Damage::default())?;
        stats.frames += 1;
        for sent_at in pings.drain(..) {
            println!("ping {sent_at} echoed in frame {seq}");
        }
        let elapsed = start.elapsed();
        if elapsed >= report_at {
            stats.report(writer.dropped_input());
            report_at = Duration::from_secs(elapsed.as_secs() + 1);
        }
        // Skip missed deadlines rather than burst-publishing to catch up.
        let elapsed_ticks = elapsed.as_nanos() * u128::from(args.fps) / 1_000_000_000;
        tick = (tick + 1).max(elapsed_ticks as u64 + 1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_scale_and_bounds() {
        let parse = |s: &str| Options::parse(s.split_whitespace().map(String::from));
        let args = parse("--name dev --scale 2 --max-width 3000").unwrap();
        assert_eq!((args.width, args.height, args.max_width, args.max_height), (2560, 1800, 3000, 1800));
        for bad in ["", "--name a --scale 3", "--name a --fps 0", "--name a --max-width 1", "--name a --width 4294967295 --scale 2"] {
            assert!(parse(bad).is_err());
        }
    }

    #[test]
    fn fractional_ticks_do_not_drift() {
        assert_eq!(deadline(1, 60), Duration::from_nanos(16_666_667));
        assert_eq!(deadline(60 * 3600, 60), Duration::from_secs(3600));
    }
}
