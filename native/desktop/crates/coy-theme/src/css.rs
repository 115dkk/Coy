//! The token sheets (`01-tokens.css` and `ui-tokens.css`, embedded from `native/desktop/assets/theme/css`): a small
//! reader for the custom properties they declare on the root, and an evaluator that gives each its final value the way
//! Chromium computes it.
//!
//! Three selectors declare tokens: `:root` (the dark default, also in the selector list it shares with the chat
//! scope), `:root[data-mixdog-theme="light"]`, which overrides it in light, and the same for the built-in look alone.
//! Component rules, media queries, pseudo-elements and the ligature switch are not tokens and are skipped. A theme's
//! declarations sit on more specific root selectors and override both.
//!
//! A custom property's computed value is its declared text (trimmed) with every `var()` replaced by the referenced
//! property's computed value, or by its fallback when that property is missing or invalid; a property in a reference
//! cycle is invalid, as is one whose `var()` has nothing to fall back on. The text between references is kept as
//! written, line breaks included, as Chromium keeps it. (Chromium also puts `/**/` between a substituted value and a
//! token written flush against it that the two would merge with, as in `var(--a)var(--b)`; the token sheets have no
//! such reference, and this reader does not.) That text is then read as a colour, a length (px, or rem at the root's
//! font size, through `calc()`), a number, or else kept as text.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

use crate::color::{self, Rgba};
use crate::syntax::{self, Cv};
use crate::tokens::Mode;

/// A token's final value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Color(Rgba),
    /// Pixels.
    Length(f32),
    Number(f32),
    /// What the evaluator does not compute (font stacks, shadows, easing curves, durations, gradients, viewport and
    /// font-relative lengths, `currentColor`): the text after `var()` substitution.
    Raw(String),
}

/// A token: its computed CSS text (as Chromium serialises the custom property) and its value.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub css: String,
    pub value: Value,
}

const TOKENS_CSS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/theme/css/01-tokens.css"));
const UI_TOKENS_CSS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/theme/css/ui-tokens.css"));

const ROOT: &str = ":root";
const LIGHT: &str = ":root[data-mixdog-theme=\"light\"]";
/// The built-in light look, without a theme or a skin.
const OWN_LIGHT: &str = ":root[data-mixdog-theme=\"light\"]:not([data-mixdog-user-theme]):not([data-mixdog-skin])";

/// The font size CSS starts from (`medium`), which `rem` and `em` on the root's own `font-size` resolve against.
const INITIAL_FONT_SIZE: f64 = 16.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Declaration {
    pub name: String,
    pub value: String,
    pub important: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Rule {
    pub selectors: Vec<String>,
    pub declarations: Vec<Declaration>,
}

/// The root declarations of the token sheets, in source order.
#[derive(Debug)]
pub(crate) struct Sheet {
    root: Vec<Declaration>,
    light: Vec<Declaration>,
    /// Those that a theme takes away.
    pub own_light: Vec<Declaration>,
}

/// A theme's declaration, on its root selector: `specificity` orders the two Mixdog used (the base one, then the one
/// that steps aside under a skin, which Coy does not have and so always applies).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Painted {
    pub name: String,
    pub value: String,
    pub specificity: u8,
}

impl Sheet {
    /// The two embedded token files, read once.
    pub fn tokens() -> &'static Sheet {
        static SHEET: OnceLock<Sheet> = OnceLock::new();
        SHEET.get_or_init(|| Sheet::read(&[TOKENS_CSS, UI_TOKENS_CSS]))
    }

    pub fn read(sources: &[&str]) -> Sheet {
        let mut root = Vec::new();
        let mut light = Vec::new();
        let mut own_light = Vec::new();
        for rule in sources.iter().flat_map(|source| rules(source)) {
            if rule.selectors.iter().any(|selector| selector == LIGHT) {
                light.extend(rule.declarations.iter().cloned());
            }
            if rule.selectors.iter().any(|selector| selector == OWN_LIGHT) {
                own_light.extend(rule.declarations.iter().cloned());
            }
            if rule.selectors.iter().any(|selector| selector == ROOT) {
                root.extend(rule.declarations);
            }
        }
        Sheet { root, light, own_light }
    }

    /// What the root declares in `mode` with `painted` on top: every custom property's declared text, and the root's
    /// `font-size`. Light overrides the root (more specific), a theme overrides both, and `!important` beats them all.
    pub fn cascade(&self, mode: Mode, painted: &[Painted]) -> Cascaded {
        let light: &[Declaration] = if mode == Mode::Light { &self.light } else { &[] };
        let mut theme: Vec<&Painted> = painted.iter().collect();
        theme.sort_by_key(|declaration| declaration.specificity);
        fn pairs(declarations: &[Declaration], important: bool) -> impl Iterator<Item = (&str, &str)> {
            declarations.iter().filter(move |d| d.important == important).map(Declaration::pair)
        }
        let mut ordered: Vec<(&str, &str)> = pairs(&self.root, false).collect();
        ordered.extend(pairs(light, false));
        ordered.extend(theme.iter().map(|d| (d.name.as_str(), d.value.as_str())));
        ordered.extend(pairs(&self.root, true));
        ordered.extend(pairs(light, true));
        let mut cascaded = Cascaded::default();
        for (name, value) in ordered {
            if name.starts_with("--") {
                cascaded.custom.insert(name.to_owned(), value.to_owned());
            } else if name.eq_ignore_ascii_case("font-size") {
                cascaded.font_size = Some(value.to_owned());
            }
        }
        cascaded
    }
}

impl Declaration {
    fn pair(&self) -> (&str, &str) {
        (&self.name, &self.value)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Cascaded {
    pub custom: HashMap<String, String>,
    pub font_size: Option<String>,
}

impl Cascaded {
    /// Every custom property's final value. One that is invalid at computed-value time (a cycle, or a `var()` with
    /// nothing to fall back on) is left out, as Chromium leaves it unset.
    pub fn evaluate(&self) -> Evaluated {
        let mut resolver = Resolver::new(&self.custom);
        let mut names: Vec<&String> = self.custom.keys().collect();
        names.sort();
        let computed: BTreeMap<String, String> = names.into_iter().filter_map(|name| resolver.resolve(name).map(|value| (name.clone(), value))).collect();
        let root_font = self
            .font_size
            .as_deref()
            .and_then(|value| substitute(value, &mut |name| computed.get(name).cloned()))
            .and_then(|value| root_font_size(&value))
            .unwrap_or(INITIAL_FONT_SIZE);
        let tokens = computed.into_iter().map(|(name, css)| (name, Token { value: classify(&css, root_font), css })).collect();
        Evaluated { tokens, root_font }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Evaluated {
    pub tokens: BTreeMap<String, Token>,
    /// The root element's font size in px: what `rem` is.
    pub root_font: f64,
}

/// The top-level style rules of a style sheet; at-rules (media queries among them) are skipped whole.
pub(crate) fn rules(source: &str) -> Vec<Rule> {
    // CSS Syntax 3 §3.3: CR, FF and CRLF become LF before anything else.
    let text = source.replace("\r\n", "\n").replace(['\r', '\x0c'], "\n");
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b' ' | b'\t' | b'\n' => at += 1,
            b'/' if bytes.get(at + 1) == Some(&b'*') => at = skip_comment(bytes, at),
            b'@' => {
                // A statement at-rule ends at `;`, a block at-rule at its block's end.
                let end = scan_until(bytes, at, b"{;");
                at = if bytes.get(end) == Some(&b'{') { closing_brace(bytes, end + 1) + 1 } else { end + 1 };
            }
            _ => {
                let open = scan_until(bytes, at, b"{");
                if open >= bytes.len() {
                    break;
                }
                let close = closing_brace(bytes, open + 1);
                out.push(Rule { selectors: selectors(&text[at..open]), declarations: declarations(&text[open + 1..close]) });
                at = close + 1;
            }
        }
    }
    out
}

fn selectors(prelude: &str) -> Vec<String> {
    split_top_level(prelude, b',')
        .into_iter()
        .map(|selector| selector.split_ascii_whitespace().collect::<Vec<_>>().join(" ").replace('\'', "\""))
        .filter(|selector| !selector.is_empty())
        .collect()
}

fn declarations(body: &str) -> Vec<Declaration> {
    let mut out = Vec::new();
    for piece in split_top_level(body, b';') {
        let piece = skip_space_and_comments(piece);
        let Some(colon) = piece.find(':') else { continue };
        let name = strip_comments(&piece[..colon]).trim().to_owned();
        if name.is_empty() {
            continue;
        }
        let mut value = trim_css(&piece[colon + 1..]);
        let mut important = false;
        if let Some(bang) = value.rfind('!')
            && value[bang + 1..].trim().eq_ignore_ascii_case("important")
        {
            important = true;
            value = trim_css(&value[..bang]);
        }
        out.push(Declaration { name, value: value.to_owned(), important });
    }
    out
}

fn trim_css(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n'])
}

fn skip_space_and_comments(text: &str) -> &str {
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches([' ', '\t', '\n']);
        match rest.strip_prefix("/*") {
            Some(comment) => rest = comment.find("*/").map_or("", |end| &comment[end + 2..]),
            None => return rest,
        }
    }
}

fn strip_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = rest[start + 2..].find("*/").map_or("", |end| &rest[start + 2 + end + 2..]);
    }
    out.push_str(rest);
    out
}

/// The index of the first of `stops` at nesting depth 0 from `at`, outside strings and comments (or the end).
fn scan_until(bytes: &[u8], mut at: usize, stops: &[u8]) -> usize {
    let mut depth = 0_usize;
    while at < bytes.len() {
        let byte = bytes[at];
        if depth == 0 && stops.contains(&byte) {
            return at;
        }
        match byte {
            b'"' | b'\'' => {
                at = skip_string(bytes, at);
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at = skip_comment(bytes, at);
                continue;
            }
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

/// The index of the `}` that closes a block whose contents start at `at` (the end of the text when it is not closed).
fn closing_brace(bytes: &[u8], mut at: usize) -> usize {
    let mut depth = 1_usize;
    while at < bytes.len() {
        match bytes[at] {
            b'"' | b'\'' => {
                at = skip_string(bytes, at);
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at = skip_comment(bytes, at);
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

fn skip_string(bytes: &[u8], at: usize) -> usize {
    let quote = bytes[at];
    let mut at = at + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            byte if byte == quote || byte == b'\n' => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

fn skip_comment(bytes: &[u8], at: usize) -> usize {
    let mut at = at + 2;
    while at + 1 < bytes.len() {
        if bytes[at] == b'*' && bytes[at + 1] == b'/' {
            return at + 2;
        }
        at += 1;
    }
    bytes.len()
}

/// `text` split at `separator` where it is outside brackets, strings and comments.
fn split_top_level(text: &str, separator: u8) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    let mut depth = 0_usize;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'"' | b'\'' => {
                at = skip_string(bytes, at);
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at = skip_comment(bytes, at);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            byte if byte == separator && depth == 0 => {
                out.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    out.push(&text[start..]);
    out
}

/// `var()` substitution over declared custom properties, with cycle detection.
struct Resolver<'a> {
    declared: &'a HashMap<String, String>,
    done: HashMap<String, Option<String>>,
    stack: Vec<String>,
    cyclic: HashSet<String>,
}

impl<'a> Resolver<'a> {
    fn new(declared: &'a HashMap<String, String>) -> Self {
        Resolver { declared, done: HashMap::new(), stack: Vec::new(), cyclic: HashSet::new() }
    }

    /// A custom property's computed value; `None` when it is undeclared or invalid.
    fn resolve(&mut self, name: &str) -> Option<String> {
        if let Some(done) = self.done.get(name) {
            return done.clone();
        }
        let declared = self.declared.get(name)?;
        if let Some(at) = self.stack.iter().position(|open| open == name) {
            // Every property from the first visit of `name` up the stack takes part in the cycle.
            self.cyclic.extend(self.stack[at..].iter().cloned());
            return None;
        }
        self.stack.push(name.to_owned());
        let substituted = substitute(declared, &mut |name| self.resolve(name));
        self.stack.pop();
        let computed = if self.cyclic.contains(name) { None } else { substituted };
        self.done.insert(name.to_owned(), computed.clone());
        computed
    }
}

/// `text` with every `var()` replaced, its references read through `lookup`; `None` when one has neither a value nor
/// a fallback. A fallback is read only when it is needed, so a reference inside an unused one is no dependency.
fn substitute(text: &str, lookup: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some((start, open, close)) = next_var(rest) {
        out.push_str(&rest[..start]);
        let (name, fallback) = var_arguments(&rest[open..close])?;
        match lookup(&name) {
            Some(value) => out.push_str(&value),
            None => out.push_str(&substitute(fallback?, lookup)?),
        }
        rest = rest.get(close + 1..).unwrap_or("");
    }
    out.push_str(rest);
    Some(out)
}

/// A declared value (any property's) with its `var()` references read through `lookup`, from custom properties
/// already computed, then read as a token is; `None` when a reference has neither a value nor a fallback.
pub(crate) fn evaluate_with(value: &str, mut lookup: impl FnMut(&str) -> Option<String>, root_font: f64) -> Option<Value> {
    substitute(trim_css(value), &mut lookup).map(|text| classify(&text, root_font))
}

/// The next `var(` in `text` outside strings and comments: where `var` starts, where its arguments start, and where its
/// `)` is (the end of the text when it is not closed).
fn next_var(text: &str) -> Option<(usize, usize, usize)> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'"' | b'\'' => at = skip_string(bytes, at),
            b'/' if bytes.get(at + 1) == Some(&b'*') => at = skip_comment(bytes, at),
            _ => {
                let starts = bytes[at..].len() >= 4 && bytes[at..at + 3].eq_ignore_ascii_case(b"var") && bytes[at + 3] == b'(';
                let alone = at == 0 || !is_name_byte(bytes[at - 1]);
                if starts && alone {
                    let open = at + 4;
                    return Some((at, open, matching_paren(bytes, open)));
                }
                at += 1;
            }
        }
    }
    None
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'\\' || !byte.is_ascii()
}

fn matching_paren(bytes: &[u8], mut at: usize) -> usize {
    let mut depth = 1_usize;
    while at < bytes.len() {
        match bytes[at] {
            b'"' | b'\'' => {
                at = skip_string(bytes, at);
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                at = skip_comment(bytes, at);
                continue;
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

/// A `var()`'s custom property name and its fallback (trimmed; empty when written as `var(--x,)`). `None` when the
/// first argument is not a custom property name, which makes the whole value invalid.
fn var_arguments(inner: &str) -> Option<(String, Option<&str>)> {
    let parts = split_top_level(inner, b',');
    let name = strip_comments(parts[0]);
    let name = trim_css(&name);
    if !name.starts_with("--") || name.contains(|c: char| c.is_ascii_whitespace() || c == '(' || c == ')') {
        return None;
    }
    let fallback = (parts.len() > 1).then(|| trim_css(&inner[parts[0].len() + 1..]));
    Some((name.to_owned(), fallback))
}

/// The root's font size from its declared `font-size` (after substitution): a length, with `rem`, `em` and `%` against
/// the initial 16px.
fn root_font_size(value: &str) -> Option<f64> {
    match syntax::trim(&syntax::parse(value)) {
        [Cv::Percentage(percent)] => Some(INITIAL_FONT_SIZE * percent / 100.0),
        [Cv::Dimension(size, unit)] if unit == "em" => Some(INITIAL_FONT_SIZE * size),
        [one] => match math(one, INITIAL_FONT_SIZE, true)? {
            Num::Length(px) => Some(px),
            Num::Number(_) => None,
        },
        _ => None,
    }
}

/// A computed custom property read as a value: a colour, a length (px or rem, through `calc()`, `min()`, `max()` and
/// `clamp()`; a bare `0` is a length, as in a `width`), a number, or the text itself.
pub(crate) fn classify(text: &str, root_font: f64) -> Value {
    if let [one] = syntax::trim(&syntax::parse(text)) {
        if let Some(color) = color::from_cv(one) {
            return Value::Color(color.to_rgba());
        }
        // GPUI takes f32.
        match math(one, root_font, true) {
            Some(Num::Length(px)) => return Value::Length(px as f32),
            Some(Num::Number(number)) => return Value::Number(number as f32),
            None => {}
        }
    }
    Value::Raw(text.to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Num {
    Number(f64),
    Length(f64),
}

/// One math value: a number, an absolute length, or `calc()`, `min()`, `max()`, `clamp()` (and parentheses inside
/// them) over those. Font-relative, viewport and percentage lengths depend on where a value is used: `None`.
fn math(cv: &Cv, root_font: f64, top_level: bool) -> Option<Num> {
    match cv {
        Cv::Number(number) if top_level && *number == 0.0 => Some(Num::Length(0.0)),
        Cv::Number(number) => Some(Num::Number(*number)),
        Cv::Dimension(size, unit) => {
            let px_per_unit = match unit.as_str() {
                "px" => 1.0,
                "rem" => root_font,
                "in" => 96.0,
                "cm" => 96.0 / 2.54,
                "mm" => 96.0 / 25.4,
                "q" => 96.0 / 101.6,
                "pt" => 96.0 / 72.0,
                "pc" => 16.0,
                _ => return None,
            };
            Some(Num::Length(size * px_per_unit))
        }
        Cv::Function(name, args) => match name.as_str() {
            "calc" => sum(args, root_font),
            "min" | "max" | "clamp" => {
                let values: Vec<Num> = syntax::split_commas(args).into_iter().map(|part| sum(part, root_font)).collect::<Option<_>>()?;
                let length = matches!(values.first()?, Num::Length(_));
                if values.iter().any(|value| matches!(value, Num::Length(_)) != length) {
                    return None;
                }
                let plain: Vec<f64> = values
                    .iter()
                    .map(|value| match value {
                        Num::Number(number) | Num::Length(number) => *number,
                    })
                    .collect();
                let result = match (name.as_str(), &plain[..]) {
                    ("min", _) => plain.iter().copied().fold(f64::INFINITY, f64::min),
                    ("max", _) => plain.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                    ("clamp", &[low, value, high]) => low.max(value.min(high)),
                    _ => return None,
                };
                Some(if length { Num::Length(result) } else { Num::Number(result) })
            }
            _ => None,
        },
        Cv::Block('(', inner) if !top_level => sum(inner, root_font),
        _ => None,
    }
}

/// A `calc()` sum: products joined by ` + ` and ` - ` (whitespace on both sides, as CSS requires).
fn sum(cvs: &[Cv], root_font: f64) -> Option<Num> {
    let cvs = syntax::trim(cvs);
    let mut at = 0;
    let mut total = product(cvs, &mut at, root_font)?;
    while at < cvs.len() {
        let (Some(Cv::Whitespace), Some(Cv::Delim(op @ ('+' | '-'))), Some(Cv::Whitespace)) = (cvs.get(at), cvs.get(at + 1), cvs.get(at + 2)) else {
            return None;
        };
        at += 3;
        let term = product(cvs, &mut at, root_font)?;
        let sign = if *op == '+' { 1.0 } else { -1.0 };
        total = match (total, term) {
            (Num::Number(a), Num::Number(b)) => Num::Number(a + sign * b),
            (Num::Length(a), Num::Length(b)) => Num::Length(a + sign * b),
            _ => return None,
        };
    }
    Some(total)
}

/// A `calc()` product: values joined by `*` and `/`.
fn product(cvs: &[Cv], at: &mut usize, root_font: f64) -> Option<Num> {
    let mut value = math(cvs.get(*at)?, root_font, false)?;
    *at += 1;
    loop {
        let mut next = *at;
        if cvs.get(next) == Some(&Cv::Whitespace) {
            next += 1;
        }
        let Some(Cv::Delim(op @ ('*' | '/'))) = cvs.get(next) else { return Some(value) };
        next += 1;
        if cvs.get(next) == Some(&Cv::Whitespace) {
            next += 1;
        }
        let operand = math(cvs.get(next)?, root_font, false)?;
        *at = next + 1;
        value = match (op, value, operand) {
            ('*', Num::Number(a), Num::Number(b)) => Num::Number(a * b),
            ('*', Num::Length(a), Num::Number(b)) | ('*', Num::Number(b), Num::Length(a)) => Num::Length(a * b),
            ('/', Num::Number(a), Num::Number(b)) if b != 0.0 => Num::Number(a / b),
            ('/', Num::Length(a), Num::Number(b)) if b != 0.0 => Num::Length(a / b),
            _ => return None,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evaluate(css: &str) -> BTreeMap<String, Token> {
        Sheet::read(&[css]).cascade(Mode::Dark, &[]).evaluate().tokens
    }

    fn css_of(tokens: &BTreeMap<String, Token>, name: &str) -> Option<String> {
        tokens.get(name).map(|token| token.css.clone())
    }

    #[test]
    fn reads_only_the_root_selectors() {
        let sheet = Sheet::read(&[r#"
            /* a comment; with { braces } */
            :root { --a: 1px; color: red; }
            :root, .chat { --b: 2px }
            .chat { --c: 3px; }
            @media (min-resolution: 1.5dppx) { :root { --a: 0.5px; } }
            :root[data-mixdog-theme='light'] { --a: 4px; }
            :root[data-mixdog-theme="light"]:not([data-mixdog-user-theme]):not([data-mixdog-skin]) { --e: 6px; }
            :root::after { --d: 5px; }
        "#]);
        let names = |declarations: &[Declaration]| declarations.iter().map(|d| d.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&sheet.root), ["--a", "color", "--b"]);
        assert_eq!(names(&sheet.light), ["--a"]);
        assert_eq!(names(&sheet.own_light), ["--e"]);
        let dark = sheet.cascade(Mode::Dark, &[]);
        let light = sheet.cascade(Mode::Light, &[]);
        assert_eq!(dark.custom.get("--a").map(String::as_str), Some("1px"));
        assert_eq!(light.custom.get("--a").map(String::as_str), Some("4px"));
        assert!(!dark.custom.contains_key("--c") && !dark.custom.contains_key("--d"));
    }

    #[test]
    fn line_breaks_read_as_css_preprocesses_them() {
        let crlf = Sheet::read(&[":root {\r\n  --a:\r\n    1px,\r\n    2px;\r\n}\r\n"]).cascade(Mode::Dark, &[]);
        assert_eq!(crlf.custom["--a"], "1px,\n    2px");
    }

    #[test]
    fn a_theme_overrides_both_modes_and_important_beats_it() {
        let sheet = Sheet::read(&[":root { --a: red; --b: red !important; } :root[data-mixdog-theme=\"light\"] { --a: blue; }"]);
        let painted = [
            Painted { name: "--a".into(), value: "green".into(), specificity: 4 },
            Painted { name: "--a".into(), value: "lime".into(), specificity: 3 },
            Painted { name: "--b".into(), value: "green".into(), specificity: 3 },
        ];
        for mode in [Mode::Dark, Mode::Light] {
            let cascaded = sheet.cascade(mode, &painted);
            assert_eq!(cascaded.custom["--a"], "green");
            assert_eq!(cascaded.custom["--b"], "red");
        }
    }

    #[test]
    fn var_takes_its_fallback_when_the_reference_is_missing() {
        let tokens = evaluate(
            ":root { --base: 1px; --a: var(--nope, 2px); --b: var(--nope,   spaced  out  ); --c: var(--nope,) tail; \
             --d: var(--nope, var(--nope2, deep)); --e: var( --base ); --f: VAR(--base); --g: var(--base, var(--nope)); \
             --h: \"var(--base)\"; --i: var(--nope); --j: var(--nope, var(--nope2)); }",
        );
        assert_eq!(css_of(&tokens, "--a").as_deref(), Some("2px"));
        assert_eq!(css_of(&tokens, "--b").as_deref(), Some("spaced  out"));
        // An empty fallback substitutes nothing and keeps the space after it, as Chromium does.
        assert_eq!(css_of(&tokens, "--c").as_deref(), Some(" tail"));
        assert_eq!(css_of(&tokens, "--d").as_deref(), Some("deep"));
        assert_eq!(css_of(&tokens, "--e").as_deref(), Some("1px"));
        assert_eq!(css_of(&tokens, "--f").as_deref(), Some("1px"));
        assert_eq!(css_of(&tokens, "--g").as_deref(), Some("1px"));
        assert_eq!(css_of(&tokens, "--h").as_deref(), Some("\"var(--base)\""));
        // Nothing to fall back on: invalid, so unset.
        assert_eq!(css_of(&tokens, "--i"), None);
        assert_eq!(css_of(&tokens, "--j"), None);
    }

    #[test]
    fn cycles_are_invalid_and_their_dependants_fall_back() {
        let tokens = evaluate(
            ":root { --x: var(--y); --y: var(--x, 2px); --self: var(--self, blue); --use: var(--x, red); \
             --s: var(--t, 5px); --t: var(--u); --u: var(--t); --p: var(--q) var(--r); --q: var(--p); --r: 3px; \
             --lazy: var(--r, var(--lazy)); --via-fallback: var(--nope, var(--via-fallback)); }",
        );
        for name in ["--x", "--y", "--self", "--t", "--u", "--p", "--q", "--via-fallback"] {
            assert_eq!(css_of(&tokens, name), None, "{name}");
        }
        assert_eq!(css_of(&tokens, "--use").as_deref(), Some("red"));
        assert_eq!(css_of(&tokens, "--s").as_deref(), Some("5px"));
        assert_eq!(css_of(&tokens, "--r").as_deref(), Some("3px"));
        // A reference inside a fallback that is not used is no dependency.
        assert_eq!(css_of(&tokens, "--lazy").as_deref(), Some("3px"));
    }

    #[test]
    fn substitution_keeps_the_text_between_references() {
        let tokens = evaluate(":root { --a: #fff; --h: 1px; --b:\n    0 2px var(--a),\n    0 0 0 var(--h) var(--a)  ; --cm: a/**/b; }");
        assert_eq!(css_of(&tokens, "--b").as_deref(), Some("0 2px #fff,\n    0 0 0 1px #fff"));
        assert_eq!(css_of(&tokens, "--cm").as_deref(), Some("a/**/b"));
    }

    #[test]
    fn calc_reads_px_rem_and_numbers() {
        let read = |text: &str| classify(text, 14.0);
        assert_eq!(read("calc(12px * 1)"), Value::Length(12.0));
        assert_eq!(read("calc(13px * 1 * 1)"), Value::Length(13.0));
        assert_eq!(read("calc(10010 + 100)"), Value::Number(10110.0));
        assert_eq!(read("calc(1px * -1)"), Value::Length(-1.0));
        assert_eq!(read("calc((2px + 4px) / 2)"), Value::Length(3.0));
        assert_eq!(read("calc(1rem - 2px)"), Value::Length(12.0));
        assert_eq!(read("max(4px, calc(2 * 3px))"), Value::Length(6.0));
        assert_eq!(read("clamp(1px, 9px, 5px)"), Value::Length(5.0));
        assert_eq!(read("1in"), Value::Length(96.0));
        assert_eq!(read("400"), Value::Number(400.0));
        assert_eq!(read("0.35"), Value::Number(0.35));
        assert_eq!(read("0"), Value::Length(0.0));
        assert_eq!(read("calc(0)"), Value::Number(0.0));
        // Mixed types, missing spaces around + and -, and context-dependent units stay text.
        for raw in ["calc(1px + 1)", "calc(1px+2px)", "calc(2px * 3px)", "calc(1px / 0)", "-0.01em", "100vh", "50%", "min(100vh, 100dvh)"] {
            assert_eq!(read(raw), Value::Raw(raw.into()), "{raw}");
        }
    }

    #[test]
    fn classifies_colours_and_keeps_the_rest_as_text() {
        assert!(matches!(classify("color-mix(in srgb, #222225 87.5%, #2a2a2d)", 14.0), Value::Color(_)));
        assert_eq!(classify("transparent", 14.0), Value::Color(Rgba::TRANSPARENT));
        for raw in ["currentColor", "85ms ease-out", "none", "inset 0 0 0 1px #fff", "\"Pretendard\", sans-serif"] {
            assert_eq!(classify(raw, 14.0), Value::Raw(raw.into()));
        }
    }

    #[test]
    fn the_root_font_size_is_what_rem_means() {
        let evaluated = Sheet::read(&[":root { --size: calc(14px * 1); font-size: var(--size); --r: 2rem; }"]).cascade(Mode::Dark, &[]).evaluate();
        assert_eq!(evaluated.root_font, 14.0);
        assert_eq!(evaluated.tokens["--r"].value, Value::Length(28.0));
        let initial = Sheet::read(&[":root { --r: 2rem; }"]).cascade(Mode::Dark, &[]).evaluate();
        assert_eq!(initial.root_font, 16.0);
        // The token sheets set the root in the type ramp's ui size.
        assert_eq!(Sheet::tokens().cascade(Mode::Light, &[]).evaluate().root_font, 14.0);
    }
}
