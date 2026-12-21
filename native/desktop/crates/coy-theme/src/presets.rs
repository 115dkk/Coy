//! The colour themes that ship with the app: Mixdog's five and ten community palettes (their notices are in
//! `NOTICE.md`, "Colour theme presets"), read from the reference `theme-presets.ts` (embedded from
//! `native/desktop/assets/theme/reference`) into the same `mixdog-theme/v1` files a person imports.

use std::sync::OnceLock;

use crate::file::{ThemeFile, ThemeProblem, schema_url};
use crate::literal::{self, Literal};

const PRESETS_TS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/theme/reference/theme-presets.ts"));

/// The colour theme value that means no theme (the built-in palette).
pub const BUILTIN_THEME_ID: &str = "builtin";

const PRESET_PREFIX: &str = "preset:";

/// A preset: its id (`preset:<key>`), its name, and its theme file as Export writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub source: String,
}

impl Preset {
    /// The preset's theme file, read as an import is.
    pub fn theme(&self) -> Result<ThemeFile, ThemeProblem> {
        ThemeFile::parse(&self.source)
    }
}

/// The presets, in menu order.
pub fn all() -> &'static [Preset] {
    static PRESETS: OnceLock<Vec<Preset>> = OnceLock::new();
    PRESETS.get_or_init(|| read(PRESETS_TS))
}

/// The preset an id names.
pub fn find(id: &str) -> Option<&'static Preset> {
    all().iter().find(|preset| preset.id == id)
}

pub fn is_preset_id(id: &str) -> bool {
    id.starts_with(PRESET_PREFIX)
}

/// The presets `PRESET_DOCUMENTS` lists in `source`; none when it does not read, which the tests rule out for the
/// embedded file.
fn read(source: &str) -> Vec<Preset> {
    let Some(Literal::Array(documents)) = literal::constant(source, "PRESET_DOCUMENTS") else { return Vec::new() };
    documents
        .iter()
        .filter_map(|document| {
            let name = document.get("name")?.as_str()?.to_owned();
            let roles = document.get("roles")?;
            let file = Literal::Object(vec![
                ("$schema".into(), Literal::String(schema_url().to_owned())),
                ("name".into(), Literal::String(name.clone())),
                ("roles".into(), roles.clone()),
            ]);
            let mut source = String::new();
            json_text(&file, 0, &mut source);
            source.push('\n');
            Some(Preset { id: format!("{PRESET_PREFIX}{}", preset_key(&name)), name, source })
        })
        .collect()
}

/// `JSON.stringify(value, null, 2)`.
fn json_text(value: &Literal, depth: usize, out: &mut String) {
    let indent = |depth: usize| "  ".repeat(depth);
    match value {
        Literal::String(text) => out.push_str(&serde_json::to_string(text).unwrap_or_default()),
        Literal::Object(entries) if entries.is_empty() => out.push_str("{}"),
        Literal::Array(items) if items.is_empty() => out.push_str("[]"),
        Literal::Object(entries) => {
            out.push_str("{\n");
            for (at, (key, value)) in entries.iter().enumerate() {
                out.push_str(&indent(depth + 1));
                out.push_str(&serde_json::to_string(key).unwrap_or_default());
                out.push_str(": ");
                json_text(value, depth + 1, out);
                out.push_str(if at + 1 < entries.len() { ",\n" } else { "\n" });
            }
            out.push_str(&indent(depth));
            out.push('}');
        }
        Literal::Array(items) => {
            out.push_str("[\n");
            for (at, item) in items.iter().enumerate() {
                out.push_str(&indent(depth + 1));
                json_text(item, depth + 1, out);
                out.push_str(if at + 1 < items.len() { ",\n" } else { "\n" });
            }
            out.push_str(&indent(depth));
            out.push(']');
        }
    }
}

/// The base letter of every character whose canonical decomposition (NFD) is an ASCII letter followed by combining
/// marks only, from the code point given onwards: what NFD and dropping the marks leave of it. Generated from
/// `String.prototype.normalize('NFD')`.
const DECOMPOSED: &[(u32, &str)] = &[
    (0x00C0, "AAAAAA"),
    (0x00C7, "CEEEEIIII"),
    (0x00D1, "NOOOOO"),
    (0x00D9, "UUUUY"),
    (0x00E0, "aaaaaa"),
    (0x00E7, "ceeeeiiii"),
    (0x00F1, "nooooo"),
    (0x00F9, "uuuuy"),
    (0x00FF, "yAaAaAaCcCcCcCcDd"),
    (0x0112, "EeEeEeEeEeGgGgGgGgHh"),
    (0x0128, "IiIiIiIiI"),
    (0x0134, "JjKk"),
    (0x0139, "LlLlLl"),
    (0x0143, "NnNnNn"),
    (0x014C, "OoOoOo"),
    (0x0154, "RrRrRrSsSsSsSsTtTt"),
    (0x0168, "UuUuUuUuUuUuWwYyYZzZzZz"),
    (0x01A0, "Oo"),
    (0x01AF, "Uu"),
    (0x01CD, "AaIiOoUuUuUuUuUu"),
    (0x01DE, "AaAa"),
    (0x01E6, "GgKkOoOo"),
    (0x01F0, "j"),
    (0x01F4, "Gg"),
    (0x01F8, "NnAa"),
    (0x0200, "AaAaEeEeIiIiOoOoRrRrUuUuSsTt"),
    (0x021E, "Hh"),
    (0x0226, "AaEeOoOoOoOoYy"),
    (0x1E00, "AaBbBbBbCcDdDdDdDdDdEeEeEeEeEeFfGgHhHhHhHhHhIiIiKkKkKkLlLlLlLlMmMmMmNnNnNnNnOoOoOoOoPpPpRrRrRrRr"),
    (0x1E60, "SsSsSsSsSsTtTtTtTtUuUuUuUuUuVvVvWwWwWwWwWwXxXxYyZzZzZzhtwy"),
    (0x1EA0, "AaAaAaAaAaAaAaAaAaAaAaAaEeEeEeEeEeEeEeEeIiIiOoOoOoOoOoOoOoOoOoOoOoOoUuUuUuUuUuUuUuYyYyYyYy"),
    (0x212A, "KA"),
];

fn base_letter(c: char) -> Option<char> {
    let code = u32::from(c);
    DECOMPOSED.iter().find_map(|&(start, bases)| {
        let offset = usize::try_from(code.checked_sub(start)?).ok()?;
        bases.as_bytes().get(offset).map(|&byte| char::from(byte))
    })
}

/// The combining marks (`\p{M}`) a Latin letter decomposes into: the combining diacritical blocks.
fn is_combining_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

/// A preset's key from its name: decomposed (NFD), its marks dropped, lowercased, and every run of characters other
/// than `a-z0-9` made one `-` ("Rosé Pine" is `rose-pine`).
fn preset_key(name: &str) -> String {
    let mut key = String::new();
    let mut gap = false;
    for c in name.chars().filter(|&c| !is_combining_mark(c)) {
        let c = base_letter(c).unwrap_or(c).to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap {
                key.push('-');
                gap = false;
            }
            key.push(c);
        } else {
            gap = true;
        }
    }
    if gap {
        key.push('-');
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fifteen_presets_read_and_parse() {
        let names: Vec<&str> = all().iter().map(|preset| preset.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Tidewater",
                "Almanac",
                "Mossgrove",
                "Lupine",
                "Basalt",
                "Catppuccin",
                "Dracula",
                "Everforest",
                "Gruvbox",
                "Kanagawa",
                "Nord",
                "One",
                "Rosé Pine",
                "Solarized",
                "Tokyo Night"
            ]
        );
        for preset in all() {
            let theme = preset.theme().unwrap_or_else(|problem| panic!("{} reads: {problem}", preset.name));
            assert_eq!(theme.name, preset.name);
            assert!(theme.warnings.is_empty(), "{}", preset.name);
            assert!(is_preset_id(&preset.id));
        }
        assert_eq!(find("preset:rose-pine").map(|preset| preset.name.as_str()), Some("Rosé Pine"));
        assert_eq!(find("preset:tokyo-night").map(|preset| preset.name.as_str()), Some("Tokyo Night"));
        assert_eq!(find(BUILTIN_THEME_ID), None);
    }

    #[test]
    fn a_preset_file_is_what_export_writes() {
        let tidewater = &all()[0];
        assert!(tidewater.source.starts_with(&format!(
            "{{\n  \"$schema\": \"{}\",\n  \"name\": \"Tidewater\",\n  \"roles\": {{\n    \"background\": {{\n      \"dark\": \"#0e1520\",\n      \"light\": \"#f5f8fb\"\n    }},\n",
            schema_url()
        )));
        assert!(tidewater.source.ends_with("    }\n  }\n}\n"));
    }

    #[test]
    fn keys_drop_accents_and_join_words() {
        assert_eq!(preset_key("Rosé Pine"), "rose-pine");
        assert_eq!(preset_key("Rose\u{301} Pine"), "rose-pine");
        assert_eq!(preset_key("Tokyo Night"), "tokyo-night");
        assert_eq!(preset_key(" Øresund – 2 "), "-resund-2-");
        assert_eq!(preset_key("Ångström"), "angstrom");
        assert_eq!(preset_key("\u{212a}elvin"), "kelvin");
    }
}
