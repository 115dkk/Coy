//! Only the desktop that would get the phone's command can report what it would do.

use std::sync::{Mutex, OnceLock, PoisonError};

use mixdog_app_protocol::v2::host::HostUpdateReportParams;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::state::{SectionChange, StatePublisher};
use mixdog_core_base::state::change_of;
use mixdog_protocol::SectionName;
use serde_json::Value;

use super::HostService;

type Claimant = Box<dyn Fn(ConnectionId) -> bool + Send + Sync>;

#[derive(Default)]
pub(super) struct Reports {
    claimant: OnceLock<Claimant>,
    owner: Mutex<Option<ConnectionId>>,
}

impl HostService {
    /// Until the server supplies its claim table, no connection may publish an update.
    pub fn bind_updater(&self, serves: impl Fn(ConnectionId) -> bool + Send + Sync + 'static) -> Result<(), Claimant> {
        self.updater.claimant.set(Box::new(serves))
    }
}

impl Reports {
    pub(super) fn report(&self, from: ConnectionId, params: Value, publisher: &dyn StatePublisher) {
        let Ok(HostUpdateReportParams { state }) = serde_json::from_value(params) else { return };
        // Check under the same lock as publication and close. An old report may have waited behind the new desktop's first one.
        let mut owner = self.owner.lock().unwrap_or_else(PoisonError::into_inner);
        if self.claimant.get().is_some_and(|serves| serves(from)) {
            *owner = Some(from);
            publisher.publish(SectionName::Update, None, change_of(&state));
        }
    }

    pub(super) fn closed(&self, from: ConnectionId, publisher: &dyn StatePublisher) {
        let mut owner = self.owner.lock().unwrap_or_else(PoisonError::into_inner);
        if *owner == Some(from) {
            *owner = None;
            publisher.publish(SectionName::Update, None, SectionChange::Removed);
        }
    }
}
