use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::super::catalog::{Catalog, downloaded_bytes};
use super::super::installations::progress_percent;
use super::super::registered_models::model_files;
use super::download::{AssetError, part_path, probe, remove_forced};

fn paused_entry(phase: &str, model_id: Option<&str>, kind: Option<&str>, received: i64, total: Option<i64>) -> Value {
    let mut map = Map::from_iter([
        ("phase".to_owned(), json!(phase)),
        ("modelId".into(), json!(model_id)),
        ("state".into(), json!("paused")),
        ("stage".into(), json!("paused")),
        ("receivedBytes".into(), json!(received)),
        ("totalBytes".into(), json!(total)),
        ("percent".into(), json!(total.and_then(|t| progress_percent(received, t)))),
    ]);
    if let Some(k) = kind {
        map.insert("kind".into(), json!(k));
    }
    Value::Object(map)
}

/// Live installations plus the paused ones the partial files on disk prove after a restart.
pub async fn resumable_installations(catalog: &Arc<Catalog>, platform_key: &str, status: &Value, live: Vec<Value>) -> Result<Vec<Value>, AssetError> {
    let (job_catalog, job_key, job_status) = (catalog.clone(), platform_key.to_owned(), status.clone());
    probe(catalog.lane(), move || resumable_blocking(&job_catalog, &job_key, &job_status, live)).await
}

fn resumable_blocking(catalog: &Catalog, platform_key: &str, status: &Value, live: Vec<Value>) -> Vec<Value> {
    let mut entries = live;
    for model in status["models"].as_array().into_iter().flatten() {
        let size = model["sizeBytes"].as_i64().unwrap_or(0);
        let received = size - model["remainingDownloadBytes"].as_i64().unwrap_or(0);
        if entries.iter().any(|e| matches!(e["phase"].as_str(), Some("model" | "repair")) && e["modelId"] == model["id"]) {
            continue;
        }
        let installed = model["installed"] == true;
        if !installed && received <= 0 {
            continue;
        }
        if installed || model["present"] == true {
            let Some(entry) = model["id"].as_str().and_then(|id| catalog.model_entry(id)) else { continue };
            let files = model_files(&entry);
            if files.len() > 1 {
                if !files.iter().any(|file| catalog.model_partial_size(file).is_some()) {
                    continue;
                }
            } else if installed {
                continue;
            }
        }
        let phase = if installed { "repair" } else { "model" };
        entries.push(paused_entry(phase, model["id"].as_str(), None, received, (size > 0).then_some(size)));
    }
    if !entries.iter().any(|e| e["phase"] == "runtime") {
        let active_version = (status["runtime"]["installed"] == true).then(|| status["runtime"]["version"].as_str()).flatten();
        if let Some(pending) = catalog.read_pending_runtime_download_blocking()
            && active_version != Some(pending.candidate.version.as_str())
        {
            let received: i64 = pending
                .candidate
                .assets
                .iter()
                .filter(|a| !pending.candidate.reused_assets.iter().any(|r| r == &a.name))
                .map(|a| downloaded_bytes(&catalog.runtime_root().join(".downloads").join(&a.name), a.size))
                .sum();
            if received > 0 {
                let total = (pending.candidate.download_bytes > 0).then(|| pending.candidate.download_bytes.max(received));
                entries.push(paused_entry("runtime", None, Some(&pending.kind), received, total));
                return entries;
            }
        }
        if status["runtime"]["installed"] != true {
            let assets = catalog.runtime_platform_entry(platform_key).and_then(|e| e["assets"].as_array().cloned()).unwrap_or_default();
            let received: i64 = assets
                .iter()
                .map(|a| downloaded_bytes(&catalog.runtime_root().join(".downloads").join(a["name"].as_str().unwrap_or("")), a["size"].as_i64().unwrap_or(0)))
                .sum();
            if received > 0 {
                let total = status["runtime"]["downloadBytes"].as_i64().filter(|&b| b > 0);
                entries.push(paused_entry("runtime", None, Some("pinned_install"), received, total));
            }
        }
    }
    entries
}

#[derive(Debug, thiserror::Error)]
pub enum DiscardError {
    #[error("[local-provider] stop the installation before discarding it")]
    Active,
    #[error("[local-provider] unknown model")]
    UnknownModel,
    #[error("phase must be runtime, model, verify, repair or tune.")]
    BadPhase,
    #[error("[local-provider] {0}")]
    Lane(String),
}

/// Drops a paused or failed installation's downloads. Installed weights and runtimes are
/// untouched; a failed verification only forgets its row (the caller forgets the row).
pub async fn discard_downloads(catalog: &Arc<Catalog>, phase: &str, model_id: Option<&str>) -> Result<(), DiscardError> {
    let (job_catalog, phase, model_id) = (catalog.clone(), phase.to_owned(), model_id.map(str::to_owned));
    probe(catalog.lane(), move || discard_blocking(&job_catalog, &phase, model_id.as_deref())).await.map_err(|e| DiscardError::Lane(e.to_string()))?
}

#[allow(clippy::disallowed_methods, reason = "runs as a durability-lane job")]
fn discard_blocking(catalog: &Catalog, phase: &str, model_id: Option<&str>) -> Result<(), DiscardError> {
    match phase {
        "runtime" => {
            remove_forced(&catalog.runtime_root().join(".downloads"), true).map_err(|e| DiscardError::Lane(e.to_string()))?;
        }
        "model" | "repair" => {
            let entry = model_id.and_then(|id| catalog.model_entry(id)).ok_or(DiscardError::UnknownModel)?;
            for file in model_files(&entry) {
                remove_forced(&part_path(&catalog.model_path(file)), false).map_err(|e| DiscardError::Lane(e.to_string()))?;
            }
        }
        "verify" | "tune" => {}
        _ => return Err(DiscardError::BadPhase),
    }
    Ok(())
}
