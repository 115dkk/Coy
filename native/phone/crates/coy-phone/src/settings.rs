//! The settings vocabulary at the language boundary. The pages themselves live in coy-presentation.
use super::{ModelChoice, PhoneFailure, RUNTIME};
use coy_phone_core::settings as core;
use std::collections::HashMap;
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Say {
    pub text: String,
    pub given: HashMap<String, String>,
    pub own: bool,
}
impl From<core::Say> for Say {
    fn from(value: core::Say) -> Self {
        Self { text: value.text, given: value.given.into_iter().collect(), own: value.own }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SettingsPage {
    pub id: String,
    pub title: Say,
    pub groups: Vec<SettingsGroup>,
    pub draft: bool,
}
impl From<core::SettingsPage> for SettingsPage {
    fn from(value: core::SettingsPage) -> Self {
        Self { id: value.id, title: value.title.into(), groups: value.groups.into_iter().map(Into::into).collect(), draft: value.draft }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SettingsGroup {
    pub title: Option<Say>,
    pub items: Vec<Setting>,
    pub under: Option<Say>,
}
impl From<core::SettingsGroup> for SettingsGroup {
    fn from(value: core::SettingsGroup) -> Self {
        Self { title: value.title.map(Into::into), items: value.items.into_iter().map(Into::into).collect(), under: value.under.map(Into::into) }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Setting {
    pub id: String,
    pub title: Say,
    pub kind: SettingKind,
    pub under: Option<Say>,
    pub enabled: bool,
    pub asks: Option<Confirms>,
}
impl From<core::Setting> for Setting {
    fn from(value: core::Setting) -> Self {
        Self {
            id: value.id,
            title: value.title.into(),
            kind: value.kind.into(),
            under: value.under.map(Into::into),
            enabled: value.enabled,
            asks: value.asks.map(Into::into),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Confirms {
    pub title: Say,
    pub what: Say,
    pub button: Say,
    pub danger: bool,
    pub to: Option<String>,
}
impl From<core::Confirms> for Confirms {
    fn from(value: core::Confirms) -> Self {
        Self { title: value.title.into(), what: value.what.into(), button: value.button.into(), danger: value.danger, to: value.to }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SettingKind {
    Switch { on: bool },
    OneOf { chosen: Option<String>, options: Vec<SettingOption> },
    Number { value: i64, least: i64, most: i64 },
    Written { text: String, lines: bool, hint: Option<Say>, usual: Option<String>, code: bool },
    Time { at: String },
    Listed { entries: Vec<Entry>, first: Say, second: Option<Say>, code: bool },
    AModel { chosen: Option<ModelChoice>, none: Option<Say> },
    Further { page: String, says: Option<Say> },
    Shown { says: Say },
    Press { danger: bool },
}
impl From<core::SettingKind> for SettingKind {
    fn from(value: core::SettingKind) -> Self {
        match value {
            core::SettingKind::Switch { on } => Self::Switch { on },
            core::SettingKind::OneOf { chosen, options } => Self::OneOf { chosen, options: options.into_iter().map(Into::into).collect() },
            core::SettingKind::Number { value, least, most } => Self::Number { value, least, most },
            core::SettingKind::Written { text, lines, hint, usual, code } => Self::Written { text, lines, hint: hint.map(Into::into), usual, code },
            core::SettingKind::Time { at } => Self::Time { at },
            core::SettingKind::Listed { entries, first, second, code } => {
                Self::Listed { entries: entries.into_iter().map(Into::into).collect(), first: first.into(), second: second.map(Into::into), code }
            }
            core::SettingKind::AModel { chosen, none } => Self::AModel { chosen: chosen.map(Into::into), none: none.map(Into::into) },
            core::SettingKind::Further { page, says } => Self::Further { page, says: says.map(Into::into) },
            core::SettingKind::Shown { says } => Self::Shown { says: says.into() },
            core::SettingKind::Press { danger } => Self::Press { danger },
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SettingOption {
    pub id: String,
    pub title: Say,
    pub under: Option<Say>,
}
impl From<core::SettingOption> for SettingOption {
    fn from(value: core::SettingOption) -> Self {
        Self { id: value.id, title: value.title.into(), under: value.under.map(Into::into) }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Entry {
    pub first: String,
    pub second: String,
}
impl From<core::Entry> for Entry {
    fn from(value: core::Entry) -> Self {
        Self { first: value.first, second: value.second }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SettingChange {
    On { on: bool },
    Chosen { option: String },
    Amount { value: i64 },
    Text { text: String },
    Entries { entries: Vec<Entry> },
    Model { choice: Option<ModelChoice> },
    Pressed,
    Filled { fields: HashMap<String, String> },
}
impl From<SettingChange> for core::SettingChange {
    fn from(value: SettingChange) -> Self {
        match value {
            SettingChange::On { on } => Self::On(on),
            SettingChange::Chosen { option } => Self::Chosen(option),
            SettingChange::Amount { value } => Self::Amount(value),
            SettingChange::Text { text } => Self::Text(text),
            SettingChange::Entries { entries } => Self::Entries(entries.into_iter().map(|e| core::Entry { first: e.first, second: e.second }).collect()),
            SettingChange::Model { choice } => Self::Model(choice.map(Into::into)),
            SettingChange::Pressed => Self::Pressed,
            SettingChange::Filled { fields } => Self::Filled(fields.into_iter().collect()),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum SettingsRefused {
    #[error("the computer needs an update")]
    OldComputer,
    #[error("no longer there")]
    Gone,
    #[error("{reason:?}")]
    Said { reason: Say },
    #[error("{error}")]
    Client { error: PhoneFailure },
}
impl From<core::Refused> for SettingsRefused {
    fn from(value: core::Refused) -> Self {
        match value {
            core::Refused::OldComputer => Self::OldComputer,
            core::Refused::Gone => Self::Gone,
            core::Refused::Said(reason) => Self::Said { reason: reason.into() },
            core::Refused::Client(e) => Self::Client { error: coy_phone_core::PhoneError::from(e).into() },
        }
    }
}
pub(super) async fn run<T: Send + 'static, U: From<T>>(work: impl Future<Output = Result<T, core::Refused>> + Send + 'static) -> Result<U, SettingsRefused> {
    match RUNTIME.spawn(work).await {
        Ok(done) => Ok(done?.into()),
        Err(e) => Err(SettingsRefused::Client { error: PhoneFailure::Protocol { why: e.to_string() } }),
    }
}
