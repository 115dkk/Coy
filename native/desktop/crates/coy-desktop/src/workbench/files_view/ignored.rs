//! What Git ignores, by the lines of the `.gitignore` files. The core lists a folder without saying it, so the tree reads those files as
//! any other and goes by them. The person's own list for all repositories is not looked at, nor whether Git follows a file that a line would leave out.

/// The lines of one file, which hold for what lies in its folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    base: Base,
    lines: Vec<Line>,
}

/// Where the file lies, seen from the folder of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Base {
    /// In this folder of the tree; empty for the top.
    Below(String),
    /// Above it, and this is the way from there to the top of the tree.
    Above(String),
}

impl Default for Base {
    fn default() -> Base {
        Base::Below(String::new())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    pattern: String,
    /// It takes back what a line before it left out.
    again: bool,
    only_folders: bool,
    /// It is compared with the whole way from its folder on, not with the name alone.
    whole: bool,
}

impl Rules {
    /// Those of the file in `folder` of the tree.
    pub fn of(text: &str, folder: &str) -> Rules {
        Rules { base: Base::Below(folder.to_owned()), lines: text.lines().filter_map(line).collect() }
    }

    /// Those of a file in a folder from where `way` leads to the top of the tree.
    pub fn above(text: &str, way: &str) -> Rules {
        Rules { base: Base::Above(way.to_owned()), lines: text.lines().filter_map(line).collect() }
    }

    /// What the last line that is about it says; `None` when none is.
    fn say(&self, path: &str, is_folder: bool) -> Option<bool> {
        let joined;
        let path = match &self.base {
            Base::Below(base) if base.is_empty() => path,
            Base::Below(base) => path.strip_prefix(base.as_str())?.strip_prefix('/')?,
            Base::Above(way) => {
                joined = format!("{way}/{path}");
                &joined
            }
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        let about = |line: &&Line| (is_folder || !line.only_folders) && matches(&line.pattern, if line.whole { path } else { name });
        self.lines.iter().rev().find(about).map(|line| !line.again)
    }
}

/// Whether Git ignores a file or a folder, by the files with rules from the one that is farthest up to the nearest. What lies in an ignored
/// folder is ignored, too, and no line takes it back.
pub fn is_ignored(rules: &[impl AsRef<Rules>], path: &str, is_folder: bool) -> bool {
    rules.iter().rev().find_map(|rules| rules.as_ref().say(path, is_folder)).unwrap_or(false)
}

impl AsRef<Rules> for Rules {
    fn as_ref(&self) -> &Rules {
        self
    }
}

fn line(line: &str) -> Option<Line> {
    let line = line.strip_prefix('\u{feff}').unwrap_or(line);
    // A blank at the end counts only with a stroke before it.
    let trimmed = line.trim_end_matches(' ');
    let line = if trimmed.ends_with('\\') && trimmed.len() < line.len() { &line[..=trimmed.len()] } else { trimmed };
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let (again, line) = line.strip_prefix('!').map_or((false, line), |line| (true, line));
    let (only_folders, line) = line.strip_suffix('/').map_or((false, line), |line| (true, line));
    let whole = line.contains('/');
    let pattern = line.strip_prefix('/').unwrap_or(line);
    (!pattern.is_empty()).then(|| Line { pattern: pattern.to_owned(), again, only_folders, whole })
}

/// Whether a name or a way matches a pattern of Git: `*` and `?` stop at a slash, `**` between slashes does not.
fn matches(pattern: &str, path: &str) -> bool {
    if let Some(rest) = pattern.strip_prefix("**/") {
        return matches(rest, path) || path.match_indices('/').any(|(at, _)| matches(rest, &path[at + 1..]));
    }
    if pattern == "**" {
        return !path.is_empty();
    }
    let mut chars = pattern.chars();
    match chars.next() {
        None => path.is_empty(),
        Some('*') => {
            let rest = chars.as_str().trim_start_matches('*');
            let end = path.find('/').unwrap_or(path.len());
            path[..end].char_indices().map(|(at, _)| at).chain([end]).any(|at| matches(rest, &path[at..]))
        }
        Some('/') => path.strip_prefix('/').is_some_and(|path| matches(chars.as_str(), path)),
        Some(first) => {
            let Some(next) = path.chars().next().filter(|next| *next != '/') else { return false };
            let after = &path[next.len_utf8()..];
            match first {
                '?' => matches(chars.as_str(), after),
                '[' => class(chars.as_str(), next).map_or_else(|| next == '[' && matches(chars.as_str(), after), |(fits, rest)| fits && matches(rest, after)),
                '\\' => chars.next() == Some(next) && matches(chars.as_str(), after),
                _ => first == next && matches(chars.as_str(), after),
            }
        }
    }
}

/// `[a-z]` or `[!a-z]`, from behind its bracket on: whether the character is of it, and what follows. `None` when it has no end.
fn class(pattern: &str, next: char) -> Option<(bool, &str)> {
    let (not, body) = pattern.strip_prefix(['!', '^']).map_or((false, pattern), |body| (true, body));
    // A bracket at the front is one of the characters.
    let end = body.char_indices().skip(1).find(|(_, c)| *c == ']').map(|(at, _)| at)?;
    let of: Vec<char> = body[..end].chars().collect();
    let mut fits = false;
    let mut at = 0;
    while at < of.len() {
        if of.get(at + 1) == Some(&'-') && at + 2 < of.len() {
            fits |= (of[at]..=of[at + 2]).contains(&next);
            at += 3;
        } else {
            fits |= of[at] == next;
            at += 1;
        }
    }
    Some((fits != not, &body[end + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ignored(lines: &str, path: &str) -> bool {
        let (path, is_folder) = path.strip_suffix('/').map_or((path, false), |path| (path, true));
        is_ignored(&[Rules::of(lines, "")], path, is_folder)
    }

    /// Each compared with what `git check-ignore` says, by the test below where Git is installed.
    const CASES: &[(&str, &[&str], &[&str])] = &[
        ("node_modules/", &["node_modules/", "a/node_modules/"], &["node_modules", "node_modules2/"]),
        ("*.log\n!keep.log", &["x.log", "a/b.log"], &["keep.log", "a/keep.log", "x.logs"]),
        ("/build", &["build/", "build"], &["a/build/"]),
        ("a/*.txt", &["a/b.txt"], &["b.txt", "a/b/c.txt", "c/a/b.txt"]),
        ("a/**/z", &["a/z", "a/b/z", "a/b/c/z"], &["z", "a/bz"]),
        ("**/deep", &["deep", "a/deep", "a/b/deep"], &["deeper", "adeep"]),
        ("logs/**", &["logs/a", "logs/a/b"], &["logs/"]),
        ("[ab]?.c", &["a1.c", "bz.c"], &["c1.c", "a.c", "a12.c"]),
        ("[!a-c]x", &["dx"], &["ax", "cx"]),
        ("# note\n\n\\#real\n\\!bang", &["#real", "!bang"], &["note", "# note"]),
        ("trailing   ", &["trailing"], &["trailing   "]),
        ("가*", &["가나.txt"], &["나가.txt"]),
        ("foo*bar*", &["foobar", "fooXbarY"], &["fooba"]),
    ];

    #[test]
    fn a_line_says_what_git_makes_of_it() {
        for (lines, out, not) in CASES {
            for path in *out {
                assert!(ignored(lines, path), "{lines:?} leaves out {path}");
            }
            for path in *not {
                assert!(!ignored(lines, path), "{lines:?} does not leave out {path}");
            }
        }
    }

    #[test]
    fn git_says_the_same() {
        let git = |folder: &std::path::Path, args: &[&str]| std::process::Command::new("git").current_dir(folder).args(args).output();
        for (lines, out, not) in CASES {
            let folder = tempfile::tempdir().unwrap();
            let Ok(made) = git(folder.path(), &["init", "-q"]) else { return };
            assert!(made.status.success());
            std::fs::write(folder.path().join(".gitignore"), lines).unwrap();
            for (path, expected) in out.iter().map(|path| (path, true)).chain(not.iter().map(|path| (path, false))) {
                // Git looks at the disk to see whether it is a folder.
                let name = path.trim_end_matches('/');
                let _ = std::fs::remove_dir_all(folder.path().join(name));
                if name != *path {
                    std::fs::create_dir_all(folder.path().join(name)).unwrap();
                }
                let says = git(folder.path(), &["check-ignore", "-q", "--no-index", name]).unwrap().status.code() == Some(0);
                assert_eq!(says, expected, "{lines:?}: {path}");
            }
        }
    }

    #[test]
    fn a_file_with_rules_holds_from_its_own_folder_on() {
        let rules = [Rules::above("/top/out\n*.tmp", "top"), Rules::of("*.gen", ""), Rules::of("!keep.gen\n/only", "src")];
        let says = |path| is_ignored(&rules, path, false);
        assert!(says("out") && !says("a/out"), "the way from the file to the tree is part of it");
        assert!(says("src/x.tmp") && says("x.gen") && !says("src/keep.gen") && says("keep.gen"));
        assert!(says("src/only") && !says("only"));
    }
}
