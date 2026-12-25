//! Coy: the size of the context for all models. It is one value for the process, and nextest gives every test a process of its own.

use mixdog_ai::service::admin_models::provider_model_cache_row;
use mixdog_ai::service::admin_route::{Obj, context_window_range, resolve_route_context_state};
use mixdog_ai::service::common_context::{adopt, changes};
use serde_json::{Value, json};

/// The size that a model gets: its provider's own default and its largest, and what was chosen for the model itself.
fn size(own: u64, largest: u64, chosen: Value) -> f64 {
    let mut route: Obj = json!({ "provider": "openai-oauth", "model": "m" }).as_object().unwrap().clone();
    route.extend(chosen.as_object().unwrap().clone());
    resolve_route_context_state(&route, Some(&json!({ "contextWindow": own, "maxContextWindow": largest }))).selected_context_window.unwrap()
}

#[test]
fn the_person_sets_the_size_for_every_model_that_has_none_of_its_own() {
    let none = || json!({});
    let set = |default: Value| adopt(Some(&json!({ "default": default })));
    // Nothing is set: 500,000, as in Mixdog.
    adopt(None);
    assert_eq!((size(1_000_000, 1_000_000, none()), size(272_000, 1_000_000, none()), changes()), (500_000., 272_000., 0));

    // An upper limit. What the provider gives by itself stays below it.
    set(json!(200_000));
    assert_eq!((size(1_000_000, 1_000_000, none()), size(272_000, 1_000_000, none()), size(128_000, 128_000, none())), (200_000., 200_000., 128_000.));
    set(json!(1_000_000));
    assert_eq!((size(1_048_576, 1_048_576, none()), size(272_000, 1_000_000, none())), (1_048_576., 272_000.), "1M means the whole of such a window");
    set(json!("max"));
    assert_eq!((size(1_048_576, 1_048_576, none()), size(272_000, 1_000_000, none())), (1_048_576., 1_000_000.));
    assert_eq!(changes(), 3);

    // A size of the model's own wins over it, and a model on this computer keeps the size that it was started with.
    set(json!(200_000));
    assert_eq!(size(1_000_000, 1_000_000, json!({ "contextTokens": 700_000 })), 700_000.);
    assert_eq!(size(1_000_000, 1_000_000, json!({ "contextPercent": 100 })), 1_000_000.);
    assert_eq!(context_window_range("mixdog-local", Some(&json!(300_000)), None), (300_000., 300_000.));

    // The list of models says the same, and the largest beside it.
    let row = provider_model_cache_row("anthropic-oauth", &json!({ "id": "m", "contextWindow": 1_000_000 }), false);
    assert_eq!((&row["contextWindow"], &row["maxContextWindow"]), (&json!(200_000), &json!(1_000_000)));

    // The same value again is no change: whoever keeps rows built with it need not build them anew.
    let before = changes();
    set(json!(200_000));
    assert_eq!(changes(), before);
}
