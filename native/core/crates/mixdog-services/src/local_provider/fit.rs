use mixdog_protocol::LocalModelFit as Fit;
use serde_json::Value;

use super::hardware::{Gpu, GpuSelectError, Hardware};

const GIB: i64 = 1 << 30;

pub(super) fn gb(bytes: i64) -> f64 {
    bytes as f64 / GIB as f64
}

/// Only the attention cache scales with the window. Manifests omit the breakdown.
#[derive(Clone, Copy, Debug)]
pub(super) struct Memory {
    pub bytes: i64,
    cache: i64,
}

pub(super) fn estimate(entry: &Value, window: i64) -> Memory {
    let bytes = entry["estimatedVramBytes"].as_i64().unwrap_or(0);
    let original = entry["contextWindow"].as_i64().unwrap_or(0);
    let cache = bytes.saturating_sub(entry["size"].as_i64().unwrap_or(0)).saturating_sub(GIB).max(0);
    if original <= 0 || window <= 0 || window == original {
        return Memory { bytes, cache };
    }
    let scaled = (i128::from(cache) * i128::from(window) + i128::from(original - 1)) / i128::from(original);
    let scaled = i64::try_from(scaled).unwrap_or(i64::MAX);
    Memory { bytes: (bytes - cache).saturating_add(scaled), cache: scaled }
}

/// How the server is started where the runtime can use a card, the processor or both.
#[derive(Debug, PartialEq)]
pub(super) struct Start {
    pub device: Option<String>,
    /// The form of the attention cache.
    pub cache: &'static str,
    pub kept_mib: i64,
}

impl Hardware {
    fn card_capacity(&self) -> i64 {
        self.gpus.iter().map(|g| g.memory_bytes).max().unwrap_or(0)
    }

    fn capacity(&self, card: i64) -> i64 {
        if self.platform == "macos" || (!self.vulkan && card == 0) {
            return card;
        }
        let Some(ram) = self.memory.total_bytes else { return i64::MAX };
        let spare = (ram - 2 * GIB).max(0);
        // Vulkan can report the same memory as the processor. NVIDIA reports dedicated memory.
        if self.vulkan { card.max(spare) } else { card.saturating_add(spare) }
    }

    pub fn max_gpu_memory(&self) -> i64 {
        self.capacity(self.card_capacity())
    }

    pub(super) fn fit(&self, estimate: i64) -> Fit {
        if estimate > self.max_gpu_memory() {
            Fit::TooLarge
        } else if self.gpus.is_empty() {
            Fit::Cpu
        } else if estimate <= self.card_capacity() {
            Fit::Gpu
        } else {
            Fit::Split
        }
    }

    pub(super) fn choose_device(&self, estimate: i64) -> Result<Option<Gpu>, GpuSelectError> {
        match self.fit(estimate) {
            Fit::TooLarge => Err(GpuSelectError::TooLarge(self.shortage(estimate))),
            Fit::Cpu => Ok(None),
            _ => Ok(self.gpus.iter().filter(|g| self.capacity(g.memory_bytes) >= estimate).max_by_key(|g| g.free_memory_bytes).cloned()),
        }
    }

    pub(super) fn automatic_start(&self, memory: Memory, card: Option<&Gpu>, version: &str) -> Option<Start> {
        // Recovery can find legacy CUDA installations without a receipt. b7410 has both fit and cache-ram.
        let cuda = self.platform == "windows" && super::catalog::parse_build_number(version).is_some_and(|build| build >= 7410);
        (self.vulkan || cuda).then(|| self.start(memory, card))
    }

    /// A processor reads a long prompt half as fast again from a cache that is not packed. That takes nearly twice the memory, and is
    /// chosen where there is room for it. Half of what is left then is for the prompts of other conversations, for which the server
    /// would take up to 8 GiB of any computer.
    pub(super) fn start(&self, memory: Memory, card: Option<&Gpu>) -> Start {
        let here = match card {
            Some(gpu) if memory.bytes <= gpu.free_memory_bytes => 0,
            Some(gpu) if !self.vulkan => memory.bytes - gpu.free_memory_bytes,
            _ => memory.bytes,
        };
        let room = self.memory.total_bytes.map_or(0, |ram| (ram - 2 * GIB).saturating_sub(here));
        // Of 32 values, 64 bytes instead of 34.
        let more = (i128::from(memory.cache) * 30 / 34) as i64;
        let plain = card.is_none() && room >= more;
        let left = if plain { room - more } else { room };
        Start {
            device: self.vulkan.then(|| card.map_or_else(|| "none".to_owned(), |card| card.uuid.clone())),
            cache: if plain { "f16" } else { "q8_0" },
            kept_mib: (left / 2).clamp(0, 8 * GIB) >> 20,
        }
    }

    pub(super) fn shortage(&self, estimate: i64) -> String {
        format!("[local-provider] This model needs {:.1} GB of memory, but this computer can spare only {:.1} GB.", gb(estimate), gb(self.max_gpu_memory()))
    }

    pub(super) fn recommend(&self, models: &[Value]) -> Option<String> {
        models
            .iter()
            .filter_map(|row| {
                let size = row["sizeBytes"].as_i64()?;
                let fit = self.fit(row["estimatedVramBytes"].as_i64()?);
                if fit == Fit::TooLarge || (fit != Fit::Gpu && size > 4_000_000_000) {
                    return None;
                }
                Some((fit == Fit::Gpu, size, row["id"].as_str()?))
            })
            .max()
            .map(|(_, _, id)| id.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::super::hardware::{HardwareProbe, select_gpu};
    use super::*;
    use crate::tidy::process::Processes;

    fn computer(ram: i64, cards: &[i64]) -> Hardware {
        let mut hw = HardwareProbe::new("linux", "x86_64", None, Processes::for_tests()).status();
        hw.memory.total_bytes = Some(ram * GIB);
        for (i, size) in cards.iter().enumerate() {
            hw.gpus.push(Gpu {
                index: i as i64,
                uuid: format!("Vulkan{i}"),
                name: "card".into(),
                vendor: "",
                memory_bytes: size * GIB,
                free_memory_bytes: size * GIB,
            });
        }
        hw
    }

    #[test]
    fn dedicated_memory_and_context_decide_placement_but_free_memory_decides_the_start() {
        let mut hw = computer(32, &[12]);
        hw.vulkan = false;
        hw.platform = "windows".into();
        for (size, want) in [(12, Fit::Gpu), (13, Fit::Split), (42, Fit::Split), (43, Fit::TooLarge)] {
            assert_eq!(hw.fit(size * GIB), want);
        }
        let model = serde_json::json!({"size": 9 * GIB, "contextWindow":32768, "estimatedVramBytes":14 * GIB});
        let short = estimate(&model, 16384);
        assert_eq!(hw.fit(short.bytes), Fit::Gpu);
        assert_eq!(hw.fit(estimate(&model, 32768).bytes), Fit::Split);
        assert_eq!(hw.fit(estimate(&model, 300000).bytes), Fit::TooLarge);
        hw.gpus[0].free_memory_bytes = GIB;
        let gpu = select_gpu(&hw, short.bytes).unwrap().unwrap();
        assert_eq!(hw.fit(short.bytes), Fit::Gpu);
        hw.memory.total_bytes = Some(16 * GIB);
        assert_eq!(hw.start(short, Some(&gpu)).kept_mib, 1536);
    }

    #[test]
    fn cuda_fits_while_metal_and_legacy_cuda_keep_the_old_arguments() {
        for (platform, version, automatic) in
            [("windows", "b10621", true), ("windows", "b12977", true), ("windows", "b7406", false), ("macos", "b12977", false)]
        {
            let mut hw = computer(32, &[12]);
            hw.vulkan = false;
            hw.platform = platform.into();
            let start = hw.automatic_start(Memory { bytes: GIB, cache: 0 }, hw.gpus.first(), version);
            let args = super::super::provider::llama_server_args(8080, "key", "m", "alias", 32768, start.as_ref());
            let has = |key: &str, value: &str| args.windows(2).any(|w| w == [key, value]);
            assert!(has("--main-gpu", "0") && !args.iter().any(|s| s == "--device"));
            assert!(has("--cache-type-k", "q8_0") && has("--cache-type-v", "q8_0"));
            assert_eq!(has("--n-gpu-layers", "99"), !automatic);
            assert_eq!(has("--fit", "on"), automatic);
            assert_eq!(has("--cache-ram", "8192"), automatic);
        }
    }

    #[test]
    fn the_server_fits_one_card_or_runs_on_the_processor() {
        for (device, cache) in [("Vulkan1", "q8_0"), ("none", "f16")] {
            let start = Start { device: Some(device.into()), cache, kept_mib: 2048 };
            let args = super::super::provider::llama_server_args(8080, "secret", "model", "alias", 32768, Some(&start));
            for pair in [
                ["--device", device],
                ["--split-mode", "none"],
                ["--fit", "on"],
                ["--flash-attn", "on"],
                ["--cache-type-k", cache],
                ["--cache-type-v", cache],
                ["--cache-ram", "2048"],
            ] {
                assert!(args.windows(2).any(|w| w == pair));
            }
            assert!(!args.iter().any(|a| matches!(a.as_str(), "--main-gpu" | "--n-gpu-layers")));
        }
    }

    #[test]
    fn a_processor_with_room_reads_from_a_plain_cache_and_keeps_other_prompts_within_the_rest() {
        let manifest = super::super::more_models::manifest();
        let four = manifest["models"].as_array().unwrap().iter().find(|row| row["id"] == "qwen3.5-4b-q4-k-m").unwrap();
        let start = |ram, cards: &[i64]| {
            let hw = computer(ram, cards);
            let start = hw.start(estimate(four, 32768), hw.gpus.first());
            (start.device.unwrap(), start.cache, start.kept_mib / 1024)
        };
        assert_eq!(start(8, &[]), ("none".into(), "q8_0", 0));
        assert_eq!(start(16, &[]), ("none".into(), "f16", 3));
        assert_eq!(start(64, &[]), ("none".into(), "f16", 8));
        assert_eq!(start(16, &[8]), ("Vulkan0".into(), "q8_0", 7), "all of it is on the card");
        assert_eq!(start(16, &[4]), ("Vulkan0".into(), "q8_0", 4));
        let mut unknown = computer(8, &[]);
        unknown.memory.total_bytes = None;
        assert_eq!(unknown.start(estimate(four, 32768), None), Start { device: Some("none".into()), cache: "q8_0", kept_mib: 0 });
    }

    #[test]
    fn shared_memory_is_not_counted_twice() {
        let mut hw = computer(8, &[4, 2]);
        assert_eq!(hw.max_gpu_memory(), 6 * GIB);
        for (e, fit) in [(4 * GIB, Fit::Gpu), (4 * GIB + 1, Fit::Split), (6 * GIB, Fit::Split), (6 * GIB + 1, Fit::TooLarge)] {
            assert_eq!(hw.fit(e), fit);
        }
        hw.gpus[0].free_memory_bytes = GIB;
        assert_eq!(select_gpu(&hw, 6 * GIB).unwrap().unwrap().uuid, "Vulkan1");
        assert!(select_gpu(&hw, 7 * GIB).unwrap_err().to_string().contains("7.0 GB"));
        hw.gpus.clear();
        assert_eq!(hw.fit(6 * GIB), Fit::Cpu);
        assert_eq!(hw.fit(6 * GIB + 1), Fit::TooLarge);
        assert_eq!(select_gpu(&hw, 6 * GIB).unwrap(), None);
        hw.memory.total_bytes = None;
        assert_eq!(hw.fit(20 * GIB), Fit::Cpu);
        assert_eq!(computer(4, &[8]).fit(8 * GIB), Fit::Gpu);
    }

    #[test]
    fn only_small_files_are_proposed_for_the_processor() {
        let mut manifest = super::super::more_models::manifest();
        let models = manifest["models"].as_array_mut().unwrap();
        for row in models.iter_mut() {
            row["sizeBytes"] = row["size"].clone();
        }
        assert_eq!(models.len(), 4);
        let four = Some("qwen3.5-4b-q4-k-m");
        for (ram, want) in [(4, None), (6, Some("qwen3.5-0.8b-q8-0")), (8, four), (16, four), (32, four)] {
            assert_eq!(computer(ram, &[]).recommend(models).as_deref(), want);
        }
        for (card, want) in [(8, four), (20, Some("gemma-4-12b-it-q4-0")), (24, Some("qwen3.8-27b-q4-k-m"))] {
            assert_eq!(computer(32, &[card]).recommend(models).as_deref(), want);
        }
    }
}
