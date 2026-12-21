//! The theme file a person edits (`mixdog-theme/v1`, its schema in `assets/theme/schema`), read and checked as
//! Mixdog's `theme-file.ts` reads it, and resolved for a mode with its contrast guard ([`ThemeFile::resolve`]).
//!
//! A problem that would paint a wrong colour (bad JSON, a bad colour, a dangling or looping `defs` entry) rejects the
//! whole file with the reference's problem code and detail; unknown keys are a warning. [`ThemeProblem::template`] is
//! the English text Mixdog's Settings page showed for each, placeholder included, which is also the key of its
//! translations in the interface catalogs; [`ThemeProblem::message`] fills the placeholder in.

mod guard;
mod json;
mod surfaces;

use std::fmt;
use std::sync::OnceLock;

use crate::color::Hex;
use crate::tokens::{self, Mode};
use json::{Json, js_trim, utf16_len};
pub(crate) use surfaces::flatten;

/// The schema file a theme file points its `$schema` at.
const SCHEMA_JSON: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/theme/schema/mixdog-theme/v1.json"));

/// The schema's URL (its `$id`); exported and preset files point their `$schema` at it.
pub fn schema_url() -> &'static str {
    static URL: OnceLock<String> = OnceLock::new();
    URL.get_or_init(|| {
        let schema: serde_json::Value = serde_json::from_str(SCHEMA_JSON).unwrap_or_default();
        schema.get("$id").and_then(serde_json::Value::as_str).unwrap_or_default().to_owned()
    })
}

/// A theme role: the public contract of the theme file. How a role lands on the `--mx-*` tokens is private to
/// [`crate::tokens`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    Background,
    Surface,
    SurfaceRaised,
    Sidebar,
    Text,
    TextMuted,
    ReplyBold,
    Border,
    BorderStrong,
    Accent,
    AccentFill,
    AccentText,
    Link,
    Selection,
    FocusRing,
    Hover,
    Selected,
    Danger,
    Warning,
    Success,
    CodeBackground,
    CodeText,
    UserBubble,
    Scrollbar,
    Scrim,
    TerminalBackground,
    TerminalText,
}

impl Role {
    pub const COUNT: usize = 27;

    /// Every role, in the reference's order.
    pub const ALL: [Role; Role::COUNT] = [
        Role::Background,
        Role::Surface,
        Role::SurfaceRaised,
        Role::Sidebar,
        Role::Text,
        Role::TextMuted,
        Role::ReplyBold,
        Role::Border,
        Role::BorderStrong,
        Role::Accent,
        Role::AccentFill,
        Role::AccentText,
        Role::Link,
        Role::Selection,
        Role::FocusRing,
        Role::Hover,
        Role::Selected,
        Role::Danger,
        Role::Warning,
        Role::Success,
        Role::CodeBackground,
        Role::CodeText,
        Role::UserBubble,
        Role::Scrollbar,
        Role::Scrim,
        Role::TerminalBackground,
        Role::TerminalText,
    ];

    /// The role's name in a theme file.
    pub const fn name(self) -> &'static str {
        match self {
            Role::Background => "background",
            Role::Surface => "surface",
            Role::SurfaceRaised => "surface-raised",
            Role::Sidebar => "sidebar",
            Role::Text => "text",
            Role::TextMuted => "text-muted",
            Role::ReplyBold => "reply-bold",
            Role::Border => "border",
            Role::BorderStrong => "border-strong",
            Role::Accent => "accent",
            Role::AccentFill => "accent-fill",
            Role::AccentText => "accent-text",
            Role::Link => "link",
            Role::Selection => "selection",
            Role::FocusRing => "focus-ring",
            Role::Hover => "hover",
            Role::Selected => "selected",
            Role::Danger => "danger",
            Role::Warning => "warning",
            Role::Success => "success",
            Role::CodeBackground => "code-background",
            Role::CodeText => "code-text",
            Role::UserBubble => "user-bubble",
            Role::Scrollbar => "scrollbar",
            Role::Scrim => "scrim",
            Role::TerminalBackground => "terminal-background",
            Role::TerminalText => "terminal-text",
        }
    }

    pub fn from_name(name: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|role| role.name() == name)
    }

    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

const fn hex(rgb: u32) -> Hex {
    Hex::new((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

const fn hexa(rgba: u32) -> Hex {
    Hex { rgb: [(rgba >> 24) as u8, (rgba >> 16) as u8, (rgba >> 8) as u8], alpha: Some(rgba as u8) }
}

/// The built-in theme as role colours (`BUILTIN_ROLES`, matching `01-tokens.css`), by mode, in [`Role::ALL`] order.
pub(crate) const BUILTIN_ROLES: [[Hex; Role::COUNT]; 2] = [
    [
        hex(0x111113),
        hex(0x222225),
        hex(0x2a2a2d),
        hex(0x18181b),
        hex(0xe9e9e9),
        hex(0xa8a8a8),
        hex(0xe9e9e9),
        hexa(0xffffff20),
        hexa(0xffffff3d),
        hex(0x5bb0ff),
        hex(0x1967d2),
        hex(0xffffff),
        hex(0x5bb0ff),
        hexa(0x5bb0ff52),
        hexa(0xffffff3d),
        hexa(0xffffff14),
        hexa(0xffffff1f),
        hex(0xff6e69),
        hex(0xffb52e),
        hex(0x3ddc6e),
        hexa(0xe9e9e90a),
        hex(0xe9e9e9),
        hex(0x1c1c1e),
        hexa(0xe9e9e93d),
        hexa(0x00000080),
        hex(0x121215),
        hex(0xe9e9e9),
    ],
    [
        hex(0xfcfcfc),
        hex(0xffffff),
        hex(0xf3f3f3),
        hex(0xf7f7f7),
        hex(0x222222),
        hex(0x606060),
        hex(0x222222),
        hexa(0x14141426),
        hexa(0x1414144d),
        hex(0x0a5fd1),
        hex(0x1967d2),
        hex(0xffffff),
        hex(0x0a5fd1),
        hexa(0x0a5fd152),
        hexa(0x1414144d),
        hexa(0x77777717),
        hexa(0x7777772b),
        hex(0xc8201f),
        hex(0xa35200),
        hex(0x077528),
        hexa(0x2222220a),
        hex(0x222222),
        hex(0xf1f1f1),
        hexa(0x2222223d),
        hexa(0x14141480),
        hex(0x121215),
        hex(0xe9e9e9),
    ],
];

/// The built-in colour of a role in a mode.
pub fn builtin_color(role: Role, mode: Mode) -> Hex {
    BUILTIN_ROLES[mode.index()][role.index()]
}

/// An optional role the theme leaves out takes its sibling's colour (when the theme sets that one) before the built-in
/// colour.
pub(crate) const ROLE_FALLBACK: [(Role, Role); 4] =
    [(Role::AccentFill, Role::Accent), (Role::Link, Role::Accent), (Role::CodeText, Role::Text), (Role::FocusRing, Role::BorderStrong)];

/// What a theme file gives one role: a colour per mode (a single colour gives both).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoleColors {
    pub dark: Option<Hex>,
    pub light: Option<Hex>,
}

impl RoleColors {
    pub fn get(self, mode: Mode) -> Option<Hex> {
        match mode {
            Mode::Dark => self.dark,
            Mode::Light => self.light,
        }
    }
}

/// What is wrong with a theme file (a [`ProblemCode`] and the reference's detail: a path such as `roles.text`, a cycle
/// such as `a → b → a`, or the unknown keys).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeProblem {
    pub code: ProblemCode,
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProblemCode {
    Json,
    Shape,
    Section,
    Version,
    Name,
    Appearance,
    Color,
    Reference,
    Cycle,
    Pair,
    UnknownKeys,
}

impl ProblemCode {
    /// The reference's code (`'json'`, `'unknown-keys'`, …).
    pub const fn as_str(self) -> &'static str {
        match self {
            ProblemCode::Json => "json",
            ProblemCode::Shape => "shape",
            ProblemCode::Section => "section",
            ProblemCode::Version => "version",
            ProblemCode::Name => "name",
            ProblemCode::Appearance => "appearance",
            ProblemCode::Color => "color",
            ProblemCode::Reference => "reference",
            ProblemCode::Cycle => "cycle",
            ProblemCode::Pair => "pair",
            ProblemCode::UnknownKeys => "unknown-keys",
        }
    }
}

impl ThemeProblem {
    fn new(code: ProblemCode, detail: impl Into<String>) -> ThemeProblem {
        ThemeProblem { code, detail: Some(detail.into()) }
    }

    fn bare(code: ProblemCode) -> ThemeProblem {
        ThemeProblem { code, detail: None }
    }

    /// The message's template as Mixdog's Settings page wrote it, which is its key in the interface catalogs, and the
    /// name of its one placeholder (`{{name}}`, filled with the detail) when it has one.
    pub fn template(&self) -> (&'static str, Option<&'static str>) {
        match self.code {
            ProblemCode::Json => ("This file is not valid JSON.", None),
            ProblemCode::Shape => ("A theme file must be a JSON object.", None),
            ProblemCode::Section => ("\"{{path}}\" must be an object.", Some("path")),
            ProblemCode::Version => ("This theme uses an unsupported format ({{schema}}). Supported format: mixdog-theme/v1.", Some("schema")),
            ProblemCode::Name => ("The theme needs a name (up to 64 characters).", None),
            ProblemCode::Appearance => ("\"appearance\" must be \"dark\" or \"light\".", None),
            ProblemCode::Color => ("{{path}} is not a color. Use #rgb, #rrggbb or #rrggbbaa, or a defs name.", Some("path")),
            ProblemCode::Reference => ("{{path}} refers to a defs entry that does not exist.", Some("path")),
            ProblemCode::Cycle => ("The defs entries refer to each other in a loop: {{path}}.", Some("path")),
            ProblemCode::Pair => ("{{path}} needs a dark or light color.", Some("path")),
            ProblemCode::UnknownKeys => ("Ignored unknown keys: {{keys}}", Some("keys")),
        }
    }

    /// The English message a person sees.
    pub fn message(&self) -> String {
        let (template, placeholder) = self.template();
        match placeholder {
            Some(name) => template.replace(&format!("{{{{{name}}}}}"), self.detail.as_deref().unwrap_or("")),
            None => template.to_owned(),
        }
    }
}

impl fmt::Display for ThemeProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for ThemeProblem {}

/// A theme file that reads: its name, its declared appearance (a single-appearance theme; absent, it follows the
/// app), what it gives each role, and the warnings reading it raised.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeFile {
    pub name: String,
    pub appearance: Option<Mode>,
    roles: [RoleColors; Role::COUNT],
    pub warnings: Vec<ThemeProblem>,
}

const TOP_KEYS: [&str; 5] = ["$schema", "name", "appearance", "defs", "roles"];
const NAME_MAX: usize = 64;

fn is_def_name(value: &str) -> bool {
    let mut chars = value.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa` (surrounding space allowed) in lowercase full form; an opaque alpha is dropped.
pub fn normalize_hex(value: &str) -> Option<Hex> {
    let value = js_trim(value);
    let digits = value.strip_prefix('#')?;
    if !matches!(digits.len(), 3 | 6 | 8) {
        return None;
    }
    let hex = Hex::parse(value)?;
    Some(if hex.alpha == Some(0xff) { hex.opaque() } else { hex })
}

/// The version a `$schema` names, as the reference's `/mixdog-theme\/v(\d+)(?:\.json)?$/`.
fn schema_version(schema: &str) -> Option<&str> {
    let core = schema.strip_suffix(".json").unwrap_or(schema);
    let digits_start = core.char_indices().rev().find(|(_, c)| !c.is_ascii_digit()).map_or(0, |(at, c)| at + c.len_utf8());
    let digits = &core[digits_start..];
    (!digits.is_empty() && core[..digits_start].ends_with("mixdog-theme/v")).then_some(digits)
}

impl ThemeFile {
    /// Reads a theme file. Unknown keys are warnings; anything that would paint a wrong colour rejects the file.
    pub fn parse(text: &str) -> Result<ThemeFile, ThemeProblem> {
        use ProblemCode as Code;
        let Some(data) = Json::parse(text) else { return Err(ThemeProblem::bare(Code::Json)) };
        let Json::Object(entries) = &data else { return Err(ThemeProblem::bare(Code::Shape)) };
        let mut unknown: Vec<String> = entries.iter().map(|(key, _)| key).filter(|key| !TOP_KEYS.contains(&key.as_str())).cloned().collect();

        if let Some(schema) = data.get("$schema") {
            let version = match schema {
                Json::String(schema) => schema_version(schema),
                _ => None,
            };
            if version != Some("1") {
                return Err(ThemeProblem::new(Code::Version, schema.js_string()));
            }
        }
        let name = match data.get("name") {
            Some(Json::String(name)) => js_trim(name).to_owned(),
            _ => String::new(),
        };
        if name.is_empty() || utf16_len(&name) > NAME_MAX {
            return Err(ThemeProblem::bare(Code::Name));
        }
        let appearance = match data.get("appearance") {
            None => None,
            Some(Json::String(value)) if value == "dark" => Some(Mode::Dark),
            Some(Json::String(value)) if value == "light" => Some(Mode::Light),
            Some(_) => return Err(ThemeProblem::bare(Code::Appearance)),
        };
        // `?? {}`: an absent or null section is an empty one.
        let section = |key: &str| -> Result<&[(String, Json)], ThemeProblem> {
            match data.get(key) {
                None | Some(Json::Null) => Ok(&[]),
                Some(Json::Object(entries)) => Ok(entries),
                Some(_) => Err(ThemeProblem::new(Code::Section, key)),
            }
        };
        let defs = section("defs")?;
        let roles_input = section("roles")?;

        let mut defs_reader = Defs { defs, resolved: Vec::new() };
        for (key, value) in defs {
            if !is_def_name(key) {
                return Err(ThemeProblem::new(Code::Reference, format!("defs.{key}")));
            }
            defs_reader.resolve(value, &format!("defs.{key}"), &[key.as_str()])?;
        }

        let mut roles = [RoleColors::default(); Role::COUNT];
        for (key, value) in roles_input {
            let Some(role) = Role::from_name(key) else {
                unknown.push(format!("roles.{key}"));
                continue;
            };
            let mut pair = RoleColors::default();
            if let Json::Object(sides) = value {
                for (side, color) in sides {
                    let slot = match side.as_str() {
                        "dark" => &mut pair.dark,
                        "light" => &mut pair.light,
                        _ => {
                            unknown.push(format!("roles.{key}.{side}"));
                            continue;
                        }
                    };
                    *slot = Some(defs_reader.resolve(color, &format!("roles.{key}.{side}"), &[])?);
                }
                if pair.dark.is_none() && pair.light.is_none() {
                    return Err(ThemeProblem::new(Code::Pair, format!("roles.{key}")));
                }
            } else {
                let color = defs_reader.resolve(value, &format!("roles.{key}"), &[])?;
                pair = RoleColors { dark: Some(color), light: Some(color) };
            }
            roles[role.index()] = pair;
        }
        let warnings = if unknown.is_empty() { Vec::new() } else { vec![ThemeProblem::new(Code::UnknownKeys, unknown.join(", "))] };
        Ok(ThemeFile { name, appearance, roles, warnings })
    }

    /// What the file gives a role.
    pub fn colors(&self, role: Role) -> RoleColors {
        self.roles[role.index()]
    }

    /// The theme's colours for one mode (a single-appearance theme always uses its own), then the readability guard:
    /// every ink, on every surface it is drawn on as the stylesheets compose it under this theme, nudged to 4.5:1
    /// (2% over, for the browser's 8-bit compositing) and reported.
    pub fn resolve(&self, app_mode: Mode) -> ResolvedTheme {
        guard::resolve(self, app_mode)
    }
}

/// `defs` entries resolved on demand, with their cycle check.
struct Defs<'a> {
    defs: &'a [(String, Json)],
    resolved: Vec<(&'a str, Hex)>,
}

impl<'a> Defs<'a> {
    fn resolve(&mut self, value: &'a Json, path: &str, trail: &[&'a str]) -> Result<Hex, ThemeProblem> {
        use ProblemCode as Code;
        let Json::String(text) = value else { return Err(ThemeProblem::new(Code::Color, path)) };
        if let Some(hex) = normalize_hex(text) {
            return Ok(hex);
        }
        if !is_def_name(text) {
            return Err(ThemeProblem::new(Code::Color, path));
        }
        let Some((name, entry)) = self.defs.iter().find(|(name, _)| name == text) else {
            return Err(ThemeProblem::new(Code::Reference, path));
        };
        if trail.contains(&name.as_str()) {
            let loop_path: Vec<&str> = trail.iter().copied().chain([name.as_str()]).collect();
            return Err(ThemeProblem::new(Code::Cycle, loop_path.join(" → ")));
        }
        if let Some(&(_, known)) = self.resolved.iter().find(|(known, _)| *known == name) {
            return Ok(known);
        }
        let deeper: Vec<&'a str> = trail.iter().copied().chain([name.as_str()]).collect();
        let hex = self.resolve(entry, &format!("defs.{name}"), &deeper)?;
        self.resolved.push((name.as_str(), hex));
        Ok(hex)
    }
}

/// A change the guard made: the ink it fitted (a role, or an ink no role names, such as `persistent` or
/// `syntax-keyword`) or the wash it thinned (`danger-bg`, …), from and to which colour, and the reading surfaces the
/// fitted colour holds 4.5:1 on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adjustment {
    pub subject: &'static str,
    pub from: Hex,
    pub to: Hex,
    pub against: Vec<&'static str>,
}

/// A theme resolved for one mode.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedTheme {
    /// The mode the theme was resolved for: its own appearance, else the app's.
    pub mode: Mode,
    colors: [Hex; Role::COUNT],
    supplied: Vec<Role>,
    derived: Vec<(String, String)>,
    pub adjustments: Vec<Adjustment>,
}

impl ResolvedTheme {
    /// Every role's colour in effect (the theme's, a sibling's, the guard's, else the built-in one).
    pub fn color(&self, role: Role) -> Hex {
        self.colors[role.index()]
    }

    /// The roles the theme decides (set, inherited from a set sibling, or adjusted), in the order they were decided:
    /// only these are painted; the rest stay on the built-in token sheets.
    pub fn supplied(&self) -> &[Role] {
        &self.supplied
    }

    /// Inks no role names that the guard fitted, and washes it thinned: token and CSS value, in the order set.
    pub fn derived(&self) -> &[(String, String)] {
        &self.derived
    }

    /// The token declarations the theme paints, in the reference's order: its decided roles' tokens, then the derived
    /// ones. Where a token is declared twice the later declaration wins.
    pub fn painted(&self) -> Vec<(String, String)> {
        tokens::painted_tokens(&self.colors, &self.supplied, &self.derived).into_iter().map(|token| (token.name, token.value)).collect()
    }

    pub(crate) fn painted_tokens(&self) -> Vec<tokens::PaintedToken> {
        tokens::painted_tokens(&self.colors, &self.supplied, &self.derived)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(text: &str) -> ThemeProblem {
        ThemeFile::parse(text).expect_err("the file is refused")
    }

    fn detail(code: ProblemCode, detail: &str) -> ThemeProblem {
        ThemeProblem::new(code, detail)
    }

    #[test]
    fn reads_colours_defs_and_pairs() {
        let theme = ThemeFile::parse(
            r##"{"$schema": "https://example.com/x/mixdog-theme/v1.json", "name": "  Sea ", "appearance": "light",
                "defs": {"ink": "#ABC", "base": "ink", "glass": "#11223380", "solid": "#112233FF"},
                "roles": {"text": "base", "background": {"dark": "glass", "light": " #fff "}, "border": "solid"}}"##,
        )
        .expect("the file reads");
        assert_eq!(theme.name, "Sea");
        assert_eq!(theme.appearance, Some(Mode::Light));
        assert_eq!(theme.colors(Role::Text), RoleColors { dark: Hex::parse("#aabbcc"), light: Hex::parse("#aabbcc") });
        assert_eq!(theme.colors(Role::Background), RoleColors { dark: Hex::parse("#11223380"), light: Hex::parse("#ffffff") });
        // An opaque alpha is dropped.
        assert_eq!(theme.colors(Role::Border).dark.map(|hex| hex.to_string()).as_deref(), Some("#112233"));
        assert_eq!(theme.colors(Role::Accent), RoleColors::default());
        assert!(theme.warnings.is_empty());
    }

    #[test]
    fn every_problem_has_the_reference_code_and_detail() {
        assert_eq!(problem("{"), ThemeProblem::bare(ProblemCode::Json));
        assert_eq!(problem("[]"), ThemeProblem::bare(ProblemCode::Shape));
        assert_eq!(problem("\"x\""), ThemeProblem::bare(ProblemCode::Shape));
        assert_eq!(problem(r#"{"name": "a", "$schema": "https://x/mixdog-theme/v2.json"}"#), detail(ProblemCode::Version, "https://x/mixdog-theme/v2.json"));
        assert_eq!(problem(r#"{"name": "a", "$schema": 3}"#), detail(ProblemCode::Version, "3"));
        assert_eq!(problem(r#"{"name": "a", "$schema": "mixdog-theme/v01"}"#), detail(ProblemCode::Version, "mixdog-theme/v01"));
        assert_eq!(problem(r#"{"name": "   "}"#), ThemeProblem::bare(ProblemCode::Name));
        assert_eq!(problem(r#"{"name": 5}"#), ThemeProblem::bare(ProblemCode::Name));
        assert_eq!(problem(&format!(r#"{{"name": "{}"}}"#, "😀".repeat(33))), ThemeProblem::bare(ProblemCode::Name));
        assert_eq!(problem(r#"{"name": "a", "appearance": "dim"}"#), ThemeProblem::bare(ProblemCode::Appearance));
        assert_eq!(problem(r#"{"name": "a", "appearance": null}"#), ThemeProblem::bare(ProblemCode::Appearance));
        assert_eq!(problem(r#"{"name": "a", "defs": []}"#), detail(ProblemCode::Section, "defs"));
        assert_eq!(problem(r#"{"name": "a", "roles": "x"}"#), detail(ProblemCode::Section, "roles"));
        assert_eq!(problem(r##"{"name": "a", "roles": {"text": "#ggg"}}"##), detail(ProblemCode::Color, "roles.text"));
        assert_eq!(problem(r#"{"name": "a", "roles": {"text": 12}}"#), detail(ProblemCode::Color, "roles.text"));
        assert_eq!(problem(r##"{"name": "a", "roles": {"text": ["#fff"]}}"##), detail(ProblemCode::Color, "roles.text"));
        assert_eq!(problem(r##"{"name": "a", "roles": {"text": {"dark": "#12345"}}}"##), detail(ProblemCode::Color, "roles.text.dark"));
        assert_eq!(problem(r#"{"name": "a", "roles": {"text": "nope"}}"#), detail(ProblemCode::Reference, "roles.text"));
        assert_eq!(problem(r##"{"name": "a", "defs": {"9x": "#fff"}}"##), detail(ProblemCode::Reference, "defs.9x"));
        assert_eq!(problem(r##"{"name": "a", "defs": {"a": "b", "b": "#zzz"}}"##), detail(ProblemCode::Color, "defs.b"));
        assert_eq!(problem(r#"{"name": "a", "defs": {"a": "b", "b": "c", "c": "a"}}"#), detail(ProblemCode::Cycle, "a → b → c → a"));
        assert_eq!(problem(r#"{"name": "a", "defs": {"a": "a"}}"#), detail(ProblemCode::Cycle, "a → a"));
        assert_eq!(problem(r#"{"name": "a", "roles": {"text": {}}}"#), detail(ProblemCode::Pair, "roles.text"));
        assert_eq!(problem(r##"{"name": "a", "roles": {"text": {"dim": "#fff"}}}"##), detail(ProblemCode::Pair, "roles.text"));
    }

    #[test]
    fn unknown_keys_are_a_warning_in_reading_order() {
        let theme = ThemeFile::parse(r##"{"name": "a", "extra": 1, "roles": {"glow": "#fff", "text": {"dark": "#fff", "dim": "#000"}}, "2": 0}"##)
            .expect("the file reads");
        assert_eq!(theme.warnings, [detail(ProblemCode::UnknownKeys, "2, extra, roles.glow, roles.text.dim")]);
        assert_eq!(theme.warnings[0].message(), "Ignored unknown keys: 2, extra, roles.glow, roles.text.dim");
        // A null section is an empty one.
        assert!(ThemeFile::parse(r#"{"name": "a", "defs": null, "roles": null}"#).is_ok());
    }

    #[test]
    fn messages_are_the_settings_page_wording() {
        let cases = [
            (ThemeProblem::bare(ProblemCode::Json), "This file is not valid JSON."),
            (ThemeProblem::bare(ProblemCode::Shape), "A theme file must be a JSON object."),
            (detail(ProblemCode::Section, "defs"), "\"defs\" must be an object."),
            (detail(ProblemCode::Version, "x/v2"), "This theme uses an unsupported format (x/v2). Supported format: mixdog-theme/v1."),
            (ThemeProblem::bare(ProblemCode::Name), "The theme needs a name (up to 64 characters)."),
            (ThemeProblem::bare(ProblemCode::Appearance), "\"appearance\" must be \"dark\" or \"light\"."),
            (detail(ProblemCode::Color, "roles.text"), "roles.text is not a color. Use #rgb, #rrggbb or #rrggbbaa, or a defs name."),
            (detail(ProblemCode::Reference, "roles.text"), "roles.text refers to a defs entry that does not exist."),
            (detail(ProblemCode::Cycle, "a → a"), "The defs entries refer to each other in a loop: a → a."),
            (detail(ProblemCode::Pair, "roles.text"), "roles.text needs a dark or light color."),
        ];
        for (problem, message) in cases {
            assert_eq!(problem.to_string(), message);
        }
    }

    #[test]
    fn schema_versions_read_as_the_reference_reads_them() {
        assert_eq!(schema_version("https://x/mixdog-theme/v1.json"), Some("1"));
        assert_eq!(schema_version("mixdog-theme/v1"), Some("1"));
        assert_eq!(schema_version("mixdog-theme/v12"), Some("12"));
        assert_eq!(schema_version("mixdog-theme/v1.json "), None);
        assert_eq!(schema_version("other/v1.json"), None);
        assert!(schema_url().ends_with("/mixdog-theme/v1.json"));
    }

    #[test]
    fn the_role_names_are_the_schema_and_reference_ones() {
        let schema: serde_json::Value = serde_json::from_str(SCHEMA_JSON).expect("the schema reads");
        let properties = schema["properties"]["roles"]["properties"].as_object().expect("roles");
        let names: Vec<&str> = properties.keys().map(String::as_str).collect();
        let mut ours: Vec<&str> = Role::ALL.iter().map(|role| role.name()).collect();
        ours.sort_unstable();
        let mut theirs = names.clone();
        theirs.sort_unstable();
        assert_eq!(ours, theirs);
    }

    #[test]
    fn copied_stylesheet_tokens_still_stand_in_the_token_sheet() {
        use crate::css::Sheet;
        let sheet = Sheet::tokens();
        for (light_only, name, value) in surfaces::copied_tokens() {
            let mode = if light_only { Mode::Light } else { Mode::Dark };
            let declared = sheet.cascade(mode, &[]).custom.get(name).cloned();
            assert_eq!(declared.as_deref(), Some(value), "{name} in {}", mode.name());
        }
    }
}
