//! A folder going away (a managed worktree removed, a project deleted) first disposes the terminals started inside it, so no
//! PTY keeps the folder locked (Node `registerWorktreeTerminalReleaser`, which called the `termDisposeUnder` operation; the
//! operation is core-internal now, desktop-services.md §4.1). The terminals are one hook of the shared set
//! (`mixdog_workspace::release::FolderReleases`) that `project/delete` and worktree removal both run.
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use mixdog_spawn::TerminalTabs;
use mixdog_workspace::release::FolderRelease;

/// Disposes the tabs whose cwd is at or under the folder.
pub struct TerminalFolderRelease {
    tabs: Arc<TerminalTabs>,
}

impl TerminalFolderRelease {
    pub fn new(tabs: Arc<TerminalTabs>) -> Self {
        Self { tabs }
    }
}

#[async_trait]
impl FolderRelease for TerminalFolderRelease {
    fn name(&self) -> &str {
        "terminals"
    }

    async fn release_under(&self, root: &Path) -> Result<(), String> {
        self.tabs.dispose_under(&root.to_string_lossy());
        Ok(())
    }
}

/// Validate only new shells. An existing tab can outlive its starting directory.
pub(crate) struct CheckedTerminals(pub Arc<mixdog_spawn::service::TerminalService>, pub mixdog_rt::InteractiveIo);

#[async_trait]
impl mixdog_core_api::DomainService for CheckedTerminals {
    fn methods(&self) -> &'static [&'static str] {
        self.0.methods()
    }
    fn notify(
        &self,
        method: mixdog_core_api::ids::Method,
        params: serde_json::Value,
        from: mixdog_core_api::ids::ConnectionId,
    ) -> mixdog_core_api::service::Admit {
        self.0.notify(method, params, from)
    }
    async fn call(&self, req: mixdog_core_api::CoreRequest) -> Result<mixdog_core_api::Reply, mixdog_core_api::CoreError> {
        use mixdog_core_api::CoreError;
        if req.method.as_str() == "terminal/ensure" && !req.params["tabId"].as_str().is_some_and(|id| self.0.tabs().creation_order(id).is_some()) {
            let options = &req.params["options"];
            let refuse = |code: &'static str, message: &'static str| CoreError::DomainError {
                domain: "terminal".into(),
                code: Some(code.into()),
                message: Some(message.into()),
                detail: None,
            };
            if let Some(cwd) = options["cwd"].as_str().filter(|s| !s.is_empty()).map(std::path::PathBuf::from) {
                #[allow(clippy::disallowed_methods, reason = "the directory check runs on the interactive lane")]
                let exists = mixdog_workspace::lanes::run(self.1, &req.ctx.cancel, move || cwd.is_dir()).await.map_err(|_| {
                    if req.ctx.cancel.is_cancelled() { CoreError::Cancelled { by: "caller".into() } } else { CoreError::QueueFull { queue: "terminal".into() } }
                })?;
                if !exists {
                    return Err(refuse("CWD_NOT_FOUND", "The terminal folder does not exist."));
                }
            }
            if let Some(profile) = options["profile"].as_str().map(str::trim).filter(|s| !s.is_empty())
                && !self.0.tabs().profiles().await.iter().any(|p| p.id == profile)
            {
                return Err(refuse("UNKNOWN_PROFILE", "The terminal profile is not available."));
            }
        }
        self.0.call(req).await
    }
}

#[cfg(test)]
mod tests {
    use mixdog_core_api::call::CallContext;
    use mixdog_core_api::call::CoreRequest;
    use mixdog_core_api::call::Reply;
    use mixdog_core_api::ids::ConnectionId;
    use mixdog_core_api::ids::Method;
    use mixdog_core_api::mock::MockLimits;
    use mixdog_core_api::mock::MockScopedFeeds;
    use mixdog_core_api::mock::MockStatePublisher;
    use mixdog_core_api::service::DomainService;
    use mixdog_protocol::Origin;
    use mixdog_spawn::LocalProcessManager;
    use mixdog_spawn::ProcessConfig;
    use mixdog_spawn::service::ProcessFeeds;
    use mixdog_spawn::service::TerminalService;
    use mixdog_spawn::service::TerminalServiceConfig;
    use mixdog_workspace::release::FolderReleases;
    use serde_json::json;
    use tokio_util::sync::CancellationToken;

    use super::*;

    #[tokio::test]
    async fn missing_folders_and_unknown_profiles_are_distinct() {
        let tokens = mixdog_rt::testing::tokens();
        let manager = LocalProcessManager::new(tokens.spawn_io, ProcessConfig::default());
        let feeds = ProcessFeeds::new(manager.clone(), Arc::new(MockScopedFeeds::new(MockLimits::default())));
        let checked = CheckedTerminals(
            TerminalService::new(manager, feeds, Arc::new(MockStatePublisher::default()), TerminalServiceConfig::default()),
            tokens.interactive_io,
        );
        let dir = tempfile::tempdir().unwrap();
        for (options, wanted) in [(json!({"cwd":dir.path().join("gone")}), "CWD_NOT_FOUND"), (json!({"profile":"not-a-profile"}), "UNKNOWN_PROFILE")] {
            let req = CoreRequest {
                method: Method("terminal/ensure"),
                params: json!({"options":options}),
                op: None,
                ctx: CallContext::connection(ConnectionId(1), Origin::Local, CancellationToken::new()),
            };
            let Err(mixdog_core_api::CoreError::DomainError { code, .. }) = checked.call(req).await else { panic!("expected refusal") };
            assert_eq!(code.as_deref(), Some(wanted));
        }
    }

    async fn ensure(terminal: &TerminalService, tab: &str, cwd: &Path) -> String {
        let params = json!({ "opId": "op-ensure", "tabId": tab, "options": { "cwd": cwd.to_string_lossy() } });
        let request = CoreRequest {
            method: Method("terminal/ensure"),
            params,
            op: None,
            ctx: CallContext::connection(ConnectionId(1), Origin::Local, CancellationToken::new()),
        };
        let Reply::Value(ensured) = terminal.call(request).await.unwrap() else {
            panic!("terminal/ensure answers with a value");
        };
        ensured["id"].as_str().expect("the ensured tab has an id").to_owned()
    }

    #[tokio::test(flavor = "multi_thread")]
    #[allow(
        clippy::disallowed_methods,
        reason = "Test-only fixture setup, source inspection or owned-file/process assertions; preserve the recorded filesystem case."
    )]
    async fn a_folder_going_away_disposes_the_terminals_inside_it_and_no_other() {
        let tokens = mixdog_rt::testing::tokens();
        let manager = LocalProcessManager::new(tokens.spawn_io, ProcessConfig::default());
        let feeds = ProcessFeeds::new(manager.clone(), Arc::new(MockScopedFeeds::new(MockLimits::default())));
        let terminal = TerminalService::new(manager, feeds, Arc::new(MockStatePublisher::default()), TerminalServiceConfig::default());
        let dir = tempfile::tempdir().unwrap();
        let worktree = dir.path().join("wt");
        let sibling = dir.path().join("wt-other");
        std::fs::create_dir_all(worktree.join("sub")).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();
        let inside = ensure(&terminal, "term_inside", &worktree.join("sub")).await;
        let outside = ensure(&terminal, "term_outside", &sibling).await;

        let releases = FolderReleases::new();
        releases.add(Arc::new(TerminalFolderRelease::new(terminal.tabs().clone())));
        let failures = releases.release_under(&worktree).await;
        assert!(failures.is_empty(), "{failures:?}");

        assert!(terminal.tabs().snapshot(&inside, None).is_none(), "the tab started in the worktree is disposed");
        assert!(terminal.tabs().snapshot(&outside, None).is_some(), "a tab in a folder that only shares the name prefix stays");
        terminal.tabs().dispose_all();
    }
}
