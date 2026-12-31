//! Prompt layer files and the frontmatter and matching rules they share with route rules.
use super::model_family::model_family;
use mixdog_js::{JsRegex, js_trim};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use unicode_normalization::UnicodeNormalization;

static FRONTMATTER: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"^---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)", ""));
static LINE_BREAK: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"\r?\n", ""));
pub static KEY_VALUE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"^([A-Za-z0-9_-]+):\s*(.*?)\s*$", ""));
pub static QUOTE_EDGES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r#"^['"]|['"]$"#, "g"));
/// `stripFrontmatter`.
pub fn strip_frontmatter(markdown: &str) -> String {
    let stripped = match FRONTMATTER.find(markdown) {
        Some(range) => &markdown[range.end..],
        None => markdown,
    };
    js_trim(stripped).to_owned()
}

pub fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut from = 0;
    for range in LINE_BREAK.find_iter(text) {
        lines.push(&text[from..range.start]);
        from = range.end;
    }
    lines.push(&text[from..]);
    lines
}

/// `parseRouteFrontmatter`: lower-cased keys to raw values.
pub fn parse_route_frontmatter(markdown: &str) -> Vec<(String, String)> {
    let Some(caps) = FRONTMATTER.captures(markdown) else { return Vec::new() };
    let block = caps.get(1).unwrap_or_default();
    split_lines(block)
        .into_iter()
        .filter_map(|line| {
            let kv = KEY_VALUE.captures(line)?;
            Some((kv.get(1)?.to_lowercase(), kv.get(2).unwrap_or_default().to_owned()))
        })
        .collect()
}

/// `routeList`.
fn route_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|item| {
            let item = js_trim(item);
            QUOTE_EDGES.replace_all_with(item, |_| String::new())
        })
        .filter(|s| !s.is_empty())
        .collect()
}

/// `routePatternMatches`: `*` is any run of characters, the rest is literal.
fn route_pattern_matches(pattern: &str, value: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if parts.len() == 1 {
        return pattern == value;
    }
    let Some(mut rest) = value.strip_prefix(first) else { return false };
    let Some(tail_free) = rest.len().checked_sub(last.len()).filter(|_| rest.ends_with(last)) else { return false };
    rest = &rest[..tail_free];
    for part in &parts[1..parts.len() - 1] {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

/// The raw value of a frontmatter key; the last of a repeated key.
fn frontmatter_field<'a>(meta: &'a [(String, String)], key: &str) -> Option<&'a str> {
    meta.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// Whether the route meets a `providers:` list (the lower-cased provider id) and a `models:` list (a pattern over the
/// model id or its last `/` segment); an empty list is met by any route.
fn route_matches(providers: &[String], models: &[String], provider: &str, model: &str) -> bool {
    let provider_id = js_trim(provider).to_lowercase();
    let model_id = js_trim(model).to_lowercase();
    let leaf = model_id.rsplit('/').next().unwrap_or_default();
    if !providers.is_empty() && !providers.iter().any(|p| p.to_lowercase() == provider_id) {
        return false;
    }
    models.is_empty() || models.iter().map(|p| p.to_lowercase()).any(|p| route_pattern_matches(&p, &model_id) || route_pattern_matches(&p, leaf))
}

pub fn route_rules_apply(meta: &[(String, String)], provider: &str, model: &str) -> bool {
    route_matches(
        &route_list(frontmatter_field(meta, "providers").unwrap_or_default()),
        &route_list(frontmatter_field(meta, "models").unwrap_or_default()),
        provider,
        model,
    )
}

/// Whether `markdown` opens a frontmatter block (`---` alone on its first line) that never closes. Such a layer is
/// skipped: read as plain text, its keys would not count and it would reach every model.
pub fn unclosed_frontmatter(markdown: &str) -> bool {
    opens_frontmatter(markdown) && FRONTMATTER.captures(markdown).is_none()
}

fn opens_frontmatter(markdown: &str) -> bool {
    markdown.lines().next().is_some_and(|line| line.trim_end() == "---")
}

/// The folder of a user's prompt layers (ADR 0011): `<data>/prompt-layers`, whose `.md` files `build_base_rules` adds
/// to BP1. Not `<data>/prompts`: schedules keep their prompt files there.
pub fn prompt_layer_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("prompt-layers")
}

/// Only text can be switched. A layer key is consulted only for a general layer.
pub fn switchable(key: &str) -> bool {
    match key.split_once('/') {
        Some(("shared" | "layer", id)) => {
            !id.trim().is_empty() && !id.contains(['/', '\\']) && !id.chars().any(char::is_control) && !id.contains(['\u{2028}', '\u{2029}'])
        }
        _ => matches!(key, "role/lead" | "role/agent" | "outputStyle/chosen"),
    }
}

/// A layer's keys. Among selectors, an absent key is unrestricted, a present empty list matches nothing.
#[derive(Debug, PartialEq, Eq)]
pub struct LayerKeys {
    pub enabled: bool,
    pub families: Option<Vec<String>>,
    pub models: Option<Vec<String>>,
    pub providers: Option<Vec<String>>,
    pub skill: Option<String>,
    pub plugins: Option<Vec<String>>,
    pub base_on: Vec<String>,
    pub base_off: Vec<String>,
}

impl Default for LayerKeys {
    fn default() -> Self {
        Self { enabled: true, families: None, models: None, providers: None, skill: None, plugins: None, base_on: vec![], base_off: vec![] }
    }
}

/// Keep the original terminators on lines the editor does not own.
fn header(markdown: &str) -> &str {
    let Some(block) = FRONTMATTER.captures(markdown).and_then(|caps| caps.get(0)) else { return "" };
    let Some((_, lines)) = block.split_once('\n') else { return "" };
    lines.rfind("\n---").map_or("", |end| &lines[..=end])
}

/// Read inline or block lists and keep the other lines, including comments inside a list.
/// A repeated key replaces its earlier value.
fn layer_lists(markdown: &str, switches_only: bool, mut keep: impl FnMut(&str)) -> LayerKeys {
    let mut keys = LayerKeys::default();
    let mut block = None;
    let (mut base_on, mut base_off) = (None, None);
    for raw in header(markdown).split_inclusive('\n') {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(kv) = KEY_VALUE.captures(line) {
            let value = kv.get(2).unwrap_or_default();
            block = None;
            let key = kv.get(1).unwrap_or_default().to_ascii_lowercase();
            if switches_only && !matches!(key.as_str(), "base-on" | "base-off") {
                keep(raw);
                continue;
            }
            let list = match key.as_str() {
                "families" => &mut keys.families,
                "models" => &mut keys.models,
                "providers" => &mut keys.providers,
                "plugins" => &mut keys.plugins,
                "base-on" => &mut base_on,
                "base-off" => &mut base_off,
                "skill" => {
                    let name = QUOTE_EDGES.replace_all_with(value, |_| String::new());
                    let name = js_trim(&name);
                    keys.skill = (!name.is_empty()).then(|| name.to_owned());
                    continue;
                }
                "enabled" => {
                    keys.enabled = value.eq_ignore_ascii_case("true");
                    if value.is_empty() {
                        block = Some(None);
                    }
                    continue;
                }
                _ => {
                    keep(raw);
                    continue;
                }
            };
            let inline = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')).unwrap_or(value);
            let items = list.insert(if matches!(key.as_str(), "base-on" | "base-off") {
                // A layer name may itself contain a comma or end in a quote.
                serde_json::from_str(value).unwrap_or_else(|_| route_list(inline))
            } else {
                route_list(inline)
            });
            if value.is_empty() {
                block = Some(Some(items));
            }
        } else {
            let item = js_trim(line);
            if let (Some(list), Some(rest)) = (&mut block, item.strip_prefix('-')) {
                if let Some(items) = list {
                    items.extend(route_list(rest));
                }
                continue;
            }
            if !item.is_empty() && !item.starts_with('#') {
                block = None;
            }
            keep(raw);
        }
    }
    if !keys.is_general() {
        let allowed = |items: Option<Vec<String>>| items.into_iter().flatten().filter(|key| switchable(key)).collect();
        keys.base_on = allowed(base_on);
        keys.base_off = allowed(base_off);
    }
    keys
}

impl LayerKeys {
    pub fn is_general(&self) -> bool {
        self.families.is_none() && self.models.is_none() && self.providers.is_none()
    }

    pub fn read(markdown: &str) -> Self {
        layer_lists(markdown, false, |_| {})
    }

    /// All selectors must match the same candidate.
    pub fn apply(&self, provider: &str, model: &str) -> bool {
        let keys = [&self.families, &self.models, &self.providers];
        if !self.enabled || keys.iter().any(|key| key.as_ref().is_some_and(Vec::is_empty)) {
            return false;
        }
        route_matches(self.providers.as_deref().unwrap_or_default(), self.models.as_deref().unwrap_or_default(), provider, model)
            && self.families.as_ref().is_none_or(|families| model_family(model).is_some_and(|family| families.iter().any(|f| f.eq_ignore_ascii_case(family))))
    }

    /// General layers precede family layers, then model layers.
    pub fn rank(&self) -> u8 {
        if self.models.is_some() {
            2
        } else if self.families.is_some() {
            1
        } else {
            0
        }
    }
}

/// Which plugins the layers of a folder tie to models (ADR 0046).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelPlugins(BTreeMap<String, Vec<Arc<LayerKeys>>>);

impl ModelPlugins {
    pub fn of<'a>(layers: impl IntoIterator<Item = &'a str>) -> Self {
        Self::from_keys(layers.into_iter().map(|markdown| Arc::new(LayerKeys::read(js_trim(markdown)))))
    }

    pub fn from_keys(layers: impl IntoIterator<Item = Arc<LayerKeys>>) -> Self {
        let mut plugins = Self::default();
        for keys in layers {
            for id in keys.plugins.iter().flatten() {
                plugins.0.entry(id.clone()).or_default().push(keys.clone());
            }
        }
        plugins
    }

    pub fn names(&self, plugin: &str) -> bool {
        self.0.contains_key(plugin)
    }

    /// A plugin belongs to the union of its layers. A switched-off layer matches no model.
    pub fn withheld(&self, provider: &str, model: &str) -> Vec<String> {
        self.0.iter().filter(|(_, layers)| !layers.iter().any(|keys| keys.apply(provider, model))).map(|(id, _)| id.clone()).collect()
    }
}

/// The editable part of a layer. Omit an unrestricted selector rather than saving an empty list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptLayerSpec {
    pub enabled: bool,
    pub families: Option<Vec<String>>,
    pub models: Option<Vec<String>>,
    pub providers: Option<Vec<String>>,
    pub skill: Option<String>,
    pub plugins: Option<Vec<String>>,
    pub base_on: Vec<String>,
    pub base_off: Vec<String>,
    pub body: String,
}

fn write_switches(lines: &mut String, name: &str, keys: &[String]) {
    if keys.is_empty() {
        return;
    }
    let list = if keys.iter().any(|key| key.contains([',', '\'', '"'])) {
        serde_json::to_string(keys).expect("string list")
    } else {
        format!("[{}]", keys.join(", "))
    };
    lines.push_str(&format!("{name}: {list}\n"));
}

/// Change only the two lists. In particular, never normalize a neighbour's body or selectors on a rename.
pub fn rename_reference(raw: &str, old: &str, new: &str) -> Option<String> {
    let markdown = js_trim(raw);
    let mut keys = LayerKeys::read(markdown);
    let old = format!("layer/{old}");
    let mut changed = false;
    for key in keys.base_on.iter_mut().chain(&mut keys.base_off) {
        if *key == old {
            *key = format!("layer/{new}");
            changed = true;
        }
    }
    if !changed {
        return None;
    }
    let mut lines = String::new();
    write_switches(&mut lines, "base-on", &keys.base_on);
    write_switches(&mut lines, "base-off", &keys.base_off);
    layer_lists(markdown, true, |line| lines.push_str(line));
    let start = raw.find(markdown)? + markdown.find('\n')? + 1;
    let mut result = raw.to_owned();
    result.replace_range(start..start + header(markdown).len(), &lines);
    Some(result)
}

/// Write normalized input, preserving comments and other keys from the previous document.
pub fn serialize(spec: &PromptLayerSpec, previous: Option<&str>) -> String {
    let mut lines = String::new();
    if !spec.enabled {
        lines.push_str("enabled: false\n");
    }
    for (name, list) in [("families", &spec.families), ("models", &spec.models), ("providers", &spec.providers)] {
        if let Some(items) = list {
            lines.push_str(&format!("{name}: [{}]\n", items.join(", ")));
        }
    }
    if let Some(skill) = &spec.skill {
        lines.push_str(&format!("skill: {skill}\n"));
    }
    if let Some(plugins) = &spec.plugins {
        lines.push_str(&format!("plugins: [{}]\n", plugins.join(", ")));
    }
    write_switches(&mut lines, "base-on", &spec.base_on);
    write_switches(&mut lines, "base-off", &spec.base_off);
    if let Some(raw) = previous {
        let previous = js_trim(raw);
        // A fence immediately after the opener leaves no metadata to inherit.
        if !header(previous).lines().next().is_some_and(|line| line.trim_end_matches([' ', '\t']) == "---") {
            layer_lists(previous, false, |line| lines.push_str(line));
        }
    }
    if lines.trim().is_empty() {
        if !opens_frontmatter(&spec.body) {
            return format!("{}\n", spec.body);
        }
        // The frontmatter reader needs a line between the two fences.
        if lines.is_empty() {
            lines.push('\n');
        }
    }
    format!("---\n{lines}---\n\n{}\n", spec.body)
}

/// The portable file stem of a layer, without its `.md` suffix.
pub fn layer_id(raw: &str) -> Option<String> {
    let id: String = raw.trim().nfc().collect();
    let base = id.split('.').next()?.to_ascii_uppercase();
    let reserved =
        matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL") || matches!(base.as_bytes(), [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']);
    if reserved
        || id.is_empty()
        || id.chars().count() > 80
        || id.starts_with('.')
        || id.ends_with('.')
        || raw.contains(char::is_control)
        || id.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
    {
        return None;
    }
    Some(id)
}

#[cfg(test)]
mod tests;
