use std::path::Path;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use mixdog_core_prompt::prompt::source_files::PromptFiles;
use mixdog_js::{JsRegex, js_trim};
use serde_json::{Map, Value};

use super::model_family::model_family;
use super::tool_pool::model_surface::workflow_disallows_agent_tool;
use super::tool_surface::unused_model_edit_tool_name;
use mixdog_core_config::config::hidden_agents::hidden_agents;
use mixdog_store::agent_mode::session_mode_of;

static FRONTMATTER: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"^---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)", ""));
static FRONTMATTER_STRIP: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"^---[ \t]*\r?\n[\s\S]*?\r?\n---[ \t]*(?:\r?\n|$)", ""));
static LINE_BREAK: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"\r?\n", ""));
static TOOL_MARKER: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"^[ \t]*<!--[ \t]*tools:[ \t]*([^>]*?)[ \t]*-->[ \t]*$", ""));
static FIRST_NON_SPACE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"\S", ""));
static TRAILING_BLANKS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"[ \t]+\n", "g"));
static BLANK_RUNS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"\n{3,}", "g"));
pub(super) static KEY_VALUE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"^([A-Za-z0-9_-]+):\s*(.*?)\s*$", ""));
pub(super) static QUOTE_EDGES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r#"^['"]|['"]$"#, "g"));
static LEAD_IDENTITY_LINE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"^- (You are Mixdog, a coding agent\.)\n", "m"));
static LEAD_PROGRESS_PASSAGE: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new_static(r" (Before\s+your\s+first\s+tool\s+call,[\s\S]*?narration\s+or\s+plan\s+repeats\.)", ""));
static LEAD_PROGRESS_MISSING_WARNED: AtomicBool = AtomicBool::new(false);
static LEAD_REPORT_PASSAGE: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new_static(r" (When\s+a\s+review\s+is\s+due,[\s\S]*?never\s+report\s+it\s+as\s+done\.)", ""));

const AGENT_MODE_PROGRESS: &str = "- Answer chat directly. Quick tool use (checking memory, a lookup,\n  leaving a reaction) needs no announcement. When starting longer work\n  (research, delegation, multi-step tasks), say in one line what you are\n  doing, stay quiet between tool calls, and share the result when it\n  finishes.";
const AGENT_MODE_REPORT: &str = "- Relay agent reports faithfully. Use a fresh, uninvolved reviewer for\n  the first review; send only concrete fixes back to that reviewer,\n  never rerun passing checks without new evidence, and check feature seams\n  before reporting done.";

/// `readOptional`: the trimmed file, `""` when it cannot be read.
pub(super) fn read_optional(files: &dyn PromptFiles, path: &Path) -> String {
    files.read(path).map(|bytes| js_trim(&String::from_utf8_lossy(&bytes)).to_owned()).unwrap_or_default()
}

/// The file names of `dir` that are valid UTF-8, in listing order; `None` when the directory is unreadable.
pub(super) fn file_names(files: &dyn PromptFiles, dir: &Path) -> Option<Vec<String>> {
    Some(files.entries(dir)?.into_iter().filter_map(|e| e.name.into_string().ok()).collect())
}

/// The `.md` file names of `dir`, sorted; `None` when the directory is unreadable.
fn markdown_names(files: &dyn PromptFiles, dir: &Path) -> Option<Vec<String>> {
    let mut names: Vec<String> = file_names(files, dir)?.into_iter().filter(|n| n.ends_with(".md")).collect();
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    Some(names)
}

/// `readMarkdownDirectory`.
fn read_markdown_directory(files: &dyn PromptFiles, dir: &Path) -> String {
    let Some(names) = markdown_names(files, dir) else { return String::new() };
    names.iter().map(|n| read_optional(files, &dir.join(n))).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// Reads, through `files`, the rule files [`build_base_rules`] asks for: the shipped shared and route rules, and the
/// prompt layers of `data_dir` when there is one.
pub fn read_base_rule_files(files: &dyn PromptFiles, plugin_root: &Path, data_dir: Option<&Path>) {
    let rules = plugin_root.join("rules");
    for dir in [rules.join("shared"), rules.join("routes")] {
        for name in markdown_names(files, &dir).unwrap_or_default() {
            files.read(&dir.join(name));
        }
    }
    if let Some(dir) = data_dir.map(prompt_layer_dir) {
        for name in layer_names(files, &dir) {
            files.read(&dir.join(name));
        }
    }
}

/// The prompt layer files of `dir`: its regular `.md` files, sorted as [`markdown_names`] sorts. A named pipe or other
/// special file is never opened (reading one could wait forever), nor is a link.
fn layer_names(files: &dyn PromptFiles, dir: &Path) -> Vec<String> {
    let entries = files.entries(dir).unwrap_or_default();
    let mut names: Vec<String> = entries
        .into_iter()
        .filter(|entry| entry.kind.as_ref().is_some_and(|kind| kind.file))
        .filter_map(|entry| entry.name.into_string().ok())
        .filter(|name| name.ends_with(".md"))
        .collect();
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    names
}

/// Whether `markdown` opens a frontmatter block (`---` alone on its first line) that never closes. Such a layer is
/// skipped: read as plain text, its keys would not count and it would reach every model.
fn unclosed_frontmatter(markdown: &str) -> bool {
    split_lines(markdown).first().is_some_and(|line| line.trim_end() == "---") && FRONTMATTER.captures(markdown).is_none()
}

/// The folder of a user's prompt layers (ADR 0011): `<data>/prompt-layers`, whose `.md` files [`build_base_rules`] adds
/// to BP1. Not `<data>/prompts`: schedules keep their prompt files there.
pub fn prompt_layer_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("prompt-layers")
}

/// The file [`build_lead_role_content`] reads.
pub fn lead_role_file(plugin_root: &Path) -> PathBuf {
    plugin_root.join("rules").join("lead").join("LEAD.md")
}

/// The file [`build_agent_mode_content`] reads for `part`; an unknown name reads as `conduct`.
pub fn agent_mode_file(plugin_root: &Path, part: &str) -> PathBuf {
    plugin_root.join("rules").join("agent-mode").join(if part == "mixy" { "MIXY.md" } else { "AGENT_MODE.md" })
}

/// The file [`build_agent_role_content`] reads.
pub fn agent_role_file(plugin_root: &Path) -> PathBuf {
    plugin_root.join("rules").join("agent").join("AGENT.md")
}

/// `stripFrontmatter`.
pub(super) fn strip_frontmatter(markdown: &str) -> String {
    let stripped = match FRONTMATTER_STRIP.find(markdown) {
        Some(range) => &markdown[range.end..],
        None => markdown,
    };
    js_trim(stripped).to_owned()
}

pub(super) fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut from = 0;
    for range in LINE_BREAK.find_iter(text) {
        lines.push(&text[from..range.start]);
        from = range.end;
    }
    lines.push(&text[from..]);
    lines
}

/// `markerTools`: the tools a `<!-- tools: … -->` line names, `None` for any other line.
fn marker_tools(line: &str) -> Option<Vec<String>> {
    let caps = TOOL_MARKER.captures(line)?;
    Some(caps.get(1).unwrap_or_default().split(',').map(|n| js_trim(n).to_lowercase()).filter(|n| !n.is_empty()).collect())
}

/// `lines[start].search(/\S/)`.
fn indent_of(line: &str) -> Option<usize> {
    FIRST_NON_SPACE.find(line).map(|r| r.start)
}

fn marked_block_end(lines: &[&str], start: usize) -> usize {
    let indent = indent_of(lines[start]);
    let mut end = start + 1;
    while end < lines.len() {
        let line = lines[end];
        if js_trim(line).is_empty() || marker_tools(line).is_some() {
            break;
        }
        // `search` answers -1 for a blank line, which the check above already ended on.
        if indent_of(line) <= indent {
            break;
        }
        end += 1;
    }
    end
}

/// `String(name || '').toLowerCase()` over a JSON element.
fn lowered(value: &Value) -> String {
    match value {
        Value::Null | Value::Bool(false) => String::new(),
        Value::String(s) => s.to_lowercase(),
        Value::Number(n) if n.as_f64() == Some(0.0) => String::new(),
        other => mixdog_js::value_to_string(other).to_lowercase(),
    }
}

fn key_set(names: &[String]) -> std::collections::HashSet<String> {
    names.iter().map(|n| n.to_lowercase()).filter(|n| !n.is_empty()).collect()
}

/// `omitToolRoutes`: drops the marked blocks none of whose tools the session may call.
pub fn omit_tool_routes(text: &str, omit_tools: &[String], allow_tools: Option<&[String]>, owner_is_agent: bool) -> String {
    let deny = key_set(omit_tools);
    let allow = allow_tools.map(key_set);
    let permitted = |name: &str| if name == "lead" { !owner_is_agent } else { !deny.contains(name) && allow.as_ref().is_none_or(|a| a.contains(name)) };
    let lines = split_lines(text);
    let mut kept: Vec<&str> = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let Some(tools) = marker_tools(lines[index]) else {
            kept.push(lines[index]);
            index += 1;
            continue;
        };
        index += 1;
        if index >= lines.len() {
            break;
        }
        let end = marked_block_end(&lines, index);
        if tools.is_empty() || tools.iter().any(|t| permitted(t)) {
            kept.extend_from_slice(&lines[index..end]);
        }
        index = end;
    }
    let joined = kept.join("\n");
    let joined = TRAILING_BLANKS.replace_all_with(&joined, |_| "\n".to_owned());
    let joined = BLANK_RUNS.replace_all_with(&joined, |_| "\n\n".to_owned());
    js_trim(&joined).to_owned()
}

/// `buildSharedToolContent`.
pub fn build_shared_tool_content(
    files: &dyn PromptFiles,
    plugin_root: &Path,
    omit_tools: &[String],
    allow_tools: Option<&[String]>,
    owner_is_agent: bool,
) -> String {
    omit_tool_routes(&read_markdown_directory(files, &plugin_root.join("rules").join("shared")), omit_tools, allow_tools, owner_is_agent)
}

/// `parseRouteFrontmatter`: lower-cased keys to raw values.
fn parse_route_frontmatter(markdown: &str) -> Vec<(String, String)> {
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
fn route_list(value: Option<&str>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split(',')
        .map(|item| {
            let item = js_trim(item);
            QUOTE_EDGES.replace_all_with(item, |_| String::new()).to_lowercase()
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
    if !providers.is_empty() && !providers.contains(&provider_id) {
        return false;
    }
    models.is_empty() || models.iter().any(|p| route_pattern_matches(p, &model_id) || route_pattern_matches(p, leaf))
}

fn route_rules_apply(meta: &[(String, String)], provider: &str, model: &str) -> bool {
    route_matches(&route_list(frontmatter_field(meta, "providers")), &route_list(frontmatter_field(meta, "models")), provider, model)
}

/// `buildRouteRulesContent`: the `rules/routes/*.md` files bound to this provider and model.
pub fn build_route_rules_content(
    files: &dyn PromptFiles,
    plugin_root: &Path,
    provider: &str,
    model: &str,
    omit_tools: &[String],
    allow_tools: Option<&[String]>,
) -> String {
    let dir = plugin_root.join("rules").join("routes");
    let mut parts = Vec::new();
    for name in markdown_names(files, &dir).unwrap_or_default() {
        let raw = read_optional(files, &dir.join(&name));
        if raw.is_empty() || !route_rules_apply(&parse_route_frontmatter(&raw), provider, model) {
            continue;
        }
        let body = strip_frontmatter(&raw);
        if !body.is_empty() {
            parts.push(body);
        }
    }
    omit_tool_routes(&parts.join("\n"), omit_tools, allow_tools, false)
}

/// What a prompt layer's frontmatter asks of the route: `families:`, `models:` and `providers:`. `None` is a key the
/// layer does not give. A key given with no items matches no route, so a list the reader could not take (or wrote
/// empty) never widens a layer to every model.
#[derive(Debug, Default, PartialEq, Eq)]
struct LayerKeys {
    families: Option<Vec<String>>,
    models: Option<Vec<String>>,
    providers: Option<Vec<String>>,
}

/// Each key of a layer's frontmatter with its items, in order: the comma-separated items on the key's own line,
/// bracketed or not (`[claude, gpt]`), or, when that line holds nothing, the YAML block list on the lines after it
/// (`- claude`). Blank and `#` comment lines inside a block list are passed over; any other line ends it.
fn layer_lists(markdown: &str) -> Vec<(String, Vec<String>)> {
    let Some(caps) = FRONTMATTER.captures(markdown) else { return Vec::new() };
    let mut lists: Vec<(String, Vec<String>)> = Vec::new();
    let mut block_open = false;
    for line in split_lines(caps.get(1).unwrap_or_default()) {
        if let Some(kv) = KEY_VALUE.captures(line) {
            let value = kv.get(2).unwrap_or_default();
            block_open = value.is_empty();
            let inline = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')).unwrap_or(value);
            lists.push((kv.get(1).unwrap_or_default().to_lowercase(), route_list(Some(inline))));
        } else if block_open {
            let item = js_trim(line);
            match item.strip_prefix('-') {
                Some(rest) => {
                    if let Some((_, items)) = lists.last_mut() {
                        items.extend(route_list(Some(rest)));
                    }
                }
                None if item.is_empty() || item.starts_with('#') => {}
                None => block_open = false,
            }
        }
    }
    lists
}

impl LayerKeys {
    /// The keys `markdown`'s frontmatter gives; the last of a repeated key.
    fn read(markdown: &str) -> Self {
        let lists = layer_lists(markdown);
        let list = |key: &str| lists.iter().rev().find(|(k, _)| k == key).map(|(_, items)| items.clone());
        Self { families: list("families"), models: list("models"), providers: list("providers") }
    }

    /// Every key the layer gives is met: `families` by the model's family, `models` and `providers` as a route rule's.
    fn apply(&self, provider: &str, model: &str) -> bool {
        let keys = [&self.families, &self.models, &self.providers];
        if keys.iter().any(|key| key.as_ref().is_some_and(Vec::is_empty)) {
            return false;
        }
        let none = Vec::new();
        route_matches(self.providers.as_ref().unwrap_or(&none), self.models.as_ref().unwrap_or(&none), provider, model)
            && self.families.as_ref().is_none_or(|families| model_family(model).is_some_and(|family| families.iter().any(|f| f == family)))
    }

    /// Where the layer goes in BP1: the layers that give neither `families` nor `models`, then the family layers, then
    /// the model layers, so the more specific text comes last.
    fn rank(&self) -> u8 {
        if self.models.is_some() {
            2
        } else if self.families.is_some() {
            1
        } else {
            0
        }
    }
}

/// A prompt layer as BP1 carries it: its file name and its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedLayer {
    pub file: String,
    pub body: String,
}

/// The prompt layers of `data_dir` (ADR 0011) that apply to this provider and model, in BP1's order (see
/// [`LayerKeys::rank`]; file-name order within a rank), each body without its frontmatter and with the
/// `<!-- tools: … -->` blocks of tools the session may not call dropped, as route rules drop them. A layer whose body
/// is left empty is not listed.
pub fn applied_prompt_layers(
    files: &dyn PromptFiles,
    data_dir: &Path,
    provider: &str,
    model: &str,
    omit_tools: &[String],
    allow_tools: Option<&[String]>,
) -> Vec<AppliedLayer> {
    let dir = prompt_layer_dir(data_dir);
    let mut layers = Vec::new();
    for name in layer_names(files, &dir) {
        let raw = read_optional(files, &dir.join(&name));
        if raw.is_empty() || unclosed_frontmatter(&raw) {
            continue;
        }
        let keys = LayerKeys::read(&raw);
        if !keys.apply(provider, model) {
            continue;
        }
        let body = omit_tool_routes(&strip_frontmatter(&raw), omit_tools, allow_tools, false);
        if !body.is_empty() {
            layers.push((keys.rank(), AppliedLayer { file: name, body }));
        }
    }
    // Stable: file-name order stays within a rank.
    layers.sort_by_key(|(rank, _)| *rank);
    layers.into_iter().map(|(_, layer)| layer).collect()
}

/// `_buildBaseRules` (BP1): the shared tool policy, then this route's rules, then the prompt layers of `data_dir` that
/// apply to it ([`applied_prompt_layers`]); no layers without a data directory.
#[allow(clippy::too_many_arguments, reason = "the composition's inputs as its callers hold them")]
pub fn build_base_rules(
    files: &dyn PromptFiles,
    plugin_root: &Path,
    data_dir: Option<&Path>,
    provider: &str,
    model: &str,
    omit_tools: &[String],
    allow_tools: Option<&[String]>,
    owner_is_agent: bool,
) -> String {
    let layers = data_dir.map(|data| applied_prompt_layers(files, data, provider, model, omit_tools, allow_tools)).unwrap_or_default();
    [
        build_shared_tool_content(files, plugin_root, omit_tools, allow_tools, owner_is_agent),
        build_route_rules_content(files, plugin_root, provider, model, omit_tools, allow_tools),
    ]
    .into_iter()
    .chain(layers.into_iter().map(|layer| layer.body))
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(BASE_RULES_SEPARATOR)
}

/// What [`build_base_rules`] puts between its parts.
const BASE_RULES_SEPARATOR: &str = "\n\n---\n\n";

/// `buildLeadRoleContent`'s `part`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LeadPart {
    Common,
    Identity,
    Coding,
    Agent,
}

/// `buildLeadRoleContent`: LEAD.md split for BP3 prefix sharing.
pub fn build_lead_role_content(files: &dyn PromptFiles, plugin_root: &Path, include_lead_brief: bool, part: LeadPart) -> String {
    let raw = read_optional(files, &lead_role_file(plugin_root));
    if raw.is_empty() {
        return String::new();
    }
    let omit: Vec<String> = if include_lead_brief { Vec::new() } else { vec!["agent".to_owned()] };
    let lead = omit_tool_routes(&raw, &omit, None, false);
    if part == LeadPart::Identity {
        return LEAD_IDENTITY_LINE.captures(&lead).and_then(|c| c.get(1)).unwrap_or_default().to_owned();
    }
    let progress = LEAD_PROGRESS_PASSAGE.captures(&lead);
    if progress.is_none() && !LEAD_PROGRESS_MISSING_WARNED.swap(true, Ordering::Relaxed) {
        mixdog_rt::node_stderr!(
            "[rules] {} did not match LEAD_PROGRESS_PASSAGE; keeping Common intact and injecting AGENT_MODE_PROGRESS for bot sessions",
            lead_role_file(plugin_root).display()
        );
    }
    let report = LEAD_REPORT_PASSAGE.captures(&lead);
    if matches!(part, LeadPart::Coding | LeadPart::Agent) {
        let agent_mode = part == LeadPart::Agent;
        let bullets: Vec<String> = [
            if agent_mode { Some(AGENT_MODE_PROGRESS.to_owned()) } else { progress.as_ref().map(|p| format!("- {}", p.get(1).unwrap_or_default())) },
            report.as_ref().map(|r| if agent_mode { AGENT_MODE_REPORT.to_owned() } else { format!("- {}", r.get(1).unwrap_or_default()) }),
        ]
        .into_iter()
        .flatten()
        .collect();
        return if bullets.is_empty() { String::new() } else { format!("# Progress and Reports\n\n{}", bullets.join("\n")) };
    }
    // `String.replace` with a string pattern-free regex: the first match of each, in turn.
    let mut out = lead;
    for re in [&*LEAD_IDENTITY_LINE, &*LEAD_PROGRESS_PASSAGE, &*LEAD_REPORT_PASSAGE] {
        if let Some(range) = re.find(&out) {
            out.replace_range(range, "");
        }
    }
    out
}

/// `buildAgentModeContent`'s `part`; an unknown name reads as `conduct`.
pub fn build_agent_mode_content(
    files: &dyn PromptFiles,
    plugin_root: &Path,
    part: &str,
    omit_tools: &[String],
    allow_tools: Option<&[String]>,
    owner_is_agent: bool,
) -> String {
    let heading = if part == "mixy" { "# Your Role\n\n" } else { "" };
    let raw = read_optional(files, &agent_mode_file(plugin_root, part));
    let body = omit_tool_routes(&raw, omit_tools, allow_tools, owner_is_agent);
    if body.is_empty() { String::new() } else { format!("{heading}{body}") }
}

/// `buildAgentRoleContent`.
pub fn build_agent_role_content(files: &dyn PromptFiles, plugin_root: &Path) -> String {
    read_optional(files, &agent_role_file(plugin_root))
}

/// What `_refreshSessionRuleVariantsForModel` reads from the runtime around the session.
pub trait RulesPolicy: Send + Sync {
    /// `getHiddenAgent(agent)`.
    fn hidden_agent(&self, agent: Option<&str>) -> bool;
    /// `delegationDisabled(session, ownerIsAgent)`.
    fn delegation_disabled(&self, session: &Value, owner_is_agent: bool) -> bool;
}

/// The runtime's [RulesPolicy]: the hidden-agent table (getHiddenAgent) and the workflow the session holds now.
pub struct ConfigRulesPolicy;

impl RulesPolicy for ConfigRulesPolicy {
    fn hidden_agent(&self, agent: Option<&str>) -> bool {
        agent.is_some_and(|agent| hidden_agents().contains(agent))
    }

    /// `!ownerIsAgent && workflowDisallowsAgentTool(source?.workflow, { agentMode: Boolean(source) && isAgentModeSession(source) })`
    /// (`session-tool-surface.mjs:23-28`); a session with no workflow object allows the tool, as `workflowDisallowsAgentTool(undefined)` does.
    fn delegation_disabled(&self, session: &Value, owner_is_agent: bool) -> bool {
        let agent_mode = session.as_object().is_some_and(|header| session_mode_of(header) == "agent");
        !owner_is_agent && session.get("workflow").is_some_and(|workflow| workflow_disallows_agent_tool(workflow, agent_mode))
    }
}

use mixdog_js::truthy_opt as truthy_text;

fn is_agent_owner(session: &Value) -> bool {
    session.as_object().is_some_and(mixdog_store::agent_mode::is_agent_owner)
}

/// What a thread's rules (BP1) leave out: the tools it is denied and, in a readonly thread, `worktree`, which `load_tool`
/// refuses there (a destructive tool), so its rule never names an operation the thread cannot reach. The composition
/// and the switch refresh ([`refresh_rule_variants`]) both leave out these.
pub(super) fn rule_omissions(header: &Map<String, Value>, denied: &[String]) -> Vec<String> {
    let mut omit = denied.to_vec();
    if super::surface_host::thread_mode(header) == "readonly" && !omit.iter().any(|name| name == mixdog_tools::git::WORKTREE_TOOL) {
        omit.push(mixdog_tools::git::WORKTREE_TOOL.to_owned());
    }
    omit
}

/// `_refreshSessionRuleVariantsForModel`: the BP1 block is the system message that holds the previous route's shipped
/// rules (rebuilt from the same inputs), alone or followed by prompt layers, whatever those layers say now: a layer
/// edited since the prompt was composed does not hide the block. It is replaced by the new route's variant, its route
/// rules and the prompt layers of `data_dir` included; a custom prompt without that block, and a same-variant switch,
/// are left alone. Whether a message was replaced.
pub fn refresh_rule_variants(
    session: &mut Value,
    files: &dyn PromptFiles,
    plugin_root: &Path,
    data_dir: Option<&Path>,
    previous_model: &str,
    previous_provider: Option<&str>,
    policy: &dyn RulesPolicy,
) -> bool {
    let owner_is_agent = is_agent_owner(session);
    let agent = session.get("agent").and_then(Value::as_str).filter(|a| !a.is_empty()).map(str::to_owned);
    let mut deny: Vec<String> = session.get("disallowedTools").and_then(Value::as_array).map_or_else(Vec::new, |d| d.iter().map(lowered).collect());
    if policy.hidden_agent(agent.as_deref()) {
        deny.push("Skill".to_owned());
    }
    if policy.delegation_disabled(session, owner_is_agent) {
        deny.push("agent".to_owned());
    }
    if let Some(header) = session.as_object() {
        deny = rule_omissions(header, &deny);
    }
    let allow: Option<Vec<String>> = session
        .get("schemaAllowedTools")
        .and_then(Value::as_array)
        .filter(|_| !(owner_is_agent && !policy.hidden_agent(agent.as_deref())))
        .map(|a| a.iter().map(lowered).collect());
    let text = |key: &str| session.get(key).filter(|v| truthy_text(Some(v))).map(mixdog_js::value_to_string).unwrap_or_default();
    let (provider, model) = (text("provider"), text("model"));
    let previous_provider = previous_provider.map_or_else(|| provider.clone(), str::to_owned);
    let omit = |model: &str| -> Vec<String> { deny.iter().cloned().chain(std::iter::once(unused_model_edit_tool_name(model).to_owned())).collect() };
    let previous_shipped =
        build_base_rules(files, plugin_root, None, &previous_provider, previous_model, &omit(previous_model), allow.as_deref(), owner_is_agent);
    let previous = build_base_rules(files, plugin_root, data_dir, &previous_provider, previous_model, &omit(previous_model), allow.as_deref(), owner_is_agent);
    let next = build_base_rules(files, plugin_root, data_dir, &provider, &model, &omit(&model), allow.as_deref(), owner_is_agent);
    if previous_shipped.is_empty() || previous == next {
        return false;
    }
    // The previous route's block: its shipped rules, then any prompt layers, as they were when it was composed.
    let composed_for_previous = |content: &str| {
        content == previous || content.strip_prefix(previous_shipped.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with(BASE_RULES_SEPARATOR))
    };
    let Some(messages) = session.get_mut("messages").and_then(Value::as_array_mut) else { return false };
    let Some(message) = messages.iter_mut().find(|m| {
        m.get("role").and_then(Value::as_str) == Some("system")
            && !truthy_text(m.get("cacheTier"))
            && m.get("content").and_then(Value::as_str).is_some_and(composed_for_previous)
    }) else {
        return false;
    };
    message["content"] = Value::String(next);
    true
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "test setup builds fixture trees")]
mod tests {
    use mixdog_core_prompt::prompt::source_files::LiveFiles;
    use serde_json::json;

    use super::*;
    /// `delegationDisabled`: a lead whose workflow names no agent has no `agent` tool; an agent-owned session is never asked, and a session with no workflow keeps it.
    #[test]
    fn delegation_is_disabled_by_the_workflow_the_session_holds() {
        let none = json!({ "workflow": { "agentsConfigured": true, "agents": [] } });
        assert!(ConfigRulesPolicy.delegation_disabled(&none, false));
        assert!(!ConfigRulesPolicy.delegation_disabled(&none, true));
        assert!(!ConfigRulesPolicy.delegation_disabled(&json!({ "workflow": { "agentsConfigured": true, "agents": ["a"] } }), false));
        assert!(!ConfigRulesPolicy.delegation_disabled(&json!({}), false));
        // Agent mode with a workflow that delegates to no one.
        let solo = json!({ "sessionMode": "agent", "workflow": { "delegatesAgents": false } });
        assert!(ConfigRulesPolicy.delegation_disabled(&solo, false));
        assert!(!ConfigRulesPolicy.delegation_disabled(&json!({ "sessionMode": "coding", "workflow": { "delegatesAgents": false } }), false));
    }

    #[test]
    fn a_hidden_agent_is_one_the_table_lists() {
        let listed = hidden_agents().into_iter().next().expect("the table lists hidden agents");
        assert!(ConfigRulesPolicy.hidden_agent(Some(&listed)));
        assert!(!ConfigRulesPolicy.hidden_agent(Some("no-such-agent")));
        assert!(!ConfigRulesPolicy.hidden_agent(None));
    }

    /// The bundled worktree rule is marked `<!-- tools: worktree -->`: a marker is judged by what the session may call (its
    /// denials and allowlist), never by what is eager, so a session that holds the deferred `worktree` tool reads it, and one
    /// whose Git feature is off (the tool denied) or whose allowlist leaves it out does not. No rule is marked for `git`.
    #[test]
    fn the_worktree_rule_follows_the_deferred_tools_availability() {
        let plugin_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../src");
        let rule = "Separate-branch work goes into a managed worktree";
        let shared = |omit: &[&str], allow: Option<&[&str]>| {
            let omit: Vec<String> = omit.iter().map(|name| (*name).to_owned()).collect();
            let allow: Option<Vec<String>> = allow.map(|names| names.iter().map(|name| (*name).to_owned()).collect());
            build_shared_tool_content(&LiveFiles, &plugin_root, &omit, allow.as_deref(), false)
        };
        assert!(shared(&[], None).contains(rule), "a session whose catalog holds worktree reads the rule");
        assert!(shared(&[], Some(&["read", "shell", "worktree"])).contains(rule));
        assert!(!shared(&["worktree"], None).contains(rule), "Git feature off: the tool is denied, the rule goes");
        assert!(!shared(&[], Some(&["read", "shell"])).contains(rule), "an allowlist without worktree drops the rule");
        let raw = read_markdown_directory(&LiveFiles, &plugin_root.join("rules").join("shared"));
        assert!(
            split_lines(&raw).iter().all(|line| marker_tools(line).is_none_or(|tools| !tools.iter().any(|tool| tool == "git"))),
            "no rule is marked for git"
        );
    }

    #[test]
    fn bundled_lead_splits_progress_between_coding_and_agent_modes() {
        let plugin_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../src");
        for include_lead_brief in [true, false] {
            let common = build_lead_role_content(&LiveFiles, &plugin_root, include_lead_brief, LeadPart::Common);
            let coding = build_lead_role_content(&LiveFiles, &plugin_root, include_lead_brief, LeadPart::Coding);
            let agent = build_lead_role_content(&LiveFiles, &plugin_root, include_lead_brief, LeadPart::Agent);

            assert!(!common.is_empty(), "bundled LEAD.md was not read");
            assert!(!common.contains("Before your first tool call"), "coding progress stayed in common (include_lead_brief={include_lead_brief}): {common}");
            assert!(!common.contains("narration or plan repeats."), "coding progress tail stayed in common: {common}");
            assert!(!common.contains(AGENT_MODE_PROGRESS));

            assert!(coding.contains("Before your first tool call"), "coding progress missing from coding part: {coding}");
            assert!(coding.contains("Never files read, per-call narration or plan repeats."), "coding progress tail missing from coding part: {coding}");
            assert!(!coding.contains(AGENT_MODE_PROGRESS));

            assert!(agent.contains(AGENT_MODE_PROGRESS), "bot replacement missing from agent part: {agent}");
            assert!(!agent.contains("Before your first tool call"), "coding progress leaked into agent part: {agent}");
            assert!(!agent.contains("narration or plan repeats."));
        }
    }

    #[test]
    fn missing_lead_progress_paragraph_falls_back_with_one_warning() {
        use mixdog_core_prompt::prompt::source_files::{Entry, InstructionHead, RepositoryRoot};

        struct StubLead(&'static str);
        impl PromptFiles for StubLead {
            fn read(&self, _: &Path) -> Option<Vec<u8>> {
                Some(self.0.as_bytes().to_vec())
            }
            fn exists(&self, _: &Path) -> bool {
                true
            }
            fn entries(&self, _: &Path) -> Option<Vec<Entry>> {
                None
            }
            fn repository_root(&self, _: &str) -> RepositoryRoot {
                None
            }
            fn instruction_head(&self, _: &Path, _: Option<&Path>) -> InstructionHead {
                InstructionHead::NotAFile
            }
        }

        const BODY: &str = "- Custom progress wording that does not match.";
        const RAW: &str = "# Lead\n\n- You are Mixdog, a coding agent.\n- Custom progress wording that does not match.\n";
        let files = StubLead(RAW);
        LEAD_PROGRESS_MISSING_WARNED.store(false, Ordering::Relaxed);
        let (lines, _capture) = mixdog_rt::node_log::capture();

        let common = build_lead_role_content(&files, Path::new("/plugin"), false, LeadPart::Common);
        let coding = build_lead_role_content(&files, Path::new("/plugin"), false, LeadPart::Coding);
        let agent = build_lead_role_content(&files, Path::new("/plugin"), false, LeadPart::Agent);
        let agent_again = build_lead_role_content(&files, Path::new("/plugin"), false, LeadPart::Agent);

        assert!(common.contains(BODY), "unmatched paragraph must remain intact in common: {common}");
        assert!(coding.is_empty(), "coding part must not invent a progress bullet when unmatched: {coding}");
        assert!(agent.contains(AGENT_MODE_PROGRESS), "bot part must still receive AGENT_MODE_PROGRESS: {agent}");
        assert_eq!(agent, agent_again);

        let warnings: Vec<String> =
            lines.lock().unwrap().iter().map(|(_, _, line)| line.clone()).filter(|line| line.contains("LEAD_PROGRESS_PASSAGE")).collect();
        assert_eq!(warnings.len(), 1, "expected one warning logged once, got {warnings:?}");
    }

    /// Files held in memory, each question asked of them kept: `entries` lists a folder's own files (`None` for a folder
    /// that holds none, as for a missing one), `read` answers a held file.
    #[derive(Default)]
    struct MemoryFiles {
        files: std::collections::BTreeMap<PathBuf, String>,
        /// Held paths listed as neither a file nor a folder (a named pipe, a link).
        special: std::collections::BTreeSet<PathBuf>,
        asked: std::cell::RefCell<std::collections::BTreeSet<String>>,
    }

    impl MemoryFiles {
        fn of(files: &[(&str, &str)]) -> Self {
            Self { files: files.iter().map(|(path, text)| (PathBuf::from(path), (*text).to_owned())).collect(), ..Self::default() }
        }

        fn ask(&self, question: String) {
            self.asked.borrow_mut().insert(question);
        }
    }

    impl PromptFiles for MemoryFiles {
        fn read(&self, path: &Path) -> Option<Vec<u8>> {
            self.ask(format!("read {}", path.display()));
            self.files.get(path).map(|text| text.as_bytes().to_vec())
        }
        fn exists(&self, path: &Path) -> bool {
            self.ask(format!("exists {}", path.display()));
            self.files.contains_key(path)
        }
        fn entries(&self, dir: &Path) -> Option<Vec<mixdog_core_prompt::prompt::source_files::Entry>> {
            use mixdog_core_prompt::prompt::source_files::{Entry, EntryKind};
            self.ask(format!("entries {}", dir.display()));
            let held: Vec<Entry> = self
                .files
                .keys()
                .filter(|path| path.parent() == Some(dir))
                .filter_map(|path| {
                    let file = !self.special.contains(path);
                    Some(Entry { name: path.file_name()?.to_owned(), kind: Some(EntryKind { dir: false, file }) })
                })
                .collect();
            (!held.is_empty()).then_some(held)
        }
        fn repository_root(&self, _: &str) -> mixdog_core_prompt::prompt::source_files::RepositoryRoot {
            None
        }
        fn instruction_head(&self, _: &Path, _: Option<&Path>) -> mixdog_core_prompt::prompt::source_files::InstructionHead {
            mixdog_core_prompt::prompt::source_files::InstructionHead::NotAFile
        }
    }

    /// A plugin tree with one shared and one route rule, and a data folder whose layers cover each key.
    fn layered() -> MemoryFiles {
        MemoryFiles::of(&[
            ("/plugin/rules/shared/10-tools.md", "# Tools\n\n- Shared rule."),
            ("/plugin/rules/routes/anthropic.md", "---\nproviders: anthropic\n---\n- Anthropic route rule."),
            ("/data/prompt-layers/05-opus.md", "---\nmodels: claude-opus-*\n---\n- Opus layer."),
            ("/data/prompt-layers/10-everyone.md", "- Layer for every model."),
            ("/data/prompt-layers/20-claude.md", "---\nfamilies: [claude]\n---\n- Claude layer."),
            ("/data/prompt-layers/30-gpt.md", "---\nfamilies: gpt\n---\n- GPT layer."),
            ("/data/prompt-layers/40-gpt-on-openai.md", "---\nfamilies: [gpt]\nproviders: [openai]\n---\n- GPT on OpenAI layer."),
            ("/data/prompt-layers/50-on-anthropic.md", "---\nproviders: anthropic\n---\n- Anthropic layer."),
            ("/data/prompt-layers/60-sonnet.md", "---\nmodels: [claude-sonnet-*, \"gpt-5\"]\n---\n- Sonnet or GPT-5 layer."),
            ("/data/prompt-layers/notes.txt", "- Not a layer."),
        ])
    }

    fn base_rules(files: &dyn PromptFiles, data_dir: Option<&str>, provider: &str, model: &str) -> String {
        build_base_rules(files, Path::new("/plugin"), data_dir.map(Path::new), provider, model, &[], None, false)
    }

    /// After the shared and route rules come the layers that name no family and no model, then the family layers, then
    /// the model layers; file-name order within each. A layer applies only when every key it gives matches.
    #[test]
    fn prompt_layers_follow_the_route_rules_from_the_general_to_the_specific() {
        let files = layered();
        let opus = base_rules(&files, Some("/data"), "anthropic", "claude-opus-5-5");
        assert_eq!(
            opus.split("\n\n---\n\n").collect::<Vec<_>>(),
            ["# Tools\n\n- Shared rule.", "- Anthropic route rule.", "- Layer for every model.", "- Anthropic layer.", "- Claude layer.", "- Opus layer."]
        );
        let gpt = base_rules(&files, Some("/data"), "openai", "gpt-5");
        assert_eq!(
            gpt.split("\n\n---\n\n").collect::<Vec<_>>(),
            ["# Tools\n\n- Shared rule.", "- Layer for every model.", "- GPT layer.", "- GPT on OpenAI layer.", "- Sonnet or GPT-5 layer."]
        );
        let routed = base_rules(&files, Some("/data"), "openrouter", "openai/gpt-5-codex");
        assert_eq!(routed.split("\n\n---\n\n").collect::<Vec<_>>(), ["# Tools\n\n- Shared rule.", "- Layer for every model.", "- GPT layer."]);
        let custom = base_rules(&files, Some("/data"), "my-route", "acme-coder-7b");
        assert_eq!(custom, "# Tools\n\n- Shared rule.\n\n---\n\n- Layer for every model.");
        assert_eq!(base_rules(&files, None, "anthropic", "claude-opus-5-5"), "# Tools\n\n- Shared rule.\n\n---\n\n- Anthropic route rule.");
        let names: Vec<String> =
            applied_prompt_layers(&files, Path::new("/data"), "anthropic", "claude-sonnet-4-5", &[], None).into_iter().map(|layer| layer.file).collect();
        assert_eq!(names, ["10-everyone.md", "50-on-anthropic.md", "20-claude.md", "60-sonnet.md"]);
    }

    fn keys(frontmatter: &str) -> LayerKeys {
        LayerKeys::read(&format!("---\n{frontmatter}\n---\nBody."))
    }

    fn items(names: &[&str]) -> Option<Vec<String>> {
        Some(names.iter().map(|name| (*name).to_owned()).collect())
    }

    /// A key takes one line of comma-separated items, bracketed or not, quoted or not; the examples of
    /// `docs/prompt-layers.md` among them.
    #[test]
    fn a_layer_key_reads_a_bracketed_or_a_bare_list() {
        for written in ["families: [claude]", "families: claude", "families: [ 'claude' ]", "Families: \"claude\""] {
            assert_eq!(keys(written).families, items(&["claude"]), "{written}");
        }
        assert_eq!(keys("families: [claude, gpt]").families, items(&["claude", "gpt"]));
        for written in ["models: [claude-opus-*]", "models: claude-opus-*"] {
            let opus = keys(written);
            assert_eq!(opus.models, items(&["claude-opus-*"]), "{written}");
            assert!(opus.apply("anthropic", "claude-opus-5-5") && opus.apply("openrouter", "anthropic/claude-opus-4-1"), "{written}");
            assert!(!opus.apply("anthropic", "claude-sonnet-4-5"), "{written}");
        }
        let claude = keys("families: [claude]");
        assert!(claude.apply("bedrock", "us.anthropic.claude-opus-5-5") && !claude.apply("openai", "gpt-5"));
        assert!(!keys("models: [claude-opus-*]").apply("bedrock", "us.anthropic.claude-opus-5-5"));
        assert!(keys("models: [*claude-opus-*]").apply("bedrock", "us.anthropic.claude-opus-5-5"), "a vendor prefix needs a leading `*`");
        let gpt_on_openai = keys("families: [gpt]\nproviders: [openai]");
        assert!(gpt_on_openai.apply("openai", "o3") && !gpt_on_openai.apply("azure", "o3"));
        let all_three = keys("families: claude\nmodels: claude-opus-*\nproviders: anthropic");
        assert!(all_three.apply("anthropic", "claude-opus-5-5"));
        assert!(!all_three.apply("bedrock", "claude-opus-5-5") && !all_three.apply("anthropic", "claude-sonnet-4-5"));
    }

    /// A key whose line holds nothing takes the YAML block list under it; blank and comment lines inside the list are
    /// passed over, and the next key ends it.
    #[test]
    fn a_layer_key_reads_a_yaml_block_list() {
        assert_eq!(keys("families:\n  - claude").families, items(&["claude"]));
        let both = keys("families:\n  - claude\n\n  # and GPT\n  - 'gpt'\nmodels:\n- claude-opus-*\n- gpt-5");
        assert_eq!(both.families, items(&["claude", "gpt"]));
        assert_eq!(both.models, items(&["claude-opus-*", "gpt-5"]));
        assert!(both.apply("anthropic", "claude-opus-5-5") && both.apply("openai", "gpt-5") && !both.apply("openai", "gpt-4.1"));
        assert!(!keys("families:\n  - claude").apply("openai", "gpt-5"), "a Claude layer written as a block list stays off GPT");
    }

    /// A key given with no items, on its line or under it, matches no model: a list the reader could not take never widens
    /// a layer to every model. The group follows the keys the layer gives, whatever they hold.
    #[test]
    fn a_layer_key_given_with_no_items_matches_no_model() {
        for written in ["families:", "families: []", "models: []", "providers:\n  # none yet", "families: claude\nmodels:"] {
            let empty = keys(written);
            for (provider, model) in [("anthropic", "claude-opus-5-5"), ("openai", "gpt-5"), ("my-route", "acme-coder-7b")] {
                assert!(!empty.apply(provider, model), "{written} applied to {model}");
            }
        }
        assert_eq!(keys("models: []").rank(), 2);
        assert_eq!(keys("families:").rank(), 1);
        assert_eq!(keys("providers: anthropic").rank(), 0);
        assert_eq!(LayerKeys::read("No frontmatter."), LayerKeys::default());
    }

    /// A layer that opens a frontmatter block and never closes it, and a file that is not a regular file, are not layers.
    #[test]
    fn a_broken_or_special_layer_file_is_skipped() {
        let mut files = MemoryFiles::of(&[
            ("/data/prompt-layers/10-open.md", "---\nfamilies: [claude]\n- Meant for Claude only."),
            ("/data/prompt-layers/20-pipe.md", "- From a named pipe."),
            ("/data/prompt-layers/30-kept.md", "- Kept."),
        ]);
        files.special.insert(PathBuf::from("/data/prompt-layers/20-pipe.md"));
        assert_eq!(base_rules(&files, Some("/data"), "openai", "gpt-5"), "- Kept.");
        let read = MemoryFiles { special: files.special.clone(), ..MemoryFiles::of(&[("/data/prompt-layers/20-pipe.md", "- From a named pipe.")]) };
        read_base_rule_files(&read, Path::new("/plugin"), Some(Path::new("/data")));
        assert!(!read.asked.into_inner().iter().any(|question| question.starts_with("read ")), "a special file is never opened");
    }

    /// A layer's `<!-- tools: … -->` blocks are kept or dropped as a route rule's are.
    #[test]
    fn a_layer_drops_the_blocks_of_tools_the_session_may_not_call() {
        let files = MemoryFiles::of(&[("/data/prompt-layers/tools.md", "<!-- tools: worktree -->\n- Use the worktree tool.\n\n- Always said.")]);
        let layer = |omit: &[&str], allow: Option<&[&str]>| {
            let omit: Vec<String> = omit.iter().map(|name| (*name).to_owned()).collect();
            let allow: Option<Vec<String>> = allow.map(|names| names.iter().map(|name| (*name).to_owned()).collect());
            build_base_rules(&files, Path::new("/plugin"), Some(Path::new("/data")), "openai", "gpt-5", &omit, allow.as_deref(), false)
        };
        assert_eq!(layer(&[], None), "- Use the worktree tool.\n\n- Always said.");
        assert_eq!(layer(&["worktree"], None), "- Always said.");
        assert_eq!(layer(&[], Some(&["read"])), "- Always said.");
    }

    /// The composition asks only what the read step asked first, so it composes over the files the read step kept: the
    /// prompt layers' folder is listed even when it is missing, and each layer read at the path the composition reads.
    #[test]
    fn the_read_step_asks_everything_the_base_rules_ask() {
        for data in [Some("/data"), Some("/nowhere"), None] {
            let read = layered();
            read_base_rule_files(&read, Path::new("/plugin"), data.map(Path::new));
            let read = read.asked.into_inner();
            for (provider, model) in [("anthropic", "claude-opus-5-5"), ("openai", "gpt-5"), ("my-route", "acme-coder-7b")] {
                let composed = layered();
                base_rules(&composed, data, provider, model);
                let unread: Vec<String> = composed.asked.into_inner().difference(&read).cloned().collect();
                assert!(unread.is_empty(), "{data:?} {model}: the composition asked {unread:?}, which the read step did not");
            }
            let nowhere = format!("entries {}", prompt_layer_dir(Path::new("/nowhere")).display());
            assert_eq!(read.contains(&nowhere), data == Some("/nowhere"));
        }
    }

    struct NoPolicy;

    impl RulesPolicy for NoPolicy {
        fn hidden_agent(&self, _: Option<&str>) -> bool {
            false
        }
        fn delegation_disabled(&self, _: &Value, _: bool) -> bool {
            false
        }
    }

    /// A shipped tree whose shared rule names `worktree`, and a GPT and a Claude layer.
    fn switching(gpt_layer: &str) -> MemoryFiles {
        MemoryFiles::of(&[
            ("/plugin/rules/shared/10-tools.md", "# Tools\n\n<!-- tools: worktree -->\n- Use the worktree tool.\n\n- Shared rule."),
            ("/data/prompt-layers/20-claude.md", "---\nfamilies: [claude]\n---\n- Claude layer."),
            ("/data/prompt-layers/30-gpt.md", gpt_layer),
        ])
    }

    /// BP1 as the composition gives it, with `omit` left out besides the edit tool the model does not call.
    fn composed(files: &dyn PromptFiles, provider: &str, model: &str, omit: &[&str]) -> String {
        let omit: Vec<String> = omit.iter().map(|name| (*name).to_owned()).chain([unused_model_edit_tool_name(model).to_owned()]).collect();
        build_base_rules(files, Path::new("/plugin"), Some(Path::new("/data")), provider, model, &omit, None, false)
    }

    /// A thread on GPT-5 switched to Claude Opus: whether the refresh replaced BP1, and BP1 after it.
    fn switched_to_claude(files: &dyn PromptFiles, header: Value, stored: &str) -> (bool, String) {
        let mut session = header;
        session["provider"] = json!("anthropic");
        session["model"] = json!("claude-opus-5-5");
        session["messages"] = json!([{ "role": "system", "content": stored }]);
        let replaced = refresh_rule_variants(&mut session, files, Path::new("/plugin"), Some(Path::new("/data")), "gpt-5", Some("openai"), &NoPolicy);
        (replaced, session["messages"][0]["content"].as_str().unwrap_or_default().to_owned())
    }

    /// A layer edited after the prompt was composed still lets a switch find BP1: the new model's rules and layers, as
    /// they read now, replace it.
    #[test]
    fn a_switch_replaces_bp1_after_a_layer_was_edited() {
        let stored = composed(&switching("---\nfamilies: [gpt]\n---\n- GPT layer, first draft."), "openai", "gpt-5", &[]);
        let files = switching("---\nfamilies: [gpt]\n---\n- GPT layer, edited.");
        let (replaced, bp1) = switched_to_claude(&files, json!({}), &stored);
        assert!(replaced, "the stored BP1 holds the previous route's shipped rules");
        assert_eq!(bp1, composed(&files, "anthropic", "claude-opus-5-5", &[]));
        assert!(bp1.contains("- Claude layer.") && !bp1.contains("GPT layer"), "{bp1}");
        let custom = switched_to_claude(&files, json!({}), "Rules of my own.");
        assert_eq!(custom, (false, "Rules of my own.".to_owned()), "a BP1 the previous route does not compose is kept");
    }

    /// A readonly thread's BP1 leaves `worktree` out, and so does the switch's rebuild of it: the switch finds BP1.
    #[test]
    fn a_switch_in_a_readonly_thread_replaces_bp1() {
        let files = switching("---\nfamilies: [gpt]\n---\n- GPT layer.");
        let stored = composed(&files, "openai", "gpt-5", &["worktree"]);
        assert!(!stored.contains("worktree tool"), "{stored}");
        let (replaced, bp1) = switched_to_claude(&files, json!({ "toolMode": "readonly" }), &stored);
        assert!(replaced);
        assert_eq!(bp1, composed(&files, "anthropic", "claude-opus-5-5", &["worktree"]));
        assert!(bp1.contains("- Claude layer.") && !bp1.contains("worktree tool"), "{bp1}");
    }
}
