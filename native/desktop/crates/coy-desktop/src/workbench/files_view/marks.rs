//! What Git says of the files in the tree: a letter and a colour at each one that changed, and a point at the folders it lies in.

use std::collections::HashMap;

use crate::workbench::became::Became;
use crate::workbench::folder::{FilePath, Folder};

/// The marks of the files, and of the folders that have some below them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    files: HashMap<FilePath, Became>,
    folders: HashMap<FilePath, Became>,
}

impl Marks {
    pub fn of(folder: &Folder, files: Vec<(FilePath, Became)>) -> Marks {
        let mut folders: HashMap<FilePath, Became> = HashMap::new();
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

    pub fn file(&self, path: &FilePath) -> Option<Became> {
        self.files.get(path).copied()
    }

    pub fn folder(&self, path: &FilePath) -> Option<Became> {
        self.folders.get(path).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_shows_what_counts_most_below_it() {
        let folder = Folder::new("/w", None);
        let path = |path: &str| FilePath::new(&folder, path);
        let marks = Marks::of(&folder, vec![(path("src/deep/a"), Became::New), (path("src/b"), Became::Modified), (path("top"), Became::Conflicted)]);
        assert_eq!((marks.folder(&path("src/deep")), marks.folder(&path("src"))), (Some(Became::New), Some(Became::Modified)));
        assert_eq!((marks.file(&path("top")), marks.file(&path("src")), marks.folder(&path(""))), (Some(Became::Conflicted), None, None));
    }
}
