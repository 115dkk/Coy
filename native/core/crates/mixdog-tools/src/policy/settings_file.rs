//! The person's settings file is not an agent's to write. It holds what decides about the agent itself: the commands that always run
//! (ADR 0031), auto mode's rules, "Allow all actions". The `setup` tool has the settings that an agent may change, and the file tools
//! would be the way round it. A shell can still write any file the person can: this guards against slips and is no fence.

use std::path::Path;
use std::path::PathBuf;

use mixdog_core_api::domain::common::AbsPath;
use mixdog_core_api::domain::tool::ToolError;
use mixdog_core_api::domain::tool::ToolErrorCode;
use mixdog_rt::InteractiveIo;
use mixdog_rt::LaneToken;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::fs::common::lexical_path;

/// The rule a refusal names.
const RULE: &str = "settings-file";

fn same_name(a: &Path, b: &Path) -> bool {
    a.file_name().zip(b.file_name()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// Every path that the call could write. The tools take several arguments for one and pass over what is no text or empty, so each is
/// read by itself. `None` for a patch whose files cannot be told.
fn written(tool: &str, args: &Value, cwd: &Path) -> Option<Vec<PathBuf>> {
    let resolved = |base: &AbsPath, raw: &str| lexical_path(base, raw).ok().map(|path| path.as_path().to_path_buf());
    let cwd = AbsPath::new(cwd.to_path_buf())?;
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    match tool {
        "write" | "edit" => Some(["path", "file_path", "to"].into_iter().filter_map(text).filter_map(|raw| resolved(&cwd, raw)).collect()),
        "apply_patch" => {
            let base = match text("base_path").filter(|raw| !raw.trim().is_empty()) {
                Some(raw) => lexical_path(&cwd, raw).ok()?,
                None => cwd,
            };
            let files = crate::fs::ApplyPatchTool::parse_targets(args)?;
            Some(files.iter().filter_map(|(raw, _)| resolved(&base, raw)).collect())
        }
        _ => Some(Vec::new()),
    }
}

/// Whether the file's name stands in a call that cannot be taken apart.
fn names(args: &Value, settings: &Path) -> bool {
    let name = settings.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
    args.to_string().to_lowercase().contains(&name)
}

/// The refusal of a file tool's call that would write `settings`, or `None`.
pub(super) async fn refusal(settings: &Path, tool: &str, args: &Value, cwd: &Path, io: Option<InteractiveIo>, cancel: &CancellationToken) -> Option<ToolError> {
    let refused = match written(tool, args, cwd) {
        None => names(args, settings),
        Some(mut paths) => {
            // Only a path of that name is looked up, so other edits cost nothing.
            paths.retain(|path| same_name(path, settings));
            !paths.is_empty() && (paths.iter().any(|path| path == settings) || linked(paths, settings.to_owned(), io, cancel).await)
        }
    };
    refused.then(|| {
        ToolError::new(
            ToolErrorCode::DeniedByPolicy { rule: RULE.into() },
            format!(
                "Error: tool \"{tool}\" denied: this file holds the user's settings, and what decides about your own calls is among them. \
                 Use the setup tool for the settings it offers. For the others, tell the user what to change in Settings."
            ),
        )
    })
}

/// Whether one of the paths is the settings file by another way: a folder may be reached through a link.
async fn linked(paths: Vec<PathBuf>, settings: PathBuf, io: Option<InteractiveIo>, cancel: &CancellationToken) -> bool {
    let Some(io) = io else { return false };
    let compare = move |lane: &mixdog_rt::InLane<InteractiveIo>| {
        let folder = |path: &Path| path.parent().and_then(|folder| mixdog_fsio::canonicalize(lane, folder).ok());
        let own = folder(&settings);
        own.is_some() && paths.iter().any(|path| folder(path) == own)
    };
    match io.submit_wait(cancel, compare).await {
        Ok(job) => job.await.unwrap_or(false),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn the_file_tools_do_not_write_the_persons_settings() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let settings = data.join("mixdog-config.json");
        #[allow(clippy::disallowed_methods, reason = "a fixture on the test's own thread")]
        std::fs::create_dir_all(&data).unwrap();
        let mut ways = vec![settings.clone(), data.join("..").join("data").join("mixdog-config.json")];
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&data, dir.path().join("link")).unwrap();
            ways.push(dir.path().join("link").join("mixdog-config.json"));
        }
        let refused = async |tool: &str, args: Value| {
            let io = Some(mixdog_rt::testing::tokens().interactive_io);
            refusal(&settings, tool, &args, &data, io, &CancellationToken::new()).await.is_some()
        };
        for path in &ways {
            assert!(refused("write", json!({ "file_path": path, "content": "{}" })).await, "{path:?}");
            assert!(refused("edit", json!({ "file_path": path, "old_string": "a", "new_string": "b" })).await, "{path:?}");
        }
        assert!(refused("write", json!({ "file_path": "mixdog-config.json", "content": "{}" })).await, "from its own folder");
        assert!(refused("edit", json!({ "file_path": "a.json", "op": "move", "to": "mixdog-config.json" })).await, "another file put in its place");
        // What a tool passes over does not hide the path that it takes.
        assert!(refused("edit", json!({ "file_path": 7, "path": "mixdog-config.json", "new_string": "{}" })).await);
        assert!(refused("write", json!({ "file_path": "", "path": " MIXDOG-CONFIG.json ", "content": "{}" })).await);
        let patch = "*** Begin Patch\n*** Update File: mixdog-config.json\n@@\n-a\n+b\n*** End Patch";
        assert!(refused("apply_patch", json!({ "patch": patch })).await);
        assert!(refused("apply_patch", json!({ "patch": patch, "base_path": "../data" })).await);
        assert!(refused("apply_patch", json!({ "patch": "*** Update mixdog-config.json, please" })).await, "what cannot be read is not let through");
        assert!(!refused("apply_patch", json!({ "patch": "*** Update notes.json, please" })).await);
        assert!(!refused("write", json!({ "file_path": "notes.json", "content": "{}" })).await);
        assert!(!refused("write", json!({ "file_path": dir.path().join("mixdog-config.json"), "content": "{}" })).await, "another folder's file of that name");
        assert!(!refused("read", json!({ "file_path": "mixdog-config.json" })).await, "reading is no writing");
    }
}
