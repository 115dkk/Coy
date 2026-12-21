//! The approval card's content (ApprovalCard.tsx, approval-card-model.ts), decided without a window: its title, the
//! plate naming what the request touches, and the choices the request offers as `ToolApprovalDecision`s.
//!
//! The auto-mode verdict is not in the protocol yet (ADR 0017, decision 6): the card (`Shell::approval_card`) reads it
//! from the tool call's row and shows it when there is one, which today is never.

use coy_i18n::{Arg, Strings};
use coy_presentation::{Approval, ApprovalKind};
use mixdog_protocol::{ApprovalRemember, ToolApprovalDecision};
use serde_json::{Value, json};

/// The mark at the head of the plate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlateIcon {
    Terminal,
    File,
    Plug,
}

/// What the request touches: a mark, a name and, dimmed, where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plate {
    pub icon: PlateIcon,
    pub title: String,
    pub address: Option<String>,
}

/// One button.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    pub primary: bool,
    pub decision: ToolApprovalDecision,
}

const COMMAND_TOOLS: [&str; 5] = ["shell", "bash", "powershell", "exec", "run_command"];
const EDIT_TOOLS: [&str; 6] = ["edit", "write", "multi_edit", "apply_patch", "patch", "notebook_edit"];
const NETWORK_TOOLS: [&str; 4] = ["web_fetch", "web_search", "fetch", "http"];
/// The lasting choice the card offers first (`LASTING_ORDER`).
const LASTING_ORDER: [ApprovalRemember; 3] = [ApprovalRemember::Always, ApprovalRemember::Agent, ApprovalRemember::Session];

fn tool_name(approval: &Approval) -> Option<&str> {
    match &approval.kind {
        ApprovalKind::Tool { tool, .. } => Some(tool.as_str()),
        _ => None,
    }
}

/// The action noun of a tool (`toolActionNoun`): "Run a command", "Edit files", "Network request", or none.
fn action_noun(tool: &str) -> Option<&'static str> {
    let tool = tool.to_ascii_lowercase();
    if COMMAND_TOOLS.contains(&tool.as_str()) {
        Some("Run a command")
    } else if EDIT_TOOLS.contains(&tool.as_str()) {
        Some("Edit files")
    } else if NETWORK_TOOLS.contains(&tool.as_str()) {
        Some("Network request")
    } else {
        None
    }
}

pub fn title(strings: &Strings, approval: &Approval) -> String {
    match &approval.kind {
        ApprovalKind::Tool { tool, .. } => match action_noun(tool) {
            Some(noun) => strings.t_with("Approval: {{action}}", &[("action", Arg::Str(&strings.t(noun)))]),
            None => strings.t("Tool approval required").into_owned(),
        },
        ApprovalKind::Question(questions) => questions
            .first()
            .map(|q| q.header.clone().unwrap_or_else(|| q.question.clone()))
            .unwrap_or_else(|| strings.t("Waiting for your answer").into_owned()),
        ApprovalKind::Permissions { .. } => strings.t("Permission request").into_owned(),
        ApprovalKind::Browser { .. } | ApprovalKind::Computer => strings.t("Tool approval required").into_owned(),
    }
}

/// The card's sentence: the request's reason, else Mixdog's prompt to review it.
pub fn text(strings: &Strings, approval: &Approval) -> String {
    match &approval.kind {
        ApprovalKind::Question(questions) if questions.first().is_some_and(|q| q.header.is_some()) => questions[0].question.clone(),
        _ => approval
            .reason
            .clone()
            .filter(|reason| !reason.trim().is_empty())
            .unwrap_or_else(|| strings.t("Review this tool request before continuing.").into_owned()),
    }
}

pub fn plate(strings: &Strings, approval: &Approval) -> Option<Plate> {
    let tool = tool_name(approval)?;
    let lower = tool.to_ascii_lowercase();
    let address = approval.folder.clone();
    Some(if COMMAND_TOOLS.contains(&lower.as_str()) {
        Plate { icon: PlateIcon::Terminal, title: strings.t("Terminal").into_owned(), address }
    } else if EDIT_TOOLS.contains(&lower.as_str()) {
        Plate { icon: PlateIcon::File, title: strings.t("Edit files").into_owned(), address }
    } else {
        let icon = if tool.starts_with("mcp__") { PlateIcon::Plug } else { PlateIcon::Terminal };
        Plate { icon, title: action_noun(tool).map(|noun| strings.t(noun).into_owned()).unwrap_or_else(|| tool.to_owned()), address }
    })
}

fn decision(value: Value) -> ToolApprovalDecision {
    serde_json::from_value(value).expect("a ToolApprovalDecision")
}

/// The buttons in reading order (`cardButtons` with three choices): deny, the lasting allow the request offers, then
/// the primary allow-once. A one-answer question offers its options instead. The kinds this package does not model yet
/// (a permission's scopes, a browser or computer request, a free-text or multi-select question) offer only Deny: an
/// allow for them needs fields this card cannot fill.
pub fn choices(strings: &Strings, approval: &Approval) -> Vec<Choice> {
    let deny = Choice { label: strings.t("Approval: Deny").into_owned(), primary: false, decision: decision(json!({ "approved": false })) };
    match &approval.kind {
        ApprovalKind::Tool { .. } | ApprovalKind::Question(_) => {}
        ApprovalKind::Permissions { .. } | ApprovalKind::Browser { .. } | ApprovalKind::Computer => return vec![deny],
    }
    if let ApprovalKind::Question(questions) = &approval.kind {
        let [question] = questions.as_slice() else { return vec![deny] };
        if question.options.is_empty() || question.multi_select {
            return vec![deny];
        }
        let mut buttons: Vec<Choice> = question
            .options
            .iter()
            .map(|option| Choice {
                label: option.label.clone(),
                primary: false,
                decision: decision(json!({ "approved": true, "answers": [{ "selected": [option.label] }] })),
            })
            .collect();
        if let Some(last) = buttons.last_mut() {
            last.primary = true;
        }
        return buttons;
    }
    let lasting = LASTING_ORDER.into_iter().find(|scope| approval.remember.contains(scope));
    let mut buttons = vec![deny];
    if let Some(scope) = lasting {
        buttons.push(Choice {
            label: strings.t("Always allow").into_owned(),
            primary: false,
            decision: decision(json!({ "approved": true, "remember": scope })),
        });
    }
    buttons.push(Choice { label: strings.t("Allow just once").into_owned(), primary: true, decision: decision(json!({ "approved": true })) });
    buttons
}

#[cfg(test)]
mod tests {
    use coy_i18n::Locale;
    use mixdog_app_server_client::ServerRequest;

    use super::*;

    fn approval(params: Value) -> Approval {
        let request: ServerRequest = serde_json::from_value(json!({"method":"item/tool/requestApproval","id":"1","params":params})).unwrap();
        Approval::from_request(&request).expect("an approval")
    }

    fn shell(remember: Value) -> Approval {
        approval(json!({"threadId":"t","kind":"shell","tool":"bash","order":1,"requestedAt":1,
            "request":{"reason":"It writes files.","remember":remember,"args":{"command":"mkdir build","cwd":"/w"}}}))
    }

    #[test]
    fn a_command_card_names_its_action_plate_and_reason() {
        let en = Strings::new(Locale::En);
        let card = shell(json!(["once"]));
        assert_eq!(title(&en, &card), "Approval: Run a command");
        assert_eq!(text(&en, &card), "It writes files.");
        assert_eq!(plate(&en, &card), Some(Plate { icon: PlateIcon::Terminal, title: "Terminal".into(), address: Some("/w".into()) }));
        assert_eq!(title(&Strings::new(Locale::Ko), &card), "커맨드 실행 승인");
    }

    #[test]
    fn choices_follow_what_the_request_offers() {
        let en = Strings::new(Locale::En);
        let once = choices(&en, &shell(json!(["once"])));
        let labels: Vec<&str> = once.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Deny", "Allow just once"]);
        assert_eq!(serde_json::to_value(&once[0].decision).unwrap(), json!({"approved": false}));
        assert_eq!(serde_json::to_value(&once[1].decision).unwrap(), json!({"approved": true}));
        assert!(once[1].primary && !once[0].primary);
        let lasting = choices(&en, &shell(json!(["once", "session", "always"])));
        let labels: Vec<&str> = lasting.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Deny", "Always allow", "Allow just once"]);
        assert_eq!(serde_json::to_value(&lasting[1].decision).unwrap(), json!({"approved": true, "remember": "always"}));
        let session = choices(&en, &shell(json!(["session"])));
        assert_eq!(serde_json::to_value(&session[1].decision).unwrap(), json!({"approved": true, "remember": "session"}));
    }

    #[test]
    fn a_question_offers_its_options() {
        let en = Strings::new(Locale::En);
        let request: ServerRequest =
            serde_json::from_value(json!({"method":"item/tool/requestUserInput","id":"2","params":{"threadId":"t","order":1,"requestedAt":1,
            "questions":[{"question":"Which folder?","options":[{"label":"build"},{"label":"dist"}]}]}}))
            .unwrap();
        let card = Approval::from_request(&request).unwrap();
        assert_eq!(title(&en, &card), "Which folder?");
        let buttons = choices(&en, &card);
        assert_eq!(buttons.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["build", "dist"]);
        assert_eq!(serde_json::to_value(&buttons[1].decision).unwrap(), json!({"approved": true, "answers": [{"selected": ["dist"]}]}));
        assert!(plate(&en, &card).is_none());
        let free_text: ServerRequest =
            serde_json::from_value(json!({"method":"item/tool/requestUserInput","id":"3","params":{"threadId":"t","order":1,"requestedAt":1,
            "questions":[{"question":"Why?"}]}}))
            .unwrap();
        let labels: Vec<String> = choices(&en, &Approval::from_request(&free_text).unwrap()).into_iter().map(|c| c.label).collect();
        assert_eq!(labels, ["Deny"]);
    }

    #[test]
    fn kinds_this_card_does_not_model_offer_only_deny() {
        let en = Strings::new(Locale::En);
        let request: ServerRequest =
            serde_json::from_value(json!({"method":"item/permissions/requestApproval","id":"4","params":{"threadId":"t","order":1,"requestedAt":1,
            "scopes":["files"],"request":{"reason":"needs files"}}}))
            .unwrap();
        let card = Approval::from_request(&request).unwrap();
        assert_eq!(title(&en, &card), "Permission request");
        let buttons = choices(&en, &card);
        assert_eq!(buttons.len(), 1);
        assert_eq!(serde_json::to_value(&buttons[0].decision).unwrap(), json!({"approved": false}));
    }
}
