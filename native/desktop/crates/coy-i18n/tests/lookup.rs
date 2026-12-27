use coy_i18n::Arg::{Int, Str};
use coy_i18n::Locale::*;
use coy_i18n::{Locale, Strings};

#[test]
fn stored_tags_are_exact_but_system_locales_allow_aliases() {
    for locale in Locale::ALL {
        assert_eq!(Locale::from_tag(locale.tag()), Some(locale));
        assert_eq!(Locale::negotiate([locale.tag()]), locale);
        assert_eq!(Strings::new(locale).locale(), locale);
    }
    assert_eq!(PtBr.display_name(), "Português (Brasil)");
    assert_eq!(ZhTw.display_name(), "中文（繁體）");
    for tag in ["system", "ko-KR", "pt-br", " zh-CN ", "pt", "zh"] {
        assert_eq!(Locale::from_tag(tag), None);
    }
    for (tag, expected) in [
        ("ko-KR", Ko),
        ("zh-Hant-TW", ZhTw),
        ("zh-HK", ZhTw),
        ("zh-MO", ZhTw),
        ("zh-Hans", ZhCn),
        ("zh-Hans-HK", ZhCn),
        ("zh_Hant_CN", ZhTw),
        ("zh", ZhCn),
        ("pt-PT", PtBr),
        ("  PT_pt  ", PtBr),
        ("de-CH", De),
        ("en-GB", En),
    ] {
        assert_eq!(Locale::negotiate([tag, "ja"]), expected, "{tag}");
    }
    assert_eq!(Locale::negotiate(["xx-ZZ", "fr-CA", "ko"]), Fr);
    assert_eq!(Locale::negotiate(["xx"]), En);
    assert_eq!(Locale::negotiate([]), En);
}

#[test]
fn fallbacks_remove_only_registered_contexts() {
    for locale in [En, Ko] {
        let strings = Strings::new(locale);
        assert_eq!(strings.t("Unknown: Not in the catalog."), "Unknown: Not in the catalog.");
        assert_eq!(strings.t("Effort: High"), "High");
    }
    let en = Strings::new(En);
    assert_eq!(en.t("Action: Undo"), "Undo");
    assert_eq!(en.t_with("Island: Failed {{code}}", &[("code", Int(42))]), "Failed · exit code 42");
    assert_eq!(Strings::new(Ko).t("Island: Running"), "실행 중");
}

#[test]
fn interpolation_is_verbatim_and_single_pass() {
    let en = Strings::new(En);
    let value = "<&>\"' $& {{code}} {{";
    assert_eq!(
        en.t_with("{{name}}: {{ code }} / {{name}} / {{missing}}", &[("name", Str(value)), ("code", Int(-7))]),
        format!("{value}: -7 / {value} / {{{{missing}}}}")
    );
    assert_eq!(en.t_with("Saved agent \"{{name}}\".", &[("name", Str("나비"))]), "Saved agent \"나비\".");
    assert_eq!(en.t_with("{{name}}이(가)", &[("name", Str("봄"))]), "봄이(가)");
}

#[test]
fn counted_lookups_use_local_forms_then_the_unsuffixed_key() {
    for (locale, count, expected) in [
        (En, 1, "1 file"),
        (En, 0, "0 files"),
        (Fr, 0, "0 fichier"),
        (Fr, 1_000_000, "1000000 fichiers"),
        (Ru, 1, "1 файл"),
        (Ru, 2, "2 файла"),
        (Ru, 5, "5 файлов"),
        (Ru, 11, "11 файлов"),
        (Ru, -21, "-21 файл"),
        (Ko, 1, "파일 1개"),
    ] {
        assert_eq!(Strings::new(locale).t_count("{{count}} files", count, &[]), expected);
    }
    let en = Strings::new(En);
    assert_eq!(en.t_count("Island: {{count}} agents", 1, &[]), "1 agent");
    assert_eq!(en.t_count("Island: {{count}} agents", 2, &[]), "2 agents");
    assert_eq!(en.t_with("{{count}} files", &[("count", Int(1))]), "1 file");
    assert_eq!(en.t_count("Commit {{count}} files to {{branch}}", 1, &[("branch", Str("feature/<&>")), ("count", Int(2))]), "Commit 1 file to feature/<&>");
    assert_eq!(
        en.t_count("The app on the server restarts, and {{count}} running sessions stop.", 1, &[]),
        "The app on the server restarts, and 1 running session stops."
    );
    assert_eq!(Strings::new(Es).t_count("{{count}} errors", 1_000_000, &[]), "1000000 errores");
    assert_eq!(Strings::new(De).t_count("Missing {{count}}", 3, &[]), "Missing 3");
}

#[test]
fn korean_particles_follow_only_interpolated_strings() {
    let ko = Strings::new(Ko);
    let saved = "Saved agent \"{{name}}\".";
    assert_eq!(ko.t_with(saved, &[("name", Str("나비"))]), "에이전트 \"나비\"를 저장했습니다.");
    assert_eq!(ko.t_with(saved, &[("name", Str("봄"))]), "에이전트 \"봄\"을 저장했습니다.");
    for (value, form, expected) in [
        ("봄", "이(가)", "이"),
        ("나비", "이(가)", "가"),
        ("서울", "(으)로", "로"),
        ("봄", "(으)로", "으로"),
        ("나비", "(으)로", "로"),
        ("Mixy", "을(를)", "를"),
        ("Sol", "은(는)", "은"),
        ("Sol", "(으)로", "로"),
        ("Testing", "이(가)", "이"),
        ("OpenAI", "은(는)", "는"),
        ("MCP", "을(를)", "를"),
        ("LM", "을(를)", "을"),
        ("Agent 3", "이(가)", "이"),
        ("Agent 2", "이(가)", "가"),
        ("Agent 7", "(으)로", "로"),
        ("Agent 6", "(으)로", "으로"),
        ("Agent 0", "은(는)", "은"),
        ("봄 ", "와(과)", "과"),
        ("나비", "과(와)", "와"),
    ] {
        let key = format!("[「{{{{name}}}}」]{form}");
        assert_eq!(ko.t_with(&key, &[("name", Str(value))]), format!("[「{value}」]{expected}"));
    }
    assert_eq!(ko.t_with("파일이(가) {{n}}을(를)", &[("n", Int(3))]), "파일이(가) 3을(를)");
    assert_eq!(ko.t_with("{{a}}은(는) {{b}}과(와)", &[("a", Str("나비")), ("b", Str("봄"))]), "나비는 봄과");
}
