//! Choosing a folder on the computer for a new task.

use coy_phone_core as core;

use crate::{CoreConnection, Project, RUNTIME};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum FolderFailure {
    #[error("this computer does not know the call")]
    OldComputer,
    #[error("there is no folder at this path")]
    Gone,
    #[error("the computer denied access to the folder")]
    Denied,
    #[error("the name is taken")]
    Taken,
    #[error("the name cannot be used")]
    BadName,
    #[error("the computer denied writing there")]
    Unwritable,
    #[error("the computer could not be reached")]
    Away,
    #[error("the folder request failed")]
    Failed,
}

impl From<core::FolderFailure> for FolderFailure {
    fn from(why: core::FolderFailure) -> Self {
        match why {
            core::FolderFailure::OldComputer => Self::OldComputer,
            core::FolderFailure::Gone => Self::Gone,
            core::FolderFailure::Denied => Self::Denied,
            core::FolderFailure::Taken => Self::Taken,
            core::FolderFailure::BadName => Self::BadName,
            core::FolderFailure::Unwritable => Self::Unwritable,
            core::FolderFailure::Away => Self::Away,
            core::FolderFailure::Failed => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FolderPlaceKind {
    Home,
    Desktop,
    Documents,
    Downloads,
    Drive,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FolderPlace {
    pub kind: FolderPlaceKind,
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FolderInside {
    pub name: String,
    pub path: String,
    pub is_repository: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FolderShown {
    pub path: String,
    pub name: String,
    /// None at the root of a drive.
    pub parent: Option<String>,
    pub folders: Vec<FolderInside>,
    pub has_more: bool,
}

impl From<core::FolderPlace> for FolderPlace {
    fn from(place: core::FolderPlace) -> Self {
        let kind = match place.kind {
            core::FolderPlaceKind::Home => FolderPlaceKind::Home,
            core::FolderPlaceKind::Desktop => FolderPlaceKind::Desktop,
            core::FolderPlaceKind::Documents => FolderPlaceKind::Documents,
            core::FolderPlaceKind::Downloads => FolderPlaceKind::Downloads,
            core::FolderPlaceKind::Drive => FolderPlaceKind::Drive,
        };
        Self { kind, path: place.path, name: place.name }
    }
}

impl From<core::FolderShown> for FolderShown {
    fn from(shown: core::FolderShown) -> Self {
        let folders = shown.folders.into_iter().map(|one| FolderInside { name: one.name, path: one.path, is_repository: one.is_repository }).collect();
        Self { path: shown.path, name: shown.name, parent: shown.parent, folders, has_more: shown.has_more }
    }
}

impl From<core::Project> for Project {
    fn from(project: core::Project) -> Self {
        Self { path: project.path, name: project.name }
    }
}

async fn run<T: Send + 'static>(work: impl Future<Output = Result<T, core::FolderFailure>> + Send + 'static) -> Result<T, FolderFailure> {
    RUNTIME.spawn(work).await.map_err(|_| FolderFailure::Failed)?.map_err(Into::into)
}

#[uniffi::export]
impl CoreConnection {
    /// Where one can begin to look: the person's own folders and the drives.
    pub async fn folder_places(&self) -> Result<Vec<FolderPlace>, FolderFailure> {
        let connection = self.connection.clone();
        let places = run(async move { connection.folder_places().await }).await?;
        Ok(places.into_iter().map(Into::into).collect())
    }

    /// The folders inside `path`, or inside the person's home folder when no path is given.
    pub async fn look_into(&self, path: Option<String>) -> Result<FolderShown, FolderFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.look_into(path.as_deref()).await }).await?.into())
    }

    /// Makes a folder called `name` in the folder `parent`, and looks into it.
    pub async fn make_folder(&self, parent: String, name: String) -> Result<FolderShown, FolderFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.make_folder(&parent, &name).await }).await?.into())
    }

    /// Makes the folder a project the phone may search. It is safe to choose it again after losing the connection.
    pub async fn choose_folder(&self, path: String) -> Result<Project, FolderFailure> {
        let connection = self.connection.clone();
        Ok(run(async move { connection.choose_folder(&path).await }).await?.into())
    }
}
