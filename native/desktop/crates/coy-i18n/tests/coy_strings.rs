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

/// The string that a plural form is one of. A language has as many forms as its numbers have.
fn counted(key: &str) -> &str {
    ["_zero", "_one", "_two", "_few", "_many", "_other"].iter().find_map(|form| key.strip_suffix(form)).unwrap_or(key)
}

#[test]
fn every_language_has_the_strings_only_coy_has() {
    let upstreams: BTreeSet<_> = read("locales/ko.json").into_keys().collect();
    let only_coys =
        |own: &HashMap<String, String>| own.keys().filter(|key| !upstreams.contains(*key)).map(|key| counted(key).to_owned()).collect::<BTreeSet<_>>();
    let korean = only_coys(&read("coy/ko.json"));
    for locale in translated() {
        let (own, upstream) = (read(&format!("coy/{}.json", locale.tag())), read(&format!("locales/{}.json", locale.tag())));
        assert_eq!(only_coys(&own), korean, "{locale:?}");
        let strings = Strings::new(locale);
        for (key, text) in &own {
            assert_ne!(upstream.get(key), Some(text), "{locale:?}: Mixdog's catalog says {key:?} in the same words now, and Coy's entry goes");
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

/// Every string of a source as a person would read it, but for its comments and its tests. What stands between two strings is among them: only a
/// quote says where one begins.
fn literals(source: &str) -> BTreeSet<String> {
    let is_module = |at: usize| source[at..].lines().find(|line| !line.starts_with("#[")).is_some_and(|line| line.split(' ').take(2).any(|word| word == "mod"));
    let tests = source.match_indices("#[cfg(test)]\n").map(|(at, _)| at).find(|at| is_module(*at));
    let code: String =
        source[..tests.unwrap_or(source.len())].lines().filter(|line| !line.trim_start().starts_with("//")).flat_map(|line| [line, "\n"]).collect();
    // The sign alone is asked for in a name.
    let code = code.replace("\\u{b7}", "\u{b7}").replace("'\u{b7}'", "");
    let text = |from: &str| {
        let (mut text, mut chars) = (String::new(), from.chars());
        loop {
            match chars.next()? {
                '"' => return Some(text),
                '\\' => match chars.next()? {
                    '\n' => chars = chars.as_str().trim_start().chars(),
                    'n' => text.push('\n'),
                    escaped => text.push(escaped),
                },
                other => text.push(other),
            }
        }
    };
    code.match_indices('"').filter_map(|(at, _)| text(&code[at + 1..])).collect()
}

/// Several facts in a line stand apart by space, ink or an icon (`widgets::facts`), not by middle dots: the owner's wish of 2026-12-25. Where there is
/// one string and nothing else, `strings::listed` has a comma.
#[test]
fn no_middle_dot_stands_between_two_facts() {
    const SIGNS: &str = "A name can have letters, digits, spaces and . \u{b7} _ - and begins with a letter or a digit.";
    // The only strings that have one, and why.
    let allowed = [
        // The core joins its lines with it, and they are taken apart there.
        ("strings.rs", " \u{b7} "),
        // The name under which a pasted text is kept.
        ("attachments.rs", "Pasted text \u{b7} "),
        // It names the sign itself.
        ("editor.rs", SIGNS),
    ];
    let mut files = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../coy-desktop/src"), &mut files);
    let (mut strings, mut dotted) = (BTreeSet::new(), Vec::new());
    for file in &files {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let found = literals(&fs::read_to_string(file).unwrap().replace("\r\n", "\n"));
        dotted.extend(found.iter().filter(|text| text.contains('\u{b7}')).map(|text| (name.clone(), text.clone())));
        strings.extend(found);
    }
    dotted.sort();
    let mut expected = allowed.map(|(file, text)| (file.to_owned(), text.to_owned()));
    expected.sort();
    assert_eq!(dotted, expected, "facts are taken apart with `widgets::facts` or `strings::listed`");

    // All of Coy's own catalogs, and of Mixdog's what the app shows. Within a word, as in the Korean for “agents and tasks”, the dot is spelling.
    for locale in translated() {
        let (own, upstream) = (read(&format!("coy/{}.json", locale.tag())), read(&format!("locales/{}.json", locale.tag())));
        let used = |key: &str| strings.contains(key) || key.rsplit_once('_').is_some_and(|(key, _)| strings.contains(key));
        let shown = upstream.iter().filter(|(key, _)| used(key) && !own.contains_key(*key));
        for (key, text) in own.iter().filter(|(key, _)| *key != SIGNS).chain(shown) {
            assert!(!text.contains(" \u{b7} "), "{locale:?}: {key:?} is {text:?}: give it a string of Coy's own, or take its facts apart");
        }
    }
}
