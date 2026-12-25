/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Coy: this file is not in the release. It is what is needed of the release's tests/main.rs to let Servo load something without the rest of it.

use std::path::PathBuf;
use std::sync::Arc;

use content_security_policy::Violation;
use embedder_traits::resources::{Resource, ResourceBytes, ResourceReaderMethods};
use embedder_traits::{EventLoopWaker, GenericEmbedderProxy};
use net::async_runtime::spawn_blocking_task;
use net::connector::{
    CACertificates, CertificateErrorOverrideManager, create_http_client, create_tls_config,
};
use net::cookie_storage::CookieStorage;
use net::embedder::NetToEmbedderMsg;
use net::fetch::methods::{FetchContext, fetch};
use net::filemanager_thread::FileManager;
use net::http_cache::{HttpCache, HttpCacheAssignment};
use net::protocols::ProtocolRegistry;
use net::request_interceptor::RequestInterceptor;
use net::test::HttpState;
use net_traits::FetchTaskTarget;
use net_traits::blob_url_store::{BlobTokenCommunicator, UrlWithBlobClaim};
use net_traits::filemanager_thread::FileTokenCheck;
use net_traits::request::{Referrer, Request, RequestBuilder};
use net_traits::response::Response;
use parking_lot::RwLock;
use servo_base::id::WebViewId;
use servo_url::ServoUrl;

/// Servo's lists and pages, which no load here needs. Empty is allowed.
struct NoResources;

embedder_traits::submit_resource_reader!(&NoResources);

impl ResourceReaderMethods for NoResources {
    fn read(&self, _: Resource) -> ResourceBytes {
        ResourceBytes::from_static(b"")
    }
    fn sandbox_access_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn sandbox_access_files_dirs(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

struct Waker;

impl EventLoopWaker for Waker {
    fn wake(&self) {}
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(Self)
    }
}

/// Nobody reads what comes.
struct Reader;

impl FetchTaskTarget for Reader {
    fn process_request_body(&mut self, _: &Request) {}
    fn process_response(&mut self, _: &Request, _: &Response) {}
    fn process_response_chunk(&mut self, _: &Request, _: bytes::Bytes) {}
    fn process_response_eof(&mut self, _: &Request, _: &Response) {}
    fn process_csp_violations(&mut self, _: &Request, _: Vec<Violation>) {}
    fn process_response_length_hint(&mut self, _: &Request, _: usize) {}
}

/// `embedder` hears what the program that embeds Servo would. The runtime has to be there (`init_async_runtime`).
pub fn context(embedder: crossbeam_channel::Sender<NetToEmbedderMsg>) -> FetchContext {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let embedder = GenericEmbedderProxy {
        sender: embedder,
        event_loop_waker: Box::new(Waker),
    };
    let manager = CertificateErrorOverrideManager::new();
    let tls = create_tls_config(CACertificates::Default, false, manager.clone());
    let state = HttpState {
        hsts_list: RwLock::default(),
        cookie_jar: RwLock::new(CookieStorage::new(150)),
        auth_cache: RwLock::default(),
        cors_cache: RwLock::default(),
        history_states: RwLock::default(),
        http_cache: HttpCache::new(HttpCacheAssignment::Public),
        client: create_http_client(tls),
        override_manager: manager,
        embedder_proxy: embedder.clone(),
    };
    FetchContext {
        state: Arc::new(state),
        user_agent: "a test".into(),
        filemanager: FileManager::new(embedder.clone(), BlobTokenCommunicator::stub_for_testing()),
        file_token: FileTokenCheck::NotRequired,
        request_interceptor: Arc::new(tokio::sync::Mutex::new(RequestInterceptor::new(embedder))),
        cancellation_listener: Arc::default(),
        protocols: Arc::new(ProtocolRegistry::with_internal_protocols()),
        websocket_chan: None,
        ca_certificates: CACertificates::Default,
        ignore_certificate_errors: false,
        preloaded_resources: Default::default(),
        in_flight_keep_alive_records: Default::default(),
    }
}

/// A request of a page of the same server.
#[allow(dead_code, reason = "each test uses a part of this")]
pub fn request(url: &str) -> RequestBuilder {
    request_of(None, url)
}

/// The same for a view of the program.
pub fn request_of(view: Option<WebViewId>, url: &str) -> RequestBuilder {
    let url = ServoUrl::parse(url).unwrap();
    let origin = url.origin();
    RequestBuilder::new(view, UrlWithBlobClaim::new(url, None), Referrer::NoReferrer)
        .policy_container(Default::default())
        .origin(origin)
}

pub fn load(request: RequestBuilder, context: &FetchContext) -> Response {
    spawn_blocking_task(fetch(request.build(), &mut Reader, context))
}
