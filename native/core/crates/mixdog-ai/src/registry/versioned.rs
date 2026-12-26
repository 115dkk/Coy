//! Warm the dialect for a model send. Listings resolve their own version only
//! after they have a credential and have decided to make a request.

use std::sync::Arc;

use async_trait::async_trait;
use mixdog_core_api::domain::keepalive::KeepaliveSchedule;
use mixdog_core_api::domain::provider::{ModelListing, ModelRequest, ModelStream, ProviderAdapter, ProviderError, SendEnd, WireCodec, WireRouting};
use mixdog_core_api::domain::retry::RetryPolicy;
use mixdog_protocol::ProviderId;

use crate::client_versions::{ClientVersions, Dialect};

pub struct VersionedAdapter {
    inner: Arc<dyn ProviderAdapter>,
    dialect: Dialect,
    versions: Arc<ClientVersions>,
}

impl VersionedAdapter {
    pub fn wrap(inner: Arc<dyn ProviderAdapter>, dialect: Dialect, versions: Arc<ClientVersions>) -> Arc<dyn ProviderAdapter> {
        Arc::new(Self { inner, dialect, versions })
    }
}

#[async_trait]
impl ProviderAdapter for VersionedAdapter {
    fn id(&self) -> &ProviderId {
        self.inner.id()
    }
    fn codec(&self) -> &dyn WireCodec {
        self.inner.codec()
    }
    fn retry_policy(&self) -> &RetryPolicy {
        self.inner.retry_policy()
    }
    fn retry_policy_for(&self, model: &str) -> &RetryPolicy {
        self.inner.retry_policy_for(model)
    }
    /// The dialect's version is read before the send raises its first stage, as Node's send awaits it first
    /// (`ensureAntigravityVersion`, `warmCursorClientVersion`).
    async fn prepare_send(&self, request: &ModelRequest) {
        self.versions.warm(self.dialect).await;
        self.inner.prepare_send(request).await;
    }
    fn retry_policy_of(&self, request: &ModelRequest) -> &RetryPolicy {
        self.inner.retry_policy_of(request)
    }
    fn send_stages_of(&self, request: &ModelRequest) -> mixdog_core_api::domain::provider::SendStages {
        self.inner.send_stages_of(request)
    }
    fn retry_line_of(&self, request: &ModelRequest) -> Option<mixdog_core_api::domain::provider::RetryLine> {
        self.inner.retry_line_of(request)
    }
    fn keepalive(&self) -> &KeepaliveSchedule {
        self.inner.keepalive()
    }
    fn models(&self) -> Option<&dyn ModelListing> {
        self.inner.models()
    }
    fn wire_routing(&self) -> Option<&dyn WireRouting> {
        self.inner.wire_routing()
    }
    fn cache_warm(&self) -> Option<&dyn mixdog_core_api::domain::cache_warm::CacheWarmSend> {
        self.inner.cache_warm()
    }
    fn input_count(&self) -> Option<&dyn mixdog_core_api::domain::input_count::InputCount> {
        self.inner.input_count()
    }
    async fn media_support(&self, request: &ModelRequest) -> mixdog_core_api::domain::provider::MediaSupport {
        self.inner.media_support(request).await
    }
    async fn media_wire(&self, request: &ModelRequest) -> mixdog_core_api::domain::media_input::MediaWire {
        self.inner.media_wire(request).await
    }
    async fn learn_media(&self, request: &ModelRequest) -> Result<(), ProviderError> {
        self.inner.learn_media(request).await
    }
    async fn takes_vision(&self, request: &ModelRequest) -> bool {
        self.inner.takes_vision(request).await
    }
    async fn image_route(&self, request: &ModelRequest) -> mixdog_image_egress::route::RouteFacts {
        self.inner.image_route(request).await
    }
    fn first_response_budget(
        &self,
        model: &str,
        parameters: Option<&mixdog_protocol::JsonValue>,
    ) -> Option<mixdog_core_api::domain::provider::FirstResponseBudget> {
        self.inner.first_response_budget(model, parameters)
    }
    // The wrapped class declares how it takes documents (Grok lowers a PDF to text).
    fn native_pdf(&self) -> bool {
        self.inner.native_pdf()
    }
    fn computer_coordinate_space(&self, model: &str) -> mixdog_core_api::domain::computer::CoordinateSpace {
        self.inner.computer_coordinate_space(model)
    }
    fn served_model_may_change_coordinate_space(&self, model: &str) -> bool {
        self.inner.served_model_may_change_coordinate_space(model)
    }
    fn native_documents(&self) -> Option<bool> {
        self.inner.native_documents()
    }
    fn input_excludes_cache(&self) -> Option<bool> {
        self.inner.input_excludes_cache()
    }

    async fn attempt(&self, request: Arc<ModelRequest>) -> Result<Box<dyn ModelStream>, ProviderError> {
        self.versions.warm(self.dialect).await;
        self.inner.attempt(request).await
    }

    fn send_stages(&self, model: &str) -> mixdog_core_api::domain::provider::SendStages {
        self.inner.send_stages(model)
    }

    fn retry_line(&self, model: &str) -> Option<mixdog_core_api::domain::provider::RetryLine> {
        self.inner.retry_line(model)
    }

    fn recovers_spent(&self, request: &ModelRequest, failure: &ProviderError) -> bool {
        self.inner.recovers_spent(request, failure)
    }

    fn recovers_cut(&self, request: &ModelRequest, failure: &ProviderError) -> bool {
        self.inner.recovers_cut(request, failure)
    }

    fn recovery_line(&self, model: &str, failure: &ProviderError) -> Option<String> {
        self.inner.recovery_line(model, failure)
    }

    async fn recover_spent(&self, request: Arc<ModelRequest>) -> Result<Box<dyn ModelStream>, ProviderError> {
        self.inner.recover_spent(request).await
    }

    fn release_send(&self, group: &str) {
        self.inner.release_send(group);
    }

    async fn settle_send(&self, group: &str, end: SendEnd) {
        self.inner.settle_send(group, end).await;
    }

    fn release_session(&self, session_id: &str) {
        self.inner.release_session(session_id);
    }

    fn release_unloaded_session(&self, session_id: &str) {
        self.inner.release_unloaded_session(session_id);
    }

    fn begin_loop(&self) {
        self.inner.begin_loop();
    }

    fn release_transport_scope(&self, scope: &str) {
        self.inner.release_transport_scope(scope);
    }
}
