use std::sync::Weak;
use std::time::Duration;

use mixdog_protocol::LocalMemory;
use tokio_util::sync::CancellationToken;

use super::assets::{RuntimeVerification, probe, verify_runtime_receipt};
use super::catalog::{Catalog, platform_executable_for};
use super::hardware::Gpu;
use crate::tidy::process::{Processes, RunOptions};

fn device(line: &str) -> Option<Gpu> {
    let (label, memory) = line.strip_suffix(" MiB free)")?.rsplit_once(" (")?;
    let (total, free) = memory.split_once(" MiB, ")?;
    let bytes = |s: &str| s.parse::<u32>().ok().map(|m| i64::from(m) << 20);
    let (memory_bytes, free_memory_bytes) = (bytes(total)?, bytes(free)?);
    let (uuid, name) = label.split_once(": ")?;
    let index = uuid.strip_prefix("Vulkan")?.parse::<u32>().ok()?;
    if name.trim().is_empty() || memory_bytes == 0 || free_memory_bytes > memory_bytes {
        return None;
    }
    Some(Gpu { index: index.into(), uuid: uuid.into(), vendor: "", name: name.into(), memory_bytes, free_memory_bytes })
}

fn parse(output: &str) -> Option<Vec<Gpu>> {
    let mut lines = output.lines().map(str::trim).filter(|s| !s.is_empty());
    if lines.next()? != "Available devices:" {
        return None;
    }
    let first = lines.next()?;
    if first == "(none)" {
        return lines.next().is_none().then(Vec::new);
    }
    let mut cards: Vec<_> = std::iter::once(first).chain(lines).map(device).collect::<Option<_>>()?;
    cards.sort_by_key(|gpu| std::cmp::Reverse(gpu.memory_bytes));
    Some(cards)
}

pub(super) async fn query(catalog: Option<&Weak<Catalog>>, key: &str, processes: &Processes) -> Vec<Gpu> {
    let Some(catalog) = catalog.and_then(Weak::upgrade) else { return vec![] };
    list(&catalog, key, processes).await.unwrap_or_else(|error| {
        mixdog_rt::node_stderr!("[local-provider] llama-server --list-devices: {error}; using the processor");
        vec![]
    })
}

async fn list(catalog: &std::sync::Arc<Catalog>, key: &str, processes: &Processes) -> Result<Vec<Gpu>, String> {
    let (reader, platform) = (catalog.clone(), key.to_owned());
    let slot = probe(catalog.lane(), move || reader.read_runtime_state_blocking(&platform).active).await.map_err(|e| e.to_string())?;
    let Some(slot) = slot else { return Ok(vec![]) };
    let dir = catalog.runtime_dir_for(&slot.version);
    // A status request must not run an unchecked executable from state.json.
    if platform_executable_for(key, &slot.version).as_ref() != Some(&slot.executable)
        || verify_runtime_receipt(catalog.lane(), &dir, key, &slot.version, &slot.executable, None, &CancellationToken::new())
            .await
            .map_err(|e| e.to_string())?
            != RuntimeVerification::Verified
    {
        return Err("unverified runtime".into());
    }
    let exe = dir.join(slot.executable);
    let runtime = crate::vc_runtime::variable().into_iter().collect();
    let mut options = RunOptions::new(exe.parent().expect("runtime folder"));
    options.env = Some(&runtime);
    options.inherit_env = true;
    options.max_capture = 64 * 1024;
    options.timeout = Duration::from_secs(15);
    // The manager's execution limit does not include a blocked spawn.
    let output =
        mixdog_rt::time::timeout(options.timeout, processes.run(&exe.to_string_lossy(), &["--list-devices".into()], options)).await.map_err(|_| "timed out")?;
    if output.timed_out {
        return Err("timed out".into());
    }
    if output.code != 0 || !output.error.is_empty() {
        return Err(format!("exit {}: {}", output.code, output.error));
    }
    if output.truncated {
        return Err("truncated output".into());
    }
    parse(&output.stdout).ok_or_else(|| "unrecognized output".into())
}

#[cfg(any(test, target_os = "linux"))]
fn meminfo(text: &str) -> LocalMemory {
    let bytes = |name: &str| {
        let value = text.lines().find_map(|line| line.strip_prefix(name))?.trim().strip_suffix(" kB")?;
        i64::try_from(value.parse::<u64>().ok()?.checked_mul(1024)?).ok()
    };
    LocalMemory { total_bytes: bytes("MemTotal:"), available_bytes: bytes("MemAvailable:") }
}

#[cfg(target_os = "linux")]
#[allow(clippy::disallowed_methods, reason = "read on the durability lane")]
pub(super) fn memory() -> LocalMemory {
    std::fs::read_to_string("/proc/meminfo").map(|s| meminfo(&s)).unwrap_or_default()
}

#[cfg(windows)]
pub(super) fn memory() -> LocalMemory {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: the writable buffer has the size required by GlobalMemoryStatusEx.
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return LocalMemory::default();
    }
    LocalMemory { total_bytes: m.ullTotalPhys.try_into().ok(), available_bytes: m.ullAvailPhys.try_into().ok() }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(super) fn memory() -> LocalMemory {
    LocalMemory::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_parentheses_hold_the_memory() {
        let header = "Available devices:\n";
        assert_eq!(parse(&format!("{header}  (none)\n")), Some(vec![]));
        let line = "  Vulkan0: llvmpipe (LLVM 20.1.2, 256 bits) (16087 MiB, 11773 MiB free)\n";
        let card = parse(&format!("{header}{line}")).unwrap().remove(0);
        assert_eq!(card.name, "llvmpipe (LLVM 20.1.2, 256 bits)");
        assert_eq!((card.memory_bytes, card.free_memory_bytes), (16087 << 20, 11773 << 20));
        assert_eq!(card.vendor, "");
        assert!(parse(&format!("{header}{line}  Vulkan1: unknown")).is_none());
        let cards = parse(&format!("{header}{line}  Vulkan1: Other (16384 MiB, 10000 MiB free)\r\n")).unwrap();
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].uuid, "Vulkan1");
        assert_eq!(cards[1], card);
    }

    #[test]
    fn available_is_not_just_free_pages() {
        assert_eq!(
            meminfo("MemTotal:  4096 kB\nMemFree: 8 kB\nMemAvailable:  1024 kB\n"),
            LocalMemory { total_bytes: Some(4194304), available_bytes: Some(1048576) }
        );
        assert_eq!(meminfo(""), LocalMemory::default());
    }
}
