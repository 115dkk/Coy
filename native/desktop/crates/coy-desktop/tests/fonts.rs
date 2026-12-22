//! The built-in fonts in the system's own text engine (DirectWrite on Windows), where a mistake shows as another font and
//! never as an error.

use std::borrow::Cow;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use coy_desktop::fonts::{self, FontPrefs, Fonts};
use coy_desktop::prefs::Prefs;
use coy_desktop::theme;
use gpui_kit::{
    App, Font, FontFallbacks, FontFeatures, FontId, FontRun, FontStyle, FontWeight, IndentAdjustment, LineFragment, LineLayout, RenderGlyphParams,
    SharedString, TextRun, WindowTextSystem, font, platform, point, px,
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
    // Scripts written without spaces break as they did.
    assert_eq!(lines("設定を読む関数を直した", 8, cx), ["設定を読", "む関数を", "直した"]);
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
    gpui_kit::platform::headless().run(|cx| {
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

/// What the system's engine makes of the Korean in the code fonts, as they are and with one property changed at a time.
/// Written past the test harness, which keeps what a passing test prints to itself.
#[test]
fn facts_about_wide_letters() {
    use std::io::Write;
    type Change = (&'static str, fn(&mut Vec<u8>));
    fn table(file: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
        let word = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let count = usize::from(u16::from_be_bytes([file[4], file[5]]));
        (0..count).map(|ix| 12 + 16 * ix).find(|&at| &file[at..at + 4] == tag).map(|at| (at, word(at + 8)))
    }
    fn set(file: &mut [u8], tag: &[u8; 4], offset: usize, value: &[u8]) {
        let (_, start) = table(file, tag).unwrap();
        file[start + offset..start + offset + value.len()].copy_from_slice(value);
    }
    fn hide(file: &mut [u8], tags: &[(&[u8; 4], &[u8; 4])]) {
        for (tag, other) in tags {
            if let Some((at, _)) = table(file, tag) {
                file[at..at + 4].copy_from_slice(*other);
            }
        }
    }
    let changes: [Change; 8] = [
        ("as it is", |_| ()),
        ("isFixedPitch 1", |file| set(file, b"post", 12, &[0, 0, 0, 1])),
        ("isFixedPitch 0", |file| set(file, b"post", 12, &[0; 4])),
        ("isFixedPitch 1, panose proportion 0", |file| {
            set(file, b"post", 12, &[0, 0, 0, 1]);
            set(file, b"OS/2", 35, &[0]);
        }),
        ("isFixedPitch 0, panose proportion 9", |file| {
            set(file, b"post", 12, &[0; 4]);
            set(file, b"OS/2", 35, &[9]);
        }),
        ("isFixedPitch 0, panose proportion 0", |file| {
            set(file, b"post", 12, &[0; 4]);
            set(file, b"OS/2", 35, &[0]);
        }),
        ("no GSUB, no GPOS", |file| hide(file, &[(b"GSUB", b"GSUC"), (b"GPOS", b"GPOT")])),
        ("no hints", |file| hide(file, &[(b"cvt ", b"cvtz"), (b"fpgm", b"fpgn"), (b"prep", b"preq")])),
    ];
    let mut out = String::new();
    for family in [fonts::CODE, fonts::SARASA] {
        for (what, change) in &changes {
            let engine = platform::current_platform(true).text_system();
            let files = fonts::built_in().into_iter().map(|file| {
                let mut file = file.into_owned();
                if table(&file, b"glyf").is_some() {
                    change(&mut file);
                }
                Cow::Owned(file)
            });
            engine.add_fonts(files.collect()).unwrap();
            let font_id = engine.font_id(&font(SharedString::from(family.to_owned()))).unwrap();
            let of = |text: &str| {
                let line = engine.layout_line(text, px(SIZE), &[FontRun { len: text.len(), font_id }]);
                let glyphs: Vec<_> = line.runs.iter().flat_map(|run| run.glyphs.iter().map(|glyph| (run.font_id.0, glyph.id.0))).collect();
                format!("{} {glyphs:?}", f32::from(line.width))
            };
            let glyph = engine.glyph_for_char(font_id, '가');
            let advance = glyph.map(|glyph| engine.advance(font_id, glyph).unwrap().width);
            out += &format!("{family}, {what}: font {}, 가 {glyph:?} design {advance:?}, line {}; a {}; 가a {}\n", font_id.0, of("가"), of("a"), of("가a"));
        }
    }
    std::io::stderr().write_all(format!("\nFACTS\n{out}END OF FACTS\n").as_bytes()).unwrap();
}
