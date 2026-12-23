//! A catalog can have both usable entries and entries we cannot install. Parse them independently.
use super::*;
use std::collections::HashSet;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Market {
    pub id: String,
    pub source: String,
    pub local: bool,
    pub commit: Option<String>,
    pub description: Option<String>,
    pub auto_update: bool,
    pub update_error: Option<String>,
    pub plugins: Vec<Entry>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Entry {
    pub name: String,
    pub description: Option<String>,
    pub category: Option<String>,
    pub version: Option<String>,
    pub commit: Option<String>,
    pub revision: Option<String>,
    pub reason: Option<String>,
    pub spec: Value,
}

pub(super) struct Origin<'a> {
    pub url: Option<&'a str>,
    pub reference: Option<&'a str>,
    pub sha: Option<&'a str>,
    pub path: PathBuf,
}

pub(super) fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str().filter(|s| !s.trim().is_empty())
}
/// A repository of GitHub has one name here, however its address was typed, so that it is not added twice.
pub(super) fn one_name(source: String) -> String {
    let (address, reference) = source.split_once('#').map_or((source.as_str(), None), |(address, r)| (address, Some(r)));
    let Some((host, path)) = address.strip_prefix("https://").and_then(|rest| rest.split_once('/')) else { return source };
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    if !matches!(host.to_ascii_lowercase().as_str(), "github.com" | "www.github.com") || path.split('/').filter(|part| !part.is_empty()).count() != 2 {
        return source;
    }
    match reference {
        Some(r) => format!("{path}#{r}"),
        None => path.to_owned(),
    }
}
fn required<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    text(value, key).ok_or_else(|| PluginAdminError(format!("missing or invalid {key}")))
}

impl Entry {
    pub fn origin(&self) -> Result<Origin<'_>> {
        let source = &self.spec["source"];
        if self.spec.get("ref").is_some() || self.spec.get("sha").is_some() {
            return fail("ref and sha belong inside a Git source object");
        }
        if let Some(path) = source.as_str() {
            if path != "." && !path.starts_with("./") {
                return fail("a relative source must start with ./");
            }
            return Ok(Origin { url: None, reference: None, sha: None, path: relative(path)? });
        }
        let kind = required(source, "source")?;
        let url = match kind {
            "github" => {
                let repo = required(source, "repo")?;
                if repo.matches('/').count() != 1 || repo.contains(':') {
                    return fail("expected github owner/repo");
                }
                repo
            }
            "url" | "git-subdir" => required(source, "url")?,
            _ => return fail(format!("unsupported plugin source: {kind}")),
        };
        let field = |key: &str| source.get(key).map(|_| required(source, key)).transpose();
        let (reference, sha) = (field("ref")?, field("sha")?);
        git::validate(url, reference, sha).map_err(PluginAdminError)?;
        let path = if kind == "git-subdir" { relative(required(source, "path")?)? } else { PathBuf::new() };
        Ok(Origin { url: Some(url), reference, sha, path })
    }

    pub fn inspect(&mut self, tree: &Tree, commit: Option<String>) -> Result<(PathBuf, usize)> {
        let (path, hops) = tree.folder(&self.origin()?.path)?;
        let manifest = merged(tree.document(&path, MANIFEST, hops)?, &self.spec)?;
        self.version = text(&manifest, "version").map(str::to_owned);
        self.description = self.description.take().or_else(|| text(&manifest, "description").map(str::to_owned));
        // A sibling's files may change without changing the plugin's own tree ID.
        self.revision = if hops > 0 || tree.linked(&path) { commit.clone() } else { git::revision(&tree.root, &path).or_else(|| commit.clone()) };
        self.commit = commit;
        Ok((path, hops))
    }

    pub fn newer(&self, installed: &Value) -> bool {
        if let Some(version) = &self.version {
            return installed["version"] != *version;
        }
        self.revision.as_ref().is_some_and(|revision| installed.get("revision").unwrap_or(&installed["commit"]) != revision)
    }
}

pub(super) fn merged(manifest: Option<Value>, spec: &Value) -> Result<Value> {
    let mut result = manifest.clone().unwrap_or_else(|| spec.clone());
    if !result.is_object() {
        return fail("plugin manifest must be an object");
    }
    identifier(required(&result, "name")?)?;
    if spec.get("hooks").is_some_and(|hooks| !hooks.is_object()) {
        return fail("marketplace hooks must be an inline object");
    }
    if manifest.is_none() {
        if let Some(map) = result.as_object_mut() {
            for key in ["source", "strict", "category"] {
                map.shift_remove(key);
            }
        }
    } else {
        for key in ["commands", "agents", "skills", "hooks", "outputStyles", "themes"] {
            if let Some(extra) = spec.get(key) {
                if spec["strict"] == false {
                    return fail("conflicting manifests with strict: false");
                }
                if key == "hooks" {
                    let Some(events) = extra.as_object() else { return fail("marketplace hooks must be an inline object") };
                    if result[key].is_null() {
                        result[key] = json!({})
                    }
                    if let Some(map) = result[key].as_object_mut() {
                        map.extend(events.clone())
                    } else {
                        return fail("cannot merge marketplace hooks with a manifest path");
                    }
                } else {
                    let mut paths = Vec::new();
                    for item in [result.get(key), Some(extra)].into_iter().flatten() {
                        if let Some(values) = item.as_array() { paths.extend(values.clone()) } else { paths.push(item.clone()) }
                    }
                    result[key] = Value::Array(paths);
                }
            }
        }
        if result.get("version").is_none() && spec.get("version").is_some() {
            result["version"] = spec["version"].clone();
        }
    }
    if result.get("version").is_some_and(|v| !v.is_string()) {
        return fail("plugin version must be a string");
    }
    for key in ["skills", "commands", "agents", "hooks", "mcpServers", "lspServers", "outputStyles"] {
        if let Some(value) = result.get(key) {
            for item in value.as_array().map(Vec::as_slice).unwrap_or(std::slice::from_ref(value)) {
                if let Some(path) = item.as_str() {
                    relative(path)?;
                }
            }
        }
    }
    Ok(result)
}

pub(super) fn parse(root: &Path, source: String, local: bool, commit: Option<String>) -> Result<Market> {
    let doc = document(root, MARKET)?.ok_or_else(|| PluginAdminError(format!("missing {MARKET}")))?;
    let id = required(&doc, "name")?;
    identifier(id)?;
    required(&doc["owner"], "name").map_err(|_| PluginAdminError("marketplace needs owner.name".into()))?;
    let plugins = doc["plugins"].as_array().ok_or_else(|| PluginAdminError("marketplace needs a plugins array".into()))?;
    let tree = Tree::open(root, local)?;
    let mut seen = HashSet::new();
    let plugins = plugins
        .iter()
        .map(|spec| {
            let field = |key| text(spec, key).map(str::to_owned);
            let mut entry = Entry {
                name: field("name").unwrap_or_default(),
                description: field("description"),
                category: field("category"),
                version: field("version"),
                spec: spec.clone(),
                ..Entry::default()
            };
            let mut validate = || -> Result<()> {
                identifier(&entry.name)?;
                if !seen.insert(entry.name.clone()) {
                    return fail("duplicate plugin name");
                }
                if spec.get("strict").is_some_and(|v| !v.is_boolean()) {
                    return fail("strict must be a boolean");
                }
                if let Some(name) = spec["source"].as_str().filter(|s| !s.contains('/') && *s != ".")
                    && let Some(base) = text(&doc["metadata"], "pluginRoot")
                {
                    component(name)?;
                    entry.spec["source"] = json!(format!("{}/{name}", base.trim_end_matches('/')));
                }
                if entry.origin()?.url.is_none() {
                    entry.inspect(&tree, commit.clone())?;
                }
                Ok(())
            };
            entry.reason = validate().err().map(|e| e.0);
            entry
        })
        .collect();
    Ok(Market {
        id: id.into(),
        source,
        local,
        commit,
        description: text(&doc, "description").or_else(|| text(&doc["metadata"], "description")).map(str::to_owned),
        plugins,
        ..Market::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_of_github_has_one_name() {
        for (typed, name) in [
            ("owner/repo", "owner/repo"),
            ("https://github.com/owner/repo", "owner/repo"),
            ("https://GitHub.com/owner/repo.git", "owner/repo"),
            ("https://github.com/owner/repo.git/#v1", "owner/repo#v1"),
            ("https://github.com/owner/repo/tree/main", "https://github.com/owner/repo/tree/main"),
            ("https://example.com/owner/repo.git", "https://example.com/owner/repo.git"),
            ("git@github.com:owner/repo.git", "git@github.com:owner/repo.git"),
            ("/home/me/market", "/home/me/market"),
        ] {
            assert_eq!(one_name(typed.into()), name, "{typed}");
        }
    }
}
