//! Settings reads do not wait for the first database opening. Writes use the same store as the tool.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use mixdog_app_protocol::v2::memory::{MemoryChange, MemoryChangeEntryParams, MemoryEntries, MemoryFailure, MemoryState};
use mixdog_core_api::ids::{ConnectionId, Method};
use mixdog_core_api::service::Admit;
use mixdog_core_api::{CoreError, CoreRequest, DomainService, Reply};
use mixdog_core_base::support::{OpScopes, decode, wrong_method};
use mixdog_protocol::DomainErrorDetail;
use mixdog_rt::DurabilityIo;
use mixdog_workspace::catalog::{Catalog, display_name};
use serde_json::Value;

use super::boot::MemoryStack;
use super::core::{entries, snapshot};
use super::error::MemoryError;
use super::project::resolve_project_id;
use super::service::NotReady;

pub struct Settings {
    pub enabled: bool,
    pub history_paused: bool,
}

pub struct EntryService {
    pub stack: Arc<MemoryStack>,
    pub settings: Arc<dyn Fn() -> Settings + Send + Sync>,
    pub catalog: Arc<Catalog>,
    pub lane: DurabilityIo,
    pub ops: OpScopes,
}

fn refused(code: &str, message: Option<String>) -> CoreError {
    CoreError::DomainError { domain: "memory".into(), code: Some(code.into()), message: message.map(Into::into), detail: None }
}

pub(super) fn refusal(error: MemoryError) -> CoreError {
    match error {
        MemoryError::EntryChanged(_) => refused("memoryChanged", None),
        MemoryError::EntryExists(_) => refused("memoryExists", None),
        MemoryError::EntryTooLong(limit) => CoreError::DomainError {
            domain: "memory".into(),
            code: Some("memoryTooLong".into()),
            message: None,
            detail: Some(Box::new(DomainErrorDetail::MemoryTooLong { limit })),
        },
        MemoryError::EntryEmpty => refused("memoryEmpty", None),
        other => refused("memoryRefused", Some(other.message())),
    }
}

fn failed(answer: &mut MemoryEntries, error: MemoryError) {
    let reason = NotReady::from(error);
    answer.state = MemoryState::Failed;
    answer.failure = Some(MemoryFailure { code: reason.code.into(), detail: reason.message });
}

fn status(stack: &MemoryStack, settings: Settings) -> MemoryEntries {
    let Settings { enabled, history_paused } = settings;
    let mut answer = MemoryEntries { enabled, history_paused, state: MemoryState::Off, step: None, failure: None, groups: Vec::new() };
    if enabled {
        match stack.entries_state() {
            Ok(None) => answer.state = MemoryState::Ready,
            Ok(Some(phase)) => {
                answer.state = MemoryState::Starting;
                answer.step = Some(phase.code().into());
            }
            Err(error) => failed(&mut answer, error),
        }
    }
    answer
}

fn writable(answer: MemoryEntries) -> Result<(), CoreError> {
    match answer.state {
        MemoryState::Off => Err(refused("memoryOff", None)),
        MemoryState::Starting => Err(refused("memoryStarting", None)),
        MemoryState::Failed => Err(refused("memoryRefused", answer.failure.map(|failure| failure.detail))),
        MemoryState::Ready => Ok(()),
    }
}

impl EntryService {
    async fn projects(&self) -> Result<entries::Projects, MemoryError> {
        let mut projects = entries::Projects::new();
        for row in self.catalog.list().await.map_err(|e| MemoryError::rejected(e.to_string()))? {
            let name = display_name(&row);
            // The registry writes the display name when it first makes a missing marker.
            let project = resolve_project_id(self.lane, Path::new(&row.path)).await?.unwrap_or_else(|| name.clone());
            projects.entry(project).or_insert((name, row.path));
        }
        Ok(projects)
    }

    async fn read(&self) -> Result<Reply, CoreError> {
        let mut answer = status(&self.stack, (self.settings)());
        if answer.state == MemoryState::Ready {
            let groups = async {
                let projects = self.projects().await?;
                self.stack.memory_access().run("services.memory.read-entries", move |db| async move { entries::groups(&db, projects).await }).await
            };
            match groups.await {
                Ok(groups) => answer.groups = groups,
                Err(error) => failed(&mut answer, error),
            }
        }
        serde_json::to_value(answer).map(Reply::Value).map_err(|error| refusal(error.into()))
    }

    async fn change(&self, change: MemoryChange) -> Result<Value, CoreError> {
        writable(status(&self.stack, (self.settings)()))?;
        let sensitive = self.stack.sensitive();
        let revision = self.stack.snapshot_revision();
        let data = self.stack.data_dir();
        let lane = self.lane;
        self.stack
            .memory_access()
            .run("services.memory.change-entry", move |db| async move {
                entries::change(&db, &sensitive, change).await?;
                snapshot::refresh(lane, &db, &data, &revision).await?;
                Ok(Value::Null)
            })
            .await
            .map_err(refusal)
    }
}

#[async_trait]
impl DomainService for EntryService {
    fn methods(&self) -> &'static [&'static str] {
        &["memory/readEntries", "memory/changeEntry"]
    }

    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        match req.method.as_str() {
            "memory/readEntries" => self.read().await,
            "memory/changeEntry" => {
                let params: MemoryChangeEntryParams = decode(&req)?;
                // A duplicate reads again. The op journal must not keep a copy of every memory.
                self.ops.run(&req, None, || self.change(params.change), || async { Ok(Value::Null) }).await?;
                self.read().await
            }
            method => Err(wrong_method("memory", method)),
        }
    }

    fn notify(&self, _method: Method, _params: Value, _from: ConnectionId) -> Admit {
        Admit::Accepted
    }
}
