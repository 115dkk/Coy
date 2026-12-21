//! A reader for the plain data literals in the reference TypeScript (the presets): objects whose keys are identifiers
//! or quoted strings, arrays, and quoted strings, with comments and trailing commas.

/// A data literal.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Literal {
    String(String),
    Object(Vec<(String, Literal)>),
    Array(Vec<Literal>),
}

impl Literal {
    pub fn get(&self, key: &str) -> Option<&Literal> {
        match self {
            Literal::Object(entries) => entries.iter().find(|(name, _)| name == key).map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Literal::String(text) => Some(text),
            _ => None,
        }
    }
}

/// The literal `const <name>` (or `export const <name>`) is assigned in `source`: the first object or array after its
/// `=`, so a type annotation in between is passed over.
pub(crate) fn constant(source: &str, name: &str) -> Option<Literal> {
    let pattern = format!("const {name}");
    let mut from = 0;
    let start = loop {
        let at = from + source[from..].find(&pattern)?;
        let after = at + pattern.len();
        if !source[after..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
            break after;
        }
        from = after;
    };
    let equals = start + source[start..].find('=')?;
    let open = equals + source[equals..].find(['{', '['])?;
    let chars: Vec<char> = source[open..].chars().collect();
    let mut at = 0;
    value(&chars, &mut at)
}

fn skip(chars: &[char], at: &mut usize) {
    loop {
        while chars.get(*at).is_some_and(|c| c.is_whitespace()) {
            *at += 1;
        }
        match (chars.get(*at), chars.get(*at + 1)) {
            (Some('/'), Some('/')) => {
                while chars.get(*at).is_some_and(|&c| c != '\n') {
                    *at += 1;
                }
            }
            (Some('/'), Some('*')) => {
                *at += 2;
                while *at < chars.len() && !(chars[*at] == '*' && chars.get(*at + 1) == Some(&'/')) {
                    *at += 1;
                }
                *at = (*at + 2).min(chars.len());
            }
            _ => return,
        }
    }
}

fn value(chars: &[char], at: &mut usize) -> Option<Literal> {
    skip(chars, at);
    match chars.get(*at)? {
        '\'' | '"' => string(chars, at).map(Literal::String),
        '{' => {
            *at += 1;
            let mut entries = Vec::new();
            loop {
                skip(chars, at);
                if chars.get(*at) == Some(&'}') {
                    *at += 1;
                    return Some(Literal::Object(entries));
                }
                let key = match chars.get(*at)? {
                    '\'' | '"' => string(chars, at)?,
                    _ => identifier(chars, at)?,
                };
                skip(chars, at);
                if chars.get(*at) != Some(&':') {
                    return None;
                }
                *at += 1;
                entries.push((key, value(chars, at)?));
                skip(chars, at);
                match chars.get(*at)? {
                    ',' => *at += 1,
                    '}' => {}
                    _ => return None,
                }
            }
        }
        '[' => {
            *at += 1;
            let mut items = Vec::new();
            loop {
                skip(chars, at);
                if chars.get(*at) == Some(&']') {
                    *at += 1;
                    return Some(Literal::Array(items));
                }
                items.push(value(chars, at)?);
                skip(chars, at);
                match chars.get(*at)? {
                    ',' => *at += 1,
                    ']' => {}
                    _ => return None,
                }
            }
        }
        _ => None,
    }
}

fn identifier(chars: &[char], at: &mut usize) -> Option<String> {
    let start = *at;
    while chars.get(*at).is_some_and(|&c| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
        *at += 1;
    }
    (*at > start && !chars[start].is_ascii_digit()).then(|| chars[start..*at].iter().collect())
}

fn string(chars: &[char], at: &mut usize) -> Option<String> {
    let quote = chars[*at];
    *at += 1;
    let mut out = String::new();
    loop {
        let c = *chars.get(*at)?;
        *at += 1;
        match c {
            _ if c == quote => return Some(out),
            '\n' => return None,
            '\\' => {
                let escaped = *chars.get(*at)?;
                *at += 1;
                match escaped {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    'u' => {
                        let digits: String = chars.get(*at..*at + 4)?.iter().collect();
                        *at += 4;
                        out.push(char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?);
                    }
                    other => out.push(other),
                }
            }
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_objects_arrays_and_comments() {
        let source = r"
            type Pair = { dark: string };
            const OTHER = 1;
            export const DOCS: readonly Doc[] = [
              // A comment.
              { name: 'Ros\u00e9', roles: { 'surface-raised': { dark: '#111', light: '#eee' }, }, },
              /* another */ { name: 'It\'s', list: ['a', 'b'] },
            ];
        ";
        let docs = constant(source, "DOCS").expect("the literal reads");
        let Literal::Array(items) = &docs else { panic!("an array") };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].get("name").and_then(Literal::as_str), Some("Rosé"));
        assert_eq!(
            items[0].get("roles").and_then(|roles| roles.get("surface-raised")).and_then(|pair| pair.get("light")).and_then(Literal::as_str),
            Some("#eee")
        );
        assert_eq!(items[1].get("name").and_then(Literal::as_str), Some("It's"));
        assert_eq!(constant(source, "DOC"), None);
    }
}
