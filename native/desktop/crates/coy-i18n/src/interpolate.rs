use crate::{Arg, Locale};

/// Scan only the template, never the inserted values. As in i18next with
/// escapeValue: false, neither markup nor delimiters in a value need escaping.
pub(crate) fn interpolate(mut text: &str, locale: Locale, count: Option<i64>, args: &[(&str, Arg<'_>)]) -> String {
    let mut output = String::with_capacity(text.len());
    while let Some((prefix, rest)) = text.split_once("{{") {
        let Some((placeholder, tail)) = rest.split_once("}}") else { break };
        output.push_str(prefix);
        text = tail;
        let name = placeholder.trim();
        let value = count.filter(|_| name == "count").map(Arg::Int).or_else(|| args.iter().find(|(key, _)| *key == name).map(|(_, value)| *value));
        match value {
            Some(Arg::Str(value)) => {
                output.push_str(value);
                // Mixdog marks only string arguments for particle resolution.
                if locale == Locale::Ko {
                    text = resolve_particle(value, text, &mut output);
                }
            }
            Some(Arg::Int(n)) => output.push_str(&n.to_string()),
            None => output.extend(["{{", placeholder, "}}"]),
        }
    }
    output.push_str(text);
    output
}

// reference/ko-particle.ts: the final consonant index of a Hangul syllable,
// of a digit's Korean reading (영 일 이 삼 사 오 육 칠 팔 구), or of a Latin
// end as it is read (솔, 스트림, 브라운). A capital is read by its own name.
fn final_consonant(value: &str) -> u32 {
    let value = value.trim_end();
    match value.chars().next_back() {
        Some(c @ '가'..='힣') => (c as u32 - '가' as u32) % 28,
        Some(c @ '0'..='9') => [21, 8, 0, 16, 0, 0, 1, 8, 8, 0][c as usize - '0' as usize],
        Some('g') if value.ends_with("ng") => 21,
        Some('l' | 'L' | 'R') => 8,
        Some('m' | 'M') => 16,
        Some('n' | 'N') => 4,
        _ => 0,
    }
}

fn resolve_particle<'a>(value: &str, tail: &'a str, output: &mut String) -> &'a str {
    let after_quotes = tail.trim_start_matches(['"', '\'', '”', '’', '」', '』', ')', ']']);
    for (dual, with_final, without) in
        [("이(가)", "이", "가"), ("을(를)", "을", "를"), ("은(는)", "은", "는"), ("과(와)", "과", "와"), ("와(과)", "과", "와"), ("(으)로", "으로", "로")]
    {
        if let Some(rest) = after_quotes.strip_prefix(dual) {
            output.push_str(&tail[..tail.len() - after_quotes.len()]);
            let jong = final_consonant(value);
            let rieul = jong == 8;
            output.push_str(if jong == 0 || (rieul && dual == "(으)로") { without } else { with_final });
            return rest;
        }
    }
    tail
}
