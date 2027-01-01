//! The approval card's content (ApprovalCard.tsx, approval-card-model.ts), decided without a window: its title, the
//! plate naming what the request touches, and the choices the request offers as `ToolApprovalDecision`s.

use coy_i18n::{Arg, Strings};
use coy_presentation::settings::{retention, words};
use coy_presentation::{Approval, ApprovalKind, FromPage};
use mixdog_protocol::{ApprovalRemember, ToolApprovalDecision};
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
    Page,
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
    pub act: Act,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Answer(ToolApprovalDecision),
    /// Brings the agent's tab of this name to the front. The request goes on waiting.
    Open(String),
    /// Puts these rules on the list of allowed commands and runs the command.
    AlwaysAllow(Vec<String>),
}

const COMMAND_TOOLS: [&str; 5] = ["shell", "bash", "powershell", "exec", "run_command"];
const EDIT_TOOLS: [&str; 6] = ["edit", "write", "multi_edit", "apply_patch", "patch", "notebook_edit"];
const NETWORK_TOOLS: [&str; 4] = ["web_fetch", "web_search", "fetch", "http"];

/// What the tool `send_to_phone` asks (`SECRET_QUESTION` in the core): always the same sentence, so it has a translation.
const SECRET_QUESTION: &str = "This can hold passwords, keys or other credentials. Send it to your phone?";

/// The name under which the core asks for the person's own Firefox, and what it asks (own_browser.rs there): about a site, or about the tab in front.
const OWN_BROWSER: &str = "own_browser";
const OWN_SITE_QUESTION: &str = "The agent wants to open this site in your Firefox and act there with your sign-ins. \
    Coy starts Firefox if it is closed. If you always allow it, Coy does not ask about this site again.";
const OWN_TAB_QUESTION: &str = "The agent wants to use the tab that is in front in your Firefox and act there with your sign-ins.";

fn tool_name(approval: &Approval) -> Option<&str> {
    match &approval.kind {
        ApprovalKind::Tool { tool, .. } => Some(tool.as_str()),
        _ => None,
    }
}

pub fn runs_commands(tool: &str) -> bool {
    COMMAND_TOOLS.contains(&tool)
}

/// The action noun of a tool (`toolActionNoun`): "Run a command", "Edit files", "Network request", "Send to phone", "Setup",
/// "Use your own browser", or none.
pub fn action_noun(tool: &str) -> Option<&'static str> {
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
    } else if tool == OWN_BROWSER {
        Some("Use your own browser")
    } else {
        None
    }
}

pub fn title(strings: &Strings, approval: &Approval) -> String {
    if approval.hand_over.is_some() {
        return strings.t("Please do this step yourself").into_owned();
    }
    if let Some(page) = &approval.from_page {
        let act = if page.script.is_some() {
            "Run a script in the browser"
        } else if page.question.is_some() {
            "Answer the page's question"
        } else if page.payment {
            "Pay in the browser"
        } else if page.uploads {
            "Upload files in the browser"
        } else {
            "Send in the browser"
        };
        return strings.t_with("Approval: {{action}}", &[("action", Arg::Str(&strings.t(act)))]);
    }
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
    let usual = match (&approval.hand_over, &approval.from_page) {
        (Some(_), _) => "The agent needs you to do this step yourself.",
        (_, Some(FromPage { script: Some(_), .. })) => "The agent is about to run this script on the page.",
        (_, Some(FromPage { question: Some(_), .. })) => "The page asks this, and the agent is about to agree.",
        (_, Some(FromPage { payment: true, shared: true, .. })) => "The agent is about to pay in the tab that you shared.",
        (_, Some(FromPage { payment: true, .. })) => "The agent is about to pay on this page.",
        (_, Some(FromPage { shared: true, .. })) => "The agent is about to send this from the tab that you shared.",
        (_, Some(_)) => "The agent is about to send this from the page.",
        _ => "Review this tool request before continuing.",
    };
    let said = reason.unwrap_or_else(|| strings.t(usual).into_owned());
    // Whoever allows it has to know that there is more than the card shows.
    let more = match &approval.from_page {
        Some(FromPage { unread: true, .. }) => strings.t("This card cannot show what is sent.").into_owned(),
        Some(FromPage { left_out: left_out @ 1.., .. }) => {
            strings.t_with("{{n}} more characters are not shown here. They are sent too.", &[("n", Arg::Str(&left_out.to_string()))])
        }
        _ => return said,
    };
    format!("{said} {more}")
}

/// What the core itself asks, always in the same words. What an agent or a hook says stays as it is.
fn of_the_core(strings: &Strings, reason: &str) -> Option<String> {
    if let Some(question) = [SECRET_QUESTION, OWN_SITE_QUESTION, OWN_TAB_QUESTION].into_iter().find(|question| *question == reason) {
        return Some(strings.t(question).into_owned());
    }
    let days = retention::DELETE_AFTER.into_iter().find(|days| reason == deletion_question(*days))?;
    Some(strings.t_with(words::A_SESSION_IS_DELETED_FOR_GOOD_DAYS, &[("days", Arg::Int(days))]))
}

/// What the tool `setup` asks before sessions are deleted (`deletion_question` in the core): the words of the page Storage.
fn deletion_question(days: i64) -> String {
    words::A_SESSION_IS_DELETED_FOR_GOOD_DAYS.replace("{{days}}", &days.to_string())
}

/// What is shown of the request itself, below its plate.
pub fn preview(approval: &Approval) -> Option<String> {
    let Some(page) = &approval.from_page else { return approval.target.clone() };
    if let Some(whole) = page.script.as_ref().or(page.question.as_ref()) {
        return Some(whole.clone());
    }
    (!page.sends.is_empty()).then(|| page.sent_lines().join("\n")).or_else(|| page.button.clone())
}

pub fn plate(strings: &Strings, approval: &Approval) -> Option<Plate> {
    if let Some(page) = &approval.from_page {
        let title = page.title.clone().or_else(|| page.address.clone())?;
        let address = page.address.clone().filter(|address| *address != title);
        return Some(Plate { icon: PlateIcon::Page, title, address });
    }
    if approval.hand_over.is_some() {
        return None;
    }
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
            OWN_BROWSER => PlateIcon::Page,
            _ if tool.starts_with("mcp__") => PlateIcon::Plug,
            _ => PlateIcon::Terminal,
        };
        Plate { icon, title: action_noun(tool).map(|noun| strings.t(noun).into_owned()).unwrap_or_else(|| tool.to_owned()), address }
    })
}

fn decision(value: Value) -> ToolApprovalDecision {
    serde_json::from_value(value).expect("a ToolApprovalDecision")
}

pub fn allow_once() -> ToolApprovalDecision {
    decision(json!({ "approved": true }))
}

/// The buttons in reading order (`cardButtons` with three choices): deny, the lasting allow the request offers, then
/// the primary allow-once. The kinds this package does not model yet (a permission's scopes, a computer request) offer
/// only Deny: an allow for them needs fields this card cannot fill. Questions have a card of their own (question.rs); a
/// request of that kind without any is left with Deny. A step for the person has "Skip" and "Done". `rules` are what the core proposes
/// for a command that is to be allowed from now on. Until it has said so, nothing lasting is offered: a button that becomes another one
/// under the pointer would be pressed by mistake.
pub fn choices(strings: &Strings, approval: &Approval, rules: Option<&[String]>) -> Vec<Choice> {
    let choice = |label: &str, primary, act| Choice { label: strings.t(label).into_owned(), primary, act };
    let answers = |label: &str, primary, answer| choice(label, primary, Act::Answer(decision(answer)));
    if let Some(step) = &approval.hand_over {
        let skip = answers("Skip", false, json!({ "approved": false, "response": if step.secret { "skip" } else { "deny" } }));
        let open = step.tab.clone().map(|tab| choice("Open tab", false, Act::Open(tab)));
        let done = (!step.secret).then(|| answers("Done", true, json!({ "approved": true, "response": "done" })));
        return [skip].into_iter().chain(open).chain(done).collect();
    }
    let deny = answers("Approval: Deny", false, json!({ "approved": false }));
    if !matches!(approval.kind, ApprovalKind::Tool { .. } | ApprovalKind::Browser { .. }) {
        return vec![deny];
    }
    let mut buttons = vec![deny];
    if let Some(rules) = rules.filter(|rules| !rules.is_empty() && approval.command_for_rules().is_some()) {
        let label = strings.t_with("Always allow: {{commands}}", &[("commands", Arg::Str(&rules.join(", ")))]);
        buttons.push(Choice { label, primary: false, act: Act::AlwaysAllow(rules.to_vec()) });
    } else if let Some(scope) = approval.lasting().filter(|_| approval.command.is_none() || rules.is_some()) {
        let label = match scope {
            _ if approval.command.is_some() => "Allow all commands in this session",
            ApprovalRemember::Session => "Allow for this session",
            _ => "Always allow",
        };
        buttons.push(answers(label, false, json!({ "approved": true, "remember": scope })));
    }
    buttons.push(choice("Allow just once", true, Act::Answer(allow_once())));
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

    fn answer(choice: &Choice) -> Value {
        let Act::Answer(decision) = &choice.act else { panic!("{choice:?}") };
        serde_json::to_value(decision).unwrap()
    }

    fn labels(choices: &[Choice]) -> Vec<&str> {
        choices.iter().map(|choice| choice.label.as_str()).collect()
    }

    #[test]
    fn a_command_card_names_its_action_plate_and_reason() {
        let en = Strings::new(Locale::En);
        let card = shell(json!(["once"]));
        assert_eq!(title(&en, &card), "Approval: Run a command");
        assert_eq!(text(&en, &card), "It writes files.");
        assert_eq!(plate(&en, &card), Some(Plate { icon: PlateIcon::Terminal, title: "Terminal".into(), address: Some("/w".into()) }));
        assert_eq!(title(&Strings::new(Locale::Ko), &card), "명령어 실행 승인");
    }

    #[test]
    fn choices_follow_what_the_request_offers() {
        let en = Strings::new(Locale::En);
        let once = choices(&en, &shell(json!(["once"])), None);
        assert_eq!(labels(&once), ["Deny", "Allow just once"]);
        assert_eq!(answer(&once[0]), json!({"approved": false}));
        assert_eq!(answer(&once[1]), json!({"approved": true}));
        assert!(once[1].primary && !once[0].primary);
        // Of what is no command, the most lasting.
        let edit = approval(json!({"threadId":"t","kind":"builtin","tool":"write","order":1,"requestedAt":1,
            "request":{"remember":["once", "session", "always"],"args":{"path":"/w/a.md"}}}));
        let lasting = choices(&en, &edit, None);
        assert_eq!(labels(&lasting), ["Deny", "Always allow", "Allow just once"]);
        assert_eq!(answer(&lasting[1]), json!({"approved": true, "remember": "always"}));
    }

    #[test]
    fn a_command_is_allowed_from_now_on_by_the_rules_that_the_button_names_and_never_with_all_others() {
        let en = Strings::new(Locale::En);
        let card = shell(json!(["once", "session", "always"]));
        assert_eq!(labels(&choices(&en, &card, None)), ["Deny", "Allow just once"], "the core has not said yet what it proposes");
        let rules = ["cargo test".to_owned(), "git status".to_owned()];
        let offered = choices(&en, &card, Some(&rules));
        assert_eq!(labels(&offered), ["Deny", "Always allow: cargo test, git status", "Allow just once"]);
        assert_eq!(offered[1].act, Act::AlwaysAllow(rules.to_vec()));
        // The core's own "always" would answer for every command in every conversation, and is not on the card.
        let without = choices(&en, &card, Some(&[]));
        assert_eq!(labels(&without), ["Deny", "Allow all commands in this session", "Allow just once"]);
        assert_eq!(answer(&without[1]), json!({"approved": true, "remember": "session"}));
        assert_eq!(labels(&choices(&en, &shell(json!(["once", "always"])), Some(&[]))), ["Deny", "Allow just once"]);
        // What is answered once each time cannot be allowed for good by a rule either.
        assert_eq!(labels(&choices(&en, &shell(json!(["once"])), Some(&rules))), ["Deny", "Allow just once"]);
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
        assert_eq!(choices(&ko, &card, None).len(), 2, "there is nothing to remember");
        // What a hook asks stays as it is.
        assert_eq!(text(&ko, &shell(json!(["once"]))), "It writes files.");
    }

    #[test]
    fn the_persons_own_browser_is_asked_about_in_their_language() {
        #[allow(clippy::disallowed_methods, reason = "a test may wait")]
        let source = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../core/crates/mixdog-tools/src/desktop/own_browser.rs")).unwrap();
        // A text as long as these may stand in the line after its name.
        let source = source.split_whitespace().collect::<Vec<_>>().join(" ");
        for (name, said) in [("OWN_SITE_QUESTION", OWN_SITE_QUESTION), ("OWN_TAB_QUESTION", OWN_TAB_QUESTION)] {
            assert!(source.contains(&format!("pub const {name}: &str = \"{said}\";")), "the core says {name} in these words");
        }
        assert_eq!(crate::strings::tests::untranslated(["Use your own browser", OWN_SITE_QUESTION, OWN_TAB_QUESTION]), [""; 0]);

        let asks = |action: &str, target: &str, reason: &str, remember: Value| {
            approval(json!({"threadId":"t","kind":"builtin","tool":"own_browser","order":1,"requestedAt":1,"request":{"name":"own_browser",
                "kind":"approval","args":{"action":action,"browser":"firefox"},"target":target,"reason":reason,"remember":remember}}))
        };
        let (en, ko) = (Strings::new(Locale::En), Strings::new(Locale::Ko));
        let site = asks("open", "https://a.test/inbox", OWN_SITE_QUESTION, json!(["once", "always"]));
        assert_eq!((title(&en, &site).as_str(), text(&en, &site).as_str()), ("Approval: Use your own browser", OWN_SITE_QUESTION));
        assert_eq!(title(&ko, &site), "평소 쓰는 브라우저 사용 승인");
        assert_eq!(
            text(&ko, &site),
            "평소 쓰는 Firefox에서 에이전트가 이 사이트를 열고 로그인된 상태로 작업하려고 합니다. Firefox가 꺼져 있으면 Coy가 실행합니다. \
             ‘항상 허용’을 선택하면 이 사이트는 다시 묻지 않습니다."
        );
        assert_eq!(plate(&ko, &site), Some(Plate { icon: PlateIcon::Page, title: "평소 쓰는 브라우저 사용".into(), address: None }));
        assert_eq!(preview(&site).as_deref(), Some("https://a.test/inbox"));
        let [_, always, _] = &choices(&ko, &site, None)[..] else { panic!() };
        assert_eq!((always.label.as_str(), answer(always)), ("항상 허용", json!({"approved":true,"remember":"always"})));

        let tab = asks("current", "https://a.test\nInbox", OWN_TAB_QUESTION, json!(["once"]));
        assert_eq!(text(&ko, &tab), "평소 쓰는 Firefox의 현재 탭에서 에이전트가 로그인된 상태로 작업하려고 합니다.");
        assert_eq!(preview(&tab).as_deref(), Some("https://a.test\nInbox"));
        assert_eq!(choices(&ko, &tab, None).len(), 2, "there is nothing to remember");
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
        assert_eq!(choices(&ko, &card, None).len(), 2, "there is nothing to remember");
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
        let buttons = choices(&en, &card, None);
        assert_eq!(buttons.len(), 1);
        assert_eq!(answer(&buttons[0]), json!({"approved": false}));
    }

    #[test]
    fn a_step_for_the_person_is_done_or_skipped_and_never_allowed() {
        let en = Strings::new(Locale::En);
        let card = |kind: &str, about: Value| {
            let request = json!({ "kind": kind, "reason": "approval requested by hook", kind: about });
            approval(json!({"threadId":"t","kind":"humanGate","tool":"handoff_user","order":1,"requestedAt":1,"request":request}))
        };
        let sign_in = card("takeover", json!({"surface":"browser","instructions":"Please sign in on this tab.","tab":"p7","target":""}));
        assert_eq!((title(&en, &sign_in).as_str(), text(&en, &sign_in).as_str()), ("Please do this step yourself", "Please sign in on this tab."));
        assert_eq!((plate(&en, &sign_in), preview(&sign_in)), (None, None));
        let [skip, open, done] = &choices(&en, &sign_in, None)[..] else { panic!() };
        assert_eq!((skip.label.as_str(), open.label.as_str(), done.label.as_str()), ("Skip", "Open tab", "Done"));
        assert_eq!((answer(skip), answer(done)), (json!({"approved":false,"response":"deny"}), json!({"approved":true,"response":"done"})));
        assert_eq!(open.act, Act::Open("p7".into()));
        assert!(done.primary && !open.primary);
        // In a window there is no tab to open.
        let window = choices(&en, &card("takeover", json!({"surface":"computer","instructions":"Unlock it."})), None);
        assert_eq!(window.iter().map(|choice| choice.label.as_str()).collect::<Vec<_>>(), ["Skip", "Done"]);
        // Where nobody has said what to do, and where a value would have to be typed into the card.
        let secret = card("secret", json!({"surface":"computer"}));
        assert_eq!(text(&en, &secret), "The agent needs you to do this step yourself.");
        assert_eq!(
            choices(&en, &secret, None).iter().map(|choice| (choice.label.as_str(), answer(choice))).collect::<Vec<_>>(),
            [("Skip", json!({"approved":false,"response":"skip"}))]
        );
    }

    #[test]
    fn the_cores_filler_for_a_reason_is_none() {
        #[allow(clippy::disallowed_methods, reason = "a test may wait")]
        let source = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../core/crates/mixdog-tools/src/policy/gate.rs")).unwrap();
        assert!(source.contains("pub const DEFAULT_ASK_REASON: &str = \"approval requested by hook\";"), "the core says it in these words");
        #[allow(clippy::disallowed_methods, reason = "a test may wait")]
        let rules = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../core/crates/mixdog-mcp/src/hook_bus/rules.rs")).unwrap();
        assert!(rules.contains("format!(\"approval requested by hook rule for {}\", subject.name)"), "and of a rule in these");
        let of_a_rule =
            json!({"threadId":"t","kind":"shell","tool":"shell","order":1,"requestedAt":1,"request":{"reason":"approval requested by hook rule for shell"}});
        assert_eq!(approval(of_a_rule).reason, None);
        let card = approval(json!({"threadId":"t","kind":"builtin","tool":"edit","order":1,"requestedAt":1,"request":{"reason":"approval requested by hook"}}));
        assert_eq!(text(&Strings::new(Locale::Ko), &card), "계속하려면 도구 실행 요청을 검토하세요.");
    }

    #[test]
    fn what_a_page_sends_is_shown_and_can_be_allowed() {
        let en = Strings::new(Locale::En);
        let does = |action: &str, request: Value| {
            let params = json!({"threadId":"t","order":1,"requestedAt":1,"action":action,"request":request});
            let request: ServerRequest = serde_json::from_value(json!({"method":"item/browser/requestApproval","id":"5","params":params})).unwrap();
            Approval::from_request(&request).unwrap()
        };
        let card = |request| does("click", request);
        let post = card(json!({"url":"https://a.test/new","pageTitle":"New post","target":"Post","formFields":[{"label":"Text","value":"Hello"}],
            "remember":{"kinds":["post"],"session":true}}));
        assert_eq!(title(&en, &post), "Approval: Send in the browser");
        assert_eq!(plate(&en, &post), Some(Plate { icon: PlateIcon::Page, title: "New post".into(), address: Some("https://a.test/new".into()) }));
        assert_eq!(preview(&post).as_deref(), Some("Text: Hello"));
        let [deny, session, once] = &choices(&en, &post, None)[..] else { panic!() };
        assert_eq!((deny.label.as_str(), session.label.as_str(), once.label.as_str()), ("Deny", "Allow for this session", "Allow just once"));
        assert_eq!(answer(session), json!({"approved":true,"remember":"session"}));
        // What one call fills in and presses: the page does not have it yet.
        let steps = json!([{"verb":"fill","label":"Message","value":"Hello"},{"verb":"fill","label":"","value":"news"},{"verb":"click","label":"Post"}]);
        let fields = json!([{"label":"Message","value":"old"},{"label":"Name","value":"Mina"}]);
        let at_once = does("sequence", json!({"url":"https://a.test/new","target":"Message","steps":steps,"formFields":fields}));
        assert_eq!(preview(&at_once).as_deref(), Some("Message: Hello\nnews\nName: Mina"));
        assert_eq!(at_once.from_page.unwrap().button.as_deref(), Some("Post"));
        let script = does("evaluate", json!({"url":"https://a.test/","target":"fetch('/x', { method: 'POST' })"}));
        assert_eq!(title(&en, &script), "Approval: Run a script in the browser");
        assert_eq!(
            (preview(&script).as_deref(), text(&en, &script).as_str()),
            (Some("fetch('/x', { method: 'POST' })"), "The agent is about to run this script on the page.")
        );
        let pays = card(json!({"url":"https://a.test/pay","target":"Pay","payment":true}));
        assert_eq!(title(&en, &pays), "Approval: Pay in the browser");
        assert_eq!((preview(&pays).as_deref(), choices(&en, &pays, None).len()), (Some("Pay"), 2));
        assert_eq!(plate(&en, &pays).unwrap(), Plate { icon: PlateIcon::Page, title: "https://a.test/pay".into(), address: None });
        // In a tab of the person's the agent acts under their name, so the card says whose tab it is.
        let theirs = card(json!({"url":"https://a.test/new","target":"Post","shared":true}));
        assert_eq!(text(&en, &theirs), "The agent is about to send this from the tab that you shared.");
        let pays = card(json!({"url":"https://a.test/pay","target":"Pay","payment":true,"shared":true}));
        assert_eq!(text(&en, &pays), "The agent is about to pay in the tab that you shared.");
        // The text of a message is a field without a name. Another that the call fills in has none either, and hides nothing.
        let chat = json!({"url":"https://a.test/chat","steps":[{"verb":"fill","label":"","value":"Mina"},{"verb":"click","label":"Send"}],
            "formFields":[{"label":"","value":"first line\n\nsecond line","sentText":true}],"sendTextOmitted":7});
        let message = does("sequence", chat);
        assert_eq!(preview(&message).as_deref(), Some("Mina\nfirst line\n\nsecond line"));
        let more = "The agent is about to send this from the page. 7 more characters are not shown here. They are sent too.";
        assert_eq!(text(&en, &message), more);
        let unread = card(json!({"url":"https://a.test/chat","target":"Send","sendTextUnread":true,"reason":"It answers Mina."}));
        assert_eq!(text(&en, &unread), "It answers Mina. This card cannot show what is sent.");
        let asks = does("handle_dialog", json!({"url":"https://a.test/mail","pageTitle":"Mail","target":"Delete this draft?","shared":true}));
        assert_eq!(title(&en, &asks), "Approval: Answer the page's question");
        assert_eq!(text(&en, &asks), "The page asks this, and the agent is about to agree.");
        assert_eq!((preview(&asks).as_deref(), choices(&en, &asks, None).len()), (Some("Delete this draft?"), 2));
    }

    #[test]
    fn the_words_of_the_cards_are_in_every_language() {
        let words = [
            "Please do this step yourself",
            "Pay in the browser",
            "Upload files in the browser",
            "Send in the browser",
            "Run a script in the browser",
            "The agent is about to run this script on the page.",
            "The agent needs you to do this step yourself.",
            "The agent is about to pay on this page.",
            "The agent is about to send this from the page.",
            "The agent is about to send this from the tab that you shared.",
            "The agent is about to pay in the tab that you shared.",
            "Answer the page's question",
            "The page asks this, and the agent is about to agree.",
            "Skip",
            "Open tab",
            "Done",
            "Allow for this session",
        ];
        assert_eq!(crate::strings::tests::untranslated(words), [""; 0]);
    }
}
