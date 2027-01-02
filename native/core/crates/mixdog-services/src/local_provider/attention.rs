use std::collections::HashMap;

use super::gguf::GgufError;

// Count every layer at full context, even where a sliding window needs less.
pub(super) fn cache_width(arch: &str, numbers: &HashMap<String, f64>, layers: &HashMap<String, Vec<f64>>, blocks: i64) -> Result<f64, GgufError> {
    let field = |name: &str| {
        let key = format!("{arch}.{name}");
        (numbers.get(&key).copied(), layers.get(&key))
    };
    let fields = ["embedding_length", "attention.head_count", "attention.head_count_kv", "attention.key_length", "attention.value_length"].map(field);
    let arrays = fields.iter().filter_map(|(_, array)| *array);
    if arrays.clone().any(|v| v.len() as i64 != blocks) {
        return Err(GgufError::Invalid("GGUF attention array length differs from block count".into()));
    }
    let uniform = arrays.count() == 0;
    let mut width = 0.0;
    for i in 0..if uniform { 1 } else { blocks as usize } {
        let [embedding, heads, kv, key, value] = fields.map(|(scalar, array)| array.map(|a| a[i]).or(scalar).unwrap_or(0.0));
        // NemoChonk marks recurrent layers with zero KV heads. They have no per-token attention cache.
        if arch == "nemochonk" && fields[2].1.is_some() && kv == 0.0 {
            continue;
        }
        let valid = |v: f64| v.fract() == 0.0 && v > 0.0 && v < 9e15;
        let dimension = |n: f64| if n == 0.0 || n.is_nan() { embedding / heads } else { n };
        let (key, value) = (dimension(key), dimension(value));
        if ![embedding, heads, kv, key, value].into_iter().all(valid) {
            return Err(GgufError::Invalid("Unsupported GGUF attention dimensions".into()));
        }
        width += kv * (key + value);
    }
    if width == 0.0 {
        return Err(GgufError::Invalid("Unsupported GGUF attention dimensions".into()));
    }
    Ok(if uniform { width * blocks as f64 } else { width })
}

#[cfg(test)]
mod tests {
    use super::super::gguf::{gguf_memory_plan, parse_gguf_header, tests::sample};

    #[test]
    fn each_layers_heads_use_that_layers_dimensions() {
        let mut bytes = sample(32768);
        bytes[16..24].copy_from_slice(&10u64.to_le_bytes());
        for (key, odd, even) in [("llama.attention.head_count_kv", 1u32, 8u32), ("llama.attention.key_length", 512, 256)] {
            bytes.extend((key.len() as u64).to_le_bytes());
            bytes.extend(key.as_bytes());
            bytes.extend(9u32.to_le_bytes());
            bytes.extend(4u32.to_le_bytes());
            bytes.extend(32u64.to_le_bytes());
            for _ in 0..16 {
                bytes.extend(odd.to_le_bytes());
                bytes.extend(even.to_le_bytes());
            }
        }
        let header = parse_gguf_header(&bytes).unwrap();
        let plan = gguf_memory_plan(&header, 100, 32768).unwrap();
        assert_eq!(plan["memoryEstimate"]["kvBytes"], 32768i64 * 16 * ((512 + 128) + 8 * (256 + 128)) * 34 / 32);
    }

    #[test]
    fn only_attention_layers_in_nemochonk_grow_a_kv_cache() {
        let numbers = [("embedding_length", 4096.), ("attention.head_count", 32.)].map(|(key, value)| (format!("nemochonk.{key}"), value)).into();
        let layers = [("nemochonk.attention.head_count_kv".to_owned(), vec![0., 1., 0.])].into();
        assert_eq!(super::cache_width("nemochonk", &numbers, &layers, 3).unwrap(), 256.);
    }
}
