//! What Git says of the files in the tree: a letter and a colour at each one that changed, and a point at the folders it lies in.

use std::collections::HashMap;

use gpui_kit::Hsla;

use crate::theme::AppTheme;
use crate::workbench::folder::{FilePath, Folder};
use crate::workbench::fs::GitFile;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    /// Git does not know it yet, or it was added.
    New(char),
    Changed(char),
    Conflict,
}

impl Mark {
    pub fn of(file: &GitFile) -> Mark {
        let letter = [&file.index, &file.worktree].into_iter().find_map(|state| state.trim().chars().next()).unwrap_or('M');
        match letter {
            _ if file.conflicted => Mark::Conflict,
            _ if file.untracked => Mark::New('U'),
            'A' | 'C' => Mark::New(letter),
            letter => Mark::Changed(letter),
        }
    }

    pub fn letter(self) -> char {
        match self {
            Mark::New(letter) | Mark::Changed(letter) => letter,
            Mark::Conflict => '!',
        }
    }

    /// What the letter stands for, as a key of the catalogs.
    pub fn words(self) -> &'static str {
        match self {
            Mark::New('U') => "New, not in Git yet",
            Mark::New(_) => "Added",
            Mark::Changed('R') => "Renamed",
            Mark::Changed(_) => "Modified",
            Mark::Conflict => "In conflict",
        }
    }

    pub fn ink(self, app: &AppTheme) -> Hsla {
        match self {
            Mark::New(_) => app.success,
            Mark::Changed(_) => app.warning,
            Mark::Conflict => app.danger,
        }
    }
}

/// The marks of the files, and of the folders that have some below them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    files: HashMap<FilePath, Mark>,
    folders: HashMap<FilePath, Mark>,
}

impl Marks {
    pub fn of(folder: &Folder, files: Vec<(FilePath, Mark)>) -> Marks {
        let mut folders: HashMap<FilePath, Mark> = HashMap::new();
        for (path, mark) in files.iter().filter(|(path, _)| !path.is_elsewhere()) {
            let mut above = path.parent();
            while !above.is_empty() {
                // The one that a person should look at first is seen from outside.
                let known = folders.entry(FilePath::new(folder, above)).or_insert(*mark);
                *known = (*known).max(*mark);
                above = above.rsplit_once('/').map_or("", |(above, _)| above);
            }
        }
        Marks { files: files.into_iter().collect(), folders }
    }

    pub fn file(&self, path: &FilePath) -> Option<Mark> {
        self.files.get(path).copied()
    }

    pub fn folder(&self, path: &FilePath) -> Option<Mark> {
        self.folders.get(path).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(index: &str, worktree: &str) -> GitFile {
        GitFile { index: index.into(), worktree: worktree.into(), untracked: index == "?", conflicted: index == "U", ..GitFile::default() }
    }

    #[test]
    fn a_file_has_the_letter_of_git() {
        let letters =
            [("?", "?"), (" ", "M"), ("M", " "), ("A", "M"), ("R", " "), ("U", "U")].map(|(index, worktree)| Mark::of(&file(index, worktree)).letter());
        assert_eq!(letters, ['U', 'M', 'M', 'A', 'R', '!']);
        assert_ne!(Mark::of(&file("?", "?")), Mark::of(&file(" ", "M")));
    }

    #[test]
    fn a_folder_shows_what_counts_most_below_it() {
        let folder = Folder::new("/w", None);
        let path = |path: &str| FilePath::new(&folder, path);
        let marks = Marks::of(&folder, vec![(path("src/deep/a"), Mark::New('U')), (path("src/b"), Mark::Changed('M')), (path("top"), Mark::Conflict)]);
        assert_eq!((marks.folder(&path("src/deep")), marks.folder(&path("src"))), (Some(Mark::New('U')), Some(Mark::Changed('M'))));
        assert_eq!((marks.file(&path("top")), marks.file(&path("src")), marks.folder(&path(""))), (Some(Mark::Conflict), None, None));
    }

    #[test]
    fn every_mark_has_words_in_the_catalogs() {
        let strings = coy_i18n::Strings::new(coy_i18n::Locale::Ko);
        for mark in [Mark::New('U'), Mark::New('A'), Mark::Changed('M'), Mark::Changed('R'), Mark::Conflict] {
            assert_ne!(strings.t(mark.words()), mark.words());
        }
    }
}
