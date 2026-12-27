//! The approval card's content (ApprovalCard.tsx, approval-card-model.ts), decided without a window: its title, the
//! plate naming what the request touches, and the choices the request offers as `ToolApprovalDecision`s.

use coy_i18n::{Arg, Strings};
use coy_presentation::settings::{retention, words};
use coy_presentation::{Approval, ApprovalKind};
use mixdog_protocol::ToolApprovalDecision;
use serde_json::{Value, json};

use crate::tool_words;

/// The mark at the head of the plate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlateIcon {
    Terminal,
    File,
    Plug,
    Phone,
    Setup,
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

/// What the tool `send_to_phone` asks (`SECRET_QUESTION` in the core): always the same sentence, so it has a translation.
const SECRET_QUESTION: &str = "This can hold passwords, keys or other credentials. Send it to your phone?";

fn tool_name(approval: &Approval) -> Option<&str> {
    match &approval.kind {
        ApprovalKind::Tool { tool, .. } => Some(tool.as_str()),
        _ => None,
    }
}

/// The action noun of a tool (`toolActionNoun`): "Run a command", "Edit files", "Network request", "Send to phone", "Setup", or none.
fn action_noun(tool: &str) -> Option<&'static str> {
    let tool = tool.to_ascii_lowercase();
    if COMMAND_TOOLS.contains(&tool.as_str()) {
        Some("Run a command")
    } else if EDIT_TOOLS.contains(&tool.as_str()) {
        Some("Edit files")
    } else if NETWORK_TOOLS.contains(&tool.as_str()) {
        Some("Network request")
    } else if tool_words::sends_to_phone(&tool) {
        Some("Send to phone")
    } else if tool == "setup" {
        Some("Setup")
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
        ApprovalKind::Question(_) => strings.t("Waiting for your answer").into_owned(),
        ApprovalKind::Permissions { .. } => strings.t("Permission request").into_owned(),
        ApprovalKind::Browser { .. } | ApprovalKind::Computer => strings.t("Tool approval required").into_owned(),
    }
}

/// The card's sentence: the request's reason, else Mixdog's prompt to review it.
pub fn text(strings: &Strings, approval: &Approval) -> String {
    let reason = approval.reason.clone().filter(|reason| !reason.trim().is_empty());
    let reason = reason.map(|reason| of_the_core(strings, &reason).unwrap_or(reason));
    reason.unwrap_or_else(|| strings.t("Review this tool request before continuing.").into_owned())
}

/// What the core itself asks, always in the same words. What an agent or a hook says stays as it is.
fn of_the_core(strings: &Strings, reason: &str) -> Option<String> {
    if reason == SECRET_QUESTION {
        return Some(strings.t(SECRET_QUESTION).into_owned());
    }
    let days = retention::DELETE_AFTER.into_iter().find(|days| reason == deletion_question(*days))?;
    Some(strings.t_with(words::A_SESSION_IS_DELETED_FOR_GOOD_DAYS, &[("days", Arg::Int(days))]))
}

/// What the tool `setup` asks before sessions are deleted (`deletion_question` in the core): the words of the page General.
fn deletion_question(days: i64) -> String {
    words::A_SESSION_IS_DELETED_FOR_GOOD_DAYS.replace("{{days}}", &days.to_string())
}

pub fn plate(strings: &Strings, approval: &Approval) -> Option<Plate> {
    let tool = tool_name(approval)?;
    let lower = tool.to_ascii_lowercase();
    let address = approval.folder.clone();
    Some(if COMMAND_TOOLS.contains(&lower.as_str()) {
        Plate { icon: PlateIcon::Terminal, title: strings.t("Terminal").into_owned(), address }
    } else if EDIT_TOOLS.contains(&lower.as_str()) {
        Plate { icon: PlateIcon::File, title: strings.t("Edit files").into_owned(), address }
    } else if tool_words::sends_to_phone(&lower) {
        // The files are named by their whole paths. Which phone they are for is what is left to say.
        Plate { icon: PlateIcon::Phone, title: strings.t("Send to phone").into_owned(), address: approval.phone.clone() }
    } else {
        let icon = match lower.as_str() {
            "setup" => PlateIcon::Setup,
            _ if tool.starts_with("mcp__") => PlateIcon::Plug,
            _ => PlateIcon::Terminal,
        };
        Plate { icon, title: action_noun(tool).map(|noun| strings.t(noun).into_owned()).unwrap_or_else(|| tool.to_owned()), address }
    })
}

fn decision(value: Value) -> ToolApprovalDecision {
    serde_json::from_value(value).expect("a ToolApprovalDecision")
}

/// The buttons in reading order (`cardButtons` with three choices): deny, the lasting allow the request offers, then
/// the primary allow-once. The kinds this package does not model yet (a permission's scopes, a browser or computer
/// request) offer only Deny: an allow for them needs fields this card cannot fill. Questions have a card of their own
/// (question.rs); a request of that kind without any is left with Deny.
pub fn choices(strings: &Strings, approval: &Approval) -> Vec<Choice> {
    let deny = Choice { label: strings.t("Approval: Deny").into_owned(), primary: false, decision: decision(json!({ "approved": false })) };
    if !matches!(approval.kind, ApprovalKind::Tool { .. }) {
        return vec![deny];
    }
    let mut buttons = vec![deny];
    if let Some(scope) = approval.lasting() {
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
    fn a_file_that_can_hold_a_secret_is_asked_about_in_the_persons_language() {
        // What the core asks, word for word.
        #[allow(clippy::disallowed_methods, reason = "a test may wait")]
        let source = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../core/crates/mixdog-tools/src/orch/send_to_phone.rs")).unwrap();
        assert!(source.contains(&format!("pub const SECRET_QUESTION: &str = \"{SECRET_QUESTION}\";")));
        assert_eq!(crate::strings::tests::untranslated([SECRET_QUESTION]), [""; 0]);
        let card = approval(json!({"threadId":"t","kind":"builtin","tool":"send_to_phone","order":1,"requestedAt":1,
            "request":{"reason":SECRET_QUESTION,"remember":["once"],"target":"/w/.env\n/w/key.pem","cwd":"/w","args":{"paths":["/w/.env","/w/key.pem"],"phone":"Pixel 9"}}}));
        let ko = Strings::new(Locale::Ko);
        assert_eq!(title(&ko, &card), "휴대폰으로 보내기 승인");
        assert_eq!(text(&ko, &card), "비밀번호나 키 같은 인증 정보가 들어 있을 수 있습니다. 휴대폰으로 보낼까요?");
        assert_eq!(plate(&ko, &card), Some(Plate { icon: PlateIcon::Phone, title: "휴대폰으로 보내기".into(), address: Some("Pixel 9".into()) }));
        assert_eq!(choices(&ko, &card).len(), 2, "there is nothing to remember");
        // What a hook asks stays as it is.
        assert_eq!(text(&ko, &shell(json!(["once"]))), "It writes files.");
    }

    #[test]
    fn deleting_sessions_is_asked_about_in_the_words_of_the_page() {
        #[allow(clippy::disallowed_methods, reason = "a test may wait")]
        let source = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../core/crates/mixdog-core-agents/src/setup/mod.rs")).unwrap();
        let source = source.split("\\\n").map(str::trim_start).collect::<String>();
        assert!(source.contains(&words::A_SESSION_IS_DELETED_FOR_GOOD_DAYS.replace("{{days}}", "{days}")), "the core asks it in these words");
        let card = approval(json!({"threadId":"t","kind":"builtin","tool":"setup","order":1,"requestedAt":1,"request":{"reason":deletion_question(30),
            "remember":["once"],"args":{"action":"set_desktop_settings","desktop":{"sessionAutoDeleteDays":30}}}}));
        let ko = Strings::new(Locale::Ko);
        assert_eq!(title(&ko, &card), "설정 승인");
        assert_eq!(plate(&ko, &card), Some(Plate { icon: PlateIcon::Setup, title: "설정".into(), address: None }));
        assert!(text(&ko, &card).starts_with("보관한 지 30일이 지난 세션은 영구 삭제됩니다."), "{}", text(&ko, &card));
        assert_eq!(text(&Strings::new(Locale::En), &card), deletion_question(30));
        assert_eq!(choices(&ko, &card).len(), 2, "there is nothing to remember");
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
