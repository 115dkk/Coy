//! The desktop's own preferences as a GPUI global: `<Coy home>/desktop.json` ([`DesktopPrefs`]), read once at start and
//! written on each change. They live in Coy's home, not its data folder, so a first launch leaves the data folder
//! importable (mixdog-import `checks::empty` refuses any name it does not know). Mixdog kept the same choices in the
//! renderer's local storage (`mixdog.desktop-theme-preference`, `mixdog.onboarding.step`).

use std::path::PathBuf;

use gpui_kit::{App, Global};

use crate::import_gate::{DesktopPrefs, Folders};

pub struct Prefs {
    /// `None` without a home folder: the choices then last for this run only.
    path: Option<PathBuf>,
    value: DesktopPrefs,
    /// The last change could not be written, so the file knows less than `value`.
    unwritten: bool,
}

impl Global for Prefs {}

impl Prefs {
    /// The preferences of the process's Coy home.
    pub fn load() -> Prefs {
        let path = Folders::from_process().map(|folders| folders.prefs_path());
        let value = path.as_deref().map(DesktopPrefs::load).unwrap_or_default();
        Prefs { path, value, unwritten: false }
    }

    /// `value` without a file: nothing is written.
    pub fn for_this_run(value: DesktopPrefs) -> Prefs {
        Prefs { path: None, value, unwritten: false }
    }

    pub fn get(cx: &App) -> &DesktopPrefs {
        &cx.global::<Prefs>().value
    }

    /// Changes the preferences and writes them when they changed.
    pub fn update(cx: &mut App, change: impl FnOnce(&mut DesktopPrefs)) {
        cx.global_mut::<Prefs>().change(change);
    }

    /// All windows have the same value. Another program may have written the file since, as a version of Coy from before all windows were of one.
    /// What it wrote stays, such as the message of a commit that was not made yet: only what is changed here is another one.
    fn change(&mut self, change: impl FnOnce(&mut DesktopPrefs)) {
        if let Some(there) = self.path.as_deref().filter(|_| !self.unwritten).and_then(DesktopPrefs::read) {
            self.value = there;
        }
        let before = self.value.clone();
        change(&mut self.value);
        if self.value == before && !self.unwritten {
            return;
        }
        if let Some(path) = &self.path {
            let written = self.value.save(path).inspect_err(|error| log::warn!("prefs: writing {} failed: {error}", path.display()));
            self.unwritten = written.is_err();
        }
    }
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_programs_do_not_write_over_what_the_other_one_kept() {
        let folder = tempfile::tempdir().unwrap();
        let program = || Prefs { path: Some(folder.path().join("desktop.json")), value: DesktopPrefs::default(), unwritten: false };
        let (mut one, mut second) = (program(), program());
        one.change(|prefs| drop(prefs.workbench.commit_messages.insert("/w".into(), "half a message".into())));
        one.change(|prefs| prefs.note_prompt_back("restore-1".into()));
        second.change(|prefs| prefs.workbench.side_width = Some(300.));
        let kept = DesktopPrefs::load(second.path.as_ref().unwrap());
        assert_eq!((kept.workbench.commit_messages["/w"].as_str(), &kept.prompts_back[..]), ("half a message", &["restore-1".to_owned()][..]));
        // The commit is made, and its message does not come back with the next change of the other program.
        one.change(|prefs| drop(prefs.workbench.commit_messages.remove("/w")));
        second.change(|prefs| prefs.workbench.side_width = Some(310.));
        let kept = DesktopPrefs::load(second.path.as_ref().unwrap());
        assert!(kept.workbench.commit_messages.is_empty() && kept.workbench.side_width == Some(310.));
    }

    #[test]
    fn what_cannot_be_written_holds_for_this_run_and_is_written_when_it_can_be() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join("home");
        std::fs::create_dir(&home).unwrap();
        let path = home.join("desktop.json");
        let mut prefs = Prefs { path: Some(path.clone()), value: DesktopPrefs::default(), unwritten: false };
        prefs.change(|prefs| prefs.onboarding_step = 1);
        // A folder of that name that has something in it is written over by nothing.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir_all(path.join("in the way")).unwrap();
        prefs.change(|prefs| prefs.onboarding_step = 2);
        std::fs::remove_dir_all(&path).unwrap();
        DesktopPrefs { onboarding_step: 1, ..Default::default() }.save(&path).unwrap();
        prefs.change(|_| {});
        assert_eq!((prefs.value.onboarding_step, DesktopPrefs::load(&path).onboarding_step), (2, 2));
    }
}
