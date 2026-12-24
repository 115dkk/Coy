#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "blocking file bodies run only as lane jobs (lanes::run_fallible); the service never calls them on an async thread"
)]
//! What `.editorconfig` says about the end of a file's lines and of the file itself (<https://spec.editorconfig.org>), under the names
//! that VS Code has for the same settings, so [`crate::editorcfg`] reads it as one more scope. The nearest file that has a section for
//! the path wins, and one that says `root = true` ends the way up. That way goes beyond the project: a package of a larger repository
//! is often opened by itself.

use std::path::Path;

use regex::Regex;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;

/// A larger file is nobody's settings.
const MAX_BYTES: u64 = 1024 * 1024;

pub(crate) fn settings(path: &Path) -> Map<String, Value> {
    let mut files = Vec::new();
    for folder in path.ancestors().skip(1) {
        let Some(text) = read(&folder.join(".editorconfig")) else { continue };
        let root = is_root(&text);
        files.push((folder, text));
        if root {
            break;
        }
    }
    let mut found = Map::new();
    for (folder, text) in files.iter().rev() {
        let relative = path.strip_prefix(folder).unwrap_or(path).to_string_lossy().replace('\\', "/");
        apply(text, &relative, &mut found);
    }
    found
}

fn read(file: &Path) -> Option<String> {
    std::fs::metadata(file).ok().filter(|meta| meta.is_file() && meta.len() <= MAX_BYTES)?;
    std::fs::read_to_string(file).ok().map(|text| text.trim_start_matches('\u{feff}').to_owned())
}

/// `key = value`, both without regard to case.
fn property(line: &str) -> Option<(String, String)> {
    let (key, value) = line.split_once('=')?;
    Some((key.trim().to_ascii_lowercase(), value.trim().to_ascii_lowercase()))
}

/// The pattern of a section's line.
fn section(line: &str) -> Option<&str> {
    line.strip_prefix('[').and_then(|rest| rest.rfind(']').map(|end| &rest[..end]))
}

fn is_root(text: &str) -> bool {
    let before_sections = text.lines().map(str::trim).take_while(|line| section(line).is_none());
    before_sections.filter_map(property).any(|(key, value)| key == "root" && value == "true")
}

fn apply(text: &str, relative: &str, found: &mut Map<String, Value>) {
    let mut applies = false;
    for line in text.lines().map(str::trim) {
        if let Some(pattern) = section(line) {
            applies = matches(pattern, relative);
            continue;
        }
        let Some((key, value)) = property(line).filter(|_| applies) else { continue };
        let (name, setting) = match (key.as_str(), value.as_str()) {
            ("end_of_line", "lf") => ("files.eol", json!("\n")),
            ("end_of_line", "crlf") => ("files.eol", json!("\r\n")),
            ("end_of_line", "cr") => ("files.eol", json!("\r")),
            ("insert_final_newline", "true") => ("files.insertFinalNewline", json!(true)),
            ("insert_final_newline", "false") => ("files.insertFinalNewline", json!(false)),
            // Takes back what a file further up said.
            ("end_of_line", "unset") => {
                found.remove("files.eol");
                continue;
            }
            ("insert_final_newline", "unset") => {
                found.remove("files.insertFinalNewline");
                continue;
            }
            _ => continue,
        };
        found.insert(name.to_owned(), setting);
    }
}

/// Whether a section's pattern names `path`, which begins at the folder of the `.editorconfig`. A pattern without a slash names files
/// at any depth.
fn matches(pattern: &str, path: &str) -> bool {
    let chars: Vec<char> = pattern.chars().collect();
    let (mut source, mut ranges) = (String::from("^"), Vec::new());
    if !pattern.contains('/') {
        source.push_str("(?:.*/)?");
    }
    translate(chars.strip_prefix(&['/']).unwrap_or(&chars), &mut source, &mut ranges);
    source.push('$');
    let Some(found) = Regex::new(&source).ok().and_then(|pattern| pattern.captures(path)) else { return false };
    // An alternative that was not taken has no number to check.
    ranges.iter().enumerate().all(|(index, (low, high))| {
        found.get(index + 1).is_none_or(|number| number.as_str().parse::<i64>().is_ok_and(|number| (*low..=*high).contains(&number)))
    })
}

/// The regular expression of a pattern. Only a range of numbers makes a group that captures, in the order of `ranges`.
fn translate(pattern: &[char], out: &mut String, ranges: &mut Vec<(i64, i64)>) {
    let literal = |c: char, out: &mut String| out.push_str(&regex::escape(c.encode_utf8(&mut [0; 4])));
    let mut at = 0;
    while at < pattern.len() {
        let rest = &pattern[at..];
        at += 1;
        match rest[0] {
            '\\' if rest.len() > 1 => {
                literal(rest[1], out);
                at += 1;
            }
            // `a/**/b` names `a/b` too.
            '/' if rest.starts_with(&['/', '*', '*', '/']) => {
                out.push_str("/(?:.*/)?");
                at += 3;
            }
            '*' if rest.get(1) == Some(&'*') => {
                out.push_str(".*");
                at += 1;
            }
            '*' => out.push_str("[^/]*"),
            '?' => out.push_str("[^/]"),
            '[' => match rest.iter().skip(2).position(|c| *c == ']').map(|end| end + 2) {
                Some(end) if !rest[..end].contains(&'/') => {
                    let negated = rest[1] == '!';
                    let set = &rest[if negated { 2 } else { 1 }..end];
                    out.push_str(if negated { "[^/" } else { "[" });
                    for (index, c) in set.iter().enumerate() {
                        if *c == '-' && index > 0 && index + 1 < set.len() {
                            out.push('-');
                        } else {
                            literal(*c, out);
                        }
                    }
                    out.push(']');
                    at += end;
                }
                _ => literal('[', out),
            },
            '{' => match alternatives(&rest[1..]) {
                Some((parts, length)) => {
                    at += length + 1;
                    match &parts[..] {
                        [one] => match range(one) {
                            Some(numbers) => {
                                out.push_str(r"([+-]?\d+)");
                                ranges.push(numbers);
                            }
                            // Braces around a single name are part of the name.
                            None => {
                                out.push_str(r"\{");
                                translate(one, out, ranges);
                                out.push_str(r"\}");
                            }
                        },
                        parts => {
                            out.push_str("(?:");
                            for (index, part) in parts.iter().enumerate() {
                                if index > 0 {
                                    out.push('|');
                                }
                                translate(part, out, ranges);
                            }
                            out.push(')');
                        }
                    }
                }
                None => literal('{', out),
            },
            c => literal(c, out),
        }
    }
}

/// The parts between an opening brace and the one that closes it, and their length. `None` when nothing closes it.
fn alternatives(after_brace: &[char]) -> Option<(Vec<&[char]>, usize)> {
    let (mut parts, mut begin, mut depth, mut at) = (Vec::new(), 0, 0, 0);
    while at < after_brace.len() {
        match after_brace[at] {
            '\\' => at += 1,
            '{' => depth += 1,
            '}' if depth == 0 => {
                parts.push(&after_brace[begin..at]);
                return Some((parts, at));
            }
            '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&after_brace[begin..at]);
                begin = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    None
}

fn range(part: &[char]) -> Option<(i64, i64)> {
    let part: String = part.iter().collect();
    let (low, high) = part.split_once("..")?;
    let (low, high) = (low.parse::<i64>().ok()?, high.parse::<i64>().ok()?);
    Some((low.min(high), low.max(high)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_names_what_the_specification_says() {
        for (pattern, named, not_named) in [
            ("*", &["a.txt", "deep/er/a.txt", ".hidden"][..], &[][..]),
            ("*.rs", &["a.rs", "deep/a.rs"], &["a.rsx", "a.rs/b"]),
            ("*.{rs,ts}", &["a.rs", "deep/a.ts"], &["a.js"]),
            ("{package.json,*.yml}", &["package.json", "ci/a.yml"], &["a.json"]),
            ("*.{cmd,[cC][mM][dD],{ba,}t}", &["a.cmd", "a.CMD", "a.bat", "a.t"], &["a.sh", "a.CMDX"]),
            ("*.[ch]", &["a.c", "a.h"], &["a.m"]),
            ("*.[!ch]", &["a.m"], &["a.c"]),
            ("v[0-9]", &["v7"], &["vx"]),
            ("lib/*.js", &["lib/a.js"], &["a.js", "lib/deep/a.js", "x/lib/a.js"]),
            ("/top.txt", &["top.txt"], &["deep/top.txt"]),
            ("lib/**.js", &["lib/a.js", "lib/deep/a.js"], &["a.js"]),
            ("a/**/b", &["a/b", "a/x/y/b"], &["ab", "a/xb"]),
            ("file{1..3}", &["file1", "file3"], &["file0", "file4", "file"]),
            ("{one}", &["{one}"], &["one"]),
            (r"a\*b", &["a*b"], &["axb"]),
            ("{open", &["{open"], &["open"]),
            ("a?c", &["abc"], &["a/c", "ac"]),
            ("A", &["A"], &["a"]),
        ] {
            for path in named {
                assert!(matches(pattern, path), "[{pattern}] names {path}");
            }
            for path in not_named {
                assert!(!matches(pattern, path), "[{pattern}] does not name {path}");
            }
        }
    }

    #[test]
    fn the_nearest_file_wins_and_root_ends_the_way_up() {
        let dir = tempfile::tempdir().unwrap();
        let write = |rel: &str, text: &str| {
            std::fs::create_dir_all(dir.path().join(rel).parent().unwrap()).unwrap();
            std::fs::write(dir.path().join(rel), text).unwrap();
        };
        let said = |rel: &str| {
            let found = settings(&dir.path().join(rel));
            (found.get("files.eol").cloned(), found.get("files.insertFinalNewline").cloned())
        };
        write(".editorconfig", "\u{feff}root = true\n[*]\nend_of_line = lf\nINSERT_FINAL_NEWLINE = True\n[*.bat]\nend_of_line = crlf ");
        write("pkg/.editorconfig", "# end_of_line = cr\n[*.md] ; words\ninsert_final_newline = false\n[*.txt]\nend_of_line = unset\n");
        assert_eq!(said("a.rs"), (Some(json!("\n")), Some(json!(true))));
        assert_eq!(said("pkg/run.bat"), (Some(json!("\r\n")), Some(json!(true))), "a package takes what the repository says");
        assert_eq!(said("pkg/a.md"), (Some(json!("\n")), Some(json!(false))));
        assert_eq!(said("pkg/a.txt"), (None, Some(json!(true))));
        write("alone/.editorconfig", "root=true\n[*.md]\nend_of_line=cr\n");
        assert_eq!(said("alone/a.md"), (Some(json!("\r")), None));
        assert_eq!(said("alone/a.rs"), (None, None), "nothing from above");
    }
}
