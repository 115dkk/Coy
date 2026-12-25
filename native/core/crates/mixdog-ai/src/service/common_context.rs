//! Coy: how large the context of a model is that has no size of its own chosen (the section `contextWindow` of the configuration).
//! `{"default": 500000}` is an upper limit on what the provider gives the model by itself, and `{"default": "max"}` is the largest size that
//! the model has. It is one value for the process: every place that settles a window asks here, and the configuration tells it here alone.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use super::admin_route::DEFAULT_CONTEXT_WINDOW_CEILING;

/// The section's top-level key.
pub const SECTION: &str = "contextWindow";

/// Below this a conversation holds little more than its instructions and the tools, and would be compacted all the time.
const LEAST: u64 = 50_000;
/// "As large as the model has", as it is held in [`TOKENS`].
const MAX: u64 = u64::MAX;

static TOKENS: AtomicU64 = AtomicU64::new(DEFAULT_CONTEXT_WINDOW_CEILING as u64);
/// Counts the changes, for those who keep what they have settled with it.
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// What the section says. Without it, or where it cannot be read, the core's own value stands.
fn read(section: Option<&Value>) -> u64 {
    let own = DEFAULT_CONTEXT_WINDOW_CEILING as u64;
    let Some(said) = section.and_then(|section| section.get("default")) else { return own };
    match said {
        Value::String(word) if word.trim().eq_ignore_ascii_case("max") => MAX,
        Value::Number(_) if said.as_u64().is_some_and(|tokens| tokens >= LEAST) => said.as_u64().unwrap_or(own),
        _ => {
            tracing::warn!("Unrecognized contextWindow.default; using {own} tokens");
            own
        }
    }
}

/// Takes over what the configuration says now.
pub fn adopt(section: Option<&Value>) {
    let tokens = read(section);
    if TOKENS.swap(tokens, Ordering::AcqRel) != tokens {
        CHANGES.fetch_add(1, Ordering::AcqRel);
    }
}

pub fn changes() -> u64 {
    CHANGES.load(Ordering::Acquire)
}

/// The size in tokens, and `None` for the largest that the model has.
pub fn ceiling() -> Option<f64> {
    Some(TOKENS.load(Ordering::Acquire)).filter(|tokens| *tokens != MAX).map(|tokens| tokens as f64)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_cannot_be_read_is_the_cores_own_value() {
        assert_eq!(read(Some(&json!({ "default": 200_000 }))), 200_000);
        assert_eq!(read(Some(&json!({ "default": " MAX " }))), MAX);
        for unread in [
            json!({}),
            json!({ "default": null }),
            json!({ "default": 0 }),
            json!({ "default": 9_000 }),
            json!({ "default": -1 }),
            json!({ "default": "1M" }),
            json!([]),
        ] {
            assert_eq!(read(Some(&unread)), 500_000, "{unread}");
        }
        assert_eq!(read(None), 500_000);
    }
}
