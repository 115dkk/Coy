//! Hook identity and switches (ADR 0053). Both the list and dispatch see the declaration before platform selection.
use std::collections::{HashMap, HashSet};
use std::path::Path;

use mixdog_protocol::hooks::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{platforms, rules};
use crate::hooks::{HookConfigEntry, SourceType, path_key};

type StoredFolder = (Option<bool>, Option<HashSet<String>>);

#[derive(Default)]
pub(super) struct Controls {
    trusted: HashSet<String>,
    folders: HashMap<String, StoredFolder>,
    pub section: Value,
    pub stamp: String,
}

impl Controls {
    /// `settings` is the file that Coy writes; `by_hand` are those in which a person may have listed trusted projects.
    pub fn read(settings: &serde_json::Map<String, Value>, by_hand: [Option<&[u8]>; 2]) -> Self {
        let mut trusted = HashSet::new();
        for bytes in by_hand.into_iter().flatten() {
            crate::hooks::collect_trusted_projects_bytes(bytes, &mut trusted);
        }
        crate::hooks::collect_trusted_projects(settings, &mut trusted);
        let section = settings.get("hooks").cloned().unwrap_or_default();
        let stamp = digest(section.clone());
        let mut folders = HashMap::new();
        for (path, entry) in section["folders"].as_object().into_iter().flatten() {
            let known = entry["known"].as_array().map(|names| names.iter().filter_map(Value::as_str).map(str::to_owned).collect());
            folders.entry(path_key(Path::new(path))).or_insert((entry["run"].as_bool(), known));
        }
        Self { trusted, section, stamp, folders }
    }

    pub fn all_off(&self) -> bool {
        self.section["allOff"] == true
    }

    pub fn on(&self, name: &str) -> bool {
        !self.all_off() && self.section["off"][name] != true
    }

    pub fn folder(&self, project: &Path) -> FolderChoice<'_> {
        let key = path_key(project);
        let entry = self.folders.get(&key);
        let answer = match entry.and_then(|(run, _)| *run) {
            Some(true) => FolderAnswer::Yes,
            Some(false) => FolderAnswer::No,
            None if self.trusted.contains(&key) => FolderAnswer::Yes,
            None => FolderAnswer::None,
        };
        FolderChoice { key, answer, known: entry.and_then(|(_, known)| known.as_ref()) }
    }
}

pub(super) struct FolderChoice<'a> {
    pub key: String,
    pub answer: FolderAnswer,
    known: Option<&'a HashSet<String>>,
}

fn digest(mut canonical: Value) -> String {
    canonical.sort_all_objects();
    mixdog_js::hex_encode(&Sha256::digest(canonical.to_string().as_bytes()))
}

fn identity(raw: &Value, matcher: Option<&str>) -> Value {
    let action = match raw["type"].as_str().map(str::trim) {
        Some("command") => json!([raw["command"], raw["args"], raw["commandWindows"], raw["command_windows"]]),
        Some("http") => raw["url"].clone(),
        Some("mcp_tool") => json!([raw["server"], raw["tool"], raw["input"]]),
        Some("prompt") => json!([raw["prompt"], raw["model"], raw["continueOnBlock"]]),
        _ => Value::Null,
    };
    json!([matcher, raw["type"], raw["if"], raw["shell"], action, raw["platforms"]])
}

pub(super) fn name(entry: &HookConfigEntry, project: &str, event: &str, matcher: Option<&str>, raw: &Value, rule: bool) -> String {
    let source = match entry.source_type {
        SourceType::Data => "own".into(),
        SourceType::Env => "env".into(),
        SourceType::Project => format!("project:{project}"),
        SourceType::Plugin => format!("plugin:{}", entry.plugin_id.as_deref().unwrap_or_default()),
    };
    let hash = if rule {
        let mut rule = raw.clone();
        if let Some(fields) = rule.as_object_mut() {
            fields.shift_remove("enabled");
        }
        digest(rule)
    } else {
        digest(identity(raw, matcher))
    };
    format!("{source}/{event}/{}", &hash[..12])
}

/// Show the endpoint without user information, query values or fragments. Do not expand placeholders.
fn endpoint(url: &str) -> String {
    let base = url.split(['?', '#']).next().unwrap_or_default();
    let Some((scheme, rest)) = base.split_once("://") else {
        return String::new();
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = authority.rsplit('@').next().unwrap_or_default();
    format!("{scheme}://{host}{path}")
}

fn description(raw: &Value, rule: bool) -> (HookKind, String) {
    let text = |key: &str| raw[key].as_str().unwrap_or_default();
    if rule {
        let subject = rules::Subject { name: "", args: &Value::Null, cwd: "" };
        let action = rules::decision_from_rule(raw, &subject).action;
        return (HookKind::Rule, action.into());
    }
    match text("type").trim() {
        "command" => {
            let args = raw["args"].as_array().into_iter().flatten().filter_map(Value::as_str);
            (HookKind::Command, std::iter::once(text("command")).chain(args).collect::<Vec<_>>().join(" "))
        }
        "http" => (HookKind::Http, endpoint(text("url"))),
        "mcp_tool" => (HookKind::McpTool, format!("{} {}", text("server"), text("tool"))),
        "prompt" => (HookKind::Prompt, text("prompt").chars().take(200).collect()),
        other => (HookKind::Other, other.into()),
    }
}

/// Used only by inspection. The event path never builds display strings or reads switched-off plugins.
pub(super) struct Catalog<'a> {
    controls: &'a Controls,
    pub folder: FolderChoice<'a>,
    project: Option<&'a Path>,
    agents: &'a crate::agent_plugins::ExtensionAgents,
    pub rows: Vec<Hook>,
    seen: HashSet<String>,
    pub problems: Vec<HookProblem>,
}

impl<'a> Catalog<'a> {
    pub fn new(controls: &'a Controls, project: Option<&'a Path>, agents: &'a crate::agent_plugins::ExtensionAgents) -> Self {
        Self {
            controls,
            folder: controls.folder(project.unwrap_or_else(|| Path::new(""))),
            project,
            agents,
            rows: Vec::new(),
            seen: HashSet::new(),
            problems: Vec::new(),
        }
    }

    pub fn document(&mut self, entry: &HookConfigEntry, parsed: &Value, title: Option<&str>, plugin_off: bool) {
        let id = entry.plugin_id.as_deref();
        let kind = match entry.source_type {
            SourceType::Env => HookSourceKind::Env,
            SourceType::Data => HookSourceKind::Own,
            SourceType::Plugin => HookSourceKind::Plugin,
            SourceType::Project => HookSourceKind::Project,
        };
        let project = kind == HookSourceKind::Project;
        let source = HookSource {
            kind,
            id: id.map(str::to_owned),
            title: title.map(str::to_owned),
            path: if project { self.project.map(|p| p.display().to_string()) } else { None },
        };
        let mut add = |event: &str, matcher: Option<&str>, raw: &Value, rule: bool| {
            let name = name(entry, &self.folder.key, event, matcher, raw, rule);
            if !self.seen.insert(name.clone()) {
                return;
            }
            let (kind, runs) = description(raw, rule);
            if kind == HookKind::Other {
                self.problems.push(HookProblem { file: entry.path.display().to_string(), text: "This hook has an unsupported type.".into() });
            }
            let on = self.controls.section["off"][&name] != true;
            let silent = if !on {
                None
            } else if self.controls.all_off() {
                Some(HookSilent::AllOff)
            } else if project && self.folder.answer == FolderAnswer::None {
                Some(HookSilent::Folder)
            } else if project && self.folder.answer == FolderAnswer::No {
                Some(HookSilent::FolderNo)
            } else if plugin_off {
                Some(HookSilent::PluginOff)
            } else if !rule && platforms::here(raw).is_none() {
                Some(HookSilent::Platform)
            } else if rule && raw["enabled"] == false {
                Some(HookSilent::Disabled)
            } else {
                None
            };
            let is_new = project && self.folder.answer == FolderAnswer::Yes && self.folder.known.is_some_and(|known| !known.contains(&name));
            let agents = id.and_then(|id| self.agents.get(id)).and_then(|a| a.agents.clone());
            self.rows.push(Hook {
                name,
                source: source.clone(),
                event: event.to_owned(),
                matcher: matcher.unwrap_or_default().to_owned(),
                kind,
                runs: runs.replace(['\r', '\n'], " "),
                on,
                silent,
                agents,
                models: false,
                is_new,
            });
        };
        if crate::hooks::config_report(parsed).standard {
            for (event, groups) in parsed["hooks"].as_object().into_iter().flatten() {
                for group in groups.as_array().into_iter().flatten() {
                    for raw in crate::hooks::declarations(group) {
                        add(event, group["matcher"].as_str(), raw, false);
                    }
                }
            }
        }
        for rule in rules::normalize_rules(parsed) {
            let tools = ["tool", "name", "tools"].iter().find_map(|key| rule.get(key).filter(|v| !v.is_null()));
            let matcher = match tools {
                Some(Value::Array(tools)) => tools.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("|"),
                _ => tools.and_then(Value::as_str).unwrap_or("*").to_owned(),
            };
            add("PreToolUse", Some(&matcher), &rule, true);
        }
    }
}
