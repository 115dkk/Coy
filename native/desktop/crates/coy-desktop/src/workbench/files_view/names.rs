//! What a person may call a file, and where one can be moved. The core has the last word; this says it while they are typing.

use crate::workbench::folder::FilePath;

/// What Windows keeps for its devices, with any ending.
const DEVICES: &[&str] = &["con", "prn", "aux", "nul", "clock$"];

/// Why a name cannot be given, as a key of the catalogs. `was` is the name that is changed. A new one may have slashes, which make folders on the
/// way.
pub fn problem<'a>(name: &str, was: Option<&str>, others: impl IntoIterator<Item = &'a str>, windows: bool) -> Option<&'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Some("Type a name.");
    }
    if was == Some(name) {
        return None;
    }
    let parts: Vec<&str> = if was.is_some() { vec![name] } else { name.trim_end_matches('/').split('/').collect() };
    if !parts.iter().all(|part| is_good(part, windows)) {
        return Some("This name cannot be used for a file.");
    }
    // On a disk that does not tell capitals apart another file would have it. The same name in other capitals is no other file.
    let same = |other: &str| if windows { other.to_lowercase() == name.to_lowercase() } else { other == name };
    let taken = parts.len() == 1 && others.into_iter().any(|other| same(other) && was != Some(other));
    taken.then_some("There is already something with that name.")
}

/// What the core takes: its rule is that of Windows on every system, so that a project can go from one to another.
fn is_good(part: &str, windows: bool) -> bool {
    let forbidden = |c: char| ":*?\"<>|\\/".contains(c) || c.is_control();
    let stem = part.split('.').next().unwrap_or_default().to_lowercase();
    let numbered =
        |stem: &str| ["com", "lpt"].iter().any(|port| stem.strip_prefix(port).is_some_and(|rest| rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit()));
    let device = windows && (DEVICES.contains(&stem.as_str()) || numbered(&stem));
    !part.trim().is_empty() && part != "." && part != ".." && !part.contains(forbidden) && part.len() <= 255 && !device && !(windows && part.ends_with('.'))
}

/// How many bytes of a name are chosen when it is changed: all but its ending.
pub fn stem(name: &str, is_folder: bool) -> usize {
    name.rfind('.').filter(|at| *at > 0 && !is_folder).unwrap_or(name.len())
}

/// Whether something can be moved into a folder: not into itself, and not to where it is.
pub fn can_move(path: &FilePath, into: &FilePath) -> bool {
    !path.as_str().is_empty() && !path.is_elsewhere() && !into.is_within_or_is(path) && path.parent() != into.as_str()
}

trait Within {
    fn is_within_or_is(&self, other: &FilePath) -> bool;
}

impl Within for FilePath {
    fn is_within_or_is(&self, other: &FilePath) -> bool {
        self == other || self.is_within(other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::folder::Folder;

    const TAKEN: Option<&str> = Some("There is already something with that name.");
    const BAD: Option<&str> = Some("This name cannot be used for a file.");

    #[test]
    fn a_name_is_looked_at_while_it_is_typed() {
        let new = |name| problem(name, None, ["a.txt", "src"], false);
        assert_eq!([new("b.txt"), new("src/new/b.txt"), new("새 파일.md"), new("folder/"), new("A.TXT")], [None; 5]);
        assert_eq!([new("a.txt"), new(" src ")], [TAKEN; 2]);
        assert_eq!([new("a:b"), new(".."), new("a//b"), new("/a"), new("a\\b")], [BAD; 5]);
        assert_eq!(new("  "), Some("Type a name."));
    }

    #[test]
    fn a_name_that_is_changed_may_only_change_its_capitals() {
        let other = |name, windows| problem(name, Some("a.txt"), ["a.txt", "b.txt"], windows);
        assert_eq!([other("a.txt", true), other("A.txt", true), other("A.txt", false), other("c.txt", true)], [None; 4]);
        assert_eq!([other("b.txt", false), other("B.txt", true)], [TAKEN; 2]);
        assert_eq!(other("c/d", false), BAD);
        assert_eq!([other("con.txt", true), other("COM1", true), other("end.", true)], [BAD; 3]);
        assert_eq!([other("con.txt", false), other("com10", true)], [None; 2]);
    }

    #[test]
    fn the_ending_is_not_chosen() {
        assert_eq!([stem("a.txt", false), stem("a.test.rs", false), stem(".env", false), stem("v1.2", true), stem("README", false)], [1, 6, 4, 4, 6]);
    }

    #[test]
    fn nothing_moves_into_itself_or_to_where_it_is() {
        let folder = Folder::new("/w", None);
        let may = |path: &str, into: &str| can_move(&FilePath::new(&folder, path), &FilePath::new(&folder, into));
        assert!(may("a.txt", "src") && may("src/a.txt", "") && may("src/deep", "") && may("src", "src2"));
        assert!(!may("src", "src") && !may("src", "src/deep") && !may("src/a.txt", "src") && !may("a.txt", "") && !may("", "src") && !may("/etc/hosts", ""));
    }
}
