//! How a transfer gives way to the conversation that shares the line with it (ADR 0027, decision 2).
//!
//! What is allowed and not yet here waits in front of the slowest piece of the line, and a small message of the conversation waits
//! behind it. So the receiving side allows no more than arrives within the time such a message may take. A fast line gets the
//! whole window that way, and a slow one a small window, without anybody saying which it is.

use std::collections::VecDeque;
use std::time::Duration;

use mixdog_rt::time;
use mixdog_rt::time::Instant;
use tokio::sync::watch;

use crate::control::Control;
use crate::control::DEFAULT_WINDOW;
use crate::control::Progress;
use crate::control::State;

/// The smallest window: two blocks, so that the next one is allowed while one is on its way. Transfers side by side share it, for what
/// they are allowed together waits in front of the same piece of the line.
pub const LEAST_WINDOW: u64 = 128 * 1024;

/// How long a small message may take beside a transfer while there is talk, and when the first one comes after a silence. The
/// second is longer because a line that is further away than this time never gets above the smallest window.
const TALKING: Duration = Duration::from_millis(150);
const QUIET: Duration = Duration::from_millis(500);

/// There is talk for so long after the last frame of the conversation.
const RECENTLY: Duration = Duration::from_secs(3);

/// The time over which the speed is taken.
const OVER: Duration = Duration::from_secs(1);

/// The least time that says anything about a speed.
const LEAST_OVER: Duration = Duration::from_millis(200);

const LOOK_EVERY: Duration = Duration::from_millis(250);

/// The speed of a transfer, and the window that follows from it.
#[derive(Debug, Default)]
struct Pace {
    /// How much was held when, the oldest first.
    seen: VecDeque<(Instant, u64)>,
}

impl Pace {
    fn window(&mut self, now: Instant, progress: Progress, talks: bool, sharing: usize) -> u64 {
        let least = LEAST_WINDOW / u64::try_from(sharing).unwrap_or(1).max(1);
        // Where a transfer goes on is no speed, and a pause says nothing about the line.
        if progress.state != State::Moving {
            self.seen.clear();
            return least;
        }
        self.seen.push_back((now, progress.held));
        while self.seen.get(1).is_some_and(|(at, _)| now - *at >= OVER) {
            self.seen.pop_front();
        }
        let (since, from) = self.seen[0];
        let took = now - since;
        if took < LEAST_OVER {
            return least;
        }
        let within = if talks { TALKING } else { QUIET };
        let arrives = u128::from(progress.held.saturating_sub(from)) * within.as_millis() / took.as_millis();
        u64::try_from(arrives).unwrap_or(u64::MAX).clamp(least, DEFAULT_WINDOW)
    }
}

/// Keeps the window of `control`, a transfer that is received, to what the line carries, for as long as `progress` has its sender.
/// `talked` says when the conversation beside it last carried something, and `sharing` how many transfers are received over the line now,
/// this one among them. It is run beside [`receive`](crate::receive()).
pub async fn give_way(control: Control, mut progress: watch::Receiver<Progress>, mut talked: watch::Receiver<Option<Instant>>, sharing: impl Fn() -> usize) {
    let mut pace = Pace::default();
    loop {
        let now = Instant::now();
        let talks = talked.borrow_and_update().is_some_and(|at| now.saturating_duration_since(at) < RECENTLY);
        control.set_window(pace.window(now, *progress.borrow_and_update(), talks, sharing()));
        // The first word after a silence counts at once.
        let word = async {
            if talks || talked.changed().await.is_err() {
                std::future::pending().await
            }
        };
        let look = async {
            time::sleep(LOOK_EVERY).await;
            progress.has_changed().is_err()
        };
        tokio::select! {
            over = look => if over { return },
            () = word => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: Duration = LOOK_EVERY;

    /// The windows of a transfer over a line of `speed` bytes a second.
    fn at(speed: u64, talks: bool, sharing: usize) -> Vec<u64> {
        let (mut pace, begun) = (Pace::default(), Instant::now());
        let moving = |held| Progress { held, size: u64::MAX, state: State::Moving };
        (0..8).map(|look| pace.window(begun + LOOK * look, moving(speed * u64::from(look) / 4), talks, sharing)).collect()
    }

    #[test]
    fn a_window_is_what_arrives_within_the_time_a_message_may_take() {
        // 20 Mbit/s: half a second of it, and with talk 150 ms.
        assert_eq!(at(2_500_000, false, 1)[1..], [1_250_000; 7]);
        assert_eq!(at(2_500_000, true, 1)[1..], [375_000; 7]);
        // 5 Mbit/s with talk would be less than the least.
        assert_eq!(at(625_000, true, 1), [LEAST_WINDOW; 8]);
        // The network at home, and a line on which nothing comes.
        assert_eq!(at(100_000_000, true, 1)[1..], [DEFAULT_WINDOW; 7]);
        assert_eq!(at(0, false, 1), [LEAST_WINDOW; 8]);
        // A quarter of 5 Mbit/s each: the four of them together are allowed no more than one.
        assert_eq!(at(156_250, true, 4), [LEAST_WINDOW / 4; 8]);
        assert_eq!(at(625_000, true, 4)[1..], [93_750; 7]);
    }

    #[test]
    fn where_a_transfer_goes_on_is_no_speed() {
        let mut pace = Pace::default();
        let now = Instant::now();
        assert_eq!(pace.window(now, Progress::default(), false, 1), LEAST_WINDOW);
        let resumed = |held| Progress { held, size: 1 << 40, state: State::Moving };
        assert_eq!(pace.window(now + LOOK, resumed(1 << 30), false, 1), LEAST_WINDOW);
        assert_eq!(pace.window(now + LOOK * 2, resumed((1 << 30) + 250_000), false, 1), 500_000);
        // A pause of a minute is not a slow minute.
        assert_eq!(pace.window(now + Duration::from_secs(60), Progress { state: State::Paused, ..resumed(1 << 30) }, false, 1), LEAST_WINDOW);
        assert_eq!(pace.window(now + Duration::from_secs(61), resumed(1 << 30), false, 1), LEAST_WINDOW);
        assert_eq!(pace.seen.len(), 1);
    }

    #[test]
    fn an_old_speed_is_forgotten_after_a_second() {
        let mut pace = Pace::default();
        let (now, mut held) = (Instant::now(), 0);
        let mut windows = Vec::new();
        for look in 0..12u32 {
            held += if look < 6 { 10_000_000 } else { 250_000 };
            windows.push(pace.window(now + LOOK * look, Progress { held, size: u64::MAX, state: State::Moving }, false, 1));
        }
        assert_eq!((windows[5], windows[11]), (DEFAULT_WINDOW, 500_000), "{windows:?}");
    }

    /// The first word after a silence takes effect at once, and the silence only three seconds after the last.
    #[tokio::test(start_paused = true)]
    async fn talk_makes_the_window_small_at_once() {
        let control = Control::new();
        let (moved, progress) = watch::channel(Progress::default());
        let (says, talked) = watch::channel(None);
        let pacing = tokio::spawn(give_way(control.clone(), progress, talked, || 1));
        let window = || control.wishes().borrow().window;
        let run = async |looks: u32| {
            for _ in 0..looks {
                moved.send_modify(|seen| *seen = Progress { held: seen.held + 1_000_000, size: u64::MAX, state: State::Moving });
                time::sleep(LOOK).await;
            }
        };
        // A look can fall just before or just behind a step.
        let small = 450_000..=600_000;
        run(8).await;
        assert!(window() >= 1_500_000);
        says.send_replace(Some(Instant::now()));
        time::sleep(Duration::from_millis(1)).await;
        assert!(small.contains(&window()), "{}", window());
        run(10).await;
        assert!(small.contains(&window()), "{}", window());
        run(4).await;
        assert!(window() >= 1_500_000);
        // The conversation ends, and then the transfer.
        drop(says);
        run(2).await;
        assert!(window() >= 1_500_000);
        drop(moved);
        pacing.await.unwrap();
    }
}
