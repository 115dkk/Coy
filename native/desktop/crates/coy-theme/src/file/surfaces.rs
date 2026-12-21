//! Where each ink a theme paints is read, composed the way the stylesheets compose those backgrounds: a port of
//! Mixdog's `reading-surfaces.ts`. The guard (`guard.rs`) fits every ink against these.
//!
//! The tables are the reference's, entry for entry and in its order (the order decides which surface lies under which
//! and how the guard reports what it measured). The token values copied from stylesheets are the reference's copies;
//! a test checks those from `01-tokens.css` still stand there. The evaluator is the reference's own small one, quirks
//! included (each layer of a layered background lands in an 8-bit plate, a translucent paint's alpha is a byte), not the
//! Chromium-faithful one in `css.rs`: the guard has to reach the colours the reference reaches.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::Role;
use super::json::js_trim;
use crate::color::{Hex, blend, contrast_ratio, round_byte};
use crate::tokens::Mode;

/// What the guard writes when it fits an ink: the theme role, or for an ink no role names, the token itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Role(Role),
    Token(&'static str),
}

/// An ink the guard fits: how its readers paint it (`color`), and what fitting it changes.
#[derive(Debug)]
pub(crate) struct Ink {
    pub id: &'static str,
    pub paint: &'static str,
    pub target: Target,
}

const fn ink(id: &'static str, paint: &'static str, role: Role) -> Ink {
    Ink { id, paint, target: Target::Role(role) }
}

const fn token_ink(id: &'static str, paint: &'static str, token: &'static str) -> Ink {
    Ink { id, paint, target: Target::Token(token) }
}

/// The inks, in the reference's fitting order: the accent first (the bot chat's sent bubble is mixed from it), the
/// text next (the user bubble is mixed from it), then the inks read on those.
pub(crate) static INKS: [Ink; 23] = [
    ink("accent", "var(--mx-text-accent)", Role::Accent),
    ink("text", "var(--mx-text)", Role::Text),
    ink("text-muted", "var(--mx-text-muted)", Role::TextMuted),
    ink("reply-bold", "var(--mx-reply-bold)", Role::ReplyBold),
    ink("link", "var(--mx-md-code)", Role::Link),
    ink("accent-text", "var(--mx-accent-fg, var(--mx-grey-50))", Role::AccentText),
    ink("code-text", "var(--mx-code-ink, var(--mx-text))", Role::CodeText),
    ink("danger", "var(--mx-danger)", Role::Danger),
    ink("warning", "var(--mx-warning)", Role::Warning),
    ink("success", "var(--mx-success)", Role::Success),
    ink("terminal-text", "var(--mx-terminal-fg)", Role::TerminalText),
    token_ink("persistent", "var(--mx-persistent)", "--mx-persistent"),
    token_ink("skill-mention", "var(--mx-skill-token-ink)", "--mx-skill-token-ink"),
    // Mixed from danger and warning (23-route-editor.css): fitted as its own token so those two keep their values.
    token_ink("route-ultra", "var(--mx-route-ultra-ink, color-mix(in srgb, var(--mx-danger) 50%, var(--mx-warning)))", "--mx-route-ultra-ink"),
    token_ink("syntax-comment", "var(--mx-syntax-comment)", "--mx-syntax-comment"),
    token_ink("syntax-keyword", "var(--mx-syntax-keyword)", "--mx-syntax-keyword"),
    token_ink("syntax-control", "var(--mx-syntax-control)", "--mx-syntax-control"),
    token_ink("syntax-string", "var(--mx-syntax-string)", "--mx-syntax-string"),
    token_ink("syntax-number", "var(--mx-syntax-number)", "--mx-syntax-number"),
    token_ink("syntax-type", "var(--mx-syntax-type)", "--mx-syntax-type"),
    token_ink("syntax-function", "var(--mx-syntax-function)", "--mx-syntax-function"),
    token_ink("syntax-variable", "var(--mx-syntax-variable)", "--mx-syntax-variable"),
    token_ink("syntax-meta", "var(--mx-syntax-meta)", "--mx-syntax-meta"),
];

pub(crate) fn ink_named(id: &str) -> &'static Ink {
    INKS.iter().find(|ink| ink.id == id).unwrap_or_else(|| panic!("reading-surfaces: no ink {id}"))
}

// The reference's copies of the root tokens the surfaces and inks resolve through (`STYLESHEET_TOKENS`), block by
// block as each stylesheet declares them.

/// `01-tokens.css`, `:root`.
const TOKEN_SHEET_ROOT: &[(&str, &str)] = &[
    ("--mx-grey-50", "#fff"),
    ("--mx-window-band", "#18181b"),
    ("--mx-workspace-sheet", "#111113"),
    ("--mx-bg-base", "#222225"),
    ("--mx-bg-layer-1", "#2a2a2d"),
    ("--mx-bg-layer-2", "#323236"),
    ("--mx-surface-plate", "rgba(255, 255, 255, 0.035)"),
    ("--mx-composer-surface", "color-mix(in srgb, var(--mx-bg-base) 87.5%, var(--mx-bg-layer-1))"),
    ("--mx-user-bubble", "color-mix(in srgb, var(--mx-text) 5%, var(--mx-workspace-sheet))"),
    ("--mx-terminal-bg", "#121215"),
    ("--mx-terminal-fg", "#e9e9e9"),
    ("--mx-text", "#e9e9e9"),
    ("--mx-text-muted", "#a8a8a8"),
    ("--mx-reply-bold", "currentColor"),
    ("--mx-text-accent", "var(--mx-tone-dark-text-accent)"),
    ("--mx-accent", "var(--mx-text-accent)"),
    ("--mx-md-code", "var(--mx-text-accent)"),
    ("--mx-hover", "rgba(255, 255, 255, 0.08)"),
    ("--mx-pressed", "rgba(255, 255, 255, 0.12)"),
    ("--mx-accent-bg", "#1967d2"),
    ("--mx-tone-dark-text-accent", "#5bb0ff"),
    ("--mx-tone-dark-danger", "#ff6e69"),
    ("--mx-tone-dark-danger-bg", "#4a1618"),
    ("--mx-tone-dark-warning", "#ffb52e"),
    ("--mx-tone-dark-warning-bg", "#4a3913"),
    ("--mx-tone-dark-success", "#3ddc6e"),
    ("--mx-tone-light-text-accent", "#0a5fd1"),
    ("--mx-tone-light-danger", "#c8201f"),
    ("--mx-tone-light-danger-bg", "#fdeaea"),
    ("--mx-tone-light-warning", "#a35200"),
    ("--mx-tone-light-warning-bg", "#fff3d9"),
    ("--mx-tone-light-success", "#077528"),
    ("--mx-tone-dark-persistent", "#b9a0ff"),
    ("--mx-tone-light-persistent", "#6a3fd0"),
    ("--mx-tone-dark-syntax-comment", "#78aa68"),
    ("--mx-tone-dark-syntax-keyword", "#5aa9ff"),
    ("--mx-tone-dark-syntax-control", "#d096f5"),
    ("--mx-tone-dark-syntax-string", "#f0a070"),
    ("--mx-tone-dark-syntax-number", "#8fd18a"),
    ("--mx-tone-dark-syntax-type", "#3fd0b4"),
    ("--mx-tone-dark-syntax-function", "#e8cf70"),
    ("--mx-tone-dark-syntax-variable", "#8fd0ff"),
    ("--mx-tone-dark-syntax-meta", "#f58585"),
    ("--mx-tone-light-syntax-comment", "#565c67"),
    ("--mx-tone-light-syntax-keyword", "#0a55c4"),
    ("--mx-tone-light-syntax-control", "#842dc1"),
    ("--mx-tone-light-syntax-string", "#a03909"),
    ("--mx-tone-light-syntax-number", "#05675d"),
    ("--mx-tone-light-syntax-type", "#0a647c"),
    ("--mx-tone-light-syntax-function", "#7a5700"),
    ("--mx-tone-light-syntax-variable", "#1f4fa6"),
    ("--mx-tone-light-syntax-meta", "#ae2626"),
    ("--mx-danger", "var(--mx-tone-dark-danger)"),
    ("--mx-danger-bg", "var(--mx-tone-dark-danger-bg)"),
    ("--mx-warning", "var(--mx-tone-dark-warning)"),
    ("--mx-warning-bg", "var(--mx-tone-dark-warning-bg)"),
    ("--mx-success", "var(--mx-tone-dark-success)"),
    ("--mx-persistent", "var(--mx-tone-dark-persistent)"),
    ("--mx-popup-bg", "var(--mx-bg-base)"),
    ("--mx-card-header-surface", "var(--mx-surface-plate)"),
    ("--mx-flat-press-danger", "linear-gradient(var(--mx-pressed), var(--mx-pressed)), var(--mx-danger-bg)"),
];
/// `01-tokens.css`, `:root[data-mixdog-theme="light"]`.
const TOKEN_SHEET_LIGHT: &[(&str, &str)] = &[
    ("--mx-window-band", "#f7f7f7"),
    ("--mx-workspace-sheet", "#fcfcfc"),
    ("--mx-bg-base", "#ffffff"),
    ("--mx-bg-layer-1", "#f3f3f3"),
    ("--mx-bg-layer-2", "#eeeeee"),
    ("--mx-surface-plate", "rgba(119, 119, 119, 0.09)"),
    ("--mx-composer-surface", "var(--mx-bg-base)"),
    ("--mx-text", "#222222"),
    ("--mx-text-muted", "#606060"),
    ("--mx-text-accent", "var(--mx-tone-light-text-accent)"),
    ("--mx-accent", "var(--mx-text-accent)"),
    ("--mx-md-code", "var(--mx-text-accent)"),
    ("--mx-hover", "rgba(119, 119, 119, 0.09)"),
    ("--mx-pressed", "rgba(119, 119, 119, 0.17)"),
    ("--mx-accent-bg", "#1967d2"),
    ("--mx-danger", "var(--mx-tone-light-danger)"),
    ("--mx-danger-bg", "var(--mx-tone-light-danger-bg)"),
    ("--mx-warning", "var(--mx-tone-light-warning)"),
    ("--mx-warning-bg", "var(--mx-tone-light-warning-bg)"),
    ("--mx-success", "var(--mx-tone-light-success)"),
    ("--mx-persistent", "var(--mx-tone-light-persistent)"),
    ("--mx-popup-bg", "var(--mx-bg-base)"),
];
/// `15-composer.css` (not kept), `:root`.
const COMPOSER_ROOT: &[(&str, &str)] = &[("--mx-skill-token-ink", "var(--mx-text-accent)"), ("--mx-skill-token-fill", "rgba(91, 176, 255, 0.14)")];
/// `15-composer.css`, light.
const COMPOSER_LIGHT: &[(&str, &str)] = &[("--mx-skill-token-fill", "rgba(10, 95, 209, 0.1)")];
/// `28-usage-explorer.css` (not kept), `:root`.
const USAGE_EXPLORER_ROOT: &[(&str, &str)] = &[
    ("--mx-syntax-comment", "var(--mx-tone-dark-syntax-comment)"),
    ("--mx-syntax-keyword", "var(--mx-tone-dark-syntax-keyword)"),
    ("--mx-syntax-control", "var(--mx-tone-dark-syntax-control)"),
    ("--mx-syntax-string", "var(--mx-tone-dark-syntax-string)"),
    ("--mx-syntax-number", "var(--mx-tone-dark-syntax-number)"),
    ("--mx-syntax-type", "var(--mx-tone-dark-syntax-type)"),
    ("--mx-syntax-function", "var(--mx-tone-dark-syntax-function)"),
    ("--mx-syntax-variable", "var(--mx-tone-dark-syntax-variable)"),
    ("--mx-syntax-meta", "var(--mx-tone-dark-syntax-meta)"),
];
/// `28-usage-explorer.css`, light.
const USAGE_EXPLORER_LIGHT: &[(&str, &str)] = &[
    ("--mx-syntax-comment", "var(--mx-tone-light-syntax-comment)"),
    ("--mx-syntax-keyword", "var(--mx-tone-light-syntax-keyword)"),
    ("--mx-syntax-control", "var(--mx-tone-light-syntax-control)"),
    ("--mx-syntax-string", "var(--mx-tone-light-syntax-string)"),
    ("--mx-syntax-number", "var(--mx-tone-light-syntax-number)"),
    ("--mx-syntax-type", "var(--mx-tone-light-syntax-type)"),
    ("--mx-syntax-function", "var(--mx-tone-light-syntax-function)"),
    ("--mx-syntax-variable", "var(--mx-tone-light-syntax-variable)"),
    ("--mx-syntax-meta", "var(--mx-tone-light-syntax-meta)"),
];

/// A block of root tokens; a light-only block overrides the others in light.
struct Block {
    light_only: bool,
    tokens: &'static [(&'static str, &'static str)],
}

static STYLESHEET_TOKENS: [Block; 6] = [
    Block { light_only: false, tokens: TOKEN_SHEET_ROOT },
    Block { light_only: true, tokens: TOKEN_SHEET_LIGHT },
    Block { light_only: false, tokens: COMPOSER_ROOT },
    Block { light_only: true, tokens: COMPOSER_LIGHT },
    Block { light_only: false, tokens: USAGE_EXPLORER_ROOT },
    Block { light_only: true, tokens: USAGE_EXPLORER_LIGHT },
];

type Scope = HashMap<&'static str, &'static str>;

fn stylesheet_scope(mode: Mode) -> &'static Scope {
    static DARK: OnceLock<Scope> = OnceLock::new();
    static LIGHT: OnceLock<Scope> = OnceLock::new();
    let build = || {
        let blocks = STYLESHEET_TOKENS.iter().filter(|block| mode == Mode::Light || !block.light_only);
        blocks.flat_map(|block| block.tokens.iter().copied()).collect::<Scope>()
    };
    match mode {
        Mode::Dark => DARK.get_or_init(build),
        Mode::Light => LIGHT.get_or_init(build),
    }
}

/// The reference's copies of `01-tokens.css` (light-only or not), for the check that they still stand there.
#[cfg(test)]
pub(crate) fn copied_tokens() -> impl Iterator<Item = (bool, &'static str, &'static str)> {
    let root = TOKEN_SHEET_ROOT.iter().map(|&(name, value)| (false, name, value));
    root.chain(TOKEN_SHEET_LIGHT.iter().map(|&(name, value)| (true, name, value)))
}

/// A surface ink is read on: its background as CSS, what a translucent paint shows through (default the canvas), a
/// group opacity the plate and its ink are drawn at, and the inks read there.
struct Surface {
    id: &'static str,
    paint: &'static str,
    over: Option<&'static str>,
    veil: Option<f64>,
    inks: &'static [&'static str],
}

const fn surface(id: &'static str, paint: &'static str, over: Option<&'static str>, inks: &'static [&'static str]) -> Surface {
    Surface { id, paint, over, veil: None, inks }
}

const STATUS_AND_MORE: &[&str] = &["text", "text-muted", "reply-bold", "accent", "link", "danger", "warning", "success", "persistent", "route-ultra"];
const REPLY_INKS: &[&str] = &["text", "text-muted", "reply-bold", "link", "persistent"];
const CODE_INKS: &[&str] = &[
    "code-text",
    "syntax-comment",
    "syntax-keyword",
    "syntax-control",
    "syntax-string",
    "syntax-number",
    "syntax-type",
    "syntax-function",
    "syntax-variable",
    "syntax-meta",
];
const MENU_CHOSEN_ACTIVE: &str = "linear-gradient(var(--mx-hover), var(--mx-hover)), var(--mx-bg-layer-2)";
const DIFF_ADDED: &str = "var(--mx-diff-added-fill, color-mix(in srgb, var(--mx-success) 20%, transparent))";
const DIFF_REMOVED: &str = "var(--mx-diff-removed-fill, color-mix(in srgb, var(--mx-danger) 20%, transparent))";
const DANGER_BUTTON_HOVER: &str = "linear-gradient(var(--mx-hover), var(--mx-hover)), var(--mx-danger-bg)";
const INLINE_CODE: &str = "color-mix(in srgb, var(--mx-text) 6%, transparent)";
const SENT_BUBBLE: &str = "color-mix(in srgb, var(--mx-accent) 20%, var(--mx-user-bubble))";
const CODE_CARD: &str = "var(--mx-code-surface, color-mix(in srgb, var(--mx-text) 4%, transparent))";
/// The dragged picture's ghost, label included, is drawn at this opacity over what it passes (19-studio.css).
const DRAG_GHOST_OPACITY: f64 = 0.9;

/// The reading surfaces (`READING_SURFACES`), in the reference's order: a surface's `over` comes before it.
static SURFACES: [Surface; 42] = [
    surface("canvas", "var(--mx-workspace-sheet)", None, STATUS_AND_MORE),
    // The canvas under a hover plate, the model chip below the composer included.
    surface("canvas-hover", "var(--mx-hover)", None, &["text", "accent", "persistent", "route-ultra"]),
    surface("sidebar", "var(--mx-window-band)", None, &["text", "text-muted", "accent", "persistent"]),
    surface("sidebar-hover", "var(--mx-hover)", Some("sidebar"), &["text", "persistent"]),
    surface("surface", "var(--mx-bg-base)", None, &["text", "text-muted", "reply-bold", "accent", "persistent"]),
    surface("surface-hover", "var(--mx-hover)", Some("surface"), &["text", "persistent"]),
    surface("menu", "var(--mx-popup-bg)", None, &["text", "text-muted", "accent", "persistent", "route-ultra"]),
    surface("menu-hover", "var(--mx-hover)", Some("menu"), &["text", "text-muted", "accent", "persistent", "route-ultra"]),
    surface("menu-pressed", "var(--mx-pressed)", Some("menu"), &["text"]),
    surface("menu-chosen", "var(--mx-bg-layer-2)", Some("menu"), &["text"]),
    surface("menu-chosen-active", MENU_CHOSEN_ACTIVE, Some("menu"), &["text"]),
    surface("composer", "var(--mx-composer-surface)", None, &["text", "text-muted", "accent", "persistent", "route-ultra"]),
    surface("composer-hover", "var(--mx-hover)", Some("composer"), &["text", "accent", "persistent", "route-ultra"]),
    surface("composer-mention", "var(--mx-skill-token-fill)", Some("composer"), &["skill-mention"]),
    surface("agent-bubble", "var(--mx-bg-layer-1)", None, REPLY_INKS),
    surface("agent-bubble-hover", "var(--mx-hover)", Some("agent-bubble"), &["text"]),
    surface("notice", "var(--mx-bg-layer-1)", None, &["text-muted"]),
    surface("notice-warn", "var(--mx-warning-bg)", None, &["warning"]),
    surface("notice-error", "var(--mx-danger-bg)", None, &["danger"]),
    surface("diff-added", DIFF_ADDED, None, &["success"]),
    surface("diff-removed", DIFF_REMOVED, None, &["danger"]),
    // An expanded tool row's header plate, and its counts on their washes over it.
    surface("tool-row", "var(--mx-card-header-surface)", None, &["text", "text-muted"]),
    surface("diff-added-on-row", DIFF_ADDED, Some("tool-row"), &["success"]),
    surface("diff-removed-on-row", DIFF_REMOVED, Some("tool-row"), &["danger"]),
    // A destructive confirmation's button at rest, hovered and pressed, in its dialog.
    surface("danger-button", "var(--mx-danger-bg)", Some("surface"), &["danger"]),
    surface("danger-button-hover", DANGER_BUTTON_HOVER, Some("surface"), &["danger"]),
    surface("danger-button-pressed", "var(--mx-flat-press-danger)", Some("surface"), &["danger"]),
    // The Studio's "Drop to remove" label, in the dragged ghost over the canvas.
    Surface { id: "drop-label", paint: "var(--mx-danger-bg)", over: None, veil: Some(DRAG_GHOST_OPACITY), inks: &["danger"] },
    // Inline code inside a link takes the link's ink on its own wash.
    surface("inline-code", INLINE_CODE, None, &["text", "text-muted", "reply-bold", "link"]),
    surface("inline-code-in-bubble", INLINE_CODE, Some("agent-bubble"), &["text", "text-muted", "reply-bold", "link"]),
    surface("table-head", "var(--mx-surface-plate)", None, &["text", "reply-bold", "link"]),
    surface("table-head-in-bubble", "var(--mx-surface-plate)", Some("agent-bubble"), &["text", "reply-bold", "link"]),
    surface("table-head-code", INLINE_CODE, Some("table-head"), &["text", "reply-bold", "link"]),
    surface("table-head-code-in-bubble", INLINE_CODE, Some("table-head-in-bubble"), &["text", "reply-bold", "link"]),
    surface("user-bubble", "var(--mx-user-bubble)", None, &["text", "text-muted"]),
    surface("user-mention", "var(--mx-skill-token-fill)", Some("user-bubble"), &["skill-mention"]),
    surface("sent-bubble", SENT_BUBBLE, None, &["text", "text-muted"]),
    surface("sent-mention", "var(--mx-skill-token-fill)", Some("sent-bubble"), &["skill-mention"]),
    surface("code", CODE_CARD, None, CODE_INKS),
    surface("code-in-bubble", CODE_CARD, Some("agent-bubble"), CODE_INKS),
    surface("accent-fill", "var(--mx-accent-bg)", None, &["accent-text"]),
    surface("terminal", "var(--mx-terminal-bg)", None, &["terminal-text"]),
];

/// A wash tinted with the ink drawn on it: `--mx-<name>`, repainted by the guard as the wash at a share of its tint over
/// the theme background (or over nothing), and every plate it paints.
#[derive(Debug, PartialEq)]
pub(crate) struct Wash {
    pub name: &'static str,
    pub surfaces: &'static [&'static str],
    pub ink: &'static str,
    pub weight: f64,
    pub under_background: bool,
}

pub(crate) static WASHES: [Wash; 4] = [
    // theme-tokens.ts paints these two from the status role at 16% over the background.
    Wash { name: "warning-bg", surfaces: &["notice-warn"], ink: "warning", weight: 16.0, under_background: true },
    Wash {
        name: "danger-bg",
        surfaces: &["notice-error", "danger-button", "danger-button-hover", "danger-button-pressed", "drop-label"],
        ink: "danger",
        weight: 16.0,
        under_background: true,
    },
    Wash { name: "diff-added-fill", surfaces: &["diff-added", "diff-added-on-row"], ink: "success", weight: 20.0, under_background: false },
    Wash { name: "diff-removed-fill", surfaces: &["diff-removed", "diff-removed-on-row"], ink: "danger", weight: 20.0, under_background: false },
];

/// A colour as the reference's evaluator holds one: channels 0 to 255 (unrounded) and straight alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plate {
    rgb: [f64; 3],
    alpha: f64,
}

impl Plate {
    const TRANSPARENT: Plate = Plate { rgb: [0.0; 3], alpha: 0.0 };

    fn to_hex(self) -> Hex {
        let [r, g, b] = self.rgb.map(round_byte);
        Hex::new(r, g, b)
    }

    /// `#rrggbb`, with the alpha byte appended when it is not opaque.
    fn to_hex_alpha(self) -> Hex {
        let alpha = (self.alpha < 1.0).then(|| round_byte(self.alpha * 255.0));
        Hex { alpha, ..self.to_hex() }
    }
}

/// The tokens a theme paints over the stylesheets' own.
struct Tokens<'a> {
    painted: &'a HashMap<String, String>,
    sheet: &'static Scope,
}

impl Tokens<'_> {
    fn get(&self, name: &str) -> Option<&str> {
        self.painted.get(name).map(String::as_str).or_else(|| self.sheet.get(name).copied())
    }
}

/// The arguments of a CSS function call, split at its top-level commas (parentheses only), each trimmed.
fn args(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0_i32;
    let mut start = 0;
    for (at, c) in body.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(js_trim(&body[start..at]));
                start = at + 1;
            }
            _ => {}
        }
    }
    out.push(js_trim(&body[start..]));
    out
}

/// `top` laid over `bottom` (both possibly translucent).
fn over(top: Plate, bottom: Plate) -> Plate {
    let alpha = top.alpha + bottom.alpha * (1.0 - top.alpha);
    if alpha == 0.0 {
        return Plate::TRANSPARENT;
    }
    let rgb = [0, 1, 2].map(|at| (top.rgb[at] * top.alpha + bottom.rgb[at] * bottom.alpha * (1.0 - top.alpha)) / alpha);
    Plate { rgb, alpha }
}

fn parse_hex(value: &str) -> Option<Plate> {
    let digits = value.strip_prefix('#')?;
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) || !matches!(digits.len(), 3 | 6 | 8) {
        return None;
    }
    let hex = Hex::parse(value)?;
    Some(Plate { rgb: hex.rgb.map(f64::from), alpha: hex.alpha.map_or(1.0, |alpha| f64::from(alpha) / 255.0) })
}

/// `name(body)` when `value` is one call of a lowercase function name, as the reference's `^([a-z-]+)\((.*)\)$`.
fn call(value: &str) -> Option<(&str, &str)> {
    let name_end = value.find(|c: char| !(c.is_ascii_lowercase() || c == '-'))?;
    if name_end == 0 || !value[name_end..].starts_with('(') || !value.ends_with(')') || value.len() < name_end + 2 {
        return None;
    }
    Some((&value[..name_end], &value[name_end + 1..value.len() - 1]))
}

/// `Number(text)` for the plain decimals these expressions hold.
fn number(text: &str) -> f64 {
    text.parse().unwrap_or(f64::NAN)
}

/// A colour expression (hex, `rgb()`/`rgba()`, `transparent`, `var()` with fallback, `color-mix(in srgb, …)`, layered
/// backgrounds of uniform `linear-gradient(c, c)` over a colour) over `tokens`; `None` for `currentColor`, which is
/// whatever ink the element inherits.
fn evaluate(expression: &str, tokens: &Tokens<'_>, trail: &[&str]) -> Option<Plate> {
    let value = js_trim(expression);
    let layers = args(value);
    if layers.len() > 1 {
        let mut painted = Plate::TRANSPARENT;
        for layer in layers.iter().rev() {
            let paint = match call(layer) {
                Some(("linear-gradient", body)) => args(body)[0],
                _ => layer,
            };
            let color = evaluate(paint, tokens, trail)?;
            // Each layer lands in the 8-bit plate the next one is blended onto.
            let laid = over(color, painted);
            painted = Plate { rgb: laid.rgb.map(f64::round), alpha: laid.alpha };
        }
        return Some(painted);
    }
    if value == "transparent" {
        return Some(Plate::TRANSPARENT);
    }
    if value == "currentColor" {
        return None;
    }
    if let Some(hex) = parse_hex(value) {
        return Some(hex);
    }
    match call(value) {
        Some(("rgb" | "rgba", body)) => {
            let parts: Vec<&str> = body.split(|c: char| c.is_whitespace() || c == ',' || c == '/').filter(|part| !part.is_empty()).collect();
            let channel = |at: usize| parts.get(at).map_or(f64::NAN, |part| number(part));
            let alpha = parts.get(3).map_or(1.0, |part| match part.strip_suffix('%') {
                Some(percent) => number(percent) / 100.0,
                None => number(part),
            });
            Some(Plate { rgb: [channel(0), channel(1), channel(2)], alpha })
        }
        Some(("var", body)) => {
            let parts = args(body);
            let name = parts[0];
            match tokens.get(name) {
                Some(known) if !trail.contains(&name) => {
                    let deeper: Vec<&str> = trail.iter().copied().chain([name]).collect();
                    evaluate(known, tokens, &deeper)
                }
                _ => match parts.get(1) {
                    Some(fallback) => evaluate(fallback, tokens, trail),
                    None => panic!("reading-surfaces: {name} has no value"),
                },
            }
        }
        Some(("color-mix", body)) => {
            let parts = args(body);
            let (space, first, second) = (parts[0], parts.get(1).copied().unwrap_or(""), parts.get(2).copied().unwrap_or(""));
            assert!(space == "in srgb", "reading-surfaces: {value}");
            let (a_color, a_weight) = weighted(first);
            let (b_color, b_weight) = weighted(second);
            let p = a_weight.unwrap_or(match b_weight {
                None => 0.5,
                Some(weight) => 1.0 - weight,
            });
            let x = evaluate(a_color, tokens, trail)?;
            let y = evaluate(b_color, tokens, trail)?;
            // CSS Color 5: interpolated with premultiplied alpha.
            let alpha = x.alpha * p + y.alpha * (1.0 - p);
            if alpha == 0.0 {
                return Some(Plate::TRANSPARENT);
            }
            let rgb = [0, 1, 2].map(|at| (x.rgb[at] * x.alpha * p + y.rgb[at] * y.alpha * (1.0 - p)) / alpha);
            Some(Plate { rgb, alpha })
        }
        _ => panic!("reading-surfaces: cannot read {value}"),
    }
}

/// A `color-mix()` argument split as the reference's `^(.*?)\s+([\d.]+)%$`: the colour and its weight (0 to 1).
fn weighted(arg: &str) -> (&str, Option<f64>) {
    let Some(before) = arg.strip_suffix('%') else { return (arg, None) };
    let digits_start = before.char_indices().rev().find(|(_, c)| !(c.is_ascii_digit() || *c == '.')).map_or(0, |(at, c)| at + c.len_utf8());
    let digits = &before[digits_start..];
    let color = &before[..digits_start];
    if digits.is_empty() || !color.ends_with(char::is_whitespace) {
        return (arg, None);
    }
    (color.trim_end(), Some(number(digits) / 100.0))
}

/// The browser composites in 8 bits: a translucent paint's alpha is a byte, as its colour is.
fn flat(color: Plate, under: Hex) -> Hex {
    let opaque = color.to_hex();
    if color.alpha >= 1.0 { opaque } else { blend(opaque, under, f64::from(round_byte(color.alpha * 255.0)) / 255.0) }
}

/// A group opacity a plate and its ink are drawn at: the plate before it, and what it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Veil {
    pub opacity: f64,
    pub plate: Hex,
    pub under: Hex,
}

/// A surface an ink is read on, as drawn: its opaque colour, and its veil when it has one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Backdrop {
    pub id: &'static str,
    pub color: Hex,
    pub veil: Option<Veil>,
}

fn compose(painted: &HashMap<String, String>, mode: Mode) -> Vec<Backdrop> {
    let tokens = Tokens { painted, sheet: stylesheet_scope(mode) };
    let base = if mode == Mode::Light { Hex::WHITE } else { Hex::BLACK };
    let mut composed: Vec<Backdrop> = Vec::with_capacity(SURFACES.len());
    for surface in &SURFACES {
        let under = if surface.id == "canvas" {
            base
        } else {
            let over = surface.over.unwrap_or("canvas");
            composed.iter().find(|backdrop| backdrop.id == over).map_or(base, |backdrop| backdrop.color)
        };
        let paint = evaluate(surface.paint, &tokens, &[]).unwrap_or_else(|| panic!("reading-surfaces: {} has no colour", surface.id));
        let plate = flat(paint, under);
        let backdrop = match surface.veil {
            None => Backdrop { id: surface.id, color: plate, veil: None },
            Some(opacity) => Backdrop { id: surface.id, color: blend(plate, under, opacity), veil: Some(Veil { opacity, plate, under }) },
        };
        composed.push(backdrop);
    }
    composed
}

/// The canvas (the reading sheet) as drawn under these tokens.
pub(crate) fn canvas_color(painted: &HashMap<String, String>, mode: Mode) -> Hex {
    compose(painted, mode)[0].color
}

/// The colour an ink is painted in under these tokens; `None` when it is the inherited ink (reply-bold unset), which is
/// guarded as that ink.
pub(crate) fn ink_color(ink: &Ink, painted: &HashMap<String, String>, mode: Mode) -> Option<Hex> {
    let tokens = Tokens { painted, sheet: stylesheet_scope(mode) };
    evaluate(ink.paint, &tokens, &[]).map(Plate::to_hex_alpha)
}

/// The surfaces an ink is read on, in the reference's order.
pub(crate) fn ink_backdrops(ink: &Ink, painted: &HashMap<String, String>, mode: Mode) -> Vec<Backdrop> {
    let composed = compose(painted, mode);
    SURFACES.iter().zip(composed).filter(|(surface, _)| surface.inks.contains(&ink.id)).map(|(_, backdrop)| backdrop).collect()
}

/// `color` with its alpha flattened over `under` (opaque colours unchanged).
pub(crate) fn flatten(color: Hex, under: Hex) -> Hex {
    match color.alpha {
        Some(alpha) => blend(color.opaque(), under, f64::from(alpha) / 255.0),
        None => color,
    }
}

/// The contrast an ink is read at on a backdrop: laid over its plate, and with the plate under the veil when it has
/// one.
pub(crate) fn drawn_contrast(ink: Hex, backdrop: &Backdrop) -> f64 {
    let laid = flatten(ink, backdrop.veil.map_or(backdrop.color, |veil| veil.plate));
    let drawn = match backdrop.veil {
        Some(veil) => blend(laid, veil.under, veil.opacity),
        None => laid,
    };
    contrast_ratio(drawn, backdrop.color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_surface_lies_over_an_earlier_one_and_reads_known_inks() {
        for (at, surface) in SURFACES.iter().enumerate() {
            if let Some(over) = surface.over {
                assert!(SURFACES[..at].iter().any(|earlier| earlier.id == over), "{} lies over {over}", surface.id);
            }
            for ink in surface.inks {
                assert!(INKS.iter().any(|known| known.id == *ink), "{} reads {ink}", surface.id);
            }
        }
        for wash in &WASHES {
            assert!(wash.surfaces.iter().all(|id| SURFACES.iter().any(|surface| surface.id == *id)));
        }
    }

    #[test]
    fn the_builtin_look_composes_as_drawn() {
        let none = HashMap::new();
        assert_eq!(canvas_color(&none, Mode::Dark), Hex::new(0x11, 0x11, 0x13));
        assert_eq!(canvas_color(&none, Mode::Light), Hex::new(0xfc, 0xfc, 0xfc));
        // reply-bold unset is the inherited ink.
        assert_eq!(ink_color(ink_named("reply-bold"), &none, Mode::Dark), None);
        assert_eq!(ink_color(ink_named("accent-text"), &none, Mode::Dark), Some(Hex::WHITE));
        // The route word mixes danger and warning half and half.
        assert_eq!(ink_color(ink_named("route-ultra"), &none, Mode::Dark), Some(Hex::new(0xff, 0x92, 0x4c)));
        let danger = ink_backdrops(ink_named("danger"), &none, Mode::Dark);
        let ids: Vec<&str> = danger.iter().map(|backdrop| backdrop.id).collect();
        assert_eq!(
            ids,
            ["canvas", "notice-error", "diff-removed", "diff-removed-on-row", "danger-button", "danger-button-hover", "danger-button-pressed", "drop-label"]
        );
        let drop = danger.last().and_then(|backdrop| backdrop.veil);
        assert_eq!(drop.map(|veil| veil.opacity), Some(0.9));
    }

    #[test]
    fn reads_weights_like_the_reference() {
        assert_eq!(weighted("var(--mx-text) 5%"), ("var(--mx-text)", Some(0.05)));
        assert_eq!(weighted("#352530  87.5%"), ("#352530", Some(0.875)));
        assert_eq!(weighted("rgb(0 0 0 / 35%)"), ("rgb(0 0 0 / 35%)", None));
        assert_eq!(weighted("#fff"), ("#fff", None));
        assert_eq!(call("var(--a, var(--b))"), Some(("var", "--a, var(--b)")));
        assert_eq!(call("currentColor"), None);
    }
}
