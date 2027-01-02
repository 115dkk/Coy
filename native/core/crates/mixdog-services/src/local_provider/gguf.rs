//! GGUF metadata parsing and the memory plan. Only metadata is parsed; tensor data and
//! unneeded token arrays stay outside the retained result, and all counts and prefix reads
//! have explicit bounds.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::context::{LOCAL_CONTEXT_DEFAULT_TOKENS, LOCAL_CONTEXT_MIN_TOKENS};

const GIB: i64 = 1024 * 1024 * 1024;
pub(super) const MAX_HEADER_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum GgufError {
    /// The inspected prefix ended inside the metadata; retry with a longer prefix.
    #[error("GGUF metadata exceeds the inspected prefix")]
    NeedMore,
    #[error("{0}")]
    Invalid(String),
}

fn bad<T>(message: impl Into<String>) -> Result<T, GgufError> {
    Err(GgufError::Invalid(message.into()))
}

#[derive(Debug, Clone, PartialEq)]
pub struct GgufHeader {
    pub version: u32,
    pub architecture: String,
    /// Retained numeric keys: `general.architecture` is `architecture`; the rest are numbers.
    pub metadata: HashMap<String, f64>,
    layers: HashMap<String, Vec<f64>>,
    tensor_count: usize,
    file_type: Option<String>,
    adapter_type: Option<String>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Features {
    pub moe: bool,
    pub mtp: bool,
}

impl GgufHeader {
    pub(super) fn features(&self) -> Features {
        let present = |suffix: &str| self.metadata.get(&format!("{}.{suffix}", self.architecture)).is_some_and(|n| n.is_finite() && *n > 0.0);
        Features { moe: present("expert_count"), mtp: present("nextn_predict_layers") }
    }
}

#[allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "runs on the durability lane")]
pub(super) fn installed_features(weights: &std::path::Path) -> Option<Features> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(weights).ok()?.take(MAX_HEADER_BYTES).read_to_end(&mut bytes).ok()?;
    Some(parse_gguf_header(&bytes).ok()?.features())
}

fn width(kind: u32) -> Option<usize> {
    match kind {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn need(&self, n: usize) -> Result<(), GgufError> {
        if self.at.checked_add(n).is_none_or(|end| end > self.buf.len()) { Err(GgufError::NeedMore) } else { Ok(()) }
    }
    fn u32(&mut self) -> Result<u32, GgufError> {
        self.need(4)?;
        let v = u32::from_le_bytes(self.buf[self.at..self.at + 4].try_into().unwrap());
        self.at += 4;
        Ok(v)
    }
    fn u64(&mut self) -> Result<usize, GgufError> {
        self.need(8)?;
        let v = u64::from_le_bytes(self.buf[self.at..self.at + 8].try_into().unwrap());
        self.at += 8;
        if v > (1u64 << 53) - 1 {
            return bad("GGUF count exceeds safe integer range");
        }
        Ok(v as usize)
    }
    fn str(&mut self, retain: bool) -> Result<Option<String>, GgufError> {
        let len = self.u64()?;
        if len > 16 * 1024 * 1024 {
            return bad("GGUF string exceeds metadata limit");
        }
        self.need(len)?;
        let out = retain.then(|| String::from_utf8_lossy(&self.buf[self.at..self.at + len]).into_owned());
        self.at += len;
        Ok(out)
    }
    /// A numeric value, a string (as `Text`), or nothing for arrays and unretained values.
    fn value(&mut self, kind: u32, retain: bool, depth: u32) -> Result<Item, GgufError> {
        if depth > 1 {
            return bad("GGUF nested arrays are unsupported");
        }
        if kind == 8 {
            return Ok(self.str(retain)?.map_or(Item::None, Item::Text));
        }
        if kind == 9 {
            let element = self.u32()?;
            let count = self.u64()?;
            if count > 1_000_000 {
                return bad("GGUF array exceeds metadata limit");
            }
            if let Some(w) = width(element) {
                let bytes = count * w;
                self.need(bytes)?;
                if retain {
                    let mut values = Vec::with_capacity(count);
                    for _ in 0..count {
                        let Item::Number(n) = self.value(element, true, depth + 1)? else { return unsupported() };
                        values.push(n);
                    }
                    return Ok(Item::Layers(values));
                }
                self.at += bytes;
            } else {
                for _ in 0..count {
                    self.value(element, false, depth + 1)?;
                }
            }
            return Ok(Item::None);
        }
        let Some(w) = width(kind) else { return bad(format!("Unsupported GGUF metadata type {kind}")) };
        self.need(w)?;
        let b = &self.buf[self.at..self.at + w];
        let out = if !retain {
            Item::None
        } else {
            match kind {
                2 => Item::Number(u16::from_le_bytes(b.try_into().unwrap()) as f64),
                4 => Item::Number(u32::from_le_bytes(b.try_into().unwrap()) as f64),
                5 => Item::Number(i32::from_le_bytes(b.try_into().unwrap()) as f64),
                10 => Item::Number(u64::from_le_bytes(b.try_into().unwrap()) as f64),
                6 => Item::Number(f64::from(f32::from_le_bytes(b.try_into().unwrap()))),
                _ => Item::None,
            }
        };
        self.at += w;
        Ok(out)
    }
}

enum Item {
    None,
    Number(f64),
    Layers(Vec<f64>),
    Text(String),
}

fn retained(key: &str) -> bool {
    matches!(key, "general.architecture" | "general.type" | "adapter.type" | "split.no" | "split.count" | "split.tensors.count")
        || [
            "context_length",
            "block_count",
            "embedding_length",
            "head_count",
            "head_count_kv",
            "key_length",
            "value_length",
            "expert_count",
            "nextn_predict_layers",
        ]
        .iter()
        .any(|s| key.strip_suffix(s).is_some_and(|rest| rest.ends_with('.')))
}

pub fn parse_gguf_header(buffer: &[u8]) -> Result<GgufHeader, GgufError> {
    let header = parse_metadata(buffer)?;
    header.require_model()?;
    Ok(header)
}

pub(super) fn parse_metadata(buffer: &[u8]) -> Result<GgufHeader, GgufError> {
    let mut r = Reader { buf: buffer, at: 0 };
    r.need(4)?;
    if &buffer[..4] != b"GGUF" {
        return bad("Selected file is not GGUF");
    }
    r.at = 4;
    let version = r.u32()?;
    if version != 2 && version != 3 {
        return bad(format!("Unsupported GGUF version {version}"));
    }
    let tensor_count = r.u64()?;
    let count = r.u64()?;
    if tensor_count == 0 || count > 100_000 {
        return bad("Invalid GGUF model metadata counts");
    }
    let mut numbers = HashMap::new();
    let mut architecture = None;
    let mut file_type = None;
    let mut adapter_type = None;
    let mut layers = HashMap::new();
    for _ in 0..count {
        let key = r.str(true)?.unwrap_or_default();
        if mixdog_js::utf16_len(&key) > 1024 {
            return bad("GGUF key exceeds metadata limit");
        }
        let keep = retained(&key);
        let kind = r.u32()?;
        match r.value(kind, keep, 0)? {
            Item::Layers(values) if key.contains(".attention.") || key.ends_with(".embedding_length") => {
                layers.insert(key, values);
            }
            Item::Number(n) if keep => {
                numbers.insert(key, n);
            }
            Item::Text(t) if keep && key == "general.architecture" => architecture = Some(t),
            Item::Text(t) if key == "general.type" => file_type = Some(t),
            Item::Text(t) if key == "adapter.type" => adapter_type = Some(t),
            // Node keeps a string as the value: truthy (so `|| fallback` does not apply) and not a
            // number. Infinity is neither finite nor a valid dimension, which is the same verdict.
            Item::Text(t) if keep && !t.is_empty() => {
                numbers.insert(key, f64::INFINITY);
            }
            _ => {}
        }
    }
    Ok(GgufHeader { version, architecture: architecture.unwrap_or_default(), metadata: numbers, layers, tensor_count, file_type, adapter_type })
}

impl GgufHeader {
    pub(super) fn require_model(&self) -> Result<(), GgufError> {
        let ok = ["context_length", "block_count", "embedding_length", "attention.head_count", "attention.head_count_kv"].iter().all(|name| {
            let key = format!("{}.{name}", self.architecture);
            self.metadata.get(&key).is_some_and(|n| n.is_finite()) || self.layers.contains_key(&key)
        });
        if !ok || self.architecture.is_empty() || self.file_type.as_deref() == Some("adapter") || self.adapter_type.is_some() {
            return unsupported();
        }
        Ok(())
    }

    pub(super) fn validate_split(&self, second: Option<&Self>) -> Result<(), GgufError> {
        let number = |header: &Self, k: &str| header.metadata.get(k).copied();
        let Some(second) = second else {
            if number(self, "split.count").unwrap_or(1.0) != 1.0 || number(self, "split.no").unwrap_or_default() != 0.0 {
                return bad("Select the first GGUF shard and specify its secondShard.");
            }
            return Ok(());
        };
        let total = (self.tensor_count + second.tensor_count) as f64;
        if number(self, "split.count") != Some(2.0)
            || number(self, "split.no") != Some(0.0)
            || number(second, "split.count") != Some(2.0)
            || number(second, "split.no") != Some(1.0)
            || number(self, "split.tensors.count") != Some(total)
            || number(second, "split.tensors.count").is_some_and(|n| n != total)
            || (!second.architecture.is_empty() && second.architecture != self.architecture)
            || second.file_type.as_deref() == Some("adapter")
        {
            return bad("The GGUF files do not form a complete two-shard model.");
        }
        Ok(())
    }

    pub(super) fn validate_adapter(&self, adapter: &Self) -> Result<(), GgufError> {
        if adapter.file_type.as_deref() != Some("adapter") || adapter.adapter_type.as_deref() != Some("lora") || adapter.architecture != self.architecture {
            return bad("Select a GGUF LoRA adapter for the model's architecture.");
        }
        adapter.validate_split(None)
    }
}

fn unsupported<T>() -> Result<T, GgufError> {
    bad("This GGUF lacks the attention metadata needed for a supported memory estimate; auxiliary or unsupported architecture files cannot be registered.")
}

/// Memory plan for the requested context (a q8_0 K/V cache: 34 bytes per 32 values).
pub fn gguf_memory_plan(header: &GgufHeader, file_size: i64, requested: i64) -> Result<Value, GgufError> {
    if !(LOCAL_CONTEXT_MIN_TOKENS..=32768).contains(&requested) {
        return bad(format!("contextWindow must be between {LOCAL_CONTEXT_MIN_TOKENS} and 32768 tokens."));
    }
    let arch = &header.architecture;
    if arch.is_empty() || !arch.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return bad("Invalid GGUF architecture");
    }
    let positive = |name: &str| -> Result<i64, GgufError> {
        match header.metadata.get(&format!("{arch}.{name}")) {
            Some(v) if v.fract() == 0.0 && *v > 0.0 && *v < 9e15 => Ok(*v as i64),
            _ => bad(format!("GGUF {name} is not a positive integer")),
        }
    };
    let model_context = positive("context_length")?;
    if model_context < LOCAL_CONTEXT_MIN_TOKENS {
        return bad(format!("This model supports only {model_context} context tokens; agent work needs at least {LOCAL_CONTEXT_MIN_TOKENS}."));
    }
    let context_window = requested.min(model_context);
    let values = super::attention::cache_width(arch, &header.metadata, &header.layers, positive("block_count")?)?;
    let kv = (context_window as f64 * values * 34.0 / 32.0).ceil();
    let estimated = file_size as f64 + kv + GIB as f64;
    if estimated >= 9e15 {
        return bad("GGUF memory estimate exceeds safe range");
    }
    let estimated = estimated as i64;
    Ok(json!({
        "architecture": arch,
        "contextWindow": context_window,
        "maxContextWindow": model_context,
        "estimatedVramBytes": estimated,
        "minimumVramBytes": estimated,
        "memoryEstimate": {
            "weightsBytes": file_size,
            "kvBytes": kv as i64,
            "runtimeReserveBytes": GIB,
            "basis": "weights + q8_0 attention KV + runtime reserve; estimate, not load verification",
        },
    }))
}

pub fn default_gguf_memory_plan(header: &GgufHeader, file_size: i64, max_gpu_memory: i64) -> Result<Value, GgufError> {
    let plan = gguf_memory_plan(header, file_size, LOCAL_CONTEXT_DEFAULT_TOKENS)?;
    if plan["contextWindow"].as_i64().unwrap_or(0) <= LOCAL_CONTEXT_MIN_TOKENS {
        return Ok(plan);
    }
    // Take the default window when the largest GPU holds it, else the agent minimum.
    if plan["estimatedVramBytes"].as_i64().unwrap_or(i64::MAX) <= max_gpu_memory {
        Ok(plan)
    } else {
        gguf_memory_plan(header, file_size, LOCAL_CONTEXT_MIN_TOKENS)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn kv_str(out: &mut Vec<u8>, key: &str, value: &str) {
        out.extend((key.len() as u64).to_le_bytes());
        out.extend(key.as_bytes());
        out.extend(8u32.to_le_bytes());
        out.extend((value.len() as u64).to_le_bytes());
        out.extend(value.as_bytes());
    }

    pub(crate) fn kv_u32(out: &mut Vec<u8>, key: &str, value: u32) {
        out.extend((key.len() as u64).to_le_bytes());
        out.extend(key.as_bytes());
        out.extend(4u32.to_le_bytes());
        out.extend(value.to_le_bytes());
    }

    pub(crate) fn sample(context: u32) -> Vec<u8> {
        let mut out = b"GGUF".to_vec();
        out.extend(3u32.to_le_bytes());
        out.extend(1u64.to_le_bytes());
        out.extend(8u64.to_le_bytes());
        kv_str(&mut out, "general.architecture", "llama");
        kv_u32(&mut out, "llama.context_length", context);
        kv_u32(&mut out, "llama.block_count", 32);
        kv_u32(&mut out, "llama.embedding_length", 4096);
        kv_u32(&mut out, "llama.attention.head_count", 32);
        kv_u32(&mut out, "llama.attention.head_count_kv", 8);
        // An unretained array is skipped without being kept.
        out.extend(("tokenizer.ggml.tokens".len() as u64).to_le_bytes());
        out.extend(b"tokenizer.ggml.tokens");
        out.extend(9u32.to_le_bytes());
        out.extend(4u32.to_le_bytes());
        out.extend(3u64.to_le_bytes());
        out.extend([0u8; 12]);
        kv_str(&mut out, "general.name", "x");
        out
    }

    #[test]
    fn sparse_and_draft_layers_belong_to_the_model_architecture() {
        let mut bytes = sample(32768);
        let dense = parse_gguf_header(&bytes).unwrap().features();
        assert!(!dense.moe && !dense.mtp);
        bytes[16..24].copy_from_slice(&10u64.to_le_bytes());
        kv_u32(&mut bytes, "llama.expert_count", 128);
        kv_u32(&mut bytes, "llama.nextn_predict_layers", 1);
        let features = parse_gguf_header(&bytes).unwrap().features();
        assert!(features.moe && features.mtp);
    }

    #[test]
    fn metadata_is_parsed_and_a_short_prefix_asks_for_more() {
        let bytes = sample(131_072);
        let header = parse_gguf_header(&bytes).unwrap();
        assert_eq!((header.version, header.architecture.as_str()), (3, "llama"));
        assert_eq!(header.metadata["llama.attention.head_count_kv"], 8.0);
        assert_eq!(parse_gguf_header(&bytes[..bytes.len() - 5]), Err(GgufError::NeedMore));
        assert!(matches!(parse_gguf_header(b"NOPE...."), Err(GgufError::Invalid(_))));
    }

    #[test]
    fn memory_plan_is_weights_plus_q8_kv_plus_reserve() {
        let header = parse_gguf_header(&sample(131_072)).unwrap();
        let plan = gguf_memory_plan(&header, 1_000_000_000, 32_768).unwrap();
        // 32768 ctx * 32 layers * 8 kv heads * (128 + 128) * 34 / 32
        let kv = 32_768i64 * 32 * 8 * 256 * 34 / 32;
        assert_eq!(plan["memoryEstimate"]["kvBytes"], kv);
        assert_eq!(plan["estimatedVramBytes"], 1_000_000_000 + kv + GIB);
        assert_eq!((plan["contextWindow"].clone(), plan["maxContextWindow"].clone()), (json!(32_768), json!(131_072)));
        assert!(gguf_memory_plan(&header, 1, 1000).is_err());
        let small = parse_gguf_header(&sample(8192)).unwrap();
        assert!(gguf_memory_plan(&small, 1, 16_384).unwrap_err().to_string().contains("only 8192"));
    }
}
