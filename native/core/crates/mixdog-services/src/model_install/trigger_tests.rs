use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use super::tests::{Route, Server, embed_config_with};
use crate::memory::embed::config::DEFAULT_MODEL_ID;
use crate::memory::embed::provider::EmbeddingProvider;
use crate::memory::recall::QueryEmbedder;
use crate::memory::runtime::{MemoryRuntime, RuntimeFlags};
use crate::tool_state::{StateTick, onnx_runtime_supported};

fn runtime(server: &Server, cache: &Path, flags: RuntimeFlags, tick: &StateTick) -> (Arc<MemoryRuntime>, Arc<EmbeddingProvider>) {
    runtime_over(server, cache, flags, tick, PathBuf::from("unused"))
}

fn runtime_over(server: &Server, cache: &Path, flags: RuntimeFlags, tick: &StateTick, ort_library: PathBuf) -> (Arc<MemoryRuntime>, Arc<EmbeddingProvider>) {
    let embedder = Arc::new(EmbeddingProvider::with_tick(embed_config_with(cache, ort_library), tick.clone()).with_hub(server.base.clone()));
    (MemoryRuntime::new(embedder.clone(), flags, None), embedder)
}

fn fetches(server: &Server) -> usize {
    server.hits(&format!("/{DEFAULT_MODEL_ID}/resolve/main/tokenizer.json"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_secondary_process_never_fetches_or_loads() {
    let server = Server::start(Vec::new()).await;
    let cache = tempfile::tempdir().expect("cache");
    let tick = StateTick::default();
    let (runtime, embedder) = runtime(&server, cache.path(), RuntimeFlags { secondary: true }, &tick);

    assert!(!runtime.install_model(&CancellationToken::new()).await.expect("answers"));
    assert_eq!(fetches(&server), 0);
    assert!(!embedder.is_installed().await.expect("reads") && !embedder.is_ready());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_explicit_install_leaves_recall_on_its_text_lanes() {
    let server = Server::start(Vec::new()).await;
    let cache = tempfile::tempdir().expect("cache");
    let tick = StateTick::default();
    let (runtime, embedder) = runtime(&server, cache.path(), RuntimeFlags::default(), &tick);

    assert!(runtime.install_model(&CancellationToken::new()).await.is_err());
    assert!(!embedder.is_ready());
    assert_eq!(
        crate::memory::recall::readiness::RecallEmbedder::new(embedder, false)
            .query_vector("anything", &tokio_util::sync::CancellationToken::new())
            .await
            .expect("not aborted"),
        None
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn explicit_install_downloads_the_files_without_starting_the_host() {
    if !onnx_runtime_supported() {
        return;
    }
    // Deliberately not an ONNX graph. The download path must not start inference.
    let id = DEFAULT_MODEL_ID;
    let server = Server::start(vec![
        (&format!("/{id}/resolve/main/tokenizer.json"), Route::Body(b"{}".to_vec())),
        (&format!("/{id}/resolve/main/tokenizer_config.json"), Route::Body(b"{}".to_vec())),
        (&format!("/{id}/resolve/main/onnx/model_quantized.onnx"), Route::Body(b"graph".to_vec())),
    ])
    .await;
    let cache = tempfile::tempdir().expect("cache");
    let tick = StateTick::default();
    let (runtime, embedder) = runtime(&server, cache.path(), RuntimeFlags::default(), &tick);
    assert_eq!(fetches(&server), 0);
    assert!(!embedder.is_installed().await.expect("reads"));

    assert!(runtime.install_model(&CancellationToken::new()).await.expect("installs without the inference library"));
    assert!(embedder.is_installed().await.expect("reads"));
    assert!(!embedder.is_ready());
    assert!(runtime.install_model(&CancellationToken::new()).await.expect("reinstall"));
    assert_eq!(fetches(&server), 1);
}
