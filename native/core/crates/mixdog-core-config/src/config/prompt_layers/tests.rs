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
    let spec = PromptLayerSpec {
        enabled: false,
        families: items(&["claude", "gpt"]),
        models: items(&["X-*"]),
        providers: items(&["Local"]),
        skill: None,
        plugins: None,
        base_on: vec![],
        base_off: vec![],
        body: "New.".into(),
    };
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
        for bits in 0..64 {
            for body in ["안녕", "# Notes\n\n한국어", "---", "---\nbody", "---\nmodels: [gpt]\n---\nbody", "---  \n\n---\n# A", "---marker"] {
                let spec = PromptLayerSpec {
                    enabled: bits & 1 == 0,
                    families: (bits & 2 != 0).then(|| vec!["gpt".into(), "claude".into()]),
                    models: (bits & 4 != 0).then(|| vec!["Opus-*".into(), "한 글".into()]),
                    providers: (bits & 8 != 0).then(|| vec!["Local".into()]),
                    skill: (bits & 16 != 0).then(|| "plugin:local:korean".into()),
                    plugins: (bits & 32 != 0).then(|| vec!["a".into(), "b".into()]),
                    base_on: if bits & 2 == 0 { vec![] } else { vec!["layer/a, b".into()] },
                    base_off: if bits & 4 == 0 { vec![] } else { vec!["role/lead".into()] },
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
                    skill: keys.skill,
                    plugins: keys.plugins,
                    base_on: keys.base_on,
                    base_off: keys.base_off,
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

#[test]
fn skill_and_plugins_do_not_select_or_rank_a_layer() {
    for written in ["skill: style", "Skill:  ' style ' ", "skill: \"style\""] {
        assert_eq!(keys(written).skill.as_deref(), Some("style"));
    }
    assert_eq!(keys("skill: plugin:one:style").skill.as_deref(), Some("plugin:one:style"));
    for written in ["plugins: a, b", "plugins: ['a', \"b\"]", "Plugins:\n - a\n - b"] {
        assert_eq!(keys(written).plugins, items(&["a", "b"]));
    }
    let empty = keys("skill: old\nskill: ''\nplugins: a\nplugins:");
    assert_eq!((empty.rank(), empty.apply("x", "y")), (0, true));
    assert_eq!((empty.skill, empty.plugins), (None, Some(vec![])));
}

#[test]
fn a_plugin_is_available_on_the_union_of_its_layers() {
    let first = "---\nmodels: a*\nplugins: z, b, z\n---";
    assert_eq!(ModelPlugins::of([]).withheld("p", "b"), Vec::<String>::new());
    assert_eq!(ModelPlugins::of([first]).withheld("p", "b"), ["b", "z"]);
    let plugins = ModelPlugins::of([first, "---\nproviders: q\nplugins: b\n---", "---\nenabled: false\nplugins: b, a\n---", "---\nplugins: never"]);
    assert_eq!(plugins.withheld("p", "b"), ["a", "b", "z"]);
    assert_eq!(plugins.withheld("q", "b"), ["a", "z"]);
    assert_eq!(plugins.withheld("p", "abc"), ["a"]);
}

#[test]
fn only_a_scoped_layer_can_switch_base_texts() {
    let lists = "base-on:\n  - layer/my rules\n  - shared/user-own\nbase-off: [role/agent, role/lead-identity, project/common, model/foo]";
    let general = keys(lists);
    assert!(general.is_general() && general.base_on.is_empty() && general.base_off.is_empty());
    for scope in ["providers: local", "families: gpt", "models: []"] {
        let layer = keys(&format!("{lists}\n{scope}"));
        assert!(!layer.is_general());
        assert_eq!(layer.base_on, ["layer/my rules", "shared/user-own"]);
        assert_eq!(layer.base_off, ["role/agent"]);
    }
}
