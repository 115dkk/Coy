#![cfg(test)]

use super::*;
use crate::providers::local::{adapter, listing::InstalledModels, tests::cold_request};
use crate::transport::{Exchange, HttpSend};
use mixdog_core_api::domain::keepalive::KeepaliveSchedule;
use mixdog_core_api::domain::provider::{ProviderAdapter, StreamEvent};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Local;

#[async_trait]
impl InstalledModels for Local {
    async fn installed(&self) -> Result<Vec<serde_json::Value>, ProviderError> {
        Ok(vec![])
    }
}

#[async_trait]
impl HttpSend for Local {
    async fn send(&self, request: WireRequest, exchange: Exchange) -> Result<HttpResponse, ProviderError> {
        let (client, mut server) = tokio::io::duplex(8192);
        tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            server.read_exact(&mut buf[..1]).await.unwrap();
            mixdog_rt::time::sleep(Duration::from_secs(700)).await;
            server.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").await.unwrap();
            mixdog_rt::time::sleep(Duration::from_secs(700)).await;
            server.write_all(&crate::providers::connect::rewrite::testing::chat().output).await.unwrap();
        });
        let conn = h1::Conn::open(Box::new(client), 1, 1).await.unwrap();
        let url = url::Url::parse(&request.url).unwrap();
        NodeClient::new(KeepaliveSchedule::SPEC.tcp, None)
            .exchange_h1(conn, "test", &request, &url, exchange.writer, exchange.surface)
            .await
            .map_err(|e| e.error)
    }
}

#[tokio::test(start_paused = true)]
async fn local_prefill_can_outlast_both_http_timers() {
    let adapter = adapter(Arc::new(Local), "http://127.0.0.1/v1".into(), "", crate::providers::compat::retry::unprofiled(), Arc::new(Local), vec![]);
    let mut stream = adapter.attempt(Arc::new(cold_request(false))).await.unwrap();
    while !matches!(stream.next().await.unwrap().unwrap(), StreamEvent::TextDelta(_)) {}
}
