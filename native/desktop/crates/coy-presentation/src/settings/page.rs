use super::*;
use routes::{RouteLabel, RoutePick};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelChoice {
    pub provider: String,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}
impl ModelChoice {
    pub(super) fn read(route: &RouteLabel) -> Option<Self> {
        Some(Self { provider: route.provider.clone()?, model: route.model.clone(), effort: route.effort.clone() })
    }
    pub(super) fn pick(&self) -> RoutePick {
        RoutePick { provider: self.provider.clone(), model: self.model.clone(), effort: self.effort.clone(), parameters: None }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Say {
    pub text: String,
    pub given: Vec<(String, String)>,
    pub own: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingsPage {
    pub id: String,
    pub title: Say,
    pub groups: Vec<SettingsGroup>,
    pub draft: bool,
    /// The page of the context reads this after a write too. A followed conversation can take the answer without a second call.
    #[serde(skip)]
    pub prompt_cache: Option<mixdog_app_protocol::v2::cache::PromptCacheSettings>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingsGroup {
    pub title: Option<Say>,
    pub items: Vec<Setting>,
    pub under: Option<Say>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Setting {
    pub id: String,
    pub title: Say,
    pub kind: SettingKind,
    pub under: Option<Say>,
    pub enabled: bool,
    pub asks: Option<Confirms>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Confirms {
    pub title: Say,
    pub what: Say,
    pub button: Say,
    pub danger: bool,
    pub to: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum SettingKind {
    Switch {
        on: bool,
    },
    OneOf {
        chosen: Option<String>,
        options: Vec<SettingOption>,
    },
    Number {
        value: i64,
        least: i64,
        most: i64,
    },
    Written {
        text: String,
        lines: bool,
        hint: Option<Say>,
        usual: Option<String>,
        code: bool,
    },
    /// A time of day, as `22:00`. It is picked on a clock, and its change is a [`SettingChange::Text`].
    Time {
        at: String,
    },
    Listed {
        entries: Vec<Entry>,
        first: Say,
        second: Option<Say>,
        code: bool,
    },
    AModel {
        chosen: Option<ModelChoice>,
        none: Option<Say>,
    },
    Further {
        page: String,
        says: Option<Say>,
    },
    Shown {
        says: Say,
    },
    Press {
        danger: bool,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingOption {
    pub id: String,
    pub title: Say,
    pub under: Option<Say>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub first: String,
    #[serde(default)]
    pub second: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingChange {
    On(bool),
    Chosen(String),
    Amount(i64),
    Text(String),
    Entries(Vec<Entry>),
    Model(Option<ModelChoice>),
    Pressed,
    Filled(Vec<(String, String)>),
}

pub(super) fn say(text: &'static str) -> Say {
    #[cfg(test)]
    assert!(text.is_empty() || words::ALL.contains(&text) || crate::rewind::words::ALL.contains(&text), "unmarked key: {text}");
    Say { text: text.into(), given: vec![], own: false }
}
pub(crate) fn own(text: impl Into<String>) -> Say {
    Say { text: text.into(), given: vec![], own: true }
}
impl Say {
    pub(crate) fn with(mut self, name: &str, value: impl ToString) -> Self {
        if self.text.contains(&format!("{{{{{name}}}}}")) {
            self.given.push((name.into(), value.to_string()));
        }
        self
    }
}
impl From<&'static str> for Say {
    fn from(key: &'static str) -> Self {
        say(key)
    }
}
pub(super) fn option(id: impl ToString, title: impl Into<Say>) -> SettingOption {
    SettingOption { id: id.to_string(), title: title.into(), under: None }
}
impl SettingOption {
    pub(super) fn help(mut self, text: &'static str) -> Self {
        self.under = (!text.is_empty()).then(|| say(text));
        self
    }
}
pub(super) fn item(id: &str, title: impl Into<Say>, kind: SettingKind) -> Setting {
    Setting { id: id.into(), title: title.into(), kind, under: None, enabled: true, asks: None }
}
pub(super) fn switch(id: &str, title: impl Into<Say>, on: bool) -> Setting {
    item(id, title, SettingKind::Switch { on })
}
pub(super) fn written(id: &str, title: impl Into<Say>, text: impl Into<String>, lines: bool) -> Setting {
    item(id, title, SettingKind::Written { text: text.into(), lines, hint: None, usual: None, code: false })
}
pub(super) fn model(id: &str, title: &'static str, route: Option<&RouteLabel>, none: Option<&'static str>) -> Setting {
    item(id, title, SettingKind::AModel { chosen: route.and_then(ModelChoice::read), none: none.map(say) })
}
pub(super) fn one(id: &str, title: &'static str, chosen: impl ToString, options: impl IntoIterator<Item = SettingOption>) -> Setting {
    let options: Vec<_> = options.into_iter().collect();
    let held = chosen.to_string();
    let chosen = options.iter().any(|o| o.id == held).then_some(held);
    item(id, title, SettingKind::OneOf { chosen, options })
}
pub(super) fn further(id: &str, title: impl Into<Say>, says: Option<Say>) -> Setting {
    item(id, title, SettingKind::Further { page: id.into(), says })
}
pub(super) fn press(id: &str, title: &'static str) -> Setting {
    item(id, title, SettingKind::Press { danger: false })
}
impl Setting {
    pub(super) fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    pub(super) fn under(mut self, under: Option<Say>) -> Self {
        self.under = under;
        self
    }
    /// An empty text is none.
    pub(super) fn help(self, key: impl Into<Say>) -> Self {
        let help = key.into();
        self.under((!help.text.is_empty()).then_some(help))
    }
    pub(super) fn hint(mut self, key: &'static str) -> Self {
        if let SettingKind::Written { hint, .. } = &mut self.kind {
            *hint = Some(say(key))
        }
        self
    }
    pub(super) fn usual(mut self, value: Option<&str>) -> Self {
        if let SettingKind::Written { usual, .. } = &mut self.kind {
            *usual = value.map(str::to_owned)
        }
        self
    }
    pub(super) fn asks(mut self, title: &'static str, what: impl Into<Say>, button: &'static str) -> Self {
        if let SettingKind::Press { danger } = &mut self.kind {
            *danger = true;
        }
        self.asks = Some(Confirms { title: say(title), what: what.into(), button: say(button), danger: true, to: None });
        self
    }
}
pub(super) fn group(title: &'static str, items: Vec<Setting>) -> SettingsGroup {
    SettingsGroup { title: (!title.is_empty()).then(|| say(title)), items, under: None }
}
impl SettingsGroup {
    pub(super) fn help(mut self, key: &'static str) -> Self {
        self.under = Some(say(key));
        self
    }
}
pub(super) fn sheet(id: &str, title: impl Into<Say>, groups: Vec<SettingsGroup>) -> SettingsPage {
    SettingsPage { id: id.into(), title: title.into(), groups, draft: false, prompt_cache: None }
}
pub(super) fn single(id: &str, title: impl Into<Say>, items: Vec<Setting>) -> SettingsPage {
    sheet(id, title, vec![group("", items)])
}
