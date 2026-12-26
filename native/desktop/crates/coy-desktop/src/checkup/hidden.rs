//! What a text for somebody else must not have in it: who the person is, where their folders lie, and keys. Whoever helps does not need them,
//! and the text may end up in a public place.

use std::sync::LazyLock;

use mixdog_js::JsRegex;
use mixdog_view_model::errors::error_presentation::safe_error_details;

/// What stands where something was left out.
const GONE: &str = "…";

static MAIL: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r#"[^\s@<>()"',:;]+@[^\s@<>()"',:;]+\.[A-Za-z]{2,}"#, ""));
/// The folder of somebody's account, on each system.
static HOMES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new_static(r#"((?:^|[^\w])(?:[A-Za-z]:)?[/\\](?:home|Users)[/\\])[^/\\\s"')]+"#, "i"));

pub struct Hidden {
    home: Option<String>,
    /// Coy's own folder, whose parts are the same for everybody.
    coy: Option<String>,
}

fn is_separator(letter: char) -> bool {
    matches!(letter, '/' | '\\')
}

/// What is left of `path` below `folder`.
fn below<'a>(path: &'a str, folder: &Option<String>) -> Option<&'a str> {
    let folder = folder.as_deref().map(|folder| folder.trim_end_matches(is_separator)).filter(|folder| !folder.is_empty())?;
    let start = path.get(..folder.len())?;
    let rest = &path[folder.len()..];
    (start.eq_ignore_ascii_case(folder) && (rest.is_empty() || rest.starts_with(is_separator))).then_some(rest)
}

impl Hidden {
    pub fn of(home: Option<String>, coy: Option<String>) -> Hidden {
        Hidden { home, coy }
    }

    /// Of a path the part that is the same for everybody: below Coy's own folder all of it, elsewhere the file, and a folder before it whose
    /// name begins with a dot.
    fn path(&self, path: &str) -> String {
        if let Some(rest) = below(path, &self.coy) {
            let folder = self.coy.as_deref().unwrap_or_default().trim_end_matches(is_separator);
            let shown = below(folder, &self.home)
                .map_or_else(|| format!("{GONE}/{}", folder.rsplit(is_separator).next().unwrap_or_default()), |rest| format!("~{rest}"));
            return format!("{shown}{rest}");
        }
        let mut parts = path.trim_end_matches(is_separator).rsplit(is_separator);
        let file = parts.next().unwrap_or_default();
        match parts.next().filter(|folder| folder.starts_with('.') && folder.len() > 2) {
            Some(folder) => format!("{GONE}/{folder}/{file}"),
            None if path.contains(is_separator) => format!("{GONE}/{file}"),
            None => path.to_owned(),
        }
    }

    /// A value of the core's, by its name.
    pub fn value(&self, name: &str, value: &str) -> String {
        match name {
            "account" => GONE.to_owned(),
            "path" | "aside" | "folder" => self.path(value),
            _ => value.to_owned(),
        }
    }

    /// Any text: addresses of mail, keys, and paths that stand in the middle of a sentence.
    pub fn text(&self, text: &str) -> String {
        let mut text = safe_error_details(text);
        if let Some(home) = self.home.as_deref().map(|home| home.trim_end_matches(is_separator)).filter(|home| home.len() > 1) {
            let mut parts = text.split(home);
            let first = parts.next().unwrap_or_default().to_owned();
            // The name of another account may begin alike.
            let goes_on = |rest: &str| rest.starts_with(|letter: char| letter.is_alphanumeric() || matches!(letter, '-' | '_'));
            text = parts.fold(first, |text, rest| text + if goes_on(rest) { home } else { "~" } + rest);
        }
        let text = HOMES.replace_all_with(&text, |found| format!("{}{GONE}", found.get(1).unwrap_or_default()));
        MAIL.replace_all_with(&text, |_| GONE.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_keeps_what_is_the_same_for_everybody() {
        let hidden = Hidden::of(Some("/home/kim".into()), Some("/home/kim/.coy".into()));
        assert_eq!(hidden.value("path", "/home/kim/.coy/data/mixdog-config.json"), "~/.coy/data/mixdog-config.json");
        assert_eq!(hidden.value("path", "/home/kim/secret plan/.claude/settings.json"), "…/.claude/settings.json");
        assert_eq!(hidden.value("folder", "/srv/kim/hooks"), "…/hooks");
        assert_eq!(hidden.value("path", "/home/kimberly/.coy"), "…/.coy", "another account whose name begins alike");
        assert_eq!((hidden.value("account", "work").as_str(), hidden.value("names", "a, b").as_str()), ("…", "a, b"));
        let elsewhere = Hidden::of(Some("/home/kim".into()), Some("/big/kim/coy".into()));
        assert_eq!(elsewhere.value("path", "/big/kim/coy/data/x.json"), "…/coy/data/x.json");
        let windows = Hidden::of(Some("C:\\Users\\Kim Min".into()), Some("C:\\Users\\Kim Min\\.coy".into()));
        assert_eq!(windows.value("path", "c:\\users\\kim min\\.coy\\data"), "~\\.coy\\data");
    }

    #[test]
    fn a_sentence_loses_names_and_keys() {
        let hidden = Hidden::of(Some("/home/kim".into()), None);
        assert_eq!(hidden.text("cannot read /home/kim/plan.txt, nor /home/kim-old/x"), "cannot read ~/plan.txt, nor /home/…/x");
        assert_eq!(hidden.text("D:\\Users\\lee\\x (kim.min@mail.company.com)"), "D:\\Users\\…\\x (…)");
        // Put together here, so that no search for keys finds one in this file.
        let secret = "abcdefghijklmnopqrstuvwxyz0123456789";
        for key in [["sk-ant", "api03", secret].join("-"), ["sk", "proj", secret].join("-"), ["Bearer", secret].join(" ")] {
            let said = hidden.text(&format!("refused: {key} (401)"));
            assert!(said.starts_with("refused: ") && !said.contains(&secret[..10]), "{said}");
        }
        assert_eq!(hidden.text("13/17 active, home/office"), "13/17 active, home/office", "what is no path stays");
    }
}
