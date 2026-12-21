use crate::Locale;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluralCategory {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl PluralCategory {
    pub(crate) fn suffix(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::One => "one",
            Self::Two => "two",
            Self::Few => "few",
            Self::Many => "many",
            Self::Other => "other",
        }
    }
}

/// CLDR cardinal rules restricted to integer counts in the supported locales.
pub fn plural_category(locale: Locale, n: i64) -> PluralCategory {
    use Locale::*;
    use PluralCategory::*;

    let n = n.unsigned_abs();
    match locale {
        Ko | Ja | Vi | ZhCn | ZhTw => Other,
        Ru => match (n % 10, n % 100) {
            (1, 11) | (2..=4, 12..=14) => Many,
            (1, _) => One,
            (2..=4, _) => Few,
            _ => Many,
        },
        Fr | PtBr if n == 0 => One,
        Es | Fr | It | PtBr if n != 0 && n.is_multiple_of(1_000_000) => Many,
        En | De | Es | Fr | It | PtBr if n == 1 => One,
        _ => Other,
    }
}
