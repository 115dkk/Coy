//! A marketplace owns a catalog, never a live plugin root. Refresh can replace its snapshot
//! without touching any installed code. A separate, non-waiting writer lock serializes acquisition
//! across processes; listing and normal registry reads do not take it.
use super::*;
use catalog::{Entry, Market, text};
use files::*;
use serde::{Deserialize, Serialize};

#[path = "marketplaces/catalog.rs"]
mod catalog;
#[path = "marketplaces/discovery.rs"]
mod discovery;
#[path = "marketplaces/files.rs"]
mod files;
#[path = "marketplaces/git.rs"]
mod git;
#[path = "marketplaces/install.rs"]
mod install;
#[path = "marketplaces/updates.rs"]
mod updates;

type Lane = InLane<MaintenanceIo>;

pub(super) fn checkout(source: &str, reference: Option<&str>, sha: Option<&str>, dest: &Path) -> std::result::Result<String, String> {
    git::checkout(source, reference, sha, dest)
}

pub(super) fn is_marketplace(root: &Path) -> Result<bool> {
    inside(root, Path::new(MARKET))?.try_exists().map_err(io)
}

pub(super) fn validate_plugin(root: &Path) -> Result<()> {
    for file in crate::plugins::MANIFEST_FILES {
        if let Some(value) = document(root, file)? {
            if !value.is_object() {
                return fail(format!("invalid plugin manifest: {file}"));
            }
            return Ok(());
        }
    }
    for file in ["SKILL.md", "hooks/hooks.json", ".mcp.json", ".coy/hooks.json"] {
        if inside(root, Path::new(file))?.is_file() {
            return Ok(());
        }
    }
    for dir in ["commands", "agents"] {
        if inside(root, Path::new(dir))?.is_dir() {
            return Ok(());
        }
    }
    let skills = inside(root, Path::new("skills"))?;
    if skills.is_dir() {
        for child in std::fs::read_dir(&skills).map_err(io)? {
            let child = child.map_err(io)?;
            if child.file_type().map_err(io)?.is_dir() && inside(&child.path(), Path::new("SKILL.md"))?.is_file() {
                return Ok(());
            }
        }
    }
    fail("not a plugin: no marketplace, plugin manifest, skills, hooks or MCP servers found")
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    marketplaces: Vec<Market>,
    /// The last time that all of them were looked at, by the person or by itself.
    #[serde(default)]
    last_check: Option<i64>,
    /// The last round that installs what it finds. Looking by hand must not put it off.
    #[serde(default)]
    last_round: Option<i64>,
}

struct Store<'a> {
    admin: &'a PluginAdmin,
    lane: &'a Lane,
    state: State,
    idle: &'a (dyn Fn() -> bool + Sync),
}

impl PluginAdmin {
    fn markets(&self) -> PathBuf {
        self.base_dir().join("marketplaces.json")
    }
    fn market_state(&self, lane: &Lane) -> Result<State> {
        let check = |v: &Value| serde_json::from_value::<State>(v.clone()).map(|_| ()).map_err(|e| Invalid::Damaged(e.to_string()));
        let (state, _) = mixdog_statefile::peek_recovered(lane, &self.markets(), Some(&check), &registry_opts()).map_err(io)?;
        state.map(serde_json::from_value).transpose().map(Option::unwrap_or_default).map_err(|e| PluginAdminError(e.to_string()))
    }
    fn transaction<T>(&self, lane: &Lane, idle: &(dyn Fn() -> bool + Sync), run: impl FnOnce(&mut Store<'_>) -> Result<T>) -> Result<T> {
        create_private_dir_all(lane, &self.base_dir()).map_err(io)?;
        let lock = LockOpts { timeout: Some(Duration::ZERO), stale: Some(MUTATION_LOCK_STALE), strict_owner: true };
        with_lock(lane, &self.base_dir().join("marketplace-writer"), &lock, || {
            let mut store = Store { admin: self, lane, state: self.market_state(lane)?, idle };
            run(&mut store)
        })
        .map_err(|e| PluginAdminError(e.to_string()))?
    }

    pub(crate) fn add_source(&self, lane: &Lane, input: &Value, only_market: bool) -> Result<Value> {
        let source = normalize_source(lane, input)?;
        if !only_market
            && let Some(root) = source.path.as_deref()
            && !is_marketplace(root)?
        {
            return Ok(json!({"plugin":self.add_local(lane,source,None)?}));
        }
        self.transaction(lane, &|| true, |store| store.add(source, only_market))
    }

    pub(crate) fn marketplace_call(&self, lane: &Lane, method: &str, params: &Value) -> Result<Value> {
        if method == "plugins/listClaudePlugins" {
            return discovery::list(&home_dir().join(".claude/plugins"));
        }
        if method == "plugins/addMarketplace" {
            return self.add_source(lane, &params["source"], true);
        }
        if method == "plugins/listMarketplaces" {
            return Store { admin: self, lane, state: self.market_state(lane)?, idle: &|| true }.list();
        }
        let market = text(params, "marketplace");
        let plugin = text(params, "plugin");
        self.transaction(lane, &|| true, |store| {
            match method {
                "plugins/refreshMarketplaces" => {
                    if !params["marketplace"].is_null() && market.is_none() {
                        return fail("marketplace cannot be empty");
                    }
                    store.refresh(market, false)?;
                    if market.is_none() {
                        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                        store.state.last_check = Some(since.as_millis() as i64);
                        store.save()?;
                    }
                }
                "plugins/installMarketplacePlugin" => {
                    let plugin = store.install(market.unwrap_or_default(), plugin.unwrap_or_default(), None)?;
                    return Ok(json!({"plugin":plugin}));
                }
                "plugins/removeMarketplace" => {
                    let id = market.unwrap_or_default();
                    let i = store.index(id)?;
                    let removed = store.state.marketplaces.remove(i);
                    store.save()?;
                    if !removed.local {
                        remove_tree(&store.root(&removed)).map_err(io)?;
                    }
                    return Ok(json!({"removed":id,"source":removed.source}));
                }
                "plugins/setAutoUpdate" => {
                    let enabled = params["enabled"].as_bool().ok_or_else(|| PluginAdminError("enabled is required".into()))?;
                    match (market, plugin) {
                        (Some(id), None) => {
                            let i = store.index(id)?;
                            store.state.marketplaces[i].auto_update = enabled;
                            store.save()?;
                        }
                        (None, Some(id)) => store.edit_plugin(id, Some(enabled))?,
                        _ => return fail("specify exactly one marketplace or standalone plugin"),
                    }
                }
                "plugins/acknowledgePluginUpdate" => store.edit_plugin(plugin.unwrap_or_default(), None)?,
                _ => return fail("unknown plugin method"),
            }
            store.list()
        })
    }
}

impl Store<'_> {
    fn save(&self) -> Result<()> {
        let opts = Opts { secret: true, backup: true, fsync_dir: true, lock: true, ..Opts::default() };
        mixdog_statefile::write_json(self.lane, &self.admin.markets(), &json!(self.state), &opts).map_err(|e| PluginAdminError(e.to_string()))?;
        Ok(())
    }
    fn index(&self, id: &str) -> Result<usize> {
        identifier(id)?;
        self.state.marketplaces.iter().position(|m| m.id == id).ok_or_else(|| PluginAdminError(format!("marketplace not registered: {id}")))
    }
    fn root(&self, market: &Market) -> PathBuf {
        if market.local { PathBuf::from(&market.source) } else { self.admin.base_dir().join("marketplaces").join(&market.id) }
    }
    fn list(&self) -> Result<Value> {
        let installed = self.admin.peek_registry(self.lane)?.0;
        let mut rows = Vec::new();
        for market in &self.state.marketplaces {
            let mut plugins = Vec::new();
            for entry in &market.plugins {
                let plugin = installed.iter().find(|p| p["marketplace"] == market.id && p["pluginName"] == entry.name && p["source"] == market.source);
                plugins.push(json!({
                    "name": entry.name, "description": entry.description, "category": entry.category,
                    "version": entry.version, "commit": entry.commit, "installed": plugin.is_some(),
                    "pluginId": plugin.map(|p| &p["id"]), "installable": entry.reason.is_none(), "reason": entry.reason,
                    "updateAvailable": plugin.is_some_and(|p| entry.newer(p)),
                }));
            }
            rows.push(json!({
                "id": market.id, "name": market.id, "description": market.description, "source": market.source,
                "commit": market.commit, "autoUpdate": market.auto_update, "updateError": market.update_error, "plugins": plugins,
            }));
        }
        Ok(json!({"marketplaces": rows, "lastCheck": self.state.last_check}))
    }

    fn acquire(&self, source: &Source) -> Result<(PathBuf, Option<Stage>, Option<String>)> {
        if let Some(root) = &source.path {
            let root = root.canonicalize().map_err(io)?;
            if self.admin.base_dir().canonicalize().map_err(io)?.starts_with(&root) {
                return fail("a local marketplace cannot contain Coy’s plugin data directory");
            }
            let head = git::revision(&root, Path::new(""));
            return Ok((root, None, head));
        }
        let stage = Stage::new(self.lane, &self.admin.base_dir().join("marketplaces"))?;
        let commit = self.admin.git.checkout(&source.display_source, None, None, &stage.0).map_err(PluginAdminError)?;
        Ok((stage.0.clone(), Some(stage), Some(commit)))
    }
    fn record(&mut self, mut market: Market, stage: Option<Stage>) -> Result<usize> {
        if self.state.marketplaces.iter().any(|m| m.source == market.source && m.id != market.id) {
            return fail("source already registered with another name");
        }
        let root = self.root(&market);
        if market.id.to_ascii_lowercase().ends_with(".backup") || market.id.starts_with('.') {
            return fail("reserved marketplace name");
        }
        let i = if let Some(i) = self.state.marketplaces.iter().position(|m| m.id.eq_ignore_ascii_case(&market.id)) {
            let current = &self.state.marketplaces[i];
            if current.source != market.source || current.id != market.id {
                return fail("marketplace name already registered from another source");
            }
            market.auto_update = current.auto_update;
            self.state.marketplaces[i] = market;
            i
        } else {
            self.state.marketplaces.push(market);
            self.state.marketplaces.len() - 1
        };
        if let Some(stage) = stage {
            publish(&root, &stage, || self.save())?
        } else {
            self.save()?
        }
        Ok(i)
    }
    fn add(&mut self, source: Source, only_market: bool) -> Result<Value> {
        let (root, stage, commit) = self.acquire(&source)?;
        if !only_market && !is_marketplace(&root)? {
            let plugin = self.standalone(&source, &root, commit, None)?;
            return Ok(json!({"plugin":plugin}));
        }
        let market = catalog::parse(&root, catalog::one_name(source.display_source), source.local, commit)?;
        let id = market.id.clone();
        let index = self.record(market, stage)?;
        let entries = &self.state.marketplaces[index].plugins;
        let (action, plugin) = if only_market {
            ("added", Value::Null)
        } else if entries.iter().all(|e| e.reason.is_some()) {
            ("noInstallablePlugins", Value::Null)
        } else if entries.len() > 1 {
            ("selectPlugin", Value::Null)
        } else {
            let name = entries[0].name.clone();
            ("installed", self.install(&id, &name, None)?)
        };
        let row = self.list()?["marketplaces"][index].clone();
        Ok(json!({"marketplace":row,"action":action,"plugin":plugin}))
    }
}
