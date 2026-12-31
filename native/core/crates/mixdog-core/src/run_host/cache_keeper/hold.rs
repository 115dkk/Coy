use super::*;
use mixdog_ai::cache_keep::choose::last_choice;

impl CacheKeeper {
    pub(in crate::run_host) fn rests(&self, thread: &ThreadId) -> bool {
        self.parts.warmer.rests(thread.as_str())
    }

    pub(in crate::run_host) async fn cache_keep(&self, thread: &ThreadId, header: &Header, keep: Option<bool>) -> Option<CacheStatus> {
        if !is_kept(header) {
            return None;
        }
        self.check_removable(thread, header).await;
        if let Some(keep) = keep {
            let id = thread.as_str();
            let next = self.shown(thread, header).keep;
            if !keep && next.is_some_and(|k| k.acts_at.is_some() && k.action == CacheKeepAction::Summary) {
                self.parts.warmer.stop_final(id).await;
            } else {
                self.parts.warmer.set_keep(id, keep).await;
            }
            self.parts.touches.flush().await;
        }
        // Do not mark this answer as sent: only the caller has heard it.
        Some(self.shown(thread, header))
    }

    pub(super) async fn check_removable(&self, thread: &ThreadId, header: &Header) {
        let settings = self.settings();
        if settings.before != Before::HeadEdits && last_choice(settings.when_stopped) != Some(Before::HeadEdits) {
            return;
        }
        let Some(sent) = self.sent(thread.as_str()) else { return };
        if sent.attempted || sent.rewritten || sent.context_tokens < WORTH_TOKENS || self.archived(thread.as_str()) || broken(&sent, header).is_some() {
            return;
        }
        if self.removable.lock().unwrap_or_else(PoisonError::into_inner).get(thread.as_str()).is_some_and(|(at, _)| *at == sent.at) {
            return;
        }
        let Some(directory) = self.directory() else { return };
        if self.parts.warmer.turn_waits(thread.as_str()) {
            return;
        }
        let Ok(rows) = directory.model_context(thread).read().await else { return };
        let worth = super::super::context_edit::idle_outline(&directory, thread, &rows, sent.context_tokens).await.is_some();
        self.removable.lock().unwrap_or_else(PoisonError::into_inner).insert(thread.as_str().to_owned(), (sent.at, worth));
    }

    pub(super) fn eligible(&self, id: &str, at: i64, action: Before) -> bool {
        match action {
            Before::Refresh => true,
            Before::Compact => self.cannot_compact.lock().unwrap_or_else(PoisonError::into_inner).get(id) != Some(&at),
            Before::HeadEdits => self.removable.lock().unwrap_or_else(PoisonError::into_inner).get(id) != Some(&(at, false)),
        }
    }

    pub(in crate::run_host) fn cannot_compact(&self, thread: &ThreadId, at: i64) {
        self.cannot_compact.lock().unwrap_or_else(PoisonError::into_inner).insert(thread.as_str().to_owned(), at);
        self.changed(thread);
    }

    pub(in crate::run_host) fn send_time(&self, thread: &ThreadId) -> Option<i64> {
        Some(self.sent(thread.as_str())?.at)
    }

    pub(in crate::run_host) fn idle_action(&self, thread: &ThreadId, header: &Header) -> Option<(Before, f64)> {
        let status = self.status(thread, header);
        let plan = self.plan(thread, header, &status, false)?;
        if plan.action != CacheKeepAction::Summary {
            return None;
        }
        Some((if plan.edits == Some(true) { Before::HeadEdits } else { Before::Compact }, plan.acts_at? as f64))
    }

    pub(super) fn keep(&self, thread: &ThreadId, header: &Header, status: &Status) -> Option<CacheKeep> {
        self.plan(thread, header, status, self.parts.warmer.turn_waits(thread.as_str()))
    }

    fn plan(&self, thread: &ThreadId, header: &Header, status: &Status, waiting: bool) -> Option<CacheKeep> {
        if !is_kept(header) || !matches!(status.state, State::Live | State::Unknown | State::Gone(GoneWhy::Expired)) {
            return None;
        }
        let id = thread.as_str();
        let agent = self.parts.config.agent();
        let rule = PromptCache::rule(&agent);
        let held = self.parts.touches.held(id);
        let archived = self.archived(id);
        if rule == Rule::Learned && !held && !archived {
            return None;
        }
        let sent = self.sent(id);
        if sent.as_ref().is_some_and(|s| s.attempted) {
            return None;
        }
        let settings = PromptCache::of(&agent).applied(auto_compact(&agent));
        let keeping = self.parts.warmer.keeping(id);
        let touch = self.parts.touches.get(id);
        let done = keeping.map_or_else(|| touch.as_ref().map_or(0, |t| t.refreshes), |k| k.done);
        let most = keeping.map_or_else(|| touch.as_ref().map_or(0, |t| most_refreshes(&Prices::default(), t.ttl_ms)), |k| k.most);
        let reason = if held || archived || rule == Rule::Off {
            Some(Stopped::Off)
        } else if sent.as_ref().is_some_and(|s| s.unkept) {
            Some(Stopped::Provider)
        } else {
            keeping.and_then(|k| k.stopped)
        };
        // With nothing to come, a stop of the person's own names what comes again once it is taken up.
        let resumes = if held && rule != Rule::Off { settings.before } else { Before::Refresh };
        let mut result = CacheKeep {
            acts_at: None,
            action: if resumes == Before::Refresh { CacheKeepAction::Refresh } else { CacheKeepAction::Summary },
            edits: (resumes == Before::HeadEdits).then_some(true),
            can_stop: None,
            done,
            most,
            stopped: reason.map(stopped),
            held: (held && rule != Rule::Off).then_some(true),
        };
        if status.state != State::Live || archived || self.parts.touches.final_held(id) {
            return Some(result);
        }
        let before = match reason {
            Some(Stopped::Off | Stopped::Most | Stopped::Provider | Stopped::Quota) => last_choice(settings.when_stopped),
            Some(_) => None,
            None => Some(settings.before),
        };
        let mut action = Before::Refresh;
        let mut acts = keeping.filter(|_| reason.is_none()).and_then(|k| k.acts_at);
        if !waiting
            && let Some(before @ (Before::Compact | Before::HeadEdits)) = before
            && let (Some(sent), Some(at), Some(ttl)) = (sent, status.touched_at, status.ttl_ms)
        {
            let eligible = self.eligible(id, sent.at, before);
            let latency = self.parts.warmer.chain_state(id).and_then(|c| c.latency_ms);
            let settings = PromptCache { keep: true, before, ..settings };
            let at_work = acts_at(&settings, at as f64, ttl as f64, latency);
            let moment = Moment {
                now: at_work.max(self.now() as f64),
                touched_at: at as f64,
                ttl_ms: ttl as f64,
                latency_ms: latency,
                context_tokens: sent.context_tokens as f64,
                done: 0,
                most: 1,
                refreshes: true,
                refused: false,
                auto_compact: true,
            };
            if eligible && matches!(choose(&settings, &moment), Choice::Compact | Choice::HeadEdits) {
                action = before;
                acts = Some(at_work);
            }
        }
        if let Some(at) = acts {
            result.acts_at = Some(at as i64);
            result.action = if action == Before::Refresh { CacheKeepAction::Refresh } else { CacheKeepAction::Summary };
            result.edits = (action == Before::HeadEdits).then_some(true);
            result.can_stop = Some(true);
            result.held = Some(held);
        }
        (result.stopped.is_some() || result.acts_at.is_some()).then_some(result)
    }

    pub(in crate::run_host) async fn restore_fork(&self, thread: &ThreadId) -> bool {
        let Some(sent) = self.sent(thread.as_str()) else { return false };
        if let Some(saved) = self.parts.store.saved_request(thread) {
            return saved.settled && !saved.compacted && saved.sent_at == sent.at as u64;
        }
        let Some(directory) = self.directory() else { return false };
        let Ok(rows) = directory.model_context(thread).read().await else { return false };
        let Some(last) = rows.last().and_then(|(_, row)| super::super::message_row::message_of(row).ok()) else { return false };
        if last.message.role != mixdog_core_api::domain::provider::Role::Assistant || !last.tool_calls().is_empty() {
            return false;
        }
        let account_routing = (!sent.account.is_empty()).then(|| mixdog_core_api::domain::provider::AccountRouting {
            provider: sent.provider.clone(),
            account_id: sent.account,
            session_account_id: None,
        });
        let reply = ModelResponse { content: last.text(), model: sent.model, account_routing, ..Default::default() };
        self.parts.store.restore_idle(thread, sent.at as u64, sent.context_tokens, reply).await
    }

    /// Claim this send before starting the fork. The real request that follows replaces the marker.
    pub(in crate::run_host) async fn claim(&self, thread: &ThreadId, header: &Header, action: Before, send: i64) -> bool {
        let id = thread.as_str();
        let Some((next, at)) = self.idle_action(thread, header) else { return false };
        if next != action || at.ceil() as i64 > self.now() || self.parts.warmer.turn_waits(id) {
            return false;
        }
        let Some(mut sent) = self.sent(id) else { return false };
        if sent.at != send {
            return false;
        }
        sent.attempted = true;
        self.parts.touches.record_entry(id, Some(sent.json()));
        self.parts.warmer.cancel(id);
        self.parts.touches.flush().await;
        true
    }
}
