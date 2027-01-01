use super::ProviderError;
use crate::providers::first_byte::FirstByteSettings;

pub(crate) const PREFILL_WAIT: std::time::Duration = std::time::Duration::from_secs(3600);

// None would restore the driver's shorter fallback windows.
pub(super) fn windows() -> FirstByteSettings {
    const HOUR: i64 = PREFILL_WAIT.as_millis() as i64;
    FirstByteSettings { provider_ms: HOUR, first_output_ms: Some(HOUR), semantic_idle_ms: Some(HOUR), ..FirstByteSettings::process() }
}

pub(super) fn stop_on_disconnect(error: &mut ProviderError) {
    if error.transport.is_some() && error.status.is_none() {
        error.should_retry = Some(false);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::cold_request;
    use super::super::*;
    use crate::providers::connect::rewrite::testing::{Paced, chat};
    use crate::transport::{Exchange, HttpResponse};
    use mixdog_core_api::domain::provider::TransportFault;
    use std::time::Duration;

    #[derive(Clone, Default)]
    struct Runtime(CancellationToken);

    impl Inference for Runtime {
        fn startup_cancel(&self) -> Option<CancellationToken> {
            Some(self.0.clone())
        }
        fn progress(&self, _: &str) {}
        fn finish(&self, _: Option<u64>, _: Option<u64>, _: Option<&str>) {}
    }

    #[async_trait]
    impl InstalledModels for Runtime {
        async fn installed(&self) -> Result<Vec<Value>, ProviderError> {
            Ok(vec![])
        }
    }
    #[async_trait]
    impl LocalRuntime for Runtime {
        async fn ensure_server(&self, _: &str, _: Option<CancellationToken>, _: &(dyn Fn(LocalWait) + Send + Sync)) -> Result<Endpoint, ProviderError> {
            Ok(Endpoint { base_url: "http://127.0.0.1/v1".into(), api_key: String::new() })
        }
        async fn begin(&self, _: &str, _: &(dyn Fn(LocalWait) + Send + Sync)) -> Result<Box<dyn Inference>, ProviderError> {
            Ok(Box::new(self.clone()))
        }
        fn installed_now(&self) -> Option<Vec<Value>> {
            None
        }
        fn supports_tools(&self, _: &str) -> Option<bool> {
            None
        }
    }

    struct SlowHead;
    #[async_trait]
    impl HttpSend for SlowHead {
        async fn send(&self, _: WireRequest, _: Exchange) -> Result<HttpResponse, ProviderError> {
            mixdog_rt::time::sleep(Duration::from_secs(1200)).await;
            Err(ProviderError::transport(TransportFault::Closed, DeliveryState::Ambiguous))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_header_wait_survives_silence_but_not_a_closed_connection() {
        let adapter = RegisteredAdapter::new(Arc::new(SlowHead), Arc::new(Runtime::default()));
        let before = tokio::time::Instant::now();
        let error = adapter.attempt(Arc::new(cold_request(false))).await.err().unwrap();
        assert_eq!(before.elapsed().as_secs(), 1200);
        assert_eq!(error.transport, Some(TransportFault::Closed));
        assert_eq!(error.should_retry, Some(false));
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_local_stream_waits_until_stopped() {
        let runtime = Arc::new(Runtime::default());
        let adapter = RegisteredAdapter::new(Paced::new(vec![]), runtime.clone());
        let mut stream = adapter.attempt(Arc::new(cold_request(false))).await.unwrap();
        let mut read = std::pin::pin!(stream.next());
        assert!(mixdog_rt::time::timeout(Duration::from_secs(1800), &mut read).await.is_err());
        let now = tokio::time::Instant::now();
        runtime.0.cancel();
        assert_eq!(read.await.unwrap().unwrap_err().message, "aborted");
        assert!(now.elapsed().is_zero());
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_first_output_and_a_long_pause_both_survive() {
        let wire = chat();
        let http = Paced::new(vec![vec![(700, wire.opening), (700, wire.output.clone()), (700, wire.output)]]);
        let adapter = RegisteredAdapter::new(http, Arc::new(Runtime::default()));
        let mut stream = adapter.attempt(Arc::new(cold_request(false))).await.unwrap();
        for _ in 0..2 {
            while !matches!(stream.next().await.expect("output").expect("no timeout"), StreamEvent::TextDelta(_)) {}
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_unfinished_body_ends_the_request_immediately() {
        let http = Paced::with_unary(vec![], |_| Some((200, vec![])));
        let adapter = RegisteredAdapter::new(http, Arc::new(Runtime::default()));
        let mut stream = adapter.attempt(Arc::new(cold_request(false))).await.unwrap();
        let now = tokio::time::Instant::now();
        let error = stream.next().await.unwrap().unwrap_err();
        assert!(now.elapsed().is_zero());
        assert_eq!(error.transport, Some(TransportFault::TruncatedStream));
        assert_eq!(error.should_retry, Some(false));
    }
}
