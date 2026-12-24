//! Where the engine and the desktop leave files for each other.
use std::path::{Path, PathBuf};

/// The folders of one engine, beside its profile in Coy's data folder. The engine may write in some and read in others, and may do nothing in the
/// one that holds them (docs/adr/0029). So it can put nothing else into the place of one of these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders(PathBuf);

impl Folders {
    /// As the core lays them out, for whoever knows Coy's data folder.
    pub fn of_data(data: &Path) -> Self {
        Self(data.join("engine"))
    }

    /// For the engine, which the core tells where its profile is. None for a path that is no folder in another.
    pub fn beside(profile: &Path) -> Option<Self> {
        profile.parent().filter(|folder| folder.is_absolute()).map(|folder| Self(folder.into()))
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
}
