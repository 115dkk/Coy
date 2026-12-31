//! File-backed components of a Claude plugin. Paths in its manifest replace the default scans.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use mixdog_rt::{InLane, MaintenanceIo};
use mixdog_statefile::{link_below, list_dir, metadata, symlink_metadata};
use mixdog_tools::orch::skill::ClaudeTemplate;
use serde_json::{Value, json};

use crate::plugins::{PluginFormat, manifest, read_registry, resolve_contained, skills_roots};
use crate::skills::{DESCRIPTION_MAX, Skill, SkillFault, SkillSource, UnreadableSkill, model_invocation_disabled, required_features, split_frontmatter};

type Lane = InLane<MaintenanceIo>;

pub(crate) fn data_id(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') { c } else { '-' }).collect()
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ClaudeSkill {
    pub root: PathBuf,
    pub template: ClaudeTemplate,
    pub hint: Option<String>,
    pub user_invocable: bool,
}

pub(crate) struct Plugin<'a> {
    root: &'a Path,
    id: &'a str,
    name: String,
    manifest: Value,
}

fn segment(name: &str) -> bool {
    !name.is_empty() && name.len() <= 256 && !name.starts_with(['-', '.']) && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub(crate) fn inside(lane: &Lane, root: &Path, path: &Path) -> bool {
    path.starts_with(root) && link_below(lane, root, path).is_none()
}

pub(crate) fn markdown(text: &str) -> (Value, &str) {
    let Ok((yaml, body)) = split_frontmatter(text) else { return (Value::Null, text) };
    let front = serde_yaml::from_str::<Value>(yaml).ok().filter(Value::is_object).unwrap_or_default();
    (front, body.trim_start_matches(['\r', '\n']))
}

fn description(front: &Value, body: &str) -> String {
    let fallback = || body.trim_start().lines().take_while(|s| !s.trim().is_empty()).take(DESCRIPTION_MAX).collect::<Vec<_>>().join(" ");
    front["description"].as_str().map(str::trim).filter(|d| !d.is_empty()).map(str::to_owned).unwrap_or_else(fallback).chars().take(DESCRIPTION_MAX).collect()
}

fn strings(value: &Value) -> impl Iterator<Item = &str> {
    value.as_array().map(Vec::as_slice).unwrap_or(std::slice::from_ref(value)).iter().filter_map(Value::as_str)
}

fn tools(value: &Value) -> Vec<String> {
    strings(value)
        .flat_map(|s| s.split(|c: char| c == ',' || c.is_whitespace()))
        .filter_map(|s| crate::hook_bus::claude::tool_name(s.split('(').next()?))
        .map(str::to_owned)
        .collect()
}

impl<'a> Plugin<'a> {
    pub(crate) fn at(lane: &Lane, root: &'a Path, id: &'a str) -> Option<Self> {
        let (format, manifest) = manifest(lane, root);
        if format != PluginFormat::Claude
            && !(format == PluginFormat::None && ["commands", "agents"].iter().any(|d| metadata(lane, &root.join(d)).is_ok_and(|m| m.is_dir())))
        {
            return None;
        }
        let name = manifest["name"].as_str().or_else(|| root.file_name()?.to_str()).filter(|n| segment(n))?.to_owned();
        Some(Self { root, id, name, manifest })
    }

    pub(crate) fn paths(&self, kind: &str) -> Vec<PathBuf> {
        let Some(values) = self.manifest.get(kind) else { return vec![self.root.join(kind)] };
        let sources = values.as_object().into_iter().flat_map(|map| map.values()).filter_map(|v| v["source"].as_str());
        strings(values).chain(sources).filter(|p| !p.split(['/', '\\']).any(|s| s == "..")).filter_map(|p| resolve_contained(self.root, p)).collect()
    }

    fn files(&self, lane: &Lane, kind: &str) -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        let mut files = HashSet::new();
        let roots = if kind == "skills" { skills_roots(lane, self.root) } else { self.paths(kind) };
        for root in roots {
            if !inside(lane, self.root, &root) {
                continue;
            }
            let mut queue = std::collections::VecDeque::from([root.clone()]);
            while let Some(path) = queue.pop_front() {
                let Ok(meta) = symlink_metadata(lane, &path) else { continue };
                if meta.is_dir() {
                    if kind == "agents" && self.manifest.get(kind).is_some() && path == root {
                        continue;
                    }
                    if visited.insert(path.clone())
                        && let Ok(mut names) = list_dir(lane, &path)
                    {
                        names.sort();
                        queue.extend(names.into_iter().filter(|n| !n.starts_with('.')).map(|n| path.join(n)));
                    }
                } else if meta.is_file() && path.extension().is_some_and(|x| x == "md") && files.insert(path.clone()) {
                    if kind == "skills" {
                        if path.file_name().is_some_and(|x| x == "SKILL.md")
                            && let Some(dir) = path.parent().and_then(Path::file_name)
                        {
                            out.push((dir.to_string_lossy().into_owned(), path));
                        }
                        continue;
                    }
                    let mut parts: Vec<_> =
                        path.strip_prefix(&root).unwrap().parent().into_iter().flat_map(Path::iter).map(|s| s.to_string_lossy().into_owned()).collect();
                    let alias = self.manifest[kind]
                        .as_object()
                        .and_then(|map| map.iter().find(|(_, v)| v["source"].as_str().and_then(|p| resolve_contained(self.root, p)).as_ref() == Some(&path)))
                        .map(|(k, _)| k.clone());
                    parts.push(alias.unwrap_or_else(|| path.file_stem().unwrap().to_string_lossy().into_owned()));
                    if parts.iter().all(|n| segment(n)) {
                        out.push((parts.join(":"), path));
                    }
                }
            }
        }
        out
    }

    pub(crate) fn counts(&self, lane: &Lane) -> (usize, usize) {
        (self.files(lane, "commands").len(), self.files(lane, "agents").len())
    }

    pub(crate) fn skills(&self, lane: &Lane, data: &Path, unreadable: &mut Vec<UnreadableSkill>) -> Vec<Skill> {
        let mut skills = Vec::new();
        let mut names = HashSet::new();
        for kind in ["skills", "commands"] {
            for (leaf, path) in self.files(lane, kind) {
                let command = kind == "commands";
                let fault = |why| UnreadableSkill::new(&path, SkillSource::Plugin, Some(self.id), why);
                let Some(text) = read(&path) else {
                    if !command {
                        unreadable.push(fault(SkillFault::CannotRead));
                    }
                    continue;
                };
                let (mut front, body) = markdown(text.trim());
                let name = if command {
                    if !names.insert(leaf.to_lowercase()) {
                        continue;
                    }
                    format!("{}:{leaf}", self.name)
                } else {
                    let name = front["name"].as_str().unwrap_or(&leaf).trim();
                    if !segment(name) {
                        unreadable.push(fault(SkillFault::NameInvalid));
                        continue;
                    }
                    names.insert(leaf.to_lowercase());
                    names.insert(name.to_lowercase());
                    name.to_owned()
                };
                let meta = &self.manifest["commands"][&leaf];
                if command && meta.is_object() {
                    for (key, alias) in [("description", "description"), ("argument-hint", "argumentHint"), ("allowed-tools", "allowedTools")] {
                        if let Some(value) = meta.get(alias) {
                            front[key] = value.clone();
                        }
                    }
                }
                let template = ClaudeTemplate {
                    root: self.root.to_string_lossy().replace('\\', "/"),
                    data: data.join("plugins/data").join(data_id(self.id)).to_string_lossy().replace('\\', "/"),
                    arguments: strings(&front["arguments"]).flat_map(str::split_whitespace).map(str::to_owned).collect(),
                };
                let claude = ClaudeSkill {
                    root: self.root.to_owned(),
                    template,
                    hint: front["argument-hint"].as_str().map(str::to_owned),
                    user_invocable: front["user-invocable"] != false && front["user-invocable"] != "false",
                };
                // A dependency asks to load a tool. It never grants permission to use it.
                let extra = tools(&front["allowed-tools"]);
                if !extra.is_empty() && front["dependencies"]["tools"].is_null() && (front["dependencies"].is_null() || front["dependencies"].is_object()) {
                    front["dependencies"]["tools"] = Value::Array(extra.iter().map(|name| json!({"type":"tool","value":name})).collect());
                }
                skills.push(Skill {
                    name,
                    description: description(&front, body),
                    when_to_use: front["when_to_use"].as_str().unwrap_or_default().to_owned(),
                    requires: required_features(&front),
                    tool_dependencies: crate::skill_deps::read_skill_tool_dependencies(lane, data, &path, &front),
                    user_only: model_invocation_disabled(&front),
                    source: SkillSource::Plugin,
                    plugin: Some(self.id.to_owned()),
                    file_path: path,
                    claude: Some(Box::new(claude)),
                });
            }
        }
        skills
    }
}

fn read(path: &Path) -> Option<String> {
    String::from_utf8(mixdog_statefile::read_content(path).ok()??).ok().filter(|s| !s.trim().is_empty())
}

#[derive(Debug, Clone)]
pub struct PluginAgent {
    pub plugin: String,
    pub id: String,
    pub description: String,
    pub body: String,
    pub model: Option<String>,
    pub allow: Option<Vec<String>>,
    pub deny: Vec<String>,
}

pub fn agents(lane: &Lane, data: &Path) -> Vec<PluginAgent> {
    let mut agents = Vec::new();
    let mut seen = HashSet::new();
    for entry in read_registry(lane, data).into_iter().filter(|e| e.enabled) {
        let Some(plugin) = Plugin::at(lane, &entry.root, &entry.id) else { continue };
        for (mut leaf, path) in plugin.files(lane, "agents") {
            let Some(text) = read(&path) else { continue };
            let (front, body) = markdown(text.trim());
            // A broken tool list must not turn a restricted worker into an unrestricted one.
            if body.is_empty() || (front.is_null() && text.trim().starts_with("---")) {
                continue;
            }
            if let Some(name) = front["name"].as_str().filter(|n| segment(n)) {
                leaf.replace_range(leaf.rfind(':').map_or(0, |i| i + 1).., name);
            }
            let id = format!("{}:{leaf}", plugin.name);
            if !seen.insert(id.clone()) {
                continue;
            }
            agents.push(PluginAgent {
                plugin: entry.id.clone(),
                id,
                description: description(&front, body),
                body: body
                    .replace("${CLAUDE_PLUGIN_ROOT}", &entry.root.to_string_lossy())
                    .replace("${CLAUDE_PLUGIN_DATA}", &data.join("plugins/data").join(data_id(&entry.id)).to_string_lossy()),
                model: front["model"].as_str().map(str::to_owned),
                allow: front.get("tools").map(tools),
                deny: tools(&front["disallowedTools"]),
            });
        }
    }
    agents
}
