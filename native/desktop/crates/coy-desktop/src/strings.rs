//! The interface language (ADR 0015, decision 8): Mixdog's catalogs keyed by its English text, the language negotiated
//! from the system's preferences, and GPUI Kit's own strings set to the same language where the Kit has it.

use std::borrow::Cow;

use coy_i18n::{Arg, Locale, Strings};
use gpui_kit::{App, Global, SharedString};

/// The languages GPUI Kit's `locales/ui.yml` carries. It has no Korean, German, Italian or Vietnamese yet.
const KIT_LOCALES: [&str; 12] = ["en", "ar", "da", "es", "fr", "ja", "pt-BR", "ru", "uk", "zh-CN", "zh-HK", "zh-TW"];

/// The app's language: a GPUI global so every view reads the same snapshot.
pub struct I18n(pub Strings);

impl Global for I18n {}

/// The interface language from the system's preferred languages (`COY_DESKTOP_LOCALE`, one tag, overrides them).
pub fn system_locale() -> Locale {
    if let Some(tag) = std::env::var("COY_DESKTOP_LOCALE").ok().filter(|tag| !tag.is_empty()) {
        return Locale::negotiate([tag.as_str()]);
    }
    let preferred: Vec<String> = sys_locale::get_locales().collect();
    Locale::negotiate(preferred.iter().map(String::as_str))
}

/// The Kit's language for `locale`: the same tag when the Kit has it, else English.
pub fn kit_locale(locale: Locale) -> &'static str {
    KIT_LOCALES.iter().copied().find(|tag| *tag == locale.tag()).unwrap_or("en")
}

/// Installs `locale` for the app and the Kit.
pub fn install(locale: Locale, cx: &mut App) {
    gpui_kit::component::set_locale(kit_locale(locale));
    cx.set_global(I18n(Strings::new(locale)));
}

/// A catalog string by its English key.
pub fn t(cx: &App, key: &str) -> SharedString {
    match cx.global::<I18n>().0.t(key) {
        Cow::Borrowed(text) => SharedString::new(text),
        Cow::Owned(text) => SharedString::from(text),
    }
}

/// A catalog string with its `{{placeholders}}` filled.
pub fn t_with(cx: &App, key: &str, args: &[(&str, Arg<'_>)]) -> SharedString {
    SharedString::from(cx.global::<I18n>().0.t_with(key, args))
}

/// Mixdog's compact elapsed time (`1m 05s`), from the catalogs' unit strings; empty under a second.
pub fn elapsed(strings: &Strings, ms: u64) -> String {
    let total = ms / 1_000;
    if total == 0 {
        return String::new();
    }
    let parts = [(total / 3_600, "{{hours}}h", "hours"), (total / 60 % 60, "{{minutes}}m", "minutes"), (total % 60, "{{seconds}}s", "seconds")];
    let first = parts.iter().position(|(count, ..)| *count > 0).unwrap_or(2);
    let last = parts.iter().rposition(|(count, ..)| *count > 0).unwrap_or(first).max(first);
    parts[first..=last]
        .iter()
        .enumerate()
        .map(|(index, (count, key, name))| {
            let value = if index > 0 { format!("{count:02}") } else { count.to_string() };
            strings.t_with(key, &[(name, Arg::Str(&value))])
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kit_follows_the_app_language_where_it_has_it() {
        assert_eq!(kit_locale(Locale::Ja), "ja");
        assert_eq!(kit_locale(Locale::ZhTw), "zh-TW");
        assert_eq!(kit_locale(Locale::PtBr), "pt-BR");
        for missing in [Locale::Ko, Locale::De, Locale::It, Locale::Vi] {
            assert_eq!(kit_locale(missing), "en", "{missing:?}");
        }
    }

    #[test]
    fn elapsed_time_is_compact_and_translated() {
        let en = Strings::new(Locale::En);
        assert_eq!(elapsed(&en, 400), "");
        assert_eq!(elapsed(&en, 6_700), "6s");
        assert_eq!(elapsed(&en, 65_000), "1m 05s");
        assert_eq!(elapsed(&en, 120_000), "2m");
        assert_eq!(elapsed(&en, 3_600_000 + 3_000), "1h 00m 03s");
        assert_eq!(elapsed(&Strings::new(Locale::Ko), 65_000), "1분 05초");
    }
}
