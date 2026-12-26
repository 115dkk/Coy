//! Coy: the hop onto the model that the person picked to go on where a safeguard has stopped an answer (ADR 0037, `agent.whenStopped`). It is
//! written as every hop is, and marked as a loan for the turn: the session's own route, its order and what it fell back from stay as they are
//! beside it, and the session has its own route back when the turn ends (`mixdog_agent::lent_turn::header`). While the turn is lent the run has
//! no chain: nobody is asked after the picked model.

use mixdog_agent::lent_turn::{Stop, TakeOver, Why, tell};
use mixdog_ai::service::when_stopped::WhenStopped;

use super::*;

/// The largest share of the picked model's window that the conversation may fill, in percent: the rest is for the prompt, the tools and the work
/// of the turn.
const FITS_PERCENT: u64 = 90;

impl RouteHop {
    /// Whether the run's turn is lent.
    pub(super) fn is_lent(&self) -> bool {
        self.lent.load(Ordering::Relaxed)
    }

    pub(super) async fn lend(&self, stop: &Stop, tokens: u64, last_usage: Option<&Usage>) -> TakeOver {
        let Some(session) = self.host.session().filter(has_agent) else { return TakeOver::Nobody };
        // Read at the stop: a choice made while the turn runs holds for it.
        let Some(picked) = WhenStopped::picked(&self.host.config()) else { return TakeOver::Nobody };
        if self.is_lent() || same_route_model(Some(&picked), Some(&session)) {
            return TakeOver::Nobody;
        }
        let (from, to) = self.pair_labels(&session, &picked);
        let cannot = |why: Why| TakeOver::Cannot(tell::cannot(&from, &to, stop, &why));
        let provider = match self.ready_to_go_on(&picked, tokens).await {
            Ok(provider) => provider,
            Err(why) => return cannot(why),
        };
        let told = tell::goes_on(&from, &to, stop);
        let list = |key: &str| session.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        let write = HopWrite {
            chain: list("routeFallbacks"),
            primary: None,
            index: session.get("routeFallbackIndex").and_then(Value::as_u64).map_or(0, |index| usize::try_from(index).unwrap_or(usize::MAX)),
            failures: list("routeFallbackFailures"),
            checkpoint_route_changed: has_checkpoint(&session),
            lent_for: Some(self.turn.clone().unwrap_or_default()),
        };
        match self.seat(&picked, provider, write, told.message.clone(), Some(told.notice)).await {
            Ok(switch) => {
                self.lent.store(true, Ordering::Relaxed);
                // Nobody comes after the picked model, so its own retries are not cut short for one.
                self.has_fallbacks.store(false, Ordering::Relaxed);
                self.book_usage(&session, last_usage.cloned());
                self.emit_route_switch(&session, &picked, "fallback", kind_name(ErrorKind::Policy), "loop", &told.message);
                TakeOver::Goes(Box::new(switch))
            }
            Err(error) => cannot(Why::new("unavailable").detail(self.rollback_if_diverged(&session, error).await)),
        }
    }

    /// The provider of the picked model, if it can take a conversation of `tokens` now.
    async fn ready_to_go_on(&self, picked: &Value, tokens: u64) -> Result<Arc<dyn ProviderAdapter>, Why> {
        let (provider, model) = (text(picked.get("provider")), text(picked.get("model")));
        let why = |cause, detail: Option<String>| Why::new(cause).detail(detail.unwrap_or_default());
        if provider.starts_with("acp-") {
            return Err(Why::new("not_in_a_turn"));
        }
        match self.host.route_readiness(picked).await {
            RouteReadiness::Ready => {}
            RouteReadiness::Unauthenticated { reason } => return Err(why("auth_required", reason)),
            RouteReadiness::Exhausted => return Err(why("quota_exhausted", None)),
            // That the provider is switched off is told by its id. The person's own sentence says that much, and in their language.
            RouteReadiness::Unavailable { reason } => return Err(why("unavailable", reason.filter(|reason| !reason.starts_with(&provider)))),
        }
        let window = self.host.raw_context_window(&provider, &model, picked);
        if let Some(window) = window.filter(|window| tokens.saturating_mul(100) > window.saturating_mul(FITS_PERCENT)) {
            return Err(why("context_overflow", Some(format!("The conversation has about {tokens} tokens, and the model takes {window}."))));
        }
        match self.runner(&provider).await {
            Ok(Some(Runner::Loop(adapter))) => Ok(adapter),
            Ok(Some(Runner::Agent)) => Err(Why::new("not_in_a_turn")),
            Ok(None) => Err(Why::new("unavailable")),
            Err(error) => Err(why("unavailable", Some(error))),
        }
    }
}

#[cfg(test)]
mod tests {
    use mixdog_core_api::domain::mock::MockProvider;

    use super::*;
    use crate::run_host::route_chain::RouteReadUnavailable;

    struct NoBots;
    #[async_trait]
    impl BotRoutes for NoBots {
        async fn bot_route(&self, _: &str) -> Result<Option<Option<Value>>, RouteReadUnavailable> {
            Ok(None)
        }
        async fn stored_bot_route(&self, _: &str) -> Result<Option<Value>, RouteReadUnavailable> {
            Ok(None)
        }
    }

    /// A session on Claude with a chain of its own, and a person who picked `local/fixture`.
    struct Host {
        session: Mutex<Value>,
        config: Obj,
        readiness: RouteReadiness,
        window: Option<u64>,
        failing: Option<&'static str>,
        writes: Mutex<Vec<HopWrite>>,
    }

    impl Host {
        fn new(when_stopped: Value) -> Self {
            let session = json!({
                "id": "sess_1", "agent": "lead", "provider": "anthropic", "model": "claude-opus-5-1",
                "routeFallbacks": [{ "provider": "openai", "model": "gpt" }]
            });
            let main = json!({ "id": "main", "provider": "anthropic", "model": "claude-opus-5-1", "fallbacks": [{ "provider": "openai", "model": "gpt" }] });
            let config = json!({ "default": "main", "presets": [main], "whenStopped": when_stopped });
            Self {
                session: Mutex::new(session),
                config: config.as_object().unwrap().clone(),
                readiness: RouteReadiness::Ready,
                window: Some(200_000),
                failing: None,
                writes: Mutex::default(),
            }
        }

        fn picked() -> Self {
            Self::new(json!({ "by": "model", "route": { "provider": "local", "model": "fixture", "effort": "low" } }))
        }
    }

    #[async_trait]
    impl HopHost for Host {
        async fn route_readiness(&self, _: &Value) -> RouteReadiness {
            self.readiness.clone()
        }
        fn session(&self) -> Option<Value> {
            Some(locked(&self.session).clone())
        }
        fn config(&self) -> Obj {
            self.config.clone()
        }
        fn bots(&self) -> &dyn BotRoutes {
            &NoBots
        }
        fn model_label(&self, _: &str, model: &str) -> String {
            model.to_uppercase()
        }
        fn error_text(&self, error: &ProviderError) -> String {
            error.message.clone()
        }
        async fn runner(&self, _: &str) -> Result<Option<Runner>, String> {
            Ok(Some(Runner::Loop(Arc::new(MockProvider::new([])))))
        }
        async fn agent_ready(&self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn raw_context_window(&self, _: &str, _: &str, _: &Value) -> Option<u64> {
            self.window
        }
        async fn apply_hop(&self, route: Obj, write: HopWrite) -> Result<Option<Value>, String> {
            if let Some(failure) = self.failing {
                return Err(failure.to_owned());
            }
            let mut session = locked(&self.session);
            for (key, value) in route {
                session[key.as_str()] = value;
            }
            locked(&self.writes).push(write);
            Ok(Some(session.clone()))
        }
        fn wiring(&self, _: &Value, _: &Arc<dyn ProviderAdapter>) -> (Option<EffortWiring>, Option<TextOnlyInput>) {
            (None, None)
        }
    }

    fn cyber() -> Stop {
        Stop { topic: Some("cyber".into()) }
    }

    async fn asked(host: Host, tokens: u64) -> (Arc<Host>, RouteHop, TakeOver) {
        let host = Arc::new(host);
        let hop = RouteHop::new(host.clone()).with_turn("turn-1");
        let answer = hop.lend(&cyber(), tokens, None).await;
        (host, hop, answer)
    }

    #[tokio::test]
    async fn the_picked_model_has_the_turn_and_the_sessions_own_order_stays() {
        let (host, hop, answer) = asked(Host::picked(), 50_000).await;
        let TakeOver::Goes(switch) = answer else { panic!("it goes on") };
        assert_eq!((switch.model.as_str(), host.session().unwrap()["effort"].as_str()), ("fixture", Some("low")));
        let told = switch.notice_payload.as_ref().unwrap();
        assert_eq!((told.code.as_str(), told.params["from"].as_str(), told.params["to"].as_str()), ("safeguard-fallback", "CLAUDE-OPUS-5-1", "FIXTURE"));
        assert_eq!(told.params["reason"], "safeguard_cyber");
        let write = locked(&host.writes)[0].clone();
        assert_eq!((write.lent_for.as_deref(), write.primary, write.index, write.failures.len()), (Some("turn-1"), None, 0, 0));

        // Nobody comes after it: a failure of the picked model surfaces, although the session has a chain, and nothing goes back in the turn.
        assert!(!hop.refresh_has_fallbacks().await && !hop.has_remaining_fallbacks());
        let failed = ProviderError::new(ErrorKind::QuotaExhausted, mixdog_core_api::domain::provider::DeliveryState::NotSent);
        assert!(matches!(RouteFallback::advance(&hop, failed, None).await, RouteDecision::Surface(_)));
        assert!(RouteFallback::reconsider(&hop, None).await.unwrap().is_none());
        assert!(matches!(hop.lend(&cyber(), 0, None).await, TakeOver::Nobody), "once in a turn");
        assert_eq!(locked(&host.writes).len(), 1);
    }

    #[tokio::test]
    async fn nobody_is_asked_unless_the_person_picked_another_model() {
        let route = json!({ "provider": "local", "model": "fixture" });
        for choice in [
            Value::Null,
            json!({ "by": "provider", "route": route }),
            json!({ "by": "nobody", "route": route }),
            json!({ "by": "model" }),
            // The session is on the picked model itself.
            json!({ "by": "model", "route": { "provider": "anthropic-api", "model": "claude-opus-5-1" } }),
        ] {
            let (host, _, answer) = asked(Host::new(choice.clone()), 0).await;
            assert!(matches!(answer, TakeOver::Nobody), "{choice}");
            assert!(locked(&host.writes).is_empty());
        }
    }

    #[tokio::test]
    async fn a_picked_model_that_cannot_go_on_says_why_and_the_session_is_not_touched() {
        let signed_out = RouteReadiness::Unauthenticated { reason: Some("no key".into()) };
        let agent = json!({ "by": "model", "route": { "provider": "acp-antigravity", "model": "neon" } });
        for (host, tokens, cause) in [
            (Host { readiness: signed_out, ..Host::picked() }, 0, "auth_required"),
            (Host { readiness: RouteReadiness::Exhausted, ..Host::picked() }, 0, "quota_exhausted"),
            (Host { readiness: RouteReadiness::Unavailable { reason: Some("local is turned off".into()) }, ..Host::picked() }, 0, "unavailable"),
            (Host::picked(), 180_001, "context_overflow"),
            (Host { failing: Some("the log is full"), ..Host::picked() }, 0, "unavailable"),
            (Host::new(agent), 0, "not_in_a_turn"),
        ] {
            let (host, hop, answer) = asked(host, tokens).await;
            let TakeOver::Cannot(told) = answer else { panic!("{cause}") };
            assert_eq!((told.notice.code.as_str(), told.notice.params["cause"].as_str()), ("safeguard-fallback-unavailable", cause));
            assert_eq!(told.notice.params["reason"], "safeguard_cyber", "both reasons");
            assert!(!told.notice.detail.is_some_and(|detail| detail.contains("turned off")), "a provider's id is no word for a person");
            assert_eq!(host.session().unwrap()["model"], "claude-opus-5-1");
            assert!(!hop.is_lent());
        }
        // A window that is not known is no reason to stop.
        assert!(matches!(asked(Host { window: None, ..Host::picked() }, 900_000).await.2, TakeOver::Goes(_)));
    }

    /// An agent that is started while the turn is lent, and a look at the next turn, go by the session's own model.
    #[tokio::test]
    async fn the_next_turn_is_the_sessions_own_while_this_one_is_lent() {
        use crate::run_host::route_chain::{next_turn_header, next_turn_route};
        let own = Host::picked().session().unwrap().as_object().cloned().unwrap();
        let mut hop = mixdog_store::schema::record::HeaderChange::default();
        hop.set.extend([("provider".to_owned(), json!("local")), ("model".to_owned(), json!("fixture"))]);
        mixdog_agent::lent_turn::header::lend(&own, &mut hop, "turn-1", 1);
        let mut lent = own.clone();
        lent.extend(hop.set);
        let lent = Value::Object(lent);
        assert_eq!((&lent["model"], &next_turn_header(&lent)["model"]), (&json!("fixture"), &json!("claude-opus-5-1")));
        let route = next_turn_route(&lent, &Host::picked().config, &NoBots).await.unwrap().unwrap();
        assert_eq!((&route["provider"], &route["model"], &route["fallbacks"][0]["model"]), (&json!("anthropic"), &json!("claude-opus-5-1"), &json!("gpt")));
    }
}
