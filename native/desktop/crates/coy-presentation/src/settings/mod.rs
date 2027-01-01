//! Settings of the paired computer (ADR 0042).
pub mod agents;
pub mod allotment;
pub mod auto_mode;
pub mod cache;
pub mod commands;
pub mod connectors;
pub mod context;
mod context_page;
pub mod extensions;
pub mod failure;
pub mod files;
mod general;
mod instructions;
pub mod layers;
pub mod memory;
pub mod network;
pub mod notifications;
pub mod outcome;
mod page;
pub mod plugins;
pub mod profile;
pub mod resume;
pub mod retention;
pub mod routes;
pub mod rules;
pub mod scope;
mod sections;
pub mod servers;
pub mod shell;
pub mod skills;
pub mod stopped;
pub mod storage;
mod subjects;
pub mod ultra;
pub mod words;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient};
pub use page::*;
use serde_json::{Value, json};

#[derive(Debug)]
pub enum Refused {
    OldComputer,
    Gone,
    Said(Say),
    Client(ClientError),
}
impl From<ClientError> for Refused {
    fn from(error: ClientError) -> Self {
        let ClientError::Rpc(body) = &error else { return Self::Client(error) };
        let data = body.data.as_ref().unwrap_or(&Value::Null);
        let code = data["code"].as_str().unwrap_or_default();
        if body.code == mixdog_app_protocol::error::METHOD_NOT_FOUND
            || matches!(data["reason"].as_str(), Some("permissionDenied" | "methodNotFound"))
            || (data["reason"] == "domainError" && code == "REMOTE_DESKTOP_ONLY")
        {
            return Self::OldComputer;
        }
        let text = match code {
            "MCP_NOT_CONFIGURED" | "AGENT_NOT_FOUND" | "SKILL_NOT_FOUND" | "PLUGIN_NOT_FOUND" | "PROMPT_LAYER_NOT_FOUND" => return Self::Gone,
            "configNoSpace" => failure::NOT_WRITTEN[1].1,
            "PROMPT_LAYER_EXISTS" => words::THAT_NAME_IS_ALREADY_IN_USE_CHOOSE,
            "PROMPT_LAYER_CONFLICT" | "INSTRUCTION_FILE_CONFLICT" | "AGENT_DEFINITION_CONFLICT" => words::THE_FILE_CHANGED_ELSEWHERE_WHILE_THIS_EDIT,
            _ => match memory::refusal(code) {
                Some(text) => return Self::Said(say(text).with("limit", data["detail"]["limit"].as_i64().unwrap_or_default())),
                None => failure::not_written(&error).or_else(|| servers::code_key(code)).unwrap_or(words::THE_SETTING_COULD_NOT_BE_SAVED),
            },
        };
        Self::Said(say(text))
    }
}
type Result<T, E = Refused> = std::result::Result<T, E>;
type Client<'a> = &'a dyn ProtocolClient;
async fn call(client: Client<'_>, method: &str, params: Value) -> Result<Value> {
    Ok(client.call_raw(method, params, CallOptions::default()).await?)
}
async fn get(client: Client<'_>, method: &str) -> Result<Value> {
    call(client, method, json!({})).await
}
fn optional<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Err(Refused::OldComputer) => Ok(None),
        other => other.map(Some),
    }
}
async fn config(client: Client<'_>, keys: &[&str]) -> Result<Value> {
    Ok(call(client, "config/read", json!({"keys":keys})).await?["config"].take())
}
async fn section(client: Client<'_>, key: &str) -> Result<Value> {
    Ok(config(client, &[key]).await?.get(key).cloned().unwrap_or_default())
}
async fn merge(client: Client<'_>, path: &str, value: Value) -> Result<()> {
    call(client, "config/value/write", json!({"path":path,"value":value,"mode":"mergePatch"})).await.map(drop)
}
fn invalid() -> Refused {
    Refused::Said(say(words::THE_SETTING_COULD_NOT_BE_SAVED))
}
/// The setting as the person had it before them when they changed it.
fn held<'a>(seen: Option<&'a SettingsPage>, id: &str) -> Option<&'a SettingKind> {
    seen?.groups.iter().flat_map(|group| &group.items).find(|item| item.id == id).map(|item| &item.kind)
}
/// A text that is something else by now than what the person has rewritten is not written over: somebody was at it meanwhile.
fn as_seen(seen: Option<&SettingsPage>, id: &str, now: &str) -> Result<()> {
    match held(seen, id) {
        Some(SettingKind::Written { text, .. }) if text != now => Err(Refused::Said(say(words::THE_FILE_CHANGED_ELSEWHERE_WHILE_THIS_EDIT))),
        _ => Ok(()),
    }
}
fn version(value: &Value) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    value.hash(&mut hash);
    format!("{:x}", hash.finish())
}
fn part(id: &str) -> (&str, &str) {
    id.split_once('/').unwrap_or((id, ""))
}
/// The pages in the order of the desktop's, without those whose settings the core does not know (docs/adr/0065).
pub const CATEGORIES: [(&str, &str); 13] = [
    ("general", words::GENERAL),
    ("notifications", words::NOTIFICATIONS),
    ("context", words::CONTEXT),
    ("instructions", words::INSTRUCTIONS),
    ("memory", words::MEMORY),
    ("agents", words::AGENTS),
    ("ultracode", words::ULTRACODE),
    ("auto", words::AUTO_MODE),
    ("commands", words::COMMANDS),
    ("mcp", words::MCP),
    ("skills", words::SKILLS),
    ("plugins", words::PLUGINS),
    ("storage", words::STORAGE),
];

pub async fn page(client: Client<'_>, id: &str) -> Result<SettingsPage, Refused> {
    if id.is_empty() {
        return Ok(single(id, words::SETTINGS, CATEGORIES.map(|(id, title)| further(id, title, None)).into()));
    }
    let (category, subject) = part(id);
    let title = CATEGORIES.iter().find(|(key, _)| *key == category).ok_or(Refused::Gone)?.1;
    match category {
        "general" if subject.is_empty() => general::read(client, None).await,
        "context" if subject.is_empty() => context_page::read(client).await,
        "auto" | "commands" | "ultracode" | "notifications" => sections::read(client, id, title).await,
        "storage" => storage::read(client, id, subject).await,
        "instructions" => instructions::read(client, id, subject).await,
        "memory" => memory::read(client, subject).await,
        "agents" | "mcp" | "skills" | "plugins" => subjects::read(client, id, category, subject, title).await,
        _ => Err(Refused::Gone),
    }
}
/// A removal returns the parent, since there is no longer a page for what was removed. `seen`: the page as the person had it before them. What
/// has come into a list since then stays: they have not taken it out.
pub async fn change(client: Client<'_>, id: &str, setting: &str, change: SettingChange, seen: Option<&SettingsPage>) -> Result<SettingsPage, Refused> {
    let (category, subject) = part(id);
    let removed = match category {
        "general" if subject.is_empty() => return general::write(client, setting, change).await,
        "context" if subject.is_empty() => return context_page::write(client, setting, change).await,
        "auto" | "commands" | "ultracode" | "notifications" => sections::write(client, category, subject, setting, change, seen).await?,
        "storage" => return storage::write(client, id, subject, setting, change).await,
        "memory" => return memory::write(client, subject, setting, change).await,
        "instructions" => instructions::write(client, subject, setting, change, seen).await?,
        "agents" | "mcp" | "skills" | "plugins" => subjects::write(client, category, subject, setting, change, seen).await?,
        _ => return Err(Refused::Gone),
    };
    page(client, if removed { category } else { id }).await
}
fn wire(value: impl serde::Serialize) -> String {
    json!(value).as_str().unwrap_or_default().to_owned()
}
fn field<'a>(fields: &'a [(String, String)], name: &str) -> &'a str {
    fields.iter().find(|(k, _)| k == name).map_or("", |(_, v)| v.trim())
}
