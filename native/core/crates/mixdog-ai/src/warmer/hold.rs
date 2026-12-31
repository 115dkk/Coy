//! A stop belongs to a conversation, not to the request its chain happens to repeat (ADR 0026).

use std::sync::Arc;

use super::Warmer;
use super::keep::Keeping;
use crate::cache_keep::choose::MARGIN_MS;
use crate::cache_keep::{Stopped, most_refreshes};

impl Warmer {
    pub fn rests(&self, id: &str) -> bool {
        self.touches.held(id) || self.policy.get().is_some_and(|policy| policy.archived(id))
    }

    /// `Return` includes routines and webhooks. Only the actor accepting a person's message knows to lift the stop.
    pub fn person_typed(&self, id: &str) {
        if self.touches.set_held(id, false) {
            self.state().ended.remove(id);
            self.tell(id);
        }
    }

    pub async fn stop_final(self: &Arc<Self>, id: &str) {
        self.touches.stop_final(id);
        self.renewal_changed(id).await;
    }

    pub async fn set_keep(self: &Arc<Self>, id: &str, keep: bool) {
        if self.touches.set_held(id, !keep) {
            self.renewal_changed(id).await;
        }
    }

    /// The person changed their mind or the conversation moved into or out of the archive.
    pub async fn renewal_changed(self: &Arc<Self>, id: &str) {
        if self.rests(id) {
            let keeping = self.keeping(id);
            self.cancel(id);
            if let Some(mut keeping) = keeping {
                keeping.acts_at = None;
                keeping.stopped = Some(Stopped::Off);
                self.state().ended.insert(id.to_owned(), keeping);
            }
        } else {
            self.resume(id).await;
        }
        self.tell(id);
    }

    async fn resume(self: &Arc<Self>, id: &str) {
        let previous = self.state().ended.remove(id);
        let Some(touch) = self.touches.get(id) else { return };
        let left = touch.touch_at + touch.ttl_ms - self.deps.now();
        if left <= 0.0 {
            return;
        }
        // No measured latency survives a restart. Leave the same margin as the timer does.
        if left <= MARGIN_MS {
            let most = previous.map_or_else(|| most_refreshes(&Default::default(), touch.ttl_ms), |keeping| keeping.most);
            let late = Keeping { acts_at: None, summary: false, done: touch.refreshes, most, stopped: Some(Stopped::Late) };
            self.state().ended.insert(id.to_owned(), late);
            return;
        }
        self.rearm(vec![id.to_owned()]).await;
    }
}
