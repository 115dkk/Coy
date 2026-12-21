/// Selectable interface languages, in the order of Mixdog's language picker.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Locale {
    En,
    Ko,
    Ja,
    ZhCn,
    ZhTw,
    Es,
    Fr,
    De,
    It,
    PtBr,
    Ru,
    Vi,
}

impl Locale {
    pub const ALL: [Self; 12] = [Self::En, Self::Ko, Self::Ja, Self::ZhCn, Self::ZhTw, Self::Es, Self::Fr, Self::De, Self::It, Self::PtBr, Self::Ru, Self::Vi];

    pub fn tag(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ko => "ko",
            Self::Ja => "ja",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::Es => "es",
            Self::Fr => "fr",
            Self::De => "de",
            Self::It => "it",
            Self::PtBr => "pt-BR",
            Self::Ru => "ru",
            Self::Vi => "vi",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Ko => "한국어",
            Self::Ja => "日本語",
            Self::ZhCn => "中文（简体）",
            Self::ZhTw => "中文（繁體）",
            Self::Es => "Español",
            Self::Fr => "Français",
            Self::De => "Deutsch",
            Self::It => "Italiano",
            Self::PtBr => "Português (Brasil)",
            Self::Ru => "Русский",
            Self::Vi => "Tiếng Việt",
        }
    }

    /// Stored choices must match a picker tag exactly, unlike system preferences.
    pub fn from_tag(tag: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|locale| locale.tag() == tag)
    }

    pub fn negotiate<'a>(preferred: impl IntoIterator<Item = &'a str>) -> Self {
        preferred.into_iter().find_map(Self::system_locale).unwrap_or(Self::En)
    }

    fn system_locale(tag: &str) -> Option<Self> {
        let lower = tag.trim().to_ascii_lowercase();
        let mut parts = lower.split(['-', '_']);
        let base = parts.next()?;
        if base == "zh" {
            // Explicit script beats region, including on systems using underscores.
            return Some(if parts.clone().any(|part| part == "hans") {
                Self::ZhCn
            } else if parts.any(|part| matches!(part, "hant" | "tw" | "hk" | "mo")) {
                Self::ZhTw
            } else {
                Self::ZhCn
            });
        }
        Self::ALL.into_iter().find(|locale| locale.tag().split('-').next() == Some(base))
    }
}
