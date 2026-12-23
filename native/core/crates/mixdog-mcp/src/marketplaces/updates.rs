//! Refresh records a candidate. Only an explicit update or an opted-in idle pass publishes it.
use super::*;

impl PluginAdmin {
    pub(crate) fn update_managed(&self, lane: &Lane, current: &Value) -> Result<Value> {
        self.transaction(lane, &|| true, |store| {
            if let Some(id) = text(current, "marketplace") {
                let i = store.index(id)?;
                if store.state.marketplaces[i].source != current["source"] {
                    return fail("the marketplace source has changed");
                }
                store.reload(i)?;
                store.install(id, &clean_field(current, "pluginName"), Some(current))
            } else {
                let source = normalize_source(lane, current.get("source").unwrap_or(&current["url"]))?;
                if source.local {
                    return fail("expected a Git repository");
                }
                let (root, _stage, commit) = store.acquire(&source)?;
                store.standalone(&source, &root, commit, Some(current))
            }
        })
    }

    pub(crate) fn automatic_updates(&self, lane: &Lane, now: i64, idle: &(dyn Fn() -> bool + Sync)) -> Result<bool> {
        if !self.markets().exists() && !self.registry_path().exists() {
            return Ok(false);
        }
        self.transaction(lane, idle, |store| {
            if store.state.last_round.is_some_and(|t| now >= t && now.saturating_sub(t) < 86_400_000) || !idle() {
                return Ok(false);
            }
            let entries = self.load_registry(lane)?;
            if !store.state.marketplaces.iter().any(|m| m.auto_update) && !entries.iter().any(|p| p["autoUpdate"] == true) {
                return Ok(false);
            }
            store.state.last_round = Some(now);
            store.state.last_check = Some(now);
            store.save()?;
            let mut changed = store.refresh(None, true)?;
            for entry in entries.iter().filter(|p| p["autoUpdate"] == true && p["marketplace"].is_null()) {
                if !idle() {
                    break;
                }
                let attempt = || -> Result<bool> {
                    let source = normalize_source(lane, entry.get("source").unwrap_or(&entry["url"]))?;
                    if source.local {
                        return fail("expected a Git repository");
                    }
                    let (root, _stage, commit) = store.acquire(&source)?;
                    // A manifest in the checkout may still be a link placeholder.
                    let tree = Tree::open(&root, false)?;
                    let mut version = None;
                    for name in crate::plugins::MANIFEST_FILES {
                        if let Some(doc) = tree.document(Path::new(""), name, 0)? {
                            version = text(&doc, "version").map(str::to_owned);
                            break;
                        }
                    }
                    let candidate = Entry { version, revision: commit.clone(), ..Entry::default() };
                    if !candidate.newer(entry) {
                        return Ok(false);
                    }
                    store.standalone(&source, &root, commit, Some(entry))?;
                    Ok(true)
                };
                match attempt() {
                    Ok(true) => changed = true,
                    Ok(false) => store.note(entry, false, None)?,
                    Err(e) => store.note(entry, false, Some(e.0))?,
                }
            }
            Ok(changed)
        })
    }
}

impl Store<'_> {
    pub(super) fn edit_plugin(&self, id: &str, auto: Option<bool>) -> Result<()> {
        self.admin.mutate_registry(self.lane, |rows| {
            let entry = rows.iter_mut().find(|p| p["id"] == id).ok_or_else(|| not_registered(id))?;
            if let Some(enabled) = auto {
                if !entry["marketplace"].is_null() || entry["managed"] == false || entry["sourceType"] == "local" {
                    return fail("only standalone Git plugins have their own update switch");
                }
                entry["autoUpdate"] = json!(enabled);
            } else {
                entry["added"] = json!([]);
            }
            Ok(())
        })
    }
    fn note(&self, installed: &Value, newer: bool, error: Option<String>) -> Result<()> {
        if installed["updateAvailable"].as_bool().unwrap_or(false) == newer && installed["updateError"] == json!(error) {
            return Ok(());
        }
        self.admin.mutate_registry(self.lane, |rows| {
            if let Some(row) = rows.iter_mut().find(|p| p["id"] == installed["id"]) {
                row["updateAvailable"] = json!(newer);
                row["updateError"] = json!(error);
            }
            Ok(())
        })
    }
    fn reload(&mut self, index: usize) -> Result<()> {
        let old = &self.state.marketplaces[index];
        let source = normalize_source(self.lane, &json!(old.source))?;
        if source.local != old.local {
            return fail("marketplace source type changed");
        }
        let (root, stage, commit) = self.acquire(&source)?;
        let market = catalog::parse(&root, source.display_source, source.local, commit)?;
        if old.id != market.id {
            return fail("marketplace name changed");
        }
        if !(self.idle)() {
            return fail("turn started; marketplace refresh deferred");
        }
        let saved = old.clone();
        if let Err(e) = self.record(market, stage) {
            self.state.marketplaces[index] = saved;
            return Err(e);
        }
        Ok(())
    }
    pub(super) fn refresh(&mut self, only: Option<&str>, automatic: bool) -> Result<bool> {
        let indices = if let Some(id) = only { vec![self.index(id)?] } else { (0..self.state.marketplaces.len()).collect() };
        let mut changed = false;
        for index in indices {
            if automatic && !self.state.marketplaces[index].auto_update {
                continue;
            }
            if !(self.idle)() {
                break;
            }
            let failure = self.reload(index).err().map(|e| e.0);
            self.state.marketplaces[index].update_error = failure.clone();
            let market = self.state.marketplaces[index].clone();
            self.save()?;
            for installed in self.admin.load_registry(self.lane)?.iter().filter(|p| p["marketplace"] == market.id && p["source"] == market.source) {
                if !(self.idle)() {
                    break;
                }
                let mut newer = false;
                let mut check = || -> Result<bool> {
                    if let Some(error) = failure.clone() {
                        return fail(error);
                    }
                    let pos = market
                        .plugins
                        .iter()
                        .position(|e| installed["pluginName"] == e.name)
                        .ok_or_else(|| PluginAdminError("plugin no longer listed".into()))?;
                    let mut entry = market.plugins[pos].clone();
                    if let Some(reason) = entry.reason {
                        return fail(reason);
                    }
                    // Compare and publish the very same tree, including for a moving remote branch.
                    let (root, _snapshot) = self.resolve(&market, &mut entry)?;
                    newer = entry.newer(installed);
                    self.state.marketplaces[index].plugins[pos] = entry.clone();
                    if automatic && newer {
                        self.install_resolved(index, pos, entry, &root, Some(installed))?;
                        return Ok(true);
                    }
                    Ok(false)
                };
                match check() {
                    Ok(true) => changed = true,
                    Ok(false) => self.note(installed, newer, None)?,
                    Err(e) => self.note(installed, newer, Some(e.0))?,
                }
            }
            self.save()?;
        }
        Ok(changed)
    }
}
