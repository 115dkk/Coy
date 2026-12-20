//! ADR 0012: a route's row never says Auto (the UI's "Auto" against "a level") any more, whatever the model takes,
//! whatever the route saved and whatever the endpoint refused. The turn judge that Auto once named never runs, so the
//! row's old promise to match it is gone; the cases below cover every way the row used to decide.

use std::collections::HashMap;

use mixdog_ai::effort::{RejectionEntry, anthropic_ladder_row, effort_items_for, effort_options_for, rejection_key};
use mixdog_ai::service::admin_models::{HydrationFacts, hydrate_provider_model_row};
use mixdog_ai::service::admin_route::Obj;
use mixdog_ai::service::effort_configuration::{UnsupportedEfforts, effort_configuration_mode};
use serde_json::{Value, json};

struct Real {
    unsupported: UnsupportedEfforts,
    rejections: HashMap<String, RejectionEntry>,
    /// What an Anthropic route's wire builder accepts (`anthropicEffortLevelsFor`).
    anthropic_levels: Vec<String>,
}

impl Real {
    fn rejected(&self, provider: &str, row: &Value) -> Option<&RejectionEntry> {
        self.rejections.get(&rejection_key(provider, row["id"].as_str().unwrap()))
    }
}

impl HydrationFacts for Real {
    fn fast_capable(&self, _: &str, _: &Value) -> bool {
        false
    }
    fn ultrafast_capable(&self, _: &str, _: &Value) -> bool {
        false
    }
    fn effort_items(&self, provider: &str, row: &Value) -> Value {
        let items = effort_items_for(provider, row, None, self.rejected(provider, row));
        Value::Array(items.into_iter().map(|i| json!({ "value": i.value })).collect())
    }
    fn auto_effort_options(&self, provider: &str, model: &str) -> Option<Vec<String>> {
        provider.starts_with("anthropic").then(|| {
            let row = anthropic_ladder_row(model, self.anthropic_levels.clone());
            effort_options_for(provider, &row, self.rejections.get(&rejection_key(provider, model)))
        })
    }
    fn effort_configuration_mode(&self, provider: &str, model: &str, opts: &Value) -> bool {
        effort_configuration_mode(provider, &Value::from(model), opts, &self.unsupported, &|_| None).is_some()
    }
    fn custom_auto_effort_capable(&self, _: &str, _: Option<&Value>, _: &Value) -> bool {
        false
    }
    fn provider_config(&self, _: &str) -> Obj {
        Obj::new()
    }
}

/// Whether the row would make the UI label "Auto": the core says the model takes it and the saved route has it on.
fn labels_auto(facts: &Real, provider: &str, row: &Value, route_auto: Option<&Value>) -> bool {
    let mut cfg = Obj::new();
    let flag = route_auto.and_then(Value::as_bool).unwrap_or(true);
    cfg.insert("modelSettings".into(), json!({ format!("{provider}/{}", row["id"].as_str().unwrap()): { "effortAuto": flag } }));
    let hydrated = hydrate_provider_model_row(&cfg, row, facts);
    hydrated["autoEffortCapable"] == json!(true) && hydrated.get("savedEffortAuto") == Some(&json!(true))
}

#[test]
fn no_row_says_auto_any_more() {
    let levels = json!(["low", "medium", "high", "xhigh", "max", "ultra"]);
    let listed = json!({ "id": "gpt-6-astra", "provider": "openai-oauth", "reasoningLevels": levels });
    // A saved route's placeholder row: the id is GPT-6+, but nothing says what efforts it takes.
    let unlisted = json!({ "id": "gpt-6.2-astra", "provider": "openai-oauth" });
    // A listed model whose only levels are reserved for an explicit choice: no ladder for Auto.
    let no_ladder = json!({ "id": "gpt-6-x", "provider": "openai-oauth", "reasoningLevels": ["max", "ultra"] });
    let refused = |levels: &[&str]| {
        let entry = RejectionEntry { rejected: levels.iter().map(|l| (*l).to_owned()).collect(), allowed: Vec::new() };
        Real {
            unsupported: UnsupportedEfforts::default(),
            rejections: HashMap::from([(rejection_key("openai-oauth", "gpt-6-astra"), entry)]),
            anthropic_levels: Vec::new(),
        }
    };
    let plain = Real { unsupported: UnsupportedEfforts::default(), rejections: HashMap::new(), anthropic_levels: Vec::new() };
    let adaptive = |levels: &[&str]| Real {
        unsupported: UnsupportedEfforts::default(),
        rejections: HashMap::new(),
        anthropic_levels: levels.iter().map(|l| (*l).to_owned()).collect(),
    };
    let opus = json!({ "id": "claude-opus-5-5", "provider": "anthropic-oauth" });
    let off = json!(false);
    let (with_levels, without_levels) = (adaptive(&["low", "medium", "high", "xhigh"]), adaptive(&[]));
    let cases: [(&Real, &Value, Option<&Value>); 10] = [
        // An Anthropic route, with and without levels its wire builder accepts.
        (&with_levels, &opus, None),
        (&without_levels, &opus, None),
        (&with_levels, &opus, Some(&off)),
        (&plain, &listed, None),
        (&plain, &unlisted, None),
        (&plain, &no_ladder, None),
        // Auto turned off on the route: the saved level is what is labelled and sent.
        (&plain, &listed, Some(&off)),
        (&refused(&["medium", "high", "xhigh"]), &listed, None),
        // Every level Auto could move along was refused by the endpoint.
        (&refused(&["low", "medium", "high", "xhigh"]), &listed, None),
        (&plain, &listed, Some(&json!(true))),
    ];
    for (facts, row, route_auto) in cases {
        let provider = row["provider"].as_str().unwrap();
        assert!(!labels_auto(facts, provider, row, route_auto), "label for {row} {route_auto:?}");
    }
}
