//! The files and the pages that an answer names. A link to a file or to a page of this computer opens in the work pane, and so does a piece of
//! code that is the way to one (`src/main.rs:12`, `localhost:3000`). Every other link goes to the system.

use std::borrow::Cow;

use gpui_kit::{App, ClickEvent, Window};

use super::document::{DocumentKey, Open, Spot};
use super::folder::FilePath;
use super::{file, page};

/// Goes where a link of an answer leads. With Ctrl a page opens in the person's browser.
pub fn follow(url: &str, event: &ClickEvent, window: &mut Window, cx: &mut App) {
    match (target(url), super::here(cx)) {
        (Some((path, at)), Some(folder)) => {
            let key = DocumentKey::file(FilePath::new(&folder, &path));
            let how = if event.click_count() > 1 { Open::keep(key) } else { Open::glance(key) };
            super::open(&folder, how.at(at), window, cx);
        }
        _ => page::follow(url, event.modifiers().control, window, cx),
    }
}

/// The file that a link names and the place in it; `None` for a link that leads out of here.
fn target(url: &str) -> Option<(String, Option<Spot>)> {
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
fn unescaped(path: &str) -> String {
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
    let speaks_for_itself = !name.starts_with('.') && (file::has_pages(name) || file::is_picture(name));
    // A name of Korean words has spaces. One of English words could be a command just as well.
    let spaced = speaks_for_itself && !path.is_ascii() && !path.contains(" -");
    let ending = name.rsplit_once('.').is_some_and(|(_, ending)| (1..=8).contains(&ending.len()) && ending.chars().all(|c| c.is_ascii_alphanumeric()));
    let in_name = |c: char| c.is_alphanumeric() || matches!(c, '/' | '\\' | '.' | '-' | '_' | '@' | '+' | ':') || spaced && matches!(c, ' ' | '(' | ')' | ',');
    let plain = path.chars().all(in_name);
    let numbers = path.chars().all(|c| c.is_ascii_digit() || matches!(c, '/' | '.'));
    ending && plain && !numbers && !path.contains("//") && (at.is_some() || path.len() > name.len() || speaks_for_itself) && target(code).is_some()
}

/// Makes links of the paths that stand in code, and of the addresses of this computer if Coy shows their `pages`. Blocks of code stay as they are, and so does code that is in a link already.
pub fn linked(markdown: &str, pages: bool) -> Cow<'_, str> {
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
                found |= link_line(line, pages, &mut out);
                continue;
            }
            _ => {}
        }
        out.push_str(line);
    }
    if found { Cow::Owned(out) } else { Cow::Borrowed(markdown) }
}

fn link_line(line: &str, pages: bool, out: &mut String) -> bool {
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
        let leads_to = |code: &str| if names_file(code) { Some(code.to_owned()) } else { page::in_code(code).filter(|_| pages).map(String::from) };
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
        assert_eq!(linked("See `src/main.rs:12`.", true), "See [`src/main.rs:12`](<src/main.rs:12>).");
        assert_eq!(linked("`설정/읽기.rs` 끝", true), "[`설정/읽기.rs`](<설정/읽기.rs>) 끝");
        assert_eq!(linked("`settings.rs:3`과 `a/b.toml`", true), "[`settings.rs:3`](<settings.rs:3>)과 [`a/b.toml`](<a/b.toml>)");
        assert_eq!(linked("`localhost:3000`에서 봅니다.", true), "[`localhost:3000`](<http://localhost:3000/>)에서 봅니다.");
        assert_eq!(linked("Open `http://127.0.0.1:5173/a`", true), "Open [`http://127.0.0.1:5173/a`](<http://127.0.0.1:5173/a>)");
        assert_eq!(linked("`report.docx`로 만들었습니다.", true), "[`report.docx`](<report.docx>)로 만들었습니다.");
        assert_eq!(linked("`민원 현황 (최종).pptx`", true), "[`민원 현황 (최종).pptx`](<민원 현황 (최종).pptx>)");
        assert_eq!(linked("`chart.png`", true), "[`chart.png`](<chart.png>)");
        assert!(matches!(linked("`localhost:3000`", false), Cow::Borrowed(_)), "without an engine it is code as before");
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
            assert!(matches!(linked(text, true), Cow::Borrowed(_)), "{text}");
        }
    }
}
