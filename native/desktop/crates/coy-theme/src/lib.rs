//! The desktop's theme builder, the part without GPUI (ADR 0015, decision 7).
//!
//! Mixdog's theme file stays the format a person edits. This crate reads it ([`ThemeFile::parse`]), applies Mixdog's
//! contrast guard to it ([`ThemeFile::resolve`]), lays its roles on the `--mx-*` tokens as Mixdog did, and evaluates
//! Mixdog's token sheets (`01-tokens.css` and `ui-tokens.css`) to the final value of every token in either mode
//! ([`TokenSet::build`]). The token sheets, the presets and the schema are embedded from `native/desktop/assets/theme`,
//! which stays their one source, so an upstream merge that changes them changes Coy.
//!
//! Chromium, Mixdog's renderer, is the oracle: `tools/golden.mjs` runs Mixdog's own TypeScript for each preset, loads
//! the token sheets with its output in Chromium, and records every token's computed value under `tests/golden`; the
//! tests compare [`TokenSet::build`] with each of those files.

pub mod color;
pub mod css;
pub mod file;
mod literal;
pub mod presets;
mod syntax;
pub mod tokens;

pub use color::{Hex, Rgba};
pub use css::{Token, Value};
pub use file::{Adjustment, ProblemCode, ResolvedTheme, Role, RoleColors, ThemeFile, ThemeProblem};
pub use presets::Preset;
pub use tokens::{Mode, TokenSet};
