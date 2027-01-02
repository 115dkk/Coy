//! Pick a face before copying the tables shared by the collection.

use std::sync::Arc;

use mixdog_fonts::Face;
use skrifa::Tag;
use skrifa::raw::CollectionRef;
use unicode_script::{Script, UnicodeScript};
use write_fonts::FontBuilder;

use super::{EmbedError, TYPOGRAPHIC_STAND_INS};

fn language(text: &str) -> &'static [&'static str] {
    let mut kana = false;
    for character in text.chars() {
        match character.script() {
            Script::Hangul => return &["kr", "ko", "korean"],
            Script::Hiragana | Script::Katakana => kana = true,
            _ => {}
        }
    }
    if kana { &["jp", "ja", "japanese"] } else { &[] }
}

fn rank(face: &Face, language: &[&str]) -> (bool, bool, u16, bool) {
    let names = [&face.family, &face.legacy_family, &face.full_name, &face.postscript_name, &face.subfamily];
    let mut matched = false;
    let mut mono = false;
    let mut bold = false;
    for name in names {
        let lower = name.to_ascii_lowercase();
        mono |= lower.contains("mono");
        bold |= lower.contains("bold");
        matched |= lower.split(|c: char| !c.is_ascii_alphabetic()).any(|word| {
            let region = word.rsplit_once("cjk").map_or(word, |(_, region)| region);
            language.contains(&region)
        });
    }
    let weight = face.style.weight.abs_diff(400);
    (mono || bold || weight != 0, mono, weight, !matched)
}

pub(super) fn extract(bytes: Vec<u8>, text: &str) -> Result<Vec<u8>, EmbedError> {
    let damaged = || EmbedError::new("_this.font.createSubset is not a function");
    let data: Arc<[u8]> = Arc::from(bytes);
    let collection = CollectionRef::new(&data).map_err(|_| damaged())?;
    let language = language(text);
    let mut best = None;
    for font in collection.iter().flatten() {
        if font.table_data(Tag::new(b"glyf")).is_none() && font.table_data(Tag::new(b"CFF ")).is_none() {
            continue;
        }
        let Ok(face) = Face::new(Arc::clone(&data), font.ttc_index().ok_or_else(damaged)?) else { continue };
        let Some(parsed) = face.parsed() else { continue };
        let has = |c| parsed.glyph_index(c).is_some();
        let covers = text
            .chars()
            .all(|c| c <= ' ' || has(c) || TYPOGRAPHIC_STAND_INS.iter().any(|(key, replacements)| *key == c && replacements.iter().copied().any(has)));
        // Keep a face even if none covers the text, so the caller can name the missing characters.
        let key = (!covers, rank(&face, language));
        if best.as_ref().is_none_or(|(previous, _)| key < *previous) {
            best = Some((key, font));
        }
    }
    let (_, font) = best.ok_or_else(damaged)?;
    let records = font.table_directory().table_records();
    let size: u64 = records.iter().map(|record| u64::from(record.length())).sum();
    if size > data.len() as u64 || records.len() >= 4096 {
        return Err(damaged());
    }
    Ok(FontBuilder::new().copy_missing_tables(font).build())
}
