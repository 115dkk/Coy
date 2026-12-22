//! Desktop interface strings, keyed by the English copy (ADR 0015, decision 8).

mod catalog;
mod clock;
mod interpolate;
mod locale;
mod plural;

use std::borrow::Cow;

use catalog::{Catalog, ENGLISH, catalog};
use interpolate::interpolate;
pub use locale::Locale;
pub use plural::{PluralCategory, plural_category};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Arg<'a> {
    Str(&'a str),
    Int(i64),
}

/// A snapshot of the selected language. Clones share immutable catalogs.
#[derive(Clone, Copy)]
pub struct Strings {
    locale: Locale,
    catalog: &'static Catalog,
}

fn lookup(catalog: &'static Catalog, key: &str) -> Option<&'static str> {
    catalog.get(key).map(String::as_str).filter(|text| !text.is_empty())
}

fn counted(catalog: &'static Catalog, locale: Locale, key: &str, count: i64) -> Option<&'static str> {
    let suffix = plural_category(locale, count).suffix();
    lookup(catalog, &format!("{key}_{suffix}")).or_else(|| lookup(catalog, key))
}

impl Strings {
    pub fn new(locale: Locale) -> Self {
        Self { locale, catalog: catalog(locale) }
    }

    pub fn locale(&self) -> Locale {
        self.locale
    }

    /// Return the untranslated key itself when neither catalog has an entry.
    pub fn t<'a>(&self, key: &'a str) -> Cow<'a, str> {
        Cow::Borrowed(lookup(self.catalog, key).or_else(|| lookup(&ENGLISH, key)).unwrap_or(key))
    }

    /// Insert values verbatim. A numeric `count` also triggers plural selection.
    pub fn t_with(&self, key: &str, args: &[(&str, Arg<'_>)]) -> String {
        if let Some((_, Arg::Int(count))) = args.iter().find(|(name, _)| *name == "count") {
            return self.t_count(key, *count, args);
        }
        interpolate(&self.t(key), self.locale, None, args)
    }

    /// Prefer the locale's counted form, then its base key. If both are missing,
    /// reselect in English (e.g. Russian `one` at 21 is English `other`).
    pub fn t_count(&self, key: &str, count: i64, args: &[(&str, Arg<'_>)]) -> String {
        let text = counted(self.catalog, self.locale, key, count).or_else(|| counted(&ENGLISH, Locale::En, key, count)).unwrap_or(key);
        interpolate(text, self.locale, Some(count), args)
    }
}
