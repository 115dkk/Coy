use std::path::Path;
use std::path::PathBuf;
use std::sync::LazyLock;

use mixdog_core_prompt::prompt::source_files::PromptFiles;
use mixdog_js::JsRegex;
use serde_json::Value;

use super::rules::{harness_meta_for, read_harness_meta_files, read_optional, read_switch_files, strip_frontmatter};
use mixdog_core_config::config::PROFILE_EXPERIENCE_LEVELS;
use mixdog_core_config::config::PROFILE_LANGUAGES;
use mixdog_core_config::config::harness::decode_file;
use mixdog_core_config::config::normalize_profile;
use mixdog_core_config::config::output_style::Catalog;

const EXPERIENCE_PROMPTS: [(&str, &str); 4] = [
    ("beginner", "Assume no development background; briefly explain only the terms and prerequisites needed to understand the answer."),
    ("vibe-coder", "Lead with what the result does and how to use it; briefly unpack implementation jargon when it is needed for understanding."),
    ("junior", "Assume basic development knowledge; make otherwise implicit connections clear when they are needed for easy understanding."),
    (
        "expert",
        "Do not unnecessarily unpack familiar basics, but preserve the explanations needed for accurate understanding and judgment. Use familiar technical terminology naturally.",
    ),
];

static LOCALE_SPLIT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r"[-_]", ""));

/// Where the Lead's prompt parts read from. `config` is the runtime's in-memory config (adopted at
/// once; the disk copy trails it); without it `mixdog-config.json` in `data_dir` is read.
pub struct LeadPaths<'a> {
    pub plugin_root: &'a Path,
    pub data_dir: &'a Path,
    pub config: Option<&'a Value>,
    pub route: Option<(&'a str, &'a str)>,
    pub files: &'a dyn PromptFiles,
}

/// The in-memory config `readUnifiedConfig` takes; `None` reads `mixdog-config.json`.
fn given_config<'a>(paths: &LeadPaths<'a>) -> Option<&'a Value> {
    paths.config.filter(|c| c.is_object() || c.is_array())
}

fn config_file(paths: &LeadPaths) -> PathBuf {
    paths.data_dir.join("mixdog-config.json")
}

/// `readUnifiedConfig`.
fn unified_config(paths: &LeadPaths) -> Value {
    if let Some(config) = given_config(paths) {
        return config.clone();
    }
    // A profile title a phone sent cut inside an emoji is stored by Node with half of it: U+FFFD here.
    let parsed = paths
        .files
        .read(&config_file(paths))
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|t| serde_json::from_str::<Value>(&mixdog_js::json_well_formed_str(&t)).ok());
    parsed.filter(|v| v.is_object()).unwrap_or_else(|| serde_json::json!({}))
}

/// `readAgentConfig`.
fn agent_config(paths: &LeadPaths) -> Value {
    let unified = unified_config(paths);
    match unified.get("agent") {
        Some(agent) if agent.is_object() => agent.clone(),
        _ => unified,
    }
}

/// The style folders, shipped first.
fn style_dirs(paths: &LeadPaths) -> [PathBuf; 2] {
    [paths.plugin_root.join("output-styles"), paths.data_dir.join("output-styles")]
}

fn style_names(files: &dyn PromptFiles, dir: &Path) -> Vec<String> {
    files.entries(dir).unwrap_or_default().into_iter().filter(|e| e.kind.is_some_and(|kind| kind.file)).filter_map(|e| e.name.into_string().ok()).collect()
}

/// Reads, through `paths.files`, the files the Lead parts below ask for: the config file when none is given, the
/// shipped shared format, and with the output style (`include_output_style`) the style folders.
pub fn read_lead_files(paths: &LeadPaths, include_output_style: bool) {
    if given_config(paths).is_none() {
        paths.files.read(&config_file(paths));
    }
    paths.files.read(&shipped_common(paths));
    if include_output_style {
        read_switch_files(paths.files, paths.data_dir);
        for dir in style_dirs(paths) {
            for name in style_names(paths.files, &dir).into_iter().filter(|name| name.to_lowercase().ends_with(".md")) {
                paths.files.read(&dir.join(name));
            }
            paths.files.read(&dir.join("common.md"));
        }
    }
}

fn shipped_common(paths: &LeadPaths) -> PathBuf {
    paths.plugin_root.join("output-styles").join("common.md")
}

/// The user's copy of the shared format, `(path, text)`; `None` for one that is absent, empty or unusable.
pub(super) fn user_common(paths: &LeadPaths) -> Option<(PathBuf, String)> {
    let path = paths.data_dir.join("output-styles").join("common.md");
    let text = strip_frontmatter(mixdog_js::js_trim(&decode_file(&paths.files.read(&path)?).ok()?));
    (!text.is_empty()).then_some((path, text))
}

struct Resolved {
    section: String,
    common: String,
}

fn resolve_output_style(paths: &LeadPaths) -> Option<Resolved> {
    let meta = match paths.route {
        Some((provider, model)) => harness_meta_for(paths.files, paths.data_dir, provider, model),
        None => read_harness_meta_files(paths.files, paths.data_dir),
    };
    if meta.is_block_disabled("outputStyle", "chosen") {
        return None;
    }
    let dirs = style_dirs(paths);
    let catalog = Catalog::read(dirs.each_ref().map(PathBuf::as_path), |dir| style_names(paths.files, dir), |path| decode_file(&paths.files.read(path)?).ok());
    let style = catalog.chosen(unified_config(paths).get("outputStyle"))?;
    let section = format!("# Output Style: {}\n\n{}", style.label(), style.body(&catalog));
    Some(Resolved { section, common: style.common(&catalog).to_owned() })
}

fn language_prompt_of(id: &str) -> Option<&'static str> {
    let key = if id.is_empty() { "system" } else { id };
    PROFILE_LANGUAGES.iter().find(|(i, ..)| *i == key).unwrap_or(&PROFILE_LANGUAGES[0]).2
}

/// `Intl.Locale(tag)`'s language, script and region for a well-formed BCP 47 tag.
fn parse_locale(tag: &str) -> Option<(String, Option<String>, Option<String>)> {
    let parts: Vec<&str> = tag.split('-').collect();
    let alpha = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphabetic());
    let language = parts[0];
    if !(alpha(language) && matches!(language.len(), 2 | 3 | 5..=8)) {
        return None;
    }
    let mut rest = &parts[1..];
    let mut script = None;
    let mut region = None;
    if let Some(s) = rest.first().filter(|s| s.len() == 4 && alpha(s)) {
        let lower = s.to_lowercase();
        script = Some(lower[..1].to_uppercase() + &lower[1..]);
        rest = &rest[1..];
    }
    if let Some(r) = rest.first().filter(|r| (r.len() == 2 && alpha(r)) || (r.len() == 3 && r.bytes().all(|b| b.is_ascii_digit()))) {
        region = Some(r.to_uppercase());
        rest = &rest[1..];
    }
    rest.iter().all(|s| (1..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| (language.to_lowercase(), script, region))
}

/// `systemLocaleId`: the profile language a system locale maps to, `None` when it has no prompt.
fn system_locale_id(locale: &str) -> Option<String> {
    let parsed = parse_locale(locale);
    let language = match &parsed {
        Some((language, ..)) => language.clone(),
        None => LOCALE_SPLIT.find(locale).map_or(locale, |r| &locale[..r.start]).to_owned(),
    };
    let id = if language == "zh" {
        let (script, region) = parsed.as_ref().map_or((None, None), |(_, s, r)| (s.as_deref(), r.as_deref()));
        if script == Some("Hant") || matches!(region, Some("HK" | "MO" | "TW")) { "zh-Hant".to_owned() } else { "zh-Hans".to_owned() }
    } else {
        language
    };
    language_prompt_of(&id).is_some().then_some(id)
}

/// The profile language of a macOS preferred language. Unlike a system locale, `zh-Hans-HK` is common there: the script decides before the region.
fn preferred_language_id(tag: &str) -> Option<String> {
    match parse_locale(tag) {
        Some((language, Some(script), _)) if language == "zh" && script == "Hans" => Some("zh-Hans".to_owned()),
        _ => system_locale_id(tag),
    }
}

fn response_locale_from(locale: String, locale_is_set: bool, preferred: impl FnOnce() -> Vec<String>) -> String {
    if locale_is_set {
        return locale;
    }
    preferred().iter().find_map(|tag| preferred_language_id(tag)).unwrap_or(locale)
}

static RESPONSE_LOCALE: LazyLock<String> =
    LazyLock::new(|| response_locale_from(mixdog_js::default_locale_tag(), mixdog_js::default_locale_is_set(), mixdog_js::preferred_languages));

/// The locale the `system` response language stands for. macOS starts apps from Finder, the Dock and at login
/// without a locale; the user's preferred languages answer then. Read once, as the default locale is.
pub fn response_locale() -> &'static str {
    &RESPONSE_LOCALE
}

struct LanguagePrompt {
    id: String,
    prompt: &'static str,
}

/// `profileLanguagePrompt`: `system_locale` is [`response_locale`].
fn profile_language_prompt(language: &str, system_locale: &str) -> Option<LanguagePrompt> {
    if language != "system" {
        return language_prompt_of(language).map(|prompt| LanguagePrompt { id: language.to_owned(), prompt });
    }
    let id = system_locale_id(system_locale)?;
    let prompt = language_prompt_of(&id)?;
    Some(LanguagePrompt { id, prompt })
}

fn profile_of(paths: &LeadPaths) -> serde_json::Map<String, Value> {
    normalize_profile(agent_config(paths).get("profile"))
}

fn build_profile_preferences(paths: &LeadPaths, styled: bool) -> String {
    let profile = profile_of(paths);
    let mut lines = Vec::new();
    let title = profile.get("title").and_then(Value::as_str).unwrap_or_default();
    if !title.is_empty() {
        lines.push(format!("- Address the user as \"{title}\"; omit the title from routine progress updates and pre-tool preambles."));
    }
    let level = profile.get("experienceLevel").and_then(Value::as_str).unwrap_or_default();
    if let Some((id, label)) = PROFILE_EXPERIENCE_LEVELS.iter().find(|(id, _)| *id == level) {
        let prompt = EXPERIENCE_PROMPTS.iter().find(|(i, _)| i == id).map_or("", |(_, p)| *p);
        let depth = if styled { " Output style controls information depth." } else { "" };
        lines.push(format!("- Development experience: {label}. {prompt}{depth}"));
    }
    // No configured preference means no section: a bare heading would ship an empty block.
    if lines.is_empty() { String::new() } else { format!("# Profile Preferences\n\n{}", lines.join("\n")) }
}

fn build_language_section(paths: &LeadPaths, styled: bool, shared_format_active: bool, system_locale: &str) -> String {
    let profile = profile_of(paths);
    let Some(language) = profile_language_prompt(profile.get("language").and_then(Value::as_str).unwrap_or("system"), system_locale) else {
        return String::new();
    };
    let priority = if styled { " It overrides output style." } else { "" };
    let mut lines = vec![
        format!(
            "- Write all user-facing text in {}, including short progress lines before tool calls or waits; this sets the language only, not how often to write.{priority}",
            language.prompt
        ),
        "- Your thinking, instructions, tool results, runtime/system tags and earlier replies do not change this language. Code comments follow the file's existing language.".to_owned(),
    ];
    // English output has nothing to mistranslate, so the translation guards would be dead text.
    if language.prompt != "English" {
        lines.push("- Write as a fluent native speaker would, in native word order and idiom; never mirror English structure.".to_owned());
        if !shared_format_active {
            lines.push("- Keep identifiers, paths, commands, API names, product names, and exact errors verbatim.".to_owned());
        }
        lines.push("- Call a technical term what native-speaking developers already call it, loanwords in the native script, and never translate one literally. Say everything else in plain native words, without inserted English. Explain a term only if the reader may not know it.".to_owned());
    }
    format!("# Language\n\n{}", lines.join("\n"))
}

/// `buildLeadMetaContent`: the profile preferences, then the selected output style.
pub fn build_lead_meta_content(paths: &LeadPaths, include_output_style: bool) -> String {
    let mut parts = Vec::new();
    let style = if include_output_style { resolve_output_style(paths) } else { None };
    let preferences = build_profile_preferences(paths, style.is_some());
    if !preferences.is_empty() {
        parts.push(preferences);
    }
    // The response-language section closes the session environment block instead.
    if let Some(style) = style {
        parts.push(style.section);
    }
    parts.join("\n\n")
}

/// `buildLeadLanguageContent`: the closing part of the session-environment block.
pub fn build_lead_language_content(paths: &LeadPaths, include_output_style: bool, system_locale: &str) -> String {
    let resolved = if include_output_style { resolve_output_style(paths) } else { None };
    // Only the shipped partial is known to keep literals verbatim; a user override may not.
    let shipped = strip_frontmatter(&read_optional(paths.files, &shipped_common(paths)));
    let active = !shipped.is_empty() && resolved.as_ref().is_some_and(|r| r.common == shipped);
    build_language_section(paths, resolved.is_some(), active, system_locale)
}

/// `buildLeadLanguage`: the configured response language as `(id, name)`.
pub fn build_lead_language(paths: &LeadPaths, system_locale: &str) -> Option<(String, String)> {
    let profile = profile_of(paths);
    let language = profile_language_prompt(profile.get("language").and_then(Value::as_str).unwrap_or("system"), system_locale)?;
    Some((language.id, language.prompt.to_owned()))
}

#[cfg(test)]
mod tests;
