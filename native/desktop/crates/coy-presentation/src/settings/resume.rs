use super::words;
use serde_json::Value;
pub const KEY: &str = "quotaAutoResume";
pub const TITLE: &str = words::CONTINUE_WHEN_THE_LIMIT_RESETS;

/// Only a stored "no" is one.
pub fn is_on(answer: &Value) -> bool {
    answer["config"].get(KEY) != Some(&Value::Bool(false))
}
