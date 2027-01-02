//! Files named in answers. A computer's paths need not be paths on the device reading the answer.

use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureFormat {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
    Ico,
    Svg,
}

/// What the core makes pages of (`preview_format`), and PDF.
const ENDINGS: [&str; 17] = ["pdf", "docx", "doc", "docm", "dotx", "rtf", "odt", "xlsx", "xls", "xlsm", "ods", "pptx", "ppt", "pptm", "odp", "hwp", "hwpx"];

fn ending(name: &str) -> Option<String> {
    Some(name.rsplit_once('.')?.1.to_lowercase())
}

pub fn has_pages(name: &str) -> bool {
    ending(name).is_some_and(|ending| ENDINGS.contains(&ending.as_str()))
}

/// What the core gives as a picture (`previewRange`) and the desktop draws.
const PICTURES: &[(&str, PictureFormat)] = &[
    ("png", PictureFormat::Png),
    ("jpg", PictureFormat::Jpeg),
    ("jpeg", PictureFormat::Jpeg),
    ("gif", PictureFormat::Gif),
    ("webp", PictureFormat::Webp),
    ("bmp", PictureFormat::Bmp),
    ("ico", PictureFormat::Ico),
    ("svg", PictureFormat::Svg),
];

pub fn picture_ending(ending: &str) -> Option<PictureFormat> {
    PICTURES.iter().find(|(known, _)| *known == ending).map(|(_, format)| *format)
}

pub fn picture_format(name: &str) -> Option<PictureFormat> {
    picture_ending(&ending(name)?)
}

pub fn is_picture(name: &str) -> bool {
    picture_format(name).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub line: usize,
    pub column: usize,
}

impl Spot {
    fn line(line: usize) -> Self {
        Self { line: line.max(1), column: 1 }
    }
}

/// The file that a link names and the place in it; `None` for a link that leads out of here.
pub fn target(url: &str) -> Option<(String, Option<Spot>)> {
    let path = url.strip_prefix("file://").unwrap_or(url);
    let drive = path.as_bytes().get(1) == Some(&b':');
    let scheme = path.split_once(':').is_some_and(|(scheme, rest)| !drive && !rest.starts_with(|c: char| c.is_ascii_digit()) && is_scheme(scheme));
    if path.is_empty() || path.starts_with(['#', '?']) || path.starts_with("//") || scheme {
        return None;
    }
    // `a.rs#L12` as on the web, `a.rs:12:3` as compilers write it.
    let (path, at) = match path.rsplit_once('#') {
        Some((path, place)) => (path, place.strip_prefix('L').and_then(|place| place.split(['-', 'C']).next()?.parse().ok()).map(Spot::line)),
        None => placed(path),
    };
    Some((unescaped(path), at)).filter(|(path, _)| !path.is_empty())
}

fn is_scheme(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && !text.contains('.')
}

/// Takes the line and the column off a path.
fn placed(path: &str) -> (&str, Option<Spot>) {
    let number = |path: &'_ str| path.rsplit_once(':').and_then(|(rest, number)| Some((rest.len(), number.parse::<usize>().ok()?)));
    let Some((end, last)) = number(path) else { return (path, None) };
    match number(&path[..end]) {
        Some((end, line)) => (&path[..end], Some(Spot { column: last.max(1), ..Spot::line(line) })),
        None => (&path[..end], Some(Spot::line(last))),
    }
}

/// A link has a space as `%20`.
pub fn unescaped(path: &str) -> String {
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let [first, after @ ..] = rest {
        let code = (*first == b'%').then(|| after.get(..2)).flatten().and_then(|code| u8::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok());
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8(bytes).unwrap_or_else(|_| path.to_owned())
}

/// Whether a piece of code is the path of a file beyond doubt: it has a folder or a line, and a name with an ending. A document or a picture needs
/// its name alone, for nothing else in code is called `report.docx`.
fn names_file(code: &str) -> bool {
    let (path, at) = placed(code);
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let speaks_for_itself = !name.starts_with('.') && (has_pages(name) || is_picture(name));
    // A name of Korean words has spaces. One of English words could be a command just as well.
    let spaced = speaks_for_itself && !path.is_ascii() && !path.contains(" -");
    let ending = name.rsplit_once('.').is_some_and(|(_, ending)| (1..=8).contains(&ending.len()) && ending.chars().all(|c| c.is_ascii_alphanumeric()));
    let in_name = |c: char| c.is_alphanumeric() || matches!(c, '/' | '\\' | '.' | '-' | '_' | '@' | '+' | ':') || spaced && matches!(c, ' ' | '(' | ')' | ',');
    let plain = path.chars().all(in_name);
    let numbers = path.chars().all(|c| c.is_ascii_digit() || matches!(c, '/' | '.'));
    ending && plain && !numbers && !path.contains("//") && (at.is_some() || path.len() > name.len() || speaks_for_itself) && target(code).is_some()
}

/// Makes links of paths and addresses in inline code. Leaves blocks of code and existing links alone.
pub fn linked(markdown: &str, page: impl Fn(&str) -> Option<String>) -> Cow<'_, str> {
    if !markdown.contains('`') {
        return Cow::Borrowed(markdown);
    }
    let mut out = String::new();
    let mut fence: Option<&str> = None;
    let mut found = false;
    for line in markdown.split_inclusive('\n') {
        let start = line.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|mark| start.starts_with(mark));
        match (fence, mark) {
            (None, Some(mark)) => fence = Some(mark),
            (Some(open), Some(mark)) if open == mark => fence = None,
            (None, None) if !line.starts_with("    ") && !line.starts_with('\t') => {
                found |= link_line(line, &page, &mut out);
                continue;
            }
            _ => {}
        }
        out.push_str(line);
    }
    if found { Cow::Owned(out) } else { Cow::Borrowed(markdown) }
}

fn link_line(line: &str, page: &impl Fn(&str) -> Option<String>, out: &mut String) -> bool {
    let (mut rest, mut found) = (line, false);
    while let Some(at) = rest.find('`') {
        let ticks = rest[at..].bytes().take_while(|byte| *byte == b'`').count();
        let begins = at + ticks;
        // Code ends with as many as it began with.
        let end = (begins..rest.len())
            .find(|&end| rest.is_char_boundary(end) && !rest[..end].ends_with('`') && rest[end..].bytes().take_while(|byte| *byte == b'`').count() == ticks);
        let Some(end) = end else { break };
        let (code, after) = (&rest[begins..end], &rest[end + ticks..]);
        let in_link = rest[..at].ends_with('[') || after.starts_with("](");
        out.push_str(&rest[..at]);
        let leads_to = |code: &str| if names_file(code) { Some(code.to_owned()) } else { page(code) };
        match (ticks == 1 && !in_link).then_some(code).and_then(leads_to) {
            Some(to) => {
                out.push_str(&format!("[`{code}`](<{to}>)"));
                found = true;
            }
            None => out.push_str(&rest[at..end + ticks]),
        }
        rest = after;
    }
    out.push_str(rest);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_to_a_file_has_its_place() {
        let at = |url: &str| target(url).map(|(path, at)| (path, at.map(|at| (at.line, at.column))));
        assert_eq!(at("src/main.rs"), Some(("src/main.rs".into(), None)));
        assert_eq!(at("src/main.rs:12"), Some(("src/main.rs".into(), Some((12, 1)))));
        assert_eq!(at("src/main.rs:12:3"), Some(("src/main.rs".into(), Some((12, 3)))));
        assert_eq!(at("src/main.rs#L12-L20"), Some(("src/main.rs".into(), Some((12, 1)))));
        assert_eq!(at("README.md#setup"), Some(("README.md".into(), None)));
        assert_eq!(at("file:///w/%EC%84%A4%EA%B3%84%20%EB%AC%B8%EC%84%9C.md"), Some(("/w/설계 문서.md".into(), None)));
        assert_eq!(at(r"C:\w\a.rs:4"), Some((r"C:\w\a.rs".into(), Some((4, 1)))));
        assert_eq!(at("Makefile:7"), Some(("Makefile".into(), Some((7, 1)))));
        for out in ["https://coy.dev/a.rs", "mailto:a@b.c", "#top", "//host/x", "vscode:extension/x", ""] {
            assert_eq!(at(out), None, "{out}");
        }
    }

    #[test]
    fn only_a_path_in_code_becomes_a_link() {
        assert_eq!(linked("See `src/main.rs:12`.", |_| None), "See [`src/main.rs:12`](<src/main.rs:12>).");
        assert_eq!(linked("`설정/읽기.rs` 끝", |_| None), "[`설정/읽기.rs`](<설정/읽기.rs>) 끝");
        assert_eq!(linked("`settings.rs:3`과 `a/b.toml`", |_| None), "[`settings.rs:3`](<settings.rs:3>)과 [`a/b.toml`](<a/b.toml>)");
        assert_eq!(linked("`report.docx`로 만들었습니다.", |_| None), "[`report.docx`](<report.docx>)로 만들었습니다.");
        assert_eq!(linked("`민원 현황 (최종).pptx`", |_| None), "[`민원 현황 (최종).pptx`](<민원 현황 (최종).pptx>)");
        assert_eq!(linked("`chart.png`", |_| None), "[`chart.png`](<chart.png>)");
        let as_they_are = [
            "`settings.rs`",
            "`open report.docx`",
            "`pandoc 초안.md -o 보고서.docx`",
            "`*.docx`",
            "`.docx`",
            "`and/or`",
            "`Config::default()`",
            "`1.2/3.4`",
            "`https://coy.dev/a.html`",
            "`3000`",
            "[`localhost:3000`](https://x.y)",
            "`cargo run a/b.rs`",
            "``src/main.rs:12``",
            "[`src/main.rs`](https://x.y)",
            "`src/main.rs:1",
            "```rust\n// `src/main.rs:12`\n```\n",
            "    `src/main.rs:12`\n",
        ];
        for text in as_they_are {
            assert!(matches!(linked(text, |_| None), Cow::Borrowed(_)), "{text}");
        }
    }
}
