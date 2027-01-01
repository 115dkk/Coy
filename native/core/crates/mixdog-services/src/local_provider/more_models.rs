use serde_json::{Value, json};

pub(super) fn manifest(vulkan: bool) -> Value {
    let mut manifest: Value = serde_json::from_str(super::catalog::MANIFEST).expect("valid bundled manifest");
    let models = manifest["models"].as_array_mut().expect("bundled models");
    if vulkan {
        // Leave the CUDA and Metal free-memory threshold at its published value.
        for model in models.iter_mut().filter(|m| m["revision"] == "0669b98607d47046c7c2b3f801011d54a08cfccf") {
            model["estimatedVramBytes"] = json!(24_611_015_008i64);
            model["architecture"] = json!("qwen35");
            model["description"] = json!("For a computer with a graphics card with 24 GB of memory.");
        }
    }
    let more: Vec<Value> = serde_json::from_str(include_str!("../../data/local-provider-models.json")).expect("valid proposed models");
    models.extend(more);
    manifest
}
