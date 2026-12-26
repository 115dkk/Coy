//! Only staged files are edited. Transforms are idempotent, including their
//! report entries, so a stop before Prepared can safely repeat this pass.
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use mixdog_ai::registry::keys::{api_key_account, custom_key_account};
use mixdog_core_config::config;
use mixdog_rt::{DurabilityIo, InLane};
use mixdog_store::blobs::BlobStore;
use serde_json::{Value, json};

use crate::{CONFIG, Journal, PathRewrite, Plan, Report, Roots, checks, database, journal::write_json, plan::category, read_json};

struct Rewriter<'a> {
    source: &'a Path,
    roots: &'a Roots,
    file: &'a str,
    changes: &'a mut Vec<PathRewrite>,
}

impl Rewriter<'_> {
    fn path(&mut self, text: &mut String) {
        let Ok(suffix) = Path::new(text).strip_prefix(self.source) else { return };
        if suffix.components().any(|c| c == std::path::Component::ParentDir) {
            return;
        }
        let (root, rest) = match suffix.strip_prefix("data") {
            Ok(rest) => (&self.roots.data, rest),
            Err(_) => (&self.roots.home, suffix),
        };
        let dest = if rest.as_os_str().is_empty() { root.clone() } else { root.join(rest) };
        let old_path = std::mem::replace(text, dest.to_string_lossy().into_owned());
        self.changes.push(PathRewrite { file: self.file.into(), old_path, new_path: text.clone() });
    }

    fn visit(&mut self, value: &mut Value) -> Result<()> {
        match value {
            Value::String(text) => self.path(text),
            Value::Array(items) => {
                for item in items {
                    self.visit(item)?;
                }
            }
            Value::Object(fields) => {
                // Project roots are object keys, not just string values.
                for (mut key, mut child) in std::mem::take(fields) {
                    self.path(&mut key);
                    self.visit(&mut child)?;
                    ensure!(fields.insert(key, child).is_none(), "Rewritten paths collide in {}", self.file);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

// Derive changes from the immutable originals on every pass. An interruption
// after an atomic replacement must not lose the old paths from the report.
pub fn configuration(source: &Path, roots: &Roots, stage: Option<&Path>, report: &mut Report) -> Result<()> {
    let data = source.join("data");
    checks::no_link(&data.join("plugins"))?;
    for file in [CONFIG, "plugins/registry.json", ".mcp.json", "project-connectors.json"] {
        let path = data.join(file);
        checks::no_link(&path)?;
        if !path.try_exists()? || stage.is_some_and(|dir| !dir.join(file).exists()) {
            continue;
        }
        let mut doc = read_json(&path)?;
        let before = report.path_rewrites.len();
        let mut edit = Rewriter { source, roots, file, changes: &mut report.path_rewrites };
        match file {
            CONFIG => {
                if let Some(Value::String(root)) = doc.pointer_mut("/desktop/unclassifiedWorkspaceRoot") {
                    edit.path(root);
                }
            }
            "plugins/registry.json" => {
                for row in doc["plugins"].as_array_mut().into_iter().flatten() {
                    if let Some(Value::String(root)) = row.get_mut("root") {
                        edit.path(root);
                    }
                }
            }
            _ => edit.visit(&mut doc)?,
        }
        if let Some(dir) = stage
            && report.path_rewrites.len() != before
        {
            write_json(&dir.join(file), &doc)?;
        }
    }
    Ok(())
}

fn pause(row: &mut Value, name: &str, report: &mut Report) -> Result<()> {
    row.as_object_mut().with_context(|| format!("Invalid automation record: {name}"))?.insert("enabled".into(), false.into());
    report.paused.insert(format!("{name}: enabled=false"));
    Ok(())
}

fn routines(data: &Path, report: &mut Report) -> Result<()> {
    let path = data.join(database::STATE);
    for suffix in ["-wal", "-shm", "-journal"] {
        checks::no_link(&data.join(format!("{}{suffix}", database::STATE)))?;
    }
    let mut db = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    db.pragma_update(None, "trusted_schema", false)?;
    let tx = db.transaction()?;
    let rows = tx
        .prepare("SELECT key,value FROM meta WHERE key GLOB 'schedule:*' OR key GLOB 'webhook:endpoint:*'")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (key, text) in rows {
        let mut row = serde_json::from_str(&text)?;
        pause(&mut row, &key, report)?;
        tx.execute("UPDATE meta SET value=? WHERE key=?", [row.to_string(), key])?;
    }
    tx.commit()?;
    Ok(())
}

fn references(value: &Value, path: &str, report: &mut Report) {
    match value {
        Value::Object(obj) => {
            if let Some(provider) = value["provider"].as_str() {
                if mixdog_ai::accounts::ACCOUNT_PROVIDERS.contains(&provider) || provider.ends_with("-oauth") {
                    if let Some(account) = value["account"].as_str().filter(|s| !s.is_empty()) {
                        report.account_references.insert(format!("{path}: {provider}/{account}"));
                    }
                } else {
                    report.keychain_accounts.insert(api_key_account(provider));
                }
            }
            for (key, v) in obj {
                if v.is_array() || v.is_object() {
                    references(v, &format!("{path}.{key}"), report);
                }
            }
        }
        Value::Array(rows) => {
            for (i, v) in rows.iter().enumerate() {
                references(v, &format!("{path}[{i}]"), report);
            }
        }
        _ => {}
    }
}

fn settings(doc: &mut Value, bots: BTreeSet<String>, report: &mut Report) -> Result<()> {
    let map = doc.as_object_mut().context("Expected an object in the Mixdog config")?;
    for (key, section) in map.iter() {
        if !config::registered_setting(key)
            && !matches!(
                key.as_str(),
                "defaultsVersion"
                    | "channels"
                    | "memory"
                    | "voice"
                    | "skills"
                    | "extensions"
                    | "providers"
                    | "theme"
                    | "mcp"
                    | "tools"
                    | "plugins"
                    | "harness"
                    | "browser"
                    | "models"
                    | "workflows"
            )
        {
            report.unknown_config_keys.insert(key.clone());
        }
        if let Some(fields) = section.as_object() {
            for (field, v) in fields {
                let path = format!("{key}.{field}");
                if key == "agent" && (v.get("apiKey").is_some() || v.get("extraApiKeys").is_some()) {
                    report.keychain_accounts.insert(api_key_account(field));
                    for extra in v["extraApiKeys"].as_array().into_iter().flatten() {
                        if let Some(id) = extra["id"].as_str() {
                            report.keychain_accounts.insert(custom_key_account(field, id));
                        }
                    }
                    continue;
                }
                if key == "desktop" && field != "defaultsSeparationVersion" && !config::registered_setting(&path)
                    || key == "agent" && !known_agent_key(field) && !config::registered_setting(&path)
                {
                    report.unknown_config_keys.insert(path);
                }
            }
        }
    }
    for (id, provider) in doc.pointer("/agent/providers").and_then(Value::as_object).into_iter().flatten() {
        if !mixdog_ai::accounts::ACCOUNT_PROVIDERS.contains(&id.as_str()) && provider["auth"] != "none" {
            report.keychain_accounts.insert(api_key_account(id));
        }
    }
    if let Some(channels) = doc.get_mut("channels").and_then(Value::as_object_mut) {
        for (key, row) in channels {
            if row.is_object() {
                pause(row, &format!("channels.{key}"), report)?;
            }
            if let Some(endpoints) = row.get_mut("endpoints").and_then(Value::as_object_mut) {
                for (id, endpoint) in endpoints {
                    pause(endpoint, &format!("channels.{key}.endpoints.{id}"), report)?;
                }
            }
            if let Some(rules) = row.get_mut("rules").and_then(Value::as_array_mut) {
                for (i, rule) in rules.iter_mut().enumerate() {
                    pause(rule, &format!("channels.{key}.rules[{i}]"), report)?;
                }
            }
        }
    }
    if !bots.is_empty() && doc.get("agent").is_none() {
        doc["agent"] = json!({});
    }
    if let Some(agent) = doc.get_mut("agent") {
        let agent = agent.as_object_mut().context("Invalid agent settings")?;
        config::remove_auto_effort(agent);
        if let Some(heartbeat) = agent.get_mut("heartbeat") {
            *heartbeat = false.into();
            report.paused.insert("agent.heartbeat=false".into());
        }
        if let Some(entries) = agent.get_mut("heartbeatBots").and_then(Value::as_object_mut) {
            for (id, entry) in entries {
                ensure!(entry.is_object(), "Invalid heartbeat for {id}");
                entry["heartbeat"] = false.into();
                report.paused.insert(format!("agent.heartbeatBots.{id}.heartbeat=false"));
            }
        }
        for bot in bots {
            if bot != "mixy" {
                config::agent_routes::disable_stored_bot(agent, &bot);
                report.paused.insert(format!("{bot}: agent.disabledAgents"));
            }
        }
    }
    references(doc, "config", report);
    Ok(())
}

/// The agent section's keys: what Coy's own config writer stores there (`mixdog-core-config`'s `config/patch.rs`) and what its
/// readers take. A key outside this list and the registered settings is reported as unknown.
fn known_agent_key(name: &str) -> bool {
    matches!(
        name,
        "default"
            | "profile"
            | "onboarding"
            | "workflow"
            | "orchestrationMode"
            | "extensionScopes"
            | "extensionAgents"
            | "autoClear"
            | "compaction"
            | "update"
            | "recap"
            | "worktree"
            | "networkProxy"
            | "builtins"
            | "pluginMcp"
            | "aiSessionTitles"
            | "botOrder"
            | "leadAvatar"
            | "memoryTools"
            | "promptCacheWarming"
            | "reactions"
            | "agents"
            | "maintenance"
            | "modules"
            | "modelSettings"
            | "presets"
            | "defaultPreset"
            | "workflowRoutes"
            | "webSearchRoute"
            | "disabledAgents"
            | "enabledAgents"
            | "heartbeat"
            | "heartbeatBots"
            | "heartbeatIntervalMinutes"
            | "skills"
            | "providers"
            | "customProviders"
            | "instructionFiles"
            | "developer"
            | "model"
            | "provider"
            | "effort"
            | "account"
            | "orchestration"
            | "autoEffortBase"
            | "extensions"
            | "memory"
            | "tools"
            | "shell"
            | "mcpServers"
            | "outputStyle"
            | "fallbacks"
            | "fast"
            | "webSearch"
            | "modelParameters"
    )
}

pub fn prepare(
    lane: &InLane<DurabilityIo>,
    stage: &Path,
    plan: &Plan,
    roots: &Roots,
    journal: &mut Journal,
    owner: std::sync::Arc<mixdog_daemon_lifecycle::ownership::CoreOwnership>,
) -> Result<Report> {
    let data = stage.join("data");
    let sessions = crate::sessions::Sessions { blobs: BlobStore::new(&data), owner, plan, lane };
    let mut report = Report {
        memory: plan.memory.replace("compatible:", "carried:"),
        excluded: plan.excluded.clone(),
        unlisted_entries: crate::plan::unlisted(&plan.source)?,
        ..Report::default()
    };
    let mut bots = BTreeSet::new();
    for file in &plan.files {
        let rel = file.relative();
        let cat = category(rel);
        let path = stage.join(&file.path);
        if cat == "sessions" && rel.components().count() == 2 && !file.is_file() {
            let id = rel.file_name().unwrap().to_string_lossy().into_owned();
            if !journal.omitted.contains_key(&id) {
                sessions.prepare(&id, &path, journal)?;
            }
            if journal.omitted.contains_key(&id) && path.try_exists()? {
                fs::remove_dir_all(&path)?;
            }
        }
        if cat == "bots" && rel.components().count() == 2 && !file.is_file() {
            bots.insert(rel.file_name().unwrap().to_string_lossy().into_owned());
        }
        if !file.is_file() {
            continue;
        }
        if cat == "sessions" && rel.iter().nth(1).and_then(|id| id.to_str()).is_some_and(|id| journal.omitted.contains_key(id)) {
            *report.excluded.entry("unreadable-sessions".into()).or_default() += 1;
            continue;
        }
        *report.copied.entry(cat.into()).or_default() += 1;
        if matches!(cat, "schedules" | "webhooks") && rel.extension().is_some_and(|s| s == "json") {
            let mut row = read_json(&path)?;
            pause(&mut row, &rel.display().to_string(), &mut report)?;
            write_json(&path, &row)?;
        }
        if matches!(cat, "agents" | "bots") && rel.components().count() == 3 && rel.ends_with("agent.json") {
            references(&read_json(&path)?, &rel.display().to_string(), &mut report);
        }
    }
    configuration(&plan.source, roots, Some(&data), &mut report)?;
    report.omitted_sessions = journal.omitted.clone();
    let marker = plan.source.join("data").join(config::secret_changes::MARKER_FILE);
    if marker.is_file() && !marker.is_symlink() {
        for key in read_json(&marker)?.as_object().into_iter().flat_map(|o| o.keys()) {
            if crate::keys::api_account(key) {
                report.keychain_accounts.insert(key.clone());
            }
        }
    }
    let path = data.join(CONFIG);
    checks::no_link(&path)?;
    if path.try_exists()? || !bots.is_empty() {
        let mut doc = if path.try_exists()? { read_json(&path)? } else { json!({}) };
        settings(&mut doc, bots, &mut report)?;
        write_json(&path, &doc)?;
    }
    #[cfg(unix)]
    if data.join("secrets").is_dir() {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(data.join("secrets"), fs::Permissions::from_mode(0o700))?;
    }
    report.keychain_accounts.retain(|name| crate::keys::api_account(name));
    routines(&data, &mut report)?;
    completion(stage, roots)?;
    Ok(report)
}

/// The stores come in the format this core reads: Mixdog upgraded them (its `migration/complete.json` is a condition of the
/// import), so nothing migrates again (ADR 0016, decision 10). Coy's migration starts from the beginning in a folder without a
/// completion record and would take them for Node's (its ledger step expects `user_version` 2), so a folder Coy never started
/// gets one, staged and published with the stores. It names the import's plan and counts nothing: no Mixdog quarantine came
/// over for it to point at. A folder a first start filled keeps its own (decision 2).
fn completion(stage: &Path, roots: &Roots) -> Result<()> {
    use mixdog_store::schema::migration::{COMPLETE_FORMAT, COMPLETE_PATH, Complete, CompleteKinds, Counts};
    if roots.data.join(COMPLETE_PATH).try_exists()? {
        return Ok(());
    }
    let none = Counts { verified: 0, quarantined_expected: 0, quarantined_unexpected: 0, retired: 0, retained: 0, dangling: 0, expired: 0 };
    let plan = stage.parent().context("The stage has no import folder")?.join("plan.json");
    let complete = Complete {
        format: COMPLETE_FORMAT,
        manifest_sha256: crate::plan::digest(&plan)?,
        journal_end_ordinal: 0,
        kinds: CompleteKinds { data: none, desktop_profile: none },
    };
    let record = stage.join("data").join(COMPLETE_PATH);
    checks::no_link(record.parent().unwrap())?;
    fs::create_dir_all(record.parent().unwrap())?;
    write_json(&record, &complete)
}
