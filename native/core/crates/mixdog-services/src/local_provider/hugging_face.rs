use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::context::LOCAL_CONTEXT_MIN_TOKENS;
use super::gguf::{GgufError, GgufHeader, MAX_HEADER_BYTES, default_gguf_memory_plan, gguf_memory_plan, parse_metadata};
use super::registered_models::{RegisteredModels, RegistryError, bundle_filename, hugging_face_file_url, is_repository_id, safe_filename};
use crate::media::store::now_ms;

pub const ORIGIN: &str = "https://huggingface.co";
const MAX_JSON: usize = 4 * 1024 * 1024;
const PREVIEW_TTL_MS: i64 = 15 * 60_000;
const MAX_PREVIEWS: usize = 100;

#[derive(Debug, thiserror::Error)]
pub enum HfError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Failed(String),
    #[error(transparent)]
    Registry(#[from] RegistryError),
}

fn invalid<T>(m: &str) -> Result<T, HfError> {
    Err(HfError::Invalid(m.to_owned()))
}
fn failed<T>(m: impl Into<String>) -> Result<T, HfError> {
    Err(HfError::Failed(m.into()))
}

impl From<GgufError> for HfError {
    fn from(e: GgufError) -> Self {
        Self::Failed(e.to_string())
    }
}

/// The HTTP surface inspection needs, so tests need no network.
#[async_trait::async_trait]
pub trait HfHttp: Send + Sync {
    /// GET `url` without redirects, answering a body bounded by `limit`.
    async fn get_json(&self, url: &str, limit: usize) -> Result<Value, String>;
    /// GET `bytes=start-end`; `(status, content-range, scheme-is-https, body)`.
    async fn get_range(&self, url: &str, start: u64, end: u64) -> Result<RangeResponse, String>;
}

pub struct RangeResponse {
    pub status: u16,
    pub content_range: String,
    pub https: bool,
    pub body: Vec<u8>,
}

pub struct ReqwestHf(reqwest::Client);

impl Default for ReqwestHf {
    fn default() -> Self {
        Self(reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(30)).build().expect("client builds"))
    }
}

async fn bounded_body(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>, String> {
    if !response.status().is_success() {
        return Err(format!("Hugging Face request failed: HTTP {}", response.status().as_u16()));
    }
    let mut out = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if out.len() + chunk.len() > limit {
            return Err("Hugging Face response exceeds the inspection limit".into());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

#[async_trait::async_trait]
impl HfHttp for ReqwestHf {
    async fn get_json(&self, url: &str, limit: usize) -> Result<Value, String> {
        let response = self.0.get(url).send().await.map_err(|e| e.to_string())?;
        serde_json::from_slice(&bounded_body(response, limit).await?).map_err(|e| e.to_string())
    }

    async fn get_range(&self, url: &str, start: u64, end: u64) -> Result<RangeResponse, String> {
        // The file URL answers a redirect to the CDN; follow it by hand, https only.
        let mut target = url.to_owned();
        for _ in 0..5 {
            let response = self.0.get(&target).header("Range", format!("bytes={start}-{end}")).send().await.map_err(|e| e.to_string())?;
            if response.status().is_redirection() {
                let next = response.headers().get("location").and_then(|v| v.to_str().ok()).ok_or("redirect without location")?;
                target = response.url().join(next).map_err(|e| e.to_string())?.to_string();
                if !target.starts_with("https://") {
                    return Err("The GGUF host redirected to a non-https URL.".into());
                }
                continue;
            }
            let status = response.status().as_u16();
            let content_range = response.headers().get("content-range").and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
            let https = response.url().scheme() == "https";
            let limit = (end - start + 1) as usize;
            let body = if status == 206 { bounded_body(response, limit).await? } else { Vec::new() };
            return Ok(RangeResponse { status, content_range, https, body });
        }
        Err("too many redirects".into())
    }
}

const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

use mixdog_js::truthy;

/// One GGUF row of the file listing; an absent size is absent, as in JSON from Node.
fn listed(entry: &Value) -> Value {
    let mut row = Map::new();
    row.insert("filename".into(), entry["rfilename"].clone());
    if let Some(size) = entry.get("size") {
        row.insert("sizeBytes".into(), size.clone());
    }
    row.insert("sha256".into(), entry.pointer("/lfs/sha256").filter(|v| truthy(v)).cloned().unwrap_or(Value::Null));
    Value::Object(row)
}

async fn fetch_gguf_header(http: &dyn HfHttp, url: &str, file_size: u64) -> Result<GgufHeader, HfError> {
    let mut size: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    while size <= MAX_HEADER_BYTES {
        let start = bytes.len() as u64;
        let end = file_size.min(size) - 1;
        let response = http.get_range(url, start, end).await.map_err(HfError::Failed)?;
        if response.status != 206
            || !response.https
            || response.content_range != format!("bytes {start}-{end}/{file_size}")
            || response.body.len() as u64 != end - start + 1
        {
            return failed("The GGUF host did not honor the bounded metadata range request.");
        }
        bytes.extend_from_slice(&response.body);
        match parse_metadata(&bytes) {
            Ok(header) => return Ok(header),
            Err(GgufError::NeedMore) if end + 1 != file_size => {}
            Err(e) => return Err(e.into()),
        }
        size *= 2;
    }
    failed(format!("GGUF metadata exceeds the {} MiB inspection limit.", MAX_HEADER_BYTES >> 20))
}

struct Preview {
    model: Value,
    expires_at: i64,
}

pub struct HuggingFaceCatalog {
    http: Box<dyn HfHttp>,
    registry: Arc<RegisteredModels>,
    previews: Mutex<HashMap<String, Preview>>,
}

fn repository_id(value: Option<&Value>) -> Result<&str, HfError> {
    let v = value.and_then(Value::as_str).filter(|v| is_repository_id(v));
    v.ok_or_else(|| HfError::Invalid("repository must be an owner/name Hugging Face model id.".into()))
}

fn requested_context(args: &Value) -> Result<Option<i64>, HfError> {
    let Some(v) = args.get("contextWindow") else { return Ok(None) };
    v.as_f64()
        .filter(|c| c.fract() == 0.0)
        .map(|c| c as i64)
        .filter(|c| (LOCAL_CONTEXT_MIN_TOKENS..=32768).contains(c))
        .map(Some)
        .ok_or_else(|| HfError::Invalid(format!("contextWindow must be between {LOCAL_CONTEXT_MIN_TOKENS} and 32768.")))
}

/// The LFS size and SHA-256 the repository lists for `filename`.
fn verified_gguf(files: &[&Value], filename: &str) -> Result<(i64, String), HfError> {
    if !safe_filename(filename) {
        return invalid("Select a GGUF file within the repository.");
    }
    let file = files.iter().find(|e| e["rfilename"] == filename);
    let size = file.and_then(|f| f.get("size")).and_then(Value::as_i64).filter(|s| (1..=MAX_SAFE_INTEGER).contains(s));
    let sha256 = file
        .and_then(|f| f.pointer("/lfs/sha256"))
        .and_then(Value::as_str)
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    let (Some(file), Some(size), Some(sha256)) = (file, size, sha256) else {
        return failed("Selected GGUF is missing verified LFS size/SHA-256 metadata.");
    };
    if file.pointer("/lfs/size").and_then(Value::as_i64) != Some(size) {
        return failed("Selected GGUF is missing verified LFS size/SHA-256 metadata.");
    }
    Ok((size, sha256.to_owned()))
}

fn preview_model(mut files: Vec<Value>, size: i64, plan: &Value) -> Value {
    let base = &files[0];
    let repository = base["repository"].as_str().unwrap();
    let sha = base["revision"].as_str().unwrap();
    let filename = base["remoteFilename"].as_str().unwrap();
    let mut name = format!("{repository} · {filename}");
    let mut hash = Sha256::new();
    if files.len() == 1 {
        hash.update(format!("{repository}|{sha}|{filename}"));
    } else {
        for file in &files {
            for key in ["role", "repository", "revision", "remoteFilename"] {
                hash.update(file[key].as_str().unwrap());
                hash.update([0]);
            }
        }
        for file in &files[1..] {
            name.push_str(" + ");
            name.push_str(file["remoteFilename"].as_str().unwrap());
        }
    }
    let digest = format!("{:x}", hash.finalize());
    let id = format!("hf-{}", &digest[..24]);
    let mut model = base.as_object().unwrap().clone();
    model.shift_remove("role");
    model.insert("id".into(), json!(id));
    model.insert("name".into(), json!(name));
    model.insert("filename".into(), json!(format!("{id}.gguf")));
    model.insert("size".into(), json!(size));
    if files.len() > 1 {
        let split = files[1]["role"] == "shard";
        for file in &mut files {
            file["filename"] = json!(bundle_filename(&id, file["role"].as_str().unwrap(), split));
        }
        model.insert("files".into(), Value::Array(files));
    }
    model.extend(plan.as_object().expect("plan is an object").clone());
    model.extend(Map::from_iter([
        ("supportsFunctionCalling".to_owned(), Value::Null),
        ("supportsReasoning".into(), Value::Null),
        ("supportsImages".into(), json!(false)),
        ("recommended".into(), json!(false)),
        ("compatibility".into(), json!("GGUF metadata checked; runtime loading and tool support not yet verified")),
    ]));
    Value::Object(model)
}

/// A split shard: `-00001-of-00003.gguf`.
fn is_shard(name: &str) -> bool {
    let lower = name.to_lowercase();
    let Some(stem) = lower.strip_suffix(".gguf") else { return false };
    let b = stem.as_bytes();
    b.len() >= 15 && {
        let t = &b[b.len() - 15..];
        t[0] == b'-' && t[1..6].iter().all(u8::is_ascii_digit) && &t[6..10] == b"-of-" && t[10..].iter().all(u8::is_ascii_digit)
    }
}

/// `URLSearchParams` value encoding (space becomes `+`).
fn encode(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        match b {
            b'*' | b'-' | b'.' | b'_' => out.push(b as char),
            b' ' => out.push('+'),
            b if b.is_ascii_alphanumeric() => out.push(b as char),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::gguf::tests::{kv_str, kv_u32, sample};
    use super::*;

    #[tokio::test]
    async fn inspect_large_tokenizer_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let mut gguf = sample(131072);
        gguf[16..24].copy_from_slice(&10u64.to_le_bytes());
        for key in ["tokenizer.one", "tokenizer.two"] {
            gguf.extend((key.len() as u64).to_le_bytes());
            gguf.extend(key.as_bytes());
            gguf.extend(8u32.to_le_bytes());
            gguf.extend((9u64 << 20).to_le_bytes());
            gguf.resize(gguf.len() + (9 << 20), b'x');
        }
        let size = gguf.len();
        let c = fake_catalog(dir.path(), false, [("m.gguf", gguf)]);
        let preview = c.inspect(&json!({"repository":"o/n","filename":"m.gguf"}), 0).await.unwrap();
        assert_eq!(preview["downloadBytes"], size);
    }

    struct Fake {
        info: Value,
        files: HashMap<&'static str, Vec<u8>>,
    }

    #[async_trait::async_trait]
    impl HfHttp for Fake {
        async fn get_json(&self, url: &str, _: usize) -> Result<Value, String> {
            if url.contains("/api/models?") { Ok(json!([{"id": "o/n", "downloads": 5}, {"id": "bad id", "downloads": 1}])) } else { Ok(self.info.clone()) }
        }
        async fn get_range(&self, url: &str, start: u64, end: u64) -> Result<RangeResponse, String> {
            let gguf = &self.files[url.rsplit('/').next().unwrap()];
            let total = gguf.len() as u64;
            let end = end.min(total - 1);
            Ok(RangeResponse {
                status: 206,
                content_range: format!("bytes {start}-{end}/{total}"),
                https: true,
                body: gguf[start as usize..=end as usize].to_vec(),
            })
        }
    }

    fn catalog(dir: &std::path::Path, gated: bool) -> HuggingFaceCatalog {
        fake_catalog(dir, gated, [("m.gguf", sample(131_072))])
    }

    fn fake_catalog<const N: usize>(dir: &std::path::Path, gated: bool, files: [(&'static str, Vec<u8>); N]) -> HuggingFaceCatalog {
        let siblings: Vec<_> =
            files.iter().map(|(name, bytes)| json!({"rfilename":name, "size":bytes.len(), "lfs":{"sha256":"d".repeat(64), "size":bytes.len()}})).collect();
        let info = json!({
            "sha": "c".repeat(40), "gated": gated, "cardData": {"license": "apache-2.0"},
            "siblings": siblings,
        });
        HuggingFaceCatalog::new(Box::new(Fake { info, files: files.into() }), Arc::new(RegisteredModels::new(dir, mixdog_rt::testing::tokens().durability_io)))
    }

    #[tokio::test]
    async fn registration_pins_a_complete_split_and_an_optional_lora_under_a_distinct_id() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = sample(32768);
        first[16..24].copy_from_slice(&11u64.to_le_bytes());
        let mut second = first[..24].to_vec();
        second[16..24].copy_from_slice(&3u64.to_le_bytes());
        let mut adapter = second.clone();
        kv_str(&mut adapter, "general.architecture", "llama");
        kv_str(&mut adapter, "general.type", "adapter");
        kv_str(&mut adapter, "adapter.type", "lora");
        for (n, part) in [&mut first, &mut second].into_iter().enumerate() {
            kv_u32(part, "split.no", n as u32);
            kv_u32(part, "split.count", 2);
            kv_u32(part, "split.tensors.count", 2);
        }
        let total = first.len() + second.len() + adapter.len();
        let name = "m-00001-of-00002.gguf";
        let mut inconsistent = second.clone();
        inconsistent.truncate(inconsistent.len() - 4);
        inconsistent.extend(3u32.to_le_bytes());
        let c = fake_catalog(dir.path(), false, [(name, first), ("table.gguf", second), ("ko.gguf", adapter), ("other.gguf", inconsistent)]);
        let mut args = json!({"repository":"o/n","filename":name,"secondShard":{"repository":"o/table","filename":"table.gguf"}});
        let plain = c.inspect(&args, 0).await.unwrap();
        args["adapter"] = json!({"repository":"o/ko","filename":"ko.gguf"});
        let preview = c.inspect(&args, 0).await.unwrap();
        assert_ne!(plain["model"]["id"], preview["model"]["id"]);
        assert_eq!(preview["downloadBytes"], total);
        assert_eq!(preview["model"]["memoryEstimate"]["weightsBytes"], total);
        c.register(preview["previewId"].as_str().unwrap(), true).await.unwrap();
        c.registry().reload().await;
        let mut model = c.registry().list().remove(0);
        let id = model["id"].as_str().unwrap();
        assert_eq!(model["files"][1]["filename"], format!("{id}-00002-of-00002.gguf"));
        assert_eq!(model["files"][2]["repository"], "o/ko");
        model["files"][1]["filename"] = json!("../other.gguf");
        assert!(matches!(c.registry().register(&model).await, Err(RegistryError::InvalidModel)));
        args["secondShard"]["filename"] = json!("other.gguf");
        assert!(c.inspect(&args, 0).await.unwrap_err().to_string().contains("two-shard"));
    }
    #[tokio::test]
    async fn inspect_lists_files_then_previews_one_and_register_needs_the_license() {
        let dir = tempfile::tempdir().unwrap();
        let c = catalog(dir.path(), false);
        let listing = c.inspect(&json!({"repository": "o/n"}), 0).await.unwrap();
        assert_eq!(listing["files"].as_array().unwrap().len(), 1);
        assert_eq!(listing["license"], "apache-2.0");
        let preview = c.inspect(&json!({"repository": "o/n", "filename": "m.gguf"}), 0).await.unwrap();
        let model = &preview["model"];
        assert!(model["id"].as_str().unwrap().starts_with("hf-"));
        assert_eq!(model["contextWindow"], 16_384, "no GPU holds the default window");
        assert_eq!(model["supportsImages"], false);
        let id = preview["previewId"].as_str().unwrap();
        assert!(matches!(c.register(id, false).await, Err(HfError::Invalid(_))));
        let done = c.register(id, true).await.unwrap();
        assert_eq!(done["registered"], true);
        assert_eq!(c.registry().list().len(), 1);
        assert!(c.register(id, true).await.is_err(), "a used preview is consumed");
    }
    #[tokio::test]
    async fn gated_models_incomplete_shards_traversal_and_bad_contexts_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert!(catalog(dir.path(), true).inspect(&json!({"repository": "o/n"}), 0).await.is_err());
        let c = catalog(dir.path(), false);
        for name in ["m-00001-of-00002.gguf", "../m.gguf", "a\\b.gguf"] {
            assert!(matches!(c.inspect(&json!({"repository": "o/n", "filename": name}), 0).await, Err(HfError::Invalid(_))), "{name}");
        }
        assert!(c.inspect(&json!({"repository": "o/n", "filename": "other.gguf"}), 0).await.is_err());
        assert!(c.inspect(&json!({"repository": "../x"}), 0).await.is_err());
        assert!(c.inspect(&json!({"repository": "o/n", "filename": "m.gguf", "contextWindow": 1000}), 0).await.is_err());
    }
}

impl HuggingFaceCatalog {
    /// `registry` is the catalog's own registry: both must see the same registered models.
    pub fn new(http: Box<dyn HfHttp>, registry: Arc<RegisteredModels>) -> Self {
        Self { http, registry, previews: Mutex::default() }
    }

    pub fn registry(&self) -> &RegisteredModels {
        &self.registry
    }

    pub async fn search(&self, query: Option<&Value>) -> Result<Value, HfError> {
        // The length limit counts the query as given, the emptiness test the trimmed one.
        let query = query.and_then(Value::as_str).filter(|q| mixdog_js::utf16_len(q) <= 200).map(mixdog_js::js_trim).filter(|q| !q.is_empty());
        let Some(query) = query else { return invalid("query must contain 1–200 characters.") };
        let url = format!("{ORIGIN}/api/models?search={}&filter=gguf&limit=20&sort=downloads&direction=-1", encode(query));
        let rows = self.http.get_json(&url, MAX_JSON).await.map_err(HfError::Failed)?;
        let Some(rows) = rows.as_array() else { return failed("Invalid Hugging Face search response") };
        let models: Vec<Value> = rows
            .iter()
            .take(20)
            .filter(|r| is_repository_id(r.get("id").and_then(Value::as_str).unwrap_or("")))
            .map(|r| {
                let id = r["id"].as_str().expect("filtered");
                // `Number(row.downloads) || 0`
                let downloads = r.get("downloads").map_or(f64::NAN, mixdog_js::to_number);
                json!({"repository": id, "downloads": if downloads.is_nan() { 0.0 } else { downloads }, "source": format!("{ORIGIN}/{id}")})
            })
            .collect();
        Ok(json!({"models": models}))
    }

    async fn repository(&self, repository: &str) -> Result<Value, HfError> {
        let info = self.http.get_json(&format!("{ORIGIN}/api/models/{repository}?blobs=true"), MAX_JSON).await.map_err(HfError::Failed)?;
        let flag = |k: &str| info.get(k).is_some_and(truthy);
        if flag("private") || flag("gated") || flag("disabled") {
            return failed("Only public, ungated Hugging Face models can be installed.");
        }
        let sha = info.get("sha").and_then(Value::as_str).filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        let Some(sha) = sha else { return failed("Hugging Face did not supply an immutable revision.") };
        let license = info.pointer("/cardData/license").and_then(Value::as_str).filter(|l| !mixdog_js::js_trim(l).is_empty() && mixdog_js::utf16_len(l) <= 200);
        let Some(license) = license else { return failed("Model license is missing; inspect its license before installation.") };
        Ok(json!({"repository":repository,"revision":sha,"license":license,"siblings":info["siblings"]}))
    }

    async fn inspect_file(&self, repo: &Value, filename: &str, role: &str) -> Result<(Value, GgufHeader), HfError> {
        let repository = repo["repository"].as_str().unwrap();
        let sha = repo["revision"].as_str().unwrap();
        let (size, sha256) = verified_gguf(&Self::files(repo), filename)?;
        let url = hugging_face_file_url(repository, sha, filename);
        let header = fetch_gguf_header(self.http.as_ref(), &url, size as u64).await?;
        let file = json!({"role":role, "repository":repository, "revision":sha, "remoteFilename":filename,
            "url":url, "source":format!("{ORIGIN}/{repository}/tree/{sha}"), "license":repo["license"],"size":size,"sha256":sha256});
        Ok((file, header))
    }

    fn files(info: &Value) -> Vec<&Value> {
        info.get("siblings")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|e| e.get("rfilename").and_then(Value::as_str).is_some_and(|n| n.to_lowercase().ends_with(".gguf")))
            .collect()
    }

    /// With no `filename`: the repository's GGUF files. With one: a preview of the complete model.
    pub async fn inspect(&self, args: &Value, max_gpu_memory: i64) -> Result<Value, HfError> {
        let repository = repository_id(args.get("repository"))?;
        let requested = requested_context(args)?;
        let repo = self.repository(repository).await?;
        let sha = repo["revision"].as_str().unwrap();
        let Some(filename) = args.get("filename").filter(|f| truthy(f)) else {
            if args.get("secondShard").is_some() || args.get("adapter").is_some() {
                return invalid("Specify a base filename with secondShard or adapter.");
            }
            let files = Self::files(&repo);
            return Ok(json!({
                "repository": repository, "revision": sha, "license": repo["license"], "source": format!("{ORIGIN}/{repository}"),
                "files": files.iter().take(200).map(|e| listed(e)).collect::<Vec<_>>(),
                "filesTruncated": files.len() > 200,
            }));
        };
        let Some(filename) = filename.as_str() else { return invalid("Select a GGUF filename.") };
        if is_shard(filename) && (!filename.to_ascii_lowercase().ends_with("-00001-of-00002.gguf") || args.get("secondShard").is_none()) {
            return invalid("Select the first GGUF shard and specify its secondShard. Only two-part models are supported.");
        }
        let (base, header) = self.inspect_file(&repo, filename, "model").await?;
        header.require_model()?;
        let mut files = vec![base];
        for (option, role) in [("secondShard", "shard"), ("adapter", "adapter")] {
            let Some(spec) = args.get(option) else {
                if role == "shard" {
                    header.validate_split(None)?;
                }
                continue;
            };
            let source = repository_id(spec.get("repository"))?;
            let Some(name) = spec["filename"].as_str() else { return invalid("Specify a GGUF filename for each companion.") };
            let other;
            let listing = if source == repository {
                &repo
            } else {
                other = self.repository(source).await?;
                &other
            };
            let (file, companion) = self.inspect_file(listing, name, role).await?;
            if role == "shard" {
                header.validate_split(Some(&companion))?;
            } else {
                header.validate_adapter(&companion)?;
            }
            files.push(file);
        }
        let size: i64 = files.iter().map(|file| file["size"].as_i64().unwrap()).sum();
        if size > MAX_SAFE_INTEGER {
            return failed("Combined GGUF size exceeds safe integer range.");
        }
        let plan = match requested {
            None => default_gguf_memory_plan(&header, size, max_gpu_memory)?,
            Some(c) => gguf_memory_plan(&header, size, c)?,
        };
        let model = preview_model(files, size, &plan);
        let now = now_ms();
        let preview_id = uuid::Uuid::new_v4().to_string();
        {
            let mut previews = self.previews.lock().unwrap();
            previews.retain(|_, p| p.expires_at >= now);
            if previews.len() >= MAX_PREVIEWS {
                return failed("Too many pending model inspections; wait for them to expire.");
            }
            previews.insert(preview_id.clone(), Preview { model: model.clone(), expires_at: now + PREVIEW_TTL_MS });
        }
        Ok(json!({
            "previewId": preview_id, "expiresAt": now + PREVIEW_TTL_MS, "model": model, "downloadBytes": size,
            "licenseUrl": format!("{ORIGIN}/{repository}/tree/{sha}"),
            "note": "No model was registered or installed. Review license and resource requirements before approval.",
        }))
    }

    pub async fn register(&self, preview_id: &str, license_accepted: bool) -> Result<Value, HfError> {
        let model = {
            let previews = self.previews.lock().unwrap();
            previews.get(preview_id).filter(|p| p.expires_at >= now_ms()).map(|p| p.model.clone())
        };
        let Some(model) = model else { return failed("Model inspection expired; inspect again before registering.") };
        if !license_accepted {
            return invalid("Explicit license acceptance is required.");
        }
        let registered = self.registry.register(&model).await?;
        self.previews.lock().unwrap().remove(preview_id);
        Ok(json!({"model": registered, "registered": true, "downloadStarted": false}))
    }
}
