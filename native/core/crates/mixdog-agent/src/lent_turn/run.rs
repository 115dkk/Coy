//! The loop's part of a lent turn: it asks the host for the picked model where a safeguard stopped the answer, sends on it for the rest of the
//! turn, and ends the turn with both reasons where the picked model cannot go on either. There is one loan in a turn.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;

use mixdog_core_api::domain::provider::ProviderAdapter;
use mixdog_core_api::domain::provider::ProviderError;
use mixdog_core_api::domain::provider::Role;
use mixdog_core_api::domain::provider::StopReason;
use mixdog_core_api::domain::provider::Usage;
use serde_json::Value;

use super::Stop;
use super::TakeOver;
use super::Told;
use super::Why;
use super::tell;
use crate::env::RouteSwitch;
use crate::env::RunEvent;
use crate::env::Stage;
use crate::env::Tone;
use crate::env::or_cancelled;
use crate::message::AgentMessage;
use crate::message::Source;
use crate::recovery::strip_provider_replay;
use crate::response::ModelResponse;
use crate::run::AgentError;
use crate::run::CacheReadings;
use crate::run::Run;
use crate::run::add_usage;

/// The first model had begun to write, and what it wrote stays. The picked model reads it as an answer that broke off: some providers take no
/// request that ends with an answer.
const GO_ON_PROMPT: &str =
    "[mixdog-runtime] Another model wrote the text above and was cut off there. Go on with the task from where it stopped, without repeating what it wrote.";

/// How the session's own model was stopped, which is how the turn ends if the picked one cannot go on.
pub(crate) enum First {
    Answer(Box<ModelResponse>),
    Error(Box<ProviderError>),
}

/// A loan that begins once the calls of the stopped answer have run ([`Run::begin_loan`]).
pub(crate) struct Lending {
    switch: Box<RouteSwitch>,
    stop: Stop,
    first: First,
}

pub(crate) struct Lent {
    stop: Stop,
    from: String,
    to: String,
    first: First,
    /// The answers of the session's own model, by id, and how many messages there were: one without an id is known by its place. Their thinking
    /// stays with them, and is left out of what the picked model is sent.
    own: HashSet<String>,
    before: usize,
    provider: Arc<dyn ProviderAdapter>,
    /// What the run knows of the own model's cache and wire: the session has it again after the turn.
    cache: CacheReadings,
    wire_route: Option<Value>,
}

impl Run {
    fn tell(&self, told: Told) {
        self.emit(RunEvent::Stage(Stage::CodedNotice { message: told.message, tone: Tone::Warn, notice: told.notice }));
    }

    /// The size of the conversation as far as it is known: the last reading of a provider, or the estimate, whichever is larger.
    async fn conversation_tokens(&mut self) -> u64 {
        let read = self.context.tokens.unwrap_or(0);
        let Some(compactor) = self.env.compactor.clone() else { return read };
        self.prepare_compactor(compactor.as_ref()).await;
        compactor.estimate_tokens(&self.messages).max(read)
    }

    /// `unsettled`: what the stopped answer used, where the run has not counted it yet. It is the session's own model's.
    async fn ask_for_the_picked(&mut self, stop: &Stop, unsettled: Option<&Usage>) -> Result<TakeOver, AgentError> {
        let Some(route) = self.env.route.clone() else { return Ok(TakeOver::Nobody) };
        let (tokens, counted) = (self.conversation_tokens().await, self.last_usage.clone());
        let usage = match unsettled {
            Some(used) => Some(add_usage(counted, used)),
            None => counted,
        };
        or_cancelled(&self.cancel, route.take_over(stop, tokens, usage.as_ref())).await.ok_or(AgentError::Aborted)
    }

    fn lend(&mut self, switch: RouteSwitch, stop: Stop, first: First) {
        let named = |name: &str| switch.notice_payload.as_ref().and_then(|told| told.params.get(name)).cloned().unwrap_or_default();
        self.lent = Some(Lent {
            stop,
            from: named("from"),
            to: named("to"),
            first,
            own: self.messages.iter().filter(|message| message.role() == Role::Assistant).filter_map(|message| message.message_id.clone()).collect(),
            before: self.messages.len(),
            provider: Arc::clone(&self.provider),
            cache: self.carry.cache.clone(),
            wire_route: self.carry.wire_route.clone(),
        });
        self.seat_route(switch);
        // The session's conversation is not cut to the window of a model that has it for one turn, and the book of its cache is not the
        // place for what another model is sent.
        self.config.compact = None;
        self.config.options.tail_gate = None;
    }

    /// An answer ended with a refusal. `Some`: the picked model goes on, or the turn ends here because it cannot. `None`: nobody is picked
    /// for this stop.
    pub(crate) async fn hand_on_answer(&mut self, response: &ModelResponse) -> Result<Option<Ended>, AgentError> {
        if let Some(lent) = &self.lent {
            let second = response.refusal_category();
            self.tell(tell::stopped_too(&lent.from, &lent.to, &lent.stop, second.as_deref()));
            return Ok(Some(Ended::Turn));
        }
        let Some(stop) = Stop::of_answer(self.provider.id().as_str(), &self.model, response) else { return Ok(None) };
        match self.ask_for_the_picked(&stop, None).await? {
            TakeOver::Nobody => Ok(None),
            TakeOver::Cannot(told) => {
                self.tell(told);
                Ok(Some(Ended::Turn))
            }
            TakeOver::Goes(switch) => {
                // What it had shown by then is kept as narration, as where the same model tries again.
                if response.has_content() && self.commit_intermediate(response).await? {
                    self.record_segment(&response.content, true);
                }
                self.lend(*switch, stop, First::Answer(Box::new(response.clone())));
                self.go_on_after_narration().await?;
                Ok(Some(Ended::Answer))
            }
        }
    }

    /// A request ended with an error of a safeguard. `true`: the picked model goes on. The error stays the turn's end otherwise.
    /// `kept`: what of the broken answer was shown and stays, and whether cards of calls were shown with it.
    pub(crate) async fn hand_on_error(&mut self, error: &ProviderError, kept: Option<(&ModelResponse, bool)>) -> Result<bool, AgentError> {
        // A stop of the picked model ends the loan ([`Self::lent_turn_failed`]).
        let Some(stop) = Stop::of_error(error).filter(|_| self.lent.is_none()) else { return Ok(false) };
        match self.ask_for_the_picked(&stop, None).await? {
            TakeOver::Nobody => Ok(false),
            TakeOver::Cannot(told) => {
                self.tell(told);
                Ok(false)
            }
            TakeOver::Goes(switch) => {
                if let Some((shown, cards)) = kept {
                    self.commit_kept(shown.clone(), cards).await?;
                }
                self.lend(*switch, stop, First::Error(Box::new(error.clone())));
                self.go_on_after_narration().await?;
                Ok(true)
            }
        }
    }

    /// As [`Self::hand_on_error`], where calls of the stopped answer had come whole. They run first, as those of a stream that broke off do, and
    /// the picked model reads what they say. The answer and its calls are still the session's own model's.
    pub(crate) async fn hand_on_after_calls(&mut self, error: &ProviderError, partial: &ModelResponse) -> Result<bool, AgentError> {
        let Some(stop) = Stop::of_error(error).filter(|_| self.lent.is_none()) else { return Ok(false) };
        match self.ask_for_the_picked(&stop, Some(&partial.usage)).await? {
            TakeOver::Nobody => Ok(false),
            TakeOver::Cannot(told) => {
                self.tell(told);
                Ok(false)
            }
            TakeOver::Goes(switch) => {
                self.lending = Some(Lending { switch, stop, first: First::Error(Box::new(error.clone())) });
                Ok(true)
            }
        }
    }

    /// The same for an answer that ended with a refusal after calls of it had come whole. Its calls run in any case, as they always did. Where
    /// nobody goes on the same model is asked again, and says for itself whether that was the end.
    pub(crate) async fn hand_on_answer_with_calls(&mut self, response: &ModelResponse) -> Result<(), AgentError> {
        let stop = Stop::of_answer(self.provider.id().as_str(), &self.model, response);
        let Some(stop) = stop.filter(|_| self.lent.is_none()) else { return Ok(()) };
        if let TakeOver::Goes(switch) = self.ask_for_the_picked(&stop, None).await? {
            self.lending = Some(Lending { switch, stop, first: First::Answer(Box::new(response.clone())) });
        }
        Ok(())
    }

    /// The calls of the stopped answer have run: from here on the picked model has the turn.
    pub(crate) fn begin_loan(&mut self) {
        if let Some(Lending { switch, stop, first }) = self.lending.take() {
            self.lend(*switch, stop, first);
        }
    }

    async fn go_on_after_narration(&mut self) -> Result<(), AgentError> {
        if self.messages.last().is_some_and(|message| message.role() == Role::Assistant) {
            self.push(AgentMessage::sourced(Source::RefusalRecovery, GO_ON_PROMPT)).await?;
        }
        Ok(())
    }

    /// The picked model failed. The turn ends as the first stop ended it, with a line that says why the other one did not go on: the failure
    /// is of a model that the session is not on, and must not become the session's own (its quota, its sign-in). Any other end of the run
    /// (the person stops it, the session is gone) is what it is.
    pub(crate) async fn lent_turn_failed(&mut self, error: AgentError) -> Result<(), AgentError> {
        let Some(lent) = &self.lent else { return Err(error) };
        let told = match &error {
            AgentError::Provider(error) if Stop::is_one(error) => {
                let second = Stop::of_error(error).and_then(|stop| stop.topic);
                tell::stopped_too(&lent.from, &lent.to, &lent.stop, second.as_deref())
            }
            AgentError::Provider(error) => tell::cannot(&lent.from, &lent.to, &lent.stop, &Why::of(error)),
            AgentError::ContextOverflow(overflow) => {
                let why = Why::new("context_overflow").detail(overflow.cause.as_deref().unwrap_or_default());
                tell::cannot(&lent.from, &lent.to, &lent.stop, &why)
            }
            _ => return Err(error),
        };
        let ended = match &lent.first {
            First::Error(first) => Err(AgentError::Provider(first.clone())),
            First::Answer(first) => Ok(ModelResponse {
                stop: Some(StopReason::Refusal),
                model: first.model.clone(),
                provider_metadata: first.provider_metadata.clone(),
                ..ModelResponse::default()
            }),
        };
        let own = Arc::clone(&lent.provider);
        tracing::warn!(session = self.config.thread_id.as_str(), "the model that went on for a stopped one failed: {error}");
        self.tell(told);
        match ended {
            Err(first) => {
                // The failure is told as one of the provider that it came from.
                self.provider = own;
                Err(first)
            }
            Ok(response) => {
                let response = self.no_tool.finalize(response);
                if !self.no_tool.stop_asked {
                    self.hold_stop(None).await?;
                }
                self.response = Some(response);
                Ok(())
            }
        }
    }

    /// The conversation as the model that is asked now may have it: on a loan without the thinking that the session's own model wrote, which
    /// no other model can read. The session keeps it.
    pub(crate) fn messages_to_send(&self) -> Cow<'_, [AgentMessage]> {
        let Some(lent) = &self.lent else { return Cow::Borrowed(&self.messages) };
        let own = |at: usize, message: &AgentMessage| match &message.message_id {
            Some(id) => lent.own.contains(id),
            None => at < lent.before,
        };
        let sent = self.messages.iter().enumerate().map(|(at, message)| {
            let mut sent = message.clone();
            if message.role() == Role::Assistant && own(at, message) {
                sent.message = strip_provider_replay(&message.message);
            }
            sent
        });
        Cow::Owned(sent.collect())
    }

    /// The run is over: what it hands back to the session about the cache, the wire and the provider's thread is of the session's own model.
    pub(crate) fn end_loan(&mut self) {
        let Some(lent) = &self.lent else { return };
        self.carry.cache = CacheReadings { changed: true, ..lent.cache.clone() };
        self.carry.wire_route = lent.wire_route.clone();
        self.carry.prefix_guard = None;
        self.provider_state = None;
        self.provider_state_changed = false;
    }
}

/// What a stopped answer came to, where somebody was picked to go on.
pub(crate) enum Ended {
    /// The answer: the picked model goes on.
    Answer,
    /// The turn: the picked model cannot, or was stopped as well.
    Turn,
}
