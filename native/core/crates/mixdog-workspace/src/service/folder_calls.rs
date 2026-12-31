use super::*;

impl WorkspaceService {
    /// A task a person starts registers its folder, not the checkout of a managed worktree.
    pub async fn worked_in(&self, path: &str) -> WsResult<()> {
        let path = mixdog_js::js_trim(path);
        if !Path::new(path).is_absolute() {
            return Err(WsError::invalid("project path must be absolute."));
        }
        let cancel = CancellationToken::new();
        match self.scope(path).await {
            Ok((owner, _)) => {
                let checked = run_fallible(self.lanes.interactive, &cancel, move || {
                    crate::catalog::canonical_directory(&owner, &owner.to_string_lossy())?;
                    Ok(owner)
                })
                .await?;
                self.catalog.touch(&checked.to_string_lossy(), None).await?;
            }
            Err(error) if error.reason == Reason::Coded("PROJECT_UNAVAILABLE") => {
                let project = self.catalog.add(path, &cancel, None).await?;
                if let Some(root) = project["path"].as_str() {
                    self.releases.restore_under(Path::new(root)).await;
                }
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    pub(super) async fn handle_places(&self, req: &CoreRequest) -> WsResult<Reply> {
        run_fallible(self.lanes.interactive, &req.ctx.cancel, || Ok(Reply::Value(crate::folders::places()))).await
    }

    pub(super) async fn handle_make_folder(&self, req: &CoreRequest) -> WsResult<Reply> {
        let parent = s(&req.params, "parent")?.to_owned();
        let name = s(&req.params, "name")?.to_owned();
        run_fallible(self.lanes.interactive, &req.ctx.cancel, move || crate::folders::make_folder(&parent, &name).map(Reply::Value)).await
    }

    pub(super) async fn handle_look(&self, req: &CoreRequest) -> WsResult<Reply> {
        let path = req.params.get("path").and_then(Value::as_str).unwrap_or_default().to_owned();
        run_fallible(self.lanes.interactive, &req.ctx.cancel, move || crate::folders::look(&path).map(Reply::Value)).await
    }
}
