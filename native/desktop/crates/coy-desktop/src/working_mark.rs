//! The mark of running work: Mixdog's loader, turned in steps (ui-tokens.css `--mx-motion-spin`: 22 steps of 1/24 s). A mark
//! that moves with every frame of the display has the whole window drawn at the display's rate for as long as anything runs.
//! One clock turns every mark, 24 times a second, and stands still when none is shown.

use std::time::Duration;

use gpui_kit::component::{Icon, IconName, Sizable, Size};
use gpui_kit::*;

const STEPS: u32 = 22;
const STEP: Duration = Duration::from_nanos(1_000_000_000 / 24);

/// The steps of the turn, and whether a mark was drawn since the last one.
#[derive(Default)]
struct Turn {
    step: u32,
    drawn: bool,
}

impl Turn {
    fn draw(&mut self) -> f32 {
        self.drawn = true;
        self.step as f32 / STEPS as f32
    }

    /// The next step; false when no mark was drawn since the last, so nobody would see it.
    fn next(&mut self) -> bool {
        if !std::mem::take(&mut self.drawn) {
            return false;
        }
        self.step = (self.step + 1) % STEPS;
        true
    }
}

#[derive(Default)]
struct Clock {
    turn: Turn,
    running: Option<Task<()>>,
}

impl Clock {
    /// The part of a turn a mark stands at now. The window that draws it has read this entity, so the next step draws it again.
    fn draw(&mut self, cx: &mut Context<Self>) -> f32 {
        if self.running.is_none() {
            self.running = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(STEP).await;
                    if !this.update(cx, Self::step).unwrap_or(false) {
                        break;
                    }
                }
            }));
        }
        self.turn.draw()
    }

    fn step(&mut self, cx: &mut Context<Self>) -> bool {
        let shown = self.turn.next();
        if shown {
            cx.notify();
        } else {
            self.running = None;
        }
        shown
    }
}

struct SharedClock(Entity<Clock>);

impl Global for SharedClock {}

/// Sets up the one clock of the app's marks.
pub fn init(cx: &mut App) {
    let clock = cx.new(|_| Clock::default());
    cx.set_global(SharedClock(clock));
}

/// The part of a turn that every mark stands at now. Whoever draws by it is drawn again with the next step.
pub fn turned(cx: &mut App) -> f32 {
    let clock = cx.global::<SharedClock>().0.clone();
    clock.update(cx, Clock::draw)
}

#[derive(IntoElement)]
pub struct WorkingMark {
    color: Hsla,
    size: Size,
}

impl WorkingMark {
    pub fn new(color: Hsla) -> Self {
        WorkingMark { color, size: Size::Small }
    }
}

impl Sizable for WorkingMark {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for WorkingMark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let turned = turned(cx);
        Icon::new(IconName::Loader).with_size(self.size).text_color(self.color).transform(Transformation::rotate(percentage(turned)))
    }
}

#[cfg(test)]
mod tests {
    use super::{STEP, STEPS, Turn};

    #[test]
    fn a_turn_takes_twenty_two_steps_and_stops_when_no_mark_is_drawn() {
        let mut turn = Turn::default();
        assert!(!turn.next(), "nothing is shown yet");
        let mut seen = Vec::new();
        for _ in 0..STEPS {
            seen.push(turn.draw());
            assert!(turn.next());
        }
        assert_eq!(seen[0], 0.0);
        assert!(seen.windows(2).all(|pair| pair[0] < pair[1]) && seen[21] < 1.0);
        assert_eq!(turn.draw(), 0.0, "a whole turn ends where it began");
        assert!(turn.next() && !turn.next(), "one step after the last mark, then none");
        assert!((STEP * STEPS).as_millis().abs_diff(917) <= 1, "a turn takes 22/24 s");
    }
}
