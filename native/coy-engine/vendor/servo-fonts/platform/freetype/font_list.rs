/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::ptr;
use std::sync::{LazyLock, Mutex, PoisonError};

use fontconfig_sys::constants::{
    FC_CHARSET, FC_FAMILY, FC_FILE, FC_FONTFORMAT, FC_INDEX, FC_SLANT, FC_SLANT_ITALIC, FC_SLANT_OBLIQUE,
    FC_WEIGHT, FC_WEIGHT_BOLD, FC_WEIGHT_EXTRABLACK, FC_WEIGHT_REGULAR, FC_WIDTH,
    FC_WIDTH_CONDENSED, FC_WIDTH_EXPANDED, FC_WIDTH_EXTRACONDENSED, FC_WIDTH_EXTRAEXPANDED,
    FC_WIDTH_NORMAL, FC_WIDTH_SEMICONDENSED, FC_WIDTH_SEMIEXPANDED, FC_WIDTH_ULTRACONDENSED,
    FC_WIDTH_ULTRAEXPANDED,
};
use fontconfig_sys::{
    FcChar8, FcCharSetAddChar, FcCharSetCreate, FcCharSetDestroy, FcCharSetHasChar,
    FcConfigGetCurrent, FcConfigGetFonts, FcConfigSubstitute, FcDefaultSubstitute,
    FcFontMatch, FcFontSetDestroy, FcFontSetList, FcMatchPattern, FcNameParse, FcObjectSetAdd,
    FcObjectSetCreate, FcObjectSetDestroy, FcPattern, FcPatternAddCharSet, FcPatternAddString,
    FcPatternCreate, FcPatternDestroy, FcPatternGetCharSet, FcPatternGetInteger, FcPatternGetString, FcResultMatch, FcSetSystem,
};
use fonts_traits::{FontTemplate, FontTemplateDescriptor, LocalFontIdentifier};
use icu_locale_core::subtags::language;
use libc::{c_char, c_int};
use log::debug;
use servo_base::text::{UnicodeBlock, UnicodeBlockMethod};
use style::Atom;
use style::values::computed::font::GenericFontFamily;
use style::values::computed::{FontStyle, FontWeight, FontWidth};
use unicode_script::Script;

use crate::font::map_platform_values_to_style_values;
use crate::platform::add_noto_fallback_families;
use crate::{
    EmojiPresentationPreference, FallbackFontSelectionOptions, FontIdentifier,
    LowercaseFontFamilyName,
};

pub(crate) fn for_each_available_family<F>(mut callback: F)
where
    F: FnMut(&str),
{
    unsafe {
        let config = FcConfigGetCurrent();
        let font_set = FcConfigGetFonts(config, FcSetSystem);
        for i in 0..((*font_set).nfont as isize) {
            let font = (*font_set).fonts.offset(i);
            let mut family: *mut FcChar8 = ptr::null_mut();
            let mut format: *mut FcChar8 = ptr::null_mut();
            let mut v: c_int = 0;
            if FcPatternGetString(*font, FC_FONTFORMAT.as_ptr() as *mut c_char, v, &mut format) !=
                FcResultMatch
            {
                continue;
            }

            // Skip bitmap fonts. They aren't supported by FreeType.
            let fontformat = CStr::from_ptr(format as *const c_char);
            if !matches!(fontformat.to_bytes(), b"TrueType" | b"CFF" | b"Type 1") {
                continue;
            }

            while FcPatternGetString(*font, FC_FAMILY.as_ptr() as *mut c_char, v, &mut family) ==
                FcResultMatch
            {
                let family_name = match CStr::from_ptr(family as *const c_char).to_str() {
                    Ok(family_name) => family_name,
                    Err(error) => {
                        log::error!(
                            "Ignoring font family because its name contains invalid UTF-8: {error:?}"
                        );
                        continue;
                    },
                };
                callback(family_name);
                v += 1;
            }
        }
    }
}

pub(crate) fn for_each_variation<F>(family_name: &str, mut callback: F)
where
    F: FnMut(FontTemplate),
{
    unsafe {
        let config = FcConfigGetCurrent();
        let mut font_set = FcConfigGetFonts(config, FcSetSystem);
        let font_set_array_ptr = &mut font_set;
        let pattern = FcPatternCreate();
        debug_assert!(!pattern.is_null());
        if pattern.is_null() {
            log::error!("Failed to create FcPattern");
            return;
        }

        let Ok(family_name_cstr) = CString::new(family_name) else {
            return;
        };
        let ok = FcPatternAddString(
            pattern,
            FC_FAMILY.as_ptr() as *mut c_char,
            family_name_cstr.as_ptr() as *const FcChar8,
        );
        debug_assert_ne!(ok, 0);
        if ok == 0 {
            log::error!("Failed to create FcPattern");
            return;
        }

        let object_set = FcObjectSetCreate();
        debug_assert!(!object_set.is_null());
        if object_set.is_null() {
            log::error!("Failed to create FcObjectSet");
            return;
        }

        FcObjectSetAdd(object_set, FC_FILE.as_ptr() as *mut c_char);
        FcObjectSetAdd(object_set, FC_INDEX.as_ptr() as *mut c_char);
        FcObjectSetAdd(object_set, FC_WEIGHT.as_ptr() as *mut c_char);
        FcObjectSetAdd(object_set, FC_SLANT.as_ptr() as *mut c_char);
        FcObjectSetAdd(object_set, FC_WIDTH.as_ptr() as *mut c_char);

        let matches = FcFontSetList(config, font_set_array_ptr, 1, pattern, object_set);
        debug!("Found {} variations for {}", (*matches).nfont, family_name);

        for variation_index in 0..((*matches).nfont as isize) {
            let font = (*matches).fonts.offset(variation_index);

            let mut path: *mut FcChar8 = ptr::null_mut();
            let result = FcPatternGetString(*font, FC_FILE.as_ptr() as *mut c_char, 0, &mut path);
            assert_eq!(result, FcResultMatch);

            let mut index: libc::c_int = 0;
            let result =
                FcPatternGetInteger(*font, FC_INDEX.as_ptr() as *mut c_char, 0, &mut index);
            assert_eq!(result, FcResultMatch);

            let Some(weight) = font_weight_from_fontconfig_pattern(*font) else {
                continue;
            };
            let Some(width) = font_width_from_fontconfig_pattern(*font) else {
                continue;
            };
            let Some(style) = font_style_from_fontconfig_pattern(*font) else {
                continue;
            };

            let path = match CStr::from_ptr(path as *const c_char).to_str() {
                Ok(path) => path,
                Err(error) => {
                    log::error!(
                        "Ignoring font variation from the {family_name:?} family because file path contains invalid UTF-8: {error:?}"
                    );
                    continue;
                },
            };
            let local_font_identifier = LocalFontIdentifier {
                path: Atom::from(path),
                face_index: (index & 0xFFFF) as u16,
                named_instance_index: (index >> 16) as u16,
            };
            let descriptor = FontTemplateDescriptor::new(weight, width, style);

            callback(FontTemplate::new(
                FontIdentifier::Local(local_font_identifier),
                descriptor,
                None,
            ))
        }

        FcFontSetDestroy(matches);
        FcPatternDestroy(pattern);
        FcObjectSetDestroy(object_set);
    }
}

/// Coy: the family that the person's system has for a letter, by fontconfig, whatever its name is.
fn family_with(character: char) -> Option<&'static str> {
    type Known = HashMap<char, Option<&'static str>>;
    static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
    // A name is kept for good. There are no more of them than the system has families.
    static NAMES: LazyLock<Mutex<HashSet<&'static str>>> = LazyLock::new(Mutex::default);

    if let Some(known) = KNOWN.lock().unwrap_or_else(PoisonError::into_inner).get(&character) {
        return *known;
    }
    let found = ask_for_family_with(character).map(|name| {
        let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
        names.get(name.as_str()).copied().unwrap_or_else(|| {
            let name: &'static str = Box::leak(name.into_boxed_str());
            names.insert(name);
            name
        })
    });
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    // A page may have every letter there is on it.
    if known.len() >= 1 << 14 {
        known.clear();
    }
    known.insert(character, found);
    found
}

fn ask_for_family_with(character: char) -> Option<String> {
    let charset_name = FC_CHARSET.as_ptr() as *mut c_char;
    // SAFETY: each object is made and destroyed here. What is read out of a pattern belongs to it and is copied before it goes.
    unsafe {
        let pattern = FcNameParse(c"sans-serif:scalable=true".as_ptr() as *mut FcChar8);
        let wanted = FcCharSetCreate();
        if pattern.is_null() || wanted.is_null() {
            return None;
        }
        FcCharSetAddChar(wanted, character as u32);
        FcPatternAddCharSet(pattern, charset_name, wanted);
        FcCharSetDestroy(wanted);
        FcConfigSubstitute(ptr::null_mut(), pattern, FcMatchPattern);
        FcDefaultSubstitute(pattern);

        let mut result = 0;
        let best = FcFontMatch(ptr::null_mut(), pattern, &mut result);
        FcPatternDestroy(pattern);
        if best.is_null() {
            return None;
        }
        let (mut has, mut name) = (ptr::null_mut(), ptr::null_mut());
        // It names the best there is, which may not have the letter either.
        let family = (FcPatternGetCharSet(best, charset_name, 0, &mut has) == FcResultMatch &&
            FcCharSetHasChar(has, character as u32) != 0 &&
            FcPatternGetString(best, FC_FAMILY.as_ptr() as *mut c_char, 0, &mut name) ==
                FcResultMatch)
            .then(|| CStr::from_ptr(name as *const c_char).to_str().ok().map(str::to_owned))
            .flatten();
        FcPatternDestroy(best);
        family
    }
}

// Based on gfxPlatformGtk::GetCommonFallbackFonts() in Gecko
pub fn fallback_font_families(options: FallbackFontSelectionOptions) -> Vec<&'static str> {
    let mut families = Vec::new();
    if options.presentation_preference == EmojiPresentationPreference::Emoji {
        families.push("Noto Color Emoji");
    }

    add_noto_fallback_families(options.clone(), &mut families);

    if let Some(block) = options.character.block() {
        match block {
            // In Japanese typography, it is not common to use different fonts
            // for Kanji(Han), Hiragana, and Katakana within the same document.
            // We uniformly fallback to Japanese fonts when the document language is Japanese.
            _ if options.language == language!("ja") => {
                families.push("TakaoPGothic");
            },
            _ if matches!(
                Script::from(options.character),
                Script::Bopomofo | Script::Han
            ) && options.language != language!("ja") =>
            {
                families.push("WenQuanYi Micro Hei");
            },
            UnicodeBlock::HalfwidthandFullwidthForms |
            UnicodeBlock::EnclosedIdeographicSupplement => families.push("WenQuanYi Micro Hei"),
            UnicodeBlock::Hiragana |
            UnicodeBlock::Katakana |
            UnicodeBlock::KatakanaPhoneticExtensions => {
                families.push("TakaoPGothic");
            },
            _ => {},
        }
    }

    // Coy: the names above are all that Servo knows, and for Korean those are two of Noto's.
    families.extend(family_with(options.character));

    families.push("DejaVu Serif");
    families.push("FreeSerif");
    families.push("DejaVu Sans");
    families.push("DejaVu Sans Mono");
    families.push("FreeSans");
    families.push("Symbola");
    families.push("Droid Sans Fallback");

    families
}

pub(crate) fn default_system_generic_font_family(
    generic: GenericFontFamily,
) -> LowercaseFontFamilyName {
    let generic_string = match generic {
        GenericFontFamily::None | GenericFontFamily::Serif => c"serif",
        GenericFontFamily::SansSerif => c"sans-serif",
        GenericFontFamily::Monospace => c"monospace",
        GenericFontFamily::Cursive => c"cursive",
        GenericFontFamily::Fantasy => c"fantasy",
        GenericFontFamily::SystemUi => c"sans-serif",
    };

    let generic_name_ptr = generic_string.as_ptr();
    unsafe {
        let pattern = FcNameParse(generic_name_ptr as *mut FcChar8);
        FcConfigSubstitute(ptr::null_mut(), pattern, FcMatchPattern);
        FcDefaultSubstitute(pattern);

        let mut result = 0;
        let family_match = FcFontMatch(ptr::null_mut(), pattern, &mut result);

        if result == FcResultMatch {
            let mut match_string: *mut FcChar8 = ptr::null_mut();
            FcPatternGetString(
                family_match,
                FC_FAMILY.as_ptr() as *mut c_char,
                0,
                &mut match_string,
            );
            let family_name = CStr::from_ptr(match_string as *const c_char)
                .to_str()
                .expect("Font family name contains invalid UTF-8")
                .to_owned();

            FcPatternDestroy(family_match);
            FcPatternDestroy(pattern);

            return family_name.into();
        }

        FcPatternDestroy(family_match);
        FcPatternDestroy(pattern);
    }

    match generic {
        GenericFontFamily::None | GenericFontFamily::Serif => "Noto Serif",
        GenericFontFamily::SansSerif => "Noto Sans",
        GenericFontFamily::Monospace => "Deja Vu Sans Mono",
        GenericFontFamily::Cursive => "Comic Sans MS",
        GenericFontFamily::Fantasy => "Impact",
        GenericFontFamily::SystemUi => "Noto Sans",
    }
    .into()
}

fn font_style_from_fontconfig_pattern(pattern: *mut FcPattern) -> Option<FontStyle> {
    let mut slant: c_int = 0;
    unsafe {
        if FcResultMatch != FcPatternGetInteger(pattern, FC_SLANT.as_ptr(), 0, &mut slant) {
            return None;
        }
    }
    Some(match slant {
        FC_SLANT_ITALIC => FontStyle::ITALIC,
        FC_SLANT_OBLIQUE => FontStyle::OBLIQUE,
        _ => FontStyle::NORMAL,
    })
}

fn font_width_from_fontconfig_pattern(pattern: *mut FcPattern) -> Option<FontWidth> {
    let mut width: c_int = 0;
    unsafe {
        if FcResultMatch != FcPatternGetInteger(pattern, FC_WIDTH.as_ptr(), 0, &mut width) {
            return None;
        }
    }
    let mapping = [
        (FC_WIDTH_ULTRACONDENSED as f64, 0.5),
        (FC_WIDTH_EXTRACONDENSED as f64, 0.625),
        (FC_WIDTH_CONDENSED as f64, 0.75),
        (FC_WIDTH_SEMICONDENSED as f64, 0.875),
        (FC_WIDTH_NORMAL as f64, 1.0),
        (FC_WIDTH_SEMIEXPANDED as f64, 1.125),
        (FC_WIDTH_EXPANDED as f64, 1.25),
        (FC_WIDTH_EXTRAEXPANDED as f64, 1.50),
        (FC_WIDTH_ULTRAEXPANDED as f64, 2.00),
    ];

    let mapped_width = map_platform_values_to_style_values(&mapping, width as f64);
    Some(FontWidth::from_percentage(mapped_width as f32))
}

fn font_weight_from_fontconfig_pattern(pattern: *mut FcPattern) -> Option<FontWeight> {
    let mut weight: c_int = 0;
    unsafe {
        let result = FcPatternGetInteger(pattern, FC_WEIGHT.as_ptr(), 0, &mut weight);
        if result != FcResultMatch {
            return None;
        }
    }

    let mapping = [
        (0., 0.),
        (FC_WEIGHT_REGULAR as f64, 400_f64),
        (FC_WEIGHT_BOLD as f64, 700_f64),
        (FC_WEIGHT_EXTRABLACK as f64, 1000_f64),
    ];

    let mapped_weight = map_platform_values_to_style_values(&mapping, weight as f64);
    Some(FontWeight::from_float(mapped_weight as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Coy: a system whose only Korean font is none that Servo knows by name.
    #[test]
    fn a_letter_is_found_in_whatever_font_of_the_system_has_it() {
        let fonts = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../desktop/assets/fonts");
        let settings = std::env::temp_dir().join(format!("coy-fonts-{}.conf", std::process::id()));
        std::fs::write(&settings, format!("<fontconfig><dir>{fonts}</dir></fontconfig>")).unwrap();
        // SAFETY: it is the only test of this crate on this system, and nothing has asked fontconfig before.
        unsafe { std::env::set_var("FONTCONFIG_FILE", &settings) };
        let families = |character| {
            fallback_font_families(FallbackFontSelectionOptions { character, ..Default::default() })
        };
        let known = families('\u{e000}');
        for korean in ['가', '힣', '가'] {
            let found: Vec<_> = families(korean).into_iter().filter(|name| !known.contains(name)).collect();
            assert!(found.iter().any(|name| ["Pretendard", "Coy Mono", "Sarasa Mono K"].contains(name)), "{found:?}");
        }
        std::fs::remove_file(settings).unwrap();
    }
}
