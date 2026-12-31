//! The computer names the folders. Its paths need not make sense on the phone.

use std::time::Duration;

use mixdog_app_protocol::error::METHOD_NOT_FOUND;
use mixdog_app_server_client::{CallOptions, ClientError, ConnectionStatus, Json, ProtocolClient, ProtocolClientExt};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;

use super::{Connection, Project};

/// A disk that sleeps takes some ten seconds to answer, and one in the network can take as long. The connection is not to blame for either.
const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderFailure {
    OldComputer,
    Gone,
    Denied,
    /// Something of the new folder's name is there already.
    Taken,
    /// The name is none that a folder can have on every system.
    BadName,
    /// The computer does not let Coy write there.
    Unwritable,
    Away,
    Failed,
}

impl From<ClientError> for FolderFailure {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Rpc(body) if body.code == METHOD_NOT_FOUND => Self::OldComputer,
            ClientError::Rpc(body) => {
                let data = body.data.unwrap_or_default();
                let reason = match data["reason"].as_str() {
                    Some("domainError") => data["code"].as_str(),
                    other => other,
                };
                match reason {
                    Some("methodNotFound") => Self::OldComputer,
                    Some("pathMissing" | "notADirectory") => Self::Gone,
                    Some("permissionDenied") => Self::Denied,
                    Some("alreadyExists") => Self::Taken,
                    Some("invalidName") => Self::BadName,
                    Some("notWritable") => Self::Unwritable,
                    _ => Self::Failed,
                }
            }
            ClientError::OpNotApplied(_)
            | ClientError::OpOutcomeUnknown { .. }
            | ClientError::ConnectionLost
            | ClientError::ClientClosed
            | ClientError::StaleAttachment
            | ClientError::VersionRefused { .. } => Self::Away,
            _ => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderPlaceKind {
    Home,
    Desktop,
    Documents,
    Downloads,
    Drive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderPlace {
    pub kind: FolderPlaceKind,
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FolderInside {
    pub name: String,
    pub path: String,
    #[serde(rename = "git")]
    pub is_repository: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FolderShown {
    pub path: String,
    pub name: String,
    pub parent: Option<String>,
    pub folders: Vec<FolderInside>,
    #[serde(rename = "truncated")]
    pub has_more: bool,
}

#[derive(Deserialize)]
struct Place {
    kind: String,
    path: String,
    name: String,
}

impl Place {
    fn known(self) -> Option<FolderPlace> {
        let kind = match self.kind.as_str() {
            "home" => FolderPlaceKind::Home,
            "desktop" => FolderPlaceKind::Desktop,
            "documents" => FolderPlaceKind::Documents,
            "downloads" => FolderPlaceKind::Downloads,
            "drive" => FolderPlaceKind::Drive,
            _ => return None,
        };
        Some(FolderPlace { kind, path: self.path, name: self.name })
    }
}

impl Connection {
    /// Where one can begin to look for a folder: the person's own folders and the drives.
    pub async fn folder_places(&self) -> Result<Vec<FolderPlace>, FolderFailure> {
        #[derive(Deserialize)]
        struct Places {
            places: Vec<Place>,
        }
        let answer: Places = self.folder_call("projectFs/places", json!({})).await?;
        Ok(answer.places.into_iter().filter_map(Place::known).collect())
    }

    /// The folders inside `path`, or inside the person's home folder when no path is given.
    pub async fn look_into(&self, path: Option<&str>) -> Result<FolderShown, FolderFailure> {
        let params = path.map_or_else(|| json!({}), |path| json!({"path": path}));
        self.folder_call("projectFs/look", params).await
    }

    /// Makes a folder called `name` in the folder `parent`, and looks into it.
    pub async fn make_folder(&self, parent: &str, name: &str) -> Result<FolderShown, FolderFailure> {
        self.folder_call("projectFs/makeFolder", json!({"parent": parent, "name": name})).await
    }

    /// Makes the folder a project the phone may search. An existing project stays as it is.
    pub async fn choose_folder(&self, path: &str) -> Result<Project, FolderFailure> {
        #[derive(Deserialize)]
        struct Registered {
            project: Project,
        }
        let answer: Registered = self.folder_call("project/create", json!({"path": path})).await?;
        Ok(answer.project)
    }

    async fn folder_call<T: DeserializeOwned>(&self, method: &str, params: Json) -> Result<T, FolderFailure> {
        let client = self.inner.client.borrow().clone().ok_or(FolderFailure::Away)?;
        if !matches!(client.status(), ConnectionStatus::Ready { .. }) {
            return Err(FolderFailure::Away);
        }
        let call = client.call_typed(method, &params, CallOptions::default());
        tokio::time::timeout(PATIENCE, call).await.map_err(|_| FolderFailure::Failed)?.map_err(Into::into)
    }
}
