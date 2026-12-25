//! A prompt that the person stops before its turn has begun. Nothing can be stopped at that moment, so the window keeps it in mind and stops the
//! turn as soon as there is one. A prompt that the core was not told of yet goes back into its field at once.

use std::time::Duration;

use super::*;

/// So long the turn of a prompt may take to be seen after the core has taken it. One that begins later may be somebody else's, as a phone's.
const SEEN_WITHIN: Duration = Duration::from_secs(5);

/// A prompt that was sent from this tab, until its turn is seen.
#[derive(Debug, Default)]
pub(super) struct OnItsWay {
    /// The core has it since then.
    taken: Option<Instant>,
    /// The person has stopped it already.
    stops: bool,
}

impl OnItsWay {
    fn is_under_way(&self, now: Instant) -> bool {
        self.taken.is_none_or(|taken| now.saturating_duration_since(taken) < SEEN_WITHIN)
    }

    pub(super) fn stops(&self) -> bool {
        self.stops
    }

    /// Its turn has begun, or one that may be its. Whether that is to end.
    fn has_begun(self, now: Instant) -> bool {
        self.stops && self.is_under_way(now)
    }
}

impl Shell {
    /// The core has answered the prompt of this tab, or did not get it.
    pub(super) fn is_answered(&mut self, composer: &Entity<Composer>, taken: bool) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| &tab.composer == composer) else { return };
        match &mut tab.on_its_way {
            Some(way) if taken => way.taken = Some(Instant::now()),
            way => *way = None,
        }
    }

    /// The person stops what this tab does, or has just been told to do.
    pub(super) fn stop_in(&mut self, composer: &Entity<Composer>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| &tab.composer == composer) else { return };
        let runs = |thread: &String| self.core.as_ref().is_some_and(|core| core.model.activity(thread).is_some());
        if let Some(thread) = tab.thread_id.clone().filter(runs) {
            return self.stop(thread, composer.clone(), window, cx);
        }
        if let Some(First::Waits(prompt)) = tab.first.take_if(|first| matches!(first, First::Waits(_))) {
            let goal = tab.goal.map(|minutes| (prompt.text.clone(), minutes));
            self.sent(composer, None, None, prompt, window, cx);
            if let Some(tab) = self.tabs.iter_mut().find(|tab| &tab.composer == composer) {
                tab.goal_again = goal;
            }
        } else if let Some(way) = tab.on_its_way.as_mut().filter(|way| way.is_under_way(Instant::now())) {
            way.stops = true;
            self.sync_composers(cx);
        }
    }

    /// Stops the turns that have begun although the person did not want them any more.
    pub(super) fn stop_what_has_begun(&mut self, core: &Core, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let begun = self.tabs.iter_mut().filter_map(|tab| {
            let thread = tab.on_its_way.as_ref().and(tab.thread_id.clone())?;
            core.model.activity(&thread)?;
            tab.on_its_way.take()?.has_begun(now).then(|| (thread, tab.composer.clone()))
        });
        for (thread, composer) in begun.collect::<Vec<_>>() {
            self.stop(thread, composer, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_turn_ends_when_its_prompt_was_stopped_before_it_began() {
        let now = Instant::now();
        let way = |taken: Option<u64>, stops| OnItsWay { taken: taken.map(|ago| now.checked_sub(Duration::from_secs(ago)).unwrap()), stops };
        assert!(way(None, true).has_begun(now), "the turn is seen before the answer comes");
        assert!(way(Some(1), true).has_begun(now));
        assert!(!way(Some(1), false).has_begun(now), "nobody has stopped it");
        assert!(!way(Some(60), true).has_begun(now), "its turn is long over, and this one is somebody else's");
    }

    #[test]
    fn a_task_may_take_long_to_start_and_can_still_be_stopped() {
        assert!(OnItsWay::default().is_under_way(Instant::now() + Duration::from_secs(600)));
    }
}
