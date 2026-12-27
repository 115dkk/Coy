//! A catalog account keeps its key in the system key store, not in the server settings.

use std::collections::HashMap;

use mixdog_secrets::SecretStore;
use serde_json::Value;
use uuid::Uuid;

use crate::config::Env;
use crate::config::McpServerConfig;
use crate::config::TransportConfig;
use crate::config::expand_env;
use crate::connector_model::live_account_servers;
use crate::connectors::Backend;
use crate::connectors::connector;
use crate::mcp_error_codes::McpErrorCode;
use crate::mcp_error_codes::McpFailure;
use crate::mcp_secrets::SecretOps;

struct Slot {
    field: &'static str,
    name: &'static str,
    prefix: &'static str,
}

impl Slot {
    fn of(id: &str) -> Option<Self> {
        match connector(id)?.backend {
            Backend::ApiKey { url: Some(_), header, prefix, .. } => Some(Self { field: "headers", name: header, prefix }),
            Backend::ApiKey { url: None, env, .. } => Some(Self { field: "env", name: env, prefix: "" }),
            Backend::OAuth { .. } => None,
        }
    }

    fn value<'a>(&self, account: &'a Value) -> Option<&'a str> {
        account.get(self.field)?.get(self.name)?.as_str()?.strip_prefix(self.prefix)
    }
}

// An account can get a new identity in a merge without changing the key it uses.
fn reference(cfg: &Value) -> Option<Uuid> {
    let slot = Slot::of(cfg.get("connector")?.as_str()?)?;
    let id = slot.value(cfg)?.strip_prefix("${COY_KEY_")?.strip_suffix('}')?;
    if id.len() != 32 {
        return None;
    }
    Uuid::parse_str(id).ok()
}

pub(crate) async fn forget_unused(ops: &dyn SecretOps, cfg: &Value) -> Result<(), String> {
    let Some(id) = reference(cfg) else { return Ok(()) };
    let shared = ops
        .configured_servers()
        .values()
        .any(|server| reference(server) == Some(id) || crate::connector_model::account_servers(server).iter().any(|account| reference(account) == Some(id)));
    if !shared {
        ops.write_secret(&store_name(id), None).await.map_err(|_| "The key could not be removed from this computer.".to_owned())?;
    }
    Ok(())
}

pub(crate) fn reserved(name: &str) -> bool {
    const PREFIX: &str = "COY_KEY_";
    name.get(..PREFIX.len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case(PREFIX))
}

pub(crate) fn resolved(config: &McpServerConfig) -> Option<&str> {
    let slot = Slot::of(config.connector.as_deref()?)?;
    let values = match &config.transport {
        TransportConfig::Http { headers, .. } | TransportConfig::Sse { headers, .. } | TransportConfig::WebSocket { headers, .. } => headers,
        TransportConfig::Stdio { env, .. } => env,
        TransportConfig::AutoDetect(_) => return None,
    };
    // A mistyped short one is a part of ordinary words, and those are left alone.
    values.get(slot.name)?.strip_prefix(slot.prefix).filter(|value| value.chars().count() >= crate::config::EMBEDDED_SECRET_CHARS)
}

// A successful answer can echo a key too. Leave other values, including URLs in the user's data, alone.
pub(crate) fn scrub_answer(value: &mut Value, key: &str) {
    match value {
        Value::String(text) if text.contains(key) => *text = text.replace(key, "[redacted]"),
        Value::Array(items) => items.iter_mut().for_each(|item| scrub_answer(item, key)),
        Value::Object(fields) => fields.values_mut().for_each(|field| scrub_answer(field, key)),
        _ => {}
    }
}

pub(crate) fn record_failures(config: &McpServerConfig, failures: &mut HashMap<String, String>) {
    if !config.enabled {
        return;
    }
    for account in &config.accounts {
        if let Some(message) = &account.server.blocked {
            failures.insert(account.server.name.clone(), message.clone());
        }
    }
    if let Some(first) = config.accounts.first().and_then(|account| account.server.blocked.as_ref())
        && config.accounts.iter().all(|account| account.server.blocked.is_some())
    {
        failures.insert(config.name.clone(), first.clone());
    }
}

const MISSING: &str = "The key is not saved on this computer. Connect again.";

// Each resolution owns its reads. One scope must not replace another scope's keys or keep a deleted key alive.
#[derive(Default)]
pub(crate) struct Keys(HashMap<Uuid, Result<String, String>>);

impl Keys {
    pub(crate) async fn load(cfg: &Value, store: &dyn SecretStore) -> Self {
        let mut keys = Self::default();
        if cfg.get("enabled") == Some(&Value::Bool(false)) || cfg.get("_mixdogPlugin").is_some() || cfg.get("connector").is_none() {
            return keys;
        }
        let accounts = live_account_servers(cfg);
        for id in std::iter::once(cfg).chain(&accounts).filter_map(reference) {
            let value = match store.get(&store_name(id)).await {
                Ok(Some(key)) if !key.is_empty() => Ok(key),
                Ok(_) => Err(MISSING.to_owned()),
                Err(error) => Err(crate::oauth::session::store_error(error).to_string()),
            };
            keys.0.insert(id, value);
        }
        keys
    }

    pub(crate) fn for_entry(&self, entry: &Value) -> Option<KeyField> {
        let id = reference(entry)?;
        let slot = Slot::of(entry["connector"].as_str()?)?;
        let variable = slot.value(entry)?.strip_prefix("${")?.strip_suffix('}')?;
        let (value, blocked) = match self.0.get(&id) {
            Some(Ok(key)) => (key.clone(), None),
            Some(Err(message)) => (String::new(), Some(message.clone())),
            None => (String::new(), Some(MISSING.to_owned())),
        };
        Some(KeyField { slot, env: Env::from([(variable.to_owned(), value)]), blocked })
    }
}

pub(crate) struct KeyField {
    slot: Slot,
    env: Env,
    pub(crate) blocked: Option<String>,
}

// Only the catalog field can expand the reference. Neither sibling accounts nor a command, URL or argument see the key.
pub(crate) fn expand(key: Option<&KeyField>, field: &str, name: &str, text: &str, env: &Env, missing: &mut Vec<String>) -> String {
    let key = key.filter(|key| key.slot.field == field && key.slot.name == name);
    expand_env(text, key.map_or(env, |key| &key.env), missing)
}

fn store_name(id: Uuid) -> String {
    format!("mcp-connector-key.{id}")
}

pub(crate) async fn store(ops: &dyn SecretOps, connector: &str, id: Uuid, account: &mut Value) -> Result<(), McpFailure> {
    let Some(slot) = Slot::of(connector) else { return Ok(()) };
    let Some(key) = slot.value(account) else { return Ok(()) };
    ops.write_secret(&store_name(id), Some(key))
        .await
        .map_err(|_| McpFailure::coded(McpErrorCode::CredentialStore, "The key could not be saved on this computer."))?;
    account[slot.field][slot.name] = Value::String(format!("{}${{COY_KEY_{:X}}}", slot.prefix, id.simple()));
    Ok(())
}
