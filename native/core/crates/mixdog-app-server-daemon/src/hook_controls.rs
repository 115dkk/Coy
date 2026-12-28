//! The hooks page and the folder card (ADR 0053). Switches share the config operation gate, not the agent's setup actions.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use mixdog_app_protocol::v2::params::{
    HooksAnswerFolderParams, HooksFolderParams, HooksListParams, HooksMarkSeenParams, HooksSetAllParams, HooksSetSwitchParams,
};
use mixdog_core::run_host::compose_parts::common_of_header;
use mixdog_core::run_host::rules::PromptLayers;
use mixdog_core_api::ids::{ConnectionId, Method};
use mixdog_core_api::service::Admit;
use mixdog_core_api::{CoreError, CoreRequest, DomainService, Reply};
use mixdog_core_base::support::{OpScopes, decode, failed, invalid, on_lane_wait, wrong_method};
use mixdog_core_config::config::{
    AdoptionGuard, Config,
    hooks::{self, Change},
};
use mixdog_core_session::session::SessionDirectory;
use mixdog_mcp::agent_plugins::ExtensionAgents;
use mixdog_mcp::hook_bus::HookBus;
use mixdog_protocol::hooks::{HookSourceKind, HooksFolder, HooksList};
use mixdog_rt::{InteractiveIo, MaintenanceIo};
use serde_json::{Value, json};

const METHODS: &[&str] = &["hooks/list", "hooks/folder", "hooks/setSwitch", "hooks/setAll", "hooks/answerFolder", "hooks/markSeen"];

pub(crate) struct Service {
    config: Config,
    directory: Arc<SessionDirectory>,
    ops: OpScopes,
    io: MaintenanceIo,
    interactive: InteractiveIo,
    _adoption: AdoptionGuard,
}

fn path(s: String) -> Result<PathBuf, CoreError> {
    if !Path::new(&s).is_absolute() || s.contains('\0') {
        return Err(invalid("path", "An absolute folder path is required."));
    }
    Ok(PathBuf::from(s))
}

impl Service {
    pub fn new(config: Config, directory: Arc<SessionDirectory>, bus: &HookBus, ops: OpScopes, io: MaintenanceIo, interactive: InteractiveIo) -> Self {
        // A bounded signal preserves the trailing change while one announcement is cooling down.
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        let tell = config.clone();
        drop(mixdog_rt::spawn("hooks.changed", mixdog_rt::TaskClass::Work, async move {
            while rx.recv().await.is_some() {
                tell.announce("hooks/changed", json!({}));
                mixdog_rt::time::sleep_unrefed(Duration::from_secs(1)).await;
            }
        }));
        let files = tx.clone();
        bus.on_project_read(Arc::new(move || {
            let _ = files.try_send(());
        }));
        let current = config.clone();
        let last = Mutex::new(config.get("hooks"));
        let adoption = config.on_adoption(move || {
            let next = current.get("hooks");
            let mut previous = last.lock().unwrap_or_else(|e| e.into_inner());
            if *previous != next {
                *previous = next;
                let _ = tx.try_send(());
            }
        });
        Self { config, directory, ops, io, interactive, _adoption: adoption }
    }

    async fn list(&self, req: &CoreRequest, location: Option<(PathBuf, PathBuf)>) -> Result<HooksList, CoreError> {
        let data = self.config.path().parent().ok_or_else(|| failed("hooks", "The data folder is missing."))?.to_owned();
        let agents = ExtensionAgents::of(&self.config.agent());
        let root = data.clone();
        let mut list = on_lane_wait(self.io, &req.ctx.cancel, move |lane| {
            let at = location.as_ref().map(|(cwd, project)| (cwd.as_path(), project.as_path()));
            mixdog_mcp::hook_bus::config::list(lane, &root, at, &agents)
        })
        .await?;
        if list.hooks.iter().any(|row| row.source.id.is_some()) {
            let models = on_lane_wait(self.interactive, &req.ctx.cancel, move |lane| {
                let files = mixdog_core_prompt::prompt::source_files::FileReads::new(lane);
                PromptLayers::read(&files, &data).plugins
            })
            .await?;
            for row in &mut list.hooks {
                row.models = row.source.id.as_ref().is_some_and(|id| models.names(id));
            }
        }
        Ok(list)
    }

    async fn folder(&self, req: &CoreRequest) -> Result<HooksFolder, CoreError> {
        let params: HooksFolderParams = decode(req)?;
        let header = self.directory.try_stored_header(&params.thread_id).await?.ok_or_else(|| invalid("threadId", "This conversation does not exist."))?;
        let common = common_of_header(&header);
        let (Some(cwd), Some(project)) = (common.session_cwd, common.project) else {
            return Ok(HooksFolder { folder: None, hooks: Vec::new() });
        };
        let list = self.list(req, Some((cwd, project))).await?;
        let hooks = list.hooks.into_iter().filter(|h| h.source.kind == HookSourceKind::Project).collect();
        Ok(HooksFolder { folder: list.folder, hooks })
    }

    async fn known(&self, req: &CoreRequest, project: &Path) -> Result<Vec<String>, CoreError> {
        let mut locations = vec![project.to_owned()];
        // A card can describe a task checkout whose declarations do not exist in the original checkout.
        for id in self.directory.loaded_ids() {
            if let Some(header) =
                self.directory.loaded_fields(&id, &["workspace", "desktopSession", "cwd", "hookProjectPath", "isolatedWorktreeRoot", "isolatedSourceCwd"])
            {
                let common = common_of_header(&header);
                if let (Some(owner), Some(cwd)) = (common.project, common.session_cwd)
                    && mixdog_mcp::hooks::path_key(&owner) == mixdog_mcp::hooks::path_key(project)
                    && !locations.contains(&cwd)
                {
                    locations.push(cwd);
                }
            }
        }
        let data = self.config.path().parent().ok_or_else(|| failed("hooks", "The data folder is missing."))?.to_owned();
        let project = project.to_owned();
        on_lane_wait(self.io, &req.ctx.cancel, move |lane| mixdog_mcp::hook_bus::config::project_names(lane, &data, &project, &locations)).await
    }

    async fn change(&self, req: &CoreRequest) -> Result<Value, CoreError> {
        let change = match req.method.as_str() {
            "hooks/setAll" => Change::All { on: decode::<HooksSetAllParams>(req)?.on },
            "hooks/setSwitch" => {
                let params: HooksSetSwitchParams = decode(req)?;
                if params.name.trim().is_empty() {
                    return Err(invalid("name", "A hook name is required."));
                }
                Change::Switch { name: params.name, on: params.on }
            }
            "hooks/answerFolder" => {
                let params: HooksAnswerFolderParams = decode(req)?;
                let folder = path(params.path)?;
                let known = if params.run == Some(true) { self.known(req, &folder).await? } else { Vec::new() };
                Change::Answer { path: folder.display().to_string(), run: params.run, known }
            }
            "hooks/markSeen" => {
                let folder = path(decode::<HooksMarkSeenParams>(req)?.path)?;
                Change::Seen { path: folder.display().to_string(), known: self.known(req, &folder).await? }
            }
            other => return Err(wrong_method("hooks", other)),
        };
        hooks::apply(&self.config, change).await.map_err(|error| failed("hooks", error.node_message()))?;
        Ok(json!({}))
    }
}

#[async_trait]
impl DomainService for Service {
    fn methods(&self) -> &'static [&'static str] {
        METHODS
    }
    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        match req.method.as_str() {
            "hooks/list" => {
                let project = decode::<HooksListParams>(&req)?.project_path.map(path).transpose()?;
                Ok(Reply::Value(json!(self.list(&req, project.map(|p| (p.clone(), p))).await?)))
            }
            "hooks/folder" => Ok(Reply::Value(json!(self.folder(&req).await?))),
            _ => self.ops.run(&req, None, || self.change(&req), || async { Ok(json!({})) }).await,
        }
    }
    fn notify(&self, _method: Method, _params: Value, _from: ConnectionId) -> Admit {
        Admit::Accepted
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "test fixtures on disk")]
mod tests {
    use super::*;
    use mixdog_core_api::domain::mock::MockProcessManager;
    use mixdog_core_base::support::testing::{request, scopes, value, with_op};

    #[tokio::test(flavor = "multi_thread")]
    async fn a_folder_is_answered_once_even_when_the_task_adds_a_hook() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let tokens = mixdog_rt::testing::tokens();
        let lanes = mixdog_core_config::config::ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
        let (config, _) =
            Config::open(data.join(mixdog_core_config::user_data::CONFIG_FILE), Arc::new(mixdog_core_api::mock::MockStatePublisher::default()), lanes)
                .await
                .unwrap();
        let (announce, mut news) = tokio::sync::mpsc::unbounded_channel();
        config.announce_to(Arc::new(move |method, params| {
            if method == "hooks/changed" {
                let _ = announce.send(params);
            }
        }));
        let rig = mixdog_core_session::session::testing::Rig::new();
        let directory = Arc::new(SessionDirectory::new(rig.deps()));
        let bus = HookBus::new(data.into(), tokens.maintenance_io, Arc::new(MockProcessManager::default()), None, None, None, None);
        let project = data.join("original");
        let task = data.join("task");
        std::fs::create_dir_all(task.join(".coy")).unwrap();
        let header = json!({"cwd":task,"workspace":{"projectPath":project}}).as_object().unwrap().clone();
        directory.create_with_id("thread".into(), header, json!({})).await.unwrap();
        let service = Service::new(config, directory, &bus, scopes(data, "config").await, tokens.maintenance_io, tokens.interactive_io);
        let card = async || value(&service, request("hooks/folder", json!({"threadId":"thread"}), None)).await.unwrap();
        let change = async |method: &'static str, params: Value, n: u64| value(&service, request(method, with_op(params, n), Some(n))).await.unwrap();
        let file = task.join(".coy/hooks.json");
        std::fs::write(&file, r#"{"toolBefore":[{"action":"deny"}]}"#).unwrap();
        assert_eq!(card().await["folder"], json!({"path":project,"answer":"none","hooks":1}));
        change("hooks/answerFolder", json!({"path":project,"run":true}), 1).await;
        std::fs::write(&file, r#"{"toolBefore":[{"action":"deny"},{"action":"ask"}]}"#).unwrap();
        let heard = mixdog_rt::time::timeout(Duration::from_secs(3), news.recv()).await.unwrap();
        assert_eq!(heard, Some(json!({})));
        let view = card().await;
        assert_eq!(view["folder"]["answer"], "yes");
        assert_eq!(view["hooks"][0]["isNew"], false);
        assert_eq!(view["hooks"][1]["isNew"], true);
        assert!(view["hooks"][1]["silent"].is_null());
        change("hooks/markSeen", json!({"path":project}), 2).await;
        assert_eq!(card().await["hooks"][1]["isNew"], false);
        change("hooks/setSwitch", json!({"name":view["hooks"][1]["name"],"on":false}), 3).await;
        assert_eq!(card().await["hooks"][1]["on"], false);
        change("hooks/setAll", json!({"on":false}), 4).await;
        assert_eq!(card().await["hooks"][0]["silent"], "allOff");
        change("hooks/answerFolder", json!({"path":project,"run":null}), 5).await;
        assert_eq!(card().await["folder"]["answer"], "none");
        std::fs::create_dir_all(data.join("prompt-layers")).unwrap();
        std::fs::write(data.join("prompt-layers/from.md"), "---\nfamilies: claude\nplugins: guard\n---\n").unwrap();
        let root = data.join("plugins/guard");
        std::fs::create_dir_all(root.join("hooks")).unwrap();
        std::fs::write(root.join("hooks/hooks.json"), r#"{"toolBefore":[{"action":"deny"}]}"#).unwrap();
        std::fs::write(data.join("plugins/registry.json"), json!({"plugins":[{"id":"guard","root":root}]}).to_string()).unwrap();
        let all = value(&service, request("hooks/list", json!({}), None)).await.unwrap();
        assert_eq!(all["hooks"][0]["models"], true);
        assert!(all["folder"].is_null());
    }
}
