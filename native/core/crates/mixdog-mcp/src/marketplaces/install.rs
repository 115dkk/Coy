//! Installation is a snapshot of one plugin, not a checkout of its containing repository.
use super::*;
use std::collections::BTreeSet;

fn capabilities(lane: &Lane, root: &Path) -> BTreeSet<String> {
    let mut names: BTreeSet<_> = crate::plugins::load_declarations(lane, root).servers.into_iter().map(|s| format!("mcp:{}", s.key)).collect();
    for file in crate::hooks::plugin_hook_files(root) {
        let Ok(bytes) = std::fs::read(&file) else { continue };
        let Ok(doc) = serde_json::from_slice::<Value>(&bytes) else { continue };
        let hooks = &doc["hooks"];
        for map in hooks.as_array().map(Vec::as_slice).unwrap_or(std::slice::from_ref(hooks)) {
            if let Some(events) = map.as_object() {
                for (event, groups) in events {
                    for group in groups.as_array().into_iter().flatten() {
                        for handler in group["hooks"].as_array().into_iter().flatten() {
                            let signature = Sha1::digest(json!([group["matcher"], handler]).to_string());
                            names.insert(format!("hook:{event}:{signature:x}"));
                        }
                    }
                }
            }
        }
    }
    names
}

impl Store<'_> {
    pub(super) fn standalone(&self, source: &Source, root: &Path, commit: Option<String>, current: Option<&Value>) -> Result<Value> {
        let id = current.and_then(|v| text(v, "id")).map(str::to_owned).unwrap_or_else(|| stable_id_for_source(&source.display_source));
        let entry = json!({"id":id,"source":source.display_source,"url":source.url,"sourceType":"git","commit":commit,"revision":commit,
            "ref":source.display_source.split_once('#').map(|p|p.1),"name":display_name_from_url(&source.display_source)});
        let folder = Folder { tree: Tree::open(root, false)?, path: PathBuf::new(), hops: 0 };
        self.stage(&folder, entry, None, current)
    }

    pub(super) fn resolve(&self, market: &Market, entry: &mut Entry) -> Result<(Folder, Option<Stage>)> {
        let origin = entry.origin()?;
        let (base, stage, commit) = if let Some(url) = origin.url {
            let stage = Stage::new(self.lane, &self.admin.base_dir().join("marketplaces"))?;
            let commit = self.admin.git.checkout(url, origin.reference, origin.sha, &stage.0).map_err(PluginAdminError)?;
            if origin.sha.is_some_and(|sha| sha != commit) {
                return fail("Git commit does not match the requested sha");
            }
            (stage.0.clone(), Some(stage), Some(commit))
        } else {
            (self.root(market), None, market.commit.clone())
        };
        let tree = Tree::open(&base, market.local && stage.is_none())?;
        let (path, hops) = entry.inspect(&tree, commit)?;
        Ok((Folder { tree, path, hops }, stage))
    }

    pub(super) fn install(&mut self, id: &str, name: &str, current: Option<&Value>) -> Result<Value> {
        let index = self.index(id)?;
        let market = &self.state.marketplaces[index];
        let item = market.plugins.iter().position(|e| e.name == name).ok_or_else(|| PluginAdminError(format!("plugin not listed: {name}@{id}")))?;
        let mut entry = market.plugins[item].clone();
        if let Some(reason) = entry.reason {
            return fail(reason);
        }
        let (root, _snapshot) = self.resolve(market, &mut entry)?;
        self.install_resolved(index, item, entry, &root, current)
    }

    pub(super) fn install_resolved(&mut self, index: usize, item: usize, entry: Entry, root: &Folder, current: Option<&Value>) -> Result<Value> {
        let market = &self.state.marketplaces[index];
        let id = &market.id;
        let name = &entry.name;
        let plugin_id =
            current.and_then(|p| text(p, "id")).map(str::to_owned).unwrap_or_else(|| stable_id_for_source(&format!("{}@{id}/{name}", market.source)));
        let source = &entry.spec["source"];
        let record = json!({"id":plugin_id,"marketplace":id,"pluginName":name,"name":name,"sourceType":"marketplace","source":market.source,
            "pluginSource":source,"ref":source.get("ref").cloned().or_else(||market.source.split_once('#').map(|p|json!(p.1))),
            "version":entry.version,"commit":entry.commit,"revision":entry.revision,"description":entry.description});
        self.state.marketplaces[index].plugins[item] = entry.clone();
        self.save()?;
        self.stage(root, record, Some(&entry.spec), current)
    }

    fn stage(&self, source: &Folder, mut record: Value, spec: Option<&Value>, current: Option<&Value>) -> Result<Value> {
        let id = clean_field(&record, "id");
        identifier(&id)?;
        let root = self.admin.install_root().join(&id);
        let staged = Stage::new(self.lane, &self.admin.install_root())?;
        CopyBudget::default().copy(source, &staged.0)?;
        if let Some(spec) = spec {
            let doc = document(&staged.0, MANIFEST)?;
            let merged = catalog::merged(doc.clone(), spec)?;
            if doc.as_ref() != Some(&merged) {
                write_manifest(&staged.0, &merged)?;
            }
        }
        validate_plugin(&staged.0)?;
        let (_, manifest) = manifest(self.lane, &staged.0);
        if let Some(name) = text(&manifest, "name") {
            record["name"] = json!(name);
        }
        if let Some(version) = text(&manifest, "version") {
            record["version"] = json!(version);
        }
        record["root"] = json!(root);
        record["managed"] = json!(true);
        record["updatedAt"] = json!(now_iso());
        record["installedAt"] = record["updatedAt"].clone();
        record["enabled"] = json!(true);
        record["updateAvailable"] = json!(false);
        self.admin.with_plugin_mutation(self.lane, &id, || {
            if !(self.idle)() {
                return fail("turn started; plugin update deferred");
            }
            let old = self.admin.load_registry(self.lane)?.into_iter().find(|p| p["id"] == id);
            if current.is_some() && old.is_none() {
                return Err(not_registered(&id));
            }
            if let Some(previous) = old {
                if previous["source"] != record["source"] || previous["marketplace"] != record["marketplace"] || previous["pluginName"] != record["pluginName"]
                {
                    return fail("plugin id is already in use");
                }
                let before = capabilities(self.lane, &root);
                let after = capabilities(self.lane, &staged.0);
                let added: Vec<_> = after
                    .difference(&before)
                    .map(|s| if s.starts_with("hook:") { s.rsplit_once(':').map_or(s.as_str(), |p| p.0) } else { s.as_str() })
                    .collect();
                record["added"] = json!(added);
            }
            if !(self.idle)() {
                return fail("turn started; plugin update deferred");
            }
            publish(&root, &staged, || {
                self.admin.mutate_registry(self.lane, |rows| {
                    if let Some(previous) = rows.iter_mut().find(|p| p["id"] == id) {
                        for field in ["installedAt", "enabled", "autoUpdate"] {
                            if let Some(value) = previous.get(field) {
                                record[field] = value.clone()
                            }
                        }
                        let mut added: BTreeSet<String> = BTreeSet::new();
                        for row in [&*previous, &record] {
                            added.extend(row["added"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned));
                        }
                        record["added"] = json!(added);
                        *previous = record.clone();
                    } else {
                        rows.push(record.clone());
                    }
                    Ok(self.admin.enrich_entry(self.lane, &record))
                })
            })
        })
    }
}
