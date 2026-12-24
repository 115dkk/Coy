//! Web addresses and files in what a program wrote.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// An address of the web, `http` or `https` and nothing else.
    Web(String),
    /// A file as the program named it, from its folder on or absolute, and the place in it.
    File { path: String, line: Option<usize>, column: Option<usize> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// The bytes of the text that it covers.
    pub range: Range<usize>,
    pub target: Target,
}

/// The links in a line, from its start on; none overlaps another.
pub fn find(line: &str) -> Vec<Link> {
    static LINKS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r#"(?P<web>(?i:https?)://[^\s<>"\x00-\x1f]+)|"#,
            r#"(?:"(?P<double>(?:[a-zA-Z]:)?[\w ./\\@+~-]+)"|'(?P<single>(?:[a-zA-Z]:)?[\w ./\\@+~-]+)'|"#,
            r"(?P<bare>(?:[a-zA-Z]:[/\\])?[\w./\\@+~-]+))",
            r"(?::([0-9]+)(?::([0-9]+))?|\(([0-9]+)(?:, *([0-9]+))?\)|, +line +([0-9]+))?"
        ))
        .expect("the pattern above is one")
    });
    let mut result = Vec::new();
    for captures in LINKS.captures_iter(line) {
        let whole = captures.get_match();
        let start = whole.start();
        if let Some(web) = captures.name("web") {
            let address = trim_url(web.as_str());
            if let Some(target) = target(address) {
                result.push(Link { range: start..start + address.len(), target });
            }
            continue;
        }
        let bare = captures.name("bare");
        let name = bare.or_else(|| captures.name("double")).or_else(|| captures.name("single")).expect("a match without an address has one of the names");
        let path = name.as_str().trim_end_matches('.');
        let mut end = whole.end();
        let number = captures.get(5).or_else(|| captures.get(7)).or_else(|| captures.get(9));
        let column = captures.get(6).or_else(|| captures.get(8));
        if captures.get(9).is_some() && bare.is_some() {
            continue;
        }
        if number.is_none() && bare.is_some() {
            end = start + path.len();
        }
        if !file_name(path, number.is_some()) {
            continue;
        }
        let parse = |m: regex::Match<'_>| m.as_str().parse::<usize>().unwrap_or(0);
        let line = number.map(parse);
        let column = column.map(parse);
        if line == Some(0) || column == Some(0) {
            continue;
        }
        let target = Target::File { path: path.to_owned(), line, column };
        result.push(Link { range: start..end, target });
    }
    result
}

/// Where a link leads that a program gave a text itself (OSC 8); `None` where it leads to no web page and no file of this computer.
pub fn target(address: &str) -> Option<Target> {
    if address.chars().any(char::is_control) {
        return None;
    }
    let (scheme, rest) = address.split_once("://")?;
    if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
        let host = rest.split(['/', '?', '#']).next()?;
        return (!host.is_empty() && !rest.contains(char::is_whitespace)).then(|| Target::Web(address.to_owned()));
    }
    if !scheme.eq_ignore_ascii_case("file") {
        return None;
    }
    let (host, path) = rest.split_once('/')?;
    if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") && !own_name().is_some_and(|own| host.eq_ignore_ascii_case(own)) {
        return None;
    }
    let (path, line) = if let Some((path, fragment)) = path.split_once('#') {
        let value = fragment.strip_prefix('L').unwrap_or(fragment).parse::<usize>().ok()?;
        if value == 0 {
            return None;
        }
        (path, Some(value))
    } else {
        (path, None)
    };
    let mut bytes = path.bytes();
    let mut decoded = Vec::with_capacity(path.len());
    while let Some(b) = bytes.next() {
        let byte = if b == b'%' {
            let hi = (bytes.next()? as char).to_digit(16)?;
            let lo = (bytes.next()? as char).to_digit(16)?;
            (16 * hi + lo) as u8
        } else {
            b
        };
        decoded.push(byte);
    }
    let mut path = String::from_utf8(decoded).ok()?;
    if path.is_empty() || path.starts_with(['/', '\\']) || path.contains(char::is_control) {
        return None;
    }
    if !drive(&path) {
        path.insert(0, '/');
    }
    Some(Target::File { path, line, column: None })
}

/// What this computer is called, where the system says so without being asked through a library. Programs write it into links to files.
fn own_name() -> Option<&'static str> {
    static NAME: LazyLock<Option<String>> = LazyLock::new(|| {
        let name = if cfg!(windows) { std::env::var("COMPUTERNAME").ok() } else { std::fs::read_to_string("/proc/sys/kernel/hostname").ok() };
        name.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty())
    });
    NAME.as_deref()
}

fn drive(path: &str) -> bool {
    matches!(path.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', b'/' | b'\\', ..])
}

fn file_name(path: &str, numbered: bool) -> bool {
    if path.starts_with("//") || path.starts_with(r"\\") {
        return false;
    }
    let absolute = path.starts_with('/') || drive(path);
    let explicit = path.starts_with("./") || path.starts_with("../");
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    if name.is_empty() || !name.contains(char::is_alphanumeric) {
        return false;
    }
    let suffix = name.rsplit_once('.').is_some_and(|(_, ext)| !ext.is_empty());
    if absolute {
        return numbered || suffix;
    }
    explicit
        || numbered
            && (path.contains(['/', '\\'])
                || suffix && name.contains(char::is_alphabetic) && !name.trim_start_matches('v').split('.').all(|part| part.parse::<usize>().is_ok()))
}

fn trim_url(mut url: &str) -> &str {
    let mut balance = [0i32; 3];
    let mut quoted = false;
    for c in url.chars() {
        match c {
            '\'' => quoted = !quoted,
            '(' => balance[0] += 1,
            ')' => balance[0] -= 1,
            '[' => balance[1] += 1,
            ']' => balance[1] -= 1,
            '{' => balance[2] += 1,
            '}' => balance[2] -= 1,
            _ => (),
        }
    }
    while let Some(c) = url.chars().next_back() {
        match c {
            '.' | ',' | ';' | ':' | '!' | '?' | '`' | '’' | '”' => (),
            '\'' if quoted => quoted = false,
            ')' if balance[0] < 0 => balance[0] += 1,
            ']' if balance[1] < 0 => balance[1] += 1,
            '}' if balance[2] < 0 => balance[2] += 1,
            _ => break,
        }
        url = &url[..url.len() - c.len_utf8()];
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, line: Option<usize>, column: Option<usize>) -> Target {
        Target::File { path: path.to_owned(), line, column }
    }

    #[test]
    fn web_addresses_keep_balanced_brackets_and_come_before_paths_in_them() {
        let line = "(see https://a.b/c_(d)), http://한.글/가.rs:12!? 'https://a.b'";
        let links = find(line);
        assert_eq!(links.iter().map(|l| &line[l.range.clone()]).collect::<Vec<_>>(), ["https://a.b/c_(d)", "http://한.글/가.rs:12", "https://a.b"]);
    }

    #[test]
    fn diagnostic_locations_belong_to_the_file() {
        for (text, expected) in [
            ("/w/a.rs:12:3", file("/w/a.rs", Some(12), Some(3))),
            (r"C:\w\a.rs:4", file(r"C:\w\a.rs", Some(4), None)),
            ("C:/w/a.rs", file("C:/w/a.rs", None, None)),
            ("src/main.rs:12:5", file("src/main.rs", Some(12), Some(5))),
            ("./a/b.py", file("./a/b.py", None, None)),
            ("a.rs:7", file("a.rs", Some(7), None)),
            ("a.rs(12,5)", file("a.rs", Some(12), Some(5))),
            ("'/w/a b.rs'", file("/w/a b.rs", None, None)),
            ("\"/w/여행 일정/a.py\", line 12", file("/w/여행 일정/a.py", Some(12), None)),
        ] {
            assert_eq!(find(text), [Link { range: 0..text.len(), target: expected }], "{text}");
        }
        let diagnostic = r#"File "/w/여행 일정/a.py", line 12, in main"#;
        let links = find(diagnostic);
        assert_eq!(links.len(), 1);
        assert_eq!(&diagnostic[links[0].range.clone()], r#""/w/여행 일정/a.py", line 12"#);
        assert!(find(r"\\server\share\bad.rs git@host:22 host:443 12:30:05 //host:443 std::io v1.2.3 1.2.3:12 a.rs:0 /w/bin foo.rs src/main.rs").is_empty());
    }

    #[test]
    fn only_local_file_links_and_the_web_can_be_opened() {
        assert_eq!(target("file:///a%20b#L12"), Some(file("/a b", Some(12), None)));
        assert_eq!(target("file://localhost/w/a.rs#9"), Some(file("/w/a.rs", Some(9), None)));
        // As `ls --hyperlink` writes it.
        if let Some(host) = own_name() {
            assert_eq!(target(&format!("file://{host}/w/a.rs")), Some(file("/w/a.rs", None, None)));
        }
        for address in ["file://other/a", "file:////host/a", "file:///%00", "javascript:test", "ssh://a", "http://"] {
            assert_eq!(target(address), None);
        }
    }
}
