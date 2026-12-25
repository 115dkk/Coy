//! What `send_to_phone` asks of the session that calls it: whether its `read` may open a file, whether a person is behind its work, and
//! where that person sees it.

use std::path::Path;
use std::sync::Arc;
use std::sync::OnceLock;

use async_trait::async_trait;
use mixdog_core_api::domain::tool::ToolContext;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_session::session::delegation;
use mixdog_core_session::session::run_stamps::Records;
use mixdog_tools::orch::send_to_phone::SendingSession;

use super::callers::ThreadCallers;
use super::dispatcher::PipelineDispatcher;

pub struct PhoneSender {
    callers: Arc<ThreadCallers>,
    records: Arc<dyn Records>,
    /// The policy of the sessions' turns, bound once the directory exists (after the tool pool is built).
    policy: OnceLock<Arc<PipelineDispatcher>>,
}

impl PhoneSender {
    pub fn new(callers: Arc<ThreadCallers>, records: Arc<dyn Records>) -> Self {
        Self { callers, records, policy: OnceLock::new() }
    }

    pub fn bind(&self, policy: Arc<PipelineDispatcher>) -> Result<(), &'static str> {
        self.policy.set(policy).map_err(|_| "phone sender")
    }
}

#[async_trait]
impl SendingSession for PhoneSender {
    async fn may_read(&self, ctx: &ToolContext, path: &Path) -> Result<(), String> {
        let policy = self.policy.get().ok_or_else(|| "the core is starting".to_owned())?;
        policy.may_read(ctx, path).await
    }

    async fn attended(&self, thread: &ThreadId) -> bool {
        self.callers.user_attends(thread).await
    }

    async fn shown_in(&self, thread: &ThreadId) -> ThreadId {
        delegation::shown_in(thread.as_str(), self.records.as_ref()).await.unwrap_or_else(|| thread.clone())
    }
}

impl crate::run_host::late::Bound for PhoneSender {
    fn cell(&self) -> &'static str {
        "phone sender"
    }

    fn is_bound(&self) -> bool {
        self.policy.get().is_some()
    }
}
