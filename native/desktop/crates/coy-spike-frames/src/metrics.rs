//! What spike S2 measures: frames shown per second, frames the producer published that the screen never showed, how old a
//! frame is when it reaches the screen, how long the copy into a GPUI image takes, and the input round trip.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Samples kept per series for the percentiles.
const KEEP: usize = 4_000;

#[derive(Default)]
pub struct Series {
    samples: VecDeque<f64>,
}

impl Series {
    pub fn push(&mut self, value: f64) {
        if self.samples.len() == KEEP {
            self.samples.pop_front();
        }
        self.samples.push_back(value);
    }

    /// The p-th percentile (0..=100) of the kept samples.
    pub fn percentile(&self, p: f64) -> Option<f64> {
        if self.samples.is_empty() {
            return None;
        }
        let mut sorted: Vec<f64> = self.samples.iter().copied().collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let rank = ((p / 100.0) * (sorted.len() - 1) as f64).round() as usize;
        sorted.get(rank).copied()
    }
}

pub struct Metrics {
    pub shown: u64,
    pub skipped: u64,
    pub last_seq: Option<u64>,
    pub age_ms: Series,
    pub copy_ms: Series,
    pub frame_interval_ms: Series,
    pub round_trip_ms: Series,
    window_started: Instant,
    window_frames: u64,
    pub fps_now: f64,
    pub fps: Series,
    last_shown_at: Option<Instant>,
}

impl Metrics {
    pub fn new() -> Self {
        Self {
            shown: 0,
            skipped: 0,
            last_seq: None,
            age_ms: Series::default(),
            copy_ms: Series::default(),
            frame_interval_ms: Series::default(),
            round_trip_ms: Series::default(),
            window_started: Instant::now(),
            window_frames: 0,
            fps_now: 0.0,
            fps: Series::default(),
            last_shown_at: None,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// One frame reached the screen: its sequence number, its age and the copy time.
    pub fn shown(&mut self, seq: u64, age_ms: f64, copy_ms: f64) {
        if let Some(last) = self.last_seq
            && seq > last + 1
        {
            self.skipped += seq - last - 1;
        }
        self.last_seq = Some(seq);
        self.shown += 1;
        self.age_ms.push(age_ms);
        self.copy_ms.push(copy_ms);
        let now = Instant::now();
        if let Some(previous) = self.last_shown_at {
            self.frame_interval_ms.push(now.duration_since(previous).as_secs_f64() * 1000.0);
        }
        self.last_shown_at = Some(now);
        self.window_frames += 1;
        let elapsed = now.duration_since(self.window_started);
        if elapsed >= Duration::from_secs(1) {
            self.fps_now = self.window_frames as f64 / elapsed.as_secs_f64();
            self.fps.push(self.fps_now);
            self.window_frames = 0;
            self.window_started = now;
        }
    }
}

pub fn fmt_ms(value: Option<f64>) -> String {
    value.map(|v| format!("{v:.1}")).unwrap_or_else(|| "-".to_owned())
}

#[cfg(test)]
mod tests {
    use super::{Metrics, Series};

    #[test]
    fn percentiles_come_from_the_kept_samples() {
        let mut series = Series::default();
        for value in 1..=100 {
            series.push(value as f64);
        }
        assert_eq!(series.percentile(50.0), Some(51.0));
        assert_eq!(series.percentile(100.0), Some(100.0));
        assert_eq!(series.percentile(0.0), Some(1.0));
    }

    #[test]
    fn a_gap_in_sequence_numbers_counts_as_skipped_frames() {
        let mut metrics = Metrics::new();
        metrics.shown(1, 5.0, 1.0);
        metrics.shown(2, 5.0, 1.0);
        metrics.shown(5, 5.0, 1.0);
        assert_eq!(metrics.skipped, 2);
        assert_eq!(metrics.shown, 3);
    }
}
