//! The phone's key stays in the app. The host file contains public information only and belongs in the app's private folder.

use std::sync::Arc;

use coy_phone_core::reach::{self, PairingError, PublicKey, Signer, SignerError, StoreError};

use crate::RUNTIME;

/// Called from native blocking threads. As for PhoneObserver, before the first use set Native.setCallbackThreadInitializer
/// on every callback in the generated vtable with a CallbackThreadInitializer that does not detach: JNA must not detach a
/// thread while it still has Kotlin frames on it.
#[uniffi::export(foreign)]
pub trait KeystoreSigner: Send + Sync {
    /// P-256 SubjectPublicKeyInfo, DER.
    fn public_key(&self) -> Result<Vec<u8>, KeyFailure>;
    /// SHA256withECDSA over the message itself, returning the DER signature.
    fn sign(&self, message: Vec<u8>) -> Result<Vec<u8>, KeyFailure>;
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum KeyFailure {
    #[error("{why}")]
    Failed { why: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for KeyFailure {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed { why: error.reason }
    }
}

struct Key {
    public: PublicKey,
    signer: Arc<dyn KeystoreSigner>,
}

impl Signer for Key {
    fn public_key(&self) -> PublicKey {
        self.public.clone()
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, SignerError> {
        self.signer.sign(message.to_vec()).map_err(|error| SignerError::new(error.to_string()))
    }
}

pub(crate) fn key(signer: Arc<dyn KeystoreSigner>) -> Result<Arc<dyn Signer>, ReachFailure> {
    let bytes = signer.public_key().map_err(|error| ReachFailure::Key { why: error.to_string() })?;
    let public = PublicKey::from_spki(&bytes).map_err(|error| ReachFailure::Key { why: error.to_string() })?;
    Ok(Arc::new(Key { public, signer }))
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ReachFailure {
    #[error("not an invitation")]
    Invitation,
    #[error("an empty phone description")]
    Description,
    #[error("the invitation expired")]
    Expired,
    #[error("no address answered")]
    Unreachable,
    #[error("the person refused")]
    Refused,
    #[error("another phone was first")]
    Used,
    #[error("the numbers were not confirmed in time")]
    TimedOut,
    #[error("the connection was lost")]
    Lost,
    #[error("the pairing was cancelled")]
    Cancelled,
    #[error("another pairing version")]
    Version,
    #[error("the host could not pair")]
    HostFailed,
    #[error("the pairing is not at this step")]
    WrongStep,
    #[error("key: {why}")]
    Key { why: String },
    #[error("no such host")]
    Missing,
    #[error("the id belongs to another host")]
    Conflict,
    #[error("host file version {version}")]
    FileVersion { version: u64 },
    #[error("damaged host file")]
    Damaged,
    #[error("host file: {why}")]
    File { why: String },
    #[error("not a socket address")]
    Address,
    #[error("{why}")]
    Protocol { why: String },
}

impl From<tokio::task::JoinError> for ReachFailure {
    fn from(error: tokio::task::JoinError) -> Self {
        Self::Protocol { why: error.to_string() }
    }
}

impl From<PairingError> for ReachFailure {
    fn from(error: PairingError) -> Self {
        match error {
            PairingError::Invitation => Self::Invitation,
            PairingError::Expired => Self::Expired,
            PairingError::Unreachable => Self::Unreachable,
            PairingError::Refused => Self::Refused,
            PairingError::Used => Self::Used,
            PairingError::TimedOut => Self::TimedOut,
            PairingError::Lost => Self::Lost,
            PairingError::Cancelled => Self::Cancelled,
            PairingError::Version => Self::Version,
            PairingError::HostFailed => Self::HostFailed,
            PairingError::WrongStep => Self::WrongStep,
            PairingError::Signer(why) => Self::Key { why },
            PairingError::Protocol(why) => Self::Protocol { why },
        }
    }
}

impl From<StoreError> for ReachFailure {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Missing => Self::Missing,
            StoreError::Conflict => Self::Conflict,
            StoreError::Version(version) => Self::FileVersion { version },
            StoreError::Damaged => Self::Damaged,
            StoreError::File(error) => Self::File { why: error.to_string() },
        }
    }
}

#[derive(uniffi::Record)]
pub struct HostAddress {
    pub endpoint: String,
    pub last_worked: Option<u64>,
}

/// All times are Unix seconds.
#[derive(uniffi::Record)]
pub struct Host {
    pub id: String,
    pub digest: String,
    pub host_name: Option<String>,
    pub name: Option<String>,
    pub addresses: Vec<HostAddress>,
    pub paired_at: u64,
    pub last_online: Option<u64>,
}

impl From<reach::Association> for Host {
    fn from(host: reach::Association) -> Self {
        Self {
            id: host.id.to_string(),
            digest: host.host.to_string(),
            host_name: host.host_name,
            name: host.name,
            addresses: host.addresses.into_iter().map(|a| HostAddress { endpoint: a.endpoint.to_string(), last_worked: a.last_worked }).collect(),
            paired_at: host.paired_at,
            last_online: host.last_online,
        }
    }
}

#[derive(Clone, uniffi::Record)]
pub struct HostProblem {
    pub saved_as: String,
    pub version: Option<u64>,
    pub why: String,
}

#[derive(uniffi::Object)]
pub struct Hosts {
    pub(crate) store: reach::Hosts,
    problems: Vec<HostProblem>,
}

#[uniffi::export]
impl Hosts {
    #[uniffi::constructor]
    pub fn open(folder: String) -> Result<Arc<Self>, ReachFailure> {
        let (store, problems) = reach::Hosts::open(folder)?;
        let problems = problems
            .into_iter()
            .map(|problem| HostProblem {
                saved_as: problem.saved_as.to_string_lossy().into_owned(),
                version: if let StoreError::Version(version) = problem.why { Some(version) } else { None },
                why: problem.why.to_string(),
            })
            .collect();
        Ok(Arc::new(Self { store, problems }))
    }

    pub fn problems(&self) -> Vec<HostProblem> {
        self.problems.clone()
    }

    pub fn list(&self) -> Result<Vec<Host>, ReachFailure> {
        Ok(self.store.list()?.into_iter().map(Host::from).collect())
    }

    pub fn remove(&self, id: String) -> Result<(), ReachFailure> {
        Ok(self.store.remove(&id)?)
    }

    pub fn rename(&self, id: String, name: String) -> Result<(), ReachFailure> {
        Ok(self.store.rename(&id, &name)?)
    }

    pub fn add(&self, association: Arc<Association>) -> Result<(), ReachFailure> {
        Ok(self.store.add(association.0.clone())?)
    }
}

/// Only a completed pairing supplies the association to store, not an editable record of the host's details.
#[derive(uniffi::Object)]
pub struct Association(reach::Association);

#[uniffi::export]
impl Association {
    pub fn host(&self) -> Host {
        self.0.clone().into()
    }
}

#[derive(uniffi::Object)]
pub struct PhonePairing(Arc<reach::Pairing>);

#[uniffi::export]
impl PhonePairing {
    #[uniffi::constructor]
    pub async fn begin(invitation: String, signer: Arc<dyn KeystoreSigner>, name: String, model: String) -> Result<Arc<Self>, ReachFailure> {
        let description = reach::PhoneDescription::new(&name, &model).ok_or(ReachFailure::Description)?;
        let signer = RUNTIME.spawn_blocking(move || key(signer)).await??;
        let pairing = reach::Pairing::begin(&invitation, signer, description)?;
        Ok(Arc::new(Self(Arc::new(pairing))))
    }

    pub async fn compare(&self) -> Result<String, ReachFailure> {
        let pairing = self.0.clone();
        Ok(RUNTIME.spawn(async move { pairing.compare().await }).await??.as_str().to_owned())
    }

    pub async fn finish(&self) -> Result<Arc<Association>, ReachFailure> {
        let pairing = self.0.clone();
        Ok(Arc::new(Association(RUNTIME.spawn(async move { pairing.finish().await }).await??)))
    }

    pub fn cancel(&self) {
        self.0.cancel();
    }
}
