/// What a text names its models by. `None`: whatever the model is. An empty list is for none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scope {
    pub families: Option<Vec<String>>,
    pub models: Option<Vec<String>>,
    /// Only a hand writes them.
    pub providers: Option<Vec<String>>,
}

/// A family as its vendor writes it.
pub fn family_name(family: &str) -> &str {
    match family {
        "claude" => "Claude",
        "gpt" => "GPT",
        "gemini" => "Gemini",
        "gemma" => "Gemma",
        "grok" => "Grok",
        "deepseek" => "DeepSeek",
        "qwen" => "Qwen",
        "glm" => "GLM",
        "kimi" => "Kimi",
        "mistral" => "Mistral",
        "llama" => "Llama",
        other => other,
    }
}

/// What a field of model names holds: one a line. `None` for none.
pub fn listed(text: &str) -> Option<Vec<String>> {
    let names: Vec<String> = text.split(['\n', ',']).map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned).collect();
    (!names.is_empty()).then_some(names)
}
