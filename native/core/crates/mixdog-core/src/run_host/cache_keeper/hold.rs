use super::*;

impl CacheKeeper {
    pub(in crate::run_host) fn rests(&self, thread: &ThreadId) -> bool {
        self.parts.warmer.rests(thread.as_str())
    }

    pub(in crate::run_host) async fn cache_keep(&self, thread: &ThreadId, header: &Header, keep: Option<bool>) -> Option<CacheStatus> {
        if !is_kept(header) {
            return None;
        }
        if let Some(keep) = keep {
            self.parts.warmer.set_keep(thread.as_str(), keep).await;
        }
        // Do not mark this answer as sent: only the caller has heard it.
        Some(self.shown(thread, header))
    }

    pub(super) fn stopped_keep(&self, thread: &ThreadId, rule: Rule, auto: bool) -> CacheKeep {
        let id = thread.as_str();
        let held = rule != Rule::Off && self.parts.touches.held(id);
        let summary = matches!(rule, Rule::Share(settings) if settings.applied(auto).before == Before::Summary);
        let touch = self.parts.touches.get(id).filter(|_| held);
        let done = touch.as_ref().map_or(0, |touch| touch.refreshes);
        let most =
            touch.map_or(0, |touch| self.parts.warmer.keeping(id).map_or_else(|| most_refreshes(&Prices::default(), touch.ttl_ms), |keeping| keeping.most));
        CacheKeep {
            acts_at: None,
            action: if summary { CacheKeepAction::Summary } else { CacheKeepAction::Refresh },
            done,
            most,
            stopped: Some(CacheKeepStopped::Off),
            held: held.then_some(true),
        }
    }
}
