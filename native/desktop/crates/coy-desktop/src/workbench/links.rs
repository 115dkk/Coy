//! The files and the pages that an answer names. A link to a file or to a page of this computer opens in the work pane, and so does a piece of
//! code that is the way to one (`src/main.rs:12`, `localhost:3000`). Every other link goes to the system.

use std::borrow::Cow;

use coy_presentation::file_links;
use gpui_kit::{App, ClickEvent, Window};

use super::document::{DocumentKey, Open, Spot};
use super::folder::FilePath;
use super::page;

/// Goes where a link of an answer leads. With Ctrl a page opens in the person's browser.
pub fn follow(url: &str, event: &ClickEvent, window: &mut Window, cx: &mut App) {
    match (file_links::target(url), super::here(cx)) {
        (Some((path, at)), Some(folder)) => {
            let at = at.map(|at| Spot { file: None, line: at.line, column: at.column });
            let key = DocumentKey::file(FilePath::new(&folder, &path));
            let how = if event.click_count() > 1 { Open::keep(key) } else { Open::glance(key) };
            super::open(&folder, how.at(at), window, cx);
        }
        _ => page::follow(url, event.modifiers().control, window, cx),
    }
}

pub fn linked(markdown: &str, pages: bool) -> Cow<'_, str> {
    file_links::linked(markdown, |code| page::in_code(code).filter(|_| pages).map(String::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_link_only_with_an_engine() {
        assert_eq!(linked("`localhost:3000`에서 봅니다.", true), "[`localhost:3000`](<http://localhost:3000/>)에서 봅니다.");
        assert_eq!(linked("Open `http://127.0.0.1:5173/a`", true), "Open [`http://127.0.0.1:5173/a`](<http://127.0.0.1:5173/a>)");
        assert!(matches!(linked("`localhost:3000`", false), Cow::Borrowed(_)), "without an engine it is code as before");
    }
}
