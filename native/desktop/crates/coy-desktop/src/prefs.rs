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
}

impl Global for Prefs {}

impl Prefs {
    /// The preferences of the process's Coy home.
    pub fn load() -> Prefs {
        let path = Folders::from_process().map(|folders| folders.prefs_path());
        let value = path.as_deref().map(DesktopPrefs::load).unwrap_or_default();
        Prefs { path, value }
    }

    /// `value` without a file: nothing is written.
    pub fn for_this_run(value: DesktopPrefs) -> Prefs {
        Prefs { path: None, value }
    }

    pub fn get(cx: &App) -> &DesktopPrefs {
        &cx.global::<Prefs>().value
    }

    /// Changes the preferences and writes them when they changed.
    pub fn update(cx: &mut App, change: impl FnOnce(&mut DesktopPrefs)) {
        let prefs = cx.global_mut::<Prefs>();
        let before = prefs.value.clone();
        change(&mut prefs.value);
        if prefs.value == before {
            return;
        }
        if let Some(path) = &prefs.path
            && let Err(error) = prefs.value.save(path)
        {
            log::warn!("prefs: writing {} failed: {error}", path.display());
        }
    }
}
