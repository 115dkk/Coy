#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use coy_i18n::{Locale, PluralCategory, Strings, plural_category};
use serde_json::Value;

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/plurals.json")).unwrap()
}

#[test]
fn cardinal_rules_match_node_intl() {
    use PluralCategory::*;
    let golden = golden();
    assert_eq!(golden.as_object().unwrap().len(), Locale::ALL.len());
    for locale in Locale::ALL {
        let cases = &golden[locale.tag()];
        for (field, start, step, length) in [("units", 0, 1, 2001), ("ten_thousands", 10_000, 10_000, 1000)] {
            let samples = cases[field].as_str().unwrap();
            assert_eq!(samples.len(), length);
            for (i, code) in samples.bytes().enumerate() {
                let n = start + i as i64 * step;
                let expected = match code {
                    b'0' => Zero,
                    b'1' => One,
                    b'2' => Two,
                    b'f' => Few,
                    b'm' => Many,
                    b'*' => Other,
                    _ => panic!("unknown plural category code: {code}"),
                };
                assert_eq!(plural_category(locale, n), expected, "{locale:?}, {n}");
                assert_eq!(plural_category(locale, -n), expected, "{locale:?}, -{n}");
            }
        }
    }
    assert_eq!(plural_category(Locale::Ru, i64::MIN), Many);
}

fn placeholders(text: &str) -> Vec<&str> {
    let mut names: Vec<_> = text.split("{{").skip(1).map(|s| s.split_once("}}").expect("unclosed placeholder").0.trim()).collect();
    names.sort_unstable();
    names
}

/// Whether a form says everything that its key does. The one of a single thing may say it in words (`searched code once`).
fn is_whole(key: &str, form: &str, single: bool) -> bool {
    let (mut asked, given) = (placeholders(key), placeholders(form));
    if single && !given.contains(&"count") {
        asked.retain(|name| *name != "count");
    }
    asked == given
}

fn read_catalog(file: &str) -> HashMap<String, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/i18n").join(file);
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn every_translation_preserves_placeholders_and_has_its_plural_forms() {
    let golden = golden();
    let english = read_catalog("ui-plurals.json");
    let en = Strings::new(Locale::En);
    for (key, singular) in &english {
        assert!(is_whole(key, singular, true), "en: {key}");
        assert_eq!(en.t(&format!("{key}_one")), singular.as_str());
        assert_eq!(en.t(&format!("{key}_other")), en.t(key));
    }

    // Some families exist only in the translations. Use their union so that
    // removing every form in a single language cannot hide a missing family.
    let mut bases: BTreeSet<_> = english.keys().cloned().collect();
    let mut families = Vec::new();
    for locale in Locale::ALL.into_iter().filter(|&locale| locale != Locale::En) {
        let mut forms = BTreeSet::new();
        let strings = Strings::new(locale);
        let catalog = read_catalog(&format!("locales/{}.json", locale.tag()));
        let own = read_catalog(&format!("coy/{}.json", locale.tag()));
        for (key, text) in &catalog {
            // Upstream's strings are shown with Coy's name.
            let shown = strings.t(&key.replace("Mixdog", "Coy")).into_owned();
            if let Some(own) = own.get(key) {
                assert_eq!(shown, *own, "{locale:?}: {key}: Coy's words go before upstream's");
            } else if text.contains("Mixdog") {
                assert!(shown.contains("Coy") && !shown.contains("Mixdog"), "{locale:?}: {key}: {shown}");
            } else {
                assert_eq!(shown, *text, "{locale:?}: {key}");
            }
            assert!(is_whole(key, text, key.ends_with("_one")), "{locale:?}: {key}: {text}");
            if let Some((base, "zero" | "one" | "two" | "few" | "many" | "other")) = key.rsplit_once('_') {
                bases.insert(base.to_owned());
                if !text.is_empty() {
                    forms.insert(key.clone());
                }
            }
        }
        families.push((locale.tag(), forms));
    }

    let known: BTreeSet<_> = include_str!("known-missing-plurals.txt").lines().collect();
    let mut missing = Vec::new();
    for (tag, forms) in families {
        for base in &bases {
            for category in golden[tag]["categories"].as_array().unwrap() {
                let key = format!("{base}_{}", category.as_str().unwrap());
                let case = format!("{tag}: {key}");
                if !forms.contains(&key) && !known.contains(case.as_str()) {
                    missing.push(case);
                }
            }
        }
    }
    assert!(missing.is_empty(), "missing plural forms: {missing:#?}");
}
