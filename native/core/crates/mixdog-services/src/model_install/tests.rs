//! Installs against a local HTTP server: sizes, hashes, stamps, progress,
//! partial and failing downloads, cancellation, and the embedding model's
//! real files end to end.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::memory::embed::engine::EmbedConfig;
use crate::model_install::{DownloadError, Progress, ProgressSink, Spec, download_to_file, sha256_file};

#[derive(Clone)]
pub(super) enum Route {
    Body(Vec<u8>),
    /// One block at a time, released by the test after it observes the previous block.
    Paced {
        blocks: usize,
        next: Arc<tokio::sync::Notify>,
    },
    /// Advertises `advertised` bytes and sends only the body.
    Truncated {
        body: Vec<u8>,
        advertised: usize,
    },
}

pub(super) struct Server {
    pub(super) base: String,
    hits: Arc<Mutex<HashMap<String, usize>>>,
}

impl Server {
    pub(super) async fn start(routes: Vec<(&str, Route)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let routes: HashMap<String, Route> = routes.into_iter().map(|(p, r)| (p.to_owned(), r)).collect();
        let hits: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
        let seen = hits.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let (routes, seen) = (routes.clone(), seen.clone());
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut buffer = [0u8; 1024];
                    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut buffer).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => request.extend_from_slice(&buffer[..n]),
                        }
                    }
                    let text = String::from_utf8_lossy(&request);
                    let path = text.split_whitespace().nth(1).unwrap_or_default().to_owned();
                    *seen.lock().expect("hits").entry(path.clone()).or_default() += 1;
                    let header = |status: &str, length: usize| format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
                    match routes.get(&path) {
                        None => {
                            let _ = stream.write_all(header("404 Not Found", 0).as_bytes()).await;
                        }
                        Some(Route::Body(body)) => {
                            let _ = stream.write_all(header("200 OK", body.len()).as_bytes()).await;
                            let _ = stream.write_all(body).await;
                        }
                        Some(Route::Paced { blocks, next }) => {
                            let block = vec![42; 64 * 1024];
                            let _ = stream.write_all(header("200 OK", blocks * block.len()).as_bytes()).await;
                            for _ in 0..*blocks {
                                next.notified().await;
                                if stream.write_all(&block).await.is_err() {
                                    break;
                                }
                            }
                        }
                        Some(Route::Truncated { body, advertised }) => {
                            let _ = stream.write_all(header("200 OK", *advertised).as_bytes()).await;
                            let _ = stream.write_all(body).await;
                        }
                    }
                });
            }
        });
        Self { base, hits }
    }

    pub(super) fn hits(&self, path: &str) -> usize {
        self.hits.lock().expect("hits").get(path).copied().unwrap_or(0)
    }
}

pub(super) fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn recorder() -> (ProgressSink, Arc<Mutex<Vec<Progress>>>) {
    let log: Arc<Mutex<Vec<Progress>>> = Arc::default();
    let sink = log.clone();
    (Arc::new(move |p| sink.lock().expect("progress").push(p)), log)
}

pub(super) fn big(seed: u8, len: usize) -> Vec<u8> {
    (0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed) | 1).collect()
}

pub(super) fn lane() -> mixdog_rt::CpuBulk {
    mixdog_rt::testing::tokens().cpu_bulk
}
#[tokio::test(flavor = "multi_thread")]
async fn download_reports_bytes_checks_size_and_leaves_nothing_on_failure() {
    let body = big(1, 400_000);
    let server =
        Server::start(vec![("/ok", Route::Body(body.clone())), ("/short", Route::Truncated { body: body[..1000].to_vec(), advertised: body.len() })]).await;
    let dir = tempfile::tempdir().expect("dir");
    let cancel = CancellationToken::new();
    let (sink, log) = recorder();

    let dest = dir.path().join("ok.bin");
    let url = format!("{}/ok", server.base);
    let spec = Spec { url: &url, dest: &dest, max_bytes: body.len() as u64, expected_bytes: body.len() as u64, label: "ok", lane: lane() };
    assert_eq!(download_to_file(&spec, Some(&sink), &cancel).await.expect("downloads"), body.len() as u64);
    assert_eq!(std::fs::read(&dest).expect("file"), body);
    let progress = log.lock().expect("log").clone();
    assert!(progress.len() >= 2, "{progress:?}");
    assert!(progress.windows(2).all(|w| w[0].downloaded <= w[1].downloaded));
    assert_eq!(progress.last().map(|p| (p.downloaded, p.total)), Some((body.len() as u64, body.len() as u64)));

    let short = dir.path().join("short.bin");
    let url = format!("{}/short", server.base);
    let spec = Spec { url: &url, dest: &short, max_bytes: 1 << 20, expected_bytes: 0, label: "short", lane: lane() };
    let error = download_to_file(&spec, None, &cancel).await.expect_err("truncated");
    assert!(matches!(error, DownloadError::Size(_) | DownloadError::Network(_)), "{error}");
    assert!(!short.exists(), "a failed download leaves no file");
    assert_eq!(server.hits("/short"), 4, "a failure is retried a few times");

    let url = format!("{}/missing", server.base);
    let spec = Spec { url: &url, dest: &short, max_bytes: 10, expected_bytes: 0, label: "missing", lane: lane() };
    let error = download_to_file(&spec, None, &cancel).await.expect_err("404");
    assert!(matches!(error, DownloadError::Http { status: 404, .. }), "{error}");
    assert_eq!(server.hits("/missing"), 1, "a 4xx answer is terminal");

    let over = Spec { url: &format!("{}/ok", server.base), dest: &short, max_bytes: 1000, expected_bytes: 0, label: "over", lane: lane() };
    assert!(matches!(download_to_file(&over, None, &cancel).await, Err(DownloadError::Size(_))));
    assert_eq!(sha256_file(lane(), &dest).await.expect("hash"), sha(&body));
}

#[tokio::test(start_paused = true)]
async fn a_silent_body_leaves_the_last_block_on_disk() {
    use mixdog_rt::time::Instant;
    use std::time::Duration;

    let next = Arc::new(tokio::sync::Notify::new());
    let server = Server::start(vec![("/silent", Route::Paced { blocks: 2, next: next.clone() })]).await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("model.part");
    let url = format!("{}/silent", server.base);
    let spec = Spec { url: &url, dest: &dest, max_bytes: 131072, expected_bytes: 131072, label: "model", lane: lane() };
    let (sink, log) = recorder();
    let cancel = CancellationToken::new();
    let download = super::download_on(&spec, Some(&sink), &cancel);
    tokio::pin!(download);
    next.notify_one();
    while log.lock().unwrap().last().is_none_or(|p| p.downloaded == 0) {
        tokio::select! {
            result = &mut download => panic!("ended before the first block: {result:?}"),
            () = tokio::task::yield_now() => {}
        }
    }
    let start = Instant::now();
    assert_eq!(download.await.unwrap_err().to_string(), "model: no data for 60 seconds");
    assert!((Duration::from_secs(60)..Duration::from_secs(61)).contains(&start.elapsed()));
    assert_eq!(std::fs::read(&dest).unwrap(), vec![42; 65536]);
}

#[tokio::test(start_paused = true)]
async fn each_block_renews_the_minute_of_silence_even_after_twenty_minutes() {
    use mixdog_rt::time::Instant;
    use std::time::Duration;

    let next = Arc::new(tokio::sync::Notify::new());
    let server = Server::start(vec![("/moving", Route::Paced { blocks: 23, next: next.clone() })]).await;
    let dir = tempfile::tempdir().unwrap();
    let total = 23 * 65536;
    let body = vec![42; total];
    let manifest = serde_json::json!({"model": {
        "filename": "m.bin", "url": format!("{}/moving", server.base), "size": total, "sha256": sha(&body)
    }});
    let tokens = mixdog_rt::testing::tokens();
    let installer = crate::voice::ManagedVoiceInstaller::new(crate::voice::InstallerParts {
        data_dir: dir.path().to_owned(),
        manifest,
        platform_keys: vec![],
        env_vars: vec![],
        pid: std::process::id(),
        durability: tokens.durability_io,
        bulk: tokens.cpu_bulk,
        now: Arc::new(|| 1),
    });
    let (sink, log) = recorder();
    let start = Instant::now();
    use crate::voice::{Missing, VoiceInstaller};
    let download = installer.install(Missing { whisper: false, model: true, ffmpeg: false }, "standard", Some(sink), CancellationToken::new());
    tokio::pin!(download);
    // Do not let the paused clock auto-advance while the real socket or file lane is catching up.
    for block in 1..=22 {
        next.notify_one();
        while log.lock().unwrap().last().is_none_or(|p| p.downloaded < block * 65536) {
            tokio::select! {
                result = &mut download => panic!("ended at block {block}: {result:?}"),
                () = tokio::task::yield_now() => {}
            }
        }
        mixdog_rt::time::sleep(Duration::from_secs(55)).await;
    }
    assert!(start.elapsed() > Duration::from_secs(1200));
    next.notify_one();
    loop {
        tokio::select! {
            result = &mut download => { result.unwrap(); break; }
            () = tokio::task::yield_now() => {}
        }
    }
    assert_eq!(std::fs::read(dir.path().join("voice/models/m.bin")).unwrap(), body);
}

pub(super) fn embed_config_with(cache: &Path, ort_library: PathBuf) -> EmbedConfig {
    EmbedConfig {
        model_id: crate::memory::embed::config::DEFAULT_MODEL_ID.into(),
        cache_dir: cache.to_owned(),
        ort_library,
        dtype: None,
        sessions: 1,
        lane: lane(),
    }
}
