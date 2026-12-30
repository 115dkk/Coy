//! The desktop counts what a restart would stop. The phone may see only part of it.

use mixdog_app_server_client::{CallOptions, ProtocolClient, engine::Client};
use mixdog_protocol::SectionName;
use serde_json::json;

use super::{Connection, Inner};
use crate::{ComputerUpdate, LinkState, PhoneError, UpdateAct};

impl Inner {
    pub(super) fn read_computer_update(&self, client: &Client) {
        let update = client.store().section(SectionName::Update, None).and_then(|entry| {
            // Some older cores send an empty object when no desktop has reported.
            if entry.value.as_object()?.is_empty() {
                return None;
            }
            serde_json::from_value::<ComputerUpdate>(entry.value).ok()
        });
        self.computer_update.send_replace(update);
    }

    // A search ends when the transport changes, not when a download advances. Keep the transport watch separate.
    pub(crate) fn reported_link(&self, link: &LinkState) -> LinkState {
        let mut link = link.clone();
        if let LinkState::Online(info) = &mut link {
            info.computer_update = self.computer_update.borrow().clone();
        }
        link
    }
}

impl Connection {
    /// The reply says whether the desktop accepted the command. Its report says what happened next.
    pub async fn update_computer(&self, act: UpdateAct) -> Result<(), PhoneError> {
        let params = match act {
            UpdateAct::Check => json!({ "action": "check" }),
            UpdateAct::Update | UpdateAct::Restart => json!({ "action": "install" }),
            UpdateAct::RestartNow => json!({ "action": "install", "confirmed": true }),
            UpdateAct::Stop => json!({ "action": "stop" }),
        };
        let answer = self.inner.client().await?.call_raw("update/desktop/command", params, CallOptions::default()).await?;
        if answer["ok"] == false {
            let code = answer["why"].as_str().map(str::to_owned);
            return Err(PhoneError::Refused { code, message: "The desktop refused the update command.".into() });
        }
        Ok(())
    }
}
