//! The model family of a model id (ADR 0011): the vendor line the id belongs to (`claude`, `gpt`, `gemini`, ...),
//! whichever provider route serves it. A user's prompt layers match it with their `families:` key
//! (`rules::applied_prompt_layers`).

/// Each family and the lower-case id prefixes that name it.
const FAMILIES: &[(&str, &[&str])] = &[
    ("claude", &["claude"]),
    ("gpt", &["gpt", "chatgpt", "o1", "o3", "o4", "o5", "codex"]),
    ("gemini", &["gemini"]),
    ("gemma", &["gemma"]),
    ("grok", &["grok"]),
    ("deepseek", &["deepseek"]),
    ("qwen", &["qwen", "qwq"]),
    ("glm", &["glm"]),
    ("kimi", &["kimi", "moonshot"]),
    ("mistral", &["mistral", "codestral", "devstral", "magistral", "ministral", "mixtral", "pixtral"]),
    ("llama", &["llama", "codellama"]),
];

/// Family names in the order shown in the layer editor.
pub fn families() -> impl Iterator<Item = &'static str> {
    FAMILIES.iter().map(|(name, _)| *name)
}

/// The family `model` belongs to, `None` for an id no family names (a custom route's own model, say). Case-insensitive,
/// read from the id's last `/` segment (`openrouter/anthropic/claude-sonnet-4-5`); a vendor or region prefix written
/// before the family with `.` or `:` is passed over (Bedrock's `us.anthropic.claude-opus-5-5`).
pub fn model_family(model: &str) -> Option<&'static str> {
    let id = model.trim().to_lowercase();
    let leaf = id.rsplit('/').next().unwrap_or_default();
    leaf.split(['.', ':']).find_map(token_family)
}

fn token_family(token: &str) -> Option<&'static str> {
    FAMILIES.iter().find(|(_, prefixes)| prefixes.iter().any(|prefix| names(token, prefix))).map(|(family, _)| *family)
}

/// Whether `token` starts with `prefix` and the prefix ends there: before a character that is not a letter, and, for a
/// prefix that ends in a digit, not a digit either. `o3-mini` and `qwen2` are named by `o3` and `qwen`;
/// `omni-moderation`, `claudette` and `o10` by nothing (`o10` is not `o1`).
fn names(token: &str, prefix: &str) -> bool {
    let ends_in_digit = prefix.ends_with(|c: char| c.is_ascii_digit());
    token.strip_prefix(prefix).is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphabetic() || (ends_in_digit && c.is_ascii_digit())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_id_names_its_vendor_line_whatever_route_serves_it() {
        for (id, family) in [
            ("claude-opus-5-5", "claude"),
            ("Claude-Sonnet-4-5", "claude"),
            ("us.anthropic.claude-opus-5-5", "claude"),
            ("anthropic.claude-3-5-sonnet-20241022-v2:0", "claude"),
            ("openrouter/anthropic/claude-sonnet-4.5", "claude"),
            ("gpt-5", "gpt"),
            ("gpt-4.1-mini", "gpt"),
            ("o3", "gpt"),
            ("o4-mini", "gpt"),
            ("codex-mini-latest", "gpt"),
            ("openai.gpt-oss-120b-1:0", "gpt"),
            ("gemini-2.5-pro", "gemini"),
            ("google/gemini-3-pro-preview", "gemini"),
            ("gemma3:27b", "gemma"),
            ("x-ai/grok-4", "grok"),
            ("deepseek-reasoner", "deepseek"),
            ("us.deepseek.r1-v1:0", "deepseek"),
            ("qwen2.5-coder:32b", "qwen"),
            ("qwq-32b", "qwen"),
            ("z-ai/glm-4.6", "glm"),
            ("moonshotai/kimi-k2-0905", "kimi"),
            ("codestral-latest", "mistral"),
            ("mistral.mistral-large-2407-v1:0", "mistral"),
            ("meta-llama/llama-3.3-70b-instruct", "llama"),
            ("llama3.1:8b", "llama"),
        ] {
            assert_eq!(model_family(id), Some(family), "{id}");
        }
    }

    /// A custom route's own model id, and ids that only start like a family's prefix, belong to no family.
    #[test]
    fn an_id_no_family_names_has_none() {
        for id in ["acme-coder-7b", "my-route/local-model", "claudette-7b", "omni-moderation-latest", "o3x", "o10", "o30-custom", "gptx-1", "geminis", ""] {
            assert_eq!(model_family(id), None, "{id}");
        }
    }
}
