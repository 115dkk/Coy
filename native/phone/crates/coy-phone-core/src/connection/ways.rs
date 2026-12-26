//! How a conversation goes on that a limit or an error has stopped. Which ways there are is decided as for the desktop
//! ([`coy_presentation::Stop::ways`]). Here is looked up what that goes by, and the core is told which of them the person wants.

use coy_presentation::{Around, Refused, Spent, Stop, StoppedBy, WayOn, last_stop, still_spent};

use super::*;
use crate::usage::now;

const RETRY: &str = "turn/retryFailed";
const SCHEDULE: &str = "thread/quotaResume/schedule";
const CANCEL: &str = "thread/quotaResume/cancel";
const CONTINUE_IN: &str = "thread/continueInModel";

/// The ways on at the end of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaysOn {
    /// The row that says why it has stopped.
    pub row: String,
    /// The core's name for the turn that goes on.
    pub turn: String,
    /// In the order in which they are shown, never without any.
    pub ways: Vec<WayOn>,
}

impl Inner {
    /// The stop that the conversation ends with, and the row that says it, while nothing goes on in it. That of an agent is its lead's to settle.
    fn stop_of(&self, session: &str) -> Option<(String, Stop)> {
        if !lock(&self.list).is_persons(session) || self.model.activity(session).is_some() {
            return None;
        }
        let rows = self.model.rows(session);
        last_stop(&rows).map(|(at, stop)| (rows[at].id().to_owned(), stop.clone()))
    }

    /// The limit that the conversation has run into at its end.
    fn limit_of(&self, session: &str) -> Option<Spent> {
        let (_, stop) = self.stop_of(session)?;
        if let StoppedBy::Limit(spent) = stop.by { Some(spent) } else { None }
    }

    /// Whether a turn that `spent` has stopped cannot go on in a model: that limit is for it, or its own is used up as well. That another one is,
    /// a provider may have said to a turn before what it says in its numbers, which the core asks for now and then.
    fn left_out(&self, spent: Spent) -> impl Fn(&Choice) -> bool {
        let now = now();
        let others = self.model.lanes().into_iter().flat_map(|lane| still_spent(&self.model.rows(&lane.thread_id), now).cloned().collect::<Vec<_>>());
        let spent: Vec<Spent> = [spent].into_iter().chain(others).collect();
        let limits = lock(&self.known).limits().to_vec();
        move |model| {
            let is_spent = || limits.iter().any(|limits| limits.id == model.provider && limits.is_spent(&model.id, now));
            spent.iter().any(|spent| spent.stops(&model.provider, &model.id)) || is_spent()
        }
    }

    pub(super) fn ways_on(&self, session: &str) -> Option<WaysOn> {
        let (row, stop) = self.stop_of(session)?;
        let has_other = match &stop.by {
            StoppedBy::Limit(spent) => {
                let left_out = self.left_out(spent.clone());
                let known = lock(&self.known);
                // Until they were read there may be one, as there is for most people.
                known.models().is_empty() || known.models().iter().any(|model| !left_out(model))
            }
            StoppedBy::PassingError => false,
        };
        let route = self.model.route(session);
        let route = route.as_ref().and_then(|route| Some((route.provider.as_deref()?, route.model.as_deref()?)));
        let mut ways = stop.ways(Around { route, plan: self.model.plan(session), has_other, now: now() });
        let lacks = lock(&self.lacks);
        ways.retain(|way| !lacks.contains(if matches!(way, WayOn::WhenReset(_)) { SCHEDULE } else { RETRY }));
        (!ways.is_empty()).then_some(WaysOn { row, turn: stop.turn, ways })
    }

    /// The route that goes on in `model`: on the effort in use where it offers that one, else on its own, with what was last chosen for it.
    fn route_to(&self, session: &str, provider: &str, model: &str) -> Json {
        let mut route = json!({ "provider": provider, "model": model });
        let known = lock(&self.known);
        let Some(choice) = known.models().iter().find(|known| known.provider == provider && known.id == model) else { return route };
        let in_use = self.model.route(session).and_then(|route| route.effort).filter(|effort| choice.efforts.contains(effort));
        if let Some(effort) = in_use.or_else(|| choice.effort.clone()) {
            route["effort"] = json!(effort);
        }
        // An empty set too: without one the core would take those that another session chose for the model.
        route["modelParameters"] = json!(choice.parameters);
        route
    }

    /// Asks the core for the way. What it answers, or why it refuses.
    async fn ask_for(&self, method: &'static str, params: Json, way: WayOn) -> Result<Result<Json, Refused>, PhoneError> {
        match self.client().await?.call_raw(method, params, CallOptions::default()).await.map_err(PhoneError::from) {
            Ok(answer) => Ok(Ok(answer)),
            Err(PhoneError::Refused { code, message }) => {
                if matches!(code.as_deref(), Some("methodNotFound" | "permissionDenied")) {
                    lock(&self.lacks).insert(method);
                    self.touched.notify_one();
                }
                Ok(Err(Refused::read(way, &message)))
            }
            Err(error) => Err(error),
        }
    }

    async fn retry(&self, session: &str, turn: &str, way: WayOn) -> Result<Option<Refused>, PhoneError> {
        let answer = self.ask_for(RETRY, json!({ "threadId": session, "turnKey": turn }), way).await?;
        Ok(answer.map_or_else(Some, |went| (went != true).then_some(Refused::NothingWent)))
    }
}

impl Connection {
    /// Reads what decides which ways on a conversation has that a limit has stopped: the models, and which of them have none left either. The
    /// ways come with its state.
    pub async fn look_for_ways(&self, session: &str) -> Result<(), PhoneError> {
        let Some(spent) = self.inner.limit_of(session) else { return Ok(()) };
        // Another provider's limit may be used up as well.
        let asked = self.ask_limits(&spent.provider, false).await;
        if lock(&self.inner.known).models().is_empty() {
            let client = self.inner.client().await?;
            // The quick answer has every model once the core has loaded them, and one is enough to know.
            let left_out = self.inner.left_out(spent);
            let models = match read_models(&client, true).await? {
                models if models.iter().any(|model| !left_out(model)) => models,
                _ => read_models(&client, false).await?,
            };
            lock(&self.inner.known).read_models(models);
            self.inner.touched.notify_one();
        }
        asked
    }

    /// The models that the stopped conversation can go on in, in the order of the desktop's picker. None when it is not stopped by a limit.
    pub async fn models_to_go_on(&self, session: &str) -> Result<Vec<Provider>, PhoneError> {
        let client = self.inner.client().await?;
        let mut models = read_models(&client, false).await?;
        lock(&self.inner.known).read_models(models.clone());
        self.inner.touched.notify_one();
        let Some(spent) = self.inner.limit_of(session) else { return Ok(Vec::new()) };
        let left_out = self.inner.left_out(spent);
        models.retain(|model| !left_out(model));
        Ok(providers(&client, &models))
    }

    /// Has the turn go on where it stopped, in the model that the conversation has. `None` when it does.
    pub async fn go_on(&self, session: &str, turn: &str) -> Result<Option<Refused>, PhoneError> {
        self.inner.retry(session, turn, WayOn::Now).await
    }

    /// Has the core go on by itself once the limit starts anew.
    pub async fn go_on_later(&self, session: &str) -> Result<Option<Refused>, PhoneError> {
        Ok(self.inner.ask_for(SCHEDULE, json!({ "threadId": session }), WayOn::WhenReset(0)).await?.err())
    }

    /// The core is not to go on by itself.
    pub async fn stop_waiting(&self, session: &str) -> Result<(), PhoneError> {
        self.inner.client().await?.call_raw(CANCEL, json!({ "threadId": session }), CallOptions::default()).await?;
        Ok(())
    }

    /// Has the turn go on in another model, which the conversation keeps.
    pub async fn go_on_in(&self, session: &str, turn: &str, provider: &str, model: &str) -> Result<Option<Refused>, PhoneError> {
        let stop = self.inner.stop_of(session).map(|(_, stop)| stop).filter(|stop| stop.turn == turn);
        let mut route = self.inner.route_to(session, provider, model);
        // The core has a call for the change after a limit. It refuses it where the provider has not said what the limit is for, and then the
        // model is changed as at any other time.
        let is_on_record = matches!(&stop, Some(Stop { by: StoppedBy::Limit(spent), .. }) if spent.on_record);
        let method = if is_on_record && !lock(&self.inner.lacks).contains(CONTINUE_IN) { CONTINUE_IN } else { "route/set" };
        if method != CONTINUE_IN {
            route["applyToCurrentSession"] = json!(true);
            route["keepMainModel"] = json!(true);
        }
        if let Err(refused) = self.inner.ask_for(method, json!({ "threadId": session, "route": route }), WayOn::OtherModel).await? {
            return Ok(Some(refused));
        }
        // Something may have begun while the person was looking through the list. Then the model is only changed.
        if stop.is_none() { Ok(None) } else { self.inner.retry(session, turn, WayOn::OtherModel).await }
    }
}
