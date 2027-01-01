use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::PoisonError;

use mixdog_agent::explorer::EXPLORER_MAX_TOOL_ROUNDS;
use mixdog_agent::tail_rules::format_tail_reminders;
use mixdog_agent::tail_rules::match_owned_tail_reminders;
use mixdog_core_config::config::harness::COMMON_PROJECT_ID;
use mixdog_core_config::config::harness::HarnessMeta;
use mixdog_core_config::config::harness::apply_block_order;
use mixdog_core_config::config::harness::decode_file;
use mixdog_core_config::config::harness::harness_meta_path;
use mixdog_core_config::config::harness::is_custom_system_rule_id;
use mixdog_core_config::config::harness::normalize_rule_text;
use mixdog_core_config::config::harness::parse_harness_meta;
use mixdog_core_config::config::harness::parse_project_instruction;
use mixdog_core_config::config::harness::parse_system_rule;
use mixdog_core_config::config::harness::project_instruction_path;
use mixdog_core_config::config::harness::project_instruction_slug;
use mixdog_core_config::config::harness::sort_shared_rules;
use mixdog_core_config::config::harness::user_system_rule_path;
use mixdog_core_config::config::hidden_agents::hidden_agents;
pub use mixdog_core_config::config::prompt_layers::prompt_layer_dir;
use mixdog_core_config::config::prompt_layers::{LayerKeys, parse_route_frontmatter, route_rules_apply, unclosed_frontmatter};
pub(super) use mixdog_core_config::config::prompt_layers::{split_lines, strip_frontmatter};
use mixdog_core_domains::domains::instructions::SharedRuleCondition;
use mixdog_core_domains::domains::instructions::shared_rule_body;
use mixdog_core_domains::domains::instructions::shared_rule_condition;
use mixdog_core_prompt::prompt::blocks::SystemBlocks;
use mixdog_core_prompt::prompt::compose::PART_SEPARATOR;
use mixdog_core_prompt::prompt::notice::ShippedRule;
use mixdog_core_prompt::prompt::notice::render_rules;
use mixdog_core_prompt::prompt::source_files::{FileSnapshot, PromptFiles};
use mixdog_js::{JsRegex, js_trim};
use mixdog_services::memory::project::MarkerRead;
use mixdog_services::memory::project::resolve_project_id_with;
use mixdog_store::agent_mode::session_mode_of;
use mixdog_store::schema::record::Header;
use mixdog_tools::policy::surface::SessionClass;
use serde_json::Value;
use serde_json::json;

use super::route_surface::is_agent_owner;
use super::tool_pool::model_surface::workflow_disallows_agent_tool;
use super::tool_surface::unused_model_edit_tool_name;
use super::workflow_surface::denials::extend_with_harness_disabled;

static TOOL_MARKER: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"^[ \t]*<!--[ \t]*tools:[ \t]*([^>]*?)[ \t]*-->[ \t]*$", ""));
static FIRST_NON_SPACE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"\S", ""));
static TRAILING_BLANKS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"[ \t]+\n", "g"));
static BLANK_RUNS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"\n{3,}", "g"));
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

const LEAD_REL: &str = "lead/LEAD.md";
const LEAD_IDENTITY_REL: &str = "lead/identity.md";
const MIXY_REL: &str = "bot-mode/MIXY.md";
const AGENT_REL: &str = "agent/AGENT.md";
const EXPLORER_REL: &str = "agent/EXPLORER.md";
const LEAD_PERSONA_REL: &str = "lead/PERSONA.md";
const EXPLORER_PERSONA_REL: &str = "agent/EXPLORER_PERSONA.md";
pub const MAINTAINER_REL: &str = "agent/MAINTAINER.md";
pub const MAINTAINER_PERSONA_REL: &str = "agent/MAINTAINER_PERSONA.md";
pub const WEB_SEARCH_REL: &str = "agent/WEB_SEARCH.md";
pub const WEB_SEARCH_PERSONA_REL: &str = "agent/WEB_SEARCH_PERSONA.md";

/// Reads `data_dir/harness.json` through `files`, returning defaults when absent or invalid.
pub fn read_harness_meta_files(files: &dyn PromptFiles, data_dir: &Path) -> HarnessMeta {
    files.read(&harness_meta_path(data_dir)).map(|bytes| parse_harness_meta(&bytes)).unwrap_or_default()
}

/// The request's text switches. Tool policy and the order of blocks remain those of the whole harness.
pub fn harness_meta_for(files: &dyn PromptFiles, data_dir: &Path, provider: &str, model: &str) -> HarnessMeta {
    PromptLayers::read(files, data_dir).harness_meta_for(provider, model)
}

/// Captures both user override and shipped rule paths in `files` so snapshot assembly has no gap.
fn prewarm_overlay(files: &dyn PromptFiles, plugin_root: &Path, data_dir: &Path, rel: &Path) {
    files.read(&data_dir.join("rules").join(rel));
    files.read(&plugin_root.join("rules").join(rel));
}

/// The user's `data_dir/rules/<rel>`, trimmed, when present, valid and not empty.
fn read_user_rule(files: &dyn PromptFiles, data_dir: &Path, rel: &Path) -> Option<String> {
    let text = decode_file(&files.read(&data_dir.join("rules").join(rel))?).ok()?;
    let trimmed = js_trim(&text.replace("\r\n", "\n")).to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Reads `data_dir/rules/<rel>` when present and valid, falling back to `plugin_root/rules/<rel>`.
fn read_overlay_optional(files: &dyn PromptFiles, plugin_root: &Path, data_dir: Option<&Path>, rel: &Path) -> String {
    if let Some(text) = data_dir.and_then(|dir| read_user_rule(files, dir, rel)) {
        return text;
    }
    read_optional(files, &plugin_root.join("rules").join(rel))
}

/// The persona section of a built-in agent's persona file (the user's, over a shipped one); empty without one.
fn builtin_persona(files: &dyn PromptFiles, plugin_root: &Path, data_dir: Option<&Path>, rel: &str) -> String {
    mixdog_core_prompt::prompt::real_sources::persona_block(&read_overlay_optional(files, plugin_root, data_dir, Path::new(rel)))
}

/// A built-in agent whose prompt is fixed in code: the user's text for it (empty keeps the code's) and the
/// persona section of the user's persona file.
pub fn builtin_agent_user_text(files: &dyn PromptFiles, data_dir: &Path, agent_rel: &str, persona_rel: &str) -> (String, String) {
    let body = read_user_rule(files, data_dir, Path::new(agent_rel)).unwrap_or_default();
    let persona = read_user_rule(files, data_dir, Path::new(persona_rel)).unwrap_or_default();
    (body, mixdog_core_prompt::prompt::real_sources::persona_block(&persona))
}

/// Reads, through `files`, `harness.json` and the shipped/user rule files [`build_base_rules`] asks for.
pub fn read_base_rule_files(files: &dyn PromptFiles, plugin_root: &Path, data_dir: Option<&Path>) {
    if let Some(data) = data_dir {
        read_switch_files(files, data);
        for id in custom_system_rule_ids(files, data) {
            files.read(&user_system_rule_path(data, &id));
        }
    }
    let rules = plugin_root.join("rules");
    for sub in ["shared", "routes"] {
        let dir = rules.join(sub);
        for name in markdown_names(files, &dir).unwrap_or_default() {
            if let Some(data) = data_dir {
                prewarm_overlay(files, plugin_root, data, &Path::new(sub).join(name));
            } else {
                files.read(&dir.join(name));
            }
        }
    }
}

pub(super) fn read_switch_files(files: &dyn PromptFiles, data: &Path) {
    files.read(&harness_meta_path(data));
    let dir = prompt_layer_dir(data);
    for name in layer_names(files, &dir) {
        files.read(&dir.join(name));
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

/// Reads, through `files`, `harness.json` and the shipped/user role files a session asks for.
pub fn read_role_rule_files(files: &dyn PromptFiles, plugin_root: &Path, data_dir: &Path, owner_is_agent: bool, mixy_bot: bool) {
    read_switch_files(files, data_dir);
    if owner_is_agent {
        prewarm_overlay(files, plugin_root, data_dir, Path::new(AGENT_REL));
    } else {
        for rel in [LEAD_REL, LEAD_IDENTITY_REL, LEAD_PERSONA_REL] {
            prewarm_overlay(files, plugin_root, data_dir, Path::new(rel));
        }
    }
    if mixy_bot {
        prewarm_overlay(files, plugin_root, data_dir, Path::new(MIXY_REL));
    }
}

/// The shipped file [`build_lead_role_content`] reads for `LeadPart::Common`.
pub fn lead_role_file(plugin_root: &Path) -> PathBuf {
    plugin_root.join("rules").join(LEAD_REL)
}

/// The shipped file [`build_lead_role_content`] reads for `LeadPart::Identity`.
pub fn lead_identity_file(plugin_root: &Path) -> PathBuf {
    plugin_root.join("rules").join(LEAD_IDENTITY_REL)
}
/// The shipped file [`build_agent_role_content`] reads.
pub fn agent_role_file(plugin_root: &Path) -> PathBuf {
    plugin_root.join("rules").join(AGENT_REL)
}

/// Resolves `rules/agent/EXPLORER.md` with user override over the shipped file, followed by Explore's persona.
pub fn build_explorer_prompt_template(files: &dyn PromptFiles, plugin_root: &Path, data_dir: Option<&Path>) -> String {
    let template = read_overlay_optional(files, plugin_root, data_dir, Path::new(EXPLORER_REL));
    let persona = builtin_persona(files, plugin_root, data_dir, EXPLORER_PERSONA_REL);
    if template.is_empty() || persona.is_empty() { template } else { format!("{template}\n\n{persona}") }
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

/// Which tool names the session may call; `lead` stands for the user-facing agent.
struct ToolPermit {
    deny: std::collections::HashSet<String>,
    allow: Option<std::collections::HashSet<String>>,
    owner_is_agent: bool,
}

impl ToolPermit {
    fn new(omit_tools: &[String], allow_tools: Option<&[String]>, owner_is_agent: bool) -> Self {
        Self { deny: key_set(omit_tools), allow: allow_tools.map(key_set), owner_is_agent }
    }

    fn tool(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        if name == "lead" {
            return !self.owner_is_agent;
        }
        !self.deny.contains(&name) && self.allow.as_ref().is_none_or(|a| a.contains(&name))
    }

    /// A shared rule's frontmatter holds: one of its `tools` is callable, and `for: bots` only in bot mode.
    fn condition(&self, condition: &SharedRuleCondition, bot_mode: bool) -> bool {
        let tools = condition.tools.is_empty() || condition.tools.iter().any(|t| self.tool(t));
        let roles = condition.roles.is_empty() || condition.roles.iter().any(|role| role == "bots" && bot_mode);
        tools && roles
    }
}

/// `omitToolRoutes`: drops the marked blocks none of whose tools the session may call.
pub fn omit_tool_routes(text: &str, omit_tools: &[String], allow_tools: Option<&[String]>, owner_is_agent: bool) -> String {
    let permit = ToolPermit::new(omit_tools, allow_tools, owner_is_agent);
    let permitted = |name: &str| permit.tool(name);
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

struct SharedRuleEntry {
    body: String,
    condition: SharedRuleCondition,
    /// A user-created rule: literal text, in every session.
    custom: bool,
}

/// The ids of the user's custom system rules (`data_dir/rules/shared/user-*.md`), sorted.
fn custom_system_rule_ids(files: &dyn PromptFiles, data_dir: &Path) -> Vec<String> {
    let mut ids: Vec<String> = file_names(files, &data_dir.join("rules").join("shared"))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|name| name.strip_suffix(".md").filter(|stem| is_custom_system_rule_id(stem)).map(str::to_owned))
        .collect();
    ids.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    ids
}

/// The text of the user's custom rule `id`; `None` when it has none.
fn custom_rule_body(files: &dyn PromptFiles, data_dir: &Path, id: &str) -> Option<String> {
    let text = decode_file(&files.read(&user_system_rule_path(data_dir, id))?).ok()?;
    Some(parse_system_rule(&text, id).body).filter(|body| !body.is_empty())
}

/// The user's enabled custom rules as `(path, text)`.
fn custom_rule_files(files: &dyn PromptFiles, data_dir: &Path, meta: &HarnessMeta) -> Vec<(String, String)> {
    custom_system_rule_ids(files, data_dir)
        .into_iter()
        .filter(|id| !meta.is_block_disabled("shared", id))
        .filter_map(|id| Some((user_system_rule_path(data_dir, &id).to_string_lossy().into_owned(), custom_rule_body(files, data_dir, &id)?)))
        .collect()
}

/// The shipped texts a conversation's rules are compared with.
struct ShippedTexts {
    /// Id, body and condition of each shared rule.
    shared: Vec<(String, String, SharedRuleCondition)>,
    /// The text of each of [`ROLE_FILES`]; empty for one the app ships none of.
    roles: Vec<String>,
}

impl ShippedTexts {
    fn role(&self, rel: &str) -> &str {
        ROLE_FILES.iter().zip(&self.roles).find(|((_, known), _)| *known == rel).map_or("", |(_, text)| text)
    }
}

/// The role files a prompt carries, by the id that switches each off.
const ROLE_FILES: [(&str, &str); 5] =
    [("agent", AGENT_REL), ("lead", LEAD_REL), ("mixy", MIXY_REL), ("lead-identity", LEAD_IDENTITY_REL), ("lead-persona", LEAD_PERSONA_REL)];

/// Those of a coding Lead.
const LEAD_FILES: [(&str, &str); 3] = [ROLE_FILES[1], ROLE_FILES[3], ROLE_FILES[4]];

/// [`ShippedTexts`] of `plugin_root`, read once: only an app update changes them, and it starts the process anew.
fn shipped_texts(files: &dyn PromptFiles, plugin_root: &Path) -> Arc<ShippedTexts> {
    static READ: LazyLock<Mutex<HashMap<PathBuf, Arc<ShippedTexts>>>> = LazyLock::new(Default::default);
    let kept = || READ.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(texts) = kept().get(plugin_root) {
        return texts.clone();
    }
    let rules = plugin_root.join("rules");
    let shared = markdown_names(files, &rules.join("shared")).unwrap_or_default().into_iter().filter_map(|name| {
        let raw = read_optional(files, &rules.join("shared").join(&name));
        Some((name.strip_suffix(".md")?.to_owned(), shared_rule_body(&raw), shared_rule_condition(&raw)))
    });
    let texts = Arc::new(ShippedTexts { shared: shared.collect(), roles: ROLE_FILES.iter().map(|(_, rel)| read_optional(files, &rules.join(rel))).collect() });
    let whole = !texts.shared.is_empty()
        && texts.shared.iter().map(|(_, body, _)| body.as_str()).chain([texts.role(LEAD_REL), texts.role(AGENT_REL)]).all(|text| !text.is_empty());
    if whole {
        kept().insert(plugin_root.to_path_buf(), texts.clone());
    }
    texts
}

/// Reads, through `files`, what [`rule_sections`] asks for.
pub(super) fn read_rule_section_files(files: &dyn PromptFiles, plugin_root: &Path, data_dir: &Path, reader: &RuleReader<'_>) {
    let texts = shipped_texts(files, plugin_root);
    let present = file_names(files, &data_dir.join("rules").join("shared")).unwrap_or_default();
    for name in texts.shared.iter().map(|(id, ..)| format!("{id}.md")).filter(|name| present.contains(name)) {
        files.read(&data_dir.join("rules").join("shared").join(name));
    }
    for (_, rel) in reader.roles() {
        files.read(&data_dir.join("rules").join(rel));
    }
    read_switch_files(files, data_dir);
    custom_rule_files(files, data_dir, &harness_meta_for(files, data_dir, reader.provider, reader.model));
}

/// The session whose rules [`rule_sections`] states.
pub(super) struct RuleReader<'a> {
    pub provider: &'a str,
    pub model: &'a str,
    pub omit_tools: &'a [String],
    pub allow_tools: Option<&'a [String]>,
    pub owner_is_agent: bool,
    pub bot_mode: bool,
    pub include_lead_brief: bool,
    /// The chat of the bot Mixy.
    pub mixy: bool,
}

impl RuleReader<'_> {
    /// Those of [`ROLE_FILES`] the session's prompt carries.
    fn roles(&self) -> &'static [(&'static str, &'static str)] {
        match (self.owner_is_agent, self.bot_mode) {
            (true, _) => &ROLE_FILES[..1],
            (false, true) if self.mixy => &ROLE_FILES[1..3],
            (false, true) => &ROLE_FILES[1..2],
            (false, false) => &LEAD_FILES,
        }
    }
}

/// What a conversation is told of its rules: the user's own, his changes of the shared rules and of the role files the
/// session has, and his order, as recorded; and the shipped texts under them.
pub(super) fn rule_sections(files: &dyn PromptFiles, plugin_root: &Path, data_dir: &Path, reader: &RuleReader<'_>) -> (String, Vec<ShippedRule>) {
    let meta = harness_meta_for(files, data_dir, reader.provider, reader.model);
    let texts = shipped_texts(files, plugin_root);
    let permit = ToolPermit::new(reader.omit_tools, reader.allow_tools, reader.owner_is_agent);
    let present = file_names(files, &data_dir.join("rules").join("shared")).unwrap_or_default();
    let (mut changed, mut shipped) = (Vec::new(), Vec::new());
    let mut add = |rel: &Path, disabled: bool, may_exist: bool, body: &str, text: Option<String>, shared: bool, routed: &dyn Fn(&str) -> String| {
        // The constants' separators are not the platform's.
        let rel = &rel.components().collect::<PathBuf>();
        let path = data_dir.join("rules").join(rel).to_string_lossy().into_owned();
        // What the session has no text of is no change of its rules.
        if text.is_some() {
            let user = if may_exist && !disabled { read_user_rule(files, data_dir, rel) } else { None };
            let user = user.filter(|user| normalize_rule_text(user) != normalize_rule_text(body)).map(|user| routed(&user));
            changed.extend(if disabled { Some(String::new()) } else { user }.map(|text| (path.clone(), text)));
        }
        let file = plugin_root.join("rules").join(rel).to_string_lossy().into_owned();
        shipped.push(ShippedRule { path, file, text: text.map(|text| routed(&text)), shared });
    };
    for (id, body, condition) in &texts.shared {
        let name = format!("{id}.md");
        let text = permit.condition(condition, reader.bot_mode).then(|| body.clone());
        add(&Path::new("shared").join(&name), meta.is_block_disabled("shared", id), present.contains(&name), body, text, true, &|text| {
            routed_text(text, reader.omit_tools, reader.allow_tools, reader.owner_is_agent)
        });
    }
    let lead_omits = lead_omit(&meta, reader.include_lead_brief, SessionClass::from_flags(false, reader.bot_mode, false));
    for (id, rel) in reader.roles() {
        let body = texts.role(rel);
        add(Path::new(rel), meta.is_block_disabled("role", id), true, body, Some(body.to_owned()), false, &|text| match *id {
            "lead" => routed_text(text, &lead_omits, None, false),
            "mixy" => routed_text(text, reader.omit_tools, reader.allow_tools, reader.owner_is_agent),
            _ => text.to_owned(),
        });
    }
    changed.extend(custom_rule_files(files, data_dir, &meta));
    // Not `changed`: it is recorded, and another order of it would read as a change to every conversation.
    sort_shared_rules(&mut shipped, |rule| Path::new(&rule.path).file_stem().and_then(OsStr::to_str).unwrap_or_default());
    let left_out = |id: &String| texts.shared.iter().any(|(known, _, condition)| known == id && !permit.condition(condition, reader.bot_mode));
    let order: Vec<String> = meta.order.get("shared").into_iter().flatten().filter(|id| !left_out(id)).cloned().collect();
    (render_rules(&changed, &order), shipped)
}

/// [`omit_tool_routes`], with the last answers kept: every turn start asks for the same few texts, and the markers' regexes
/// would be a quarter of its time.
fn routed_text(text: &str, omit_tools: &[String], allow_tools: Option<&[String]>, owner_is_agent: bool) -> String {
    static KEPT: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);
    if !text.contains("<!--") {
        return text.to_owned();
    }
    let kept = || KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let key = format!("{owner_is_agent} {omit_tools:?} {allow_tools:?} {text}");
    if let Some(routed) = kept().get(&key) {
        return routed.clone();
    }
    let routed = omit_tool_routes(text, omit_tools, allow_tools, owner_is_agent);
    let mut kept = kept();
    if kept.len() >= 32 {
        kept.clear();
    }
    kept.insert(key, routed.clone());
    routed
}

/// The enabled shared rules in order, the user's custom rules among them; the condition is the shipped file's, so an
/// override edits only the text.
fn shared_rule_entries(files: &dyn PromptFiles, plugin_root: &Path, data_dir: Option<&Path>, meta: &HarnessMeta) -> Vec<SharedRuleEntry> {
    let dir = plugin_root.join("rules").join("shared");
    let shipped = markdown_names(files, &dir).unwrap_or_default().into_iter().filter_map(|name| Some((name.strip_suffix(".md")?.to_owned(), false)));
    let custom = data_dir.map(|data| custom_system_rule_ids(files, data)).unwrap_or_default().into_iter().map(|id| (id, true));
    let mut enabled: Vec<(String, bool)> = shipped.chain(custom).filter(|(stem, _)| !meta.is_block_disabled("shared", stem)).collect();
    sort_shared_rules(&mut enabled, |(stem, _)| stem);
    let ordered = apply_block_order(enabled, meta.order.get("shared").map(Vec::as_slice), |(stem, _)| stem.as_str());
    ordered
        .into_iter()
        .filter_map(|(stem, custom)| {
            let rel = Path::new("shared").join(format!("{stem}.md"));
            if custom {
                let body = custom_rule_body(files, data_dir?, &stem)?;
                return Some(SharedRuleEntry { body, condition: SharedRuleCondition::default(), custom: true });
            }
            let body = data_dir
                .and_then(|data| read_user_rule(files, data, &rel))
                .unwrap_or_else(|| shared_rule_body(&read_optional(files, &plugin_root.join("rules").join(&rel))));
            if body.is_empty() {
                return None;
            }
            let condition = shared_rule_condition(&read_optional(files, &plugin_root.join("rules").join(&rel)));
            Some(SharedRuleEntry { body, condition, custom: false })
        })
        .collect()
}

/// A single resolved project-instruction slice (`common` or `<project-slug>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectInstructionPart {
    pub id: String,
    pub label: String,
    pub content: String,
}

/// Resolves the active non-common project-instruction slug from `explicit_project_id` or `cwd`
/// (reusing `.coy/project.id` lookup through `files`).
pub fn resolve_project_instruction_slug(files: &dyn PromptFiles, explicit_project_id: Option<&str>, cwd: Option<&str>) -> Option<String> {
    if let Some(raw) = explicit_project_id.map(js_trim).filter(|id| !id.is_empty()) {
        return project_instruction_slug(raw).filter(|slug| slug != COMMON_PROJECT_ID);
    }
    let cwd = cwd.map(js_trim).filter(|cwd| !cwd.is_empty())?;
    let id = resolve_project_id_with(Path::new(cwd), |path| {
        if !files.exists(path) {
            MarkerRead::Missing
        } else {
            match files.read(path) {
                Some(bytes) => MarkerRead::Present(bytes),
                None => MarkerRead::Unreadable,
            }
        }
    })?;
    project_instruction_slug(&id).filter(|slug| slug != COMMON_PROJECT_ID)
}

/// Prewarms `harness.json`, `data_dir/projects/common.md`, and the active project's MD into `files`.
pub fn read_project_instruction_files(files: &dyn PromptFiles, data_dir: &Path, explicit_project_id: Option<&str>, cwd: Option<&str>) {
    files.read(&harness_meta_path(data_dir));
    files.read(&project_instruction_path(data_dir, COMMON_PROJECT_ID));
    if let Some(slug) = resolve_project_instruction_slug(files, explicit_project_id, cwd) {
        files.read(&project_instruction_path(data_dir, &slug));
    }
}

fn read_project_instruction_doc(files: &dyn PromptFiles, data_dir: &Path, slug: &str) -> Option<ProjectInstructionPart> {
    let bytes = files.read(&project_instruction_path(data_dir, slug))?;
    let text = decode_file(&bytes).ok()?;
    let spec = parse_project_instruction(&text, slug);
    (!spec.body.is_empty()).then_some(ProjectInstructionPart { id: slug.to_owned(), label: spec.label, content: spec.body })
}

/// Loads enabled, non-empty `common.md` followed by the matching `<project>.md`.
pub fn build_project_instruction_parts(
    files: &dyn PromptFiles,
    data_dir: &Path,
    explicit_project_id: Option<&str>,
    cwd: Option<&str>,
    meta: &HarnessMeta,
) -> Vec<ProjectInstructionPart> {
    let mut parts = Vec::new();
    if !meta.is_block_disabled("project", COMMON_PROJECT_ID)
        && let Some(common) = read_project_instruction_doc(files, data_dir, COMMON_PROJECT_ID)
    {
        parts.push(common);
    }
    if let Some(slug) = resolve_project_instruction_slug(files, explicit_project_id, cwd)
        && !meta.is_block_disabled("project", &slug)
        && let Some(project) = read_project_instruction_doc(files, data_dir, &slug)
    {
        parts.push(project);
    }
    parts
}

/// The parts as `(path, text)`: the files the model is told of when one changes.
pub(super) fn project_instruction_files(data_dir: &Path, parts: &[ProjectInstructionPart]) -> Vec<(String, String)> {
    parts.iter().map(|part| (project_instruction_path(data_dir, &part.id).to_string_lossy().into_owned(), part.content.clone())).collect()
}

/// Joins resolved project-instruction parts for `Slices::project_instructions_context`.
pub fn format_project_instructions(parts: &[ProjectInstructionPart]) -> String {
    parts.iter().map(|part| part.content.as_str()).collect::<Vec<_>>().join("\n\n")
}

/// `buildSharedToolContent`: reads shared rules with user overlay, honoring `HarnessMeta` disable and order. `omit_tools`
/// carries the tools the session is denied, its class's `harness.json` list included (`GateSnapshot::harness`).
#[allow(clippy::too_many_arguments, reason = "the composition's inputs as its callers hold them")]
pub fn build_shared_tool_content(
    meta: &HarnessMeta,
    files: &dyn PromptFiles,
    plugin_root: &Path,
    data_dir: Option<&Path>,
    omit_tools: &[String],
    allow_tools: Option<&[String]>,
    owner_is_agent: bool,
    bot_mode: bool,
) -> String {
    let permit = ToolPermit::new(omit_tools, allow_tools, owner_is_agent);
    // Each run of shipped rules goes through the tool markers as one text, as without custom rules; a custom rule is literal.
    let mut parts = Vec::new();
    let mut shipped_run: Vec<String> = Vec::new();
    let flush = |run: &mut Vec<String>, parts: &mut Vec<String>| {
        if !run.is_empty() {
            let text = omit_tool_routes(&std::mem::take(run).join("\n\n"), omit_tools, allow_tools, owner_is_agent);
            if !text.is_empty() {
                parts.push(text);
            }
        }
    };
    for entry in shared_rule_entries(files, plugin_root, data_dir, meta).into_iter().filter(|entry| permit.condition(&entry.condition, bot_mode)) {
        if entry.custom {
            flush(&mut shipped_run, &mut parts);
            parts.push(entry.body);
        } else {
            shipped_run.push(entry.body);
        }
    }
    flush(&mut shipped_run, &mut parts);
    parts.join("\n\n")
}
/// `buildRouteRulesContent`: the `rules/routes/*.md` files bound to this provider and model.
pub fn build_route_rules_content(
    files: &dyn PromptFiles,
    plugin_root: &Path,
    data_dir: Option<&Path>,
    provider: &str,
    model: &str,
    omit_tools: &[String],
    allow_tools: Option<&[String]>,
) -> String {
    let dir = plugin_root.join("rules").join("routes");
    let mut parts = Vec::new();
    for name in markdown_names(files, &dir).unwrap_or_default() {
        let raw = read_overlay_optional(files, plugin_root, data_dir, &Path::new("routes").join(&name));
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

/// A prompt layer as BP1 carries it: its file name and its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedLayer {
    pub file: String,
    pub general: bool,
    pub body: String,
}

/// A provider-only layer can sort before a general one. Keep the origin of each span, not just a cutoff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerSpan {
    pub model_file: Option<String>,
    pub span: std::ops::Range<usize>,
}

/// The same files decide which plugins the model has and what BP1 says. Read them once, before taking tools.
#[derive(Debug, Default, Clone)]
pub struct PromptLayers {
    files: Vec<(String, String, Arc<LayerKeys>)>,
    meta: HarnessMeta,
    pub(super) snapshot: Option<Arc<FileSnapshot>>,
    pub plugins: mixdog_core_config::config::prompt_layers::ModelPlugins,
}

impl PromptLayers {
    pub fn read(files: &dyn PromptFiles, data_dir: &Path) -> Self {
        let dir = prompt_layer_dir(data_dir);
        let mut files_read: Vec<_> = layer_names(files, &dir)
            .into_iter()
            .filter_map(|name| {
                let raw = read_optional(files, &dir.join(&name));
                if raw.is_empty() || unclosed_frontmatter(&raw) {
                    return None;
                }
                let keys = Arc::new(LayerKeys::read(&raw));
                Some((name, raw, keys))
            })
            .collect();
        let plugins = mixdog_core_config::config::prompt_layers::ModelPlugins::from_keys(files_read.iter().map(|(_, _, keys)| keys.clone()));
        files_read.sort_by_key(|(_, _, keys)| keys.rank());
        Self { files: files_read, plugins, meta: read_harness_meta_files(files, data_dir), snapshot: None }
    }

    fn harness_meta_for(&self, provider: &str, model: &str) -> HarnessMeta {
        let mut meta = self.meta.clone();
        let mut off = std::collections::BTreeSet::from_iter(meta.disabled_blocks);
        for (name, _, keys) in &self.files {
            if keys.is_general() && !keys.enabled {
                off.insert(format!("layer/{}", name.strip_suffix(".md").unwrap_or(name)));
            }
        }
        for (_, _, keys) in &self.files {
            if !keys.is_general() && keys.apply(provider, model) {
                for key in &keys.base_on {
                    off.remove(key);
                }
                off.extend(keys.base_off.iter().cloned());
            }
        }
        meta.disabled_blocks = off.into_iter().collect();
        meta
    }

    /// Only a general layer's text can be brought back by another layer.
    fn matching(&self, provider: &str, model: &str) -> impl Iterator<Item = (&LayerKeys, &str, &str)> {
        let meta = self.harness_meta_for(provider, model);
        self.files.iter().filter_map(move |(name, raw, keys)| {
            let applies = if keys.is_general() { !meta.is_block_disabled("layer", name.strip_suffix(".md")?) } else { keys.apply(provider, model) };
            applies.then_some((keys.as_ref(), name.as_str(), raw.as_str()))
        })
    }

    pub(super) async fn resolve(&self, skills: &dyn super::prompt_rebuild::PromptSkills, provider: &str, model: &str, session: &str) -> Vec<AppliedLayer> {
        let mut layers = Vec::new();
        for (keys, file, raw) in self.matching(provider, model) {
            let body = match &keys.skill {
                Some(key) => match skills.layer(key, session).await {
                    Some(body) => body,
                    None => continue,
                },
                None => strip_frontmatter(raw),
            };
            layers.push(AppliedLayer { file: file.to_owned(), general: keys.is_general(), body });
        }
        layers
    }
}

/// A synchronous caller without a catalog must not bring back the text a skill replaced.
pub fn applied_prompt_layers(
    files: &dyn PromptFiles,
    data_dir: &Path,
    provider: &str,
    model: &str,
    omit_tools: &[String],
    allow_tools: Option<&[String]>,
) -> Vec<AppliedLayer> {
    PromptLayers::read(files, data_dir)
        .matching(provider, model)
        .filter_map(|(keys, file, raw)| {
            if keys.skill.is_some() {
                return None;
            }
            let body = omit_tool_routes(&strip_frontmatter(raw), omit_tools, allow_tools, false);
            (!body.is_empty()).then(|| AppliedLayer { file: file.to_owned(), general: keys.is_general(), body })
        })
        .collect()
}

/// `_buildBaseRules` (BP1): the shared tool policy, then this route's rules, then the prompt layers of `data_dir` that
/// apply to it ([`applied_prompt_layers`]); no layers without a data directory.
#[allow(clippy::too_many_arguments, reason = "the composition's inputs as its callers hold them")]
pub fn build_base_rules(
    files: &dyn PromptFiles,
    resolved: Option<&[AppliedLayer]>,
    plugin_root: &Path,
    data_dir: Option<&Path>,
    provider: &str,
    model: &str,
    omit_tools: &[String],
    allow_tools: Option<&[String]>,
    owner_is_agent: bool,
    bot_mode: bool,
) -> String {
    base_rules_with_layers(files, resolved, plugin_root, data_dir, provider, model, omit_tools, allow_tools, owner_is_agent, bot_mode).0
}

#[allow(clippy::too_many_arguments, reason = "the composition's inputs as its callers hold them")]
pub(super) fn base_rules_with_layers(
    files: &dyn PromptFiles,
    resolved: Option<&[AppliedLayer]>,
    plugin_root: &Path,
    data_dir: Option<&Path>,
    provider: &str,
    model: &str,
    omit_tools: &[String],
    allow_tools: Option<&[String]>,
    owner_is_agent: bool,
    bot_mode: bool,
) -> (String, Vec<LayerSpan>) {
    let mut base = base_before_layers(files, plugin_root, data_dir, provider, model, omit_tools, allow_tools, owner_is_agent, bot_mode);
    let mut layers: Vec<_> = match resolved {
        Some(layers) => layers
            .iter()
            .map(|layer| AppliedLayer { file: layer.file.clone(), general: layer.general, body: omit_tool_routes(&layer.body, omit_tools, allow_tools, false) })
            .collect(),
        None => data_dir.map(|data| applied_prompt_layers(files, data, provider, model, omit_tools, allow_tools)).unwrap_or_default(),
    };
    layers.retain(|layer| !layer.body.is_empty());
    let mut ranges = Vec::new();
    for layer in layers {
        if !base.is_empty() {
            base.push_str(PART_SEPARATOR);
        }
        let start = base.len();
        base.push_str(&layer.body);
        ranges.push(LayerSpan { model_file: (!layer.general).then_some(layer.file), span: start..base.len() });
    }
    (base, ranges)
}

/// The previous route’s prefix for older headers without a recorded composition.
#[allow(clippy::too_many_arguments, reason = "same inputs as build_base_rules")]
fn base_before_layers(
    files: &dyn PromptFiles,
    plugin_root: &Path,
    data_dir: Option<&Path>,
    provider: &str,
    model: &str,
    omit_tools: &[String],
    allow_tools: Option<&[String]>,
    owner_is_agent: bool,
    bot_mode: bool,
) -> String {
    let meta = data_dir.map(|dir| harness_meta_for(files, dir, provider, model)).unwrap_or_default();
    [
        build_shared_tool_content(&meta, files, plugin_root, data_dir, omit_tools, allow_tools, owner_is_agent, bot_mode),
        build_route_rules_content(files, plugin_root, data_dir, provider, model, omit_tools, allow_tools),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(PART_SEPARATOR)
}

/// `buildLeadRoleContent`'s `part`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LeadPart {
    Common,
    Identity,
}

/// `buildLeadRoleContent`: reads the split Lead files with user overlay and `HarnessMeta` disable; `class` (a Lead's or a
/// bot's) picks the `harness.json` tool list whose routes it leaves out.
pub fn build_lead_role_content(
    meta: &HarnessMeta,
    files: &dyn PromptFiles,
    plugin_root: &Path,
    data_dir: Option<&Path>,
    include_lead_brief: bool,
    part: LeadPart,
    class: SessionClass,
) -> String {
    let (role_id, rel) = match part {
        LeadPart::Common => ("lead", LEAD_REL),
        LeadPart::Identity => ("lead-identity", LEAD_IDENTITY_REL),
    };
    let raw = if meta.is_block_disabled("role", role_id) { String::new() } else { read_overlay_optional(files, plugin_root, data_dir, Path::new(rel)) };
    if part == LeadPart::Identity {
        let persona =
            if meta.is_block_disabled("role", "lead-persona") { String::new() } else { builtin_persona(files, plugin_root, data_dir, LEAD_PERSONA_REL) };
        return [raw, persona].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n");
    }
    if raw.is_empty() {
        return String::new();
    }
    omit_tool_routes(&raw, &lead_omit(meta, include_lead_brief, class), None, false)
}

/// The tools whose routes the Lead's role file leaves out.
fn lead_omit(meta: &HarnessMeta, include_lead_brief: bool, class: SessionClass) -> Vec<String> {
    let mut omit: Vec<String> = if include_lead_brief { Vec::new() } else { vec!["agent".to_owned()] };
    extend_with_harness_disabled(&mut omit, meta.disabled_tools_for(class));
    omit
}

/// Mixy's role file (`# Your Role`) with user overlay, its tool-marked blocks kept only for callable tools.
pub fn build_mixy_role_content(
    files: &dyn PromptFiles,
    plugin_root: &Path,
    data_dir: Option<&Path>,
    omit_tools: &[String],
    allow_tools: Option<&[String]>,
    owner_is_agent: bool,
) -> String {
    let meta = data_dir.map(|dir| read_harness_meta_files(files, dir)).unwrap_or_default();
    if meta.is_block_disabled("role", "mixy") {
        return String::new();
    }
    let raw = read_overlay_optional(files, plugin_root, data_dir, Path::new(MIXY_REL));
    let body = omit_tool_routes(&raw, omit_tools, allow_tools, owner_is_agent);
    if body.is_empty() { String::new() } else { format!("# Your Role\n\n{body}") }
}

/// `buildAgentRoleContent`.
pub fn build_agent_role_content(meta: &HarnessMeta, files: &dyn PromptFiles, plugin_root: &Path, data_dir: Option<&Path>) -> String {
    if meta.is_block_disabled("role", "agent") {
        return String::new();
    }
    read_overlay_optional(files, plugin_root, data_dir, Path::new(AGENT_REL))
}

/// Permutes non-empty named role slices across their occupied slots according to `meta.order["role"]`.
/// Entries with `None` id (such as a bot's own dynamic identity line) remain in place.
pub(crate) fn reorder_role_slices(meta: &HarnessMeta, slots: &mut [(Option<&'static str>, String)]) {
    let Some(role_order) = meta.order.get("role").filter(|order| !order.is_empty()) else {
        return;
    };
    let mut positions = Vec::new();
    let mut active = Vec::new();
    for (index, (id, text)) in slots.iter_mut().enumerate() {
        if let Some(id) = *id
            && !text.is_empty()
        {
            positions.push(index);
            active.push((id, std::mem::take(text)));
        }
    }
    let ordered = apply_block_order(active, Some(role_order.as_slice()), |(id, _)| id);
    for (pos, (_, text)) in positions.into_iter().zip(ordered) {
        slots[pos].1 = text;
    }
}

fn push_section(sections: &mut Vec<Value>, id: String, group: &str, label: String, tier: &str, content: &str) {
    if content.is_empty() {
        return;
    }
    sections.push(json!({
        "id": id,
        "group": group,
        "label": label,
        "tier": tier,
        "content": content,
        "chars": content.chars().count(),
    }));
}

/// Serialized tool definitions for `instructions/previewHarness`, split as the request sends them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HarnessPreviewTools {
    pub immediate: Vec<Value>,
    pub deferred: Vec<Value>,
}

/// What `instructions/previewHarness` is read from: the header a new session of the role is seeded with, never stored
/// (`None` for the explorer, whose prompt is its template), and the tool definitions its first request sends.
#[derive(Clone, Debug, Default)]
pub struct HarnessPreviewSession {
    pub header: Option<Header>,
    pub tools: HarnessPreviewTools,
}

/// Whether `role` is a valid target for `instructions/previewHarness`.
pub fn is_valid_preview_role(role: &str) -> bool {
    matches!(role, "lead" | "bot" | "mixy" | "agent" | "explorer")
}

/// The project a preview names, as its instruction slug; `None` when it names none.
pub fn preview_project_slug(project_id: Option<&str>) -> Result<Option<String>, String> {
    project_id
        .map(js_trim)
        .filter(|id| !id.is_empty())
        .map(|raw| project_instruction_slug(raw).ok_or_else(|| format!("invalid project id \"{raw}\"")))
        .transpose()
}

fn preview_tools_json(tools: Option<&HarnessPreviewTools>) -> Value {
    let (immediate, deferred) = tools.map_or((&[][..], &[][..]), |tools| (tools.immediate.as_slice(), tools.deferred.as_slice()));
    json!({ "immediate": immediate, "deferred": deferred })
}

/// Inputs for [`preview_harness_prompt`].
#[derive(Clone, Copy, Debug, Default)]
pub struct HarnessPreviewOptions<'a> {
    pub role: &'a str,
    pub provider: &'a str,
    pub model: &'a str,
    pub project_id: Option<&'a str>,
    /// [`HarnessPreviewSession::header`].
    pub session: Option<&'a Header>,
    pub tools: Option<&'a HarnessPreviewTools>,
}

/// The explorer's preview: its one system prompt, the shipped template rendered or the built-in one.
fn preview_explorer_prompt(
    files: &dyn PromptFiles,
    plugin_root: &Path,
    data_dir: &Path,
    options: &HarnessPreviewOptions<'_>,
    project_slug: Option<String>,
) -> Value {
    let template = build_explorer_prompt_template(files, plugin_root, Some(data_dir));
    let text = if template.is_empty() {
        mixdog_agent::explorer::system_prompt()
    } else {
        mixdog_agent::explorer::render_system_prompt(&template, EXPLORER_MAX_TOOL_ROUNDS)
    };
    let mut sections = Vec::new();
    push_section(&mut sections, "role/explorer".into(), "role", "Explorer".into(), "core", &text);
    json!({
        "role": options.role,
        "provider": options.provider,
        "model": options.model,
        "projectId": project_slug,
        "text": text,
        "totalChars": text.chars().count(),
        "blocks": { "base": "", "stable": "", "core": text, "environment": "", "requestEnd": "" },
        "sections": sections,
        "tailReminders": [],
        "tools": preview_tools_json(options.tools),
    })
}

/// `block` cut at its top-level `# ` headings outside code fences, each part labelled by its heading (`untitled` for
/// text before the first) and without the separator that ends it.
fn heading_sections<'a>(block: &'a str, untitled: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut starts = vec![0];
    let mut fenced = false;
    let mut offset = 0;
    for line in block.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced && offset > 0 && line.starts_with("# ") {
            starts.push(offset);
        }
        offset += line.len();
    }
    starts.push(block.len());
    starts
        .windows(2)
        .filter_map(|pair| {
            let part = block[pair[0]..pair[1]].trim_end().trim_end_matches("---").trim_end();
            let label = part.lines().next().and_then(|line| line.strip_prefix("# ")).map_or(untitled, str::trim);
            (!part.trim().is_empty()).then_some((label, part))
        })
        .collect()
}

/// Builds the `instructions/previewHarness` payload (`text`, `totalChars`, `blocks`, `sections`, `tailReminders`, `tools`)
/// from the session a new thread of the role is seeded with: its system messages as the request sends them, cut at
/// their headings for the sections, and the request-end reminders its sends carry.
pub fn preview_harness_prompt(files: &dyn PromptFiles, plugin_root: &Path, data_dir: &Path, options: &HarnessPreviewOptions<'_>) -> Result<Value, String> {
    let (role, provider, model) = (options.role, options.provider, options.model);
    if !is_valid_preview_role(role) {
        return Err("role must be one of lead, bot, mixy, agent, explorer".into());
    }
    let project_slug = preview_project_slug(options.project_id)?;
    if role == "explorer" {
        return Ok(preview_explorer_prompt(files, plugin_root, data_dir, options, project_slug));
    }
    let header = options.session.ok_or_else(|| format!("no {role} session was seeded for the preview"))?;
    let blocks = SystemBlocks::from_header(header);
    let (base, stable, core, environment) =
        (blocks.base.unwrap_or_default(), blocks.stable.unwrap_or_default(), blocks.core.unwrap_or_default(), blocks.env.unwrap_or_default());
    let mut sections = Vec::new();
    for (group, tier, untitled, block) in [
        ("base", "base", "Base Rules", &base),
        ("stable", "stable", "Stable Context", &stable),
        ("core", "core", "Core", &core),
        ("environment", "core", "Environment", &environment),
    ] {
        for (index, (label, content)) in heading_sections(block, untitled).into_iter().enumerate() {
            push_section(&mut sections, format!("{group}/{index}"), group, label.to_owned(), tier, content);
        }
    }
    // The reminder the session's sends carry (`tail_reminder`): its role and language as the seeded header records them.
    let tail_ctx = super::tail::tail_context(header, || None);
    let tail_rules = super::tail::load_tail_rules_files(files, &plugin_root.join("rules"), data_dir);
    let matched_tail = match_owned_tail_reminders(&tail_ctx, model, &tail_rules);
    for item in &matched_tail {
        push_section(&mut sections, format!("model/{}", item.id), "model", item.label.clone(), "request-end", &item.text);
    }
    let tail_reminders: Vec<Value> = matched_tail.iter().map(|item| json!({ "id": item.id, "label": item.label, "text": item.text })).collect();
    let request_end = format_tail_reminders(&matched_tail).unwrap_or_default();
    let request_end_preview = if request_end.is_empty() { String::new() } else { format!("# Request End\n\n{request_end}") };

    let text = [base.as_str(), stable.as_str(), core.as_str(), environment.as_str(), request_end_preview.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(PART_SEPARATOR);
    Ok(json!({
        "role": role,
        "provider": provider,
        "model": model,
        "projectId": project_slug,
        "text": text,
        "totalChars": text.chars().count(),
        "blocks": { "base": base, "stable": stable, "core": core, "environment": environment, "requestEnd": request_end },
        "sections": sections,
        "tailReminders": tail_reminders,
        "tools": preview_tools_json(options.tools),
    }))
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

/// What a thread's rules (BP1) leave out: the tools it is denied and, in a readonly thread, `worktree`, which `load_tool`
/// refuses there (a destructive tool), so its rule never names an operation the thread cannot reach. The composition
/// and the switch refresh ([`refresh_rule_variants`]) both leave out these.
pub(super) fn rule_omissions(header: &Header, denied: &[String]) -> Vec<String> {
    let mut omit = denied.to_vec();
    if super::surface_host::thread_mode(header) == "readonly" && !omit.iter().any(|name| name == mixdog_tools::git::WORKTREE_TOOL) {
        omit.push(mixdog_tools::git::WORKTREE_TOOL.to_owned());
    }
    omit
}

/// The BP1 of a prompt that the core composed: one with a prompt identity has the composer's base rules there or nothing.
fn composed_base(session: &Value) -> Option<&str> {
    session.get("promptIdentity").filter(|identity| identity.is_object())?;
    session.get(mixdog_core_prompt::prompt::blocks::BASE_KEY)?.as_str()
}

/// `_refreshSessionRuleVariantsForModel`: the BP1 block is the system message that holds the previous route's shared
/// and route rules, alone or followed by prompt layers. With a recorded composition ([`composed_base`]), even changes
/// to shared rules or model switches cannot hide the previous block. It is replaced by the new route's variant, its route
/// rules and the prompt layers of `data_dir` included; a custom prompt without that block, and a same-variant switch,
/// are left alone. Whether a message was replaced.
#[allow(clippy::too_many_arguments, reason = "the previous route and the new route’s rule inputs")]
pub fn refresh_rule_variants(
    session: &mut Value,
    resolved: Option<&[AppliedLayer]>,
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
        .filter(|_| !owner_is_agent || policy.hidden_agent(agent.as_deref()) || agent.as_deref().is_some_and(|id| id.contains(':')))
        .map(|a| a.iter().map(lowered).collect());
    let text = |key: &str| session.get(key).filter(|v| truthy_text(Some(v))).map(mixdog_js::value_to_string).unwrap_or_default();
    let (provider, model) = (text("provider"), text("model"));
    let previous_provider = previous_provider.map_or_else(|| provider.clone(), str::to_owned);
    let omit = |model: &str| -> Vec<String> { deny.iter().cloned().chain(std::iter::once(unused_model_edit_tool_name(model).to_owned())).collect() };
    let bot_mode = !owner_is_agent && session.as_object().is_some_and(|header| session_mode_of(header) == "agent");
    let previous =
        base_before_layers(files, plugin_root, data_dir, &previous_provider, previous_model, &omit(previous_model), allow.as_deref(), owner_is_agent, bot_mode);
    let composed = composed_base(session).filter(|_| previous_provider != provider || previous_model != model).map(str::to_owned);
    if previous.is_empty() && composed.is_none() {
        return false;
    }
    let next = build_base_rules(files, resolved, plugin_root, data_dir, &provider, &model, &omit(&model), allow.as_deref(), owner_is_agent, bot_mode);
    // Identity, workflow and Lead now precede the route rules. Older prompts stored them in a different block.
    let prefix = session.pointer("/promptIdentity/basePrefixBytes").and_then(Value::as_u64).and_then(|len| composed.as_deref()?.get(..len as usize));
    let next = match prefix {
        Some(prefix) if !next.is_empty() => format!("{prefix}{PART_SEPARATOR}{next}"),
        Some(prefix) => prefix.to_owned(),
        None => next,
    };
    let begins_as_previous =
        |content: &str| !previous.is_empty() && content.strip_prefix(previous.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with(PART_SEPARATOR));
    let composed_for_previous = |content: &str| content != next && (composed.as_deref() == Some(content) || begins_as_previous(content));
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
pub(super) mod tests {
    use mixdog_core_prompt::prompt::source_files::LiveFiles;
    use serde_json::json;

    use super::*;

    /// Mixy's rule edited under `agent-mode/`, its backup and a legacy profile body all survive the upgrade whichever
    /// of the agent-store (body) and shared-rule (folder) migrations runs first.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_agent_mode_mixy_edit_survives_both_migrations_in_either_order() {
        use mixdog_core_agents::agents::store_migration::MixyBodyReport;
        use mixdog_core_agents::agents::store_migration::migrate_mixy_agent_body;
        use mixdog_core_domains::domains::instructions::migrate_shared_rules;
        let write = |path: &Path, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        for body_first in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let (data, shipped) = (root.path().join("data"), root.path().join("shipped"));
            write(&shipped.join("rules/bot-mode/MIXY.md"), "- Shipped rule.\n");
            write(&data.join("rules/agent-mode/MIXY.md"), "- Custom rule.\n");
            write(&data.join("rules/agent-mode/MIXY.md.bak"), "- Older custom rule.\n");
            write(&data.join("bots/migration.json"), "{\"version\":1,\"bots\":[]}\n");
            write(&data.join("bots/mixy/AGENT.md"), "- Extra profile note.\n");
            let tokens = mixdog_rt::testing::tokens();
            let cancel = mixdog_rt::CancellationToken::new();
            let body = || {
                let (d, s) = (data.clone(), shipped.clone());
                mixdog_core_base::support::on_lane(tokens.durability_io, &cancel, move |lane| migrate_mixy_agent_body(lane, &d, &s))
            };
            let report = if body_first {
                let report = body().await.unwrap();
                migrate_shared_rules(data.clone(), &tokens).await.unwrap();
                report
            } else {
                migrate_shared_rules(data.clone(), &tokens).await.unwrap();
                body().await.unwrap()
            };
            assert_eq!(report, MixyBodyReport { migrated: true, failed: false }, "body first: {body_first}");
            assert_eq!(
                std::fs::read_to_string(data.join("rules/bot-mode/MIXY.md")).unwrap(),
                "- Custom rule.\n\n- Extra profile note.\n",
                "body first: {body_first}"
            );
            assert!(data.join("rules/bot-mode/MIXY.md.bak").is_file(), "body first: {body_first}");
            assert!(!data.join("rules/agent-mode/MIXY.md").exists() && !data.join("rules/agent-mode/MIXY.md.bak").exists());
            assert!(!data.join("bots/mixy/AGENT.md").exists());
        }
    }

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

    /// Built-in agents keep their own AGENT.md and PERSONA.md: the Lead's persona follows its identity, Explore's
    /// follows its template, and a fixed-prompt agent reads only the user's files.
    #[test]
    fn builtin_agents_read_their_own_persona_and_instructions() {
        let dir = tempfile::tempdir().unwrap();
        let plugin = dir.path().join("plugin");
        let data = dir.path().join("data");
        std::fs::create_dir_all(plugin.join("rules/lead")).unwrap();
        std::fs::create_dir_all(plugin.join("rules/agent")).unwrap();
        std::fs::create_dir_all(data.join("rules/lead")).unwrap();
        std::fs::create_dir_all(data.join("rules/agent")).unwrap();
        std::fs::write(plugin.join("rules/lead/identity.md"), "You are Coy.\n").unwrap();
        std::fs::write(plugin.join("rules/agent/EXPLORER.md"), "Explore read-only.\n").unwrap();
        assert_eq!(
            build_lead_role_content(
                &read_harness_meta_files(&LiveFiles, &data),
                &LiveFiles,
                &plugin,
                Some(&data),
                true,
                LeadPart::Identity,
                SessionClass::Lead
            ),
            "You are Coy."
        );
        assert_eq!(build_explorer_prompt_template(&LiveFiles, &plugin, Some(&data)), "Explore read-only.");
        assert_eq!(builtin_agent_user_text(&LiveFiles, &data, MAINTAINER_REL, MAINTAINER_PERSONA_REL), (String::new(), String::new()));

        std::fs::write(data.join("rules/lead/PERSONA.md"), "Warm and brief.\n").unwrap();
        std::fs::write(data.join("rules/agent/EXPLORER_PERSONA.md"), "Terse.\n").unwrap();
        std::fs::write(data.join("rules/agent/MAINTAINER.md"), "Flag billing errors.\n").unwrap();
        let identity = build_lead_role_content(
            &read_harness_meta_files(&LiveFiles, &data),
            &LiveFiles,
            &plugin,
            Some(&data),
            true,
            LeadPart::Identity,
            SessionClass::Lead,
        );
        assert!(identity.starts_with("You are Coy.\n\n## Persona\n"), "{identity}");
        assert!(identity.ends_with("Warm and brief."), "{identity}");
        let explorer = build_explorer_prompt_template(&LiveFiles, &plugin, Some(&data));
        assert!(explorer.starts_with("Explore read-only.\n\n## Persona\n") && explorer.ends_with("Terse."), "{explorer}");
        assert_eq!(builtin_agent_user_text(&LiveFiles, &data, MAINTAINER_REL, MAINTAINER_PERSONA_REL), ("Flag billing errors.".to_owned(), String::new()));

        std::fs::write(data.join("harness.json"), r#"{"disabledBlocks":["role/lead-persona"]}"#).unwrap();
        assert_eq!(
            build_lead_role_content(
                &read_harness_meta_files(&LiveFiles, &data),
                &LiveFiles,
                &plugin,
                Some(&data),
                true,
                LeadPart::Identity,
                SessionClass::Lead
            ),
            "You are Coy."
        );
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
        build_base_rules(files, None, Path::new("/plugin"), data_dir.map(Path::new), provider, model, &[], None, false, false)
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

    pub(in crate::run_host) async fn instruction_service(dir: &Path) -> std::sync::Arc<mixdog_core_domains::domains::instructions::InstructionsService> {
        use async_trait::async_trait;
        use mixdog_core_base::support::testing::scopes;
        use mixdog_core_config::tool_modules::ToolModulesError;
        use mixdog_core_domains::domains::instructions::{
            HarnessPreview, HarnessPreviewRequest, InstructionFilesMode, InstructionPaths, InstructionsChanged, InstructionsService,
        };
        use std::sync::Arc;

        struct Hooks;
        #[async_trait]
        impl InstructionsChanged for Hooks {
            async fn changed(&self) {}
        }
        #[async_trait]
        impl InstructionFilesMode for Hooks {
            async fn current(&self) -> Value {
                Value::Null
            }
            async fn set(&self, _: &str) -> Result<Value, ToolModulesError> {
                Ok(Value::Null)
            }
        }
        #[async_trait]
        impl HarnessPreview for Hooks {
            async fn preview(&self, _: HarnessPreviewRequest) -> Result<Value, String> {
                Ok(Value::Null)
            }
        }

        let paths = InstructionPaths {
            data_dir: dir.into(),
            shipped_rules: dir.join("rules"),
            shipped_orchestration: dir.join("orchestration"),
            shipped_output_styles: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../src/output-styles"),
        };
        let tokens = mixdog_rt::testing::tokens();
        let lanes = mixdog_core_config::config::ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
        let publisher = Arc::new(mixdog_core_api::mock::MockStatePublisher::default());
        let (config, _) = mixdog_core_config::config::Config::open(dir.join("mixdog-config.json"), publisher, lanes).await.unwrap();
        InstructionsService::new(paths, config, Arc::new(Hooks), Arc::new(Hooks), Arc::new(Hooks), scopes(dir, "instructions").await, &tokens)
    }

    #[tokio::test]
    async fn saved_layers_and_the_match_request_agree_with_the_live_prompt() {
        use mixdog_core_base::support::testing::{request, value, with_op};
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let service = instruction_service(dir).await;
        let mut selectors = json!({"families":["claude"],"models":["Claude-Opus-*"],"providers":["custom"]});
        let mut input = selectors.clone();
        input["id"] = json!("example");
        input["enabled"] = json!(true);
        input["body"] = json!("# Notes\nBe brief.");
        let save = |input: &Value, op| value(&*service, request("instructions/savePromptLayer", with_op(json!({"input":input}), op), Some(op)));
        let saved = save(&input, 1).await.unwrap();
        let routes = [("custom", "anthropic/claude-opus-4"), ("other", "claude-opus-4"), ("custom", "claude-sonnet-4"), ("custom", "gpt-5")];
        selectors["candidates"] = json!(routes.map(|(provider, model)| json!({"provider":provider,"model":model})));
        let result = value(&*service, request("instructions/matchPromptLayer", selectors, None)).await.unwrap();
        assert_eq!(result["matches"], json!([true, false, false, false]));
        for (i, (provider, model)) in routes.into_iter().enumerate() {
            let applied = applied_prompt_layers(&LiveFiles, dir, provider, model, &[], None);
            assert_eq!(result["matches"][i], !applied.is_empty());
            if let Some(layer) = applied.first() {
                assert_eq!(layer.body, "# Notes\nBe brief.");
            }
        }
        input["enabled"] = json!(false);
        input["expectedRevision"] = saved["revision"].clone();
        save(&input, 2).await.unwrap();
        assert!(applied_prompt_layers(&LiveFiles, dir, "custom", "claude-opus-4", &[], None).is_empty());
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
        assert!(!read.asked.into_inner().iter().any(|question| question.starts_with("read /data/prompt-layers/")), "a special file is never opened");
    }

    /// A layer's `<!-- tools: … -->` blocks are kept or dropped as a route rule's are.
    #[test]
    fn a_layer_drops_the_blocks_of_tools_the_session_may_not_call() {
        let files = MemoryFiles::of(&[("/data/prompt-layers/tools.md", "<!-- tools: worktree -->\n- Use the worktree tool.\n\n- Always said.")]);
        let layer = |omit: &[&str], allow: Option<&[&str]>| {
            let omit: Vec<String> = omit.iter().map(|name| (*name).to_owned()).collect();
            let allow: Option<Vec<String>> = allow.map(|names| names.iter().map(|name| (*name).to_owned()).collect());
            build_base_rules(&files, None, Path::new("/plugin"), Some(Path::new("/data")), "openai", "gpt-5", &omit, allow.as_deref(), false, false)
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

    #[test]
    fn family_switches_are_overridden_by_model_then_file_order() {
        let files = MemoryFiles::of(&[
            ("/plugin/rules/shared/tools.md", "Tools."),
            ("/plugin/rules/shared/format.md", "Format."),
            ("/data/harness.json", r#"{"disabledBlocks":["shared/format"],"disabledTools":["read"]}"#),
            ("/data/prompt-layers/all.md", "---\nbase-off: shared/tools\n---\nAll."),
            ("/data/prompt-layers/rare.md", "---\nenabled: false\nplugins: rare\n---\nRare."),
            ("/data/prompt-layers/z.md", "---\nfamilies: gpt\nbase-off: [shared/tools, layer/all]\nbase-on: [shared/format, layer/rare]\n---"),
            ("/data/prompt-layers/a.md", "---\nmodels: gpt-5*\nbase-on: shared/tools\n---"),
            ("/data/prompt-layers/b.md", "---\nmodels: gpt-5-1\nbase-on: shared/tools\nbase-off: shared/tools\n---"),
            ("/data/prompt-layers/none.md", "---\nmodels: []\nbase-off: [shared/format, shared/tools]\n---"),
            ("/data/prompt-layers/off.md", "---\nmodels: *\nenabled: false\nbase-off: [shared/format, shared/tools]\n---"),
        ]);
        let base = |model| base_rules(&files, Some("/data"), "p", model).split(PART_SEPARATOR).map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(base("claude-sonnet"), ["Tools.", "All."]);
        assert_eq!(base("gpt-4"), ["Format.", "Rare."]);
        assert_eq!(base("gpt-5"), ["Format.\n\nTools.", "Rare."]);
        assert_eq!(base("gpt-5-1"), ["Format.", "Rare."]);
        let layers = PromptLayers::read(&files, Path::new("/data"));
        assert_eq!(layers.plugins.withheld("p", "gpt-4"), ["rare"]);
        assert_eq!(layers.harness_meta_for("p", "gpt-4").disabled_tools, ["read"]);
    }

    /// A shared rule overridden by the user, and a GPT and a Claude layer.
    fn switching(gpt_layer: &str) -> MemoryFiles {
        MemoryFiles::of(&[
            ("/plugin/rules/shared/10-tools.md", "# Original tools"),
            ("/data/rules/shared/10-tools.md", "# Tools\n\n<!-- tools: worktree -->\n- Use the worktree tool.\n\n- Shared rule."),
            ("/data/prompt-layers/20-claude.md", "---\nfamilies: [claude]\n---\n- Claude layer."),
            ("/data/prompt-layers/30-gpt.md", gpt_layer),
        ])
    }

    /// BP1 as the composition gives it, with `omit` left out besides the edit tool the model does not call.
    fn composed(files: &dyn PromptFiles, provider: &str, model: &str, omit: &[&str]) -> String {
        let omit: Vec<String> = omit.iter().map(|name| (*name).to_owned()).chain([unused_model_edit_tool_name(model).to_owned()]).collect();
        build_base_rules(files, None, Path::new("/plugin"), Some(Path::new("/data")), provider, model, &omit, None, false, false)
    }

    /// A thread on GPT-5 switched to Claude Opus: whether the refresh replaced BP1, and BP1 after it.
    fn switched_to_claude(files: &dyn PromptFiles, header: Value, stored: &str) -> (bool, String) {
        let mut session = header;
        session["provider"] = json!("anthropic");
        session["model"] = json!("claude-opus-5-5");
        session["messages"] = json!([{ "role": "system", "content": stored }]);
        let replaced = refresh_rule_variants(&mut session, None, files, Path::new("/plugin"), Some(Path::new("/data")), "gpt-5", Some("openai"), &NoPolicy);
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

    /// A shared rule edited after the prompt was composed does not hide BP1 either, where the header says who composed it.
    #[test]
    fn a_switch_replaces_bp1_after_a_shared_rule_was_edited() {
        let layer = "---\nfamilies: [gpt]\n---\n- GPT layer.";
        let stored = composed(&switching(layer), "openai", "gpt-5", &[]);
        let mut files = switching(layer);
        files.files.insert(PathBuf::from("/data/rules/shared/10-tools.md"), "# Tools\n\n- Shared rule, edited.".to_owned());
        let identified = |base: &str| json!({ "promptIdentity": { "systemPrompt": "" }, "promptBase": base });
        let (replaced, bp1) = switched_to_claude(&files, identified(&stored), &stored);
        assert!(replaced);
        assert_eq!(bp1, composed(&files, "anthropic", "claude-opus-5-5", &[]));
        assert!(bp1.contains("Shared rule, edited.") && bp1.contains("- Claude layer.") && !bp1.contains("GPT layer"), "{bp1}");
        assert!(!switched_to_claude(&files, json!({}), &stored).0, "nothing says that the core composed this one");
        // The first message is not BP1 where the prompt has none.
        assert_eq!(switched_to_claude(&files, json!({ "promptIdentity": {} }), "Skills."), (false, "Skills.".to_owned()));
        // Another effort, not another model: the prompt that the provider holds stays as it is.
        let mut session = identified(&stored);
        session["provider"] = json!("openai");
        session["model"] = json!("gpt-5");
        session["messages"] = json!([{ "role": "system", "content": stored }]);
        assert!(!refresh_rule_variants(&mut session, None, &files, Path::new("/plugin"), Some(Path::new("/data")), "gpt-5", Some("openai"), &NoPolicy));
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
