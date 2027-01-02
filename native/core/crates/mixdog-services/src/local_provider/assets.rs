use std::sync::Arc;

use mixdog_rt::DurabilityIo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::catalog::Catalog;
pub use super::catalog::{PendingRuntimeDownload, RuntimeAssetSpec, RuntimeReleaseCandidate};
use super::installations::{BeginCommit, Progress};

mod download;
mod links;
mod paused;
mod receipt;
mod release;
mod staging;

pub use download::{AssetError, Body, DownloadOptions, Fetched, Fetcher, ReqwestFetcher, download_verified_asset, sha256_file};
pub(super) use download::{download_model_files, part_path, probe};
pub use paused::{DiscardError, discard_downloads, resumable_installations};
pub(super) use receipt::{RUNTIME_RECEIPT, RuntimeVerification, verify_runtime_receipt};
pub use release::{LLAMA_CPP_RELEASES_API_BASE, check_stable_runtime_release_from, pinned_runtime_candidate};
#[cfg(test)]
pub(super) use staging::extract_archive;
pub use staging::{StageRuntimeOpts, StagedRuntime, cleanup_staged_runtime, commit_staged_runtime_on_disk, stage_and_verify_runtime};

/// Closed set of runtime update/revert error codes rendered as one short line per code in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeUpdateErrorCode {
    NoAssetForPlatform,
    HashMismatch,
    ExtractFailed,
    SmokeCheckFailed,
    DownloadFailed,
    Busy,
    NothingToRevert,
}

impl RuntimeUpdateErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoAssetForPlatform => "no_asset_for_platform",
            Self::HashMismatch => "hash_mismatch",
            Self::ExtractFailed => "extract_failed",
            Self::SmokeCheckFailed => "smoke_check_failed",
            Self::DownloadFailed => "download_failed",
            Self::Busy => "busy",
            Self::NothingToRevert => "nothing_to_revert",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeUpdateError {
    pub code: RuntimeUpdateErrorCode,
    pub detail: String,
    /// The disk was too full to start: what it still has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_bytes: Option<u64>,
}

impl RuntimeUpdateError {
    pub fn new(code: RuntimeUpdateErrorCode, detail: impl Into<String>) -> Self {
        Self { code, detail: detail.into(), free_bytes: None }
    }

    pub fn no_asset(detail: impl Into<String>) -> Self {
        Self::new(RuntimeUpdateErrorCode::NoAssetForPlatform, detail)
    }

    pub fn hash_mismatch(detail: impl Into<String>) -> Self {
        Self::new(RuntimeUpdateErrorCode::HashMismatch, detail)
    }

    pub fn extract_failed(detail: impl Into<String>) -> Self {
        Self::new(RuntimeUpdateErrorCode::ExtractFailed, detail)
    }

    pub fn smoke_failed(detail: impl Into<String>) -> Self {
        Self::new(RuntimeUpdateErrorCode::SmokeCheckFailed, detail)
    }

    pub fn download_failed(detail: impl Into<String>) -> Self {
        Self::new(RuntimeUpdateErrorCode::DownloadFailed, detail)
    }

    pub fn busy(detail: impl Into<String>) -> Self {
        Self::new(RuntimeUpdateErrorCode::Busy, detail)
    }

    pub fn nothing_to_revert(detail: impl Into<String>) -> Self {
        Self::new(RuntimeUpdateErrorCode::NothingToRevert, detail)
    }
}

impl std::fmt::Display for RuntimeUpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[local-provider] {}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for RuntimeUpdateError {}

fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Downloads one model after checking the runtime and memory.
pub async fn install_model(
    catalog: &Arc<Catalog>,
    fetcher: &dyn Fetcher,
    durability: DurabilityIo,
    entry: &Value,
    progress: Progress,
    cancel: CancellationToken,
    commit: BeginCommit,
) -> Result<Value, AssetError> {
    let hardware = catalog.hardware.detect(!super::platform::vulkan(&catalog.hardware.key)).await;
    if cancel.is_cancelled() {
        return Err(AssetError::Aborted);
    }
    let status = catalog.status(None).await?;
    if status["runtime"]["installed"] != true {
        return Err(AssetError::Other("[local-provider] install the Local Provider runtime first".into()));
    }
    let row = status["models"].as_array().into_iter().flatten().find(|row| row["id"] == entry["id"]);
    let estimate = row.and_then(|r| r["estimatedVramBytes"].as_i64()).unwrap_or(0);
    super::hardware::select_gpu(&hardware, estimate).map_err(|e| AssetError::Other(e.to_string()))?;
    let id = entry["id"].clone();
    let on_progress: Progress = std::sync::Arc::new(move |mut p| {
        p.insert("phase".into(), json!("model"));
        p.insert("modelId".into(), id.clone());
        progress(p);
    });
    let options = DownloadOptions { on_progress: Some(on_progress), cancel, ..DownloadOptions::new(durability) };
    download_model_files(catalog, fetcher, entry, options, commit).await?;
    catalog.status(None).await
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use sha2::{Digest, Sha256};

    use super::download::users_of;
    use super::receipt::{record_runtime_verification, verified_runtime};
    use super::*;

    struct Chunks(Vec<Vec<u8>>);

    #[async_trait]
    impl Body for Chunks {
        async fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
            Ok(if self.0.is_empty() { None } else { Some(self.0.remove(0)) })
        }
    }

    struct Fake {
        content: Vec<u8>,
        status: u16,
        https: bool,
        requested_from: Mutex<Vec<i64>>,
    }

    #[async_trait]
    impl Fetcher for Fake {
        async fn get(&self, _: &str, from: i64) -> Result<Fetched, String> {
            self.requested_from.lock().unwrap().push(from);
            let (status, body) =
                if from > 0 && self.status == 200 { (206, self.content[from as usize..].to_vec()) } else { (self.status, self.content.clone()) };
            Ok(Fetched {
                status,
                content_length: Some(body.len() as i64),
                https: self.https,
                body: Box::new(Chunks(body.chunks(4).map(<[u8]>::to_vec).collect())),
            })
        }
    }

    fn digest(bytes: &[u8]) -> String {
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    fn asset(content: &[u8]) -> Value {
        json!({"name": "a.bin", "url": "https://example.test/a.bin", "size": content.len(), "sha256": digest(content)})
    }

    fn fake(content: &[u8]) -> Fake {
        Fake { content: content.to_vec(), status: 200, https: true, requested_from: Mutex::default() }
    }

    fn opts() -> DownloadOptions {
        DownloadOptions { check_disk: false, ..DownloadOptions::new(mixdog_rt::testing::tokens().durability_io) }
    }

    #[tokio::test]
    async fn runtime_reuse_requires_current_archive_evidence_and_intact_executable() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let lane = mixdog_rt::testing::tokens().durability_io;
        let cancel = CancellationToken::new();
        let executable = "llama-server";
        let entry = json!({
            "key": "fixture",
            "executable": executable,
            "assets": [{"name": "runtime.zip", "sha256": digest(b"original archive")}],
        });
        let server = dir.join(executable);
        fs::write(&server, b"verified binary").unwrap();
        assert!(!verified_runtime(lane, dir, "fixture", "v1", executable, Some(&entry["assets"]), &cancel).await.unwrap());
        record_runtime_verification(lane, dir, &entry, "v1", executable, &cancel).await.unwrap();
        assert!(verified_runtime(lane, dir, "fixture", "v1", executable, Some(&entry["assets"]), &cancel).await.unwrap());
        let mut updated = entry.clone();
        updated["assets"][0]["sha256"] = json!(digest(b"different archive"));
        assert!(!verified_runtime(lane, dir, "fixture", "v1", executable, Some(&updated["assets"]), &cancel).await.unwrap());
        fs::write(&server, b"modified binary").unwrap();
        assert!(!verified_runtime(lane, dir, "fixture", "v1", executable, Some(&entry["assets"]), &cancel).await.unwrap());
    }

    /// A resume must not touch the partial file while the download it follows still has a write in
    /// flight, and must then continue from every byte that write put down. The first download is
    /// paused (cancelled) while its first write job is held on the gate.
    #[test]
    fn a_resume_waits_for_the_paused_download_to_settle_its_write() {
        use std::sync::mpsc;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("a.bin");
        let content = b"hello world!";
        let (first, second) = (fake(content), fake(content));
        let pause = CancellationToken::new();
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        // The gate also opens when the sender is dropped, so a failing assertion cannot leave the
        // write job blocked.
        let gate: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            entered_tx.send(()).ok();
            release_rx.lock().unwrap().recv().ok();
        });
        let run = |fetcher: &Fake, options: DownloadOptions| {
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(download_verified_asset(
                fetcher,
                &asset(content),
                &dest,
                options,
            ))
        };
        let partial = part_path(&dest);
        std::thread::scope(|scope| {
            let release = release_tx;
            let paused = scope.spawn(|| run(&first, DownloadOptions { write_batch: 4, cancel: pause.clone(), write_gate: Some(gate), ..opts() }));
            entered_rx.recv().unwrap();
            pause.cancel();
            let resumed = scope.spawn(|| run(&second, opts()));
            // The resume has reached the destination's lock when it is registered next to the holder.
            while users_of(&partial) < 2 {
                std::thread::yield_now();
            }
            assert!(second.requested_from.lock().unwrap().is_empty(), "the resume started while the paused download still owned the file");
            drop(release);
            assert!(matches!(paused.join().unwrap(), Err(AssetError::Aborted)));
            resumed.join().unwrap().unwrap();
        });
        assert_eq!(*second.requested_from.lock().unwrap(), vec![4], "the resume continues after the settled write");
        assert_eq!(fs::read(&dest).unwrap(), content);
        assert!(!part_path(&dest).exists());
        assert_eq!(users_of(&partial), 0, "the registry keeps no entry for a finished destination");
    }

    #[tokio::test]
    async fn a_partial_file_resumes_from_its_length_and_a_bad_digest_discards_it() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("a.bin");
        let content = b"hello world!";
        fs::write(part_path(&dest), &content[..5]).unwrap();
        let f = fake(content);
        download_verified_asset(&f, &asset(content), &dest, opts()).await.unwrap();
        assert_eq!(*f.requested_from.lock().unwrap(), vec![5]);
        assert_eq!(fs::read(&dest).unwrap(), content);
        let dest2 = dir.path().join("b.bin");
        let mut wrong = asset(content);
        wrong["sha256"] = json!(digest(b"other"));
        let err = download_verified_asset(&fake(content), &wrong, &dest2, opts()).await.unwrap_err();
        assert!(matches!(err, AssetError::DigestMismatch(_)));
        assert!(!dest2.exists() && !part_path(&dest2).exists());
    }

    const REFUSED: &[u8] = b"abcd";

    #[tokio::test]
    async fn a_non_https_asset_url_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut http = asset(REFUSED);
        http["url"] = json!("http://example.test/a");
        assert!(matches!(download_verified_asset(&fake(REFUSED), &http, &dir.path().join("a.bin"), opts()).await, Err(AssetError::NotHttps)));
    }

    #[tokio::test]
    async fn an_asset_without_a_size_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut no_size = asset(REFUSED);
        no_size["size"] = json!(0);
        assert!(matches!(download_verified_asset(&fake(REFUSED), &no_size, &dir.path().join("a.bin"), opts()).await, Err(AssetError::NoSize)));
    }

    #[tokio::test]
    async fn a_redirect_off_https_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut redirected = fake(REFUSED);
        redirected.https = false;
        assert!(matches!(download_verified_asset(&redirected, &asset(REFUSED), &dir.path().join("a.bin"), opts()).await, Err(AssetError::RedirectNotHttps)));
    }

    #[tokio::test]
    async fn a_server_error_status_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut server_error = fake(REFUSED);
        server_error.status = 503;
        assert!(matches!(download_verified_asset(&server_error, &asset(REFUSED), &dir.path().join("a.bin"), opts()).await, Err(AssetError::Http(503, _))));
    }

    #[tokio::test]
    async fn a_body_longer_than_declared_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut oversized = asset(REFUSED);
        oversized["size"] = json!(2);
        oversized["sha256"] = json!(digest(&REFUSED[..2]));
        assert!(matches!(download_verified_asset(&fake(REFUSED), &oversized, &dir.path().join("a.bin"), opts()).await, Err(AssetError::Oversize(_))));
    }

    #[tokio::test]
    async fn a_body_shorter_than_declared_stays_resumable() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("a.bin");
        let short = fake(&REFUSED[..2]);
        assert!(matches!(download_verified_asset(&short, &asset(REFUSED), &dest, opts()).await, Err(AssetError::Incomplete(_, 2, 4))));
        assert!(part_path(&dest).exists());
    }

    #[tokio::test]
    async fn a_cancelled_download_is_aborted() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        cancel.cancel();
        let cancelled = DownloadOptions { cancel, ..opts() };
        assert!(matches!(download_verified_asset(&fake(REFUSED), &asset(REFUSED), &dir.path().join("a.bin"), cancelled).await, Err(AssetError::Aborted)));
    }

    #[tokio::test]
    async fn a_bundle_resumes_at_the_unfinished_adapter_and_publishes_only_verified_files() {
        use super::super::registered_models::{bundle_filename, hugging_face_file_url, tests::model};
        use mixdog_fsio::space::{GIB, Space, testing::set_space};

        struct Mirror {
            model: Fake,
            shard: Fake,
            adapter: Fake,
        }

        #[async_trait]
        impl Fetcher for Mirror {
            async fn get(&self, url: &str, from: i64) -> Result<Fetched, String> {
                let route = match url.rsplit('/').next().unwrap() {
                    "model.gguf" => &self.model,
                    "shard.gguf" => &self.shard,
                    "adapter.gguf" => &self.adapter,
                    _ => panic!("unexpected URL: {url}"),
                };
                route.get(url, from).await
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let c = super::super::catalog::tests::catalog(dir.path());
        let mut entry = model(1, 16384);
        let id = entry["id"].as_str().unwrap().to_owned();
        let file = |role: &str, bytes: &[u8]| {
            let remote = format!("{role}.gguf");
            let url = hugging_face_file_url("owner/name", &"a".repeat(40), &remote);
            json!({
                "role": role, "filename": bundle_filename(&id, role, true), "remoteFilename": remote, "url": url,
                "repository": "owner/name", "revision": "a".repeat(40), "size": bytes.len(), "sha256": digest(bytes)
            })
        };
        entry["files"] = json!([file("model", b"weights"), file("shard", b"ngram"), file("adapter", b"lora")]);
        entry["size"] = json!(16);
        for field in ["url", "sha256", "remoteFilename"] {
            entry[field] = entry["files"][0][field].clone();
        }
        c.registry.register(&entry).await.unwrap();
        let mut mirror = Mirror { model: fake(b"weights"), shard: fake(b"ngram"), adapter: fake(b"lo") };
        let primary = c.model_path(&entry);
        let shard = c.model_path(&entry["files"][1]);
        let adapter = c.model_path(&entry["files"][2]);
        let disk = |extra: u64| set_space(dir.path(), Some(Space { free: GIB + extra, total: 10 * GIB }));
        let options = || DownloadOptions::new(c.lane());
        disk(15);
        let error = download_model_files(&c, &mirror, &entry, options(), Box::new(|| true)).await.unwrap_err();
        assert!(error.to_string().contains("not enough free disk space"));
        assert!(mirror.model.requested_from.lock().unwrap().is_empty());
        disk(16);
        let error = download_model_files(&c, &mirror, &entry, options(), Box::new(|| true)).await.unwrap_err();
        assert!(matches!(error, AssetError::Incomplete(_, 2, 4)));
        assert!(!primary.exists() && !shard.exists());
        let status = c.status(None).await.unwrap();
        let paused = resumable_installations(&c, &c.hardware.key, &status, vec![]).await.unwrap();
        let row = paused.iter().find(|r| r["modelId"] == id).unwrap();
        assert_eq!(row["receivedBytes"], 14);
        assert_eq!(row["totalBytes"], 16);
        assert!(c.installed_models().await.unwrap().is_empty());

        disk(2);
        mirror.adapter = fake(b"lora");
        let events = Arc::new(Mutex::new(Vec::new()));
        let updates = events.clone();
        let on_progress: Progress = Arc::new(move |p| updates.lock().unwrap().push(Value::Object(p)));
        let tracked = DownloadOptions { on_progress: Some(on_progress), ..options() };
        download_model_files(&c, &mirror, &entry, tracked.clone(), Box::new(|| true)).await.unwrap();
        assert_eq!(*mirror.model.requested_from.lock().unwrap(), [0]);
        assert_eq!(*mirror.shard.requested_from.lock().unwrap(), [0]);
        assert_eq!(*mirror.adapter.requested_from.lock().unwrap(), [2]);
        {
            let mut events = events.lock().unwrap();
            assert!(events.iter().all(|p| p["totalBytes"] == 16 && p["receivedBytes"].as_i64().unwrap() >= 14));
            assert!(events[..events.len() - 1].iter().all(|p| p["stage"] != "complete" && p["percent"] != 100));
            assert_eq!(events.last().unwrap()["percent"], 100);
            events.clear();
        }
        assert_eq!(fs::read(&primary).unwrap(), b"weights");
        assert_eq!(fs::read(shard).unwrap(), b"ngram");
        assert_eq!(fs::read(&adapter).unwrap(), b"lora");
        assert!(c.model_installed(&entry));

        fs::write(&primary, b"damaged").unwrap();
        fs::write(&adapter, b"oops").unwrap();
        fs::write(part_path(&primary), b"wei").unwrap();
        fs::write(part_path(&adapter), b"lo").unwrap();
        let status = c.status(None).await.unwrap();
        let model = status["models"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap();
        assert_eq!(model["installed"], true);
        assert_eq!(model["remainingDownloadBytes"], 6);
        let paused = resumable_installations(&c, &c.hardware.key, &status, vec![]).await.unwrap();
        let row = paused.iter().find(|r| r["modelId"] == id).unwrap();
        assert_eq!(row["phase"], "repair");
        assert_eq!(row["receivedBytes"], 10);
        disk(5);
        let error = download_model_files(&c, &mirror, &entry, options(), Box::new(|| true)).await.unwrap_err();
        assert!(error.to_string().contains("not enough free disk space"));
        assert_eq!(*mirror.model.requested_from.lock().unwrap(), [0]);

        disk(6);
        let error = download_model_files(&c, &mirror, &entry, tracked, Box::new(|| false)).await.unwrap_err();
        assert!(matches!(error, AssetError::Aborted));
        assert_eq!(events.lock().unwrap()[0]["receivedBytes"], 10);
        assert_eq!(fs::read(&primary).unwrap(), b"damaged");
        assert_eq!(fs::read(&adapter).unwrap(), b"oops");
        assert_eq!(fs::read(part_path(&primary)).unwrap(), b"weights");
        assert_eq!(fs::read(part_path(&adapter)).unwrap(), b"lora");
        discard_downloads(&c, "repair", Some(&id)).await.unwrap();
        assert!(!part_path(&primary).exists() && !part_path(&adapter).exists());
        fs::write(adapter, b"bad").unwrap();
        assert!(!c.model_installed(&entry));
    }

    #[tokio::test]
    async fn partial_files_surface_as_paused_installations_and_can_be_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let c = super::super::catalog::tests::catalog(dir.path());
        let weights = c.model_path(&c.model_entry("qwen3.8-27b-q4-k-m").unwrap());
        fs::create_dir_all(weights.parent().unwrap()).unwrap();
        fs::write(part_path(&weights), vec![1u8; 100]).unwrap();
        let status = c.status(Some("win32-x64-nvidia")).await.unwrap();
        let rows = resumable_installations(&c, "win32-x64-nvidia", &status, vec![]).await.unwrap();
        let row = rows.iter().find(|r| r["phase"] == "model").unwrap();
        assert_eq!((row["state"].clone(), row["receivedBytes"].clone()), (json!("paused"), json!(100)));
        // A live row for the same model suppresses the synthetic one.
        let live = vec![json!({"phase": "model", "modelId": "qwen3.8-27b-q4-k-m", "state": "running"})];
        assert_eq!(resumable_installations(&c, "win32-x64-nvidia", &status, live).await.unwrap().iter().filter(|r| r["phase"] == "model").count(), 1);
        discard_downloads(&c, "model", Some("qwen3.8-27b-q4-k-m")).await.unwrap();
        assert!(!part_path(&weights).exists());
        assert!(matches!(discard_downloads(&c, "model", Some("nope")).await, Err(DiscardError::UnknownModel)));
        assert!(matches!(discard_downloads(&c, "bogus", None).await, Err(DiscardError::BadPhase)));
    }
}
