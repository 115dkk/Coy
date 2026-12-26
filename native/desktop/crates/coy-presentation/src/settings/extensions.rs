use serde_json::Value;
/// The last part of a path, by which people know a folder.
pub fn folder_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The projects that a skill or plugin is only for, by the names of their folders; empty when it is for all.
pub fn projects(row: &Value) -> Vec<String> {
    let of = |key: &str| row[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(|path| folder_name(path).to_owned());
    of("scope").chain(of("inheritedScope")).fold(Vec::new(), |mut names, name| {
        if !names.contains(&name) {
            names.push(name);
        }
        names
    })
}

/// A text field of the core's answer, trimmed.
pub fn text(row: &Value, key: &str) -> String {
    row[key].as_str().unwrap_or_default().trim().to_owned()
}
