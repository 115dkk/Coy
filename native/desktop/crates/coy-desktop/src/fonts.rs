//! The fonts: the families built into the program, the person's own choice of them, and how both reach every text of the
//! window. The files, their sources and why the code font is one family of two are in `assets/fonts/README.md`.

use std::borrow::Cow;
use std::sync::Arc;

use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::*;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::prefs::Prefs;
use crate::theme;

/// The interface's font.
pub const INTERFACE: &str = "Pretendard";
/// The code font: JetBrains Mono, with Sarasa Mono K's Korean on two of its cells.
pub const CODE: &str = "Coy Mono";
/// Sarasa Mono K alone, the other code font on offer.
pub const SARASA: &str = "Sarasa Mono K";

/// The weight of plain text. Pretendard's Regular is too thin to read well on a screen, Korean above all, so every step of
/// Mixdog's ramp (400, 500, 600) stands one higher.
pub const BODY: FontWeight = FontWeight::MEDIUM;
/// A label beside its value, and what is chosen among its neighbours.
pub const LABEL: FontWeight = FontWeight::SEMIBOLD;
/// Headings.
pub const TITLE: FontWeight = FontWeight::BOLD;
/// Plain code: the code fonts are drawn with stronger strokes than Pretendard.
const CODE_WEIGHT: FontWeight = FontWeight::NORMAL;

actions!(coy, [LargerText, SmallerText, UsualText]);

macro_rules! font_files {
    ($($file:literal),* $(,)?) => { [$(include_bytes!(concat!("../../../assets/fonts/", $file)) as &[u8]),*] };
}

static FILES: [&[u8]; 7] = font_files![
    "Pretendard-Medium.otf",
    "Pretendard-SemiBold.otf",
    "Pretendard-Bold.otf",
    "CoyMono-Regular.ttf",
    "CoyMono-Bold.ttf",
    "SarasaMonoK-Regular.ttf",
    "SarasaMonoK-Bold.ttf",
];

/// Mixdog's ranges (font-settings.ts): the interface size in percent and the code size in px at 100%.
pub const SIZES: std::ops::RangeInclusive<u16> = 85..=150;
pub const SIZE_STEP: u16 = 5;
pub const CODE_SIZES: std::ops::RangeInclusive<u16> = 10..=20;
const SIZE: u16 = 100;
const CODE_SIZE: u16 = 13;

/// What a person chose (`desktop.json`, `fonts`). A family of `None` is the built-in one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontPrefs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The size of the interface's text in percent.
    pub size: u16,
    /// The size of code in px.
    pub code_size: u16,
    /// Whether the code font joins `=>` and `!=` into one sign.
    pub ligatures: bool,
}

impl Default for FontPrefs {
    fn default() -> Self {
        FontPrefs { interface: None, code: None, size: SIZE, code_size: CODE_SIZE, ligatures: true }
    }
}

impl<'de> Deserialize<'de> for FontPrefs {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Value::deserialize(deserializer).map(|value| FontPrefs::read(&value))
    }
}

impl FontPrefs {
    /// Any stored value made valid: a part that does not read takes its default, and the rest stays.
    fn read(value: &Value) -> Self {
        let family = |key: &str| value[key].as_str().and_then(family_name);
        let number = |key: &str, default: u16| value[key].as_u64().map_or(default, |number| u16::try_from(number).unwrap_or(u16::MAX));
        FontPrefs {
            interface: family("interface").filter(|name| name != INTERFACE),
            code: family("code").filter(|name| name != CODE),
            size: clamp_size(number("size", SIZE)),
            code_size: number("codeSize", CODE_SIZE).clamp(*CODE_SIZES.start(), *CODE_SIZES.end()),
            ligatures: value["ligatures"].as_bool().unwrap_or(true),
        }
    }
}

fn family_name(text: &str) -> Option<String> {
    let name = text.trim();
    (!name.is_empty() && name.chars().count() <= 128 && !name.chars().any(char::is_control)).then(|| name.to_owned())
}

fn clamp_size(size: u16) -> u16 {
    let size = size.clamp(*SIZES.start(), *SIZES.end());
    (size + SIZE_STEP / 2) / SIZE_STEP * SIZE_STEP
}

/// The fonts in use: what was chosen as far as this computer has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Fonts {
    pub interface: SharedString,
    pub code: SharedString,
    /// Where a chosen font's missing characters come from; the built-in fonts leave those they lack to the system.
    interface_rest: Option<FontFallbacks>,
    code_rest: Option<FontFallbacks>,
    /// The code font's: `=>` as one sign, or as it was written.
    code_features: FontFeatures,
    /// The token sheets' own names for the two sizes.
    scales: [(&'static str, String); 2],
}

impl Global for Fonts {}

impl Fonts {
    fn new(prefs: &FontPrefs, has: impl Fn(&str) -> bool) -> Self {
        let pick = |chosen: &Option<String>, own: &'static str| match chosen.as_deref().filter(|name| *name == SARASA || has(name)) {
            Some(name) => (SharedString::from(name.to_owned()), (name != SARASA).then(|| FontFallbacks::from_fonts(vec![own.to_owned()]))),
            None => (SharedString::new_static(own), None),
        };
        let ((interface, interface_rest), (code, code_rest)) = (pick(&prefs.interface, INTERFACE), pick(&prefs.code, CODE));
        let code_features = if prefs.ligatures { FontFeatures::default() } else { as_written() };
        let scales = [
            ("--mx-ui-scale", (f32::from(prefs.size) / f32::from(SIZE)).to_string()),
            ("--mx-code-scale", (f32::from(prefs.code_size) / f32::from(CODE_SIZE)).to_string()),
        ];
        Fonts { interface, code, interface_rest, code_rest, code_features, scales }
    }

    pub fn global(cx: &App) -> &Fonts {
        cx.global::<Fonts>()
    }

    /// The interface's font at `weight`, as the text of every window has it.
    pub fn interface_font(&self, weight: FontWeight) -> Font {
        Font { weight, features: as_written(), fallbacks: self.interface_rest.clone(), ..font(self.interface.clone()) }
    }

    /// The interface font with figures that are all as wide as each other, for text that is measured.
    pub fn figures(&self, weight: FontWeight) -> Font {
        Font { features: figures(), ..self.interface_font(weight) }
    }

    pub fn scales(&self) -> &[(&'static str, String)] {
        &self.scales
    }
}

/// Every character as it was written, none joined with its neighbour. Fonts keep the joined signs in any of the three
/// (Pretendard in two of them), and what a script cannot do without is in none.
pub fn as_written() -> FontFeatures {
    FontFeatures(Arc::new(["calt", "clig", "liga"].map(|feature| (feature.to_owned(), 0)).to_vec()))
}

/// The same, with figures that are all as wide as each other: a number that counts does not move what stands beside it.
pub fn figures() -> FontFeatures {
    let mut features = as_written().0.to_vec();
    features.push(("tnum".to_owned(), 1));
    FontFeatures(Arc::new(features))
}

/// The font files the program carries.
pub fn built_in() -> Vec<Cow<'static, [u8]>> {
    FILES.iter().map(|file| Cow::Borrowed(*file)).collect()
}

/// Loads the built-in fonts and gives every window's text its family, weight and features. Before the first window.
pub fn install(cx: &mut App) {
    if let Err(error) = cx.text_system().add_fonts(built_in()) {
        log::error!("the built-in fonts did not load: {error:#}");
    }
    cx.set_global(choice(cx));
    cx.bind_keys(["ctrl-=", "ctrl-+", "ctrl-shift-="].map(|keys| KeyBinding::new(keys, LargerText, None)));
    cx.bind_keys([KeyBinding::new("ctrl--", SmallerText, None), KeyBinding::new("ctrl-0", UsualText, None)]);
    cx.on_action(|_: &LargerText, cx| step(cx, 1));
    cx.on_action(|_: &SmallerText, cx| step(cx, -1));
    cx.on_action(|_: &UsualText, cx| step(cx, 0));
    Root::register_plugin::<WindowText>(cx, |_, _| WindowText);
}

fn choice(cx: &App) -> Fonts {
    Fonts::new(&Prefs::get(cx).fonts, |family| installed(family, cx))
}

/// Whether the computer has `family`. GPUI draws a family that is not there in one it finds, and a name that Windows lists
/// in another language still finds its font, so the lookup itself answers there; other systems list their names at no cost.
fn installed(family: &str, cx: &App) -> bool {
    let fonts = cx.text_system();
    if cfg!(windows) {
        let asked = font(SharedString::from(family.to_owned()));
        fonts.get_font_for_id(fonts.resolve_font(&asked)).is_some_and(|found| found.family == asked.family)
    } else {
        fonts.all_font_names().iter().any(|name| name == family)
    }
}

/// Changes the choice, saves it and shows it at once.
pub fn change(cx: &mut App, change: impl FnOnce(&mut FontPrefs)) {
    Prefs::update(cx, |prefs| change(&mut prefs.fonts));
    let fonts = choice(cx);
    cx.set_global(fonts);
    theme::apply(theme::AppTheme::global(cx).mode, cx);
}

/// One step of the interface size up or down, or back to 100%.
pub fn step(cx: &mut App, steps: i32) {
    change(cx, |fonts| fonts.size = stepped(fonts.size, steps));
}

fn stepped(size: u16, steps: i32) -> u16 {
    if steps == 0 { SIZE } else { clamp_size(size.saturating_add_signed((steps * i32::from(SIZE_STEP)) as i16)) }
}

/// The text style of a whole window, its menus, dialogs and tooltips included (the family is the Kit theme's).
struct WindowText;

impl Render for WindowText {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl RootPlugin for WindowText {
    fn style(&self, surface: &mut Stateful<Div>, _window: &mut Window, cx: &mut App) {
        let fonts = Fonts::global(cx);
        let text = &mut surface.style().text;
        text.font_weight = Some(BODY);
        text.font_fallbacks = fonts.interface_rest.clone();
        // Pretendard draws arrows for `->` and `=>` too. Prose shows what was written.
        text.font_features = Some(as_written());
    }

    fn has_open_layers(&self, _cx: &App) -> bool {
        false
    }
}

/// Text in the code font.
pub trait CodeText: Styled {
    fn code_font(mut self, cx: &App) -> Self {
        code_style(self.style(), cx);
        self
    }
}

impl<E: Styled> CodeText for E {}

/// Text in the interface font within something that is written in the code font.
pub fn prose_style(style: &mut StyleRefinement, cx: &App) {
    let fonts = Fonts::global(cx);
    style.text.font_family = Some(fonts.interface.clone());
    style.text.font_weight = Some(BODY);
    style.text.font_features = Some(as_written());
    style.text.font_fallbacks = fonts.interface_rest.clone();
}

/// Lays the code font on `style`.
pub fn code_style(style: &mut StyleRefinement, cx: &App) {
    let fonts = Fonts::global(cx);
    style.text.font_family = Some(fonts.code.clone());
    style.text.font_weight = Some(CODE_WEIGHT);
    style.text.font_features = Some(fonts.code_features.clone());
    if fonts.code_rest.is_some() {
        style.text.font_fallbacks = fonts.code_rest.clone();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{FontPrefs, Fonts, stepped};

    #[test]
    fn a_stored_choice_is_read_part_by_part() {
        assert_eq!(serde_json::from_value::<FontPrefs>(json!("large")).unwrap(), FontPrefs::default());
        let read = |value| serde_json::from_value::<FontPrefs>(value).unwrap();
        let odd = read(json!({ "interface": 3, "code": "  D2Coding ", "size": 1000, "codeSize": -4, "ligatures": false, "later": 1 }));
        assert_eq!(odd, FontPrefs { code: Some("D2Coding".into()), size: 150, ligatures: false, ..FontPrefs::default() });
        assert_eq!(read(json!({ "size": 103, "codeSize": 9 })), FontPrefs { size: 105, code_size: 10, ..FontPrefs::default() });
        assert_eq!(read(json!({ "interface": "Pretendard", "code": "" })), FontPrefs::default(), "the built-in font is no choice");
        assert_eq!(read(serde_json::to_value(&odd).unwrap()), odd);
    }

    #[test]
    fn the_size_moves_by_steps_within_its_range() {
        assert_eq!([stepped(100, 1), stepped(100, -1), stepped(150, 1), stepped(85, -1), stepped(130, 0)], [105, 95, 150, 85, 100]);
    }

    #[test]
    fn a_chosen_font_falls_back_on_the_built_in_one_and_sarasa_needs_no_installing() {
        let chosen = FontPrefs { interface: Some("Inter".into()), code: Some("Sarasa Mono K".into()), ..FontPrefs::default() };
        let fonts = Fonts::new(&chosen, |family| family == "Inter");
        assert_eq!((fonts.interface.as_ref(), fonts.code.as_ref()), ("Inter", "Sarasa Mono K"));
        assert_eq!(fonts.interface_rest.unwrap().fallback_list(), ["Pretendard"]);
        assert_eq!(fonts.code_rest, None);
    }
}
