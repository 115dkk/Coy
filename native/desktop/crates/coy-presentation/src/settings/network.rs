use super::outcome::host_of;
use super::words;
use serde::Serialize;
use serde_json::Value;
pub const GROUP: &str = words::NETWORK;
pub const CHOICES: [(Mode, &str); 3] = [(Mode::System, SYSTEM), (Mode::Manual, words::ENTER_YOUR_OWN), (Mode::Off, words::NO_PROXY)];
pub const SYSTEM: &str = words::USE_THE_SYSTEM_SETTING;

/// What holds, below the name of the row.
pub const FROM_SYSTEM: &str = words::CONNECTS_THROUGH_PROXY_THE_PROXY_THAT_IS;
pub const FROM_VARIABLE: &str = words::CONNECTS_THROUGH_PROXY_WHICH_THE_ENVIRONMENT_VARIABLE;
pub const WITHOUT: &str = words::HOST_IS_REACHED_WITHOUT_A_PROXY;
pub const OFF: &str = words::CONNECTING_DIRECTLY_WITHOUT_A_PROXY;
/// What an agent runs has the variables of the system, and so has the part of Coy that fetches its newer versions.
pub const OWN: &str = words::PROVIDERS_AND_PAGE_TABS_USE_THIS_PROXY;
pub const ENTER_FIRST: &str = words::THIS_HOLDS_ONCE_YOU_HAVE_ENTERED_AN;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    System,
    Manual,
    Off,
}

/// What holds, as the core said it last, and the way that it leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub mode: Mode,
    pub url: String,
    pub exceptions: String,
    /// The computer that a check asks for.
    pub host: String,
    pub via: String,
    pub proxy: String,
    pub variable: String,
}

impl Held {
    pub fn read(answer: &Value) -> Option<Held> {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let mode = match answer["mode"].as_str()? {
            "manual" => Mode::Manual,
            "off" => Mode::Off,
            _ => Mode::System,
        };
        let route = &answer["route"];
        Some(Held {
            mode,
            url: text(&answer["url"]),
            exceptions: text(&answer["exceptions"]),
            host: host_of(&text(&answer["origin"])),
            via: text(&route["via"]),
            proxy: text(&route["proxy"]),
            variable: text(&route["envVar"]),
        })
    }

    /// The way, below the choices.
    pub fn way(&self) -> Option<&'static str> {
        match (self.mode, self.via.as_str()) {
            (Mode::Off, _) => Some(OFF),
            (_, "env") => Some(FROM_VARIABLE),
            (_, "system") => Some(FROM_SYSTEM),
            (_, "direct") => Some(WITHOUT),
            (Mode::Manual, _) => Some(OWN),
            _ => None,
        }
    }
}

/// The address as the core takes it: nobody writes the scheme before that of a proxy, and the core asks for one.
pub fn whole(typed: &str) -> String {
    let typed = typed.trim();
    if typed.contains("://") { typed.to_owned() } else { format!("http://{typed}") }
}
