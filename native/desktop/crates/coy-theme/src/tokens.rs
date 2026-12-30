//! Where each theme role lands on the `--mx-*` tokens (Mixdog's `theme-tokens.ts`), and [`TokenSet`]: the final value
//! of every interface token in one mode, with or without a theme.
//!
//! Only the roles a theme decides are painted; every other token keeps the token sheets' own declaration, and every
//! default that refers to a painted token through `var()` follows it, as it did in the browser. Mixdog's skins do not
//! exist in Coy, so the tokens a skin would have owned are painted as with no skin on.

use std::collections::BTreeMap;

use crate::color::{Hex, Rgba};
use crate::css::{self, Painted, Sheet, Token, Value};
use crate::file::{Adjustment, Role, ThemeFile};

/// Light or dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Dark,
    Light,
}

impl Mode {
    /// `"dark"` or `"light"`, as the theme file and Mixdog's `data-mixdog-theme` write it.
    pub const fn name(self) -> &'static str {
        match self {
            Mode::Dark => "dark",
            Mode::Light => "light",
        }
    }

    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

/// Who declares a token in Mixdog: the theme's base selector, or the one that stepped aside under a skin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    Base,
    Skin,
}

/// How a token's value comes from the role colours.
#[derive(Clone, Copy, Debug)]
enum Source {
    /// The role's own colour.
    Own,
    /// `color-mix(in srgb, <a> <percent>%, <b>)`, `b` a role or `transparent`.
    Mix(Role, u8, Option<Role>),
    /// A translucent role flattened over another role's opaque colour.
    Flatten(Role, Role),
}

struct Rule {
    token: &'static str,
    source: Source,
    owner: Owner,
}

const fn own(token: &'static str, owner: Owner) -> Rule {
    Rule { token, source: Source::Own, owner }
}

const fn derived(token: &'static str, source: Source, owner: Owner) -> Rule {
    Rule { token, source, owner }
}

/// The tokens each role paints (`ROLE_TOKENS`), in [`Role::ALL`] order.
static ROLE_TOKENS: [(Role, &[Rule]); Role::COUNT] = {
    use Owner::{Base, Skin};
    use Source::{Flatten, Mix};
    [
        (Role::Background, &[own("--mx-bg-deep", Skin), own("--mx-workspace-sheet", Skin)]),
        (Role::Surface, &[own("--mx-bg-base", Skin)]),
        (
            Role::SurfaceRaised,
            &[
                own("--mx-bg-layer-1", Skin),
                derived("--mx-bg-layer-2", Mix(Role::SurfaceRaised, 95, Some(Role::Text)), Skin),
                derived("--mx-bg-layer-3", Mix(Role::SurfaceRaised, 90, Some(Role::Text)), Skin),
            ],
        ),
        (Role::Sidebar, &[own("--mx-window-band", Skin)]),
        (Role::Text, &[own("--mx-text", Skin)]),
        (Role::TextMuted, &[own("--mx-text-muted", Skin)]),
        // Guarded against the theme's surfaces.
        (Role::ReplyBold, &[own("--mx-reply-bold", Skin)]),
        (Role::Border, &[own("--mx-border", Skin), derived("--mx-border-muted", Mix(Role::Border, 72, None), Skin)]),
        (Role::BorderStrong, &[own("--mx-border-strong", Skin)]),
        (Role::Accent, &[own("--mx-text-accent", Base)]),
        (Role::AccentFill, &[own("--mx-accent-bg", Skin)]),
        (Role::AccentText, &[own("--mx-accent-fg", Skin)]),
        (Role::Link, &[own("--mx-md-code", Base)]),
        (Role::Selection, &[own("--mx-selection", Base)]),
        (Role::FocusRing, &[own("--mx-focus", Skin)]),
        (Role::Hover, &[own("--mx-hover", Skin), derived("--mx-hover-opaque", Flatten(Role::Hover, Role::Surface), Skin)]),
        (Role::Selected, &[own("--mx-pressed", Skin), derived("--mx-pressed-opaque", Flatten(Role::Selected, Role::Surface), Skin)]),
        (Role::Danger, &[own("--mx-danger", Skin), derived("--mx-danger-bg", Mix(Role::Danger, 16, Some(Role::Background)), Skin)]),
        (Role::Warning, &[own("--mx-warning", Base), derived("--mx-warning-bg", Mix(Role::Warning, 16, Some(Role::Background)), Base)]),
        (
            Role::Success,
            &[
                own("--mx-success", Base),
                derived("--mx-success-bg", Mix(Role::Success, 16, Some(Role::Background)), Base),
                derived("--mx-success-border", Mix(Role::Success, 45, None), Base),
            ],
        ),
        (Role::CodeBackground, &[own("--mx-code-surface", Skin)]),
        (Role::CodeText, &[own("--mx-code-ink", Skin)]),
        (Role::UserBubble, &[own("--mx-user-bubble", Skin)]),
        (Role::Scrollbar, &[own("--mx-scrollbar-thumb", Skin), derived("--mx-scrollbar-thumb-hover", Mix(Role::Scrollbar, 70, Some(Role::Text)), Skin)]),
        (Role::Scrim, &[own("--mx-scrim", Base)]),
        (Role::TerminalBackground, &[own("--mx-terminal-bg", Base)]),
        (Role::TerminalText, &[own("--mx-terminal-fg", Base)]),
    ]
};

fn role_tokens(role: Role) -> &'static [Rule] {
    ROLE_TOKENS[role.index()].1
}

/// A token declaration a theme paints.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PaintedToken {
    pub name: String,
    pub value: String,
    pub owner: Owner,
}

/// The token declarations a theme paints (`paintedTokens`): its decided roles' tokens, and the inks no role names that
/// the guard fitted and the washes it thinned, which stepped aside under a skin as the role inks do.
pub(crate) fn painted_tokens(colors: &[Hex; Role::COUNT], supplied: &[Role], derived: &[(String, String)]) -> Vec<PaintedToken> {
    let color = |role: Role| colors[role.index()];
    let mut out = Vec::new();
    for &role in supplied {
        for rule in role_tokens(role) {
            let value = match rule.source {
                Source::Own => color(role).to_string(),
                Source::Mix(a, percent, b) => {
                    let b = b.map_or_else(|| "transparent".to_owned(), |b| color(b).to_string());
                    format!("color-mix(in srgb, {} {percent}%, {b})", color(a))
                }
                Source::Flatten(top, under) => crate::file::flatten(color(top), color(under).opaque()).to_string(),
            };
            out.push(PaintedToken { name: rule.token.to_owned(), value, owner: rule.owner });
        }
    }
    out.extend(derived.iter().map(|(name, value)| PaintedToken { name: name.clone(), value: value.clone(), owner: Owner::Skin }));
    out
}

/// The final value of every custom property the token sheets declare on the root (every `--mx-*` token, the title
/// bar's height and `--vvh`), and of every token a theme paints, in one mode.
#[derive(Clone, Debug, PartialEq)]
pub struct TokenSet {
    mode: Mode,
    tokens: BTreeMap<String, Token>,
    root_font: f32,
    adjustments: Vec<Adjustment>,
}

impl TokenSet {
    /// The tokens in `mode`, under `theme` when one is on. A single-appearance theme brings its own mode, as Mixdog
    /// switched the app to it.
    pub fn build(mode: Mode, theme: Option<&ThemeFile>) -> TokenSet {
        TokenSet::build_with(mode, theme, &[])
    }

    /// The same with `own` declared on the root element itself, over everything else, as Mixdog set a person's text sizes
    /// (`--mx-ui-scale`, `--mx-code-scale`).
    pub fn build_with(mode: Mode, theme: Option<&ThemeFile>, own: &[(&str, String)]) -> TokenSet {
        let resolved = theme.map(|theme| theme.resolve(mode));
        let mode = resolved.as_ref().map_or(mode, |resolved| resolved.mode);
        // A theme's declarations sit on `:root[data-mixdog-user-theme][data-mixdog-theme]` and, for the tokens a skin
        // would own, the same with `:not([data-mixdog-skin])`, which outranks it.
        let mut painted: Vec<Painted> = resolved
            .as_ref()
            .map(|resolved| {
                let specificity = |owner| if owner == Owner::Skin { 4 } else { 3 };
                resolved
                    .painted_tokens()
                    .into_iter()
                    .map(|token| Painted { specificity: specificity(token.owner), name: token.name, value: token.value })
                    .collect()
            })
            .unwrap_or_default();
        if theme.is_none() && mode == Mode::Light {
            let built_in = Sheet::tokens().own_light.iter();
            painted.extend(built_in.map(|it| Painted { specificity: 3, name: it.name.clone(), value: it.value.clone() }));
        }
        painted.extend(own.iter().map(|(name, value)| Painted { specificity: 5, name: (*name).to_owned(), value: value.clone() }));
        let evaluated = Sheet::tokens().cascade(mode, &painted).evaluate();
        TokenSet {
            mode,
            tokens: evaluated.tokens,
            root_font: evaluated.root_font as f32,
            adjustments: resolved.map(|resolved| resolved.adjustments).unwrap_or_default(),
        }
    }

    /// The mode the tokens are for (a single-appearance theme's own).
    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.tokens.get(name).map(|token| &token.value)
    }

    /// A token's computed CSS text, as Chromium serialises the custom property: its declaration with every `var()`
    /// replaced.
    pub fn css(&self, name: &str) -> Option<&str> {
        self.tokens.get(name).map(|token| token.css.as_str())
    }

    pub fn color(&self, name: &str) -> Option<Rgba> {
        match self.get(name)? {
            Value::Color(color) => Some(*color),
            _ => None,
        }
    }

    /// A length in px.
    pub fn length(&self, name: &str) -> Option<f32> {
        match self.get(name)? {
            Value::Length(px) => Some(*px),
            _ => None,
        }
    }

    pub fn number(&self, name: &str) -> Option<f32> {
        match self.get(name)? {
            Value::Number(number) => Some(*number),
            _ => None,
        }
    }

    /// A value the evaluator keeps as text (font stacks, shadows, easing curves, durations, …).
    pub fn raw(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Value::Raw(text) => Some(text),
            _ => None,
        }
    }

    /// Every token by name, in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Token)> {
        self.tokens.iter().map(|(name, token)| (name.as_str(), token))
    }

    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    /// The root element's font size in px, which `rem` refers to (the token sheets set it from `--mx-font-ui`).
    pub fn root_font_size(&self) -> f32 {
        self.root_font
    }

    /// What the contrast guard changed in the theme, for Settings to report.
    pub fn adjustments(&self) -> &[Adjustment] {
        &self.adjustments
    }

    /// A CSS value with its `var()` references read from these tokens, then read as a token is (for the component
    /// rules the token sheets declare outside the root, such as the button tokens); `None` when a reference has
    /// neither a value nor a fallback.
    pub fn evaluate(&self, value: &str) -> Option<Value> {
        css::evaluate_with(value, |name| self.tokens.get(name).map(|token| token.css.clone()), f64::from(self.root_font))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_role_table_is_in_role_order() {
        for (at, (role, rules)) in ROLE_TOKENS.iter().enumerate() {
            assert_eq!(*role, Role::ALL[at]);
            assert!(!rules.is_empty());
        }
    }

    #[test]
    fn the_builtin_tokens_in_both_modes() {
        let dark = TokenSet::build(Mode::Dark, None);
        let light = TokenSet::build(Mode::Light, None);
        assert_eq!(dark.len(), light.len());
        assert_eq!(dark.css("--mx-text"), Some("#e9e9e9"));
        assert_eq!(light.css("--mx-text"), Some("#222222"));
        assert_eq!(dark.length("--titlebar-height"), Some(35.0));
        assert_eq!(dark.length("--mx-font-ui"), Some(14.0));
        assert_eq!(dark.number("--mx-tooltip-z-index"), Some(10110.0));
        assert_eq!(dark.raw("--mx-reply-bold"), Some("currentColor"));
        assert_eq!(dark.raw("--vvh"), Some("100vh"));
        assert_eq!(dark.css("--mx-composer-surface"), Some("color-mix(in srgb, #222225 87.5%, #2a2a2d)"));
        assert_eq!(dark.raw("--mx-font-prose").map(|stack| stack.starts_with(" \"Pretendard Variable\"")), Some(true));
        assert_eq!(dark.root_font_size(), 14.0);
        assert!(dark.adjustments().is_empty());
    }

    #[test]
    fn a_persons_sizes_scale_the_type_ramp_and_nothing_else() {
        let own = [("--mx-ui-scale", "1.2".to_owned()), ("--mx-code-scale", "2".to_owned())];
        let (plain, scaled) = (TokenSet::build(Mode::Dark, None), TokenSet::build_with(Mode::Dark, None, &own));
        let near = |name: &str, expected: f32| assert!((scaled.length(name).unwrap() - expected).abs() < 0.01, "{name}: {:?}", scaled.get(name));
        near("--mx-font-ui", 16.8);
        near("--mx-line-prose", 31.2);
        near("--mx-font-code", 31.2);
        assert!((scaled.root_font_size() - 16.8).abs() < 0.01);
        for same in ["--titlebar-height", "--mx-radius-lg", "--mx-text"] {
            assert_eq!(scaled.get(same), plain.get(same), "{same}");
        }
    }

    #[test]
    fn a_theme_paints_only_what_it_decides() {
        let theme = ThemeFile::parse(r##"{"name": "Plain", "roles": {"surface": "#303030"}}"##).expect("the file reads");
        let tokens = TokenSet::build(Mode::Dark, Some(&theme));
        assert_eq!(tokens.css("--mx-bg-base"), Some("#303030"));
        // A default that refers to a painted token follows it.
        assert_eq!(tokens.css("--mx-popup-bg"), Some("#303030"));
        assert_eq!(tokens.css("--mx-composer-surface"), Some("color-mix(in srgb, #303030 87.5%, #2a2a2d)"));
        // An unpainted role keeps the sheet's value.
        assert_eq!(tokens.css("--mx-text"), Some("#e9e9e9"));
    }

    #[test]
    fn a_single_appearance_theme_brings_its_mode() {
        let theme = ThemeFile::parse(r##"{"name": "Day", "appearance": "light", "roles": {"accent": "#0a5fd1"}}"##).expect("the file reads");
        let tokens = TokenSet::build(Mode::Dark, Some(&theme));
        assert_eq!(tokens.mode(), Mode::Light);
        assert_eq!(tokens.css("--mx-text"), Some("#222222"));
        assert_eq!(tokens.css("--mx-text-accent"), Some("#0a5fd1"));
    }

    #[test]
    fn evaluates_component_values_against_the_tokens() {
        let tokens = TokenSet::build(Mode::Dark, None);
        let hover = tokens.evaluate("color-mix(in srgb, var(--mx-accent-bg) 86%, white)");
        let Some(Value::Color(color)) = hover else { panic!("a colour: {hover:?}") };
        assert!((color.r - (25.0 / 255.0 * 0.86 + 0.14)).abs() < 1e-5);
        assert_eq!(tokens.evaluate("var(--mx-control-md)"), Some(Value::Length(32.0)));
        assert_eq!(tokens.evaluate("var(--nope)"), None);
    }
}
