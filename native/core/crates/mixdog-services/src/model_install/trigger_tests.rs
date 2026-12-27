use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use super::tests::{Server, embed_config_with};
use crate::memory::embed::provider::EmbeddingProvider;
use crate::memory::recall::QueryEmbedder;
use crate::memory::runtime::{MemoryRuntime, RuntimeFlags};
use crate::tool_state::StateTick;

fn runtime(server: &Server, cache: &Path, flags: RuntimeFlags, tick: &StateTick) -> (Arc<MemoryRuntime>, Arc<EmbeddingProvider>) {
    runtime_over(server, cache, flags, tick, PathBuf::from("unused"))
}

fn runtime_over(server: &Server, cache: &Path, flags: RuntimeFlags, tick: &StateTick, ort_library: PathBuf) -> (Arc<MemoryRuntime>, Arc<EmbeddingProvider>) {
    let embedder = Arc::new(EmbeddingProvider::with_tick(embed_config_with(cache, ort_library), tick.clone()).with_hub(server.base.clone()));
    (MemoryRuntime::new(embedder.clone(), flags, None), embedder)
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
