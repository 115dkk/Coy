//! The person's hook switches. Not a generic setting or an agent patch: change just the requested fields in the latest document.
use std::path::Path;

use mixdog_mcp::hooks::path_key;
use serde_json::{Map, Value, json};

use super::{Config, ConfigError};

pub enum Change {
    All { on: bool },
    Switch { name: String, on: bool },
    Answer { path: String, run: Option<bool>, known: Vec<String> },
    Seen { path: String, known: Vec<String> },
}

fn object<'a>(parent: &'a mut Map<String, Value>, key: &str) -> Result<&'a mut Map<String, Value>, ConfigError> {
    parent
        .entry(key)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| ConfigError::InvalidParams { path: "hooks".into(), expected: "The hook settings must be a JSON object.".into() })
}

fn folder<'a>(section: &'a mut Map<String, Value>, path: &str) -> Result<&'a mut Map<String, Value>, ConfigError> {
    let folders = object(section, "folders")?;
    let key = path_key(Path::new(path));
    let stored = folders.keys().find(|p| path_key(Path::new(p)) == key).cloned();
    object(folders, stored.as_deref().unwrap_or(path))
}

fn remember(entry: &mut Map<String, Value>, mut known: Vec<String>) {
    if let Some(previous) = entry.get("known").and_then(Value::as_array) {
        known.extend(previous.iter().filter_map(Value::as_str).map(str::to_owned));
    }
    known.sort_unstable();
    known.dedup();
    entry.insert("known".into(), json!(known));
}

pub async fn apply(config: &Config, change: Change) -> Result<(), ConfigError> {
    config
        .update(move |doc| {
            let section = object(doc, "hooks")?;
            match change {
                Change::All { on } => {
                    section.insert("allOff".into(), json!(!on));
                }
                Change::Switch { name, on } => {
                    let off = object(section, "off")?;
                    if on {
                        off.shift_remove(&name);
                    } else {
                        off.insert(name, json!(true));
                    }
                }
                Change::Answer { path, run, known } => {
                    let entry = folder(section, &path)?;
                    if let Some(run) = run {
                        entry.insert("run".into(), json!(run));
                        if run {
                            remember(entry, known);
                        } else {
                            entry.insert("known".into(), json!(known));
                        }
                    } else {
                        entry.shift_remove("run");
                        entry.shift_remove("known");
                        if entry.is_empty() {
                            let key = path_key(Path::new(&path));
                            object(section, "folders")?.retain(|p, _| path_key(Path::new(p)) != key);
                        }
                    }
                }
                Change::Seen { path, known } => {
                    remember(folder(section, &path)?, known);
                }
            }
            Ok(())
        })
        .await
        .map(|_| ())
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "test fixtures on disk")]
mod tests {
    use super::*;
    use std::sync::Arc;
    #[tokio::test]
    async fn switches_keep_future_fields_and_the_hooks_of_absent_plugins() {
        let dir = tempfile::tempdir().unwrap();
        let t = mixdog_rt::testing::tokens();
        let lanes = crate::config::ConfigLanes { read: t.interactive_io, write: t.durability_io };
        let file = dir.path().join(crate::user_data::CONFIG_FILE);
        let original = json!({"later":1,"off":{"gone":true},"folders":{"/p":{"later":2}}});
        std::fs::write(&file, json!({"hooks":original}).to_string()).unwrap();
        let (config, _) = Config::open(&file, Arc::new(mixdog_core_api::mock::MockStatePublisher::default()), lanes).await.unwrap();
        for on in [false, true] {
            apply(&config, Change::Switch { name: "own/Stop/abc".into(), on }).await.unwrap();
        }
        for run in [Some(true), Some(false), None] {
            apply(&config, Change::Answer { path: "/p".into(), run, known: vec![] }).await.unwrap();
        }
        let saved: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(saved["hooks"], original);
    }
}
