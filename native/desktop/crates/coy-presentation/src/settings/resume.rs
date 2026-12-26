use super::words;
use serde_json::Value;
pub const KEY: &str = "quotaAutoResume";
pub const TITLE: &str = words::CONTINUE_WHEN_THE_LIMIT_RESETS;
pub const HELP: &str = words::A_CONVERSATION_THAT_A_LIMIT_STOPPED_GOES;

/// Only a stored "no" is one.
pub fn is_on(answer: &Value) -> bool {
    answer["config"].get(KEY) != Some(&Value::Bool(false))
}
