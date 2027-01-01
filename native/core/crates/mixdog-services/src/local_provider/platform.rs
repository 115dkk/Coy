use std::fs;
use std::path::Path;

use serde_json::Value;

use super::assets::RUNTIME_RECEIPT;
use super::catalog::{RUNTIME_STATE_FILE, RuntimeInstallState, file_has_data, is_safe_runtime_version};
use super::hardware::host_platform_key;

const CUDA: &str = "win32-x64-nvidia";
const WINDOWS: &str = "win32-x64-vulkan";

pub(super) fn vulkan(key: &str) -> bool {
    matches!(key, WINDOWS | "linux-x64-vulkan")
}

pub(super) fn for_home(data_dir: &Path) -> &'static str {
    match host_platform_key() {
        CUDA => windows_key(&data_dir.join("local-provider/runtime"), std::env::var_os("SystemRoot").as_deref().map(Path::new)),
        other => other,
    }
}

// Both Windows builds use the same path. Only CUDA predates receipts.
#[allow(clippy::disallowed_methods, reason = "read at boot or on the durability lane")]
fn windows_install(dir: &Path) -> Option<&'static str> {
    if !file_has_data(&dir.join("llama-server.exe")) {
        return None;
    }
    let receipt = fs::read(dir.join(RUNTIME_RECEIPT)).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    Some(if receipt.is_some_and(|r| r["platform"] == WINDOWS) { WINDOWS } else { CUDA })
}

pub(super) fn matches_slot(dir: &Path, key: &str) -> bool {
    !matches!(key, CUDA | WINDOWS) || windows_install(dir) == Some(key)
}

#[allow(clippy::disallowed_methods, reason = "choose once at boot, before the first runtime operation")]
fn windows_key(root: &Path, system_root: Option<&Path>) -> &'static str {
    if let Ok(bytes) = fs::read(root.join(RUNTIME_STATE_FILE))
        && let Ok(state) = serde_json::from_slice::<RuntimeInstallState>(&bytes)
        && let Some(active) = state.active.filter(|s| is_safe_runtime_version(&s.version))
        && let Some(key) = windows_install(&root.join(active.version))
    {
        return key;
    }
    // A legacy install or an interrupted switch may have no readable active slot.
    if let Ok(entries) = fs::read_dir(root)
        && let Some((_, key)) = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                if !is_safe_runtime_version(&name) && !name.starts_with(".replacing-") {
                    return None;
                }
                Some((name.strip_prefix('b').and_then(|n| n.parse::<u64>().ok()).unwrap_or(0), windows_install(&e.path())?))
            })
            .max_by_key(|(build, _)| *build)
    {
        return key;
    }
    if system_root.is_some_and(|root| root.join("System32/nvidia-smi.exe").is_file()) { CUDA } else { WINDOWS }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn windows_prefers_the_active_install_to_the_driver() {
        let tmp = tempfile::tempdir().unwrap();
        let system = tmp.path().join("Windows");
        let root = tmp.path().join("runtime");
        fs::create_dir(&system).unwrap();
        fs::create_dir(system.join("System32")).unwrap();
        let driver = system.join("System32/nvidia-smi.exe");
        assert_eq!(windows_key(&root, Some(&system)), WINDOWS);
        fs::write(&driver, b"driver").unwrap();
        assert_eq!(windows_key(&root, Some(&system)), CUDA);
        fs::create_dir(&root).unwrap();
        let dir = root.join("b123");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("llama-server.exe"), b"server").unwrap();
        fs::write(root.join(RUNTIME_STATE_FILE), json!({"active":{"version":"b123","executable":"llama-server.exe"}}).to_string()).unwrap();
        for key in [WINDOWS, CUDA] {
            fs::write(dir.join(RUNTIME_RECEIPT), json!({"platform": key}).to_string()).unwrap();
            assert_eq!(windows_key(&root, Some(&system)), key);
            assert_eq!(windows_key(&root, None), key);
        }
    }
}
