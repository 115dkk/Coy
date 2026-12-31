//! "Always allow" on the card of a command (ADR 0031): the core proposes the rules, the button names them, and a press puts them on the
//! person's list of allowed commands before the command runs.

use coy_presentation::settings::rules::offered;
use mixdog_app_server_client::CallOptions;
use serde_json::json;

use super::*;

/// The rules by the request that they were asked for: `None` while the core has not answered, and empty where it proposes none.
#[derive(Default)]
pub(super) struct Offers(HashMap<String, Option<Vec<String>>>);

impl Offers {
    pub(super) fn keep(&mut self, pending: &HashSet<String>) {
        self.0.retain(|key, _| pending.contains(key));
    }

    /// The requests of another link have other numbers.
    pub(super) fn forget(&mut self) {
        self.0.clear();
    }

    pub(super) fn of(&self, approval: &Approval) -> Option<&[String]> {
        self.0.get(&request_key(approval))?.as_deref()
    }
}

impl Core {
    async fn rules_to_offer(client: Arc<Client>, command: String) -> Result<Vec<String>, ClientError> {
        let rules = Core::command_rules(client.clone()).await?;
        let check = Core::check_command(&client, command, &rules).await?;
        Ok(offered(&check))
    }

    /// `commandRules/allow`: puts what is not there yet at the end of the list.
    async fn always_allow(client: Arc<Client>, rules: Vec<String>) -> Result<(), ClientError> {
        client.call_raw("commandRules/allow", json!({ "rules": rules }), CallOptions::default()).await.map(drop)
    }
}

impl Shell {
    /// Asks the core for the rules that would allow the command of `approval`, once for each request.
    pub(super) fn look_for_rules(&mut self, approval: &Approval, cx: &mut Context<Self>) {
        let key = request_key(approval);
        let Some(command) = approval.command_for_rules().map(str::to_owned).filter(|_| !self.offers.0.contains_key(&key)) else { return };
        let Some(core) = &self.core else { return };
        self.offers.0.insert(key.clone(), None);
        let asking = core.spawn(Core::rules_to_offer(core.client.clone(), command));
        cx.spawn(async move |this, cx| {
            let rules = match asking.await {
                Some(Ok(rules)) => rules,
                Some(Err(error)) => {
                    log::warn!("the rules for a command: {error}");
                    Vec::new()
                }
                None => return,
            };
            let _ = this.update(cx, |shell, cx| {
                if let Some(offer) = shell.offers.0.get_mut(&key) {
                    *offer = Some(rules);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The command runs once its rules are on the list. When they could not be saved, the card stays, and the person is told.
    pub(super) fn always_allow(&mut self, approval: &Approval, rules: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let (approval, key) = (approval.clone(), request_key(approval));
        self.answering.insert(key.clone());
        let saving = core.spawn(Core::always_allow(core.client.clone(), rules));
        cx.spawn_in(window, async move |this, cx| {
            let saved = saving.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if matches!(saved, Some(Ok(()))) {
                    let allow = crate::approval::allow_once();
                    shell.answer(&approval, allow, None, window, cx);
                } else {
                    shell.answering.remove(&key);
                    shell.sync_composers(cx);
                    shell.report(saved, cx);
                }
            });
        })
        .detach();
        self.sync_composers(cx);
        cx.notify();
    }
}
