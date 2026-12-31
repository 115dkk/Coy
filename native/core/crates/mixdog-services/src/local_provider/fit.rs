use mixdog_protocol::LocalModelFit as Fit;
use serde_json::Value;

use super::hardware::{Gpu, GpuSelectError, Hardware};

const GIB: i64 = 1 << 30;

pub(super) fn gb(bytes: i64) -> f64 {
    bytes as f64 / GIB as f64
}

/// How the server is started where the runtime can use a card, the processor or both.
#[derive(Debug, PartialEq)]
pub(super) struct Start {
    pub device: String,
    /// The form of the attention cache.
    pub cache: &'static str,
    pub kept_mib: i64,
}

impl Hardware {
    fn card_capacity(&self) -> i64 {
        self.gpus.iter().map(|g| g.memory_bytes).max().unwrap_or(0)
    }

    pub fn max_gpu_memory(&self) -> i64 {
        let card = self.card_capacity();
        if !self.vulkan {
            return card;
        }
        // Integrated cards can report the same memory as the processor.
        self.memory.total_bytes.map_or(i64::MAX, |ram| card.max(ram - 2 * GIB))
    }

    fn placement(&self, estimate: i64) -> Fit {
        if estimate <= self.card_capacity() && !self.gpus.is_empty() {
            Fit::Gpu
        } else if estimate > self.max_gpu_memory() {
            Fit::TooLarge
        } else if self.gpus.is_empty() {
            Fit::Cpu
        } else {
            Fit::Split
        }
    }

    pub(super) fn fit(&self, entry: &Value) -> Fit {
        if self.vulkan {
            self.placement(entry["estimatedVramBytes"].as_i64().unwrap_or(0))
        } else if self.gpus.first().map_or(0, |g| g.memory_bytes) >= entry["minimumVramBytes"].as_i64().unwrap_or(0) {
            Fit::Gpu
        } else {
            Fit::TooLarge
        }
    }

    pub(super) fn choose_device(&self, estimate: i64) -> Result<Option<Gpu>, GpuSelectError> {
        match self.placement(estimate) {
            Fit::TooLarge => Err(GpuSelectError::TooLarge(self.shortage(estimate))),
            Fit::Cpu => Ok(None),
            _ => Ok(self.gpus.iter().max_by_key(|gpu| gpu.free_memory_bytes).cloned()),
        }
    }

    /// A processor reads a long prompt half as fast again from a cache that is not packed. That takes nearly twice the memory, and is
    /// chosen where there is room for it. Half of what is left then is for the prompts of other conversations, for which the server
    /// would take up to 8 GiB of any computer.
    pub(super) fn start(&self, entry: &Value, card: Option<&Gpu>) -> Start {
        let bytes = |key: &str| entry[key].as_i64().unwrap_or(0);
        let estimate = bytes("estimatedVramBytes");
        let here = if card.is_none_or(|card| estimate > card.memory_bytes) { estimate } else { 0 };
        let room = self.memory.total_bytes.map_or(0, |ram| ram - 2 * GIB - here);
        // Of 32 values, 64 bytes instead of 34.
        let more = (estimate - bytes("size") - GIB).max(0) * 30 / 34;
        let plain = card.is_none() && room >= more;
        let left = if plain { room - more } else { room };
        Start {
            device: card.map_or_else(|| "none".to_owned(), |card| card.uuid.clone()),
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
                let size = row["size"].as_i64()?;
                let fit = self.fit(row);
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
                free_memory_bytes: GIB,
            });
        }
        hw
    }

    #[test]
    fn the_server_fits_one_card_or_runs_on_the_processor() {
        for (device, cache) in [("Vulkan1", "q8_0"), ("none", "f16")] {
            let start = Start { device: device.into(), cache, kept_mib: 2048 };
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
        let manifest = super::super::more_models::manifest(true);
        let four = manifest["models"].as_array().unwrap().iter().find(|row| row["id"] == "qwen3.5-4b-q4-k-m").unwrap();
        let start = |ram, cards: &[i64]| {
            let hw = computer(ram, cards);
            let start = hw.start(four, hw.gpus.first());
            (start.device, start.cache, start.kept_mib / 1024)
        };
        assert_eq!(start(8, &[]), ("none".into(), "q8_0", 0));
        assert_eq!(start(16, &[]), ("none".into(), "f16", 3));
        assert_eq!(start(64, &[]), ("none".into(), "f16", 8));
        assert_eq!(start(16, &[8]), ("Vulkan0".into(), "q8_0", 7), "all of it is on the card");
        assert_eq!(start(16, &[4]), ("Vulkan0".into(), "q8_0", 4));
        let mut unknown = computer(8, &[]);
        unknown.memory.total_bytes = None;
        assert_eq!(unknown.start(four, None), Start { device: "none".into(), cache: "q8_0", kept_mib: 0 });
    }

    #[test]
    fn shared_memory_is_not_counted_twice() {
        let mut hw = computer(8, &[4, 2]);
        assert_eq!(hw.max_gpu_memory(), 6 * GIB);
        for (e, fit) in [(4 * GIB, Fit::Gpu), (4 * GIB + 1, Fit::Split), (6 * GIB, Fit::Split), (6 * GIB + 1, Fit::TooLarge)] {
            assert_eq!(hw.placement(e), fit);
        }
        hw.gpus[1].free_memory_bytes *= 2;
        assert_eq!(select_gpu(&hw, 6 * GIB, 6 * GIB).unwrap().unwrap().uuid, "Vulkan1");
        assert!(select_gpu(&hw, 7 * GIB, 7 * GIB).unwrap_err().to_string().contains("7.0 GB"));
        hw.gpus.clear();
        assert_eq!(hw.placement(6 * GIB), Fit::Cpu);
        assert_eq!(hw.placement(6 * GIB + 1), Fit::TooLarge);
        assert_eq!(select_gpu(&hw, 6 * GIB, 6 * GIB).unwrap(), None);
        hw.memory.total_bytes = None;
        assert_eq!(hw.placement(20 * GIB), Fit::Cpu);
        assert_eq!(computer(4, &[8]).placement(8 * GIB), Fit::Gpu);
    }

    #[test]
    fn only_small_files_are_proposed_for_the_processor() {
        let manifest = super::super::more_models::manifest(true);
        let models = manifest["models"].as_array().unwrap();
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
