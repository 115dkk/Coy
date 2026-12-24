//! The built-in fonts in the system's own text engine (DirectWrite on Windows), where a mistake shows as another font and
//! never as an error.

#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::borrow::Cow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;

use coy_desktop::fonts::{self, FontPrefs, Fonts};
use coy_desktop::prefs::Prefs;
use coy_desktop::theme;
use gpui_kit::{
    App, Application, Font, FontFallbacks, FontFeatures, FontId, FontRun, FontStyle, FontWeight, IndentAdjustment, LineFragment, LineLayout, Platform,
    RenderGlyphParams, SharedString, TextRun, WindowTextSystem, font, platform, point, px,
};

/// A font with no Korean, which the fonts of the machine that runs the tests may all lack or all have.
const LATIN: &[u8] = include_bytes!("../../../../core/crates/mixdog-pdf/assets/standard_fonts/LiberationSans-Regular.ttf");
const SIZE: f32 = 100.;

/// The platform with the system's text engine. On Windows a platform without windows has a stand-in, to which every letter is
/// one glyph of one width; no window is opened here.
fn with_text() -> Rc<dyn Platform> {
    platform::current_platform(!cfg!(windows))
}

/// The width of `text` in `font`, and its line.
fn laid_out(font: &Font, text: &str, cx: &App) -> (f32, Arc<LineLayout>) {
    let run = TextRun { len: text.len(), font: font.clone(), color: Default::default(), background_color: None, underline: None, strikethrough: None };
    let line = WindowTextSystem::new(cx.text_system().clone()).layout_line(text, px(SIZE), &[run], None);
    (f32::from(line.width), line)
}

/// The width of `text` in `font`, and the fonts its glyphs come from. (DirectWrite starts a new run at each script.)
fn drawn(font: &Font, text: &str, cx: &App) -> (f32, Vec<FontId>) {
    let (width, line) = laid_out(font, text, cx);
    let mut fonts: Vec<_> = line.runs.iter().map(|run| run.font_id).collect();
    fonts.dedup();
    (width, fonts)
}

fn weighted(family: &str, weight: FontWeight) -> Font {
    Font { weight, ..font(SharedString::from(family.to_owned())) }
}

/// `text` in `font` is `expected` wide. A failure names the font and the glyph of each letter.
fn measures(font: &Font, text: &str, expected: f32, cx: &App) {
    let (width, line) = laid_out(font, text, cx);
    let glyphs: Vec<_> = line.runs.iter().flat_map(|run| run.glyphs.iter().map(|glyph| (run.font_id, glyph.id))).collect();
    let own = cx.text_system().resolve_font(font);
    assert!((width - expected).abs() < 0.5, "{text:?} in {} ({own:?}): {width}, not {expected}; {glyphs:?}", font.family);
}

fn near(what: &str, found: f32, expected: f32) {
    assert!((found - expected).abs() < 0.5, "{what}: {found}, not {expected}");
}

fn the_code_font_is_one_font_with_korean_on_two_cells(cx: &App) {
    for (family, cell) in [(fonts::CODE, 60.), (fonts::SARASA, 50.)] {
        for weight in [FontWeight::NORMAL, FontWeight::BOLD] {
            let font = weighted(family, weight);
            measures(&font, "a", cell, cx);
            measures(&font, "가", 2. * cell, cx);
            measures(&font, "| 한글 | code |", 15. * cell, cx);
            let (_, from) = drawn(&font, "| 한글 | code |", cx);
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
        measures(&chosen, "가", width, cx);
        measures(&chosen, "a", 55.6, cx);
    }
}

/// `text` as the app shows it, and as an editor wraps it, when `columns` cells of Sarasa Mono K are free.
fn lines(text: &str, columns: usize, cx: &App) -> Vec<String> {
    let (font, width) = (weighted(fonts::SARASA, FontWeight::NORMAL), px(columns as f32 * SIZE / 2. + 1.));
    let split = |at: Vec<usize>| -> Vec<String> {
        let ends = at.iter().copied().chain([text.len()]);
        [0].into_iter().chain(at.iter().copied()).zip(ends).map(|(start, end)| text[start..end].trim_end().to_owned()).collect()
    };
    let run = TextRun { len: text.len(), font: font.clone(), color: Default::default(), background_color: None, underline: None, strikethrough: None };
    let shown = WindowTextSystem::new(cx.text_system().clone()).shape_text(text.to_owned().into(), px(SIZE), &[run], Some(width), None).unwrap();
    let layout = &shown[0];
    let shown = split(layout.wrap_boundaries().iter().map(|at| layout.runs()[at.run_ix].glyphs.get(at.glyph_ix).unwrap().index).collect());
    let mut wrapper = cx.text_system().line_wrapper(font, px(SIZE));
    let fragments = [LineFragment::text(text)];
    let edited = split(wrapper.wrap_line(&fragments, width, IndentAdjustment::NoIndent).map(|at| at.ix).collect());
    assert_eq!(shown, edited, "a reply and an editor wrap alike");
    shown
}

fn a_line_of_korean_ends_between_words(cx: &App) {
    assert_eq!(lines("설정을 읽는 함수를 고쳤습니다", 14, cx), ["설정을 읽는", "함수를", "고쳤습니다"]);
    // A particle stays with the word it follows, whatever that word is written in.
    assert_eq!(lines("파일은 config를 봅니다", 14, cx), ["파일은", "config를", "봅니다"]);
    assert_eq!(lines("값은 (기본값)을 씁니다", 14, cx), ["값은", "(기본값)을", "씁니다"]);
    // A word longer than the line still breaks inside.
    assert_eq!(lines("가나다라마바사아자", 8, cx), ["가나다라", "마바사아", "자"]);
    // Scripts written without spaces break as they did. (Kana are in the font; a Chinese character has another width where
    // no font has it.)
    assert_eq!(lines("ひらがなのながいことば", 8, cx), ["ひらがな", "のながい", "ことば"]);
    assert_eq!(lines("one two three", 8, cx), ["one two", "three"]);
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
    Application::with_platform(with_text()).run(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Prefs::for_this_run(Default::default()));
        fonts::install(cx);
        theme::apply(coy_theme::Mode::Dark, cx);
        cx.text_system().add_fonts(vec![Cow::Borrowed(LATIN)]).unwrap();
        // All of them run, since one engine may fail several and only CI has the other one.
        let parts: [fn(&mut App); 6] = [
            |cx| the_code_font_is_one_font_with_korean_on_two_cells(cx),
            |cx| the_interface_font_has_each_weight_the_app_names(cx),
            |cx| a_line_of_korean_ends_between_words(cx),
            |cx| signs_are_joined_only_where_they_may_be(cx),
            |cx| a_chosen_font_takes_the_korean_it_lacks_from_the_built_in_one(cx),
            a_choice_reaches_the_theme_and_a_font_that_is_gone_does_not,
        ];
        let failed = parts.iter().filter(|part| catch_unwind(AssertUnwindSafe(|| part(cx))).is_err()).count();
        assert_eq!(failed, 0, "parts that failed; each says why above");
        // The loop has yet to start, and starts anew what was stopped before it.
        cx.spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

/// The Kit asks this crate where a paragraph with code in it, and a line in an editor, may break. The patched copy holds
/// the rule of `a_line_of_korean_ends_between_words`.
#[test]
fn the_kits_line_breaker_keeps_korean_words_whole() {
    let pieces = |text: &'static str| -> Vec<&'static str> {
        unicode_linebreak::linebreaks(text).scan(0, |start, (end, _)| Some(&text[std::mem::replace(start, end)..end])).collect()
    };
    assert_eq!(pieces("파일은 config를 봅니다"), ["파일은 ", "config를 ", "봅니다"]);
    assert_eq!(pieces("값은 (기본값)을 씁니다"), ["값은 ", "(기본값)을 ", "씁니다"]);
    assert_eq!(pieces("設定を読む"), ["設", "定", "を", "読", "む"]);
}

/// No built-in font has slanted letters of its own. The engine slants the upright ones, or `*this*` in a reply would look
/// like the text around it.
#[test]
fn emphasis_is_slanted() {
    let engine = with_text().text_system();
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
