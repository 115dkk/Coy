//! What became of a file, by what Git says: one letter, one word and one colour for each state, in the tree, in the list of the changes and
//! at the head of a diff.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::*;

use super::fs::GitFile;
use crate::fonts;
use crate::strings::t;
use crate::theme::AppTheme;

/// In the order in which a folder tells of what is in it: what a person should look at first is the greatest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Became {
    /// Git does not follow it yet.
    New,
    /// The next commit begins with it, or a commit or a turn has made it.
    Added,
    Renamed,
    Deleted,
    Modified,
    Conflicted,
}

impl Became {
    pub const ALL: [Became; 6] = [Became::New, Became::Added, Became::Renamed, Became::Deleted, Became::Modified, Became::Conflicted];

    /// What is staged of a file, or what is not.
    pub fn of(file: &GitFile, staged: bool) -> Became {
        match file {
            file if file.conflicted => Became::Conflicted,
            file if file.untracked => Became::New,
            file => Became::by_letter(if staged { &file.index } else { &file.worktree }),
        }
    }

    /// The file as a whole, where one letter stands for all of it: what is staged comes first.
    pub fn of_whole(file: &GitFile) -> Became {
        Became::of(file, file.is_staged())
    }

    /// By the letter that Git has for it.
    pub fn by_letter(letter: &str) -> Became {
        match letter {
            "?" => Became::New,
            "A" | "C" => Became::Added,
            "D" => Became::Deleted,
            "R" => Became::Renamed,
            "U" => Became::Conflicted,
            _ => Became::Modified,
        }
    }

    pub fn letter(self) -> &'static str {
        match self {
            Became::New => "U",
            Became::Added => "A",
            Became::Renamed => "R",
            Became::Deleted => "D",
            Became::Modified => "M",
            Became::Conflicted => "!",
        }
    }

    /// What the letter stands for, as a key of the catalogs.
    pub fn label(self) -> &'static str {
        match self {
            Became::New => "New, not in Git yet",
            Became::Added => "Added",
            Became::Renamed => "Renamed",
            Became::Deleted => "Deleted",
            Became::Modified => "Modified",
            Became::Conflicted => "Conflict",
        }
    }

    pub fn ink(self, app: &AppTheme) -> Hsla {
        match self {
            Became::New | Became::Added => app.success,
            Became::Renamed => app.accent_ink,
            Became::Modified => app.warning,
            Became::Deleted | Became::Conflicted => app.danger,
        }
    }

    /// The letter as it stands at a file. Its tooltip spells it out.
    pub fn mark(self, id: impl Into<ElementId>, app: &AppTheme, cx: &App) -> Stateful<Div> {
        let label = t(cx, self.label());
        let mark = div().id(id).w(px(12.)).flex_none().flex().justify_center().text_size(app.font_meta).font_weight(fonts::LABEL);
        mark.text_color(self.ink(app)).child(self.letter()).tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    fn file(index: &str, worktree: &str) -> GitFile {
        GitFile { index: index.into(), worktree: worktree.into(), untracked: index == "?", conflicted: index == "U", ..GitFile::default() }
    }

    #[test]
    fn a_state_has_one_letter_wherever_it_is_shown() {
        // A new file as the tree shows it, in the list of the changes and in its diff.
        let new = file("?", "?");
        assert_eq!([Became::of_whole(&new), Became::of(&new, false), Became::by_letter("?")], [Became::New; 3]);
        let letters = [("?", "?"), (" ", "M"), ("M", " "), ("A", "M"), ("R", " "), ("U", "U"), (" ", "D")];
        assert_eq!(letters.map(|(index, worktree)| Became::of_whole(&file(index, worktree)).letter()), ["U", "M", "M", "A", "R", "!", "D"]);
        assert_eq!((Became::of(&file("A", "M"), true), Became::of(&file("A", "M"), false)), (Became::Added, Became::Modified));
        let all: std::collections::HashSet<_> = Became::ALL.map(Became::letter).into();
        assert_eq!(all.len(), Became::ALL.len(), "no letter stands for two states");
    }

    #[test]
    fn every_state_has_words_in_the_catalogs() {
        let strings = coy_i18n::Strings::new(coy_i18n::Locale::Ko);
        for became in Became::ALL {
            assert_ne!(strings.t(became.label()), became.label());
        }
    }
}
