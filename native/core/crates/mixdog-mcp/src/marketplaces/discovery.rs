//! Read on explicit request only. Do not repair Claude Code's files or return its arbitrary config.
use super::*;

fn source(value: &Value) -> Option<String> {
    let spec = &value["source"];
    let address = match text(spec, "source")? {
        "github" => text(spec, "repo")?,
        "git" => text(spec, "url")?,
        "directory" => return text(spec, "path").map(str::to_owned),
        _ => return None,
    };
    git::validate(address, text(spec, "ref"), None).ok()?;
    Some(catalog::one_name(match text(spec, "ref") {
        Some(r) => format!("{address}#{r}"),
        None => address.into(),
    }))
}

pub(super) fn list(root: &Path) -> Result<Value> {
    let known = document(root, "known_marketplaces.json")?.unwrap_or_default();
    let installed = document(root, "installed_plugins.json")?.unwrap_or_default();
    let marketplaces = known.as_object().into_iter().flatten().map(|(name, row)| json!({"name":name,"source":source(row)})).collect::<Vec<_>>();
    let mut plugins = Vec::new();
    for (key, rows) in installed.get("plugins").unwrap_or(&installed).as_object().into_iter().flatten() {
        if !rows.is_object() && !rows.is_array() {
            continue;
        }
        let (plugin, market) = key.rsplit_once('@').unwrap_or((key, ""));
        for entry in rows.as_array().map(Vec::as_slice).unwrap_or(std::slice::from_ref(rows)) {
            let origin = source(&known[market]);
            plugins.push(json!({"name":plugin,"marketplace":market,"source":origin.as_deref().or_else(||text(entry,"installPath")),"scope":text(entry,"scope"),"version":text(entry,"version")}));
        }
    }
    Ok(json!({"marketplaces":marketplaces,"plugins":plugins}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_both_formats_without_creating_a_backup() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("known_marketplaces.json"), json!({"catalog":{"source":{"source":"github","repo":"owner/repo","ref":"dev"}}}).to_string())
            .unwrap();
        for value in [json!({"version":1,"plugins":{"p@catalog":{"version":"one"}}}), json!({"version":2,"plugins":{"p@catalog":[{"version":"one"}]}})] {
            std::fs::write(d.path().join("installed_plugins.json"), value.to_string()).unwrap();
            let result = list(d.path()).unwrap();
            assert_eq!(result["plugins"][0]["source"], "owner/repo#dev");
            assert_eq!(result["plugins"][0]["version"], "one");
            assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 2);
        }
        std::fs::write(
            d.path().join("known_marketplaces.json"),
            json!({"catalog":{"source":{"source":"git","url":"https://github.com/owner/repo.git"}}}).to_string(),
        )
        .unwrap();
        assert_eq!(list(d.path()).unwrap()["marketplaces"][0]["source"], "owner/repo");
    }
}
