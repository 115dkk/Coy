//! Only API-key accounts cross services. No credential or keychain error is
//! returned to the journal, the progress callback or the report.
use std::path::Path;

use mixdog_rt::{DurabilityIo, InLane};
use mixdog_secrets::{SERVICE, SecretError};

use crate::{KeyResult, SOURCE_SERVICE};

pub fn api_account(account: &str) -> bool {
    let Some((provider, extra)) = account.strip_prefix("agent.").and_then(|s| s.split_once(".apiKey")) else { return false };
    !provider.is_empty()
        && !provider.ends_with("-oauth")
        && !mixdog_ai::accounts::ACCOUNT_PROVIDERS.contains(&provider)
        && (extra.is_empty() || extra.strip_prefix('.').is_some_and(|s| !s.is_empty()))
        && !account.contains(['/', '\\', '\0'])
}

pub fn api_file(name: &str) -> bool {
    // encodeURIComponent leaves the account namespace and its dots intact.
    name.strip_suffix(".secret").or_else(|| name.strip_suffix(".dpapi")).is_some_and(api_account)
}

pub fn has_file(data: &Path, account: &str) -> bool {
    let dir = data.join("secrets");
    (cfg!(target_os = "linux") && dir.join(mixdog_secrets::fallback_filename(account)).is_file())
        || (cfg!(windows) && dir.join(format!("{account}.dpapi")).is_file())
}

pub trait Keychain {
    async fn read(&self, service: &'static str, account: &str) -> Result<Option<String>, SecretError>;
    async fn insert(&self, account: &str, value: &str) -> Result<(), SecretError>;
}

pub struct System<'a>(pub &'a InLane<DurabilityIo>);

impl Keychain for System<'_> {
    async fn read(&self, service: &'static str, account: &str) -> Result<Option<String>, SecretError> {
        mixdog_secrets::read_keychain(self.0, service, account).await
    }
    async fn insert(&self, account: &str, value: &str) -> Result<(), SecretError> {
        mixdog_secrets::insert_keychain(self.0, account, value).await
    }
}

pub async fn copy(store: &impl Keychain, account: &str) -> KeyResult {
    let Ok(Some(source)) = store.read(SOURCE_SERVICE, account).await else { return KeyResult::Reenter };
    match store.read(SERVICE, account).await {
        Ok(Some(existing)) if existing == source => KeyResult::Equal,
        Ok(Some(_)) => KeyResult::Conflict,
        Ok(None) if store.insert(account, &source).await.is_ok() => KeyResult::Copied,
        _ => KeyResult::Reenter,
    }
}
