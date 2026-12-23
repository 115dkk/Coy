//! The way to a core on this machine: its discovery file, which tells its port, its token and its version.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use coy_phone_core::{Connector, Target, TransportHalves};
use mixdog_app_server_client::discovery::{Discovery, discovery_path};
use mixdog_app_server_client::ws::{FixedEndpoint, WsConnector};

pub struct LocalCore {
    file: PathBuf,
    /// Of the core that was connected to last. It takes only clients of its own version, so the phone names that one, as it will
    /// name the one that the core's gateway tells it.
    version: Mutex<Option<String>>,
}

impl LocalCore {
    pub fn new(file: PathBuf) -> Self {
        Self { file, version: Mutex::default() }
    }

    pub fn here() -> Self {
        Self::new(discovery_path())
    }
}

#[async_trait]
impl Connector for LocalCore {
    async fn open(&self, target: &Target) -> Result<TransportHalves, String> {
        let core = Discovery::read(&self.file).map_err(|error| error.to_string())?;
        let endpoint = core.rpc_endpoint().map_err(|error| error.to_string())?;
        *self.version.lock().unwrap_or_else(PoisonError::into_inner) = Some(core.core.version);
        WsConnector::new(Arc::new(FixedEndpoint(endpoint))).open(target).await
    }

    fn version(&self) -> Option<String> {
        self.version.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}
