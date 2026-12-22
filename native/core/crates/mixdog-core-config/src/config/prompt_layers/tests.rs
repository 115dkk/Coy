use super::*;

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

#[test]
fn only_true_or_an_absent_enabled_key_turns_a_layer_on() {
    for (field, on) in [
        ("other: yes", true),
        ("Enabled: TrUe", true),
        ("enabled:", false),
        ("enabled: false", false),
        ("enabled: 1", false),
        ("enabled: 'true'", false),
        ("enabled:\n- true", false),
        ("enabled: true\nenabled: no", false),
    ] {
        let layer = keys(field);
        assert_eq!(layer.enabled, on, "{field}");
        assert_eq!(layer.apply("local", "unknown"), on, "{field}");
    }
}

#[test]
fn serialization_preserves_unknown_lines_and_removes_only_owned_lists() {
    let prior = "---\r\n# header\r\nFamilies:\r\n  - gpt\r\n  # comment\r\n  - claude\r\nother:\r\n  - keep me\r\nenabled:\r\n  - false\r\nmodels: []\r\nproviders: old\r\n---\r\nOld.";
    let spec =
        PromptLayerSpec { enabled: false, families: items(&["claude", "gpt"]), models: items(&["X-*"]), providers: items(&["Local"]), body: "New.".into() };
    assert_eq!(
        serialize(&spec, Some(prior)),
        "---\nenabled: false\nfamilies: [claude, gpt]\nmodels: [X-*]\nproviders: [Local]\n# header\r\n  # comment\r\nother:\r\n  - keep me\r\n---\n\nNew.\n"
    );
}

#[test]
fn layer_documents_round_trip_and_serialize_idempotently() {
    for previous in [
        None,
        Some("old"),
        Some("---\nmodels: x\n---\nold"),
        Some("---\nfamilies:\n  - gpt\n# comment\n - qwen\nextra:\n - one\n - two\n---\nold"),
        Some("---\r\n# 주석\r\nenabled: TRUE\r\nOther: [1, 2]\r\n---\r\nold"),
        Some("---\nunfinished"),
        Some("---\n---\n# previous body\n---\nold"),
        Some("---\n\n---\n---\nbody"),
    ] {
        for bits in 0..16 {
            for body in ["안녕", "# Notes\n\n한국어", "---", "---\nbody", "---\nmodels: [gpt]\n---\nbody", "---  \n\n---\n# A", "---marker"] {
                let spec = PromptLayerSpec {
                    enabled: bits & 1 == 0,
                    families: (bits & 2 != 0).then(|| vec!["gpt".into(), "claude".into()]),
                    models: (bits & 4 != 0).then(|| vec!["Opus-*".into(), "한 글".into()]),
                    providers: (bits & 8 != 0).then(|| vec!["Local".into()]),
                    body: body.into(),
                };
                let bytes = serialize(&spec, previous);
                let raw = js_trim(&bytes);
                assert!(!unclosed_frontmatter(raw), "{bytes}");
                let keys = LayerKeys::read(raw);
                let read = PromptLayerSpec {
                    enabled: keys.enabled,
                    families: keys.families,
                    models: keys.models,
                    providers: keys.providers,
                    body: strip_frontmatter(raw),
                };
                assert_eq!(read, spec, "{bytes}");
                assert_eq!(serialize(&read, Some(&bytes)), bytes);
                if previous.is_none() && bits == 0 && body.lines().next().unwrap().trim_end() != "---" {
                    assert_eq!(bytes, format!("{body}\n"));
                }
            }
        }
    }
}
