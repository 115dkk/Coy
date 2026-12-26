//! What the window does for a turn that a limit or an error has stopped: it says which ways on there are at the end of each conversation, and tells
//! the core which of them the person wants. The core's own plan to go on once the limit starts anew stands over the message field.

use std::time::Duration;

use coy_presentation::{Around, Spent, Stop, StoppedBy, WayOn};
use mixdog_app_server_client::CallOptions;
use serde_json::{Value, json};

use super::*;
use crate::limits::Quotas;
use crate::model_picker::{GoesOnIn, LeftOut, ModelChoice, ModelPicker};
use crate::strings::now_ms;
use crate::transcript::WaysOn;
use crate::wait_strip::{CancelWait, WaitStrip};

/// The core did as it was told and nothing goes on for it: the turn is not the last one any more, or something else is on its way.
const NOTHING_WENT: &str = "Unable to resume this turn. Check its status or send a new message.";
const CANNOT_BE_PLANNED: &str = "This turn cannot be resumed automatically. Send a new message to continue.";
const MODEL_REFUSED: &str = "The conversation cannot continue in this model. Choose another one.";

/// What the person has asked for at the end of a conversation.
#[derive(Default)]
pub(super) struct Asked {
    /// The turns, by their sessions, for which a press is on its way or has gone: the core takes each once.
    pressed: HashMap<String, String>,
    /// Why the last one did not go, with the turn that it was for.
    refused: HashMap<String, (String, SharedString)>,
    /// Sessions whose plan is being cancelled.
    cancelling: HashSet<String>,
    /// When the next limit of a session that is shown starts anew, and its end offers something else.
    due: Option<(i64, Task<()>)>,
}

impl Asked {
    pub(super) fn forget(&mut self) {
        *self = Asked::default();
    }
}

/// Why the core did not do it, as a key of the catalogs.
fn refusal(way: WayOn, said: &str) -> &'static str {
    match way {
        // It has no code for any of these.
        _ if said == CANNOT_BE_PLANNED => CANNOT_BE_PLANNED,
        _ if said.starts_with("latest turn did not fail") => NOTHING_WENT,
        WayOn::OtherModel => MODEL_REFUSED,
        WayOn::WhenReset(_) | WayOn::Now | WayOn::Again => NOTHING_WENT,
    }
}

impl Core {
    /// `turn/retryFailed`: the failed turn goes on where it stopped, in the model that the session has now. False when it cannot.
    async fn go_on(client: Arc<Client>, thread: String, turn: String) -> Result<bool, ClientError> {
        let answer = client.call_raw("turn/retryFailed", json!({ "threadId": thread, "turnKey": turn }), CallOptions::default()).await?;
        Ok(answer == true)
    }

    /// The same in the model of `route`, which the session keeps. The core has a call for the change after a limit (`thread/continueInModel`). It
    /// refuses it where the provider has not said what the limit is for, and then the model is changed as at any other time.
    async fn go_on_in(client: Arc<Client>, thread: String, turn: String, route: Value, on_record: bool) -> Result<bool, ClientError> {
        if on_record {
            client.call_raw("thread/continueInModel", json!({ "threadId": thread, "route": route }), CallOptions::default()).await?;
        } else {
            Self::set_route(client.clone(), thread.clone(), route).await?;
        }
        Self::go_on(client, thread, turn).await
    }

    /// `thread/quotaResume/schedule` and `/cancel`: whether the core goes on by itself once the limit starts anew.
    async fn plan_to_go_on(client: Arc<Client>, thread: String, on: bool) -> Result<bool, ClientError> {
        let method = if on { "thread/quotaResume/schedule" } else { "thread/quotaResume/cancel" };
        client.call_raw(method, json!({ "threadId": thread }), CallOptions::default()).await.map(|_| true)
    }
}

impl Shell {
    /// The models that a turn cannot go on in: those that its own limit is for, and those whose limit is used up as well. That another one is, a
    /// provider may have said to a turn before what it says in its numbers, which the core asks for now and then.
    fn left_out(&self, spent: Spent, cx: &mut Context<Self>) -> LeftOut {
        let (known, now) = (Quotas::shared(cx).read(cx).known().map(<[_]>::to_vec).unwrap_or_default(), now_ms());
        let transcripts = self.tabs.iter().filter_map(|tab| tab.transcript.as_ref());
        let others: Vec<Spent> = transcripts.flat_map(|transcript| transcript.read(cx).still_spent(now)).cloned().collect();
        Rc::new(move |model: &ModelChoice| {
            let is_spent = || known.iter().any(|limits| limits.id == model.provider && limits.is_spent(&model.id, now));
            [&spent].into_iter().chain(&others).any(|spent| spent.stops(&model.provider, &model.id)) || is_spent()
        })
    }

    /// The stop that the tab's conversation ends with, while nothing goes on in it. That of an agent is its lead's to settle.
    fn stop_of(&self, tab: &Tab, cx: &App) -> Option<(String, Stop)> {
        let thread = tab.thread_id.as_ref()?;
        let is_persons = self.sessions.get(thread).is_some_and(|session| session.agent_session != Some(true) && session.parent_thread_id.is_none());
        let rests = self.core.as_ref()?.model.activity(thread).is_none();
        let stop = tab.transcript.as_ref()?.read(cx).stop().filter(|_| is_persons && rests)?;
        Some((thread.clone(), stop.clone()))
    }

    fn ways_of(&self, tab: &Tab, cx: &mut Context<Self>) -> Option<WaysOn> {
        let (thread, stop) = self.stop_of(tab, cx)?;
        let has_other = match &stop.by {
            StoppedBy::Limit(spent) => {
                // Another provider's limit may be used up as well.
                Quotas::shared(cx).update(cx, |quotas, cx| quotas.look(&spent.provider, now_ms(), cx));
                let left_out = self.left_out(spent.clone(), cx);
                self.models.known.iter().any(|model| !left_out(model))
            }
            StoppedBy::PassingError => false,
        };
        let model = &self.core.as_ref()?.model;
        // As the core has it: one that is on its way to it changes nothing yet.
        let route = model.route(&thread);
        let route = route.as_ref().and_then(|route| Some((route.provider.as_deref()?, route.model.as_deref()?)));
        let plan = model.plan(&thread);
        let ways = stop.ways(Around { route, plan, has_other, now: now_ms() });
        let has_folder = !self.own_folder(&thread).is_some_and(|own| self.folders.gone(&own.folder));
        let is_free = self.blocked_reason(cx).is_none() && self.undoing(&thread, cx).is_none() && has_folder;
        let enabled = is_free && self.asked.pressed.get(&thread) != Some(&stop.turn);
        let refused = self.asked.refused.get(&thread).filter(|(turn, _)| *turn == stop.turn).map(|(_, why)| why.clone());
        Some(WaysOn { turn: stop.turn, ways, enabled, refused })
    }

    /// Hands every conversation what its end offers, and every message field the core's plan.
    pub(super) fn sync_ways(&mut self, cx: &mut Context<Self>) {
        let ready = self.state.status == LinkStatus::Ready;
        // What was pressed has gone on. Should the end that it was for be the last one again, it can be asked for once more.
        if let Some(core) = &self.core {
            self.asked.pressed.retain(|thread, _| core.model.activity(thread).is_none());
        }
        let all: Vec<_> = self.tabs.iter().map(|tab| self.ways_of(tab, cx)).collect();
        let resets = all.iter().flatten().flat_map(|ways| &ways.ways).filter_map(|way| if let WayOn::WhenReset(at) = way { Some(*at) } else { None });
        let due = resets.min();
        for (tab, ways) in self.tabs.iter().zip(all) {
            if let Some(transcript) = &tab.transcript {
                transcript.update(cx, |transcript, cx| transcript.set_ways(ways, cx));
            }
            let plan = tab.thread_id.as_ref().zip(self.core.as_ref()).and_then(|(thread, core)| core.model.plan(thread));
            let enabled = ready && tab.thread_id.as_ref().is_none_or(|thread| !self.asked.cancelling.contains(thread));
            tab.composer.read(cx).wait().clone().update(cx, |strip, cx| strip.set(plan, enabled, cx));
        }
        if self.asked.due.as_ref().map(|(at, _)| *at) != due {
            self.asked.due = due.map(|at| {
                let left = Duration::from_millis(u64::try_from(at - now_ms()).unwrap_or_default() + 500);
                let look = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(left).await;
                    let _ = this.update(cx, |shell: &mut Shell, cx| shell.sync_ways(cx));
                });
                (at, look)
            });
        }
    }

    pub(super) fn follow_wait(strip: &Entity<WaitStrip>, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe(strip, |this, strip, _: &CancelWait, cx| {
            let Some(thread) = this.tabs.iter().find(|tab| tab.composer.read(cx).wait() == &strip).and_then(|tab| tab.thread_id.clone()) else { return };
            let Some(core) = this.core.clone().filter(|_| this.asked.cancelling.insert(thread.clone())) else { return };
            let cancelling = core.spawn(Core::plan_to_go_on(core.client.clone(), thread.clone(), false));
            this.sync_ways(cx);
            cx.spawn(async move |this, cx| {
                let result = cancelling.await;
                let _ = this.update(cx, |shell, cx| {
                    shell.asked.cancelling.remove(&thread);
                    shell.sync_ways(cx);
                    shell.report(result.map(|result| result.map(drop)), cx);
                });
            })
            .detach();
        })
    }

    /// A model was picked in the list that was opened for a stopped turn.
    pub(super) fn follow_going_on(picker: &Entity<ModelPicker>, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe(picker, |this, picker, GoesOnIn(route): &GoesOnIn, cx| {
            let Some(index) = this.tabs.iter().position(|tab| *tab.composer.read(cx).picker() == picker) else { return };
            // Something may have begun while the person was looking through the list. Then the model is only changed.
            let Some((thread, stop)) = this.stop_of(&this.tabs[index], cx) else { return this.pick_route(index, route.clone(), cx) };
            let on_record = matches!(&stop.by, StoppedBy::Limit(spent) if spent.on_record);
            this.tabs[index].route = Some(route.clone());
            this.picked.insert(thread.clone(), route.clone());
            let (route, of, turn) = (route.value(), thread.clone(), stop.turn.clone());
            this.go_on(thread, stop.turn, WayOn::OtherModel, |client| Core::go_on_in(client, of, turn, route, on_record), cx);
        })
    }

    /// The person has pressed one of the ways on at the end of a conversation.
    pub(super) fn take_way(&mut self, transcript: &Entity<TranscriptView>, turn: String, way: WayOn, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.transcript.as_ref() == Some(transcript)) else { return };
        let Some((thread, stop)) = self.stop_of(tab, cx).filter(|(_, stop)| stop.turn == turn) else { return };
        let composer = tab.composer.clone();
        let of = thread.clone();
        match (way, stop.by) {
            (WayOn::OtherModel, StoppedBy::Limit(spent)) => {
                let left_out = self.left_out(spent, cx);
                composer.read(cx).picker().clone().update(cx, |picker, cx| picker.open_to_go_on(left_out, window, cx));
            }
            (WayOn::OtherModel, StoppedBy::PassingError) => {}
            (WayOn::WhenReset(_), _) => self.go_on(thread, turn, way, |client| Core::plan_to_go_on(client, of, true), cx),
            (WayOn::Now | WayOn::Again, _) => {
                let named = turn.clone();
                self.go_on(thread, turn, way, |client| Core::go_on(client, of, named), cx);
                composer.update(cx, |composer, cx| composer.focus(window, cx));
            }
        }
    }

    /// Has the core go on with `turn`, once: until it has answered, and after it has taken it, another press does nothing.
    fn go_on<F>(&mut self, thread: String, turn: String, way: WayOn, call: impl FnOnce(Arc<Client>) -> F, cx: &mut Context<Self>)
    where
        F: Future<Output = Result<bool, ClientError>> + Send + 'static,
    {
        let Some(core) = self.core.clone().filter(|_| self.asked.pressed.get(&thread) != Some(&turn)) else { return };
        self.asked.pressed.insert(thread.clone(), turn.clone());
        self.asked.refused.remove(&thread);
        self.went_on(&thread);
        self.notice = None;
        let going = core.spawn(call(core.client.clone()));
        self.sync_composers(cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = going.await;
            let _ = this.update(cx, |shell, cx| {
                let why = match &result {
                    Some(Ok(true)) => None,
                    Some(Ok(false)) => Some(NOTHING_WENT),
                    Some(Err(error)) => {
                        log::warn!("a stopped turn does not go on: {error}");
                        Some(refusal(way, &crate::account::reason(error).unwrap_or_default()))
                    }
                    // The link has gone, which the window says.
                    None => None,
                };
                if way == WayOn::OtherModel {
                    shell.picked.remove(&thread);
                }
                // What has gone stays pressed: the core takes a turn once, and says a moment later that it goes on.
                let is_over = why.is_some() || result.is_none() || matches!(way, WayOn::WhenReset(_));
                if is_over && shell.asked.pressed.get(&thread) == Some(&turn) {
                    shell.asked.pressed.remove(&thread);
                }
                if let Some(why) = why {
                    shell.asked.refused.insert(thread, (turn, t(cx, why)));
                }
                shell.sync_composers(cx);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use coy_presentation::WayOn;

    use super::{CANNOT_BE_PLANNED, MODEL_REFUSED, NOTHING_WENT, refusal};
    use crate::strings::tests::untranslated;

    #[test]
    fn what_the_core_refuses_is_told_in_the_persons_language() {
        // As `thread_route_service.rs` and `route_service.rs` say it.
        let no_limit = "latest turn did not fail on exhausted provider quota";
        assert_eq!([refusal(WayOn::OtherModel, no_limit), refusal(WayOn::WhenReset(1), &format!("{no_limit} with a known reset time"))], [NOTHING_WENT; 2]);
        assert_eq!(refusal(WayOn::WhenReset(1), "This turn cannot be resumed automatically. Send a new message to continue."), CANNOT_BE_PLANNED);
        assert_eq!(refusal(WayOn::OtherModel, "fast mode is not available for p/m"), MODEL_REFUSED);
        assert_eq!(refusal(WayOn::Again, ""), NOTHING_WENT);
        assert_eq!(untranslated([CANNOT_BE_PLANNED, MODEL_REFUSED, NOTHING_WENT]), [] as [String; 0]);
    }
}
