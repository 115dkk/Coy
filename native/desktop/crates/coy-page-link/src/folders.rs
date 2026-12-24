//! Where the engine and the desktop leave files for each other.
use std::path::{Path, PathBuf};

use crate::Shows;

/// The folders of one engine, beside its profile in Coy's data folder. The engine may write in some and read in others, and may do nothing in the
/// one that holds them (docs/adr/0029). So it can put nothing else into the place of one of these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders(PathBuf);

/// Where the engine of the web has its own, in the folder that holds those of the other one.
const WEB: &str = "web";

impl Folders {
    /// Those of the engine of this computer, as the core lays them out, for whoever knows Coy's data folder.
    pub fn of_data(data: &Path) -> Self {
        Self::of(data, Shows::Here)
    }

    /// Those of either engine, in the same way.
    pub fn of(data: &Path, shows: Shows) -> Self {
        let here = data.join("engine");
        Self(if shows == Shows::Web { here.join(WEB) } else { here })
    }

    /// For the engine, which the core tells where its profile is. None for a path that is no folder in another.
    pub fn beside(profile: &Path) -> Option<Self> {
        profile.parent().filter(|folder| folder.is_absolute()).map(|folder| Self(folder.into()))
    }

    /// Those of the other engine, for the one that shows `shows` and has these. None if the core has not laid these out.
    pub fn of_the_other(&self, shows: Shows) -> Option<Self> {
        match shows {
            Shows::Here => Some(Self(self.0.join(WEB))),
            Shows::Web => self.0.parent().filter(|_| self.0.ends_with(WEB)).map(|here| Self(here.into())),
        }
    }

    /// Cookies, storage and caches, which are the engine's alone.
    pub fn profile(&self) -> PathBuf {
        self.0.join("profile")
    }

    /// The frames of its pages (`coy-frame-channel`), which the engine makes and the desktop reads.
    pub fn frames(&self) -> PathBuf {
        self.0.join("frames")
    }

    /// The files that a person has picked for a page, which the desktop brings and the engine reads.
    pub fn picked(&self) -> PathBuf {
        self.0.join("picked")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ends_find_the_same_folders() {
        let data = std::env::temp_dir().join("data");
        // The core's `engine_process.rs`.
        let profile = data.join("engine").join("profile");
        let folders = Folders::of_data(&data);
        assert_eq!(Folders::beside(&profile), Some(folders.clone()));
        assert_eq!((folders.frames(), folders.picked()), (data.join("engine").join("frames"), data.join("engine").join("picked")));
        assert_eq!((Folders::beside(Path::new("profile")), Folders::beside(Path::new("/"))), (None, None));
    }

    #[test]
    fn each_engine_knows_the_folders_of_the_other() {
        let data = std::env::temp_dir().join("data");
        let (here, web) = (Folders::of(&data, Shows::Here), Folders::of(&data, Shows::Web));
        assert_eq!(here, Folders::of_data(&data));
        // The core's `engine_process.rs` again.
        let profile = data.join("engine").join("web").join("profile");
        assert_eq!((Folders::beside(&profile), web.profile()), (Some(web.clone()), profile));
        assert_eq!((here.of_the_other(Shows::Here), web.of_the_other(Shows::Web)), (Some(web.clone()), Some(here.clone())));
        assert_eq!(here.of_the_other(Shows::Web), None);
        // Neither has a folder that lies in one of the other's, or it could not be shut to it.
        for (one, other) in [(&here, &web), (&web, &here)] {
            assert!(
                [one.profile(), one.frames(), one.picked()]
                    .iter()
                    .all(|own| ![other.profile(), other.frames(), other.picked()].iter().any(|theirs| own.starts_with(theirs)))
            );
        }
    }
}
