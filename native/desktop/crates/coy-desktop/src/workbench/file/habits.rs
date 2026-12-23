//! How a file wants to be edited: with tabs or spaces, how many, and whether a long line goes on in the next one. The project says it in
//! its settings (`projectFs/readEditorSettings`), and what the file itself does counts more, unless the project forbids to look. A file with
//! lines keeps the ends that they have (`text.rs`); the settings decide for one that has none yet.

use gpui_kit::component::input::TabSize;
use serde_json::Value;

use super::text::Ends;

/// How many lines say enough.
const LOOKED_AT: usize = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Habits {
    pub hard_tabs: bool,
    pub width: usize,
    pub wraps: bool,
    /// How the lines of a new file end.
    pub ends: Ends,
    /// The last line gets an end when the file is saved.
    pub ends_last_line: bool,
}

impl Habits {
    /// By the project's settings, if the core has them, and by the text.
    pub fn of(settings: Option<&Value>, text: &str) -> Habits {
        let known = |key: &str| settings.map(|settings| &settings[key]).filter(|value| !value.is_null());
        let width = known("tabSize").and_then(Value::as_u64).map_or(4, |width| width.clamp(1, 16) as usize);
        let spaces = known("insertSpaces").and_then(Value::as_bool).unwrap_or(true);
        let wraps = known("wordWrap").and_then(Value::as_str).is_some_and(|wrap| wrap != "off");
        let looks = known("detectIndentation").and_then(Value::as_bool).unwrap_or(true);
        let ends = match known("eol").and_then(Value::as_str) {
            Some("\r\n") => Ends::CrLf,
            // A carriage return alone is what no program has written for twenty years, and the editor does not take it for the end of a line.
            Some("\n" | "\r") => Ends::Lf,
            _ if cfg!(windows) => Ends::CrLf,
            _ => Ends::Lf,
        };
        let ends_last_line = known("insertFinalNewline").and_then(Value::as_bool).unwrap_or(false);
        let (hard_tabs, width) = match indentation(text).filter(|_| looks) {
            Some(Indentation::Tabs) => (true, width),
            Some(Indentation::Spaces(width)) => (false, width),
            None => (!spaces, width),
        };
        Habits { hard_tabs, width, wraps, ends, ends_last_line }
    }

    pub fn tab(self) -> TabSize {
        TabSize { tab_size: self.width, hard_tabs: self.hard_tabs }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Indentation {
    Tabs,
    Spaces(usize),
}

/// What most of the indented lines do; `None` when hardly one is.
fn indentation(text: &str) -> Option<Indentation> {
    let (mut tabs, mut spaces, mut steps, mut before) = (0, 0, [0usize; 9], 0);
    for line in text.lines().take(LOOKED_AT) {
        let blank = line.len() - line.trim_start_matches([' ', '\t']).len();
        // An empty line says nothing, and a star is that of a comment, which stands one further in.
        if blank == line.len() || line[blank..].starts_with('*') {
            continue;
        }
        if line.starts_with('\t') {
            tabs += 1;
            continue;
        }
        spaces += usize::from(blank > 0);
        if let Some(step) = steps.get_mut(blank.abs_diff(before)) {
            *step += 1;
        }
        before = blank;
    }
    if tabs > spaces {
        return Some(Indentation::Tabs);
    }
    // The narrowest of the steps that are taken most.
    let most = (2..=8).rev().max_by_key(|width| steps[*width]).filter(|width| steps[*width] > 0)?;
    (spaces > 0).then_some(Indentation::Spaces(most))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn habits(settings: Value, text: &str) -> (bool, usize) {
        let habits = Habits::of(Some(&settings), text);
        (habits.hard_tabs, habits.width)
    }

    #[test]
    fn the_text_says_how_it_is_indented() {
        let settings = || json!({ "tabSize": 2, "insertSpaces": false, "detectIndentation": true });
        assert_eq!(habits(settings(), "fn a() {\n    if b {\n        c\n    }\n}\n"), (false, 4));
        assert_eq!(habits(settings(), "a:\n  b:\n    c\n  d:\n    e\n"), (false, 2));
        assert_eq!(habits(json!({ "tabSize": 8 }), "a:\n\tb\n\tc\n"), (true, 8));
        assert_eq!(habits(settings(), "/**\n * a\n * b\n */\nint a;\n"), (true, 2), "a comment is no indentation");
    }

    #[test]
    fn where_it_says_nothing_the_project_does() {
        assert_eq!(habits(json!({ "tabSize": 2, "insertSpaces": false }), "a\nb\n"), (true, 2));
        assert_eq!(habits(json!({ "tabSize": 3, "detectIndentation": false }), "a\n\tb\n"), (false, 3));
        assert_eq!(habits(json!({ "tabSize": 99 }), ""), (false, 16));
        let own = if cfg!(windows) { Ends::CrLf } else { Ends::Lf };
        assert_eq!(Habits::of(None, ""), Habits { hard_tabs: false, width: 4, wraps: false, ends: own, ends_last_line: false });
        let ends = |eol: &str| Habits::of(Some(&json!({ "eol": eol, "insertFinalNewline": true })), "").ends;
        assert_eq!([ends("\n"), ends("\r\n"), ends("auto")], [Ends::Lf, Ends::CrLf, own]);
        assert!(Habits::of(Some(&json!({ "insertFinalNewline": true })), "").ends_last_line);
        assert!(Habits::of(Some(&json!({ "wordWrap": "bounded" })), "").wraps && !Habits::of(Some(&json!({ "wordWrap": "off" })), "").wraps);
    }
}
