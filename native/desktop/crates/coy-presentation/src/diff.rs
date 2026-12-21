use mixdog_app_protocol::v2::domain::{ReviewDiffGetParams, ReviewScope};
use mixdog_app_server_client::{ClientError, ProtocolClientExt, ThreadId};
use mixdog_protocol::TurnEndChangeState;
use serde::Deserialize;

use crate::PresentationModel;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffScope {
    Turn { checkpoint_id: Option<String> },
    Session,
    Repo { cwd: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffFile {
    pub path: String,
    pub old_path: Option<String>,
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
    #[serde(default)]
    pub binary: bool,
    pub state: Option<TurnEndChangeState>,
}

#[derive(Deserialize)]
struct Review {
    files: Vec<DiffFile>,
}

impl PresentationModel {
    pub async fn diff(&self, thread_id: &str, scope: DiffScope) -> Result<Vec<DiffFile>, ClientError> {
        let (scope, checkpoint_id, cwd) = match scope {
            DiffScope::Turn { checkpoint_id } => (ReviewScope::Turn, checkpoint_id, None),
            DiffScope::Session => (ReviewScope::Session, None, None),
            DiffScope::Repo { cwd } => (ReviewScope::Repo, None, Some(cwd.into())),
        };
        let params = ReviewDiffGetParams {
            scope,
            checkpoint_id,
            cwd,
            thread_id: (scope != ReviewScope::Repo).then(|| ThreadId::from(thread_id)),
            summary: (scope == ReviewScope::Turn).then_some(true),
            path: None,
            old_path: None,
            files: None,
            untracked: None,
            source: None,
            patch: None,
            known: None,
            cursor: None,
        };
        let review: Review = self.client()?.call_typed("review/diff/get", &params, Default::default()).await?;
        Ok(review.files)
    }
}
