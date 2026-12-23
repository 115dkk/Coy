//! The config section `reach`: whether paired phones may connect, and at which port.

use serde_json::Value;

/// The section's top-level key.
pub const SECTION: &str = "reach";

/// The port unless the person chose another. The UAC Remote Controller, which the same person may run, has 7443.
pub const DEFAULT_PORT: u16 = 22690;

/// The lowest port that a program without special rights can take on every system.
pub const LOWEST_PORT: u16 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    pub port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: false, port: DEFAULT_PORT }
    }
}

impl Settings {
    /// The settings the value of the section holds. Each is read on its own; one that does not read is its default, and access
    /// is off unless the value is exactly `true`.
    pub fn read(section: &Value) -> Self {
        let port = section["port"].as_u64().and_then(|port| u16::try_from(port).ok()).filter(|port| *port >= LOWEST_PORT);
        Self { enabled: section["enabled"] == Value::Bool(true), port: port.unwrap_or(DEFAULT_PORT) }
    }

    /// The value of the section that says the same.
    pub fn to_value(self) -> Value {
        serde_json::json!({ "enabled": self.enabled, "port": self.port })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn access_is_off_unless_it_is_turned_on() {
        let off = Settings { enabled: false, port: 22690 };
        for section in [json!(null), json!({}), json!([]), json!({ "enabled": "true" }), json!({ "enabled": 1 }), json!({ "enabled": null })] {
            assert_eq!(Settings::read(&section), off, "{section}");
        }
        assert_eq!(Settings::read(&json!({ "enabled": true })), Settings { enabled: true, port: 22690 });
    }

    #[test]
    fn a_port_that_does_not_read_is_the_default() {
        assert_eq!(Settings::read(&json!({ "enabled": true, "port": 4711 })), Settings { enabled: true, port: 4711 });
        for port in [json!(0), json!(80), json!(1023), json!(65536), json!(-1), json!("4711"), json!(22.5)] {
            assert_eq!(Settings::read(&json!({ "enabled": true, "port": port })), Settings { enabled: true, port: DEFAULT_PORT });
        }
        let other = Settings { enabled: true, port: 1024 };
        assert_eq!(Settings::read(&other.to_value()), other);
    }
}
