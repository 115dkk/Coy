//! The built-in fonts in the system's own text engine (DirectWrite on Windows), where a mistake shows as another font and
//! never as an error.

use std::borrow::Cow;
use std::sync::Arc;

use coy_desktop::fonts::{self, FontPrefs, Fonts};
use coy_desktop::prefs::Prefs;
use coy_desktop::theme;
use gpui_kit::{
    App, Font, FontFallbacks, FontFeatures, FontId, FontRun, FontStyle, FontWeight, LineLayout, RenderGlyphParams, SharedString, TextRun, WindowTextSystem,
    font, platform, point, px,
};

/// A font with no Korean, which the fonts of the machine that runs the tests may all lack or all have.
const LATIN: &[u8] = include_bytes!("../../../../core/crates/mixdog-pdf/assets/standard_fonts/LiberationSans-Regular.ttf");
const SIZE: f32 = 100.;

/// The width of `text` in `font`, and its line.
fn laid_out(font: &Font, text: &str, cx: &App) -> (f32, Arc<LineLayout>) {
    let run = TextRun { len: text.len(), font: font.clone(), color: Default::default(), background_color: None, underline: None, strikethrough: None };
    let line = WindowTextSystem::new(cx.text_system().clone()).layout_line(text, px(SIZE), &[run], None);
    (f32::from(line.width), line)
}

/// The width of `text` in `font`, and the fonts its glyphs come from.
fn drawn(font: &Font, text: &str, cx: &App) -> (f32, Vec<FontId>) {
    let (width, line) = laid_out(font, text, cx);
    (width, line.runs.iter().map(|run| run.font_id).collect())
}

fn weighted(family: &str, weight: FontWeight) -> Font {
    Font { weight, ..font(SharedString::from(family.to_owned())) }
}

fn near(what: &str, found: f32, expected: f32) {
    assert!((found - expected).abs() < 0.5, "{what}: {found}, not {expected}");
}

fn the_code_font_is_one_font_with_korean_on_two_cells(cx: &App) {
    for (family, cell) in [(fonts::CODE, 60.), (fonts::SARASA, 50.)] {
        for weight in [FontWeight::NORMAL, FontWeight::BOLD] {
            let font = weighted(family, weight);
            near(family, drawn(&font, "a", cx).0, cell);
            near(family, drawn(&font, "가", cx).0, 2. * cell);
            let (width, from) = drawn(&font, "| 한글 | code |", cx);
            near(family, width, 15. * cell);
            assert_eq!(from, [cx.text_system().resolve_font(&font)], "{family}: every glyph is its own");
        }
    }
    assert_ne!(
        cx.text_system().resolve_font(&weighted(fonts::CODE, FontWeight::NORMAL)),
        cx.text_system().resolve_font(&weighted(fonts::CODE, FontWeight::BOLD))
    );
}

fn the_interface_font_has_each_weight_the_app_names(cx: &App) {
    let widths: Vec<f32> = [fonts::BODY, fonts::LABEL, fonts::TITLE]
        .into_iter()
        .map(|weight| {
            let font = weighted(fonts::INTERFACE, weight);
            let (width, from) = drawn(&font, "가나다 The quick brown fox", cx);
            assert_eq!(from, [cx.text_system().resolve_font(&font)], "Korean and Latin are of one font");
            width
        })
        .collect();
    assert!(widths[0] < widths[1] && widths[1] < widths[2], "three faces: {widths:?}");
    // What asks for the regular weight gets the lightest there is.
    near("regular", drawn(&weighted(fonts::INTERFACE, FontWeight::NORMAL), "가나다 The quick brown fox", cx).0, widths[0]);
}

fn signs_are_joined_only_where_they_may_be(cx: &App) {
    let glyphs = |family: &str, features: FontFeatures, text: &str| -> Vec<_> {
        let (_, line) = laid_out(&Font { features, ..font(SharedString::from(family.to_owned())) }, text, cx);
        line.runs.iter().flat_map(|run| run.glyphs.iter().map(|glyph| glyph.id)).collect()
    };
    for family in [fonts::INTERFACE, fonts::CODE, fonts::SARASA] {
        let apart = ["=", ">"].map(|sign| glyphs(family, fonts::as_written(), sign)).concat();
        assert_eq!(glyphs(family, fonts::as_written(), "=>"), apart, "{family}");
        assert_ne!(glyphs(family, FontFeatures::default(), "=>"), apart, "{family} joins the two when it may");
    }
}

fn a_chosen_font_takes_the_korean_it_lacks_from_the_built_in_one(cx: &App) {
    let mut chosen = font("Liberation Sans");
    for (own, width) in [(fonts::CODE, 120.), (fonts::INTERFACE, 86.4)] {
        chosen.fallbacks = Some(FontFallbacks::from_fonts(vec![own.to_owned()]));
        near(own, drawn(&chosen, "가", cx).0, width);
        near("its own letters", drawn(&chosen, "a", cx).0, 55.6);
    }
}

fn a_choice_reaches_the_theme_and_a_font_that_is_gone_does_not(cx: &mut App) {
    let shown = |cx: &App| (Fonts::global(cx).interface.to_string(), Fonts::global(cx).code.to_string());
    assert_eq!(shown(cx), ("Pretendard".to_owned(), "Coy Mono".to_owned()));
    fonts::change(cx, |fonts| (fonts.interface, fonts.code) = (Some("Liberation Sans".into()), Some("Sarasa Mono K".into())));
    assert_eq!(shown(cx), ("Liberation Sans".to_owned(), "Sarasa Mono K".to_owned()));
    fonts::change(cx, |fonts| (fonts.interface, fonts.code) = (Some("No Such Font".into()), Some("No Such Mono".into())));
    assert_eq!(shown(cx), ("Pretendard".to_owned(), "Coy Mono".to_owned()));
    assert_eq!(Prefs::get(cx).fonts.interface.as_deref(), Some("No Such Font"), "the choice stays for when the font is back");
    let size = |cx: &App| f32::from(theme::AppTheme::global(cx).font_ui);
    fonts::change(cx, |fonts| *fonts = FontPrefs::default());
    near("the usual size", size(cx), 14.);
    fonts::step(cx, 2);
    near("two steps up", size(cx), 15.4);
    fonts::step(cx, 0);
    near("back", size(cx), 14.);
}

#[test]
fn the_fonts() {
    gpui_kit::platform::headless().run(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Prefs::for_this_run(Default::default()));
        fonts::install(cx);
        theme::apply(coy_theme::Mode::Dark, cx);
        cx.text_system().add_fonts(vec![Cow::Borrowed(LATIN)]).unwrap();
        the_code_font_is_one_font_with_korean_on_two_cells(cx);
        the_interface_font_has_each_weight_the_app_names(cx);
        signs_are_joined_only_where_they_may_be(cx);
        a_chosen_font_takes_the_korean_it_lacks_from_the_built_in_one(cx);
        a_choice_reaches_the_theme_and_a_font_that_is_gone_does_not(cx);
        // The loop has yet to start, and starts anew what was stopped before it.
        cx.spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

/// No built-in font has slanted letters of its own. The engine slants the upright ones, or `*this*` in a reply would look
/// like the text around it.
#[test]
fn emphasis_is_slanted() {
    let engine = platform::current_platform(true).text_system();
    engine.add_fonts(fonts::built_in()).unwrap();
    let width = |family: &str, style: FontStyle, letter: char| {
        let font_id = engine.font_id(&Font { style, ..font(SharedString::from(family.to_owned())) }).unwrap();
        let line = engine.layout_line(letter.encode_utf8(&mut [0; 4]), px(SIZE), &[FontRun { len: letter.len_utf8(), font_id }]);
        let run = &line.runs[0];
        let (font_id, glyph_id) = (run.font_id, run.glyphs.iter().next().unwrap().id);
        let params = RenderGlyphParams {
            font_id,
            glyph_id,
            font_size: px(SIZE),
            subpixel_variant: point(0, 0),
            scale_factor: 1.,
            is_emoji: false,
            subpixel_rendering: false,
            dilation: 0,
        };
        engine.glyph_raster_bounds(&params).unwrap().size.width.0
    };
    for family in [fonts::INTERFACE, fonts::CODE, fonts::SARASA] {
        // Letters whose ink a slant to the right widens.
        for letter in ['H', '|', '이'] {
            let [upright, slanted] = [FontStyle::Normal, FontStyle::Italic].map(|style| width(family, style, letter));
            assert!(slanted > upright + 5, "{family} {letter}: {upright} upright, {slanted} slanted");
        }
    }
}
