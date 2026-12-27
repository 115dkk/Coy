use crate::models::{ModelChoice, Parameters, parameters};
use serde_json::{Value, json};
/// The route a turn runs on, as the footer shows it: the model, then its effort.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteLabel {
    pub provider: Option<String>,
    pub model: String,
    pub effort: Option<String>,
    /// `None` when the route does not say: then those last chosen for the model hold.
    pub parameters: Option<Parameters>,
}

impl RouteLabel {
    /// From a route value (`agent/getLeadHomeRoute`, a `ModelSelection`): `provider`, `model`, `effort`, `modelParameters`.
    pub fn from_value(value: &serde_json::Value) -> Option<RouteLabel> {
        let text = |key: &str| value[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        Some(RouteLabel { provider: text("provider"), model: text("model")?, effort: text("effort"), parameters: parameters(&value["modelParameters"]) })
    }

    /// The provider as a person reads it: a custom provider's id is not a name.
    pub fn provider_name(&self) -> Option<String> {
        let provider = self.provider.as_deref()?;
        if provider.starts_with("custom-") {
            return None;
        }
        Some(provider.trim_end_matches("-oauth").to_owned())
    }
}

pub fn matches_route(model: &ModelChoice, route: &RouteLabel) -> bool {
    model.id == route.model && route.provider.as_deref() == Some(model.provider.as_str())
}

/// What the person chose for a task to run on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutePick {
    pub provider: String,
    pub model: String,
    pub effort: Option<String>,
    /// `None` leaves them to the core, which takes those last chosen for the model.
    pub parameters: Option<Parameters>,
}

impl RoutePick {
    /// `model`, on the effort last chosen for it, else on the one in use when it offers that, else on its own, with the parameters
    /// last chosen for it.
    pub fn of(model: &ModelChoice, in_use: Option<&str>) -> RoutePick {
        let kept = in_use.filter(|effort| !model.effort_chosen && model.efforts.iter().any(|offered| offered == effort)).map(str::to_owned);
        let effort = kept.or_else(|| model.effort.clone());
        RoutePick { provider: model.provider.clone(), model: model.id.clone(), effort, parameters: Some(model.parameters.clone()) }
    }

    /// The route in use, for a call that has to name it; `None` while its provider is not known.
    pub fn in_use(route: &RouteLabel) -> Option<RoutePick> {
        Some(RoutePick { provider: route.provider.clone()?, model: route.model.clone(), effort: route.effort.clone(), parameters: route.parameters.clone() })
    }

    pub fn label(&self) -> RouteLabel {
        RouteLabel { provider: Some(self.provider.clone()), model: self.model.clone(), effort: self.effort.clone(), parameters: self.parameters.clone() }
    }

    /// The core's `ModelSelection`.
    pub fn value(&self) -> Value {
        let mut route = json!({ "provider": self.provider, "model": self.model });
        if let Some(effort) = &self.effort {
            route["effort"] = json!(effort);
        }
        // An empty set too: without one the core would take those that another session chose for the model.
        if let Some(parameters) = &self.parameters {
            route["modelParameters"] = json!(parameters);
        }
        route
    }
}
