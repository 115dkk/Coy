//! Compatibility entry point for the retired Auto effort switch (ADR 0012).

use serde_json::Map;
use serde_json::Value;

/// Neither old configs nor environment overrides may start the judge, even in observe mode.
pub fn auto_effort_mode(_env_mode: Option<&str>, _agent: &Map<String, Value>, _feature_env: &dyn Fn(&str) -> Option<String>) -> &'static str {
    "off"
}
