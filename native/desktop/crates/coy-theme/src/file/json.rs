//! JSON read the way JavaScript's `JSON.parse` reads it, and the bits of JavaScript the theme file reader leans on:
//! object keys in JavaScript's property order, `String(value)`, `trim()` and UTF-16 lengths.

use std::fmt;

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

/// A JSON value. An object keeps its keys in JavaScript's property order: array indices first, ascending, then the
/// other keys as written; a repeated key keeps its first place and its last value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn parse(text: &str) -> Option<Json> {
        serde_json::from_str(text).ok()
    }

    /// An object's member.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(entries) => entries.iter().find(|(name, _)| name == key).map(|(_, value)| value),
            _ => None,
        }
    }

    /// `String(value)` in JavaScript.
    pub fn js_string(&self) -> String {
        match self {
            Json::Null => "null".into(),
            Json::Bool(value) => value.to_string(),
            Json::Number(value) => js_number(*value),
            Json::String(value) => value.clone(),
            Json::Array(items) => items.iter().map(|item| if *item == Json::Null { String::new() } else { item.js_string() }).collect::<Vec<_>>().join(","),
            Json::Object(_) => "[object Object]".into(),
        }
    }
}

/// An array index as JavaScript orders property keys: a canonical decimal integer below 2³² − 1.
fn array_index(key: &str) -> Option<u32> {
    let canonical = key == "0" || (!key.starts_with('0') && !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_digit()));
    key.parse::<u32>().ok().filter(|&index| canonical && index != u32::MAX)
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Json, D::Error> {
        deserializer.deserialize_any(JsonVisitor)
    }
}

struct JsonVisitor;

impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Json;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON")
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Json, E> {
        Ok(Json::Bool(value))
    }

    // JavaScript numbers are doubles.
    fn visit_i64<E>(self, value: i64) -> Result<Json, E> {
        Ok(Json::Number(value as f64))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Json, E> {
        Ok(Json::Number(value as f64))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Json, E> {
        Ok(Json::Number(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<Json, E> {
        Ok(Json::String(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<Json, E> {
        Ok(Json::String(value))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(Json::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut entries: Vec<(String, Json)> = Vec::new();
        while let Some((key, value)) = map.next_entry::<String, Json>()? {
            match entries.iter_mut().find(|(name, _)| *name == key) {
                Some(entry) => entry.1 = value,
                None => entries.push((key, value)),
            }
        }
        // Stable: the other keys keep the order they were written in.
        entries.sort_by_key(|(key, _)| array_index(key).map_or((1, 0), |index| (0, index)));
        Ok(Json::Object(entries))
    }
}

/// `Number.prototype.toString()`: the shortest digits that read back as the same double, in plain notation from 1e-7
/// up to 1e21 and in exponent notation outside it.
pub(crate) fn js_number(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value == 0.0 {
        return "0".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if value < 0.0 {
        return format!("-{}", js_number(-value));
    }
    // `{:e}` writes the shortest round-trip digits as d.ddde±x.
    let scientific = format!("{value:e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let k = i32::try_from(digits.len()).unwrap_or(i32::MAX);
    let n = exponent + 1;
    if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat(usize::try_from(n - k).unwrap_or(0)))
    } else if 0 < n && n <= 21 {
        let (whole, fraction) = digits.split_at(usize::try_from(n).unwrap_or(0));
        format!("{whole}.{fraction}")
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat(usize::try_from(-n).unwrap_or(0)))
    } else {
        let sign = if n - 1 < 0 { '-' } else { '+' };
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() { String::new() } else { format!(".{rest}") };
        format!("{first}{rest}e{sign}{}", (n - 1).abs())
    }
}

/// JavaScript's `String.prototype.trim()`: its whitespace is ECMAScript's WhiteSpace and LineTerminator (U+FEFF among
/// them, U+0085 not), which differs from Rust's.
pub(crate) fn js_trim(text: &str) -> &str {
    let space = |c: char| {
        matches!(
            c,
            '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
                ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
        )
    };
    text.trim_matches(space)
}

/// A string's `length` in JavaScript: UTF-16 code units.
pub(crate) fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_follow_javascript_property_order() {
        let Some(Json::Object(entries)) = Json::parse(r#"{"b": 1, "2": 2, "a": 3, "1": 4, "01": 5, "b": 6}"#) else { panic!("an object") };
        let keys: Vec<&str> = entries.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys, ["1", "2", "b", "a", "01"]);
        assert_eq!(entries[2].1, Json::Number(6.0));
    }

    #[test]
    fn string_matches_javascript() {
        let read = |text: &str| Json::parse(text).map(|json| json.js_string());
        assert_eq!(read("null").as_deref(), Some("null"));
        assert_eq!(read("2").as_deref(), Some("2"));
        assert_eq!(read("2.50").as_deref(), Some("2.5"));
        assert_eq!(read("[1, null, \"x\", [2, 3]]").as_deref(), Some("1,,x,2,3"));
        assert_eq!(read("{}").as_deref(), Some("[object Object]"));
        assert_eq!(read("true").as_deref(), Some("true"));
    }

    #[test]
    fn numbers_print_as_javascript_prints_them() {
        for (value, text) in [
            (1.0, "1"),
            (0.1, "0.1"),
            (1e21, "1e+21"),
            (1e20, "100000000000000000000"),
            (1.5e-7, "1.5e-7"),
            (0.000001, "0.000001"),
            (123.456, "123.456"),
            (-0.0, "0"),
            (-12.5, "-12.5"),
            (12345678901234567890.0, "12345678901234567000"),
        ] {
            assert_eq!(js_number(value), text);
        }
    }

    #[test]
    fn trim_and_length_follow_javascript() {
        assert_eq!(js_trim("\u{feff} name \u{3000}"), "name");
        assert_eq!(js_trim("\u{85}name"), "\u{85}name");
        assert_eq!(utf16_len("a😀"), 3);
    }
}
