//! The proof: the theme builder against what Mixdog's own code and Chromium computed (`tests/golden`, written by
//! `tools/golden.mjs`).
//!
//! - every `<case>-<mode>.json`: [`TokenSet::build`] for no theme and each preset, in both modes, token by token
//!   (colours within 1/255 per channel, alpha too; lengths within 0.01px; numbers within 1e-4; text exactly), the
//!   computed CSS text of every token exactly, and the declarations the theme paints and the guard's adjustments
//!   exactly as the TypeScript reference gives them;
//! - `presets.json`: the presets as the reference exports them;
//! - `theme-files.json`: sample theme files read (every problem and warning) and resolved as the reference does;
//! - `sources.json`: the assets the goldens were written from, unchanged since.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use coy_theme::{Adjustment, Hex, Mode, ResolvedTheme, Role, ThemeFile, ThemeProblem, TokenSet, Value, presets};
use serde_json::Value as Json;

const CHANNEL_TOLERANCE: f64 = 1.0 / 255.0;
const LENGTH_TOLERANCE: f64 = 0.01;
const NUMBER_TOLERANCE: f64 = 1e-4;

fn golden(name: &str) -> Json {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(name);
    let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn modes() -> [Mode; 2] {
    [Mode::Dark, Mode::Light]
}

fn mode_named(name: &str) -> Mode {
    match name {
        "dark" => Mode::Dark,
        "light" => Mode::Light,
        other => panic!("no mode {other}"),
    }
}

fn str_list(json: &Json) -> Vec<String> {
    json.as_array().map(|items| items.iter().map(|item| item.as_str().unwrap_or_default().to_owned()).collect()).unwrap_or_default()
}

/// The differences between the declarations and adjustments the reference recorded and the resolved theme's.
fn compare_resolved(label: &str, expected: &Json, resolved: &ResolvedTheme, failures: &mut Vec<String>) {
    let painted: Vec<(String, String)> = expected["painted"]
        .as_array()
        .map(|pairs| pairs.iter().map(|pair| (pair[0].as_str().unwrap_or_default().to_owned(), pair[1].as_str().unwrap_or_default().to_owned())).collect())
        .unwrap_or_default();
    let ours = resolved.painted();
    if ours != painted {
        let first = ours.iter().zip(&painted).position(|(a, b)| a != b).unwrap_or(ours.len().min(painted.len()));
        failures.push(format!(
            "{label}: painted declarations differ at {first}: ours {:?}, the reference's {:?} ({} and {} declarations)",
            ours.get(first),
            painted.get(first),
            ours.len(),
            painted.len()
        ));
    }
    let adjustment = |entry: &Adjustment| format!("{} {} → {} against {}", entry.subject, entry.from, entry.to, entry.against.join(","));
    let ours: Vec<String> = resolved.adjustments.iter().map(adjustment).collect();
    let theirs: Vec<String> = expected["adjustments"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .map(|entry| {
                    format!(
                        "{} {} → {} against {}",
                        entry["role"].as_str().unwrap_or_default(),
                        entry["from"].as_str().unwrap_or_default(),
                        entry["to"].as_str().unwrap_or_default(),
                        str_list(&entry["against"]).join(",")
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    if ours != theirs {
        failures.push(format!("{label}: adjustments differ:\n  ours   {ours:?}\n  theirs {theirs:?}"));
    }
    if let Some(mode) = expected.get("mode").and_then(Json::as_str)
        && mode_named(mode) != resolved.mode
    {
        failures.push(format!("{label}: resolved for {mode}, ours for {}", resolved.mode.name()));
    }
}

#[derive(Default)]
struct Largest {
    channel: (f64, String),
    length: (f64, String),
    number: (f64, String),
}

impl Largest {
    fn note(slot: &mut (f64, String), difference: f64, label: impl FnOnce() -> String) {
        if difference > slot.0 {
            *slot = (difference, label());
        }
    }
}

#[test]
fn every_token_matches_chromium() {
    let cases: Vec<String> = std::iter::once(presets::BUILTIN_THEME_ID.to_owned())
        .chain(presets::all().iter().map(|preset| preset.id.trim_start_matches("preset:").to_owned()))
        .collect();
    let on_disk: BTreeSet<String> = fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden"))
        .expect("tests/golden")
        .filter_map(|entry| entry.ok().map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .filter(|name| name.ends_with("-dark.json") || name.ends_with("-light.json"))
        .collect();
    let expected: BTreeSet<String> = cases.iter().flat_map(|case| modes().map(|mode| format!("{case}-{}.json", mode.name()))).collect();
    assert_eq!(on_disk, expected, "a golden file per case and mode");

    let mut failures = Vec::new();
    let mut largest = Largest::default();
    let mut summary = Vec::new();
    for case in &cases {
        let preset = presets::find(&format!("preset:{case}"));
        let theme: Option<ThemeFile> = preset.map(|preset| preset.theme().unwrap_or_else(|problem| panic!("{case} reads: {problem}")));
        for mode in modes() {
            let label = format!("{case}-{}", mode.name());
            let golden = golden(&format!("{label}.json"));
            let tokens = TokenSet::build(mode, theme.as_ref());
            match &theme {
                Some(theme) => compare_resolved(&label, &golden, &theme.resolve(mode), &mut failures),
                None => assert!(golden["painted"].as_array().is_some_and(Vec::is_empty), "{label} paints nothing"),
            }

            let expected = golden["tokens"].as_object().unwrap_or_else(|| panic!("{label}: tokens"));
            let unset = str_list(&golden["unset"]);
            let theirs: BTreeSet<&str> = expected.keys().map(String::as_str).collect();
            let ours: BTreeSet<&str> = tokens.iter().map(|(name, _)| name).collect();
            for name in theirs.difference(&ours) {
                failures.push(format!("{label}: {name} is missing"));
            }
            for name in ours.difference(&theirs) {
                if !unset.iter().any(|unset| unset == name) {
                    failures.push(format!("{label}: {name} is not in Chromium's set"));
                }
            }
            let mut kinds = [0_usize; 4];
            for (name, token) in expected {
                let Some(css) = tokens.css(name) else { continue };
                let want_css = token["css"].as_str().unwrap_or_default();
                if css != want_css {
                    failures.push(format!("{label}: {name} computes to {css:?}, Chromium's {want_css:?}"));
                }
                let kind = token["kind"].as_str().unwrap_or_default();
                let value = &token["value"];
                match (kind, tokens.get(name)) {
                    ("color", Some(Value::Color(color))) => {
                        kinds[0] += 1;
                        let ours = [color.r, color.g, color.b, color.a];
                        for (at, channel) in ours.iter().enumerate() {
                            let want = value[at].as_f64().unwrap_or(f64::NAN);
                            let difference = (f64::from(*channel) - want).abs();
                            Largest::note(&mut largest.channel, difference, || format!("{label} {name} channel {at}"));
                            if difference.is_nan() || difference > CHANNEL_TOLERANCE {
                                failures.push(format!("{label}: {name} is {ours:?}, Chromium's {value}"));
                                break;
                            }
                        }
                    }
                    ("length", Some(Value::Length(px))) => {
                        kinds[1] += 1;
                        let difference = (f64::from(*px) - value.as_f64().unwrap_or(f64::NAN)).abs();
                        Largest::note(&mut largest.length, difference, || format!("{label} {name}"));
                        if difference.is_nan() || difference > LENGTH_TOLERANCE {
                            failures.push(format!("{label}: {name} is {px}px, Chromium's {value}px"));
                        }
                    }
                    ("number", Some(Value::Number(number))) => {
                        kinds[2] += 1;
                        let difference = (f64::from(*number) - value.as_f64().unwrap_or(f64::NAN)).abs();
                        Largest::note(&mut largest.number, difference, || format!("{label} {name}"));
                        if difference.is_nan() || difference > NUMBER_TOLERANCE {
                            failures.push(format!("{label}: {name} is {number}, Chromium's {value}"));
                        }
                    }
                    ("raw", Some(Value::Raw(text))) => {
                        kinds[3] += 1;
                        if Some(text.as_str()) != value.as_str() {
                            failures.push(format!("{label}: {name} is {text:?}, Chromium's {value}"));
                        }
                    }
                    (kind, ours) => failures.push(format!("{label}: {name} is {ours:?}, Chromium's {kind} {value}")),
                }
            }
            summary.push(format!("{label}: {} tokens ({} colours, {} lengths, {} numbers, {} text)", expected.len(), kinds[0], kinds[1], kinds[2], kinds[3]));
        }
    }
    eprintln!("{}", summary.join("\n"));
    eprintln!("largest colour channel difference: {:.6} ({})", largest.channel.0, largest.channel.1);
    eprintln!("largest length difference: {:.6}px ({})", largest.length.0, largest.length.1);
    eprintln!("largest number difference: {:.6} ({})", largest.number.0, largest.number.1);
    assert!(failures.is_empty(), "{} differences:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn presets_are_the_reference_exports() {
    let golden = golden("presets.json");
    let theirs: Vec<(String, String, String)> = golden
        .as_array()
        .expect("presets")
        .iter()
        .map(|preset| {
            let field = |key: &str| preset[key].as_str().unwrap_or_default().to_owned();
            (field("id"), field("name"), field("source"))
        })
        .collect();
    let ours: Vec<(String, String, String)> = presets::all().iter().map(|preset| (preset.id.clone(), preset.name.clone(), preset.source.clone())).collect();
    assert_eq!(ours, theirs);
}

fn problem_json(problem: &ThemeProblem) -> Json {
    let mut out = serde_json::Map::new();
    out.insert("code".into(), Json::from(problem.code.as_str()));
    if let Some(detail) = &problem.detail {
        out.insert("detail".into(), Json::from(detail.as_str()));
    }
    Json::Object(out)
}

#[test]
fn theme_files_read_and_resolve_as_the_reference() {
    let golden = golden("theme-files.json");
    let mut failures = Vec::new();
    for entry in golden.as_array().expect("theme files") {
        let label = entry["label"].as_str().unwrap_or_default();
        let source = entry["source"].as_str().unwrap_or_default();
        match (ThemeFile::parse(source), entry.get("error")) {
            (Err(problem), Some(error)) => {
                if problem_json(&problem) != *error {
                    failures.push(format!("{label}: ours {}, the reference's {error}", problem_json(&problem)));
                }
            }
            (Ok(theme), None) => {
                let expected = &entry["theme"];
                if expected["name"].as_str() != Some(theme.name.as_str()) {
                    failures.push(format!("{label}: named {:?}, the reference's {}", theme.name, expected["name"]));
                }
                if expected["appearance"].as_str() != theme.appearance.map(Mode::name) {
                    failures.push(format!("{label}: appearance {:?}, the reference's {}", theme.appearance, expected["appearance"]));
                }
                for role in Role::ALL {
                    let side = |mode: &str| expected["roles"][role.name()][mode].as_str().map(str::to_owned);
                    let hex = |color: Option<Hex>| color.map(|color| color.to_string());
                    let ours = theme.colors(role);
                    if (hex(ours.dark), hex(ours.light)) != (side("dark"), side("light")) {
                        failures.push(format!("{label}: {} is {ours:?}, the reference's {}", role.name(), expected["roles"][role.name()]));
                    }
                }
                let warnings: Vec<Json> = theme.warnings.iter().map(problem_json).collect();
                if Json::Array(warnings.clone()) != entry["warnings"] {
                    failures.push(format!("{label}: warnings {warnings:?}, the reference's {}", entry["warnings"]));
                }
                for mode in modes() {
                    compare_resolved(&format!("{label}-{}", mode.name()), &entry["resolved"][mode.name()], &theme.resolve(mode), &mut failures);
                }
            }
            (ours, theirs) => failures.push(format!("{label}: ours {ours:?}, the reference's {theirs:?}")),
        }
    }
    assert!(failures.is_empty(), "{} differences:\n{}", failures.len(), failures.join("\n"));
}

/// 64-bit FNV-1a of a file's bytes, as hex (as `tools/golden.mjs` computes it).
fn fingerprint(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3));
    format!("{hash:016x}")
}

#[test]
fn the_goldens_were_written_from_these_assets() {
    let golden = golden("sources.json");
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("assets").join("theme");
    let sources = golden.as_object().expect("sources");
    assert!(!sources.is_empty());
    for (source, expected) in sources {
        let path = assets.join(source);
        let bytes = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert_eq!(
            Some(fingerprint(&bytes).as_str()),
            expected.as_str(),
            "native/desktop/assets/theme/{source} changed since tests/golden was written: run `node crates/coy-theme/tools/golden.mjs` from \
             native/desktop, then port what the reference changed"
        );
    }
}
