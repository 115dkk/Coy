//! Coy: who goes on when a safeguard of a provider has stopped an answer (ADR 0037, `agent.whenStopped`): another model that the provider
//! picks, one that the person picks, or nobody. Whether a request asks the provider for its own pick is one value for the process, as every
//! request goes by it, whatever it is for; the configuration tells it here alone.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Map, Value, json};

use super::admin_route::normalize_workflow_route;
use super::routes::canonical_route_provider;

type Doc = Map<String, Value>;

/// The key in the agent config.
pub const KEY: &str = "whenStopped";

const FIELDS: [&str; 2] = ["by", "route"];
const ROUTE_FIELDS: [&str; 3] = ["provider", "model", "effort"];

/// Who goes on. Nothing chosen is [`By::Provider`], as it was before there was a choice.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum By {
    #[default]
    Provider,
    Model,
    Nobody,
}

impl By {
    const NAMES: [(&'static str, Self); 3] = [("provider", Self::Provider), ("model", Self::Model), ("nobody", Self::Nobody)];

    fn named(name: Option<&Value>) -> Option<Self> {
        let name = name?.as_str()?;
        Self::NAMES.iter().find(|(own, _)| *own == name).map(|(_, by)| *by)
    }

    pub fn name(self) -> &'static str {
        Self::NAMES.iter().find(|(_, by)| *by == self).map_or("provider", |(name, _)| name)
    }
}

/// The choice as `agent` states it. `route` is kept beside every choice, so that a page can offer the last picked model again, and counts
/// only with [`By::Model`].
#[derive(Clone, PartialEq, Debug, Default)]
pub struct WhenStopped {
    pub by: By,
    pub route: Option<Value>,
}

/// `provider`, `model` and, where it names one, `effort`.
fn route_of(value: &Value) -> Option<Value> {
    let route = normalize_workflow_route(value, &Value::Object(Doc::new()), false).ok().flatten()?;
    let mut kept: Doc = ROUTE_FIELDS.iter().filter_map(|key| Some(((*key).to_owned(), route.get(*key).filter(|value| !value.is_null())?.clone()))).collect();
    let provider = canonical_route_provider(kept.get("provider")?.as_str()?);
    // `default` follows Main: that is no model of its own.
    if provider == "default" {
        return None;
    }
    kept.insert("provider".into(), Value::String(provider));
    kept.contains_key("model").then_some(Value::Object(kept))
}

impl WhenStopped {
    /// What the stored value says, `None` where it does not read: an unknown choice, or a model that is not named.
    fn read(stored: &Value) -> Option<Self> {
        let by = By::named(stored.get("by"))?;
        let route = stored.get("route").filter(|route| !route.is_null()).map(route_of);
        match (by, route) {
            (By::Model, Some(Some(route))) => Some(Self { by, route: Some(route) }),
            (By::Model, _) => None,
            (_, route) => Some(Self { by, route: route.flatten() }),
        }
    }

    /// The choice that holds. One that does not read is as none.
    pub fn of(agent: &Doc) -> Self {
        agent.get(KEY).filter(|stored| !stored.is_null()).and_then(Self::read).unwrap_or_default()
    }

    /// The model that the person picked to go on.
    pub fn picked(agent: &Doc) -> Option<Value> {
        let choice = Self::of(agent);
        choice.route.filter(|_| choice.by == By::Model)
    }

    /// The choice for a page, which also says when what is stored counts for nothing.
    pub fn view(agent: &Doc) -> Value {
        let choice = Self::of(agent);
        let unread = agent.get(KEY).is_some_and(|stored| !stored.is_null() && Self::read(stored).is_none());
        let mut view = json!({ "by": choice.by.name(), "unread": unread });
        if let Some(route) = choice.route {
            view["route"] = route;
        }
        view
    }

    /// `input` over what `agent` states, as the section to store. A picked model that was named before stays beside another choice.
    pub fn section(agent: &Doc, input: &Value) -> Result<Self, String> {
        let input = input.as_object().ok_or("usage: whenStopped is an object with by and route")?;
        if let Some(unknown) = input.keys().find(|key| !FIELDS.contains(&key.as_str())) {
            return Err(format!("whenStopped has no field {unknown} (it has {})", FIELDS.join(", ")));
        }
        let mut next = Self::of(agent);
        if let Some(route) = input.get("route") {
            if let Some(unknown) = route.as_object().and_then(|route| route.keys().find(|key| !ROUTE_FIELDS.contains(&key.as_str()))) {
                return Err(format!("the route of whenStopped has no field {unknown} (it has {})", ROUTE_FIELDS.join(", ")));
            }
            next.route = if route.is_null() { None } else { Some(route_of(route).ok_or("the route of whenStopped needs a provider and a model")?) };
        }
        if let Some(by) = input.get("by") {
            next.by = By::named(Some(by)).ok_or("usage: by is provider, model or nobody")?;
        }
        if next.by == By::Model && next.route.is_none() {
            return Err("pick the model that goes on: route with a provider and a model".into());
        }
        Ok(next)
    }

    pub fn stored(&self) -> Value {
        let mut stored = json!({ "by": self.by.name() });
        if let Some(route) = &self.route {
            stored["route"] = route.clone();
        }
        stored
    }
}

static PROVIDER_PICKS: AtomicBool = AtomicBool::new(true);

/// Takes over what the agent config says now.
pub fn adopt(agent: &Doc) {
    PROVIDER_PICKS.store(WhenStopped::of(agent).by == By::Provider, Ordering::Release);
}

/// Whether a request asks its provider to let another model of the provider's go on.
pub fn provider_picks() -> bool {
    PROVIDER_PICKS.load(Ordering::Acquire)
}

/// The requests with `parameters` ask `provider` for no pick, because an agent goes on with its own fallback model. Only Anthropic has a pick, and
/// others would be sent a parameter that they do not know.
pub fn ask_no_pick(provider: &str, parameters: &mut Option<Value>) {
    if !provider.starts_with("anthropic") {
        return;
    }
    let mut asked = parameters.take().filter(Value::is_object).unwrap_or_else(|| json!({}));
    asked["serverFallback"] = Value::Bool(false);
    *parameters = Some(asked);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(stored: Value) -> Doc {
        json!({ KEY: stored }).as_object().unwrap().clone()
    }

    #[test]
    fn only_anthropic_is_asked_for_no_pick() {
        for provider in ["anthropic", "anthropic-oauth"] {
            let (mut none, mut some) = (None, Some(json!({ "cacheStrategy": { "messages": "1h" } })));
            ask_no_pick(provider, &mut none);
            ask_no_pick(provider, &mut some);
            assert_eq!(none, Some(json!({ "serverFallback": false })));
            assert_eq!(some, Some(json!({ "cacheStrategy": { "messages": "1h" }, "serverFallback": false })), "what else is asked stays");
        }
        let mut other = None;
        ask_no_pick("openai-oauth", &mut other);
        assert_eq!(other, None);
    }

    #[test]
    fn a_choice_that_does_not_read_is_as_none_and_the_page_can_say_so() {
        let model = json!({ "provider": "openai-oauth", "model": "gpt-5.5" });
        let read = |stored: Value| {
            let view = WhenStopped::view(&agent(stored));
            (view["by"].as_str().unwrap().to_owned(), view["unread"] == true)
        };
        assert_eq!(WhenStopped::view(&Doc::new()), json!({ "by": "provider", "unread": false }), "nothing chosen");
        assert_eq!(read(Value::Null), ("provider".into(), false));
        assert_eq!(read(json!({ "by": "nobody" })), ("nobody".into(), false));
        assert_eq!(read(json!({ "by": "model", "route": model })), ("model".into(), false));
        for unread in [
            json!({ "by": "claude" }),
            json!({ "by": 1 }),
            json!("nobody"),
            json!([]),
            json!({ "route": model }),
            json!({ "by": "model" }),
            json!({ "by": "model", "route": { "provider": "openai" } }),
            json!({ "by": "model", "route": { "provider": "default", "model": "default" } }),
        ] {
            assert_eq!(read(unread.clone()), ("provider".into(), true), "{unread}");
        }
    }

    #[test]
    fn the_picked_model_counts_only_where_a_model_goes_on() {
        let route = json!({ "provider": "openai-api", "model": "gpt-5.5", "effort": "high", "fast": true });
        let kept = json!({ "provider": "openai", "model": "gpt-5.5", "effort": "high" });
        assert_eq!(WhenStopped::picked(&agent(json!({ "by": "model", "route": route }))), Some(kept.clone()));
        let nobody = agent(json!({ "by": "nobody", "route": route }));
        assert_eq!(WhenStopped::picked(&nobody), None);
        assert_eq!(WhenStopped::view(&nobody)["route"], kept, "the page can offer it again");
    }

    #[test]
    fn a_change_keeps_what_it_does_not_name_and_refuses_what_would_count_for_nothing() {
        let pick = json!({ "provider": "openai", "model": "gpt-5.5" });
        let change = |agent: &Doc, input: Value| WhenStopped::section(agent, &input).map(|next| next.stored());
        let picked = change(&Doc::new(), json!({ "by": "model", "route": pick })).unwrap();
        assert_eq!(picked, json!({ "by": "model", "route": pick }));
        let nobody = change(&agent(picked), json!({ "by": "nobody" })).unwrap();
        assert_eq!(nobody, json!({ "by": "nobody", "route": pick }));
        assert_eq!(change(&agent(nobody.clone()), json!({ "by": "model" })).unwrap(), json!({ "by": "model", "route": pick }), "picked again");
        assert_eq!(change(&agent(nobody), json!({ "route": null })).unwrap(), json!({ "by": "nobody" }));
        for (input, why) in [
            (json!({ "by": "model" }), "pick the model"),
            (json!({ "by": "claude" }), "usage: by is"),
            (json!({ "who": "nobody" }), "no field who"),
            (json!({ "by": "model", "route": { "provider": "openai" } }), "needs a provider and a model"),
            (json!({ "by": "model", "route": { "provider": "openai", "model": "m", "fallbacks": [] } }), "no field fallbacks"),
            (json!([]), "is an object"),
        ] {
            assert!(change(&Doc::new(), input.clone()).unwrap_err().contains(why), "{input}");
        }
    }
}
