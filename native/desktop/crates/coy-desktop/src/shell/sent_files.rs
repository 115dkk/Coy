//! What the window does with the files that agents sent to a phone: it asks once for all of them how they stand, and has one pause, go on or
//! be given up when the person says so. The model hands what the core tells to the cards.

use coy_presentation::FileAct;

use super::*;

impl Shell {
    /// Asks how the files stand and whether the phones are there. The answers go to the cards by way of the model.
    pub(super) fn list_files(&self) {
        let Some(core) = &self.core else { return };
        let model = core.model.clone();
        drop(core.spawn(async move {
            if let Err(error) = model.list_files().await {
                log::warn!("the files for the phones could not be listed: {error}");
            }
        }));
    }

    /// `files/pause`, `files/resume` and `files/cancel`. What came of it, `files/changed` tells before the answer does.
    pub(super) fn act_on_file(&mut self, transfer: String, act: FileAct, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let client = core.client.clone();
        let asking = core.spawn(async move { client.call_raw(act.method(), serde_json::json!({ "id": transfer }), Default::default()).await.map(drop) });
        cx.spawn(async move |this, cx| {
            let result = asking.await;
            let _ = this.update(cx, |shell, cx| match &result {
                Some(Err(ClientError::Rpc(refused))) => match refused.data.as_ref().and_then(|data| data["code"].as_str()) {
                    Some("tooMany") => {
                        shell.notice = Some(t(cx, "Too many files are on their way to this phone. Try again once some have arrived."));
                        cx.notify();
                    }
                    // The core has forgotten it, and the card says so once it has heard that.
                    Some("noSuchTransfer") => shell.list_files(),
                    _ => shell.report(result, cx),
                },
                _ => shell.report(result, cx),
            });
        })
        .detach();
    }
}
