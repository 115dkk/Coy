//! The colours of code, from the theme's own inks for it (`--mx-syntax-*`, or those of the mode). The Kit asks its theme for them in the editor, in a diff and in
//! the code blocks of a reply, so all three look the same.

use std::sync::Arc;

use coy_theme::color::{Hex, Rgba, blend, contrast_ratio};
use coy_theme::{Mode, TokenSet};
use gpui_kit::component::Theme;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::{App, Global, Hsla, hsla};
use serde_json::{Value, json};

use crate::theme::{self, AppTheme};

/// What the Kit's grammars name, and the ink of the theme that it wears. What is not here is drawn as plain code: an operator, a bracket, a
/// variable, which would colour every word of a line, and a block of code in Markdown, whose own words have their inks.
const INKS: &[(&str, &str)] = &[
    ("attribute", "meta"),
    ("boolean", "number"),
    ("comment", "comment"),
    ("comment_doc", "comment"),
    ("constant", "number"),
    ("constructor", "type"),
    ("embedded", "variable"),
    ("enum", "type"),
    ("function", "function"),
    ("keyword", "keyword"),
    ("label", "control"),
    ("link_text", "keyword"),
    ("link_uri", "string"),
    ("number", "number"),
    ("preproc", "meta"),
    ("property", "variable"),
    ("punctuation.list_marker", "control"),
    ("punctuation.special", "control"),
    ("string", "string"),
    ("string.escape", "control"),
    ("string.regex", "meta"),
    ("string.special", "string"),
    ("string.special.symbol", "number"),
    ("tag", "keyword"),
    ("tag.doctype", "comment"),
    ("text.code.span", "string"),
    ("title", "keyword"),
    ("type", "type"),
    ("variable.special", "variable"),
    ("variant", "type"),
];

/// An ink for code: what a theme says, else that of the mode.
fn css(mode: Mode, name: &str) -> String {
    format!("var(--mx-syntax-{name}, var(--mx-tone-{}-syntax-{name}))", mode.name())
}

fn ink(tokens: &TokenSet, name: &str) -> Option<Hsla> {
    theme::color(tokens, &css(tokens.mode(), name))
}

/// The Kit's theme for code. Its types can only be made by reading one.
fn highlight_theme(tokens: &TokenSet) -> Option<HighlightTheme> {
    let color = |css: &str| theme::color(tokens, css).map(|color| json!(color));
    let mut syntax: serde_json::Map<String, Value> =
        INKS.iter().filter_map(|(what, name)| Some(((*what).to_owned(), json!({ "color": ink(tokens, name)? })))).collect();
    syntax.insert("emphasis".to_owned(), json!({ "font_style": "italic" }));
    syntax.insert("emphasis.strong".to_owned(), json!({ "font_weight": 700 }));
    if let Some(title) = syntax.get_mut("title") {
        title["font_weight"] = json!(700);
    }
    let style = json!({
        "editor.background": color("var(--mx-workspace-sheet)"),
        "editor.foreground": color("var(--mx-code-ink, var(--mx-text))"),
        "editor.active_line.background": color("color-mix(in srgb, var(--mx-text) 4%, transparent)"),
        "editor.line_number": color("var(--mx-text-muted)"),
        "editor.active_line_number": color("var(--mx-text)"),
        "syntax": syntax,
    });
    let appearance = if tokens.mode() == Mode::Dark { "dark" } else { "light" };
    serde_json::from_value(json!({ "name": "Coy", "appearance": appearance, "style": style }))
        .inspect_err(|error| log::error!("the colours of code: {error}"))
        .ok()
}

/// What stands behind the words of a line that went, and of the one that came in its place.
#[derive(Clone, Copy, Debug)]
pub struct WordMarks {
    pub gone: Hsla,
    pub come: Hsla,
}

impl Global for WordMarks {}

impl WordMarks {
    /// The colour of what happened to the line, so deep in the dark and so pale in the light that every ink of the code can be read on it, and
    /// that it is seen on the wash of the line without crying out.
    fn of(tokens: &TokenSet) -> WordMarks {
        let mode = tokens.mode();
        let color = |css: &str| theme::color(tokens, css).unwrap_or_default();
        let names = INKS.iter().map(|(_, name)| css(mode, name)).chain([PLAIN.to_owned()]);
        let inks: Vec<Hex> = names.map(|css| hex_of(color(&css))).collect();
        let sheet = hex_of(color("var(--mx-workspace-sheet)"));
        let mark = |status: Hsla| {
            let line = blend(hex_of(status), sheet, WASH);
            let fits = |plate: &Hsla| {
                let plate = hex_of(*plate);
                contrast_ratio(plate, line) <= SEEN && inks.iter().all(|ink| contrast_ratio(*ink, plate) >= READS)
            };
            let (full, away) = if mode == Mode::Dark { (0.85, -1.) } else { (0.5, 1.) };
            (0..=100).map(|step| hsla(status.h, status.s.min(full), 0.5 + away * step as f32 / 200., 1.)).find(fits).unwrap_or_default()
        };
        WordMarks { gone: mark(color("var(--mx-danger)")), come: mark(color("var(--mx-success)")) }
    }
}

/// How strongly the Kit washes a line that changed.
const WASH: f64 = 0.12;
/// How far a changed word stands out from its line, at the most.
const SEEN: f64 = 1.3;
/// How far an ink stands out from what it lies on, at the least. A little over the 4.5 that is asked for, since colours are rounded.
const READS: f64 = 4.6;
/// The ink of code that has none of its own.
const PLAIN: &str = "var(--mx-code-ink, var(--mx-text))";

fn hex_of(color: Hsla) -> Hex {
    let color = gpui_kit::Rgba::from(color);
    Rgba { r: color.r, g: color.g, b: color.b, a: 1. }.to_hex()
}

/// Gives the Kit the theme's inks for code. It is done whenever the theme is applied, for the Kit has colours of its own for each mode.
pub fn lay_on(cx: &mut App) {
    let tokens = TokenSet::build(AppTheme::global(cx).mode, None);
    cx.set_global(WordMarks::of(&tokens));
    if let Some(colours) = highlight_theme(&tokens) {
        Theme::update(cx, |theme| theme.highlight_theme = Arc::new(colours));
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use coy_theme::Value as Css;

    use super::*;

    #[test]
    fn code_can_be_read_in_both_themes() {
        for mode in [Mode::Dark, Mode::Light] {
            let tokens = TokenSet::build(mode, None);
            let color = |css: &str| match tokens.evaluate(css) {
                Some(Css::Color(color)) => color,
                other => panic!("{css} is {other:?}"),
            };
            let over = |color: Rgba, under: Hex| blend(Rgba { a: 1.0, ..color }.to_hex(), under, color.a.into());
            let sheet = color("var(--mx-workspace-sheet)").to_hex();
            // A page of code, the line with the cursor, and a block of code in a reply.
            let line = over(color("color-mix(in srgb, var(--mx-text) 4%, transparent)"), sheet);
            let block = over(color("var(--mx-code-surface, var(--mx-bg-layer-1))"), sheet);
            // A line of a diff, as the Kit washes it, and the words in it that changed.
            let [added, removed] = ["var(--mx-success)", "var(--mx-danger)"].map(|status| over(Rgba { a: 0.12, ..color(status) }, sheet));
            let words = WordMarks::of(&tokens);
            let [came, gone] = [words.come, words.gone].map(hex_of);
            for (word, line) in [(came, added), (gone, removed)] {
                let seen = contrast_ratio(word, line);
                assert!(word != line && seen >= 1.08, "a changed word is to be seen on its line, {}: {word:?} on {line:?} {seen}", mode.name());
            }
            let places = [
                ("sheet", sheet),
                ("line", line),
                ("block", block),
                ("added line", added),
                ("removed line", removed),
                ("added word", came),
                ("removed word", gone),
            ];
            for (what, name) in INKS.iter().chain(&[("plain code", "")]) {
                let ink = if name.is_empty() { color(PLAIN) } else { color(&css(mode, name)) }.to_hex();
                for (place, under) in places {
                    let ratio = contrast_ratio(ink, under);
                    assert!(ratio >= 4.5, "{what} on the {place}, {}: {ratio}", mode.name());
                }
            }
            for ink in ["var(--mx-text-muted)", "var(--mx-code-ink, var(--mx-text))"] {
                assert!(contrast_ratio(over(color(ink), sheet), sheet) >= 4.5, "{ink} {}", mode.name());
            }
        }
    }

    #[test]
    fn every_ink_reaches_the_kit() {
        for mode in [Mode::Dark, Mode::Light] {
            let tokens = TokenSet::build(mode, None);
            let colours = highlight_theme(&tokens).unwrap();
            for (what, name) in INKS {
                let what = if *what == "comment_doc" { "comment.doc" } else { *what };
                assert_eq!(colours.style(what).and_then(|style| style.color), ink(&tokens, name), "{what}");
            }
            assert!(colours.style.editor_background.is_some() && colours.style.editor_active_line.is_some());
            assert_eq!(colours.style("operator").and_then(|style| style.color), None);
        }
    }
}
