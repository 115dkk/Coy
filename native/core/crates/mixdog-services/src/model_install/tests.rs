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
    /// Advertises `advertised` bytes and sends only the body.
    Truncated {
        body: Vec<u8>,
        advertised: usize,
    },
    /// Sends the headers, then nothing: only a cancel ends the download.
    Stall,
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
                        Some(Route::Truncated { body, advertised }) => {
                            let _ = stream.write_all(header("200 OK", *advertised).as_bytes()).await;
                            let _ = stream.write_all(body).await;
                        }
                        Some(Route::Stall) => {
                            let _ = stream.write_all(header("200 OK", 1000).as_bytes()).await;
                            let _ = stream.flush().await;
                            std::future::pending::<()>().await;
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
#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_download_ends_without_any_timer() {
    let server = Server::start(vec![("/stall", Route::Stall)]).await;
    let dir = tempfile::tempdir().expect("dir");
    let cancel = CancellationToken::new();
    let url = format!("{}/stall", server.base);
    let dest = dir.path().join("stall.bin");
    let stopper = cancel.clone();
    let run = async {
        let spec = Spec { url: &url, dest: &dest, max_bytes: 1000, expected_bytes: 1000, label: "stall", lane: lane() };
        download_to_file(&spec, None, &cancel).await
    };
    let (result, ()) = tokio::join!(run, async {
        while server.hits("/stall") == 0 {
            tokio::task::yield_now().await;
        }
        stopper.cancel();
    });
    assert!(matches!(result, Err(DownloadError::Cancelled)));
    assert!(!dest.exists());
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
#[tokio::test(flavor = "multi_thread")]
async fn a_download_routed_by_the_network_proxy_policy_still_lands() {
    let policy = mixdog_ai::netproxy::NetworkProxy::new(Arc::new(mixdog_ai::netproxy::ProcessEnv), mixdog_ai::netproxy::SystemProxy::default());
    // Nothing goes out before the setting is read from the config once; this config names no proxy.
    policy.adopt(&serde_json::json!({ "mode": "off" }));
    let clients = mixdog_ai::netproxy::clients::RoutedClients::new(policy, |_| reqwest::Client::builder().no_proxy().build());
    crate::model_install::route_downloads(Arc::new(clients));
    let body = big(3, 5_000);
    let server = Server::start(vec![("/routed", Route::Body(body.clone()))]).await;
    let dir = tempfile::tempdir().expect("dir");
    let dest = dir.path().join("routed.bin");
    let url = format!("{}/routed", server.base);
    let spec = Spec { url: &url, dest: &dest, max_bytes: 10_000, expected_bytes: 0, label: "routed", lane: lane() };
    assert_eq!(download_to_file(&spec, None, &CancellationToken::new()).await.expect("downloads"), body.len() as u64);
    assert_eq!(std::fs::read(&dest).expect("file"), body);
}
