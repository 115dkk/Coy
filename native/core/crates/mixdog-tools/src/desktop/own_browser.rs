//! The one question before an agent uses the person's own browser (docs/adr/0061). It is an ordinary approval of the call, so a phone shows it and
//! answers it like any other. Neither the auto mode nor an allowance for the tool answers it: it is about the person's sign-ins.
use mixdog_core_api::domain::approval::{ApprovalAsk, ApprovalKind, OWN_BROWSER};
use mixdog_protocol::{ApprovalRemember, ApprovalResolution};
use serde_json::json;

use super::browser_approval::card_display_url;
use crate::orch::service::call_approvals;

/// A card shows these word for word, or in the person's language.
pub const OWN_SITE_QUESTION: &str = "The agent wants to open this site in your Firefox and act there with your sign-ins. Coy starts Firefox if it is closed. If you always allow it, Coy does not ask about this site again.";
pub const OWN_TAB_QUESTION: &str = "The agent wants to use the tab that is in front in your Firefox and act there with your sign-ins.";

#[derive(Clone, Copy, Debug)]
pub enum Wanted<'a> {
    /// `keep`: there is room to remember the site.
    Site {
        url: &'a str,
        keep: bool,
    },
    Tab {
        origin: &'a str,
        title: &'a str,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Allowed {
    Once,
    Always,
}

fn ask(call_id: mixdog_protocol::ToolCallId, browser: &str, wanted: Wanted<'_>) -> ApprovalAsk {
    let (action, target, reason, keep) = match wanted {
        Wanted::Site { url, keep } => ("open", card_display_url(url), OWN_SITE_QUESTION, keep),
        // The address first: the title is the page's own word.
        Wanted::Tab { origin, title } => ("current", format!("{origin}\n{}", title.split_whitespace().collect::<Vec<_>>().join(" ")), OWN_TAB_QUESTION, false),
    };
    let remember: &[&str] = if keep { &["once", "always"] } else { &["once"] };
    ApprovalAsk {
        kind: ApprovalKind::Tool,
        call_id: Some(call_id),
        tool: Some(OWN_BROWSER.to_owned()),
        action_kind: None,
        reason: Some(reason.to_owned()),
        payload: json!({
            "name": OWN_BROWSER,
            "kind": "approval",
            "args": { "action": action, "browser": browser },
            "target": target.trim_end(),
            "reason": reason,
            "remember": remember,
        }),
        remember: if keep { vec![ApprovalRemember::Always] } else { Vec::new() },
        expires_after: None,
    }
}

/// Asks through the call that this task serves. The error is for the model.
pub async fn ask_person(browser: &str, wanted: Wanted<'_>) -> Result<Allowed, String> {
    let Some(approvals) = call_approvals() else { return Err("Nobody can be asked here whether you may use the person's browser.".into()) };
    match approvals.gate.request(ask(approvals.call_id, browser, wanted)).await {
        ApprovalResolution::Decided { decision, .. } if decision.approved => {
            let always = matches!(wanted, Wanted::Site { keep: true, .. }) && decision.remember == Some(ApprovalRemember::Always);
            Ok(if always { Allowed::Always } else { Allowed::Once })
        }
        ApprovalResolution::Decided { decision, .. } => {
            let said = decision.reason.map(|said| said.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|said| !said.is_empty());
            let said = said.map(|said| format!(" They said: {said}")).unwrap_or_default();
            Err(format!("The person did not allow this in their browser. Do not ask for it again unless they tell you to.{said}"))
        }
        ApprovalResolution::TimedOut { .. } => Err("Nobody answered whether you may use the person's browser.".into()),
        ApprovalResolution::Unavailable { .. } => Err("Nobody can be asked here whether you may use the person's browser.".into()),
        ApprovalResolution::Interrupted { .. } | ApprovalResolution::Cancelled { .. } | ApprovalResolution::Withdrawn { .. } => {
            Err("The question was closed before the person answered it.".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use mixdog_core_api::domain::approval::ApprovalGate;
    use mixdog_protocol::{ConnectionKind, ToolApprovalDecision};
    use serde_json::Value;

    use super::*;
    use crate::orch::service::{CallApprovals, with_call_approvals};

    struct Person(Value, Mutex<Vec<ApprovalAsk>>);

    #[async_trait]
    impl ApprovalGate for Person {
        async fn request(&self, ask: ApprovalAsk) -> ApprovalResolution {
            self.1.lock().unwrap().push(ask);
            let decision: ToolApprovalDecision = serde_json::from_value(self.0.clone()).unwrap();
            ApprovalResolution::Decided { decision, device: "phone".into(), connection_kind: ConnectionKind::Phone, at: 1 }
        }
    }

    async fn answered(answer: Value, wanted: Wanted<'_>) -> (Result<Allowed, String>, ApprovalAsk) {
        let person = Arc::new(Person(answer, Mutex::default()));
        // A call that the auto mode has let through is asked about all the same.
        let call = CallApprovals { auto_approved: true, gate: person.clone(), call_id: "c1".into() };
        let answer = with_call_approvals(call, ask_person("firefox", wanted)).await;
        let asked = person.1.lock().unwrap().pop().unwrap();
        (answer, asked)
    }

    #[tokio::test]
    async fn a_site_is_asked_about_without_its_query_and_can_be_kept() {
        let site = Wanted::Site { url: "https://a.test/inbox?token=private#x", keep: true };
        let (answer, asked) = answered(json!({"approved":true,"remember":"always"}), site).await;
        assert_eq!(answer, Ok(Allowed::Always));
        assert_eq!((asked.kind, asked.tool.as_deref(), asked.remember.as_slice()), (ApprovalKind::Tool, Some(OWN_BROWSER), &[ApprovalRemember::Always][..]));
        assert_eq!(asked.payload["target"], "https://a.test/inbox");
        assert_eq!(asked.payload["remember"], json!(["once", "always"]));
        assert_eq!(answered(json!({"approved":true}), site).await.0, Ok(Allowed::Once));
        // An answer cannot keep what the card did not offer to keep.
        let (answer, asked) = answered(json!({"approved":true,"remember":"always"}), Wanted::Site { url: "https://a.test/", keep: false }).await;
        assert_eq!((answer, asked.remember.len()), (Ok(Allowed::Once), 0));
    }

    #[tokio::test]
    async fn a_tab_is_named_by_its_address_first_and_a_refusal_reaches_the_agent() {
        let tab = Wanted::Tab { origin: "https://a.test", title: "Inbox\n\u{a0} https://bank.test" };
        let (answer, asked) = answered(json!({"approved":false,"reason":"not\nnow"}), tab).await;
        assert_eq!(asked.payload["target"], "https://a.test\nInbox https://bank.test");
        assert_eq!(asked.payload["remember"], json!(["once"]));
        assert!(answer.unwrap_err().ends_with("They said: not now"));
        assert!(ask_person("firefox", tab).await.unwrap_err().starts_with("Nobody can be asked"));
    }
}
