//! The strings of the screens only Coy has (`assets/i18n/coy`), and that no string the app shows is left in English.

#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use coy_i18n::{Locale, Strings};

fn read(file: &str) -> HashMap<String, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/i18n").join(file);
    serde_json::from_slice(&fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))).unwrap()
}

fn translated() -> impl Iterator<Item = Locale> {
    Locale::ALL.into_iter().filter(|&locale| locale != Locale::En)
}

fn placeholders(text: &str) -> BTreeSet<&str> {
    text.split("{{").skip(1).map(|rest| rest.split_once("}}").expect("unclosed placeholder").0.trim()).collect()
}

#[test]
fn every_language_has_the_strings_only_coy_has() {
    let korean: BTreeSet<_> = read("coy/ko.json").into_keys().collect();
    for locale in translated() {
        let (own, upstream) = (read(&format!("coy/{}.json", locale.tag())), read(&format!("locales/{}.json", locale.tag())));
        assert_eq!(own.keys().cloned().collect::<BTreeSet<_>>(), korean, "{locale:?}");
        let strings = Strings::new(locale);
        for (key, text) in &own {
            assert!(!upstream.contains_key(key), "{locale:?}: Mixdog's catalog has {key:?} now, and Coy's entry goes");
            assert_eq!(placeholders(key), placeholders(text), "{locale:?}: {key}");
            assert_eq!(strings.t(key), text.as_str());
        }
    }
}

/// Two branches that add the same string leave it twice when they are joined, and the last one wins without a word.
#[test]
fn no_string_is_in_a_catalog_twice() {
    for locale in translated() {
        let file = format!("coy/{}.json", locale.tag());
        let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/i18n").join(&file)).unwrap();
        // A line for each.
        let mut lines: Vec<&str> = text.lines().filter_map(|line| line.trim_start().split_once("\": ")).map(|(key, _)| key).collect();
        assert_eq!(lines.len(), text.lines().count() - 2, "{file}: a line without a string of its own");
        lines.sort_unstable();
        let twice: Vec<&[&str]> = lines.windows(2).filter(|pair| pair[0] == pair[1]).collect();
        assert!(twice.is_empty(), "{file}: {twice:?}");
    }
}

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// The string literal at the start of `text`, unescaped. The app's strings escape quotes and backslashes only, and a long one goes on in the
/// next line.
fn literal(text: &str) -> Option<String> {
    let mut value = String::new();
    let mut chars = text.strip_prefix('"')?.chars();
    loop {
        match chars.next()? {
            '"' => return Some(value),
            '\\' => match chars.next()? {
                '\n' => chars = chars.as_str().trim_start().chars(),
                escaped @ ('"' | '\\' | '\'') => value.push(escaped),
                _ => return None,
            },
            other => value.push(other),
        }
    }
}

/// The keys a source passes to `t`, `t_with` and `t_count` in place: `t(cx, "…")`, `strings.t("…")`.
fn keys(source: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for call in ["t(", "t_with(", "t_count("] {
        for (at, _) in source.match_indices(call) {
            if source[..at].ends_with(|before: char| before.is_alphanumeric() || before == '_') {
                continue;
            }
            let arguments = source[at + call.len()..].trim_start();
            // The context comes first in the free functions, and not in the methods.
            let rest = match arguments.split_once(',') {
                Some((first, rest)) if first.chars().all(|c| c.is_alphanumeric() || "_&".contains(c)) => rest.trim_start(),
                _ => arguments,
            };
            found.extend(literal(rest));
        }
    }
    found
}

#[test]
fn every_string_the_app_shows_is_translated() {
    let mut files = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../coy-desktop/src"), &mut files);
    let mut shown: BTreeMap<String, String> = BTreeMap::new();
    for file in &files {
        // A checkout on Windows ends its lines with CRLF.
        let source = fs::read_to_string(file).unwrap().replace("\r\n", "\n");
        let product = source.split("#[cfg(test)]\nmod ").next().unwrap();
        for key in keys(product) {
            shown.entry(key).or_insert_with(|| file.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    assert!(shown.len() > 100 && shown.contains_key("Reconnecting (attempt {{attempt}})"), "the search finds the app's strings: {}", shown.len());
    let mut missing = Vec::new();
    for locale in translated() {
        let (own, upstream) = (read(&format!("coy/{}.json", locale.tag())), read(&format!("locales/{}.json", locale.tag())));
        for (key, file) in &shown {
            let has = |catalog: &HashMap<String, String>| catalog.contains_key(key) || catalog.contains_key(&format!("{key}_other"));
            if !has(&own) && !has(&upstream) {
                missing.push(format!("{}: {file}: {key}", locale.tag()));
            }
        }
    }
    assert!(missing.is_empty(), "strings with no translation (add them to assets/i18n/coy): {missing:#?}");
}
